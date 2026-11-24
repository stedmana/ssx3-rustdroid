# M7: the Bezier terrain on the GPU again, and a faster allocator

_Recorded 2026-11-24, ssx3-decomp `869b2ad` + [patches](../patches/README.md)
0001–0003, wgpu 30.0.1, AYN Thor (Snapdragon 8 Gen 2, Adreno 740, driver
0676.53), Android emulator (gfxstream on an NVIDIA host)._

## Result

- **GPU Bezier terrain: fixed, and the app default again.** The old shader
  was slow because every terrain vertex carried the in-shader clipper (its
  registers and two private polygon arrays) and re-evaluated its whole
  triangle, in every bin of the Adreno's tiled passes. A compute prepass now
  evaluates each triangle (and clips each crossing one) once per frame, and
  the draws only read the results (engine patch 0003). Headless at 1080p,
  GPU-bound: **27.1 → 11.8 ms** per frame (the CPU path: 12.2). In the app
  race: 60 fps (was 41.6), GPU 52–59% busy on average (was 89%), and **less
  CPU than the CPU-Bezier default** (109–119% of a core against 123–125%).
  The images are byte-identical to the old GPU path; the EE RAM of the
  headless reference is unchanged.
- **Allocator: mimalloc**, a cargo feature on by default in both binaries:
  5–7% less CPU in the app race (render thread build −10%), a few tens of
  MB more RSS. Kept.
- New app default: everything on the GPU (no `SSX3_GPU_VU_SKIP`) with
  mimalloc: the same 60 fps as the M5 default, 104–112% CPU instead of
  123–125%. Caveat: the heaviest views take the GPU to ~90% at 680 MHz
  (the CPU path: ~80%), see §3.

## 1. Why `vs_bezier` was slow on the Adreno

The Bezier terrain's VU1 programs (`mat1`/`mat2`) run on the GPU as one
vertex shader, `vs_bezier` (`ssx3-gfx/src/gpuvu/bezier.wgsl`). The CPU plans
the draws (`ssx3_render::bezier::gpu`): per patch grid, a strip call (every
strip triangle; the shader kills those that leave the guard band) and, when
some triangle crosses it, a fan call (the program's clipper, run in the
shader, up to 7 fan triangles = 21 vertices per crossing triangle). The
draws are not indexed: vertex `k` finds its call by a binary search over the
frame's calls (`call_of`), then its triangle, and every vertex of a triangle
evaluates the whole triangle (3 clip transforms and the CLIP flags of its 3
vertices), so they all agree on the program's rules.

**How much work.** A debug count (`DBG_BEZ`, not kept) over the Metro City
race: about 720 strip calls with ~76 000 vertices and ~60 fan calls with
~8 000 vertices per frame, out of ~1 200 GPU calls and ~100 000–160 000 GPU
vertices in all. That is very little vertex work for 15 ms of GPU time.

**Variants** (headless race at 1920×1080 under `taskset f8`, frames
1000–2200 of the reference input, uncapped; the GPU is the limit in every
row, `gpu_busy` 96–99% at 680 MHz; "take-depth" is the render thread's wait
for the GPU per frame; each variant is a modified `bezier.wgsl` loaded at
run time through an experiment hook, `SSX3_GPUVU_DIR`, not kept):

| `bezier.wgsl` variant | mean ms / frame | p95 | p99 | GPU wait (take-depth) |
|---|---|---|---|---|
| as shipped (`vs_bezier`) | **27.12** | 43.07 | 46.11 | 18.54 |
| fans without the clipper (its loop gone, the arrays kept) | 22.91 | 35.21 | 38.76 | 14.57 |
| no fan path at all (crossing triangles dropped) | 17.41 | 26.03 | 28.31 | 9.41 |
| no fan path, one clip transform per vertex (no per-triangle kill) | 16.32 | 23.95 | 25.86 | 8.35 |
| every Bezier vertex killed at once (no terrain drawn) | 11.00 | 14.04 | 15.70 | 2.44 |
| Bezier programs on the CPU (`SSX3_GPU_VU_SKIP=mat1,mat2`) | 12.17 | 15.81 | 16.66 | 3.83 |

Readings:

- The **clipper in the shader** costs ~10 ms of the ~15: its loops and the
  two 16-entry private polygon arrays (`bz_poly`, `bz_next`; 2×16×32 bytes
  per invocation, which can only live in scratch memory) are in every
  invocation's register and private-memory allocation, strips included,
  because one entry point serves both. That cuts the number of waves the
  Adreno can keep in flight, and the shader's long dependent load chains
  (`call_of`'s binary search, `call_index`, `uq`, the data) are then not
  hidden. The fan draws themselves (21 invocations per crossing triangle,
  each running the whole clipper) add to it.
- What is left of a lean strip shader still costs ~5 ms over the CPU path
  for 76 000 vertices: the per-vertex work runs again in the binning pass
  and in each bin a draw touches (the terrain covers the screen), with the
  same dependent load chains per vertex.
- Recomputing the triangle 3× per vertex is ~1 ms.

So the fix is not a different clipper but no per-vertex work at all in the
draw: do each triangle once, outside the tiled render passes.

## 2. The new design: a compute prepass

Patch `0003-gfx-bezier-compute-prepass.patch` (ssx3-gfx):

- **Jobs** (`gs.rs`, `Gs::gpu_draw`): for every Bezier call of the frame,
  {its first triangle-list entry, the call, its first record} in a strips or
  a fans list, and the call's batch gets its first record (`GpuBatch::rec`).
  The records of a batch are contiguous, like its vertices.
- **Compute pass** (`lib.rs`, before the shadow pass and the frame's render
  passes, in the same encoder): `cs_bezier_strips`, one thread per strip
  triangle, evaluates the triangle once (the same `bz_clip` / `bz_flags`)
  and writes its 3 vertices; `cs_bezier_fans`, one thread per crossing
  triangle, runs the clipper once and writes its 21 vertices. A thread finds
  its job by a binary search over the (few hundred) jobs. A record is 3
  qwords: the homogeneous position `hc` and clip z exactly as `bz_out` hands
  them to `gs_vertex`, the STQ, the normal and the call's uniform base (or
  "killed"). ~84 000 records, 4 MB a frame.
- **Draw** (`vs_bezier_pre`): vertex index = record index; reads the record
  and the call's 4 GS-side uniform qwords directly (no `call_of`), and runs
  `gs_vertex` as before (`gs_vertex_q`: the same function with those qwords
  given). Killed vertices go out as before. Strips and fans draw from the
  records with the same batches, pipelines (blend/depth keys) and
  clip-depth wrapper as before; only the vertex entry point differs.
- `vs_bezier` stays: for the shadow pass (which draws every strip triangle
  whole, from the sun) and with `SSX3_BEZIER_PREPASS=0`. The prepass is on
  where the device runs compute shaders with 6 storage buffers per stage
  (the draws' bind group gets the records as binding 8 only then).
- The math is the same code in the same order, so the vertices are the
  same: the images are **byte-identical** to the old GPU path (§3).

Hardware clipping (clip distances / depth clip control) was already used
for the triangles in front of the eye; the shader clipper only runs where
the program's own clipper gives different polygons (a vertex behind the
eye), which the game shows, so it stays, but once per triangle.

## 3. Measurements

### Headless (Thor, `taskset f8`, 1920×1080, frames 1000–2200, uncapped)

| Run | mean ms | p50 | p95 | p99 | GPU wait per frame |
|---|---|---|---|---|---|
| old GPU path (`vs_bezier`) | 27.12 | 27.37 | 43.07 | 46.11 | 18.54 |
| CPU path (`SSX3_GPU_VU_SKIP=mat1,mat2`) | 12.17 | 12.22 | 15.81 | 16.66 | 3.83 |
| **new GPU path (prepass)** | **11.78** | 11.61 | 15.14 | 15.97 | 3.67 |
| (no terrain at all, lower bound) | 11.00 | 10.90 | 14.04 | 15.70 | 2.44 |

The reference run (`scripts/run-headless-device.sh`, default env: 512×448,
all CPUs, 3600 frames, bench 1000–3600). EE RAM sha256 **identical** to
`7dcd9480…6a87a65` in all four:

