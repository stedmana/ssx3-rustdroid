//! Frame statistics for performance work (`RUSTDROID_STATS=1`).
//!
//! The engine thread only records: per presented image the time since the
//! last one (its [`crate::fps::PresentClock`], which the FPS readout reads
//! too) and the game's share ([`Recorder::presented`]), and the CPU it ran
//! on (`sched_getcpu`). Everything else happens on a monitor thread
//! ([`crate::sched::Monitor`]), which every [`EVERY`] logs one `stats:` line
//! (tag `ssx3`) with:
//!
//! - presents per second and the frame time (present to present) p50, p95,
//!   p99 and max, the images over 20 ms and the late ones (over 1.5 × p50:
//!   a missed refresh at 60 or 120 Hz); the game's time per image (`Engine::advance`) p50/p95/p99;
//! - the engine's own timings for the window (frame sink and renderer
//!   stages, the waits for the depth readback and the render queue): the
//!   numbers of `Engine::timing_report`, made per window;
//! - which CPUs the engine thread ran on, and each busy thread's CPU use
//!   (from `/proc/self/task`), with the CPU it last ran on;
//! - the CPU clusters' clocks, the GPU's load and clock, and the hottest
//!   CPU, GPU and board (`xo-therm`) temperatures.
//!
//! The line is built to be grepped and split (`key=value`, `;` between
//! groups): `adb logcat -s ssx3 | grep stats:`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ssx3_engine::ssx3_ps2::frame_sink;
use ssx3_engine::Renderer;

use crate::numbers::{nums_after, pct};

/// How often the line is logged.
pub const EVERY: Duration = Duration::from_secs(5);

/// What the engine thread recorded since the last report.
#[derive(Default)]
struct Window {
    /// Present to present (ms).
    frames: Vec<f32>,
    /// Game time per presented image (ms).
    game: Vec<f32>,
    vsyncs: u64,
    /// Images presented on each CPU (the engine thread's, sampled per image).
    cpus: [u32; 16],
}

/// The engine thread's side.
pub struct Recorder {
    window: Arc<Mutex<Window>>,
    game: Duration,
    vsyncs: u64,
}

impl Recorder {
    /// Game time (`Engine::advance`) and VSyncs run since the last image.
    pub fn advanced(&mut self, game: Duration, vsyncs: u32) {
        self.game += game;
        self.vsyncs += vsyncs as u64;
    }

    /// An image went to the screen, `dt` after the one before (none: the
    /// first after a start or a pause).
    pub fn presented(&mut self, dt: Option<Duration>) {
        let cpu = unsafe { libc::sched_getcpu() };
        let mut w = self.window.lock().unwrap();
        if let Some(dt) = dt {
            w.frames.push(dt.as_secs_f32() * 1e3);
            w.game.push(self.game.as_secs_f32() * 1e3);
        }
        w.vsyncs += self.vsyncs;
        if (0..16).contains(&cpu) {
            w.cpus[cpu as usize] += 1;
        }
        self.game = Duration::ZERO;
        self.vsyncs = 0;
    }

    /// The next image does not follow the last one (a pause; the clock
    /// starts over too).
    pub fn restart(&mut self) {
        self.game = Duration::ZERO;
        self.vsyncs = 0;
    }
}

/// The monitor thread's side.
pub struct Reporter {
    window: Arc<Mutex<Window>>,
    renderer: Option<Renderer>,
    since: Instant,
    start: Instant,
    threads: ThreadTimes,
    sys: Sys,
    /// The frame sink's cumulative waits (ms) at the last report: the sink
    /// reports them as totals over the frames since its last reset.
    sink_waits: [f64; 2],
}

/// A recorder for the engine thread and the reporter for the monitor.
pub fn pair(renderer: Option<Renderer>) -> (Recorder, Reporter) {
    let window = Arc::new(Mutex::new(Window::default()));
    let now = Instant::now();
    (
        Recorder {
            window: window.clone(),
            game: Duration::ZERO,
            vsyncs: 0,
        },
        Reporter {
            window,
            renderer,
            since: now,
            start: now,
            threads: ThreadTimes::default(),
            sys: Sys::new(),
            sink_waits: [0.0; 2],
        },
    )
}

