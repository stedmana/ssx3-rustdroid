//! The engine thread: owns the game for the life of the process.
//!
//! `Engine::boot` happens once per process (process-wide settings, paths,
//! audio, and the guest threads' coroutine table is thread-local), so one
//! thread, started by the first `android_main`, boots the engine and runs it
//! until the process ends. Activities come and go around it; they talk to it
//! only through [`Msg`]s and the [`WindowSlot`].
//!
//! The thread has a 64 MiB stack: the frame driver (guest token 0) runs on it,
//! and the browser front end found 32 MiB the least that works.
//!
//! Each iteration of its loop:
//! 1. takes the messages (blocking while there is nothing to show);
//! 2. follows the window: drops the presenter when the window was revoked or
//!    replaced, makes a new one when there is a window, follows its size
//!    (`Engine::set_surface_size`);
//! 3. pauses the engine while the Activity is paused or has no window;
//! 4. otherwise runs the VSyncs that are due (`Engine::advance`) with pad 1
//!    and presents. FIFO presentation blocks until the display takes the
//!    image, which paces the loop.
//!
//! It also owns the touch controls ([`OnScreen`]): pad 1 is the physical pad
//! (from the session pump) merged with the on-screen pad and the companion
//! screen's pad ([`crate::companion`]), which it draws over the game and on
//! the companion surface. The pause button pauses the engine while the
//! image stays up.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use android_activity::AndroidApp;
use ndk::native_window::NativeWindow;
use ssx3_engine::ssx3_ps2::gpu::{self, GpuContext};
use ssx3_engine::{Audio, Engine, EngineConfig};

use crate::input::touch::Touch;
use crate::input::{PadState, PressLatch};
use crate::onscreen::{CompanionFrame, OnScreen};
use crate::options::Options;
use crate::paths::AppPaths;
use crate::present::{Pacing, Presenter, Skipped};
use crate::settings::Settings;
use crate::ui::Quad;
use crate::window::WindowSlot;

/// Stack of the engine thread.
pub const STACK: usize = 64 << 20;

/// Seconds of game images presented before a custom Vulkan driver counts as
/// started (its start marker goes).
const VK_STARTED_SECS: u64 = 5;

/// How long the engine waits before boot for the display to switch to a
/// frame rate above 60 (on the AYN Thor the mode switches about 0.5 s after
/// start); after that the game runs at 60.
const DISPLAY_SWITCH_WAIT: Duration = Duration::from_millis(2500);

/// What the session pump tells the engine thread.
#[derive(Debug)]
pub enum Msg {
    /// The window slot changed (offered or revoked).
    Window,
    /// The window or its content rectangle may have a new size.
    Resized,
    /// The Activity is resumed (in the foreground) or not.
    Resumed(bool),
    /// The display's refresh rate (Hz).
    DisplayHz(f32),
    /// The physical pad's state (gamepads, keyboards).
    Pad(PadState),
    /// A gamepad or keyboard changed the pad (the overlay hides).
    PhysicalInput,
    /// The main screen's pointers down after a touch event.
    Touch(Vec<Touch>),
    /// End the game (the Activity is finishing): shut the engine down and
    /// answer.
    Quit(SyncSender<()>),
}

/// The running game, as the session pump sees it.
pub struct Game {
    tx: Sender<Msg>,
    /// The Activity's window, handed to the engine thread.
    pub slot: Arc<WindowSlot<NativeWindow>>,
}

static GAME: OnceLock<Game> = OnceLock::new();

impl Game {
    /// The game of this process, if it has been started.
    pub fn try_get() -> Option<&'static Game> {
        GAME.get()
    }

    /// The game of this process: started by the first call (paths from this
    /// Activity), the same one afterwards.
    pub fn get_or_start(app: &AndroidApp) -> &'static Game {
        GAME.get_or_init(|| {
            let internal = app
                .internal_data_path()
                .unwrap_or_else(|| PathBuf::from("/data/local/tmp/ssx3-rustdroid"));
            let paths = AppPaths::new(internal, app.external_data_path());
            paths.create();
            log::info!(
                "data root {}, save root {}, cache root {}",
                paths.data_root.display(),
                paths.save_root.display(),
                paths.cache_root.display()
            );
            let (tx, rx) = mpsc::channel();
            let slot = WindowSlot::new();
            let thread_slot = slot.clone();
            std::thread::Builder::new()
                .name("ssx3-engine".into())
                .stack_size(STACK)
                .spawn(move || {
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        run(paths, rx, thread_slot)
                    }));
                    if r.is_err() {
                        // The panic hook logged it. The engine cannot be
                        // booted again in this process: end it.
                        log::error!("the engine thread panicked: ending the game process");
                        std::process::exit(1);
                    }
                })
                .expect("spawn the engine thread");
            Game { tx, slot }
        })
    }

    /// Send a message (ignored once the engine thread has ended).
    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
    }
}

