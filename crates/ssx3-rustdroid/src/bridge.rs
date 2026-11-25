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
