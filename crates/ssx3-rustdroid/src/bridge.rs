//! JNI calls from the Kotlin side (`NativeBridge.kt`).
//!
//! NativeActivity talks to Rust through its own C callbacks
//! (android-activity); everything else the Kotlin activities know comes in
//! here, as plain values the engine thread picks up when it is ready:
//!
//! | Kotlin (`NativeBridge`) | Who calls it | Rust side |
//! | --- | --- | --- |
//! | `setDiscFd(fd)` | `SsxActivity.onCreate`, before the native code starts | the picked disc image ([`take_disc`]): the engine reads it in place ([`crate::iso_source`]) |
//! | `setAudioFocus(has)` | `SsxActivity`'s `AudioManager` focus listener | [`audio_focus`]: `Engine::audio_suspend` / `audio_resume` |
//! | `setPaused(paused)` | `SsxActivity`'s menu panel opening and closing | [`paused`]: the engine thread stops running and showing the game, as in the background |
//! | `setDisplayHz(hz)` | `SsxActivity`'s display listener (the mode actually in use) | [`take_display_hz`]: `Engine::set_display_hz` |
//! | `setDisplayMaxHz(hz)` | `SsxActivity.onCreate`, before the native code starts (the fastest mode the app can get) | [`display_max_hz`]: the frame rate's fallback ([`crate::settings::frame_rate`]) |
//! | `frameRate()` | `SsxActivity`, a few seconds after start | the frame rate decided before boot ([`set_frame_rate`]; 0 until then) |
//! | `validateDisc(fd)` | the launcher's import check, on a background thread | [`crate::iso9660::validate`], answered as `key=value` lines |
//!
//! The library is loaded into the launcher's process too (for
//! `validateDisc`); nothing runs there but that function.

use std::fs::File;
use std::os::fd::{BorrowedFd, RawFd};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;

use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jfloat, jint};
use jni::EnvUnowned;

use crate::iso_source::SharedImage;

static DISC: Mutex<Option<SharedImage>> = Mutex::new(None);
/// The engine has taken the disc (it has booted): later descriptors are
/// closed at once.
static DISC_TAKEN: AtomicBool = AtomicBool::new(false);

/// The picked disc image handed over by `SsxActivity`, if any (the engine
/// thread, once, before booting).
pub fn take_disc() -> Option<SharedImage> {
    let mut d = DISC.lock().unwrap_or_else(|e| e.into_inner());
    DISC_TAKEN.store(true, Ordering::SeqCst);
    d.take()
}

/// The in-game menu panel is open: the game is paused (`NativeBridge.setPaused`).
static PAUSED: AtomicBool = AtomicBool::new(false);

/// Whether the menu panel has the game paused.
pub fn paused() -> bool {
    PAUSED.load(Ordering::Relaxed)
}

/// `NativeBridge.setPaused(paused)`.
#[no_mangle]
pub extern "system" fn Java_io_github_stedmana_ssx3rustdroid_NativeBridge_setPaused<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    paused: jboolean,
) {
    PAUSED.store(paused, Ordering::Relaxed);
}

/// Audio focus: 0 never told (counts as held), 1 held, 2 lost.
static FOCUS: AtomicU8 = AtomicU8::new(0);

/// Whether the app holds the audio focus.
pub fn audio_focus() -> bool {
    FOCUS.load(Ordering::Relaxed) != 2
}

static DISPLAY_HZ: AtomicU32 = AtomicU32::new(0);
static DISPLAY_HZ_SEQ: AtomicU64 = AtomicU64::new(0);

/// The display's refresh rate when it changed since the last call.
pub fn take_display_hz(seen: &mut u64) -> Option<f32> {
    let seq = DISPLAY_HZ_SEQ.load(Ordering::Acquire);
    if seq == *seen {
        return None;
    }
    *seen = seq;
    Some(f32::from_bits(DISPLAY_HZ.load(Ordering::Relaxed))).filter(|hz| *hz > 0.0)
}

