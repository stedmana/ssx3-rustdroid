//! The run: boot, N frames of scripted input, screenshots, and the reports
//! and RAM dump at exit.
//!
//! Mirrors ssx3-decomp `crates/ssx3/src/headless.rs` (MIT) statement for
//! statement where it touches the game, in the same order, so that the
//! state it leaves is the desktop runner's. Left out: what needs the `emu-gs`
//! or `callprof` features (GS captures, VRAM and texture dumps, the call
//! profiler), which the desktop's default build does not have either, and
//! recording runtime misses in the checkout's `generated/entries.txt` (they
//! are printed instead). Added: the GPU adapter, the wall time, the engine's
//! `timing_report` and the peak RSS.

use std::time::Instant;

use ssx3_engine::{ssx3_core, ssx3_game, ssx3_iop, ssx3_ps2};
use ssx3_engine::{Audio, Engine, EngineConfig, EnvSettings};

use crate::options::Options;
use crate::{png, racemap, script, slewprobe};

pub fn run(opts: Options) {
    ssx3_engine::init_paths(opts.data_root.clone(), opts.save_root.clone(), true);
    let frames = opts.frames;
    let slow_ms: Option<f64> =
        ssx3_core::config::var("SSX3_SLOW_FRAME_MS").and_then(|v| v.parse().ok());
    // Test knob: SSX3_CATCHUP=1 runs the window's real-time catch-up here
    // too (with SSX3_SLOW_FRAME_MS: a slow host). Not deterministic.
    let mut catch_up = ssx3_core::config::var("SSX3_CATCHUP")
        .is_some_and(|v| v == "1")
        .then(|| {
            ssx3_ps2::machine::set_realtime(true);
            ssx3_game::tick::Pacer::default()
        });
    // Test knob: SSX3_UPDATES_PER_VSYNC=N[@F] queues N game updates at every
    // VSync from frame F on (the catch-up path, deterministic).
    let forced_updates: Option<(u32, u64)> = ssx3_core::config::var("SSX3_UPDATES_PER_VSYNC")
        .and_then(|v| {
            let (n, f) = v.split_once('@').unwrap_or((&v, "0"));
            Some((n.parse().ok()?, f.parse().ok()?))
        });
    let started = Instant::now();
    let shot_every = opts.shot_every;
    // SSX3_SHOT_FROM=F: screenshots only from frame F on.
    let shot_from: u64 = ssx3_core::config::var("SSX3_SHOT_FROM")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let shot_dir = ssx3_core::config::var("SSX3_SHOTS").unwrap_or_else(|| "/tmp/ssx3-shots".into());
    let _ = std::fs::create_dir_all(&shot_dir);
    if let Some(dir) = &opts.cache_root {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Some(dir) = &opts.save_root {
        let _ = std::fs::create_dir_all(dir);
    }
    eprintln!(
        "[headless-android] {frames} frames; data root {}, save root {}, cache root {}",
        shown(&opts.data_root),
        shown(&opts.save_root),
        shown(&opts.cache_root)
    );

    // Settings from the environment; the boot movies skipped unless
    // SSX3_SKIP_MOVIES=0 and the memory card messages at their full length
    // unless SSX3_SHORT_MEMCARD_SCREENS=1 (scripted input timings assume
    // both). No audio device unless asked (SSX3_AUDIO=1).
    let boot_start = Instant::now();
    let mut engine = Engine::boot(EngineConfig {
        cache_root: opts.cache_root.clone(),
        find_pack: true,
        skip_movies: true,
        short_memcard_screens: false,
        audio: Audio::Off,
        ..EngineConfig::new(Box::new(EnvSettings))
    });
    eprintln!(
        "[headless-android] boot {:.2}s",
        boot_start.elapsed().as_secs_f64()
    );
    let gfx = engine.renderer().cloned();
    log_adapter(gfx.is_some());
    // Check of the browser's VU offload path: every chunk of VU1 calls
    // encoded, run from the bytes and decoded (`ssx3_engine::vu`).
    if ssx3_core::config::var_os("SSX3_VU_OFFLOAD_SELFTEST").is_some() {
        ssx3_engine::vu::set_offload(
            Box::new(|jobs| {
                let r: Vec<Vec<u8>> = jobs
                    .iter()
                    .map(|j| ssx3_engine::vu::run_job(j, &[]))
                    .collect();
                Box::new(move || r)
            }),
            4,
        );
    }
    let t0 = Instant::now();
    let script = script::parse(&ssx3_core::config::var("SSX3_INPUT").unwrap_or_default());
    let mut catch_sum = 0u64;
    // SSX3_BENCH=from:to: wall time of each frame in [from, to] (the game's
    // thread: guest code, building the typed frame, waiting for the render
    // thread when it is a frame behind), reported with the render thread's
    // and the frame sink's stage times over the same window.
    let bench: Option<(u64, u64)> = ssx3_core::config::var("SSX3_BENCH").and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse().ok()?, b.parse().ok()?))
    });
    let mut bench_ms: Vec<f64> = Vec::new();
    let mut ran = 0u64;
    let mut probe = racemap::Probe::from_env();
    let mut slews = slewprobe::Probe::from_env();
    for f in 1..=frames {
        let frame_start = Instant::now();
        if let (Some((from, _)), Some(g)) = (bench, &gfx) {
            if f == from {
                g.flush();
                g.0.lock().unwrap().reset_timing();
                ssx3_ps2::frame_sink::reset_timing();
            }
        }
        let held = script::held(&script, f);
        engine.set_pad(0, held[0]);
        engine.set_pad(1, held[1]);
        ssx3_ps2::vu::capture::set_frame(f);
        if let Some((n, from)) = forced_updates {
            ssx3_game::tick::set_updates_per_vsync(if f >= from { n } else { 1 });
        }
        if let Some(k) = catch_up.as_mut() {
            let n = k.per_vsync(
                started.elapsed().as_secs_f64(),
                1.001 / ssx3_ps2::machine::vsync_hz() as f64,
            );
            ssx3_game::tick::set_updates_per_vsync(n);
            ssx3_ps2::machine::set_audio_lead_frames((k.audio_lead() * 48000.0) as u32);
            catch_sum += n as u64;
            if f % 300 == 0 {
                let c = engine.cpu_mut();
                let app = c.bus.read32(ssx3_game::tick::APPMAN_PTR);
                let upd = if app != 0 {
                    c.bus.read32(app + 0x1c)
                } else {
                    0
                };
                eprintln!(
                    "[catch-up] {:.1}s wall, {catch_sum} queued, {upd} game updates, audio gaps {:.2}s, lead {} ms",
                    started.elapsed().as_secs_f64(),
                    ssx3_iop::audio::underrun_frames() as f64 / 48000.0,
                    ssx3_ps2::machine::audio_lead_frames() / 48
                );
            }
        }
        let alive = engine.step();
        ran = f;
        if let Some(p) = probe.as_mut() {
            p.frame(f, &engine.cpu().bus.ram);
        }
        if let Some(p) = slews.as_mut() {
            p.frame(f, &engine.cpu().bus.ram);
        }
        // (The desktop calls `ssx3_ee_rt::prof::frame(f)` here: a no-op
        // without the `callprof` feature.)
        if let Some((from, to)) = bench {
            if (from..=to).contains(&f) {
                bench_ms.push(frame_start.elapsed().as_secs_f64() * 1000.0);
            }
            if f == to {
                if let Some(g) = &gfx {
                    g.flush();
                }
                report_bench(from, to, &bench_ms);
                if let Some(g) = &gfx {
                    eprintln!("[bench] {}", g.0.lock().unwrap().timing_report());
                }
                eprintln!("[bench] {}", ssx3_ps2::frame_sink::timing_report());
            }
        }
        // Test knob for host clock mode: a host this many ms slower per frame.
        if let Some(ms) = slow_ms {
            std::thread::sleep(std::time::Duration::from_micros((ms * 1000.0) as u64));
        }
        if ssx3_ps2::gifstats::enabled() && f % 50 == 0 {
            let (pk, v, adc, far) = ssx3_ps2::gifstats::take();
            eprintln!(
                "[gif] frames {}..{f}: path1 packets {pk} verts {v} adc {adc} far {far}",
                f - 50
            );
        }
        if f % 60 == 0 || !alive {
            eprintln!("[{:6.1}s] {}", t0.elapsed().as_secs_f64(), engine.status());
            if let Some(s) = ssx3_ps2::iop_bridge::status(engine.cpu()) {
                eprintln!("          {s}");
            }
        }
        if shot_every > 0 && f % shot_every == 0 && f >= shot_from {
            screenshots(&gfx, &shot_dir, f);
        }
        if !alive {
            break;
        }
    }
    let run_secs = t0.elapsed().as_secs_f64();
    let c = engine.cpu_mut();
    if let Some(g) = &gfx {
        eprintln!("[gfx] {:?}", g.stats());
        eprintln!("[gfx] {}", g.0.lock().unwrap().timing_report());
        eprintln!("[gfx] {}", ssx3_ps2::frame_sink::timing_report());
        for l in ssx3_game::packetless::check_report() {
            eprintln!("[draw-check] total {l}");
        }
        eprintln!(
            "[gfx] other frame buffers (fbp, fbw, psm): {:?}",
            g.dropped_fbp()
        );
    }
    if let Some(v) = ssx3_core::config::var("SSX3_MEMSCAN") {
        let want = u64::from_str_radix(v.trim_start_matches("0x"), 16).unwrap_or(0);
        let scan = |name: &str, mem: &[u8]| {
            let mut hits = 0;
            for o in (0..mem.len().saturating_sub(16)).step_by(8) {
                let lo = u64::from_le_bytes(mem[o..o + 8].try_into().unwrap());
                if lo == want && hits < 20 {
                    let hi = u64::from_le_bytes(mem[o + 8..o + 16].try_into().unwrap());
                    eprintln!("[memscan] {name}+{o:#x}: {lo:#018x} next {hi:#018x}");
                    hits += 1;
                }
            }
        };
        scan("ram", &c.bus.ram);
        scan("vu1data", &ssx3_ps2::m!(c).hw.vu1.data);
        scan("spr", &c.bus.spr);
    }
    // SSX3_RAM_DUMP=path writes the 32 MiB of EE RAM at exit.
    if let Some(path) = ssx3_core::config::var("SSX3_RAM_DUMP") {
        if let Err(e) = std::fs::write(&path, &c.bus.ram[..]) {
            eprintln!("SSX3_RAM_DUMP {path}: {e}");
        }
    }
    ssx3_ps2::iop_bridge::shutdown(c);
    for s in [
        ssx3_ps2::render_verify::summary(),
        ssx3_ps2::frame_verify::summary(),
        ssx3_ps2::mat3_verify::summary(),
        ssx3_ps2::mat6_verify::summary(),
        ssx3_ps2::bezier_verify::summary(),
        ssx3_ps2::particle_verify::summary(),
    ]
    .into_iter()
    .flatten()
    {
        eprintln!("{s}");
    }
    if let Some(h) = ssx3_ps2::m!(c).sched.host_clock {
        let wall = started.elapsed().as_secs_f64();
        let app = 0x004c_9428u32;
        let (ticks, updates) = (c.bus.ram_u32(app + 0x18), c.bus.ram_u32(app + 0x1c));
        let vblanks = ssx3_ps2::m!(c).sched.frames;
        eprintln!(
            "[host clock] wall {wall:.1}s, emulated {:.1}s, vblanks {} ({:.1}/s), skipped {:.1}s in {} jumps; App vsync ticks {} updates {}",
            c.cycles as f64 / ssx3_ps2::machine::EE_CLOCK as f64,
            vblanks,
            vblanks as f64 / wall,
            h.skipped as f64 / ssx3_ps2::machine::EE_CLOCK as f64,
            h.jumps,
            ticks,
            updates
        );
    }
    if let Some(spec) = ssx3_core::config::var("SSX3_PEEK") {
        peek(c, &spec);
    }
    eprintln!("halted: {:?}", ssx3_ps2::m!(c).kernel.halted);
    eprint!("{}", ssx3_engine::dump(c));
    for l in ssx3_game::shadow::report() {
        eprintln!("[shadow] {l}");
    }
    let mmio = ssx3_ps2::platform::mmio_profile();
    if !mmio.is_empty() {
        eprintln!(
            "mmio (register, r/w, count): {:?}",
            mmio.iter()
                .take(60)
                .map(|(a, w, n)| format!("{a:#010x}{}={n}", if *w { "w" } else { "r" }))
                .collect::<Vec<_>>()
        );
    }
    eprintln!(
        "syscalls: {:?}",
        ssx3_ps2::m!(c)
            .kernel
            .syscall_counts
            .iter()
            .map(|(k, v)| format!("{}={v}", ssx3_ps2::kernel::syscall_name(*k)))
            .collect::<Vec<_>>()
    );
    eprintln!("modules: {:?}", ssx3_ps2::m!(c).sif.loaded_modules);
    eprintln!(
        "unknown sif servers: {:x?}",
        ssx3_ps2::m!(c).sif.unknown_servers
    );
    let unk: Vec<String> = ssx3_ps2::m!(c)
        .hw
        .unknown
        .iter()
        .take(40)
        .map(|(a, n)| format!("{a:08x}x{n}"))
        .collect();
    eprintln!("unknown mmio: {}", unk.join(" "));
    eprintln!("misses: {:x?}", ssx3_ps2::m!(c).sched.misses);
    if !ssx3_ps2::m!(c).sched.misses.is_empty() {
        // The desktop appends these to the checkout's generated/entries.txt
        // for the next `recomp-ee` run; there is no checkout here.
        for pc in ssx3_ps2::m!(c).sched.misses.keys() {
            eprintln!("{pc:x}  # runtime miss (ra {:#x})", c.g[31][0] as u32);
        }
    }
    if !ssx3_ps2::m!(c).hw.sio_line.is_empty() {
        eprintln!(
            "sio: {}",
            String::from_utf8_lossy(&ssx3_ps2::m!(c).hw.sio_line)
        );
    }
    if let Some(p) = &slews {
        p.report();
    }
    // Summary for the M1 report.
    eprintln!("[headless-android] timing: {}", engine.timing_report());
    eprintln!(
        "[headless-android] {ran} frames ({} VSyncs) in {run_secs:.2}s ({:.1} fps, {:.2} ms/frame); total {:.2}s; halted: {:?}",
        engine.frames(),
        ran as f64 / run_secs,
        run_secs * 1000.0 / ran.max(1) as f64,
        started.elapsed().as_secs_f64(),
        engine.halted()
    );
    if let Some(rss) = peak_rss() {
        eprintln!("[headless-android] {rss}");
    }
}

