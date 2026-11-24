# M5: the Adreno 740 "device lost" (AYN Thor)

_Recorded 2026-11-24, ssx3-decomp `869b2ad` + [patches](../patches/README.md),
wgpu 30.0.1, AYN Thor (Snapdragon 8 Gen 2, Adreno 740, Android 13, Qualcomm
Vulkan driver build 69e13475cb / "0676.53" of 12/27/23 at
`/vendor/lib64/hw/vulkan.adreno.so`)._

## Result

**Fixed.** The renderer lost its device because the Adreno driver **failed to
compile one pipeline**: the GPU-vertex Bezier terrain program (`vs_bezier`).
The GPU never hung. The cause is a driver shader-compiler bug triggered by
the size of the Bezier clipper's two private arrays. Giving them 16 entries
instead of 9 avoids it and gives the same results
(`patches/0001-gfx-bezier-clipper-arrays-for-adreno.patch`, applied by the
build scripts). With it:

- the reference race (BRA2, moby, 3600 frames, scripted input) runs on the
  Thor with **EE RAM byte-identical** to the desktop:
  `7dcd94807ff07c8bb8cf6146dc73daa0b71f878aeaf5f0665f5b509d6ab87a65`;
- headless, uncapped, it runs at **74 fps** (13.5 ms per frame) over the
  whole run.

## Symptom

About frame 96, when the race scene first draws terrain:

```
[gs] GPU device lost (Unknown): Unexpected error variant (driver implementation is at fault)
thread 'ssx3-gfx-depth' panicked ... Buffer::map_async ... 'ssx3-gfx depth readback' is invalid
thread 'ssx3-gfx' panicked ... Queue::write_buffer ... 'ssx3-gfx verts' is invalid
[gfx] no depth for frame 97: the light queries go without   (then every frame, ~10 s each)
```

With a pipeline cache from an earlier run, the pipeline-prewarm thread
compiles the bad pipeline at start-up, so the loss shows up around frame 40.

## Evidence

- `logcat`, at the same time as the loss (the thread was the prewarm
  thread or the render thread):
  ```
  I AdrenoVK-0: Failed to link shaders.
  I AdrenoVK-0: Pipeline create failed
  ```
- `dmesg` is readable on the Thor (SELinux is permissive), but it shows no
  kgsl fault, hang or snapshot. The GPU did not fault.
- wgpu-hal 30 maps every `vkCreate*Pipelines` error other than out-of-memory
  to `DeviceError::Unexpected` (`map_pipeline_err`). wgpu-core
  (`Device::handle_hal_error`) treats `Unexpected` like `Lost` and **loses
  the device**. So a driver that rejects one shader takes down the whole
  renderer, and every later call fails validation (the panics above).

## Bisect

Fast repro: `F:\dev\work\m5\try.sh LABEL [K=V...]` (outside git). It is a
wrapper around `scripts/run-headless-device.sh` with a fresh per-run pipeline
cache (`SSX3_CACHE_ROOT`) and FRAMES=200. It kills the run as soon as the log
reports the loss and counts AdrenoVK failure lines. A losing run takes about
3.5 s on the device; with the adb push, about 40 s round trip.

| Setting | Lost? |
|---|---|
| defaults | **yes** (frame ~96; ~40 with a warm cache) |
| `SSX3_CLIP_DEPTH=0` (no DEPTH_CLIP_CONTROL / clip distances: `fs_gpu` with frag depth) | **yes** |
| `SSX3_GPU_VU=0` (all VU programs on the CPU) | no |
| GPU VU on, only `mat1,mat2` (Bezier terrain) on the GPU | **yes** |
| only `mat3` (meshes + strips) / `mat3strip` / `mat4` / `mat5` / `mat6` on the GPU | no / no / no / no / no |
| `SSX3_GPU_VU_SKIP=mat1,mat2` (Bezier on the CPU, the rest on the GPU) | no (a runtime workaround) |

With the pipeline log (`SSX3_GFX_PIPELOG=1`, patch 0002), the failing
pipeline is the first `vs_bezier` one (`LIT 0`, clip-depth, any blend/depth
key). Every other pipeline before and after it is created fine.

### The shader

A standalone probe made the shader bisect take seconds instead of minutes.
`F:\dev\work\m5\wgslprobe` is a 100-line wgpu program (outside git). For each
WGSL file it gets a fresh device and creates one pipeline the way
`gpu_pipeline` does (auto layout; same features, formats and `LIT`), then
prints OK or LOST. `compose.py` builds the module the way `draw.rs` does:
`GPUVU_SOURCES` + `NO_SHADOW`, plus the clip-depth rewrite. `probe.sh` pushes
and runs it. It reproduces the failure in about 100 ms per variant:

| `bezier.wgsl` variant | Result |
|---|---|
| upstream | LOST (clip-depth and frag-depth) |
| clipper body = `return 0u` | OK |
| clipper without the intersection math / with 1 plane / without `break` / without the `%` / without dynamic `v[l]` / with `bz_poly = bz_next` | all LOST |
| clipper arrays as function locals instead of `var<private>` | LOST |
| clipper rewritten without `continue` and `break`, or with fixed-count loops, or with `loop {}` | all LOST |
| arrays (and bounds) of 4, 6, 7, 10, 11, 12, 16 | OK |
| arrays (and bounds) of **8, 9** | **LOST** |
| arrays of 10, 12 or 16 with the bounds still 9 | OK |

Simplified clippers with the same loop structure also pass or fail with no
pattern a source-level rule explains. The trigger is the private arrays
having 8 or 9 elements, probably in how the compiler lays them out in
registers. With 10 or more, or 7 or fewer, `vs_bezier` links. Every other
entry point links with every `LIT` (0 and 63), in both clip-depth modes. The
shadow module's `vs_bezier` / `fs_shadow` links even unpatched, because there
the clipper is dead code (`SHADOW_PASS`).

### Fix

`bz_poly` and `bz_next` become `array<BzVert, 16>` with a comment. The
clipper still caps polygons at 9 vertices (`m < 9u`, `min(m, 9u)`). Every
index is below 9, as before: the writes are guarded, the reads are `< n ≤ 9`,
and the fan read is `k + j ≤ k + 2 < n`. So no clamp ever triggers and the
output is unchanged. The cost is a little more private memory, in a path
that only runs for triangles across the guard band.

Applied as `patches/0001-gfx-bezier-clipper-arrays-for-adreno.patch`.
`scripts/apply-patches.sh` applies it (and the diagnostic 0002), and
`scripts/build-headless.sh` and `scripts/build-native.sh` call that script
first.

## Driver alternatives (not needed now)

- **Qualcomm updatable driver.** `ro.gfx.driver.1` is
  `com.qualcomm.qti.gpudrivers.kalama.api33`, but that package is an 8.5 KB
  stub in `/vendor/app` (version 0.1.0, no native libs:
  `assets/sphal_libraries.txt`, `whitelist.txt`). There is no newer driver
  on the device to opt the app into.
- **Mesa Turnip.** Not tried. ssx3-120 ships it because the Qualcomm driver
  loses composite draws at random. wgpu 30 has what it takes:
  `ash::Entry::load_from("libvulkan_freedreno.so")`, `vkCreateInstance` on
  that entry, then `wgpu_hal::vulkan::Instance::from_raw(entry,
  raw_instance, …)` and `wgpu::Instance::from_hal::<Vulkan>`. From there
  adapters and devices come out as usual (`create_adapter_from_hal` and
  `create_device_from_hal` exist too). The engine would need a hook so
  `ssx3-ps2::gpu` takes an injected instance or context; PLAN M6 already
  wants one for a Vulkan-only instance. Estimate: about a day, plus
  bundling Turnip with the APK. ARMSX2 and ssx3-120 also need an
  adrenotools-style namespace shim (`hw_get_module` returning `-ENOENT`).
  Worth doing if the proprietary driver shows real misrendering; this bug
  doesn't need it.

## Performance (first real-device numbers)

The reference race with `SSX3_BENCH=1000:3600` and six screenshots, headless
and uncapped (`F:\dev\work\m5\runs\thorRef`):

| | Thor (Adreno 740) | Host (M1 doc) | Emulator (M1 doc) |
|---|---|---|---|
| 3600 frames | **48.4 s, 13.46 ms/frame (74.3 fps)**; wall 48.8 s | 29.7 s, 8.25 ms | 93.7 s, 26.0 ms |
| Bench 1000..3600, game thread per frame | **mean 11.98 ms (83 fps), p50 11.42, p95 22.03, p99 24.57, max 41.96** | mean 8.33, p95 14.06, p99 17.67 | mean 24.42, p95 49.46, p99 83.09 |
| Frame sink (game thread): typed frame | 5.50 ms | 1.19 ms | 2.99 ms |
| Game thread waits for the depth readback | 12.79 ms (reported as for the emulator) | 0.07 ms | 32.64 ms |
| Render thread: build / prepare / encode+submit | 6.91 / 0.55 / 2.99 ms | 3.79 / 0.48 / 1.69 ms | 9.22 / 9.60 / 11.46 ms |
| Render thread waits on `gfx-take-depth` | 7.81 ms per frame | | |
| Per frame | 18.3 passes, 8.6 colour snapshots, 9.7 target switches, 491 draws | | |
| Boot | 0.13 s | 0.86 s | 2.18 s |
| Peak RSS | 494 MB | | 278–284 MB |