impl Reporter {
    /// Log the line (if anything was presented) and start a new window.
    /// `sets`: thread masks the monitor has (re)set so far.
    pub fn report(&mut self, sets: u64) {
        let w = std::mem::take(&mut *self.window.lock().unwrap());
        let secs = self.since.elapsed().as_secs_f64();
        self.since = Instant::now();
        let threads = self.threads.sample(secs);
        let engine = self.engine_timings();
        if w.frames.is_empty() {
            return;
        }
        let mut f = w.frames.clone();
        let mut g = w.game.clone();
        let fps = w.frames.len() as f64 / secs;
        // Images that came more than 1.5 typical frames after the last one
        // (a missed refresh at any frame rate).
        let p50 = pct(&mut f, 50.0);
        let late = f.iter().filter(|&&x| x > 1.5 * p50).count();
        let cpus: Vec<String> = (0..16)
            .filter(|&c| w.cpus[c] > 0)
            .map(|c| format!("{c}:{}", w.cpus[c]))
            .collect();
        log::info!(
            "stats: t={:.0} masks_set={sets} fps={:.1} vsyncs/s={:.1} frame_ms p50={:.1} p95={:.1} p99={:.1} max={:.1} over20={} late={} ; game_ms p50={:.1} p95={:.1} p99={:.1} ; {} ; engine_cpu {} ; threads {} ; {} ; vk={}",
            self.start.elapsed().as_secs_f64(),
            fps,
            w.vsyncs as f64 / secs,
            pct(&mut f, 50.0),
            pct(&mut f, 95.0),
            pct(&mut f, 99.0),
            f.last().copied().unwrap_or(0.0),
            f.iter().filter(|&&x| x > 20.0).count(),
            late,
            pct(&mut g, 50.0),
            pct(&mut g, 95.0),
            pct(&mut g, 99.0),
            engine,
            cpus.join(","),
            threads,
            self.sys.sample(),
            crate::vkdriver::label(),
        );
    }

    /// The engine's timings over the window (then started over).
    fn engine_timings(&mut self) -> String {
        let sink = frame_sink::timing_report();
        frame_sink::reset_timing();
        // frame sink: X ms per frame on the game thread, typed frame Y ms
        // (N frames); waits for the build B ms, for the depth D ms
        let s = nums_after(&sink, "frame sink: ", 1);
        let typed = nums_after(&sink, "typed frame ", 2);
        let waits = [
            nums_after(&sink, "waits for the build ", 1),
            nums_after(&sink, "for the depth ", 1),
        ];
        let n = typed.get(1).copied().unwrap_or(0.0);
        let mut per = [0.0; 2];
        for (i, w) in waits.iter().enumerate() {
            // Cumulative since the start, divided by this window's frames.
            let total = w.first().copied().unwrap_or(0.0) * n;
            per[i] = if n > 0.0 {
                (total - self.sink_waits[i]).max(0.0) / n
            } else {
                0.0
            };
            self.sink_waits[i] = total;
        }
        let mut out = format!(
            "sink frames={n:.0} game_thread_ms={:.2} typed_ms={:.2} wait_build_ms={:.2} wait_depth_ms={:.2}",
            s.first().copied().unwrap_or(0.0),
            typed.first().copied().unwrap_or(0.0),
            per[0],
            per[1]
        );
        if let Some(r) = &self.renderer {
            let report = {
                let mut g = r.0.lock().unwrap();
                let rep = g.timing_report();
                g.reset_timing();
                rep
            };
            let v = nums_after(&report, "gfx per frame: build ", 8);
            if v.len() == 8 {
                out += &format!(
                    " ; gfx frames={:.0} build_ms={:.2} prepare_ms={:.2} encode_ms={:.2} depth_rb_ms={:.2}",
                    v[7], v[0], v[1], v[2], v[3]
                );
            }
            let passes = nums_after(&report, "; per frame: ", 2);
            let draws = nums_after(&report, "target switches, ", 1);
            if let (&[p, snaps], Some(d)) = (passes.as_slice(), draws.first()) {
                out += &format!(" passes={p:.1} snapshots={snaps:.1} draws={d:.0}");
            }
            for (key, name) in [
                ("gfx-take-depth ", "take_depth"),
                ("gfx-render-queue ", "render_queue"),
                ("gfx-depth-sync ", "depth_sync"),
            ] {
                let v = nums_after(&report, key, 2);
                if v.len() == 2 {
                    out += &format!(" {name}={:.2}x{:.2}ms", v[0], v[1]);
                }
            }
        }
        out
    }
}

/// Per-thread CPU time from `/proc/self/task`.
#[derive(Default)]
struct ThreadTimes {
    /// tid → (name, utime + stime in ticks) at the last sample.
    last: HashMap<i32, (String, u64)>,
    /// The process's total at the last sample (includes ended threads).
    proc_last: u64,
}

