//! `ssx3-headless-android`: SSX 3 without a window, for an Android device over
//! `adb` (and for the host, to check this runner against the desktop one).
//!
//! It is the desktop `ssx3-headless` (ssx3-decomp `crates/ssx3/src/headless.rs`)
//! on `ssx3-engine` alone: the desktop crate brings winit and gilrs, which
//! Android does not need. The deterministic part (boot, scripted input, one
//! [`Engine::step`](ssx3_engine::Engine::step) per frame, the RAM dump at
//! exit) is the same code, so a race run here must leave EE RAM byte for byte
//! as the desktop runner leaves it (milestone M1, `docs/m1-headless.md`).
//!
//! ```text
//! ssx3-headless-android [FRAMES] [--shot-every N]
//!                       [--data-root DIR] [--save-root DIR] [--cache-root DIR]
//! ```
//!
//! - `FRAMES` (default 300): VSyncs to run; `--shot-every N` writes a PNG of
//!   the renderer's image every N frames into `SSX3_SHOTS`.
//! - Settings come from the environment (`EnvSettings`), as on the desktop:
//!   `SSX3_ISO`, `SSX3_MEMCARD`, `SSX3_EVENT`, `SSX3_RIDER`, `SSX3_INPUT`
//!   ([`script`]), `SSX3_RAM_DUMP`, `SSX3_SHOTS`, `SSX3_BENCH`, ...
//! - Roots ([`options`]): `--data-root` / `SSX3_DATA_ROOT` (disc image,
//!   `orig/`, packs), `--save-root` / `SSX3_SAVE_ROOT` (memory card, dumps),
//!   `--cache-root` / `SSX3_CACHE_ROOT` (pipeline cache). The engine's own
//!   default is the checkout it was built from (`repo_root()`, baked in at
//!   compile time), which does not exist on a phone; so on Android each
//!   unset root defaults to the executable's folder (saves and cache in
//!   `saves/` and `cache/` under it). On the host, unset roots keep the
//!   engine's defaults, exactly as the desktop runner.
//!
//! The game runs on a thread of its own with a 64 MiB stack (the frame driver,
//! guest token 0, runs on the caller's stack; Android's main thread has 8 MiB
//! and the desktop's is set by its linker), as the Android app will.

/// The Rust allocator: mimalloc instead of Android's scudo (feature
/// `mimalloc`, on by default; docs/m7-gpu-bezier-alloc.md).
#[cfg(all(target_os = "android", feature = "mimalloc"))]
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod options;
mod png;
mod racemap;
mod run;
mod script;
mod slewprobe;

/// Stack of the engine thread.
const ENGINE_STACK: usize = 64 << 20;

fn main() {
    let opts = options::Options::from_env_and_args(std::env::args().collect());
    let engine = std::thread::Builder::new()
        .name("ssx3-engine".into())
        .stack_size(ENGINE_STACK)
        .spawn(move || run::run(opts))
        .expect("spawn the engine thread");
    if engine.join().is_err() {
        eprintln!("ssx3-headless-android: the engine thread panicked");
        std::process::exit(101);
    }
}
