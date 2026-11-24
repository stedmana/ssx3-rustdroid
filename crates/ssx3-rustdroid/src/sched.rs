//! Where the game's threads run, and the ADPF performance hint session.
//!
//! - **Placement** (`RUSTDROID_AFFINITY`, [`Affinity`]): CPU masks for the
//!   engine thread (the game: the generated EE code, the frame sink) and the
//!   renderer's threads. The engine starts those itself (`ssx3-gfx`,
//!   `ssx3-gfx-depth`, `ssx3-frame-build`), so the [`Monitor`] thread finds
//!   them by name in `/proc/self/task`, and it sets the masks again whenever
//!   the system resets them (a cpuset move). Threads inherit their creator's
//!   mask, and Rust's `available_parallelism` follows the calling thread's
//!   mask, so the renderer's per-frame VU1 workers (scoped threads of
//!   `ssx3-gfx`) land on the same CPUs, as many as there are.
//! - **ADPF** (`RUSTDROID_ADPF`, [`Hint`]): an `APerformanceHint` session
//!   (NDK, API 33; loaded at run time since minSdk is 29) for the engine and
//!   render threads with the game's frame time as the target, told each
//!   image's game time, so the system can raise the clocks before frames go
//!   late instead of after.
//! - **Nice** (`RUSTDROID_NICE`): the engine thread's nice value.
//!
//! Measurements: `docs/m5-performance.md`.

use std::ffi::{c_int, c_void, CStr};
use std::time::Duration;

use crate::options::Affinity;

/// The CPU clusters by capacity (`cpu_capacity`), fastest first.
pub fn clusters() -> Vec<(u32, u64)> {
    let mut by_cap: Vec<(u32, u64)> = Vec::new();
    for cpu in 0..64u32 {
        let Ok(s) =
            std::fs::read_to_string(format!("/sys/devices/system/cpu/cpu{cpu}/cpu_capacity"))
        else {
            if cpu == 0 {
                continue;
            }
            break;
        };
        let Ok(cap) = s.trim().parse::<u32>() else {
            continue;
        };
        match by_cap.iter_mut().find(|c| c.0 == cap) {
            Some(c) => c.1 |= 1 << cpu,
            None => by_cap.push((cap, 1 << cpu)),
        }
    }
    by_cap.sort_by_key(|c| std::cmp::Reverse(c.0));
    by_cap
}

/// The masks (engine thread, renderer threads) for `a`; none when off or
/// when the CPUs' capacities are unknown or all the same.
///
/// `auto` keeps the game's threads off the slowest cluster and leaves the
/// rest to the scheduler. It does not pin the engine thread to the prime
/// core: on the Thor the kernel's core control pauses cpu7 while nothing
/// needs it (and `sched_setaffinity` to it alone then fails), and at 60 fps
/// the engine thread is far below WALT's up-migration threshold.
pub fn masks(a: Affinity) -> Option<(u64, u64)> {
    match a {
        Affinity::Off => None,
        Affinity::Masks(g, w) => Some((g, w)),
        Affinity::Auto => {
            let c = clusters();
            if c.len() < 2 {
                return None;
            }
            let fast = c[..c.len() - 1].iter().fold(0, |m, c| m | c.1);
            Some((fast, fast))
        }
    }
}

fn mask_str(m: u64) -> String {
    (0..64)
        .filter(|c| m & (1 << c) != 0)
        .map(|c: u32| c.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// Set thread `tid`'s CPU mask (0: the calling thread).
pub fn set_affinity(tid: i32, mask: u64) -> bool {
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        for c in 0..64 {
            if mask & (1 << c) != 0 {
                libc::CPU_SET(c, &mut set);
            }
        }
        libc::sched_setaffinity(tid, std::mem::size_of::<libc::cpu_set_t>(), &set) == 0
    }
}

/// Thread `tid`'s CPU mask (CPUs 0..63).
pub fn affinity(tid: i32) -> Option<u64> {
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        if libc::sched_getaffinity(tid, std::mem::size_of::<libc::cpu_set_t>(), &mut set) != 0 {
            return None;
        }
        Some(
            (0..64)
                .filter(|&c| libc::CPU_ISSET(c, &set))
                .fold(0u64, |m, c| m | 1 << c),
        )
    }
}

/// The engine thread: its nice value. (Its CPUs are the [`Monitor`]'s: the
/// system resets every thread's mask when it moves the process between
/// cpusets, e.g. into `top-app` once the Activity shows.)
pub fn engine_thread(nice: Option<i32>) {
    if let Some(n) = nice {
        let r = unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, n) };
        let now = unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
        log::info!(
            "engine thread nice {n}: {} (now {now})",
            if r == 0 { "set" } else { "failed" }
        );
    }
}

