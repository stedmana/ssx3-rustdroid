# M1: headless proof on Android

_Recorded 2026-11-23, ssx3-decomp `869b2ad`, Rust 1.100.0, NDK r30, cargo-ndk 4.1.2._

## Result

**Pass.** The reference race (BRA2, moby, 3600 frames, scripted input;
[m0-baseline.md](m0-baseline.md)) run by `ssx3-headless-android` on the Android
emulator leaves EE RAM **byte-identical** to the desktop `ssx3-headless`:

| Run | Where | EE RAM SHA-256 |
|---|---|---|
| refA, refB (M0) | desktop `ssx3-headless.exe`, Windows | `7dcd94807ff07c8bb8cf6146dc73daa0b71f878aeaf5f0665f5b509d6ab87a65` |
| hostA | `ssx3-headless-android.exe`, Windows | `7dcd94807ff07c8bb8cf6146dc73daa0b71f878aeaf5f0665f5b509d6ab87a65` |
| hostBench | same, plus `SSX3_BENCH=1000:3600` and `--shot-every 600` | `7dcd94807ff07c8bb8cf6146dc73daa0b71f878aeaf5f0665f5b509d6ab87a65` |
| **emuA** | **`ssx3-headless-android`, Android emulator x86_64** | **`7dcd94807ff07c8bb8cf6146dc73daa0b71f878aeaf5f0665f5b509d6ab87a65`** |
| emuBench | same, plus bench and screenshots | `7dcd94807ff07c8bb8cf6146dc73daa0b71f878aeaf5f0665f5b509d6ab87a65` |

Beyond the hash:
- The emulator's log matches the desktop's line for line once timings are
  removed. That covers the 60 status lines, the thread and semaphore dump,
  the per-thread cycle counts (`[(0, 13595), (1, 3450), …]`), the syscall
  counts and `misses: {}`.
- The six screenshots (frames 600–3600) are byte-identical between the
  emulator and the host build.
- No warnings and no panics. `halted: None`.

So, on Android (bionic, x86_64), all of these work:
- corosensei guest threads on a 64 MiB engine thread;
- the generated EE code and the hand-written functions;
- the IOP and the file layer;
- determinism;
- wgpu Vulkan without a window.

The emulator was the only device available. Running on an AArch64 phone is
still to do: the `arm64-v8a` binary builds (below), and
`scripts/run-headless-device.sh` runs it unchanged.

## What was built

- **Workspace** at the repo root: `Cargo.toml` (`members = ["crates/*"]`,
  `exclude = ["ssx3"]`, upstream's `[profile.release]` and `[profile.game]`
  with incremental off), `.cargo/config.toml` (incremental off, and
  `--build-id=sha1` on Android targets), `.gitattributes`. `Cargo.lock` was
  seeded from ssx3-decomp's, so the dependency versions (wgpu 30.0.1,
  corosensei 0.3.4, …) are the desktop's.
- **`crates/ssx3-headless-android`** (bin `ssx3-headless-android`):
  - It depends on `ssx3-engine` only (`default-features = false,
    features = ["ee-threads"]`), with no other crates.
  - `run.rs` follows upstream `headless.rs` statement for statement wherever
    it touches the game: positional frame count, `--shot-every`,
    `SSX3_INPUT`, `SSX3_RAM_DUMP`, `SSX3_SHOTS`/`SSX3_SHOT_FROM`,
    `SSX3_BENCH`, the test knobs, and the exit reports in the same order.
  - It leaves out the `emu-gs`/`callprof`-only parts, which the desktop
    default build doesn't have either. Runtime misses are printed instead of
    being appended to `generated/entries.txt`.
  - It adds:
    - the `[adapter]` lines (wgpu adapter info, enabled features, limits);
    - the boot time;
    - a summary line (frames, fps, `timing_report`, halted);
    - peak RSS (`/proc/self/status`).
  - Roots come from `--data-root`/`--save-root`/`--cache-root` or
    `SSX3_DATA_ROOT`/`SSX3_SAVE_ROOT`/`SSX3_CACHE_ROOT`.
    - On Android, an unset root defaults to the executable's folder (saves
      in `saves/`, cache in `cache/`), because `repo_root()` is baked in at
      compile time.
    - On the host, unset roots keep the engine's defaults, exactly like the
      desktop runner.
  - The engine runs on a `std::thread` with a 64 MiB stack.
  - 4 unit tests cover argument, root and `SSX3_INPUT` parsing:
    `cargo test --profile game -p ssx3-headless-android`.
- **`scripts/build-headless.sh [arm64-v8a|x86_64|host]`** and
  **`scripts/run-headless-device.sh LABEL`** (see below). The reference input
  is in `scripts/bra2_input.txt`.

No upstream change was needed (`patches/` is not used).

## Builds

`CARGO_TARGET_DIR=F:\dev\build\android`, `--profile game`, `-j 24`, each one a
clean build of the engine for that target:

| Target | Command | Time | Binary |
|---|---|---|---|
| x86_64-pc-windows-msvc | `scripts/build-headless.sh host` | 4 min 29 s | `game\ssx3-headless-android.exe` |
| x86_64-linux-android (API 29) | `cargo ndk -t x86_64 -P 29 build --profile game -p ssx3-headless-android -j 24` | 3 min 33 s | 69 MB, not stripped, GNU build ID |
| aarch64-linux-android (API 29) | `scripts/build-headless.sh arm64-v8a` | 4 min 42 s | 63 MB, not stripped, GNU build ID |