The six screenshots look the same as the emulator's at a glance (the bytes
differ: a different GPU).

Readings:
- A 60 Hz race is within reach. The mean is 12 ms, but p95 and p99 (22–25 ms)
  are over 16.7 ms. 120 Hz is not.
- The synchronous depth readback for the light queries is the largest single
  cost: the render thread waits ~7.8 ms per frame in `gfx-take-depth`, and
  the game thread waits on that. Making it asynchronous (PLAN M5) is the
  first optimisation to try.
- The typed-frame build is 4.6× the host's. That is CPU-side frame building
  on the big core. (Later found to be mostly placement: started from
  `adb shell`, the runner's threads also land on the little cores; under
  `taskset f8` the typed frame is 2.4 ms. And the "waits for the depth" of
  `SSX3_BENCH` is the whole run's wait over the bench window's frames. See
  [m5-performance.md](m5-performance.md) §4, Method.)

## Other settings

Checked with the fix in place: 900 frames each, fresh pipeline cache,
`try.sh`. No device loss and no AdrenoVK failure in any of them. The times
include boot, loading and first-use pipeline compiles, so they compare only
with each other.

| Settings | Lost? | 900 frames |
|---|---|---|
| defaults (600 frames, `u2-fix600`) | no | 8.1 s wall |
| `SSX3_FAST_MATH=1` | no | 15.4 s (58.6 fps) |
| `SSX3_RENDER_SCALE=2` | no | 17.6 s (51.2 fps) |
| `SSX3_AA=fxaa SSX3_AO=1 SSX3_BLOOM=modern SSX3_SNOW=1` | no | 16.6 s (54.1 fps) |
| `SSX3_SHADOWS=1` (shadow pipelines, lit `LIT` variants) | no | 20.6 s (43.8 fps) |
| `SSX3_SHADOWS=1 SSX3_SHADOW_SHOW=factor` (`LIT` = 63) | no | 23.0 s (39.1 fps) |

Note that the headless runner draws at the PS2 frame size (512×448). The app
draws at the panel's 1920×1080 (below).

## The app on the Thor

`scripts/build-native.sh arm64-v8a` (patches applied), then `./gradlew
assembleDebug` and `adb install -r`. The launcher found the development
disc copy at `/data/local/tmp/ssx3/ssx3.iso` by itself, so no copy into
external storage was needed. Screenshots are in `F:\dev\work\m5\`:

| | Top screen (1920×1080) | Bottom screen (1240×1080, HWC display 3, id 4630946482288158084) |
|---|---|---|
| Title ("Press START") | `app-title.png` | `app-title-bottom.png`: the companion pad |
| Metro City race (`SSX3_EVENT=BRA2`, `SSX3_RIDER=moby` in `files/settings.cfg` for the test, removed afterwards) | `app-race.png`: the race renders correctly (HUD, rider, city, lights) | `app-race-bottom.png`: the companion pad |

There was no device loss and no AdrenoVK failure. Pacing from logcat
(`engine_thread: pacing`, every 10 s; display 60 Hz, game 60 Hz, locked):

- Boot, intro and title: **60.0–60.1 fps** (16.6 ms per frame, 1.6 ms of
  game per VSync).
- Race at 1080p, no input (the rider stands near the start), 2 minutes:
  **27–60 fps**, varying with the view: 41, 36, 58, 60, 45, 40, 58, 46, 36,
  27, 29. The time goes to the game thread ("per VSync 16–36 ms game"), not
  to the present. Most of it is probably the light queries' synchronous
  depth readback, at 1080p now; the headless bench above shows the same wait
  at 512×448. The phone was at about 65 °C, GPU clock 680 MHz.

So the app works end to end on the Thor. Holding 60 fps in a race is the
next M5 performance task: an asynchronous depth readback, and checking
`SSX3_RENDER_SCALE` and the render size.

## Reproduce

```sh
. /f/dev/env.sh
scripts/build-headless.sh arm64-v8a        # applies patches/ first
SERIAL=THOR_SERIAL FRAMES=3600 BENCH=1000:3600 SHOT_EVERY=600 \
    scripts/run-headless-device.sh thorRef
# pipeline log on a lost device:
SERIAL=THOR_SERIAL FRAMES=200 EXTRA_ENV="SSX3_GFX_PIPELOG=1" scripts/run-headless-device.sh pipelog
adb -s THOR_SERIAL logcat -d -s AdrenoVK-0    # "Failed to link shaders"
```