/// `NativeBridge.setDiscFd(fd)`: take ownership of `fd` (a detached
/// `ParcelFileDescriptor`). True when it is a usable disc image (seekable,
/// ISO 9660); false when it was refused (and closed): the game then looks
/// for an image file instead.
#[no_mangle]
pub extern "system" fn Java_io_github_stedmana_ssx3rustdroid_NativeBridge_setDiscFd<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    fd: jint,
) -> jboolean {
    crate::logging::init_once();
    if DISC_TAKEN.load(Ordering::SeqCst) {
        // A recreated Activity in a process whose engine already runs.
        log::info!("disc descriptor {fd}: the game is already running, closing it");
        if fd >= 0 {
            // SAFETY: we own the detached descriptor.
            drop(unsafe { <File as std::os::fd::FromRawFd>::from_raw_fd(fd) });
        }
        return true;
    }
    match SharedImage::from_fd(fd) {
        Ok(img) => {
            log::info!(
                "disc image from the picked document (fd {fd}, {} bytes)",
                img.len()
            );
            *DISC.lock().unwrap_or_else(|e| e.into_inner()) = Some(img);
            true
        }
        Err(e) => {
            log::warn!("the picked disc image cannot be read in place (fd {fd}): {e}");
            false
        }
    }
}

/// `NativeBridge.setAudioFocus(has)`.
#[no_mangle]
pub extern "system" fn Java_io_github_stedmana_ssx3rustdroid_NativeBridge_setAudioFocus<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    has: jboolean,
) {
    FOCUS.store(if has { 1 } else { 2 }, Ordering::Relaxed);
}

/// `NativeBridge.setDisplayHz(hz)`.
#[no_mangle]
pub extern "system" fn Java_io_github_stedmana_ssx3rustdroid_NativeBridge_setDisplayHz<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    hz: jfloat,
) {
    DISPLAY_HZ.store(hz.to_bits(), Ordering::Relaxed);
    DISPLAY_HZ_SEQ.fetch_add(1, Ordering::Release);
}

/// Wait (at most `timeout`) until `SsxActivity` reports the display at
/// `hz` or faster; the rate last reported (`None`: none yet). For the frame
/// rate, fixed at boot: the system may refuse the app's display mode
/// request (a peak refresh rate setting, a vendor policy), and only the mode
/// that takes effect tells.
pub fn wait_display_hz(hz: f32, timeout: std::time::Duration) -> Option<f32> {
    let until = std::time::Instant::now() + timeout;
    loop {
        let now = Some(f32::from_bits(DISPLAY_HZ.load(Ordering::Relaxed))).filter(|r| *r > 0.0);
        if now.is_some_and(|r| r >= hz) || std::time::Instant::now() >= until {
            return now;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

static FRAME_RATE: AtomicU32 = AtomicU32::new(0);

/// The frame rate the game runs at, once decided before boot
/// ([`crate::settings::frame_rate`]).
pub fn set_frame_rate(hz: u32) {
    FRAME_RATE.store(hz, Ordering::Relaxed);
}

/// `NativeBridge.frameRate()`: the frame rate the game runs at (0: not
/// decided yet). `SsxActivity` asks the display for it and says so when it
/// is lower than the settings ask for.
#[no_mangle]
pub extern "system" fn Java_io_github_stedmana_ssx3rustdroid_NativeBridge_frameRate<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
) -> jint {
    FRAME_RATE.load(Ordering::Relaxed) as jint
}

static DISPLAY_MAX_HZ: AtomicU32 = AtomicU32::new(0);

/// The fastest refresh rate the game's display can be switched to, as
/// `SsxActivity` worked it out before the native code started (`None`: not
/// told).
pub fn display_max_hz() -> Option<f32> {
    Some(f32::from_bits(DISPLAY_MAX_HZ.load(Ordering::Relaxed))).filter(|hz| *hz > 0.0)
}

/// `NativeBridge.setDisplayMaxHz(hz)`.
#[no_mangle]
pub extern "system" fn Java_io_github_stedmana_ssx3rustdroid_NativeBridge_setDisplayMaxHz<
    'local,
>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    hz: jfloat,
) {
    DISPLAY_MAX_HZ.store(hz.to_bits(), Ordering::Relaxed);
}

/// `NativeBridge.validateDisc(fd)`: check the image behind `fd` (borrowed:
/// the caller keeps and closes it). Answers `key=value` lines: `code`,
/// `ok`, `seekable`, `size`, `message`, and when found `volume`, `boot`,
/// `sha256` ([`crate::iso9660::Report::to_text`]).
#[no_mangle]
pub extern "system" fn Java_io_github_stedmana_ssx3rustdroid_NativeBridge_validateDisc<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    fd: jint,
) -> JString<'local> {
    crate::logging::init_once();
    let text = validate_fd(fd);
    env.with_env(|env| JString::from_str(env, text))
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