fn shown(p: &Option<std::path::PathBuf>) -> String {
    p.as_ref()
        .map_or_else(|| "(default)".into(), |p| p.display().to_string())
}

/// Which GPU the engine got: wgpu picks it itself (all backends, high
/// performance; `ssx3_ps2::gpu`), so this is the only place to see it.
fn log_adapter(have_renderer: bool) {
    if !have_renderer {
        eprintln!("[adapter] none (no renderer installed)");
        return;
    }
    let Some(ctx) = ssx3_ps2::gpu::context() else {
        eprintln!("[adapter] none");
        return;
    };
    let info = ctx.adapter.get_info();
    eprintln!(
        "[adapter] {:?} {:?} \"{}\" (vendor {:#x}, device {:#x}), driver \"{}\" \"{}\"",
        info.backend,
        info.device_type,
        info.name,
        info.vendor,
        info.device,
        info.driver,
        info.driver_info
    );
    eprintln!("[adapter] device features: {:?}", ctx.device.features());
    let l = ctx.device.limits();
    eprintln!(
        "[adapter] limits: texture 2d {}, storage buffers/stage {}, storage buffer {} B, workgroup storage {} B, invocations {}",
        l.max_texture_dimension_2d,
        l.max_storage_buffers_per_shader_stage,
        l.max_storage_buffer_binding_size,
        l.max_compute_workgroup_storage_size,
        l.max_compute_invocations_per_workgroup
    );
}

