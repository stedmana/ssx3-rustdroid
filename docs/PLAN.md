# SSX 3 on Android: initial port plan

_Drafted 2026-11-23, against ssx3-decomp `869b2ad`._

## TL;DR

- **Feasible, and the risk is mostly app plumbing rather than the game.** ssx3-decomp is already a
  library (`ssx3-engine`) with a documented front-end API (`docs/frontends.md`). It has no x86
  code and already runs on ARM64 (Apple Silicon, including a NEON VU path) and in a browser.
  The author explicitly expects an Android app to be "a front end in its own repository" that
  uses ssx3-decomp as a git submodule.
- **Performance looks fine on flagships.** The game thread takes about 3.5 ms per frame on
  Apple Silicon, so the estimate for a Snapdragon 8 Gen 2+ is roughly 5–6 ms against a 16.7 ms
  budget. A separate C++ recompilation of SSX 3 (ssx3-120) already holds 120 Hz on Adreno phones.
- **Someone has already started.** `brad-richardson/ssx3-decomp`, branch `android-app`, is about
  2.2k lines: a NativeActivity + winit bootstrap, lifecycle handling and audio reconnect. It is
  built *inside* the desktop crate and is 131 commits behind upstream. Its controller support
  is keyboard-only, and there are no touch controls and no in-app ISO import. Use it as a
  reference, not as the base. It is fetched in your checkout as the `brad` remote:
  `git diff 94a28385f brad/android-app`.
- **Approach:** a new repo `ssx3-android` (this folder) containing:
  - ssx3-decomp as a submodule;
  - a Rust `cdylib` on `android-activity` (**NativeActivity, no winit, no gilrs**);
  - a thin Kotlin shell for the ISO picker, controllers and settings;
  - wgpu on **Vulkan only**.
- **First proof point, before any app work:** run a headless build on a phone over `adb` and
  check that its RAM after a scripted race is identical to the desktop's.

## Status (2026-11-24, M8)