fn validate_fd(fd: RawFd) -> String {
    let file = if fd >= 0 {
        // SAFETY: the caller keeps `fd` open for the duration of this call.
        unsafe { BorrowedFd::borrow_raw(fd) }
            .try_clone_to_owned()
            .map(File::from)
    } else {
        Err(std::io::Error::from(std::io::ErrorKind::InvalidInput))
    };
    let t = std::time::Instant::now();
    let text = match file.and_then(SharedImage::open_raw) {
        Ok(img) => {
            let report = crate::iso9660::validate(&mut img.reader());
            format!("{}seekable=1\n", report.to_text())
        }
        Err(e) => format!(
            "code=not_seekable\nok=0\nseekable=0\nsize=0\nmessage=This file cannot be read in \
             place ({e}). Copy it into the app instead.\n"
        ),
    };
    log::info!(
        "disc check in {:.0} ms: {}",
        t.elapsed().as_secs_f64() * 1e3,
        text.replace('\n', "; ")
    );
    text
}

// --- Packing the disc into app storage (the launcher's process). ------------------------------

/// The pack build's progress in permille (scanning, then writing), and its
/// cancel flag.
static PACK_PROGRESS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
static PACK_CANCEL: AtomicBool = AtomicBool::new(false);

/// `NativeBridge.packDisc(fd, out)`: pack the disc image behind `fd`
/// (borrowed) into the file `out` and check the result. Empty on success,
/// else why it failed; `out` is then left for the caller to remove.
#[no_mangle]
pub extern "system" fn Java_io_github_stedmana_ssx3rustdroid_NativeBridge_packDisc<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    fd: jint,
    out: JString<'local>,
) -> JString<'local> {
    crate::logging::init_once();
    env.with_env(|env| {
        let out = out.try_to_string(env)?;
        let error = pack(fd, std::path::Path::new(&out))
            .err()
            .map_or_else(String::new, |e| e.to_string());
        JString::from_str(env, error)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

/// `NativeBridge.packProgress()`: 0 to 1000.
#[no_mangle]
pub extern "system" fn Java_io_github_stedmana_ssx3rustdroid_NativeBridge_packProgress<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
) -> jint {
    PACK_PROGRESS.load(Ordering::Relaxed)
}

/// `NativeBridge.setPackCancel(cancel)`: stop a running pack build (false
/// before starting one).
#[no_mangle]
pub extern "system" fn Java_io_github_stedmana_ssx3rustdroid_NativeBridge_setPackCancel<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    cancel: jboolean,
) {
    PACK_CANCEL.store(cancel, Ordering::Relaxed);
}

/// The pack read back, for the same check as an imported image.
struct PackReader(ssx3_engine::ssx3_core::pack::Pack);

impl crate::iso9660::ReadAt for PackReader {
    fn len(&self) -> u64 {
        ssx3_engine::ssx3_core::iso::Source::len(&self.0)
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        ssx3_engine::ssx3_core::iso::Source::read_at(&mut self.0, off, buf)
    }
}

fn pack(fd: RawFd, out: &std::path::Path) -> std::io::Result<()> {
    use ssx3_engine::ssx3_core::pack::{BuildOptions, BuildPhase, Pack};
    if fd < 0 {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
    }
    // SAFETY: the caller keeps `fd` open for the duration of this call.
    let file = File::from(unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned()?);
    let mut source = SharedImage::open_raw(file)?.reader();
    PACK_PROGRESS.store(0, Ordering::Relaxed);
    let t = std::time::Instant::now();
    let progress = |phase, done: u64, total: u64| {
        let half = (done * 500 / total.max(1)) as i32;
        let base = if phase == BuildPhase::Write { 500 } else { 0 };
        PACK_PROGRESS.store(base + half, Ordering::Relaxed);
    };
    let cancel = || PACK_CANCEL.load(Ordering::Relaxed);
    let mut file = File::create(out)?;
    let report = Pack::build(
        &mut source,
        &mut file,
        &BuildOptions {
            progress: Some(&progress),
            should_cancel: Some(&cancel),
        },
    )?;
    file.sync_all()?;
    let check = crate::iso9660::validate(&mut PackReader(Pack::open_at(out, 0)?));
    if !check.ok() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            check.message(),
        ));
    }
    log::info!(
        "packed the disc in {:.0} s: {} of {} bytes kept",
        t.elapsed().as_secs_f64(),
        report.kept_bytes,
        u64::from(report.sectors) * 2048
    );
    Ok(())
}
