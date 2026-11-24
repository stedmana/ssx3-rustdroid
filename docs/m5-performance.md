# M5: performance on the AYN Thor

_Recorded 2026-11-24, ssx3-decomp `869b2ad` + [patches](../patches/README.md),
AYN Thor (Snapdragon 8 Gen 2: cpu0–2 Cortex-A510 at 2.02 GHz, capacity 280;
cpu3–6 A715/A710 at 2.80 GHz, capacity 855; cpu7 Cortex-X3 at 3.19 GHz,
capacity 1024; Adreno 740 at up to 680 MHz; Android 13), 1920×1080 top
screen at 60 Hz. Goal: a steady 60 fps race at 1080p without changing the
headless reference run._

## Result

**Reached.** The Metro City race now holds 60 fps at 1080p on the Thor
(mean 60.0, worst 5 s window 59.7, 0.1% of frames late, p99 under 20 ms),
over ten minutes of racing without throttling, and the headless reference
run's EE RAM is unchanged. Before: 41 fps on average, 28 at worst, 57% of
frames late. The cause was the GPU, not the CPU: the Bezier terrain's GPU
vertex programs kept the Adreno 740 saturated. They now run on the CPU by
default in the app (§2). Scheduling, ADPF, an asynchronous depth readback
and compiler flags made no measurable difference once the race was at
60 fps (§3–§7). The [summary](#summary) has the before/after table.

## Method

**Statistics in the app.** `RUSTDROID_STATS=1` (`crates/ssx3-rustdroid/src/perf.rs`)
logs one `stats:` line every 5 s from a monitor thread. The engine thread only
records each present (time since the last one, the game's time
`Engine::advance` since then, `sched_getcpu`). The line has:

| Group | Fields |
|---|---|
| frames | `fps`, `vsyncs/s` (game updates per second; below 60 the game runs slow, see "catch-up" below), `frame_ms` p50/p95/p99/max present to present, `over20` (presents more than 20 ms apart), `game_ms` p50/p95/p99 |
| frame sink | per published frame in the window: `game_thread_ms`, `typed_ms` (the frame build), `wait_build_ms`, `wait_depth_ms` (the game thread waiting for the light queries' depth) |
| renderer | `build_ms`, `prepare_ms`, `encode_ms` (render thread stages), `passes`, `snapshots` (colour snapshots), `draws`, and the GPU-wait sites (`take_depth=calls x ms`) |
| CPUs | `engine_cpu` (CPU: presents the engine thread ran on), `threads` (CPU use per thread name over the window, `@` the CPU each last ran on; `ended` = threads that ended in the window, i.e. the renderer's per-frame VU workers) |
| system | cluster clocks (`cpu0`/`cpu3`/`cpu7` MHz), `gpu busy` (kgsl `gpu_busy_percentage`) and `clk`, hottest `cpu`/`gpu`/`ddr` zone, `xo` (board) and `batt` temperatures |

The engine's `timing_report` numbers are cumulative, so the reporter resets
them each window (`frame_sink::reset_timing`, `Renderer::reset_timing`). The
frame sink's wait counters are not reset by it (upstream: `WAIT_DEPTH_US` and
`WAIT_BUILD_US` stay cumulative while the frame count restarts); the reporter
takes differences. Note that this also inflates `SSX3_BENCH`'s "waits for the
depth" in the headless runner: the 12.79 ms of [m5-adreno.md](m5-adreno.md)
is the whole run's wait over the bench window's frames.

**The race.** `RUSTDROID_INPUT=@/data/local/tmp/ssx3/bra2_input.txt` plays
the reference input (`scripts/bra2_input.txt`, the headless runner's format)
on pad 1 by frame number, with `SSX3_EVENT=BRA2` and `SSX3_RIDER=moby` in
`settings.cfg`, so the app runs the same Metro City race as the headless
reference (it diverges after a while: the light queries see different depth
in the app, and the rider ends up against a wall about a minute in; the
heavy part of the course is in the first 50 s). `F:\dev\work\m5perf\app-run.sh
LABEL SECONDS [KEY=VALUE...]` (outside git) writes `settings.cfg`, waits
until the CPU is below `COOL` °C, starts the app through the launcher, takes
a screenshot of the top screen, saves logcat and the `stats:` lines, stops the
app and removes `settings.cfg`. `summ.py` there summarises the windows from
10 s to 60 s (the race; boot and loading are before):

- `fps`: the mean of the windows; `minfps`: the worst window;
- `>20ms%`: presents more than 20 ms apart (a missed VSync), in % of all;
- `p50`, `p95`: means of the windows' frame-time percentiles; `p99w`: the
  worst window's p99 (ms);
- `game50`, `game99`: the game thread per image (mean p50, worst p99);
- `wdepth`: the game thread's wait for the depth (ms per frame);
- `build`: the render thread's build (ms per frame);
- `gpu%`: the mean GPU busy sample; `cpu%`: the process's CPU use (100% =
  one core);
- `cpuT`, `gpuT`: the hottest CPU and GPU zone at the end of the run (°C).

The device keeps the screen on while plugged in for these runs
(`settings put global stay_on_while_plugged_in 7`; set back to 0 afterwards).
The CPU clocks read at their maximum in every sample (2016 / 2803 / 3187 MHz):
the Thor keeps them up while an app is in the foreground. The GPU runs at
615 or 680 MHz (its top step).

## 1. Baseline: GPU-bound

The app as it was (`base1`), and the internal resolution at half
(`SSX3_RESOLUTION=50`, `res50`):

| Run | fps | min fps | >20 ms | p50 | p95 | p99 (worst) | game p50 | game p99 | depth wait | GPU busy | CPU | CPU / GPU °C |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `base1` (1080p) | 40.8 | 28.2 | 57.0% | 25.4 | 36.4 | 46.3 | 19.1 | 43.2 | 11.8 ms | 88% | 86% | 65 / 54 |
| `res50` (960×540) | 51.4 | 40.4 | 41.6% | 19.5 | 23.8 | 31.9 | 13.9 | 30.9 | 6.6 ms | 81% | 106% | 72 / 58 |

- The **GPU** is the limit: 95–97% busy at its top clock (680 MHz) whenever
  the frame rate drops. The game thread's time is almost all waiting for the
  light queries' depth (`wait_depth_ms` 12–17 ms in the slow windows), which
  is waiting for the GPU to finish the frame two before. The CPU side is
  light: the engine thread uses ~40% of a core, the render thread ~25%; the
  frame build ~2–2.5 ms, the render thread's build/prepare/encode ~4.5/0.7/3 ms.
- The engine thread ran on the **mid cores** (cpu3–6), never on the X3.
- **Resolution** helps less than its pixel count suggests: a quarter of the
  pixels still leaves the GPU 95% busy in the heavy views. So it is not fill
  rate.
- `vsyncs/s` equals `fps` in the slow windows: catch-up does not add game
  updates here (the game itself runs slow), so the slow parts are slow motion.

## 2. The Bezier terrain's GPU programs

The renderer runs most of the game's VU1 programs as GPU vertex programs
(`SSX3_GPU_VU`, on by default) and the rest on CPU threads. Switching them
off one group at a time (`SSX3_GPU_VU_SKIP`, an upstream debug switch) found
the cost:

| Run | fps | min fps | >20 ms | p50 | p95 | p99 (worst) | game p50 | game p99 | depth wait | GPU busy | CPU | CPU / GPU °C |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `base1` (all on the GPU) | 40.8 | 28.2 | 57.0% | 25.4 | 36.4 | 46.3 | 19.1 | 43.2 | 11.8 ms | 88% | 86% | 65 / 54 |
| `cpuvu` (`SSX3_GPU_VU=0`: all on the CPU) | 58.7 | 46.6 | 5.7% | 17.2 | 18.7 | 26.8 | 9.0 | 26.1 | 1.3 ms | 39% | 160% | 80 / 64 |
| `skipbez` (`SSX3_GPU_VU_SKIP=mat1,mat2`: Bezier terrain on the CPU) | **60.1** | **59.9** | **0.2%** | 16.7 | 18.1 | 20.0 | 7.2 | 17.8 | 0.3 ms | 49% | 118% | 78 / 67 |

The Bezier terrain programs (`mat1`/`mat2`, the `vs_bezier` vertex shader)
are what keeps the Adreno busy. On a tiler the vertex work of a draw runs in
the binning pass and again in each bin the draw touches, and `vs_bezier` is
the largest program (it tessellates and clips each patch in the shader, with
the private polygon arrays that also trip the driver bug of
[m5-adreno.md](m5-adreno.md)). On the CPU the same patches cost the render
thread and its VU workers about half a mid core more, and the GPU drops to
about half load.

**Change:** the app's defaults now include `SSX3_GPU_VU_SKIP=mat1,mat2`
(`settings::APP_DEFAULTS`, below `settings.cfg`: `SSX3_GPU_VU_SKIP=` in the
file restores the engine's default). The headless runner and its reference
are unchanged. With it, the default app (`m1-bezcpu`):

| Run | fps | min fps | >20 ms | p50 | p95 | p99 (worst) | game p50 | game p99 | depth wait | GPU busy | CPU | CPU / GPU °C |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `m1-bezcpu` | 60.1 | 59.9 | 0.2% | 16.6 | 18.5 | 20.1 | 7.3 | 17.7 | 0.3 ms | 56% | 122% | 76 / 65 |

The race renders as before (terrain, rider, HUD; `runs/m1-bezcpu/shot.png`).

## 3. Scheduling: thread placement, ADPF, nice

With the race at 60 fps, the stats show where the threads run and how much
headroom is left: the engine thread uses about half of a mid core
(`ssx3-engine` 52–55%), the render thread 40–50%, the frame build 15%, the
depth thread 6%, the VU workers 20–30%; the game's time per image is 7 ms
(p50) of the 16.7 ms.

**The prime core is parked.** The engine thread ran on cpu3–6 in every
window (a handful of samples on cpu7). The Thor's kernel (WALT) has core
control on: while the load is this low, `core_ctl` keeps cpu7 paused
(`/sys/devices/system/cpu/cpu7/core_ctl/active_cpus` 0, `min_cpus` 0) and one
of the mid cores too, and a task only moves up past 95% of a mid core
(`/proc/sys/walt/sched_upmigrate`). A paused CPU is left out of every
thread's mask, so `sched_setaffinity` to cpu7 alone fails with `EINVAL`, and
Android resets the masks when it moves the process between cpusets (it does
so after the start, into `top-app`). The clocks themselves stay at their
maximum (2.80 / 3.19 GHz) whenever the game runs.

`sched.rs` therefore re-checks the masks every second from the monitor
thread and sets them again when a thread has CPUs outside its set; `auto`
keeps the engine's threads off the little cores and leaves the rest to the
scheduler. Results (each a fresh start, CPU below 55 °C):

| Run | fps | min fps | >20 ms | p50 | p95 | p99 (worst) | game p50 | game p99 | depth wait | render build | GPU busy | CPU | CPU / GPU °C |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `m1-bezcpu` (none) | 60.1 | 59.9 | 0.2% | 16.6 | 18.5 | 20.1 | 7.3 | 17.7 | 0.28 | 5.24 | 56% | 122% | 76 / 65 |
| `s-aff37` (`RUSTDROID_AFFINITY=auto`: cpu3–7 for all) | 60.0 | 59.7 | 0.2% | 16.6 | 18.4 | 20.1 | 7.3 | 17.8 | 0.30 | 5.30 | 54% | 117% | 81 / 68 |
| `s-aff` (`7/3-6`; cpu7 refused, so effectively renderer on cpu3–6) | 60.0 | 59.8 | 0.6% | 16.6 | 18.5 | 21.3 | 7.3 | 17.5 | 0.31 | 5.32 | 56% | 117% | 77 / 66 |
| `s-adpf` (`RUSTDROID_ADPF=1`) | 60.0 | 59.8 | 0.2% | 16.6 | 18.1 | 20.1 | 7.1 | 17.9 | 0.28 | 4.82 | 52% | 119% | 81 / 71 |
| `s-nice` (`RUSTDROID_NICE=-10`) | 60.1 | 59.8 | 1.9% | 16.6 | 19.1 | 24.2 | 7.4 | 17.7 | 0.34 | 5.23 | 53% | 122% | 83 / 71 |

None of them changes anything beyond run-to-run noise (the CPU temperature at
the end follows the device's starting temperature more than the setting).
The ADPF session is accepted (`APerformanceHint_createSession` for the
engine, render and frame-build threads, 16.68 ms target), but with the clocks
already at their maximum there is nothing for it to raise. So all three stay
**off by default**; they remain as settings for other devices (a phone whose
governor lets the clocks sag is where ADPF should matter).

## 4. The renderer's VU1 workers, and the headless runner's placement

The renderer runs a frame's VU1 calls (on the CPU: the Bezier terrain now,
and whatever else is not on the GPU) in chunks on `std::thread::scope`
threads spawned per frame, `available_parallelism().clamp(1, 8)` of them,
while the render thread parses their output in order. In the app they cost
20–30% of a core (`ended` in the stats), and the render thread's build is
~5 ms per frame: the app's threads are in the `top-app` cpuset and the
scheduler keeps them on the mid cores.

The headless runner, started from `adb shell`, is not in `top-app`, and its
threads land on the A510 little cores too. Restricting it to cpu3–7
(`taskset f8`) shows how much that costs (3600-frame race at 1920×1080 with
the Bezier programs on the CPU, `SSX3_BENCH=1000:3600`;
`F:\dev\work\m5perf\run-hl.sh` is `scripts/run-headless-device.sh` with a
`PREFIX` for the command):

| Run | Mean | p50 | p95 | p99 | Render build | Frame build (typed) |
|---|---|---|---|---|---|---|
| `t-all` (all CPUs, 8 VU workers) | 12.62 ms | 13.20 | 23.17 | 28.23 | 11.56 ms | 6.51 ms |
| `t-seq` (all CPUs, `SSX3_GFX_SEQ_VU=1`: no workers) | 10.34 ms | 11.15 | 17.79 | 21.13 | 7.15 ms | 6.52 ms |
| `t-37` (`taskset f8`: cpu3–7, 5 workers) | **8.34 ms** | 9.53 | 13.45 | 14.59 | 5.63 ms | 2.43 ms |
| `t-36` (`taskset 78`: cpu3–6, 4 workers) | 8.38 ms | 9.31 | 12.96 | 13.95 | 5.44 ms | 2.36 ms |

- With the little cores allowed, chunks that land on an A510 hold up the
  whole frame: one worker (`t-seq`) beats eight. On the mid cores the
  workers halve the render thread's build.
- The frame build thread (`typed frame`) is 2.6× slower on a little core.
  The headless numbers of [m5-adreno.md](m5-adreno.md) (typed frame 5.5 ms,
  "4.6× the host") were mostly this placement, not the Thor's speed.
- So in the app nothing needs changing (the workers already run on the mid
  cores, and 4 or 5 of them do as well as more). A persistent pool via
  `vu::set_offload` would serialise every chunk to bytes and back and delay
  the frame by one; it is not worth it for the ~0.3 ms of thread starts per
  frame. For **headless benchmarks on a phone, run under `taskset f8`** (or
  the device's big-core mask); the reference result is the same either way
  (the RAM hash does not depend on timing).

## 5. The depth readback

The light queries (`LensFX_v04`: how much of a light or glow is visible)
count depth samples around the light. Natively the renderer gathers one
sample per GS pixel after the 3D phase on the GPU (`depth_query.rs`:
640×448 f32, 1.1 MB, not the 1080p target: the readback is already at the
reduced resolution) and a depth thread maps it. The frame sink then hands
the queries **the depth of the frame two before**, waiting for it
(`SSX3_DEPTH_SYNC`, on by default), so they see the same depth whatever the
threads' timing; `SSX3_DEPTH_SYNC=0` takes the latest one there is without
waiting (what the browser build does).

The wait was large only because the GPU was saturated: the game thread
waited for the GPU to finish two frames back (12–17 ms in slow windows).
With the Bezier programs on the CPU it is 0.3 ms per frame on average.
`SSX3_DEPTH_SYNC=0` in the app (`d-nosync`):

| Run | fps | min fps | >20 ms | p50 | p95 | p99 (worst) | game p50 | game p99 | depth wait | GPU busy | CPU |
|---|---|---|---|---|---|---|---|---|---|---|---|
| `m1-bezcpu` | 60.1 | 59.9 | 0.2% | 16.6 | 18.5 | 20.1 | 7.3 | 17.7 | 0.28 ms | 56% | 122% |
| `d-nosync` (`SSX3_DEPTH_SYNC=0`) | 60.1 | 59.8 | 0.2% | 16.6 | 18.1 | 19.6 | 7.2 | 17.8 | 0.00 ms | 50% | 119% |

The wait goes, nothing else changes (the game thread's occasional 16–18 ms
images are the game's own work, not the depth). So no engine patch is
needed and the app keeps the deterministic default; `SSX3_DEPTH_SYNC=0` in
`settings.cfg` is there for a device whose GPU is the limit. (The sink waits
for the depth even when `SSX3_DEBUG_LENSFX_VIS` forces the queries, so the
headless reference runs wait too.)

## 6. Resolution, GPU load and presenting

| Run | fps | min fps | >20 ms | p50 | p95 | p99 (worst) | game p99 | GPU busy | CPU / GPU °C |
|---|---|---|---|---|---|---|---|---|---|
| `m1-bezcpu` (1920×1080) | 60.1 | 59.9 | 0.2% | 16.6 | 18.5 | 20.1 | 17.7 | 56% | 76 / 65 |
| `g-res150` (`SSX3_RESOLUTION=150`: 2880×1620) | 58.0 | 50.9 | 7.1% | 17.2 | 19.6 | 26.1 | 25.5 | 77% | 86 / 80 |

At the panel's 1080p the GPU is about half busy (615 MHz most of the time,
the step below its top); 150% does not fit. Headless at 1920×1080 (all
CPUs), the Bezier programs on the GPU cost 20.7 ms per frame against
12.6 ms on the CPU (`hl-1080`, `hl-1080bez`).

The display runs at 60.00 Hz during the race (`dumpsys SurfaceFlinger`:
`refresh-rate 60.00 Hz`, VSYNC period 16.67 ms; the 120 Hz mode is not used
at the 60 Hz game rate), and the presenter uses FIFO with a frame latency
of 2: present-to-present p50 is 16.6–16.7 ms with 0.1–0.2% of the intervals
over 20 ms.

## 7. Compiler flags

The Android targets build for plain ARMv8-A (`neon` only); atomics go
through the outline helpers (`__aarch64_cas4_acq` and friends, 6% of the
app's CPU samples, see §9).

- `-C target-cpu=cortex-x3` **does not run** on the Thor: the binary dies at
  once with `SIGILL`. The Snapdragon 8 Gen 2 has SVE/SVE2 and MTE switched
  off (`/proc/cpuinfo`: no `sve`, `sve2`, `mte`), and `cortex-x3` implies
  them. Any `target-cpu` for this SoC needs `-sve,-sve2,-mte` or an explicit
  feature list.
- `-C target-feature=+v8.2a,+lse,+rcpc,+dotprod,+fp16` (all in the Thor's
  `Features`), headless at 1080p with the Bezier programs on the CPU, under
  `taskset f8`, alternating with the default build to cancel the device
  warming up:

| Build | Runs (mean frame) | Render build | Frame build |
|---|---|---|---|
| default (ARMv8-A) | 8.41, 8.48, 8.55, 8.94 ms | 5.70, 5.74, 5.76, 6.30 ms | 2.46–2.56 ms |
| `+v8.2a,+lse,+rcpc,+dotprod,+fp16` | 8.36, 8.77 ms | 5.58, 6.06 ms | 2.50–2.61 ms |

At most ~3% on the render thread, inside the run-to-run spread. The build
scripts pass `CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS` through (cargo
joins it with `.cargo/config.toml`'s `--build-id` flags), so an opt-in
build needs no script change:

```sh
CARGO_TARGET_DIR='F:\dev\build\android-v82' \
CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C target-feature=+v8.2a,+lse,+rcpc,+dotprod,+fp16" \
    scripts/build-native.sh arm64-v8a
```

(its own target directory, since changing flags rebuilds every crate, about
4 minutes). The default stays generic. PGO was not tried: with the race at
60 fps and about half of each budget left, it would buy power, not frames.

## 8. Thermals: ten minutes of racing

Nine scripted races back to back with no pause between them (`therm-1` to
`therm-9`, about 10.5 minutes; each restarts the app and races for 70 s):

| Race | fps | min fps | >20 ms | p99 (worst) | game p99 | GPU busy | CPU | CPU / GPU °C at the end |
|---|---|---|---|---|---|---|---|---|
| 1 | 60.0 | 59.9 | 0.2% | 20.1 | 17.7 | 50% | 118% | 81 / 70 |
| 2 | 60.1 | 59.8 | 0.1% | 19.8 | 17.9 | 56% | 122% | 84 / 73 |
| 3 | 60.0 | 59.6 | 0.3% | 19.9 | 18.1 | 56% | 123% | 86 / 74 |
| 4 | 60.0 | 59.9 | 0.1% | 19.8 | 17.9 | 55% | 123% | 84 / 74 |
| 5 | 60.0 | 59.6 | 0.1% | 20.1 | 18.0 | 52% | 123% | 85 / 75 |
| 6 | 60.0 | 59.8 | 0.2% | 20.3 | 18.0 | 49% | 119% | 86 / 76 |
| 7 | 60.1 | 59.8 | 0.3% | 20.3 | 18.1 | 53% | 119% | 86 / 76 |
| 8 | 60.0 | 59.9 | 0.2% | 19.9 | 18.0 | 50% | 119% | 87 / 76 |
| 9 | 60.1 | 59.8 | 0.2% | 20.0 | 17.6 | 50% | 119% | 86 / 76 |

The hottest CPU zone levels off at 86–87 °C, the GPU at 76 °C, the board
(`xo-therm`) at 62 °C, the battery at 29–30 °C (the Thor has a fan). The
clocks never dropped (CPU 2.80 / 3.19 GHz, GPU 615–680 MHz in every sample)
and the frame rate did not move: no throttling in ten minutes. A 30-minute
run (PLAN M5's matrix) is still to do.

## 9. Where the CPU time goes now

`simpleperf record --app io.github.stedmana.ssx3rustdroid -e cpu-clock -f 2000`
(the NDK's arm64 `simpleperf`, pushed to `/data/local/tmp`) for 25 s of the
race: 1.4 cores in all, by thread `ssx3-gfx` (render thread and VU workers)
48%, `ssx3-engine` 38%, `ssx3-frame-build` 9%, `ssx3-gfx-depth` 4%. By
library: our `.so` 69%, `libc` 20%, the Adreno driver 8%. The largest items:

| Share | Symbol | Thread |
|---|---|---|
| 4.6% | `__aarch64_cas4_acq` (outline atomic CAS: lock fast paths) | gfx 2.9, engine 1.3 |
| 4.1% | `memcpy` | gfx 2.6, engine 0.8, … |
| ~8% | scudo (`allocate` 2.1, `deallocate` 2.2, quarantine 1.0, locks 1.3, …) | mostly gfx |
| 3.9% | `ssx3_render::bezier::madd` (the Bezier VU program on the CPU) | gfx |
| 2.4% | `ssx3_render::mat3::madd` | gfx |
| 2.1% | `ssx3_ee_rt::funcs::call_indirect` | engine |
| 1.9% | `Vif1::replay` | frame build |
| 1.9% / 1.7% | `Build::plan_vu_calls` / `VuPlan::run` | gfx |
| 1.5% | `bezier::emit_strip` | gfx |

The allocator (Android's scudo) and the atomics together are about a sixth
of the CPU time; a faster global allocator in the app (`#[global_allocator]`,
e.g. mimalloc) and fewer per-frame allocations in the renderer are the
obvious next steps for power, though not needed for 60 fps. (A DWARF call
graph, `--call-graph dwarf`, did not complete on the device; the callers of
the atomics are still to find.)

## Summary

| | Before (`base1`) | After (`final`) |
|---|---|---|
| fps (race, mean / worst 5 s) | 40.8 / 28.2 | **60.0 / 59.7** |
| presents over 20 ms | 57.0% | **0.1%** |
| frame time p50 / p95 / worst p99 | 25.4 / 36.4 / 46.3 ms | **16.7 / 18.4 / 19.8 ms** |
| game thread per image p50 / worst p99 | 19.1 / 43.2 ms | 7.3 / 18.1 ms |
| game thread waiting for the depth | 11.8 ms | 0.3 ms |
| render thread build / prepare / encode | 4.4 / 0.7 / 3.0 ms | 5.2 / 0.8 / 3.1 ms |
| GPU busy (at 615–680 MHz) | 88% (95–97% in the slow parts) | 55% |
| CPU (cores) | 0.86 | 1.22 |
| hottest CPU / GPU zone after one race | 65 / 54 °C (started at 57) | 82 / 70 °C (started at 55); 86–87 / 76 °C after ten minutes |
| headless reference (default env) EE RAM | `7dcd9480…6a87a65` | **identical** (`final-ref`: 12.15 ms per frame, 82 fps) |

What helped: running the Bezier terrain's VU1 programs on the CPU, the one
change that matters (the GPU was the limit). What did not, at 60 fps: thread
affinity, ADPF, nice, the asynchronous depth, `+v8.2a` code generation (all
within noise). `SSX3_RESOLUTION` below 100 helps a GPU-bound device
somewhat; above 100 does not fit on the Thor.

Remaining ideas:
- the allocator and the atomics (§9): mimalloc as the app's global
  allocator, fewer per-frame allocations in `ssx3-gfx`;
- `vs_bezier` itself: why it is so slow on the Adreno (register spills from
  the clipper's private arrays, which the 16-entry patch makes larger; or the
  vertex work repeated per bin). Tessellating once in a compute pass instead
  of per vertex-shader invocation would give the CPU time back;
- upstream: reset `WAIT_DEPTH_US`/`WAIT_BUILD_US` in
  `frame_sink::reset_timing` (the bench's depth wait is overstated), and a
  real option instead of the `SSX3_GPU_VU_SKIP` debug switch;
- `taskset` (a `PREFIX`) in `scripts/run-headless-device.sh` for benchmarks;
- the 30-minute run and the other devices of PLAN M5's matrix (an ADPF
  session should matter where the governor lets the clocks sag);
- PGO from a race replay (for power).