fn report_bench(from: u64, to: u64, bench_ms: &[f64]) {
    let mut v = bench_ms.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = v.len().max(1);
    if v.is_empty() {
        return;
    }
    let pct = |p: f64| v[((n as f64 - 1.0) * p).round() as usize];
    let mean = v.iter().sum::<f64>() / n as f64;
    eprintln!(
        "[bench] frames {from}..{to}: mean {mean:.2} ms ({:.0} fps), p50 {:.2}, p95 {:.2}, p99 {:.2}, max {:.2} ms",
        1000.0 / mean,
        pct(0.5),
        pct(0.95),
        pct(0.99),
        v[n - 1]
    );
}

/// `frameNNNNN.png` (the image shown), plus the desktop's debug variants.
fn screenshots(gfx: &Option<ssx3_engine::Renderer>, shot_dir: &str, f: u64) {
    let path = format!("{shot_dir}/frame{f:05}.png");
    if ssx3_core::config::var("SSX3_SHADOW_DEBUG").is_some_and(|v| v.contains("lightlog")) {
        eprintln!("[shot] {f}");
    }
    let opaque = |px: &[u32]| -> Vec<u32> { px.iter().map(|p| p | 0xFF00_0000).collect() };
    // Native: the draw-layer renderer's image is the one shown.
    if let Some((w, h, px)) = gfx
        .as_ref()
        .filter(|_| ssx3_ps2::frame_sink::native())
        .and_then(|g| g.read_image())
    {
        let _ = std::fs::write(&path, png::encode(w, h, &opaque(&px)));
    }
    // SSX3_RENDER=shadow: the draw-layer renderer's image too.
    if let Some((w, h, px)) = gfx
        .as_ref()
        .filter(|_| !ssx3_ps2::frame_sink::native())
        .and_then(|g| g.read_image())
    {
        let _ = std::fs::write(
            format!("{shot_dir}/frame{f:05}-gfx.png"),
            png::encode(w, h, &opaque(&px)),
        );
    }
    // SSX3_FRAME_DUMP=n: the last n frames' inputs, for gfx_replay.
    if ssx3_core::config::var_os("SSX3_FRAME_DUMP").is_some() {
        let dir = format!("{shot_dir}/frame{f:05}-dump");
        let _ = std::fs::create_dir_all(&dir);
        let _ = ssx3_ps2::frame_sink::write_dumps(&dir);
    }
    if ssx3_core::config::var_os("SSX3_GFX_RTDUMP").is_some() {
        for (fbp, w, h, px) in gfx.as_ref().map(|g| g.read_rts()).unwrap_or_default() {
            let _ = std::fs::write(
                format!("{shot_dir}/frame{f:05}-rt{fbp}.png"),
                png::encode(w, h, &opaque(&px)),
            );
            let alpha: Vec<u32> = px
                .iter()
                .map(|p| {
                    let a = p >> 24;
                    a | a << 8 | a << 16 | 0xFF00_0000
                })
                .collect();
            let _ = std::fs::write(
                format!("{shot_dir}/frame{f:05}-rt{fbp}-alpha.png"),
                png::encode(w, h, &alpha),
            );
        }
    }
}

