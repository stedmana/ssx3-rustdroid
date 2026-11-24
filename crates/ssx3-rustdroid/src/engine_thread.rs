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

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use android_activity::AndroidApp;
use ndk::native_window::NativeWindow;
use ssx3_engine::ssx3_ps2::gpu::{self, GpuContext};
use ssx3_engine::{Audio, Engine, EngineConfig};

use crate::input::{PadState, PressLatch};
use crate::paths::AppPaths;
use crate::present::{Presenter, Skipped};
use crate::settings::Settings;
use crate::window::WindowSlot;

/// Stack of the engine thread.
pub const STACK: usize = 64 << 20;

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
    /// Pad 1's state.
    Pad(PadState),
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

impl Game {
    /// The game of this process: started by the first call (paths from this
    /// Activity), the same one afterwards.
    pub fn get_or_start(app: &AndroidApp) -> &'static Game {
        static GAME: OnceLock<Game> = OnceLock::new();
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
    let mut runner = Runner::new(rx, slot);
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
        None => paths.find_iso(iso_override.as_deref()),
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
    settings
        .defaults()
        .insert("SSX3_ISO".into(), iso.display().to_string());
    // Movies are skipped unless SSX3_SKIP_MOVIES=0 (settings.cfg).
    let t0 = Instant::now();
    let mut engine = Engine::boot(EngineConfig {
        data_root: Some(paths.data_root.clone()),
        save_root: Some(paths.save_root.clone()),
        cache_root: Some(paths.cache_root.clone()),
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
    if ssx3_engine::ssx3_iop::audio::output() == ssx3_engine::ssx3_iop::audio::Output::Pull {
        runner.audio = Some(crate::audio::AudioOutput::start(paths.cache_root.clone()));
    } else {
        log::info!(
            "audio: {:?} (SSX3_AUDIO)",
            ssx3_engine::ssx3_iop::audio::output()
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
    resumed: bool,
    pad: PadState,
    latch: PressLatch,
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
}

impl Runner {
    fn new(rx: Receiver<Msg>, slot: Arc<WindowSlot<NativeWindow>>) -> Self {
        Self {
            rx,
            slot,
            ctx: None,
            presenter: None,
            failed: None,
            resumed: false,
            pad: PadState::default(),
            latch: PressLatch::default(),
            display_hz: None,
            quit: None,
            sized: false,
            audio: None,
            audio_on: false,
            focus: true,
            hz_seen: 0,
        }
    }

    /// There is a surface and the Activity is in the foreground.
    fn showing(&self) -> bool {
        self.resumed && self.presenter.is_some()
    }

    /// Take the messages: wait for one first if nothing is showing. False
    /// when the session side is gone for good.
    fn take_messages(&mut self, frame: u64) -> bool {
        if !self.showing() {
            match self.rx.recv_timeout(Duration::from_millis(250)) {
                Ok(m) => self.handle(m, frame),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
        while let Ok(m) = self.rx.try_recv() {
            self.handle(m, frame);
        }
        true
    }

    fn handle(&mut self, m: Msg, frame: u64) {
        match m {
            // Followed in `follow_window`.
            Msg::Window | Msg::Resized => {}
            Msg::Resumed(r) => self.resumed = r,
            Msg::DisplayHz(hz) => self.display_hz = Some(hz),
            Msg::Pad(p) => {
                self.latch.update(p.buttons, frame);
                self.pad = p;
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
        match Presenter::new(ctx, window, lease) {
            Ok(p) => {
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
                    if let Err(Skipped::Lost) = p.present(None, clear) {
                        self.presenter = None;
                    }
                }
            }
            if self.showing() {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    /// Run the game.
    fn play(&mut self, mut engine: Engine) {
        let start = Instant::now();
        let mut stats = Stats::new();
        let mut halted = false;
        loop {
            if !self.take_messages(engine.frames()) {
                return;
            }
            if let Some(ack) = self.quit.take() {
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
                    if locked { ", locked to the display" } else { "" }
                );
            }
            self.follow_window();
            if let Some(p) = self.presenter.as_mut() {
                let resized = p.follow_window();
                if resized.is_some() || !self.sized {
                    let (w, h) = p.size();
                    engine.set_surface_size(w, h);
                    self.sized = true;
                    log::info!("rendering for a {w}x{h} surface (aspect box {:?})", engine.aspect_box());
                }
            }
            // Paused while hidden: no game time passes, the sound is silent
            // (and the stream paused).
            if self.showing() == engine.paused() {
                if self.showing() {
                    log::info!("resume");
                    engine.resume();
                } else {
                    log::info!("pause");
                    engine.pause();
                    self.latch = PressLatch::default();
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
                continue;
            }
            if halted {
                let p = self.presenter.as_mut().unwrap();
                let _ = p.present(None, colour::STOPPED);
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            let frame = engine.frames();
            engine.set_pad(0, self.latch.buttons(frame));
            engine.set_sticks(0, self.pad.sticks);
            let t = Instant::now();
            let adv = engine.advance(start.elapsed().as_secs_f64());
            stats.game += t.elapsed();
            if !adv.alive {
                log::error!("the game halted: {:?}", engine.halted());
                halted = true;
                continue;
            }
            if adv.present {
                let image = engine.renderer().and_then(|r| r.present_view());
                let p = self.presenter.as_mut().unwrap();
                let t = Instant::now();
                match p.present(image.as_ref(), colour::BLACK) {
                    Ok(()) => stats.presents += 1,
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

/// Periodic log lines (every ~10 s of game time).
struct Stats {
    since: Instant,
    vsyncs: u64,
    presents: u64,
    game: Duration,
    present: Duration,
}

impl Stats {
    const EVERY: u64 = 600;

    fn new() -> Self {
        Self {
            since: Instant::now(),
            vsyncs: 0,
            presents: 0,
            game: Duration::ZERO,
            present: Duration::ZERO,
        }
    }

    fn report(&mut self, engine: &Engine) {
        if self.vsyncs < Self::EVERY {
            return;
        }
        let s = self.since.elapsed().as_secs_f64().max(1e-6);
        log::info!(
            "{:.1} VSyncs/s, {:.1} presents/s; per VSync {:.2} ms game, {:.2} ms present; {}",
            self.vsyncs as f64 / s,
            self.presents as f64 / s,
            self.game.as_secs_f64() * 1e3 / self.vsyncs as f64,
            self.present.as_secs_f64() * 1e3 / self.vsyncs.max(1) as f64,
            engine.status()
        );
        log::info!("timing: {}", engine.timing_report());
        *self = Self::new();
    }
}