/// Threads by name: (tid, comm).
pub fn threads() -> Vec<(i32, String)> {
    let mut v = Vec::new();
    if let Ok(dir) = std::fs::read_dir("/proc/self/task") {
        for e in dir.flatten() {
            let Some(tid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else {
                continue;
            };
            if let Ok(c) = std::fs::read_to_string(e.path().join("comm")) {
                v.push((tid, c.trim().to_string()));
            }
        }
    }
    v
}

/// The renderer's threads (by `comm`, which keeps 15 bytes of a name).
const RENDER_THREADS: &[&str] = &["ssx3-gfx", "ssx3-gfx-depth", "ssx3-frame-build"];

fn is_render_thread(comm: &str) -> bool {
    RENDER_THREADS
        .iter()
        .any(|n| *n == comm || (comm.len() == 15 && n.starts_with(comm)))
}

/// The monitor: a thread on the little cores that keeps the engine thread
/// and the renderer's threads on their CPUs and logs the statistics.
///
/// Every second it checks each thread's mask and sets it again where it
/// differs: Android resets the masks when it moves the process from one
/// cpuset to another (the `top-app` move after start, background and back).
pub struct Monitor;

impl Monitor {
    /// `engine`: the engine thread's tid.
    pub fn start(a: Affinity, engine: i32, mut stats: Option<crate::perf::Reporter>) {
        let masks = masks(a);
        if masks.is_none() && stats.is_none() {
            return;
        }
        let little = clusters().last().map(|c| c.1);
        if let Some((g, r)) = masks {
            log::info!(
                "affinity: engine thread on CPUs {}, the renderer's threads on CPUs {}",
                mask_str(g),
                mask_str(r)
            );
        }
        std::thread::Builder::new()
            .name("rustdroid-mon".into())
            .spawn(move || {
                let me = unsafe { libc::gettid() };
                let mut sets = 0u64;
                let mut last_report = std::time::Instant::now();
                loop {
                    if let Some((game, render)) = masks {
                        let mut want = vec![(engine, game)];
                        if let Some(l) = little {
                            want.push((me, l));
                        }
                        for (tid, comm) in threads() {
                            if is_render_thread(&comm) {
                                want.push((tid, render));
                            }
                        }
                        for (tid, mask) in want {
                            // (Paused CPUs are left out of a thread's mask,
                            // so only CPUs outside the wanted ones count.)
                            if affinity(tid).is_some_and(|m| m & !mask != 0) {
                                if !set_affinity(tid, mask) && sets == 0 {
                                    log::warn!("affinity: cannot set thread {tid}'s CPUs");
                                }
                                sets += 1;
                            }
                        }
                    }
                    if let Some(s) = stats.as_mut() {
                        if last_report.elapsed() >= crate::perf::EVERY {
                            last_report = std::time::Instant::now();
                            s.report(sets);
                        }
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            })
            .expect("spawn the monitor thread");
    }
}

/// An ADPF performance hint session (`APerformanceHint_*`, API 33).
pub struct Hint {
    session: *mut c_void,
    report: unsafe extern "C" fn(*mut c_void, i64) -> c_int,
    reports: u64,
}

// The session is used from the engine thread only.
unsafe impl Send for Hint {}

impl Hint {
    /// A session for the engine thread and the renderer's threads with
    /// `target` as the work duration; none below API 33 or when refused.
    pub fn new(target: Duration) -> Option<Hint> {
        unsafe {
            let lib = libc::dlopen(c"libandroid.so".as_ptr(), libc::RTLD_NOW);
            if lib.is_null() {
                return None;
            }
            let sym = |name: &CStr| {
                let p = libc::dlsym(lib, name.as_ptr());
                (!p.is_null()).then_some(p)
            };
            let Some(get) = sym(c"APerformanceHint_getManager") else {
                log::info!("ADPF: not available (API < 33)");
                return None;
            };
            let create = sym(c"APerformanceHint_createSession")?;
            let report = sym(c"APerformanceHint_reportActualWorkDuration")?;
            let get: unsafe extern "C" fn() -> *mut c_void = std::mem::transmute(get);
            let create: unsafe extern "C" fn(*mut c_void, *const i32, usize, i64) -> *mut c_void =
                std::mem::transmute(create);
            let manager = get();
            if manager.is_null() {
                log::info!("ADPF: no hint manager");
                return None;
            }
            let me = libc::gettid();
            let mut tids = vec![me];
            for (tid, comm) in threads() {
                if is_render_thread(&comm) && comm != "ssx3-gfx-depth" {
                    tids.push(tid);
                }
            }
            let session = create(manager, tids.as_ptr(), tids.len(), target.as_nanos() as i64);
            if session.is_null() {
                log::warn!("ADPF: createSession refused (tids {tids:?})");
                return None;
            }
            log::info!(
                "ADPF: hint session for threads {tids:?}, target {:.2} ms",
                target.as_secs_f64() * 1e3
            );
            Some(Hint {
                session,
                report: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(*mut c_void, i64) -> c_int,
                >(report),
                reports: 0,
            })
        }
    }

    /// The work of one image took `d`.
    pub fn report(&mut self, d: Duration) {
        let ns = d.as_nanos().max(1) as i64;
        let r = unsafe { (self.report)(self.session, ns) };
        if r != 0 && self.reports == 0 {
            log::warn!("ADPF: reportActualWorkDuration returned {r}");
        }
        self.reports += 1;
    }
}