/// SSX3_PEEK="addr:words,addr:words" dumps EE memory at exit (an address of
/// the form gp+N is taken relative to $gp; an `iop` prefix reads IOP RAM).
fn peek(c: &mut ssx3_ps2::Cpu, spec: &str) {
    let gp = c.g[28][0] as u32;
    for item in spec.split(',') {
        let (a, n) = item.split_once(':').unwrap_or((item, "4"));
        let (iop, a) = match a.strip_prefix("iop") {
            Some(r) => (true, r),
            None => (false, a),
        };
        let a = match a.strip_prefix("gp+") {
            Some(o) => {
                gp.wrapping_add(u32::from_str_radix(o.trim_start_matches("0x"), 16).unwrap_or(0))
            }
            None => u32::from_str_radix(a.trim_start_matches("0x"), 16).unwrap_or(0),
        };
        let n: u32 = n.parse().unwrap_or(4);
        let w: Vec<String> = (0..n)
            .map(|i| {
                let o = (a + 4 * i) as usize;
                let v = if iop {
                    u32::from_le_bytes(
                        ssx3_ps2::m!(c).iop[o & 0x1F_FFFC..(o & 0x1F_FFFC) + 4]
                            .try_into()
                            .unwrap(),
                    )
                } else {
                    c.bus.ram_u32((a + 4 * i) & 0x01FF_FFFF)
                };
                format!("{v:08x}")
            })
            .collect();
        eprintln!("peek {a:#x} (gp {gp:#x}): {}", w.join(" "));
    }
}

/// Peak and current resident set size (Linux and Android).
fn peak_rss() -> Option<String> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let field = |k: &str| {
        status
            .lines()
            .find(|l| l.starts_with(k))
            .map(|l| l[k.len()..].trim().to_string())
    };
    Some(format!(
        "peak RSS {}, RSS {}",
        field("VmHWM:")?,
        field("VmRSS:")?
    ))
}
