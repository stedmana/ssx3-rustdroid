//! SSX 3 on Android: the NativeActivity front end around `ssx3-engine`.
//!
//! The game ([`ssx3-decomp`](https://github.com/andersfischernielsen/ssx3-decomp),
//! the `ssx3/` submodule) is a library with a small front-end API
//! (`ssx3/docs/frontends.md`). This crate is the Android shell around it:
//!
//! - **Process model.** The game runs in its own `:game` process
//!   (`SsxActivity`, a Kotlin subclass of `android.app.NativeActivity`). The
//!   engine boots **once per process** (its settings, paths and guest-thread
//!   state are process-wide), so it lives on one dedicated thread
//!   ([`engine_thread`]) for the life of the process. Each `android_main` call
//!   (one per Activity instance) is only a *session pump* ([`session`]) that
//!   turns Activity events into messages for that thread.
//! - **Surfaces.** The wgpu instance, adapter and device are the engine's own
//!   (`ssx3_ps2::gpu::context()`), created once. Only the `wgpu::Surface` comes
//!   and goes with the Activity's window; the handoff ([`window`]) guarantees
//!   the surface is dropped before `onNativeWindowDestroyed` returns.
//! - **Presenting** ([`present`]): every display refresh the engine thread runs
//!   the VSyncs that are due (`Engine::advance`) and blits the renderer's image
//!   (`Renderer::present_view`) to the surface. The engine renders at the
//!   surface's size and widens the game's view to its aspect
//!   (`Engine::set_surface_size`), so the game fills a 16:9 or 20:9 screen.
//! - **Input** ([`input`]): gamepad buttons, sticks, hats and triggers from
//!   NativeActivity key and motion events, plus a keyboard fallback with the
//!   desktop bindings, merged into PS2 pad 1 with the touch controls.
//! - **Touch controls** ([`onscreen`], [`input::touch`], [`ui`],
//!   [`overlay`]): a virtual pad drawn in Rust over the game on the same
//!   present pass, hidden while a gamepad is used; on a device with a second
//!   screen (AYN Thor), the pad goes there instead ([`companion`]).
//! - **FPS readout** ([`fps`], `RUSTDROID_FPS`): the main screen's frame
//!   rate, 1% low and frame time from present timestamps, drawn the same
//!   way in a corner (clear of the touch controls) or on the second screen.
//! - **Data** ([`paths`], [`settings`]): the disc image in the app's external
//!   files folder (`/sdcard/Android/data/<package>/files/SSX 3 (USA).iso`),
//!   saves and `settings.cfg` in internal storage, compiled pipelines in the
//!   cache folder.
//!
//! On the host this crate builds without any of that (only the
//! platform-independent modules), so its unit tests run anywhere.

/// The Rust allocator: mimalloc instead of Android's scudo (feature
/// `mimalloc`, on by default; docs/m7-gpu-bezier-alloc.md).
#[cfg(all(target_os = "android", feature = "mimalloc"))]
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub mod fps;
pub mod input;
pub mod map;
pub mod numbers;
pub mod onscreen;
pub mod options;
pub mod settings;
pub mod ui;
pub mod window;

/// Where the image goes inside the surface.
pub mod fit {
    /// The largest box of aspect `a` (width / height) in `w`×`h`, centred:
    /// `(x, y, width, height)` in pixels. Without an aspect (`a <= 0`), the
    /// whole surface.
    pub fn centred(w: u32, h: u32, a: f32) -> (f32, f32, f32, f32) {
        let (w, h) = (w.max(1) as f32, h.max(1) as f32);
        if a <= 0.0 || !a.is_finite() {
            return (0.0, 0.0, w, h);
        }
        let (bw, bh) = if w / h > a { (h * a, h) } else { (w, w / a) };
        let (bw, bh) = (bw.round().min(w), bh.round().min(h));
        (((w - bw) / 2.0).floor(), ((h - bh) / 2.0).floor(), bw, bh)
    }

    #[cfg(test)]
    mod tests {
        use super::centred;

        #[test]
        fn fills_a_matching_surface() {
            assert_eq!(
                centred(1920, 1080, 1920.0 / 1080.0),
                (0.0, 0.0, 1920.0, 1080.0)
            );
            assert_eq!(centred(1920, 1080, 0.0), (0.0, 0.0, 1920.0, 1080.0));
        }

        #[test]
        fn pillarboxes_4_3_on_a_wide_screen() {
            assert_eq!(centred(1920, 1080, 4.0 / 3.0), (240.0, 0.0, 1440.0, 1080.0));
        }

        #[test]
        fn letterboxes_on_a_tall_screen() {
            assert_eq!(centred(1080, 1080, 16.0 / 9.0), (0.0, 236.0, 1080.0, 608.0));
        }
    }
}

pub mod paths;

// M7: custom Vulkan drivers (Mesa Turnip through libadrenotools).
pub mod vkdriver;

// M4: disc import (ISO 9660 check, the picked image as a descriptor).
pub mod iso9660;
pub mod iso_source;
pub mod sha256;

// M4: the AAudio output (Audio::Pull) and the JNI calls from the Kotlin
// activities (disc descriptor, audio focus, display rate, disc check).
#[cfg(target_os = "android")]
pub mod audio;
#[cfg(target_os = "android")]
pub mod bridge;

#[cfg(target_os = "android")]
pub mod companion;
#[cfg(target_os = "android")]
pub mod engine_thread;
#[cfg(target_os = "android")]
pub mod framegen;
#[cfg(target_os = "android")]
mod logging;
#[cfg(target_os = "android")]
pub mod overlay;
#[cfg(target_os = "android")]
pub mod perf;
#[cfg(target_os = "android")]
pub mod present;
#[cfg(target_os = "android")]
pub mod sched;
#[cfg(target_os = "android")]
pub mod session;

/// The NativeActivity entry point (android-activity calls it on a thread of
/// its own once per Activity instance). The first call sets up logging and
/// starts the engine thread; every call then pumps that Activity's events
/// until it is destroyed.
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    logging::init_once();
    let game = engine_thread::Game::get_or_start(&app);
    session::run(app, game);
}