/// Screen colours when there is no game image.
mod colour {
    /// The image is not there yet (booting, a frame not rendered).
    pub const BLACK: wgpu::Color = wgpu::Color::BLACK;
    /// No disc image found.
    pub const NO_DATA: wgpu::Color = wgpu::Color {
        r: 0.05,
        g: 0.10,
        b: 0.35,
        a: 1.0,
    };
    /// The game halted, or no renderer.
    pub const STOPPED: wgpu::Color = wgpu::Color {
        r: 0.35,
        g: 0.05,
        b: 0.05,
        a: 1.0,
    };
    /// Behind the companion screen's pad (linear).
    pub const COMPANION: wgpu::Color = wgpu::Color {
        r: 0.006,
        g: 0.007,
        b: 0.010,
        a: 1.0,
    };
}

/// The engine thread's body.
fn run(paths: AppPaths, rx: Receiver<Msg>, slot: Arc<WindowSlot<NativeWindow>>) {
    let mut settings = Settings::load(&paths.save_root);
    if !settings.file_keys().is_empty() {
        log::info!(
            "{} in {}: {}",
            crate::settings::FILE,
            paths.save_root.display(),
            settings.file_keys().join(", ")
        );
    }
    let iso_override = settings.get("SSX3_ISO").map(PathBuf::from);
    let opts = Options::from_settings(&settings);
    log::info!("front end options: {opts:?}");
    let mut runner = Runner::new(rx, slot, opts);
    runner.onscreen.set_map_store(paths.save_root.join("maps"));
    if let Some(v) = settings.get("RUSTDROID_INPUT") {
        runner.script = crate::input::script::load(&v);
        log::info!(
            "scripted input: {} presses (RUSTDROID_INPUT)",
            runner.script.len()
        );
    }
    // A picked disc image read in place (SsxActivity handed its descriptor
    // over before the native code started), else an image file.
    let picked = crate::bridge::take_disc();
    let in_place = picked.is_some();
    let iso = match picked {
        Some(img) => {
            log::info!(
                "disc image: the picked document, read in place ({} bytes)",
                img.len()
            );
            crate::iso_source::install(img);
            // Only a name now (the engine opens the disc through the opener);
            // plugins look for other discs next to it.
            Ok(paths.data_root.join(crate::paths::ISO_NAME))
        }
        None => {
            let pack = paths.data_root.join(crate::paths::PACK_NAME);
            if iso_override.is_none() && crate::iso_source::install_pack(&pack) {
                log::info!("disc image: the pack {}", pack.display());
                // Only a name, as above.
                Ok(paths.data_root.join(crate::paths::ISO_NAME))
            } else {
                paths.find_iso(iso_override.as_deref())
            }
        }
    };
    let iso = match iso {
        Ok(iso) => iso,
        Err(tried) => {
            log::error!(
                "no disc image: put your SSX 3 (USA) image at {} (tried {})",
                paths.data_root.join(crate::paths::ISO_NAME).display(),
                tried
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            runner.ctx = gpu::context();
            runner.idle(colour::NO_DATA);
            return;
        }
    };
    if !in_place {
        log::info!("disc image {}", iso.display());
    }
    // The race map's rider faces, read from the disc meanwhile.
    crate::map::portraits::load_in_background(iso.clone());
    settings
        .defaults()
        .insert("SSX3_ISO".into(), iso.display().to_string());
    crate::settings::app_defaults(&mut settings);
    // RUSTDROID_FRAME_RATE: the engine's tick rate (SSX3_TICK_HZ) before
    // boot; SsxActivity asks the display for the same rate. The tick rate
    // cannot change after boot, so above 60 wait for the display to switch:
    // the system can refuse the request (Android 13's peak refresh rate
    // vote, a vendor policy) even when the modes and settings allow it.
    let wanted = crate::settings::requested_frame_rate(&settings);
    let mut display_max = crate::bridge::display_max_hz();
    if wanted > 60
        && settings
            .get(crate::settings::frontend::MATCH_REFRESH)
            .as_deref()
            != Some("0")
        && display_max.is_none_or(|m| m >= wanted as f32 * 0.99)
    {
        let t = Instant::now();
        let seen = crate::bridge::wait_display_hz(wanted as f32 * 0.99, DISPLAY_SWITCH_WAIT);
        log::info!(
            "display at {seen:?} Hz {:.0} ms after asking for {wanted} Hz",
            t.elapsed().as_secs_f64() * 1e3
        );
        display_max = Some(seen.unwrap_or(60.0));
    }
    let fr = crate::settings::frame_rate(&mut settings, display_max);
    crate::bridge::set_frame_rate(fr.display);
    // Frame generation: the shared-image extensions must be on the game's
    // device, so before the engine makes it.
    if fr.framegen > 1 {
        ssx3_engine::ssx3_ps2::gpu::set_extra_device_extensions(crate::framegen::DEVICE_EXTENSIONS);
        let flow = settings
            .get(crate::settings::frontend::FRAMEGEN_FLOW)
            .and_then(|v| v.trim().parse::<f32>().ok())
            .map_or(0.5, |p| (p / 100.0).clamp(0.25, 1.0));
        runner.fg = Some(crate::present::FgConfig {
            mult: fr.framegen,
            model_dir: crate::framegen::model_dir(&paths.save_root),
            flow_scale: flow,
            performance: false,
            sync_host: settings
                .get(crate::settings::frontend::FRAMEGEN_SYNC)
                .as_deref()
                == Some("host"),
        });
        log::info!(
            "frame generation x{} (RUSTDROID_FRAMEGEN): the game at {} Hz shown at {} Hz, motion search scale {flow:.2}",
            fr.framegen,
            fr.tick,
            fr.display
        );
    }
    log::info!(
        "frame rate {} (asked {}, display up to {:?} Hz), game rate {} Hz",
        fr.display,
        fr.requested,
        display_max,
        fr.tick
    );
    // A custom Vulkan driver (RUSTDROID_VK_DRIVER), loaded before the engine
    // creates its device; None: the system driver.
    let vk = crate::vkdriver::prepare(&paths.save_root, &settings);
    // Its compiled pipelines apart from the system driver's: switching
    // drivers would otherwise throw the cache away each time.
    let cache_root = match &vk {
        Some(a) => paths.cache_root.join(format!("vk-{}", a.package.id)),
        None => paths.cache_root.clone(),
    };
    // Movies are skipped unless SSX3_SKIP_MOVIES=0 (settings.cfg).
    let t0 = Instant::now();
    let mut engine = Engine::boot(EngineConfig {
        data_root: Some(paths.data_root.clone()),
        save_root: Some(paths.save_root.clone()),
        cache_root: Some(cache_root),
        skip_movies: true,
        // The front end plays the sound: an AAudio stream that survives
        // device changes (`audio.rs`). SSX3_AUDIO in settings.cfg overrides.
        audio: Audio::Pull,
        ..EngineConfig::new(Box::new(settings.into_provider()))
    });
    // Catch-up (SSX3_CATCHUP, on unless set to 0): game time and audio follow
    // the wall clock when a frame takes too long, as on the desktop. With
    // Audio::Pull the stream reports what it holds, so catch-up keeps it fed.
    engine.setting_changed("SSX3_CATCHUP");
    log::info!("booted in {:.1} s", t0.elapsed().as_secs_f64());
    if ssx3_engine::ssx3_audio::output() == ssx3_engine::ssx3_audio::Output::Pull {
        runner.audio = Some(crate::audio::AudioOutput::start(paths.cache_root.clone()));
    } else {
        log::info!(
            "audio: {:?} (SSX3_AUDIO)",
            ssx3_engine::ssx3_audio::output()
        );
    }
    runner.ctx = gpu::context();
    match runner.ctx {
        Some(ctx) => {
            let i = ctx.adapter.get_info();
            log::info!(
                "GPU: {} ({:?}, {:?}), driver {} {}",
                i.name,
                i.backend,
                i.device_type,
                i.driver,
                i.driver_info
            );
            if i.backend != wgpu::Backend::Vulkan {
                log::warn!("the game wants Vulkan; running on {:?}", i.backend);
            }
            let custom = vk.filter(|a| a.check_engine(&i));
            crate::vkdriver::set_label(
                custom.as_ref().map(|a| a.package.id.as_str()),
                &i.driver,
                &i.driver_info,
            );
            log::info!("vk driver in use: {}", crate::vkdriver::label());
            runner.vk = custom;
        }
        None => log::error!("no usable GPU adapter"),
    }
    if engine.renderer().is_none() {
        log::error!("no renderer (no GPU): nothing to show");
        runner.idle(colour::STOPPED);
        return;
    }
    runner.play(engine);
}

/// The loop's state.
struct Runner {
    rx: Receiver<Msg>,
    slot: Arc<WindowSlot<NativeWindow>>,
    ctx: Option<&'static GpuContext>,
    presenter: Option<Presenter>,
    /// The slot generation a presenter could not be made for (not retried
    /// until the window changes).
    failed: Option<u64>,
    /// The companion screen's presenter, and the same for its slot.
    companion: Option<Presenter>,
    companion_failed: Option<u64>,
    resumed: bool,
    /// The physical pad.
    physical: PadState,
    /// Pad 1 as last given to the latch.
    merged: PadState,
    latch: PressLatch,
    onscreen: OnScreen,
    /// Scratch list of overlay quads.
    quads: Vec<Quad>,
    /// The race map's Pixel style image.
    pixels: Option<crate::map::canvas::PixelCanvas>,
    /// When the race map was last read.
    map_read: Option<Instant>,
    /// Time spent reading and drawing the map since the last report.
    /// [read, draw (CPU), present] time.
    map_time: [Duration; 3],
    map_draws: u32,
    opts: Options,
    display_hz: Option<f32>,
    quit: Option<SyncSender<()>>,
    /// The engine's surface size was set for the current presenter.
    sized: bool,
    /// The sound output (Audio::Pull), started after boot.
    audio: Option<crate::audio::AudioOutput>,
    /// The stream was last told to play.
    audio_on: bool,
    /// The audio focus as last applied (`Engine::audio_suspend`/`resume`).
    focus: bool,
    /// The last display rate change seen from Kotlin (`bridge`).
    hz_seen: u64,
    /// Scripted presses added to pad 1 (`RUSTDROID_INPUT`, measurements).
    script: Vec<crate::input::script::Press>,
    /// A custom Vulkan driver whose start marker is still there.
    vk: Option<crate::vkdriver::Active>,
    /// Frame generation (`RUSTDROID_FRAMEGEN`), for each main presenter.
    fg: Option<crate::present::FgConfig>,
}

impl Runner {
    fn new(rx: Receiver<Msg>, slot: Arc<WindowSlot<NativeWindow>>, opts: Options) -> Self {
        Self {
            rx,
            slot,
            ctx: None,
            presenter: None,
            failed: None,
            companion: None,
            companion_failed: None,
            resumed: false,
            physical: PadState::default(),
            merged: PadState::default(),
            latch: PressLatch::default(),
            onscreen: OnScreen::new(opts),
            quads: Vec::new(),
            pixels: None,
            map_read: None,
            map_time: [Duration::ZERO; 3],
            map_draws: 0,
            opts,
            display_hz: None,
            quit: None,
            sized: false,
            audio: None,
            audio_on: false,
            focus: true,
            hz_seen: 0,
            script: Vec::new(),
            vk: None,
            fg: None,
        }
    }

    /// There is a surface and the Activity is in the foreground.
    fn showing(&self) -> bool {
        self.resumed && self.presenter.is_some() && !crate::bridge::paused()
    }

    /// Take the messages: wait for one first if nothing is showing. False
    /// when the session side is gone for good.
    fn take_messages(&mut self, frame: u64) -> bool {
        if !self.showing() {
            // Short: the menu panel (`bridge::paused`) resumes the game with no message.
            match self.rx.recv_timeout(Duration::from_millis(50)) {
                Ok(m) => self.handle(m, frame),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
        while let Ok(m) = self.rx.try_recv() {
            self.handle(m, frame);
        }
        for t in crate::companion::get().take_touches() {
            self.onscreen.companion_touches(&t);
        }
        self.update_pad(frame);
        true
    }

    /// Merge the physical pad with the touch pads into pad 1.
    fn update_pad(&mut self, frame: u64) {
        let merged = crate::input::merge(self.physical, &self.onscreen.pads());
        if merged != self.merged {
            self.latch.update(merged.buttons, frame);
            self.merged = merged;
        }
    }

    fn handle(&mut self, m: Msg, frame: u64) {
        match m {
            // Followed in `follow_window`.
            Msg::Window | Msg::Resized => {}
            Msg::Resumed(r) => self.resumed = r,
            Msg::DisplayHz(hz) => self.display_hz = Some(hz),
            Msg::Pad(p) => {
                self.physical = p;
                self.update_pad(frame);
            }
            Msg::PhysicalInput => self.onscreen.physical_input(),
            Msg::Touch(t) => {
                self.onscreen.main_touches(&t);
                self.update_pad(frame);
            }
            Msg::Quit(ack) => self.quit = Some(ack),
        }
    }

    /// Drop the presenter when its window went; make one when there is a
    /// window. True when the presenter is new.
    fn follow_window(&mut self) -> bool {
        if self.presenter.as_ref().is_some_and(Presenter::stale) {
            log::info!("window gone: dropping the surface");
            self.presenter = None;
        }
        let Some(ctx) = self.ctx else { return false };
        if self.presenter.is_some() || self.failed == Some(self.slot.generation()) {
            return false;
        }
        let Some((window, lease)) = self.slot.lease() else {
            return false;
        };
        let generation = lease.generation();
        match Presenter::new(ctx, window, lease, Pacing::Display) {
            Ok(mut p) => {
                if let Some(c) = &self.fg {
                    p.enable_framegen(c.clone());
                }
                self.presenter = Some(p);
                self.failed = None;
                self.sized = false;
                true
            }
            Err(e) => {
                log::error!("cannot present to the window: {e}");
                self.failed = Some(generation);
                false
            }
        }
    }

    /// The same for the companion screen's surface; draw it when it changed.
    fn service_companion(&mut self) {
        let slot = &crate::companion::get().slot;
        if self.companion.as_ref().is_some_and(Presenter::stale) {
            log::info!("companion surface gone");
            self.companion = None;
            self.onscreen.companion_size(None);
        }
        if let Some(ctx) = self.ctx {
            if self.companion.is_none() && self.companion_failed != Some(slot.generation()) {
                if let Some((window, lease)) = slot.lease() {
                    let generation = lease.generation();
                    match Presenter::new(ctx, window, lease, Pacing::NoWait) {
                        Ok(p) => {
                            self.onscreen.companion_size(Some(p.size()));
                            self.companion = Some(p);
                            self.companion_failed = None;
                        }
                        Err(e) => {
                            log::error!("cannot present to the companion screen: {e}");
                            self.companion_failed = Some(generation);
                        }
                    }
                }
            }
        }
        let Some(p) = self.companion.as_mut() else {
            return;
        };
        if let Some(size) = p.follow_window() {
            self.onscreen.companion_size(Some(size));
        }
        if !self.onscreen.take_companion_dirty() {
            return;
        }
        self.quads.clear();
        let t = Instant::now();
        let frame = self
            .onscreen
            .companion_draw(&mut self.quads, &mut self.pixels);
        let drawn = t.elapsed();
        let shown = match (frame, self.pixels.as_ref()) {
            (CompanionFrame::Pixels, Some(c)) => {
                p.present_pixels(c.w, c.h, &c.data, colour::COMPANION, &self.quads)
            }
            _ => p.present(None, colour::COMPANION, &self.quads),
        };
        if self.onscreen.companion_shows_map() {
            self.map_time[1] += drawn;
            self.map_time[2] += t.elapsed() - drawn;
            self.map_draws += 1;
        }
        match shown {
            Ok(()) => {}
            Err(Skipped::Lost) => {
                log::warn!("companion surface lost: making a new one");
                self.companion = None;
                self.onscreen.companion_size(None);
            }
            // Try again next time round.
            Err(_) => self.onscreen.companion_redraw(),
        }
    }

    /// No game: show `clear` on whatever window there is until told to quit.
    fn idle(&mut self, clear: wgpu::Color) {
        loop {
            if !self.take_messages(0) {
                return;
            }
            if let Some(ack) = self.quit.take() {
                let _ = ack.send(());
                return;
            }
            let new = self.follow_window();
            if let Some(p) = self.presenter.as_mut() {
                let resized = p.follow_window().is_some();
                if new || resized || self.resumed {
                    if let Err(Skipped::Lost) = p.present(None, clear, &[]) {
                        self.presenter = None;
                    }
                }
            }
            self.service_companion();
            if self.showing() {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    /// Run the game.
    fn play(&mut self, mut engine: Engine) {
        let start = Instant::now();
        // A frame 1.5 game periods late is slow: 25 ms at 60 Hz, 12.5 at 120.
        let mut stats = Stats::new(
            self.opts.perf_log,
            Duration::from_secs_f64(engine.period() * 1.5),
        );
        // Thread placement, statistics and the ADPF session (`sched.rs`,
        // `perf.rs`).
        crate::sched::engine_thread(self.opts.nice);
        let (mut recorder, reporter) = match self.opts.stats {
            true => {
                let (r, p) = crate::perf::pair(engine.renderer().cloned());
                (Some(r), Some(p))
            }
            false => (None, None),
        };
        crate::sched::Monitor::start(self.opts.affinity, unsafe { libc::gettid() }, reporter);
        let mut hint: Option<crate::sched::Hint> = None;
        // The ADPF session is made once the renderer's threads are all there
        // (the frame build thread starts with the first frame).
        let mut hint_in: Option<u32> = self.opts.adpf.then_some(120);
        // Game time since the last present (ADPF's work duration).
        let mut work = Duration::ZERO;
        // Present to present: the FPS readout and the statistics.
        let mut clock = crate::fps::PresentClock::default();
        let mut halted = false;
        loop {
            if !self.take_messages(engine.frames()) {
                return;
            }
            if let Some(ack) = self.quit.take() {
                if let Some(vk) = self.vk.take() {
                    vk.started();
                }
                log::info!("quit: shutting the engine down");
                self.presenter = None;
                engine.shutdown();
                let _ = ack.send(());
                return;
            }
            // The display mode Kotlin saw take effect (it may change after
            // the window appears, when the frame rate request is granted).
            if let Some(hz) = crate::bridge::take_display_hz(&mut self.hz_seen) {
                self.display_hz = Some(hz);
            }
            if let Some(hz) = self.display_hz.take() {
                let locked = engine.set_display_hz(hz as f64);
                log::info!(
                    "display {hz:.1} Hz, game {} Hz{}",
                    engine.vsync_hz(),
                    if locked {
                        ", locked to the display"
                    } else {
                        ""
                    }
                );
            }
            let new_window = self.follow_window();
            let mut resized_now = false;
            if let Some(p) = self.presenter.as_mut() {
                let resized = p.follow_window();
                resized_now = resized.is_some();
                if resized.is_some() || !self.sized {
                    let (w, h) = p.size();
                    engine.set_surface_size(w, h);
                    self.onscreen.main_size(w, h);
                    self.sized = true;
                    log::info!("rendering for a {w}x{h} surface");
                }
            }
            self.service_companion();
            // Paused while hidden or by the pause button: no game time
            // passes, the sound is silent (and the stream paused while hidden).
            let run = self.showing() && !self.onscreen.paused();
            if run == engine.paused() {
                if run {
                    log::info!("resume");
                    engine.resume();
                } else {
                    log::info!("pause");
                    engine.pause();
                    // What is held is latched again from scratch on resume.
                    self.latch = PressLatch::default();
                    self.merged = PadState::default();
                }
            }
            if let Some(a) = &self.audio {
                if self.audio_on != self.showing() {
                    self.audio_on = self.showing();
                    a.set_running(self.audio_on);
                }
            }
            // Another app took the audio (a call, a video): silence while
            // the game may keep running.
            let focus = crate::bridge::audio_focus();
            if focus != self.focus {
                self.focus = focus;
                if focus {
                    log::info!("audio focus back");
                    engine.audio_resume();
                } else {
                    log::info!("audio focus lost: sound suspended");
                    engine.audio_suspend();
                }
            }
            if !self.showing() {
                // The menu panel is open over a visible game (not hidden): a
                // new or resized window (back from a system picker) would
                // stay black, so show the last image there.
                if self.resumed && crate::bridge::paused() && (new_window || resized_now) {
                    if let Some(p) = self.presenter.as_mut() {
                        let image = engine.renderer().and_then(|r| r.present_view());
                        let (crop, aspect) = engine.menu_present();
                        p.set_view(crop, aspect);
                        if let Err(Skipped::Lost) = p.present(image.as_ref(), colour::BLACK, &[]) {
                            self.presenter = None;
                        }
                    }
                }
                // In the background: the time away is not a frame.
                clock.restart();
                continue;
            }
            if self.onscreen.paused() {
                // The last image, dimmed, under the controls; redrawn when
                // they change.
                if self.onscreen.take_main_dirty() {
                    self.quads.clear();
                    self.onscreen.main_quads(&mut self.quads);
                    let image = engine.renderer().and_then(|r| r.present_view());
                    if let Some(p) = self.presenter.as_mut() {
                        let (crop, aspect) = engine.menu_present();
                        p.set_view(crop, aspect);
                    }
                    let p = self.presenter.as_mut().unwrap();
                    if let Err(Skipped::Lost) =
                        p.present(image.as_ref(), colour::BLACK, &self.quads)
                    {
                        self.presenter = None;
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(15));
                }
                stats.restart();
                clock.restart();
                if let Some(r) = recorder.as_mut() {
                    r.restart();
                }
                work = Duration::ZERO;
                continue;
            }
            if halted {
                let p = self.presenter.as_mut().unwrap();
                let _ = p.present(None, colour::STOPPED, &[]);
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            // The race map: read the race (guest RAM, read only) at its rate.
            if self.onscreen.wants_map()
                && self
                    .map_read
                    .is_none_or(|t| t.elapsed().as_secs_f32() >= 1.0 / self.opts.map_fps)
            {
                let t = Instant::now();
                self.map_read = Some(t);
                // The AI and the riders live in the engine's typed state:
                // write it into RAM before reading it there.
                engine.cpu_mut().flush_objects();
                self.onscreen.map_update(
                    ssx3_racemap::Ram::new(&engine.cpu().bus.ram),
                    start.elapsed().as_secs_f64(),
                );
                self.map_time[0] += t.elapsed();
            }
            if self.map_draws >= 300 {
                let ms = |d: Duration| d.as_secs_f64() * 1000.0 / self.map_draws as f64;
                log::info!(
                    "race map: per map frame {:.2} ms read, {:.2} ms draw, {:.2} ms present ({} frames, {:?})",
                    ms(self.map_time[0]),
                    ms(self.map_time[1]),
                    ms(self.map_time[2]),
                    self.map_draws,
                    self.onscreen.map.style
                );
                self.map_time = [Duration::ZERO; 3];
                self.map_draws = 0;
            }
            let frame = engine.frames();
            engine.set_pad(
                0,
                self.latch.buttons(frame) | crate::input::script::held(&self.script, 0, frame),
            );
            engine.set_sticks(0, self.merged.sticks);
            let t = Instant::now();
            let adv = engine.advance(start.elapsed().as_secs_f64());
            let game = t.elapsed();
            stats.game += game;
            work += game;
            if let Some(r) = recorder.as_mut() {
                r.advanced(game, adv.vsyncs);
            }
            if !adv.alive {
                log::error!("the game halted: {:?}", engine.halted());
                halted = true;
                continue;
            }
            if adv.present {
                let image = engine.renderer().and_then(|r| r.present_view());
                if let Some(p) = self.presenter.as_mut() {
                    let (crop, aspect) = engine.menu_present();
                    p.set_view(crop, aspect);
                }
                self.quads.clear();
                self.onscreen.main_quads(&mut self.quads);
                let p = self.presenter.as_mut().unwrap();
                let t = Instant::now();
                match p.present_game(image.as_ref(), colour::BLACK, &self.quads) {
                    Ok(()) => {
                        let now = Instant::now();
                        let dt = clock.presented(now);
                        if let Some(dt) = dt {
                            self.onscreen.fps_frame((now - start).as_secs_f64(), dt);
                        }
                        stats.presented();
                        // The driver started: a few seconds of game images
                        // (boot, title) went out on it.
                        if self.vk.is_some()
                            && engine.frames() >= VK_STARTED_SECS * engine.vsync_hz() as u64
                        {
                            if let Some(vk) = self.vk.take() {
                                vk.started();
                            }
                        }
                        if let Some(r) = recorder.as_mut() {
                            r.presented(dt);
                        }
                        if let Some(h) = hint.as_mut() {
                            h.report(work);
                        } else if let Some(n) = hint_in.as_mut() {
                            *n -= 1;
                            if *n == 0 {
                                hint_in = None;
                                hint = crate::sched::Hint::new(Duration::from_secs_f64(
                                    engine.period(),
                                ));
                            }
                        }
                        work = Duration::ZERO;
                    }
                    Err(Skipped::Lost) => {
                        log::warn!("surface lost: making a new one");
                        self.presenter = None;
                    }
                    Err(_) => {}
                }
                stats.present += t.elapsed();
            } else if adv.wait > 0.0 {
                std::thread::sleep(Duration::from_secs_f64(adv.wait.min(0.002)));
            }
            stats.vsyncs += adv.vsyncs as u64;
            stats.report(&engine);
        }
    }
}

/// Frame pacing, logged every `PERF_LOG` seconds ([`Options::perf_log`]):
/// presents per second, the time between presents (mean, worst, how many
/// took longer than 1.5 game periods), the game's and the present's share,
/// and the engine's own `timing_report`.
struct Stats {
    every: Option<Duration>,
    /// Presents further apart than this count as slow.
    slow_after: Duration,
    since: Instant,
    vsyncs: u64,
    presents: u64,
    game: Duration,
    present: Duration,
    last_present: Option<Instant>,
    frame_max: Duration,
    slow: u32,
    /// The game's update counter and the pacer's catch-up VSyncs when the
    /// window started (game updates per second: the game's real speed).
    start_updates: Option<(u32, u64)>,
}

impl Stats {
    fn new(every: Option<Duration>, slow_after: Duration) -> Self {
        Self {
            every,
            slow_after,
            since: Instant::now(),
            vsyncs: 0,
            presents: 0,
            game: Duration::ZERO,
            present: Duration::ZERO,
            last_present: None,
            frame_max: Duration::ZERO,
            slow: 0,
            start_updates: None,
        }
    }

    /// `cAppMan +0x1c`, the game updates run (the main loop's count; with
    /// catch-up several per VSync), and the pacer's catch-up VSyncs.
    fn updates(engine: &Engine) -> Option<(u32, u64)> {
        let ram = ssx3_racemap::Ram::new(&engine.cpu().bus.ram);
        let app = ram.u32(0x004a_5b64).filter(|a| *a != 0)?;
        Some((ram.u32(app + 0x1c)?, engine.pacer().doubled))
    }

    /// Start over (after a pause: the gap is not a slow frame).
    fn restart(&mut self) {
        *self = Self::new(self.every, self.slow_after);
    }

    fn presented(&mut self) {
        let now = Instant::now();
        if let Some(last) = self.last_present {
            let dt = now - last;
            self.frame_max = self.frame_max.max(dt);
            if dt > self.slow_after {
                self.slow += 1;
            }
        }
        self.last_present = Some(now);
        self.presents += 1;
    }

    fn report(&mut self, engine: &Engine) {
        let Some(every) = self.every else { return };
        if self.start_updates.is_none() {
            self.start_updates = Self::updates(engine);
        }
        let elapsed = self.since.elapsed();
        if elapsed < every || self.vsyncs == 0 {
            return;
        }
        let s = elapsed.as_secs_f64();
        let updates = match (self.start_updates, Self::updates(engine)) {
            (Some((u0, d0)), Some((u1, d1))) => format!(
                "{:.1} game updates/s ({} catch-up VSyncs)",
                u1.wrapping_sub(u0) as f64 / s,
                d1 - d0
            ),
            _ => "game updates n/a".into(),
        };
        log::info!(
            "pacing: {:.1} fps, {:.2} ms/frame (worst {:.1} ms, {} over {:.1} ms); {:.1} VSyncs/s, {updates}; per VSync {:.2} ms game, {:.2} ms present; {}",
            self.presents as f64 / s,
            s * 1e3 / self.presents.max(1) as f64,
            self.frame_max.as_secs_f64() * 1e3,
            self.slow,
            self.slow_after.as_secs_f64() * 1e3,
            self.vsyncs as f64 / s,
            self.game.as_secs_f64() * 1e3 / self.vsyncs as f64,
            self.present.as_secs_f64() * 1e3 / self.vsyncs as f64,
            engine.status()
        );
        log::info!("timing: {}", engine.timing_report());
        self.restart();
    }
}
