//! The game's sound: an AAudio output stream the front end owns
//! (`Audio::Pull`).
//!
//! The engine mixes 48 kHz stereo i16 into a ring of at most ~200 ms
//! (`ssx3_engine::ssx3_audio`); with `Audio::Pull` it opens no device of its own. This
//! module opens a low-latency AAudio stream in the same format and drains the
//! ring from the stream's data callback (`ssx3_engine::ssx3_audio::pull_into`),
//! playing silence when it runs dry. Each callback also reports how much the
//! stream itself holds (`report_buffered`, the stream's buffer size), so the
//! engine's catch-up keeps the ring at the pacer's lead
//! (`ssx3/docs/frontends.md`, "Audio").
//!
//! cpal (the engine's `Audio::Device`) never reopens a stream that was
//! disconnected (headphones unplugged, a Bluetooth device gone, the audio
//! server restarting). Here a small supervisor thread (`ssx3-audio`) owns
//! the stream:
//!
//! - the stream's error callback (an AAudio thread, where the stream must
//!   not be closed) only tells the supervisor;
//! - the supervisor closes the dead stream and opens a new one, retrying with
//!   a growing delay (100 ms doubling to 5 s) while that fails;
//! - [`AudioOutput::set_running`] starts and pauses the stream with the
//!   game (the engine thread calls it on pause/resume);
//! - once a second it checks the stream's underruns and grows the buffer by
//!   a burst when there were new ones (a simple latency tuner).
//!
//! The engine thread never waits for any of this: opening a stream can take
//! a moment, and the game keeps running (silently) meanwhile.
//!
//! Testing the reopen path: a legacy (AudioTrack-backed) stream, as on the
//! emulator, survives an audioserver restart by itself, and only device
//! changes disconnect it. Creating the file [`REOPEN_TRIGGER`] in the cache
//! folder (`adb shell run-as <package> touch cache/ssx3-audio-reopen`) makes
//! the supervisor treat the stream as disconnected once.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use ndk::audio::{
    AudioCallbackResult, AudioContentType, AudioDirection, AudioError, AudioFormat,
    AudioPerformanceMode, AudioSharingMode, AudioStream, AudioStreamBuilder, AudioStreamState,
    AudioUsage,
};
use ssx3_engine::ssx3_audio as engine_audio;

/// What the supervisor is told.
enum Cmd {
    /// Play (the game runs) or not.
    Run(bool),
    /// The stream's error callback fired.
    Failed(AudioError),
}

/// The supervisor's handle (one per process, kept for its life).
pub struct AudioOutput {
    tx: Sender<Cmd>,
}

impl AudioOutput {
    /// Start the supervisor; the stream opens at once and stays paused until
    /// [`set_running`](Self::set_running)`(true)`. `cache_root`: where the
    /// test trigger [`REOPEN_TRIGGER`] is looked for.
    pub fn start(cache_root: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        let cb_tx = tx.clone();
        std::thread::Builder::new()
            .name("ssx3-audio".into())
            .spawn(move || Supervisor::new(cb_tx, cache_root.join(REOPEN_TRIGGER)).run(rx))
            .expect("spawn the audio thread");
        Self { tx }
    }

    /// Play while the game runs; pause the stream otherwise.
    pub fn set_running(&self, on: bool) {
        let _ = self.tx.send(Cmd::Run(on));
    }
}

/// The test trigger's file name, in the cache folder (module docs).
pub const REOPEN_TRIGGER: &str = "ssx3-audio-reopen";

/// Frames the data callback had to fill with silence (the game had nothing
/// queued) while the stream played.
static SILENT_FRAMES: AtomicU64 = AtomicU64::new(0);

/// Retry delays after a failed open.
const FIRST_RETRY: Duration = Duration::from_millis(100);
const MAX_RETRY: Duration = Duration::from_secs(5);
/// How often the stream's health is checked.
const CHECK_EVERY: Duration = Duration::from_secs(1);

struct Supervisor {
    /// For the stream's error callback.
    tx: Sender<Cmd>,
    stream: Option<AudioStream>,
    want_running: bool,
    /// When to try opening a stream again (None: now).
    retry_at: Option<Instant>,
    retry_delay: Duration,
    xruns: i32,
    opened: u32,
    trigger: PathBuf,
    silent_logged: u64,
    silent_at: Instant,
}

impl Supervisor {
    fn new(tx: Sender<Cmd>, trigger: PathBuf) -> Self {
        Self {
            tx,
            stream: None,
            want_running: false,
            retry_at: None,
            retry_delay: FIRST_RETRY,
            xruns: 0,
            opened: 0,
            trigger,
            silent_logged: 0,
            silent_at: Instant::now(),
        }
    }

    fn run(mut self, rx: Receiver<Cmd>) {
        let mut next_check = Instant::now() + CHECK_EVERY;
        loop {
            if self.stream.is_none() && self.retry_at.is_none_or(|t| Instant::now() >= t) {
                self.open();
            }
            let mut wake = next_check;
            if let (None, Some(t)) = (&self.stream, self.retry_at) {
                wake = wake.min(t);
            }
            match rx.recv_timeout(wake.saturating_duration_since(Instant::now())) {
                Ok(Cmd::Run(on)) => {
                    self.want_running = on;
                    self.apply();
                }
                Ok(Cmd::Failed(e)) => {
                    log::warn!("audio stream error: {e:?}: reopening");
                    self.close();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.close();
                    return;
                }
            }
            if Instant::now() >= next_check {
                next_check = Instant::now() + CHECK_EVERY;
                self.check();
            }
        }
    }