impl ThreadTimes {
    /// Busy threads' CPU use over the last `secs` (by name, with the CPU each
    /// last ran on), and the time of threads that ended (the renderer's VU
    /// workers, started per frame).
    fn sample(&mut self, secs: f64) -> String {
        let tick = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64;
        let mut now = HashMap::new();
        // name → (ticks, threads, cpus)
        let mut by_name: HashMap<String, (u64, u32, Vec<i32>)> = HashMap::new();
        let mut live_delta = 0;
        if let Ok(dir) = std::fs::read_dir("/proc/self/task") {
            for e in dir.flatten() {
                let Some(tid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else {
                    continue;
                };
                let Some((name, ticks, cpu)) = task_stat(&format!("/proc/self/task/{tid}/stat"))
                else {
                    continue;
                };
                let before = match self.last.get(&tid) {
                    Some((n, t)) if *n == name => *t,
                    _ => 0,
                };
                let d = ticks.saturating_sub(before);
                live_delta += d;
                if d > 0 {
                    let entry = by_name.entry(name.clone()).or_default();
                    entry.0 += d;
                    entry.1 += 1;
                    entry.2.push(cpu);
                }
                now.insert(tid, (name, ticks));
            }
        }
        let proc_total = task_stat("/proc/self/stat").map_or(0, |s| s.1);
        let proc_delta = proc_total.saturating_sub(self.proc_last);
        let first = self.proc_last == 0;
        self.proc_last = proc_total;
        self.last = now;
        if first {
            return "(first sample)".into();
        }
        let mut v: Vec<_> = by_name.into_iter().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1 .0));
        let pc = |t: u64| t as f64 / tick / secs * 100.0;
        let mut parts: Vec<String> = v
            .iter()
            .filter(|(_, (t, _, _))| pc(*t) >= 3.0)
            .map(|(name, (t, n, cpus))| {
                let cpus: Vec<String> = cpus.iter().map(i32::to_string).collect();
                if *n > 1 {
                    format!("{name}x{n}={:.0}%@{}", pc(*t), cpus.join("/"))
                } else {
                    format!("{name}={:.0}%@{}", pc(*t), cpus.join("/"))
                }
            })
            .collect();
        parts.push(format!(
            "ended={:.0}% total={:.0}%",
            pc(proc_delta.saturating_sub(live_delta)),
            pc(proc_delta)
        ));
        parts.join(",")
    }
}

/// (comm, utime + stime, last CPU) from a `stat` file.
fn task_stat(path: &str) -> Option<(String, u64, i32)> {
    let s = std::fs::read_to_string(path).ok()?;
    let open = s.find('(')?;
    let close = s.rfind(')')?;
    let name = s[open + 1..close].to_string();
    // Fields after the name, from field 3 (state).
    let f: Vec<&str> = s[close + 1..].split_whitespace().collect();
    let utime: u64 = f.get(11)?.parse().ok()?;
    let stime: u64 = f.get(12)?.parse().ok()?;
    let cpu: i32 = f.get(36).and_then(|c| c.parse().ok()).unwrap_or(-1);
    Some((name, utime + stime, cpu))
}

/// Clocks, GPU load and temperatures from sysfs.
struct Sys {
    /// (first CPU of the policy, its scaling_cur_freq path).
    policies: Vec<(u32, String)>,
    /// (label, thermal zone temp paths): the hottest of each is shown.
    zones: Vec<(&'static str, Vec<String>)>,
}

impl Sys {
    fn new() -> Self {
        let mut policies = Vec::new();
        if let Ok(dir) = std::fs::read_dir("/sys/devices/system/cpu/cpufreq") {
            for e in dir.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if let Some(n) = name.strip_prefix("policy").and_then(|n| n.parse().ok()) {
                    policies.push((n, format!("{}/scaling_cur_freq", e.path().display())));
                }
            }
        }
        policies.sort();
        let groups: [(&'static str, &[&str]); 5] = [
            ("cpu", &["cpu-1-", "cpu-0-", "cpuss-"]),
            ("gpu", &["gpuss-"]),
            ("ddr", &["ddr"]),
            ("xo", &["xo-therm"]),
            ("batt", &["battery"]),
        ];
        let mut zones: Vec<(&'static str, Vec<String>)> =
            groups.iter().map(|g| (g.0, Vec::new())).collect();
        if let Ok(dir) = std::fs::read_dir("/sys/class/thermal") {
            for e in dir.flatten() {
                let p = e.path();
                if !e.file_name().to_string_lossy().starts_with("thermal_zone") {
                    continue;
                }
                let Ok(ty) = std::fs::read_to_string(p.join("type")) else {
                    continue;
                };
                let ty = ty.trim();
                for (i, (_, prefixes)) in groups.iter().enumerate() {
                    if prefixes.iter().any(|pre| ty.starts_with(pre)) {
                        zones[i].1.push(format!("{}/temp", p.display()));
                    }
                }
            }
        }
        Self { policies, zones }
    }

    fn sample(&self) -> String {
        let read = |p: &str| -> Option<i64> {
            std::fs::read_to_string(p)
                .ok()?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        };
        let mut out = String::from("mhz");
        for (cpu, path) in &self.policies {
            if let Some(khz) = read(path) {
                out += &format!(" cpu{cpu}={}", khz / 1000);
            }
        }
        if let Some(b) = read("/sys/class/kgsl/kgsl-3d0/gpu_busy_percentage") {
            out += &format!(" ; gpu busy={b}%");
        }
        if let Some(hz) = read("/sys/class/kgsl/kgsl-3d0/gpuclk") {
            out += &format!(" clk={}", hz / 1_000_000);
        }
        out += " ; temp";
        for (label, paths) in &self.zones {
            let max = paths.iter().filter_map(|p| read(p)).max();
            if let Some(t) = max {
                out += &format!(" {label}={:.1}", t as f64 / 1000.0);
            }
        }
        out
    }
}
