//! Logcat: the `log` crate, the engine's `eprintln!`s and panics.
//!
//! - `log` records go to logcat under the tag `ssx3` (wgpu's under their
//!   module names), via android_logger.
//! - The engine and the game print with `eprintln!` (hundreds of calls).
//!   Android drops a process's stdout and stderr, but android-activity
//!   already redirects both to logcat (tag `RustStdoutStderr`) when the
//!   Activity is created, so nothing more is needed here.
//! - A panic is logged with its thread and a backtrace (tag `ssx3-panic`)
//!   before unwinding continues as usual (the game catches some on purpose).

use std::sync::OnceLock;

/// Set up logging and the panic hook, once per process.
pub fn init_once() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("ssx3")
                .with_filter(
                    android_logger::FilterBuilder::new()
                        .parse("info,wgpu_core=warn,wgpu_hal=warn,naga=warn")
                        .build(),
                ),
        );
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let thread = std::thread::current();
            let name = thread.name().unwrap_or("<unnamed>");
            let msg = info
                .payload()
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
                .unwrap_or("<non-string payload>");
            let at = info
                .location()
                .map(|l| format!("{}:{}", l.file(), l.line()))
                .unwrap_or_default();
            let bt = std::backtrace::Backtrace::force_capture();
            log::error!(target: "ssx3-panic", "thread '{name}' panicked at {at}: {msg}\n{bt}");
            default(info);
        }));
        log::info!(
            "ssx3-rustdroid {} (pid {})",
            env!("CARGO_PKG_VERSION"),
            std::process::id()
        );
    });
}