    fn open(&mut self) {
        match self.build() {
            Ok(s) => {
                self.opened += 1;
                log::info!(
                    "audio: AAudio stream {} Hz, {} ch, {:?}, {:?}, burst {} frames, buffer {}/{} frames{}",
                    s.sample_rate(),
                    s.channel_count(),
                    s.format(),
                    s.performance_mode(),
                    s.frames_per_burst(),
                    s.buffer_size_in_frames(),
                    s.buffer_capacity_in_frames(),
                    if self.opened > 1 { " (reopened)" } else { "" }
                );
                self.xruns = s.x_run_count();
                self.stream = Some(s);
                self.retry_at = None;
                self.retry_delay = FIRST_RETRY;
                self.apply();
            }
            Err(e) => {
                log::warn!(
                    "audio: cannot open an output stream ({e:?}); retrying in {:?}",
                    self.retry_delay
                );
                self.retry_at = Some(Instant::now() + self.retry_delay);
                self.retry_delay = (self.retry_delay * 2).min(MAX_RETRY);
            }
        }
    }

    fn build(&self) -> ndk::audio::Result<AudioStream> {
        let tx = self.tx.clone();
        AudioStreamBuilder::new()?
            .direction(AudioDirection::Output)
            .format(AudioFormat::PCM_I16)
            .channel_count(2)
            .sample_rate(engine_audio::RATE as i32)
            .performance_mode(AudioPerformanceMode::LowLatency)
            .sharing_mode(AudioSharingMode::Shared)
            .usage(AudioUsage::Game)
            .content_type(AudioContentType::Music)
            .data_callback(Box::new(|stream, data, frames| {
                let n = frames.max(0) as usize * 2;
                // SAFETY: AAudio hands a buffer of `frames` frames in the
                // stream's format (i16, 2 channels).
                let out = unsafe { std::slice::from_raw_parts_mut(data.cast::<i16>(), n) };
                let got = engine_audio::pull_into(out);
                out[got * 2..].fill(0);
                SILENT_FRAMES.fetch_add((n / 2 - got) as u64, Ordering::Relaxed);
                engine_audio::report_buffered(stream.buffer_size_in_frames().max(0) as usize);
                AudioCallbackResult::Continue
            }))
            .error_callback(Box::new(move |_stream, e| {
                // Not here: closing the stream from its own callback thread
                // is not allowed.
                let _ = tx.send(Cmd::Failed(e));
            }))
            .open_stream()
    }

    fn close(&mut self) {
        if let Some(s) = self.stream.take() {
            let _ = s.request_stop();
            drop(s);
            self.retry_at = Some(Instant::now() + self.retry_delay);
            self.retry_delay = (self.retry_delay * 2).min(MAX_RETRY);
        }
    }

    /// Start or pause the stream as wanted.
    fn apply(&mut self) {
        let Some(s) = &self.stream else { return };
        let state = s.state();
        let r = if self.want_running {
            match state {
                AudioStreamState::Started | AudioStreamState::Starting => Ok(()),
                _ => s.request_start(),
            }
        } else {
            match state {
                AudioStreamState::Started | AudioStreamState::Starting => s.request_pause(),
                _ => Ok(()),
            }
        };
        if let Err(e) = r {
            log::warn!(
                "audio: cannot {} the stream ({e:?}): reopening",
                if self.want_running { "start" } else { "pause" }
            );
            self.close();
        }
    }

    /// Reopen a disconnected stream; grow the buffer after underruns.
    fn check(&mut self) {
        let Some(s) = &self.stream else { return };
        let test = std::fs::remove_file(&self.trigger).is_ok();
        if test || s.state() == AudioStreamState::Disconnected {
            log::warn!(
                "audio: stream disconnected{}: reopening",
                if test { " (test trigger)" } else { "" }
            );
            self.close();
            // No delay for the first try after a plain disconnect.
            self.retry_at = None;
            return;
        }
        let xruns = s.x_run_count();
        if xruns > self.xruns && self.want_running {
            let size = s.buffer_size_in_frames();
            let want = size + s.frames_per_burst();
            if want <= s.buffer_capacity_in_frames() {
                if let Ok(got) = s.set_buffer_size_in_frames(want) {
                    log::info!(
                        "audio: {} underruns: buffer {size} -> {got} frames",
                        xruns - self.xruns
                    );
                }
            }
        }
        self.xruns = xruns;
        // Silence the game did not fill (it fell behind, or was paused or
        // suspended: the stream plays on briefly); logged at most every 10 s,
        // when it grew by a quarter second or more.
        let silent = SILENT_FRAMES.load(Ordering::Relaxed);
        if self.silent_at.elapsed() >= Duration::from_secs(10)
            && silent >= self.silent_logged + engine_audio::RATE as u64 / 4
        {
            self.silent_at = Instant::now();
            log::info!(
                "audio: {:.1} s of silence filled so far, {} device underruns",
                silent as f64 / engine_audio::RATE as f64,
                xruns
            );
            self.silent_logged = silent;
        }
    }
}
