//! The companion screen: a second display (the AYN Thor's bottom screen)
//! showing the touch pad, fed from Kotlin over JNI.
//!
//! `SsxActivity` puts an `android.app.Presentation` holding a `SurfaceView`
//! on a presentation display (`CompanionScreen.kt`, `docs/dual-screen.md`).
//! Its surface and its touches come here through the `Native` Kotlin object:
//!
//! - `Native.companionSurface(surface)` from `surfaceChanged` offers the
//!   surface's `ANativeWindow` in [`Companion::slot`], a second
//!   [`WindowSlot`] next to the main window's; `companionSurface(null)` from
//!   `surfaceDestroyed` revokes it and blocks until the engine thread has
//!   dropped its `wgpu::Surface` (the same protocol as the main window).
//! - `companionTouchBegin()`, `companionTouch(id, x, y)` for each pointer
//!   down, `companionTouchEnd()`: one touch event's pointers. The engine
//!   thread takes them in order ([`Companion::take_touches`]).
//!
//! The engine thread draws the pad with its own device on that surface
//! ([`crate::present::Presenter`], non-blocking presents), so both screens
//! share one renderer and one touch-pad implementation
//! ([`crate::onscreen`]).
//!
//! This state is process-wide (a static), because Kotlin may call before the
//! first `android_main` has started the game.

use std::ffi::c_void;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use jni::sys::{jclass, jfloat, jint, jobject, JNIEnv};
use ndk::native_window::NativeWindow;

use crate::engine_thread::{Game, Msg};
use crate::input::touch::Touch;
use crate::window::WindowSlot;

/// How long `surfaceDestroyed` waits for the engine thread to let go.
const REVOKE_TIMEOUT: Duration = Duration::from_secs(3);

/// Touch events not taken yet beyond this are dropped (the engine thread is
/// not running: paused, booting).
const MAX_QUEUED: usize = 64;

/// The companion screen's surface and touches.
pub struct Companion {
    pub slot: Arc<WindowSlot<NativeWindow>>,
    touches: Mutex<Touches>,
}

#[derive(Default)]
struct Touches {
    /// The event being received.
    building: Vec<Touch>,
    /// Complete events, oldest first.
    queue: Vec<Vec<Touch>>,
}

/// The process's companion state.
pub fn get() -> &'static Companion {
    static C: LazyLock<Companion> = LazyLock::new(|| Companion {
        slot: WindowSlot::new(),
        touches: Mutex::new(Touches::default()),
    });
    &C
}

impl Companion {
    fn touches(&self) -> std::sync::MutexGuard<'_, Touches> {
        self.touches.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The touch events received since the last call, oldest first: each is
    /// the set of pointers down after it.
    pub fn take_touches(&self) -> Vec<Vec<Touch>> {
        std::mem::take(&mut self.touches().queue)
    }
}

fn wake_engine() {
    if let Some(game) = Game::try_get() {
        game.send(Msg::Window);
    }
}

/// `Native.companionSurface(Surface?)`: the companion surface was created or
/// changed (non-null), or is being destroyed (null: blocks until released).
#[no_mangle]
pub extern "system" fn Java_io_github_stedmana_ssx3rustdroid_Native_companionSurface(
    env: *mut JNIEnv,
    _class: jclass,
    surface: jobject,
) {
    let c = get();
    if surface.is_null() {
        wake_engine();
        if c.slot.revoke(REVOKE_TIMEOUT) {
            log::info!("companion surface released");
        } else {
            log::warn!("the engine thread kept the companion surface past {REVOKE_TIMEOUT:?}");
        }
        c.touches().queue.push(Vec::new());
        return;
    }
    // SAFETY: called by the JVM with a valid env and a local reference to an
    // `android.view.Surface`; `from_surface` acquires its own reference to
    // the ANativeWindow.
    let window = unsafe { NativeWindow::from_surface(env.cast::<c_void>().cast(), surface.cast()) };
    match window {
        Some(w) => {
            log::info!("companion surface {}x{}", w.width(), w.height());
            c.slot.offer(w);
            wake_engine();
        }
        None => log::warn!("companion surface: no ANativeWindow"),
    }
}

/// `Native.companionTouchBegin()`: a touch event's pointers follow.
#[no_mangle]
pub extern "system" fn Java_io_github_stedmana_ssx3rustdroid_Native_companionTouchBegin(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    get().touches().building.clear();
}

/// `Native.companionTouch(id, x, y)`: one pointer that is down, in surface
/// pixels.
#[no_mangle]
pub extern "system" fn Java_io_github_stedmana_ssx3rustdroid_Native_companionTouch(
    _env: *mut JNIEnv,
    _class: jclass,
    id: jint,
    x: jfloat,
    y: jfloat,
) {
    get().touches().building.push(Touch { id, x, y });
}

/// `Native.companionTouchEnd()`: the event is complete.
#[no_mangle]
pub extern "system" fn Java_io_github_stedmana_ssx3rustdroid_Native_companionTouchEnd(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    let mut t = get().touches();
    let event = std::mem::take(&mut t.building);
    if t.queue.len() >= MAX_QUEUED {
        t.queue.remove(0);
    }
    t.queue.push(event);
}