The Android builds worked the first time, with no warnings. `NEEDED`:
`libdl`, `libandroid`, `libaaudio` (cpal links it even with `Audio::Off`),
`liblog`, `libm`, `libc`.

## Device

| | |
|---|---|
| AVD | `ssx3_test`, `sdk_gphone64_x86_64`, API 35, 6 vCPUs (host i9-13900K), 6 GB RAM, 4 KiB pages, kernel 6.6.50-android15 |
| GPU | gfxstream Vulkan 1.3, passed through to the host RTX 4090 |
| Disc | `adb push` to `/data/local/tmp/ssx3/ssx3.iso`: 91 s at 31 MB/s from the USB drive. The SHA-256 on the device matches the host's (`3c2f8eb1…61ebf5`). |

wgpu (all backends, `HighPerformance`, chosen inside `ssx3_ps2::gpu`) picked
**Vulkan** on its own:

```
[adapter] Vulkan DiscreteGpu "NVIDIA GeForce RTX 4090" (vendor 0x10de, device 0x2684), driver "NVIDIA" "621.24"
[adapter] device features: Features { features_wgpu: FeaturesWGPU(PIPELINE_CACHE), features_webgpu: FeaturesWebGPU(DEPTH_CLIP_CONTROL | CLIP_DISTANCES) }
[adapter] limits: texture 2d 32768, storage buffers/stage 524288, storage buffer 2147483644 B, workgroup storage 49152 B, invocations 1024
```

All three optional features the engine asks for are enabled.
`WGPU_BACKEND=vulkan` was not tried because GL was never chosen. It would have
no effect anyway: the engine builds its instance with
`InstanceDescriptor::new_without_display_handle()` (all backends), which
ignores wgpu's environment variables. A Vulkan-only instance needs an engine
hook (an injected `GpuContext` or a backend setting; see PLAN M6).

## Performance

| | Host (Windows, same binary code) | Emulator |
|---|---|---|
| 3600 frames, no bench (hostA / emuA) | 67.1 s (hostA shared the CPU with the x86_64 build) | 116.8 s (30.8 fps, 32.5 ms/frame); wall 120.8 s |
| 3600 frames, bench + 6 shots | 29.7 s, 8.25 ms/frame (121 fps), alone on the machine | 93.7 s, 26.0 ms/frame; wall 94.8 s |
| Bench 1000..3600, game thread per frame | mean 8.33 ms, p50 7.85, p95 14.06, p99 17.67, max 59.2 | mean 24.42 ms, p50 24.22, p95 49.46, p99 83.09, max 402.9 |
| Frame sink (game thread): typed frame | 1.19 ms | 2.99 ms |
| Game thread waits for the depth readback | 0.07 ms | **32.64 ms** |
| Render thread: build / prepare / encode+submit | 3.79 / 0.48 / 1.69 ms | 9.22 / 9.60 / 11.46 ms |
| Boot | 0.86 s | 2.18 s |
| Peak RSS | n/a | 278–284 MB |

The emulator's frame time is dominated by **GPU round-trips through
gfxstream**, not by the game:
- The game thread's own work (typed frame 3 ms) is about 2.5× the host's,
  which is plausible for a 6-vCPU VM.
- The game thread waits about 25–33 ms per frame for the previous frame's
  depth readback (`gfx-take-depth`). Prepare and encode+submit are also
  5–7× the host's.

These are emulator artefacts (every Vulkan call and readback crosses the
guest/host pipe), so they say nothing about a phone's GPU. The CPU side
suggests a modern phone will be fine. Still, the synchronous depth readback is
the first thing to watch on real hardware (PLAN M5: keep it async).

The two emulator runs differ in speed (32.5 vs 26.0 ms/frame). emuA ran
first, with an empty pipeline cache (`/data/local/tmp/ssx3/cache`), which
probably accounts for most of the difference. Both leave the same
RAM.

## Reproduce

```sh
. /f/dev/env.sh
scripts/build-headless.sh x86_64                  # or arm64-v8a for a phone
SERIAL=emulator-5554 scripts/run-headless-device.sh emuA
# optional: BENCH=1000:3600 SHOT_EVERY=600 FRAMES=... NATIVE_LENSFX=1 EXTRA_ENV="K=V ..."
```

`run-headless-device.sh` does the following:
1. Pushes the binary for the device's ABI to `/data/local/tmp/ssx3/`.
2. Pushes the disc, once (again only when its size changes).
3. Writes the run's environment (the desktop recipe with device paths, and
   `SSX3_INPUT` from `scripts/bra2_input.txt`) to an `env.sh`, plus a small
   `run.sh`, so there is no giant command line. Each run gets a fresh
   directory under `/data/local/tmp/ssx3/runs/LABEL` (so a fresh memory card).
4. Runs the race and pulls `log.txt`, `shots/` and `ram.bin` into
   `F:/dev/work/m1/runs/LABEL`.
5. Compares the hash with the desktop reference (`REF`, default
   `F:/dev/work/m0/runs/refA/ram.sha256`). It prints MATCH or DIFFERENT and
   exits non-zero on a difference.

The host check used `F:\dev\work\m1\run_host.sh`, which is M0's `run_ref.sh`
pointed at `ssx3-headless-android.exe`.

## Next

- Run the same race on an arm64 phone (the AArch64 codegen, the NEON VU path,
  16 KiB pages, a real Vulkan driver).
- Collect `adapter`, features and frame times there.