| Milestone | State | Record |
| --- | --- | --- |
| M0 desktop baseline | **done** | [m0-baseline.md](m0-baseline.md): the reference race's EE RAM hash |
| M1 headless on Android | **done**: RAM byte-identical on the emulator (x86_64) and, since M5, on the AYN Thor (arm64) | [m1-headless.md](m1-headless.md) |
| M2 first playable APK | **done** | the app: `crates/ssx3-rustdroid`, `android/` |
| M3 controls | **done**: gamepads, touch overlay, the Thor's bottom screen as a pad | [controls.md](controls.md), [dual-screen.md](dual-screen.md) |
| M4 import and polish | **done** (emulator; Thor checks pending: 120 Hz switching, real audio disconnects) | [m4-import-audio.md](m4-import-audio.md), [settings.md](settings.md) |
| M5 performance and devices | **in progress**: the Adreno 740 device loss is fixed (patch 0001); races run at 27–60 fps on the Thor; next is the asynchronous depth readback | [m5-adreno.md](m5-adreno.md) |
| M6 upstream and packaging | **in progress**: `scripts/build-apk.sh` (disc to signed release APK, 16 KB checks), release signing with a per-user key, CI (`.github/workflows/ci.yml`), the public README, upstream drafts ([upstream.md](upstream.md)); not sent upstream yet | this plan, M6 below |
| M7 GPU Bezier terrain and allocator | **done** (Thor, emulator): the Bezier terrain's GPU vertices from a compute prepass (patch 0003; 27 → 12 ms per frame headless at 1080p, races at 60 fps with less CPU than the CPU path), so the app no longer moves the terrain to the CPU; mimalloc as the Rust allocator of the app and the headless runner | [m7-gpu-bezier-alloc.md](m7-gpu-bezier-alloc.md) |
| M7 custom Vulkan drivers | **done** (Thor): Mesa Turnip through libadrenotools (patch 0010), an in-app driver manager (GitHub downloads, import, choose), crash and load-failure fallback to the system driver | [m7-turnip.md](m7-turnip.md) |
| M7 HD texture packs | **done** (desktop, emulator, Thor at 60 fps): PCSX2 packs (e.g. Bl4ckH4nd's HD pack) work as they are, by computing PCSX2's texture names in the renderer (patch 0020); a Texture packs screen (import zip/folder, order, on/off, delete, dumping) | [m7-texture-packs.md](m7-texture-packs.md) |
| M7 live race map | **done** (emulator, Thor): the second screen shows the course, the riders and the standings during races, read from guest RAM only (`crates/ssx3-racemap`, `src/map/`); course or follow view, outline or pixel style | [m7-live-map.md](m7-live-map.md) |
| M7 integration | **done**: the four M7 branches merged on `main`; engine patches 0001–0003, 0010, 0020 apply in order on a clean submodule | this table |
| M8 native widescreen | **done** (desktop, emulator): `SSX3_HUD=wide` (default) puts the race HUD's elements at the screen's edges and lets menu backgrounds, fades and tints fill the screen, renderer only (patch 0040); `4:3` is byte-identical to before | [m8-widescreen.md](m8-widescreen.md) |
| M8 FPS readout | **done** (Thor): `RUSTDROID_FPS`: fps, 1% low (slowest 1% of frames over 10 s), frame time and a graph, in any corner or on the second screen | [settings.md](settings.md), [controls.md](controls.md) |
| M8 120 fps | **done as an option** (Thor): `RUSTDROID_FRAME_RATE=120` asks the display for 120 Hz and runs the game at 120 updates a second; patches 0050–0052 fix rider pose speeds, spray fade, air camera swing and chase-camera turning at 120. The Thor holds ~118 fps after the first minute but 68–97 in the busy start, so 60 stays the default | [m8-120fps.md](m8-120fps.md) |
| M8 map polish | **done** (Thor): riders' faces from the game's character-select pictures (read from the user's disc), a smooth OFL font, thinned side routes, speed-following zoom | [m8-map-polish.md](m8-map-polish.md) |
| M8 120 fps | **experimental** (branch `frame-rate-120`; Thor, desktop): `RUSTDROID_FRAME_RATE=120` asks the display for 120 Hz and runs the game at a 120 Hz tick rate, with a fallback to 60; patches 0050–0052 fix rider slew rates and camera filters that still ran per tick. On the Thor a race runs at about 118 fps after its busy first minute (68–97 fps there). Default stays 60 | [m8-120fps.md](m8-120fps.md) |

Names changed from the draft below: the repository is `ssx3-rustdroid`
and the app's crate `crates/ssx3-rustdroid` (library `libssx3_rustdroid.so`),
not `ssx3-android`.

## Key facts from the research

| Topic | Finding | Consequence |
|---|---|---|
| Engine API | `Engine::boot`, `iso::set_opener`, `set_pad`/`set_sticks`, `advance(now)`, `pause`/`resume`, `Audio::Pull`, `set_surface_size`, surface-lost-safe | Most of what Android needs already exists |
| Boot once per process | Process-wide settings and globals; guest-thread coroutine table is `thread_local!` (`ssx3-ps2/src/threads.rs:34`) | The engine lives on **one dedicated thread for the whole process**. Activities attach to it and detach from it. Run the game in its own `:game` process. |
| Thread stack | Frame driver (token 0) runs on the caller's stack; the browser gives it 32 MiB. Guest threads get 64 MiB corosensei stacks (`threads.rs:96`) | Engine thread: `thread::Builder::stack_size(64 << 20)` |
| corosensei | Supports AArch64 ELF and uses `sysconf` for page size, so it is safe with 16 KB pages | Expected to work; the headless test proves it |
| Paths | `repo_root()` is baked in at compile time (`ssx3-engine/src/boot.rs:11`); default saves go to relative `./saves`; Android's working directory is `/` | Always set `data_root`, `save_root` and `cache_root` |
| GPU | Needs storage buffers in the vertex stage and compute. Optional features are already intersected with the adapter's. WebGPU core limits are enough | **Vulkan 1.1 required.** GLES can't run it (Mali GLES has 0 vertex SSBOs) |
| gilrs | No Android backend (it builds as a no-op stub) | Controllers come through Android input events |
| GameActivity | Its C glue drops all non-touchscreen motion events, so stick axes never reach Rust | Use **NativeActivity**, or forward gamepad input from Kotlin |
| winit 0.30 | One EventLoop per process; turns every MotionEvent into Touch; swallows Back | Skip winit on Android (Ruffle does the same) |
| Audio | cpal 0.18 uses AAudio (minSdk 26) and never reopens a disconnected stream | Bring-up: `Audio::Device`. Later: `Audio::Pull` with our own AAudio stream that reconnects (Ruffle's `audio.rs` pattern) |
| Logging | 372 `eprintln!` calls; Android drops stderr | android-activity redirects stdio to logcat; add a panic hook |
| Codegen | Generation (`tools/setup.py`) runs on the host and needs the ISO. The generated Rust is target-independent (little-endian only) | Build once on Windows, then cross-compile the same `generated/` for `aarch64-linux-android` |
| Distribution | The APK contains code translated from the game | **Personal sideload only. Never publish the APK.** Each user builds their own, the same model as ssx3-120 |

## Architecture

```
ssx3-android/                    (this repo)
├── ssx3/                        git submodule → andersfischernielsen/ssx3-decomp (+ generated/ from your ISO)
├── Cargo.toml                   workspace; copies [profile.game] (lto=false, codegen-units=64); exclude=["ssx3"]
├── .cargo/config.toml           incremental=false; android linker args (--build-id=sha1)
├── crates/
│   ├── ssx3-android/            cdylib "ssx3_android": android_main, engine thread, surface, input, audio, JNI
│   └── ssx3-headless-android/   bin: boot → N steps → RAM dump + PNG (Milestone 1)
└── android/                     Gradle (AGP 9.x, Kotlin)
    └── app/src/main/
        ├── AndroidManifest.xml  :game process, singleTask, sensorLandscape, configChanges, Vulkan 1.1 required
        └── java/.../
            ├── LauncherActivity.kt   ISO picker (SAF), import/validate, settings, save export
            └── GameActivity.kt       subclass of android.app.NativeActivity: gamepad and Back forwarding over JNI
```

**Runtime model**
- **One-time setup.** On the first `android_main`: logger, panic hook, then spawn the
  **engine thread** (64 MiB stack). It boots the engine once and loops on
  `advance(now)` / present.
- **Each `android_main`** is a session pump. It turns `InitWindow`, `TerminateWindow`,
  `WindowResized`, `Pause`, `Resume`, `InputAvailable` and `Destroy` into messages on a channel to
  the engine thread.
- **On `TerminateWindow`**, wait for the engine to acknowledge that it has dropped the
  `wgpu::Surface` before returning. On `Destroy`, if finishing, call `_exit(0)`; the game has its
  own process.
- **GPU objects.** The wgpu Instance, Adapter and Device live for the whole process. Only the
  `Surface` is recreated, from `ANativeWindow` via `SurfaceTargetUnsafe::RawHandle`, as in
  Ruffle's `src/lib.rs:241-300`.
- **Presenting.** Blit `renderer().present_view()` letterboxed onto the surface, with the
  ssx3-web blit and `fit()` copied.
- **Input.** Gamepad buttons and axes, plus touch, are merged into one `u16` button mask and
  sticks, then sent with `set_pad(0, …)` / `set_sticks(0, …)`.

## Milestones

### M0: desktop baseline on this PC (about 1 evening)
1. Install:
   - rustup (stable, MSVC host) and VS 2022 Build Tools (C++ workload). You have 2019 Build
     Tools, which may be enough.
   - Python 3.10 (miniconda is already present).
2. Put your **SSX 3 (USA) `SLUS-20772`** ISO at `ssx3-decomp/SSX 3 (USA).iso`. Run
   `python tools/setup.py`, then `cargo run --profile game -p ssx3`.
3. Record baselines:
   - `SSX3_EVENT=BRA2 SSX3_BENCH=1000:3600` timings;
   - a headless RAM dump after a scripted race, which becomes the reference for M1.
4. Disk: about 7 GB here, plus about 10–15 GB for the Android target dir, plus about 10 GB for
   Android Studio/SDK/NDK. You have 41.6 GB free on C:, so consider a Dev Drive or another
   drive for `CARGO_TARGET_DIR`.

### M1: headless proof on a real phone (the go/no-go)
1. Install Android Studio (SDK Platform 36, Platform-Tools, NDK r28+ (r30 LTS)),
   `rustup target add aarch64-linux-android`, and `cargo install cargo-ndk`.
2. Create this repo's workspace with the submodule. Write `ssx3-headless-android`, a tiny
   binary on `ssx3-engine` only, with `Audio::Off` and an explicit `data_root`/`save_root`.
   - The desktop `ssx3-headless` pulls in winit and gilrs, so don't reuse it directly. Port its
     scripted-input and RAM-dump bits.
3. `cargo ndk -t arm64-v8a -P 29 build --profile game -j 8`, then `adb push` the binary and ISO to
   `/data/local/tmp`.
4. Run the same scripted race as M0.
   - **Pass:** RAM identical to desktop, Vulkan adapter found, sensible frame times.
   - This one test validates corosensei on bionic, the generated code on AArch64, determinism,
     and wgpu Vulkan without a window.
5. Gather data: `adapter.get_info()`, enabled features (`DEPTH_CLIP_CONTROL`, `CLIP_DISTANCES`,
   `PIPELINE_CACHE`), `timing_report()`, peak RSS.

### M2: first playable APK (controller, adb-pushed data)
1. `ssx3-android` cdylib on `android-activity` 0.6 with the `native-activity` feature and Gradle +
   cargo-ndk (an `Exec` task into `jniLibs`).
2. Build the runtime model above: engine thread, surface protocol, present blit, Vulkan-only
   instance.
3. Input: gamepad via NativeActivity input events (buttons plus `AXIS_X/Y/Z/RZ`, `HAT_X/Y`,
   triggers) → `set_pad`/`set_sticks`.
4. Audio: `Audio::Device` (cpal with the `realtime` feature) for now.
5. Data: ISO in `getExternalFilesDir()` (pushed with `adb`; the app creates the directory
   itself). Saves in `filesDir`, pipeline cache in `cacheDir`.
6. Logging: android_logger, plus a panic hook to logcat.
7. Manifest: `:game` process, `singleTask`, `sensorLandscape`, full `configChanges`,
   `enableOnBackInvokedCallback`, Vulkan 1.1 `uses-feature`, `appCategory="game"`. minSdk 29,
   targetSdk 36, arm64-v8a only.

### M3: controls
- **Kotlin `NativeActivity` subclass.** `dispatchGenericMotionEvent` / `dispatchKeyEvent` go to
  JNI. Pads are keyed by `InputDevice.descriptor` and hot-plug is handled.
- **Touch overlay.** A View/Canvas virtual pad that merges with physical pads, auto-hides on
  gamepad input, and has editable layout and opacity, room for L1/R1/L2/R2, and a pause button.

### M4: data import and app polish
_Done (emulator): see [m4-import-audio.md](m4-import-audio.md) and
[settings.md](settings.md). The optional slim pack was not done._
- **ISO import.** `ACTION_OPEN_DOCUMENT` plus a persisted URI grant, then
  `openFileDescriptor().detachFd()` → Rust `ssx3_core::iso::Source` using `pread` on an
  `Arc<File>`. Validate the `SLUS_207.72` SHA-256 (`1b49d05c…`).
  - Optionally copy a slim pack via `tools/bundle.py` into app storage.
- **Saves and settings.** Export/import of saves through SAF, with a backup. A settings screen
  backed by SharedPreferences, through the engine's `Settings` closure.
- **Audio.** Move to `Audio::Pull` with our own AAudio stream (reconnect on disconnect, audio
  focus → `audio_suspend`/`audio_resume`).
- **Display.** On 90/120 Hz panels, `Surface.setFrameRate(60)` plus `set_display_hz`.

### M5: performance and device coverage
_In progress: the Adreno 740 fix and first Thor numbers are in
[m5-adreno.md](m5-adreno.md)._
- Pin the engine thread to prime cores and use an ADPF performance-hint session (16.67 ms target).
- Replace the per-frame scoped VU threads with a persistent pool via `vu::set_offload` (works
  natively).
- `-C target-cpu`, then PGO from a race replay, then possibly thin LTO on the hot crates.
- GPU: keep the depth readback async; start at 1–2× resolution with extras off.
  - Adreno: consider bundling Turnip, which ssx3-120 found more correct than the vendor driver.
- Test matrix: Adreno 740/750 (primary), an Oryon 8 Elite, Mali (Tensor/Dimensity),
  thermals over 30 minutes.

### M6: upstream and packaging
_In progress. Done: `scripts/build-apk.sh` and the release build
(README.md, "Building"), CI against a skeleton of the generated code
(`.github/workflows/ci.yml`), the upstream texts below as drafts in
[upstream.md](upstream.md). To do: send them, once the app is public._
Open upstream PRs for what Android needs:
- engine-level GPU backend choice, or an injected `GpuContext`, plus a capability error;
- a log sink instead of `eprintln!`;
- thread start hooks and a VU worker-count setting;
- `trim_memory`;
- recycling guest stacks of dormant threads;
- fixing the "saves stay in ./saves on Android" doc line.

Then add a per-user build script (ISO → generated → APK) and CI that `cargo check`s against
`setup.py --stubs-only`.

## Open questions

1. Do you own a **SSX 3 (USA)** disc or ISO? Other regions aren't supported.
2. **Which phone** will you test on (SoC/GPU)? A Snapdragon 8 Gen 2/3 is the ideal first target.
3. Build on Windows natively, or in WSL2? Both work, and WSL2 is often faster for huge Rust
   builds.
4. Build the front end from scratch (recommended), or start by rebasing brad-richardson's
   `android-app` branch onto upstream for a quicker first boot?

## Reference repos (all in `Documents/Github`)

| Repo | Why it's here |
|---|---|
| `ssx3-decomp` | The game. Remote `brad` holds `android-app` and `android-support` |
| `ssx3-web` | The closest existing non-desktop front end: opener, Pull audio, blit, lifecycle, profiles |
| `ssx3-120` | C++ PS2Recomp SSX 3 with Android/iOS. Device performance, Turnip, Adreno quirks, Game Mode, pacing (`docs/android.md`, `docs/facts.md`) |
| `ruffle-android` | A shipping Rust + wgpu 30 Android app: Gradle + cargo-ndk, android-activity, surface recreation, AAudio, panic activity |
| `android-activity` | The glue crate. Includes the GameActivity motion-filter evidence |
| `rust-android-examples` | `agdk-winit-wgpu` (`OwnedWindowHandle`), `agdk-cpal` |
| `wgpu-in-app` | The Kotlin SurfaceView + JNI alternative to NativeActivity |
| `bevy` (sparse) | Mobile example: manifest `configChanges` |
| `ARMSX2` (sparse) | PS2 emulator on Android: SAF fd import, `PadRouter`, touch overlay, driver loading |
| `Goemon64Recomp-Android` | Recomp port: touch overlay as a virtual pad, ROM import, profiling notes |
| `rustboyadvance-ng` | An older Rust emulator with a Java/JNI Android app |
