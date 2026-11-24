# M5: performance on the AYN Thor

_Recorded 2026-11-24, ssx3-decomp `869b2ad` + [patches](../patches/README.md),
AYN Thor (Snapdragon 8 Gen 2: cpu0–2 Cortex-A510 at 2.02 GHz, capacity 280;
cpu3–6 A715/A710 at 2.80 GHz, capacity 855; cpu7 Cortex-X3 at 3.19 GHz,
capacity 1024; Adreno 740 at up to 680 MHz; Android 13), 1920×1080 top
screen at 60 Hz. Goal: a steady 60 fps race at 1080p without changing the
headless reference run._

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