| Run | mean ms | p95 | p99 | render build | peak RSS |
|---|---|---|---|---|---|
| old GPU path, scudo | 13.46 | 22.63 | 25.06 | 8.02 | 490 MB |
| CPU path, scudo | 13.28 | 27.19 | 32.77 | 12.63 | 426 MB |
| new GPU path, scudo | 10.73 | 22.46 | 27.55 | 8.36 | 449 MB |
| new GPU path, mimalloc (final) | 9.26 | 16.98 | 19.86 | 7.47 | 484 MB |

(The last row ran ~2 hours after the others at another device temperature;
read the allocator's share in it with care.)

### The app race (Thor, 1080p, 60 Hz)

`F:\dev\work\m7\app-run.sh` (M5's `app-run.sh` plus RSS): BRA2 / moby with
the reference input, `RUSTDROID_STATS=1`, 70 s, windows 10–60 s
(`summ.py`); each run started at a CPU zone of 59–64 °C. S = scudo APK,
M = mimalloc APK, both built from the final source (patch 0003, new
defaults; the Bezier mode set in `settings.cfg`). cpu% = the process's CPU
(100% = one core); "worst" = the longest present interval in the windows.

| Run | Bezier | alloc | fps | min fps | >20 ms | p50 | p95 | worst p99 | worst | game p99 | render build | GPU busy mean / max window | cpu% | VmHWM | CPU / GPU °C at end |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S-old | old GPU (`SSX3_BEZIER_PREPASS=0`) | scudo | 41.6 | 28.3 | 59.4% | 26.7 | 34.9 | 44.2 | 47.9 | 43.4 | 4.53 | 89% / 97% | 89 | 676 MB | 82 / 69 |
| S-cpu | CPU (M5 default) | scudo | 60.0 | 59.7 | 0.4% | 16.7 | 18.3 | 20.1 | 21.4 | 18.1 | 5.17 | 53% / 75% | 125 | 671 MB | 80 / 67 |
| S-cpu2 | CPU | scudo | 60.0 | 59.9 | 0.4% | 16.6 | 18.5 | 20.2 | 20.9 | 17.8 | 5.23 | 55% / 82% | 123 | 624 MB | 87 / 74 |
| S-new | **new GPU** | scudo | 59.9 | 59.0 | 1.7% | 16.7 | 18.9 | 21.2 | 23.4 | 19.6 | 4.38 | 59% / 85% | 119 | 672 MB | 81 / 69 |
| S-new2 | new GPU | scudo | 59.9 | 59.0 | 1.0% | 16.7 | 18.7 | 21.4 | 22.3 | 19.8 | 3.79 | 52% / 92% | 109 | 659 MB | 82 / 73 |
| M-cpu | CPU | mimalloc | 60.1 | 59.8 | 0.2% | 16.7 | 18.5 | 19.6 | 20.5 | 18.2 | 4.75 | 56% / 77% | 115 | 695 MB | 81 / 73 |
| **M-new** | **new GPU (final default)** | **mimalloc** | 59.9 | 59.1 | 1.9% | 16.7 | 19.1 | 20.9 | 25.4 | 20.0 | 3.84 | 59% / 84% | 112 | 717 MB | 81 / 71 |
| M-new2 | new GPU (final default) | mimalloc | 59.9 | 58.8 | 1.2% | 16.7 | 18.8 | 21.1 | 24.4 | 19.5 | 3.44 | 55% / 93% | 104 | 671 MB | 82 / 73 |

Readings:

- **Old → new GPU path**: 41.6 → 59.9 fps, 59% → 1–2% of presents over
  20 ms, GPU 89% → 52–59% busy on average.
- **CPU path → new GPU path** (both scudo): the same 60 fps with ~8% less
  CPU (114% against 124% on average): the renderer's VU workers and build
  have less to do (VU workers 13–15% against 19%, build 3.8–4.4 ms against
  5.2). The GPU does about the same on average (52–59% against 53–55%) but
  more in the heaviest views (windows of 85–93% at 680 MHz against 75–82%).
  Pacing stays at 60: no window under 58.8 fps, no present over 25.4 ms
  after the start; the intervals over 20 ms (1–2% against 0.2–0.4%) are
  20–22 ms ones in the heavy views (jitter, not missed VSyncs).
- Temperatures at the end of a race are the same within the spread of the
  starting temperature (CPU 80–87 °C, GPU 67–74 °C in all).
- **mimalloc**: 115% against 124% CPU on the CPU path (−7%), 108% against
  114% on the new GPU path (−5%); the render thread's build −9 to −12%.
  VmHWM +10 to +45 MB (noisy: 624–717 MB over all runs).

### Image comparison

Headless reference run, screenshots every 300 frames (12 frames, 512×448;
`imgdiff.py`: per pixel the largest channel difference):

| Against the CPU path | mean abs diff | pixels > 8 | pixels > 32 | max |
|---|---|---|---|---|
| old GPU path | 0.111 | 0.035% | 0.016% | 126 |
| new GPU path | 0.111 | 0.035% | 0.016% | 126 |
| **new against old GPU path** | **0.000** | **0** | **0** | **0** |

The new path draws exactly what the old one drew (byte-identical images on
the Thor, and on the emulator for 5 frames); both differ from the CPU path
in a few hundredths of a percent of the pixels (IEEE floats against the
PS2's, at the edges of clipped triangles).

### Emulator (gfxstream, NVIDIA host)

The new pipelines compile and run (pipeline log: `vs_bezier_pre`; the two
compute pipelines; no validation error), and the screenshots are
byte-identical to the old path's. Timing there follows the host's load
(other agents build on the same machine): 1300-frame runs, bench
1000–1300, alternated: new 21.75 / 62.56 ms, old 23.30 / 21.61 ms, CPU
path 45.17 ms. No difference beyond that noise (an earlier pair, 77 vs
34 ms, was taken during a heavy build and did not repeat).

## 4. The allocator

`mimalloc` 0.1.52 (libmimalloc-sys 0.1.49, mimalloc v2; C built by `cc`
with the NDK's clang) as the `#[global_allocator]` of `crates/ssx3-rustdroid`
and `crates/ssx3-headless-android`, behind a cargo feature `mimalloc`, on
by default (Android only; `--no-default-features` keeps scudo, e.g.
`scripts/build-native.sh arm64-v8a -- --no-default-features`). Only Rust
allocations move; C code (driver, libc) keeps scudo.

- **TLS.** mimalloc's default initial-exec TLS makes bionic refuse to
  dlopen the app's library (`dlopen failed: TLS symbol "(null)" ... using
  IE access model`; the headless executable is fine with it). The app uses
  mimalloc's `local_dynamic_tls` feature: its TLS relocations are then
  `R_AARCH64_TLSDESC` instead of `R_AARCH64_TLS_TPREL64`.
- **16 KB pages.** The library's and the executable's LOAD segments stay
  16 KB aligned (`llvm-readelf -l`: Align 0x4000); mimalloc reads the page
  size at run time.
- **Effect.** Above: 5–7% less CPU in the race and a faster render thread,
  for a few tens of MB more RSS; RAM identity unchanged. Kept.

## 5. Reproduce

```sh
. /f/dev/env.sh
export CARGO_TARGET_DIR='F:\dev\build\android'
scripts/build-headless.sh arm64-v8a     # patches 0001-0003 first
SERIAL=THOR_SERIAL FRAMES=3600 BENCH=1000:3600 SHOT_EVERY=300 scripts/run-headless-device.sh ref
# for comparison: EXTRA_ENV="SSX3_BEZIER_PREPASS=0" (old shader),
# EXTRA_ENV="SSX3_GPU_VU_SKIP=mat1,mat2" (CPU path)
scripts/build-native.sh arm64-v8a       # mimalloc; add -- --no-default-features for scudo
```

Work files (outside git): `F:\dev\work\m7\` (`hl.sh`, `app-run.sh`,
`summ.py`, `imgdiff.py`, `runs/`).

## Next

- The heaviest views still take the GPU to ~90% at 680 MHz (the CPU path:
  ~80%). The draws read 48-byte records with storage-buffer loads and are
  not indexed (3 vertex invocations per triangle); an index buffer over
  per-grid-point records, or keeping the records of unchanged patches
  across frames, would cut that further.
- Upstream: patch 0003 (with 0001) is worth sending.
- The CI's Android clippy was not run locally for these changes (host
  clippy and tests pass).
