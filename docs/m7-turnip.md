# M7: custom Vulkan drivers (Mesa Turnip on Adreno)

_Started 2026-11-24, ssx3-decomp `869b2ad` + [patches](../patches/README.md)
(0001, 0002, 0010), wgpu 30.0.1, libadrenotools `8fae8ce`. Test device: AYN
Thor (Snapdragon 8 Gen 2, Adreno 740, Android 13, Qualcomm driver 0676.53)._

## Goal

Let the user download Mesa Turnip builds (and other adrenotools driver
packages) inside the app, pick one, and have the game draw with it, with a
safe way back to the phone's own (Qualcomm) driver.

## Design

### Loading a driver into the game process

An Android Vulkan driver is not a library an app can use on its own: it is a
HAL module (`HMI`, the only symbol a Turnip build exports) that the
platform's Vulkan loader (`/system/lib64/libvulkan.so`) opens, and the loader
implements the window system (`VK_KHR_android_surface`, swapchains through
`VK_ANDROID_native_buffer`). So the driver has to come in *through* the
loader. That is what [libadrenotools](https://github.com/bylaws/libadrenotools)
(BSD-2; used by Yuzu, Skyline, Winlator, ARMSX2) does:
`adrenotools_open_libvulkan` loads a private copy of the system loader
(`memfd` + soname patch) into a linker namespace of its own, whose hook
libraries (`libmain_hook.so` → `libhook_impl.so`) replace
`android_load_sphal_library` / `android_dlopen_ext`, so the copy opens our
driver (in a namespace whose search path is the driver's folder, linked to
the vendor namespace for `libhardware.so` etc.) instead of the vendor's.

The game (`crates/ssx3-rustdroid/src/vkdriver.rs`, before `Engine::boot`):

1. reads `RUSTDROID_VK_DRIVER=<id>` (settings.cfg) and the package
   `files/drivers/<id>/meta.json` (`libraryName`);
2. writes the start marker (below);
3. `dlopen("libadrenotools.so")` (only now: the default path never loads it),
   `adrenotools_open_libvulkan(RTLD_NOW, ADRENOTOOLS_DRIVER_CUSTOM, null,
   hookLibDir, "files/drivers/<id>/", libraryName, null, null)`. The hook
   folder is wherever our own library was loaded from (`dladdr`): with the
   app's uncompressed, page-aligned `jniLibs` that is
   `…/base.apk!/lib/arm64-v8a`, which the bionic linker searches like a
   folder, so the app keeps `useLegacyPackaging = false` (no extraction of
   the 65 MB game library, which adrenotools' docs otherwise ask for).
   Qualcomm packages also get `ADRENOTOOLS_DRIVER_FILE_REDIRECT` (to
   `files/drivers/<id>/cache/`);
4. `vkGetInstanceProcAddr` of the hooked loader → `ash::Entry::from_static_fn`
   → the instance wgpu-hal would create (its `desired_extensions`, API
   min(1.3, loader)) → `wgpu::hal::vulkan::Instance::from_raw` →
   `wgpu::Instance::from_hal::<Vulkan>`;
5. probes the adapters (logged) and hands the instance to the engine:
   `ssx3_ps2::gpu::set_instance(instance)`.

The engine then picks the adapter and creates its device exactly as before
(same features: `DEPTH_CLIP_CONTROL`, `CLIP_DISTANCES`, `PIPELINE_CACHE`).
The presenter's surfaces come from the same instance, so the window system
is the private loader copy's.

The libraries are built from the submodule `third_party/libadrenotools`
(+ its `lib/linkernsbypass` submodule; licence files stay there) by
`scripts/build-adrenotools.sh` (NDK CMake toolchain, Ninja), which
`scripts/build-native.sh arm64-v8a` calls: `libadrenotools.so`,
`libhook_impl.so`, `libmain_hook.so`, `libfile_redirect_hook.so` go into
`jniLibs/arm64-v8a` (1.2 MB together).

### The engine hook (patch 0010)

`patches/0010-gpu-front-end-instance.patch`, `ssx3-ps2/src/gpu.rs`:

```rust
pub fn set_instance(instance: wgpu::Instance) -> bool
```

stores the instance for the one-time `create_context`, which tries it first
and falls back to `wgpu::Instance::new(...)` (today's path) if it yields no
adapter or device. No call, no change. It is the minimal form of upstream
proposal C1 ([upstream.md](upstream.md)).

### Driver manager (launcher)

`DriverActivity.kt` (button **GPU driver** on the launcher) and
`DriverStore.kt`:

- **Installed:** *System driver* (default) and each package under
  `files/drivers/` (internal storage: the linker refuses libraries on shared
  storage) with its name, version (`driverVersion`), vendor/author, size,
  library name, source, and "Failed the last time it was used: …" if so.
  **Use** sets `RUSTDROID_VK_DRIVER`, **Delete** removes the folder (and the
  choice).
- **Download…** asks `https://api.github.com/repos/<owner>/<repo>/releases?per_page=6`
  of each source (below) in parallel, unauthenticated (60 requests an hour
  per IP); each answer is cached with its `ETag` and asked again with
  `If-None-Match` (a 304 is not counted against the limit). A rate limit
  (403/429 with `X-RateLimit-Remaining: 0`) or no connection shows the reset
  time / the problem and the cached list. Every `.zip` asset is listed;
  names that say `a8xx`/`Gen8`/`8 Elite` (or `a6xx`) are flagged "for Adreno
  8xx, not this GPU" on a 7xx (the GPU is read from
  `/sys/class/kgsl/kgsl-3d0/gpu_model`), names with `a7xx`/`8g2` as Adreno
  7xx, Qualcomm packages as "Qualcomm driver". The download streams into the
  cache with a progress bar, then installs.
- **Import from file…** (the system file picker) installs a package
  downloaded elsewhere.
- **Install checks:** a readable zip, no `..`/absolute paths, the
  `meta.json` at the root or in a folder (Droid-Deck's `android/`), or for a
  zip without one (nihui's) a single `*vulkan*.so` gets a written
  `meta.json`; `libraryName` present, at most 256 MB, an ELF64 little-endian
  `ET_DYN` for `EM_AARCH64` (183); `minApi` not above the phone's. Unpacked
  into `drivers/.<id>.tmp`, renamed into place; `origin.json` records where
  it came from.

The INTERNET permission is used for this screen only; the game process never
touches the network.

### Safety

- **Start marker.** Before loading, the game writes `files/drivers/.starting`
  (`id=`, `name=`). It is removed once the game has presented 300 frames
  (5 s, boot and title on the driver) or when the game quits.
- **Crash at start.** A marker found later means the process died while
  starting with that driver: the launcher (on resume, when the `:game`
  process is gone) or the game itself (at its next start, before loading
  anything) removes the marker, sets the choice back to the system driver,
  flags the package (`.failed`), and the launcher says so in a dialog. The
  next start uses the system driver.
- **Failure in the same launch.** A package that does not read, an
  adrenotools/loader failure, no `vkGetInstanceProcAddr`, Vulkan < 1.1, no
  `VK_KHR_android_surface`, `vkCreateInstance` failing or no adapter: the
  game logs it, does not hand anything to the engine (it boots on the system
  driver in the same launch), resets the choice and leaves
  `files/drivers/.notice` for the launcher's dialog. If the engine itself
  falls back (no device on the given instance), the adapter it ends up on is
  not the custom driver: same handling.
- **Which driver is active:** the log has
  `vk driver: … loaded …: adapter …, driver …` and
  `vk driver in use: <id>:<driver>:<driver_info>`, and every `stats:` line
  ends with `vk=<id>:<driver>:<driver_info>` (`system:…` otherwise).
- A custom driver's compiled pipelines are cached in `cache/vk-<id>/`
  (wgpu would discard the other driver's cache anyway, by its
  `pipelineCacheUUID`, so switching back and forth would recompile every time).
- `RUSTDROID_VK_DRIVER_ENV` (Settings → GPU driver → Mesa driver options):
  Mesa variables (`FD_`, `TU_`, `IR3_`, `MESA_` only) set before the driver
  loads, e.g. `TU_DEBUG=sysmem`.

## Driver sources

Checked with the GitHub API on 2026-11-24:

| Source | Latest | Package format | Notes |
| --- | --- | --- | --- |
| [StevenMXZ/Adreno-Tools-Drivers](https://github.com/StevenMXZ/Adreno-Tools-Drivers) | v40 "Turnip v27.0.0-R3" (2026-11-23); Qualcomm v891.x | flat zip: `meta.json` + `libvulkan_freedreno.so` | the most active; ssx3-120 pins its v37 Gen8 build; also "Gen8"/OneUI variants |
| [K11MCH1/AdrenoToolsDrivers](https://github.com/K11MCH1/AdrenoToolsDrivers) | v26.0.0 R8 (2026-01-08); Qualcomm v840 (2026-01-14) | flat zip, `vulkan.ad07xx.so` | R8 also in GMEM/sysmem variants and an a8xx beta |
| [nihui/mesa-turnip-android-driver](https://github.com/nihui/mesa-turnip-android-driver) | 26.3.1 (2026-11-19) | **bare** `libvulkan_freedreno.so` in a zip | stable Mesa releases, unpatched |
| [MrPurple666/purple-turnip](https://github.com/MrPurple666/purple-turnip) | T30 (2026-08-17) | flat zip, `vulkan.purple.so`, minApi 30 | |
| [bmdhacks/armsx2-turnip](https://github.com/bmdhacks/armsx2-turnip) | axfl3-004 (2026-11-22) | `turnip-…-android.zip` flat (+ `MANIFEST.json`); also Linux `.tar.gz` (ignored) | Adreno 6xx/7xx |
| [Weab-chan/freedreno_turnip-CI](https://github.com/Weab-chan/freedreno_turnip-CI) | 25.3.0-devel bbdd688 (2025-10-11) | flat zip, `vulkan.ad07XX.so` | stale for a year; has an `_8g2_ui_glitch` variant |
| [Droid-Deck/Drivers](https://github.com/Droid-Deck/Drivers) | DD-Turnip v0.9.1 (2026-11-21) | zip with `android/` and `linux/` folders (+ `LICENSES/`) | the `android/` package is installed |

Considered and left out: K11MCH1/WinlatorTurnipDrivers (`.wcp`, not
adrenotools; last 2025-02), PojavLauncherTeam/freedreno-builder (archived
2025-01), ilhan-athn7/freedreno_turnip-CI (last 2024-01),
crueter/GameHub-8Elite-Drivers (Adreno 8xx only), the Exynos/Mali sources.
The list is `DriverStore.SOURCES`.

## Results on the Thor

### Loading

Both Turnip builds tried load on the first attempt, from the APK's
uncompressed libraries (the hooks are found at `…/base.apk!/lib/arm64-v8a`;
no `useLegacyPackaging` needed), in 15 ms:

```
hook_impl: hook_android_load_sphal_library: filename: vulkan.adreno.so
hook_impl: hook_android_dlopen_ext: loading custom driver: …/files/drivers/stevenmxz-v40-turnip_v27.0.0-r3/libvulkan_freedreno.so
vk driver: adapter Turnip Adreno (TM) 740 (IntegratedGpu), driver turnip Mesa driver Mesa 27.0.0-devel (git-c5ef4bdfab), vendor 0x5143 device 0x43050a01
GPU: Turnip Adreno (TM) 740 (Vulkan, IntegratedGpu), driver turnip Mesa driver Mesa 27.0.0-devel (git-c5ef4bdfab)
vk driver in use: stevenmxz-v40-turnip_v27.0.0-r3:turnip_Mesa_driver:Mesa_27.0.0-devel_(git-c5ef4bdfab)
```

and every `stats:` line ends with `vk=stevenmxz-v40-turnip_v27.0.0-r3:turnip_Mesa_driver:…`
(`vk=system:Qualcomm_Technologies_Inc._Adreno_Vulkan_Driver:Driver_Build:_69e13475cb,…`
on the system driver). The engine's features (`DEPTH_CLIP_CONTROL`,
`CLIP_DISTANCES`, `PIPELINE_CACHE`) are all there on Turnip; no AdrenoVK or
validation errors, no device loss.

### Downloads through the app

Driven with `adb shell input` and screenshots (`uiautomator dump` does not
work on this Thor): launcher → **GPU driver** → **Download…** listed all seven
sources (GPU read as `Adreno740v2`; the Gen8/a8xx builds flagged "for Adreno
8xx, not this GPU", the Qualcomm packages flagged), and three packages were
downloaded and installed from the list:

| Package (id) | Format | Result |
| --- | --- | --- |
| StevenMXZ v40 `Turnip_v27.0.0-R3.zip` (`stevenmxz-v40-turnip_v27.0.0-r3`) | flat | installed, 8.5 MB library |
| K11MCH1 v26.0.0-rc08 `Turnip_v26.0.0_R8.zip` (`k11mch1-v26.0.0-rc08-turnip_v26.0.0_r8`) | flat, `vulkan.ad07xx.so` | installed |
| Droid-Deck `DD-Turnip-v0.9.1.zip` | `android/` + `linux/` folders | installed from `android/` |
| nihui `mesa-turnip-android-26.3.1.zip` | bare library, no meta.json | installed with a written meta.json; the game starts on it (`Mesa 26.3.1-lto`, title screen correct) |

Each source shows its newest four packages and a "More from …" button. Delete
(with a confirmation) works; the list shows version, vendor, author, size,
library, source and the "failed the last time" flag.

### Image

The scripted race diverges between runs after a few seconds (the light
queries read the depth buffer, as in M5), so the same moment is the start:
at race time 00:00:07 (`runs/s-qc`, `runs/s-tu`, `runs/s-tug` in
`F:\dev\work	urnip`) the Qualcomm and the Turnip images match: same
lighting and fog, terrain, signs, HUD, riders, snow spray; no missing or
flickering geometry. Over a whole minute of racing (`runs/tu-cpu`,
`runs/tu-gpu`: Metro City streets, rooftops, the Bezier terrain drawn on the
GPU) nothing was wrong either. ARMSX2 notes that recent Turnip builds need
`FD_DEV_FEATURES=enable_tp_ubwc_flag_hint=1` on the 8 Gen 2 against UI
glitches; this game showed none without it.

### Performance

`F:\dev\work	urnippp-run.sh` (M5's `app-run.sh`: the reference race
with `SSX3_EVENT=BRA2`, `SSX3_RIDER=moby`, `RUSTDROID_STATS=1`,
`RUSTDROID_INPUT=@…/bra2_input.txt`, 70 s, CPU below 62 °C at the start;
the settings removed afterwards), `summ.py` over the windows from 10 to 60 s
(columns as in [m5-performance.md](m5-performance.md)). "CPU" = the app's
default `SSX3_GPU_VU_SKIP=mat1,mat2` (Bezier terrain on the CPU), "GPU" =
`SSX3_GPU_VU_SKIP=` (on the GPU). Turnip pipelines were warm (a run before).

| Run | fps | min fps | >20 ms | p50 | p95 | p99 (worst) | game p50 | game p99 | depth wait | build | GPU busy | GPU MHz | CPU | CPU / GPU °C |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Qualcomm 0676.53, CPU (`qc-cpu`) | **60.1** | 59.6 | 0.4% | 16.7 | 18.2 | 20.4 | 7.5 | 18.5 | 0.29 ms | 5.73 | 55% | 621 | 127% | 82 / 71 |
| Qualcomm, GPU (`qc-gpu`) | 40.8 | 28.2 | 60.0% | 26.5 | 35.3 | 45.3 | 18.9 | 44.4 | 11.25 ms | 4.55 | 89% | 674 | 89% | 77 / 69 |
| Turnip 27.0-devel (StevenMXZ R3), CPU (`tu-cpu`) | 58.9 | 53.9 | 2.9% | 16.7 | 19.9 | 33.7 | 6.8 | 20.6 | 0.25 ms | 5.33 | 63% | 627 | 110% | 82 / 73 |
| Turnip R3, GPU (`tu-gpu`) | **48.8** | 41.3 | 36.6% | 18.9 | 32.5 | 36.8 | 8.2 | 22.2 | 1.07 ms | 3.71 | 75% | 650 | 91% | 79 / 71 |
| Turnip 26.0 (K11MCH1 R8), CPU (`k11-cpu`) | 52.6 | 42.2 | 44.4% | 19.5 | 24.4 | 30.1 | 14.2 | 28.8 | 6.68 ms | 5.00 | 47% | 615 | 101% | 72 / 67 |
| Turnip R8, GPU (`k11-gpu`) | 46.5 | 31.3 | 47.6% | 21.5 | 31.1 | 38.9 | 13.7 | 37.0 | 5.93 ms | 3.86 | 64% | 615 | 93% | 72 / 68 |

Readings:

- **With the app's default (Bezier terrain on the CPU) the Qualcomm driver
  is still the best**: a locked 60. Turnip R3 is close (58.9 mean) but has
  short hitches (worst window 53.9 fps, p99 33.7 ms, 2.9% of frames late);
  Turnip R8 is clearly worse.
- **With the Bezier terrain on the GPU, Turnip is much faster than the
  Qualcomm driver**: 48.8 against 40.8 fps, the worst window 41 against 28,
  the GPU 75% busy against 89%, and the game thread's wait for the depth
  readback 1.1 ms against 11.3. So the `vs_bezier` cost of M5 is largely the
  Qualcomm compiler's; Turnip's ir3 code for it is better. Not enough for 60
  on the GPU path, so the app default (CPU) stays.
- The K11MCH1 R8 build (Mesa 26.0-devel, January) waits 6–7 ms per frame on
  the depth readback with the GPU half idle, on both paths: the readback
  (a mapped buffer) is slow on that build. The newer Mesa 27.0-devel does
  not have it.
- Turnip ran 3–4 °C warmer on the GPU zone in the CPU-path runs; the clocks
  were the same (615–680 MHz).

### `vs_bezier` without patch 0001

The app built without patch 0001 (the Bezier clipper's arrays back at 9) and
`SSX3_GFX_PIPELOG=1 SSX3_GPU_VU_SKIP=`: on **Turnip** every `vs_bezier`
pipeline is created (`[pipelog] gpu vs_bezier … / done`), no device loss,
the race runs (50–58 fps over the first 35 s). On the **Qualcomm** driver, the
same build loses the device at the first terrain as in M5
(`AdrenoVK-0: Failed to link shaders / Pipeline create failed`,
`[gs] GPU device lost`). So the bug patch 0001 works around is in Qualcomm's
compiler only; the patch stays (it is harmless on Turnip).

### Fallback

Two deliberately broken packages (`F:\dev\work	urniproken\`, not in git):
`test-broken-crash` (an AArch64 library whose constructor calls `abort()`)
and `test-broken-trunc` (the first 4 KB of a real Turnip library, so the
header checks pass but `dlopen` fails).

- **Crash while starting** (`test-broken-crash` chosen, Play): the game
  process dies with `SIGABRT` 3 ms after `vk driver: loading …`, with the
  marker written. The launcher comes back, sees the marker with no `:game`
  process (`DriverStore: the game died while starting with test-broken-crash`),
  removes `RUSTDROID_VK_DRIVER` from settings.cfg, flags the package and
  shows: *"The game stopped while starting with the GPU driver “Broken test
  driver (aborts when loaded)”. The next start uses the system driver
  (choose the driver again under GPU driver to retry)."* The next Play
  starts on the Qualcomm driver. (The same check is in the game itself, for
  a start that does not come through the launcher; on the Thor the
  launcher's check always ran first, because it resumes before the new game
  process exists.)
- **Load failure in the same launch** (`test-broken-trunc`): this found a
  real bug. adrenotools' hook *quietly falls back to the system driver* when
  the custom library does not `dlopen` (`hook_impl: … failed to load custom
  driver: … has invalid shdr offset/size … falling back`), so the instance
  and adapter came up on the Qualcomm driver while the log called it the
  custom one. Fixed: after the probe, the game checks that the package's
  library is mapped (`/proc/self/maps`, `…/files/drivers/<id>/<library>`).
  Now: `vk driver: … failed: libvulkan_freedreno.so did not load (the loader
  fell back to the system driver …)`, nothing is handed to the engine, the
  game boots and runs on the Qualcomm driver in the same launch
  (`vk driver in use: system:…`), the setting is reset, and the launcher
  shows the notice.
- After both, Turnip R3 still loads and presents (`vk driver: Turnip
  v27.0.0-R3 is presenting frames`, marker removed).

The test settings were removed afterwards (`settings.cfg` deleted, as
before the tests); the downloaded drivers stay in the app's storage on the
Thor.

### Note on the shared Thor

Another session's app on the Thor took the foreground during the first
measurement batch (two Turnip runs were repeated; the table only has clean
runs, checked for foreign activity starts in their logcat). The later
sessions used the cross-session lock.

## Open issues

- **Turnip is not faster with the app's defaults.** Qualcomm holds 60 with
  the Bezier terrain on the CPU; Turnip R3 has small hitches there. Turnip
  is the better driver only for the GPU path (48.8 vs 40.8 fps). No default
  changes; the system driver stays the default.
- **Which Turnip to recommend** depends on the build: Mesa 26.0-devel (K11MCH1
  R8) has a 6–7 ms depth-readback wait per frame; 27.0-devel (StevenMXZ R3)
  does not. Builds move fast; the list shows dates, nothing is recommended.
- The game-side stale-marker path (`vkdriver::prepare`) is the same logic as
  the launcher's but was not hit on the device (the launcher always handled
  it first).
- Qualcomm adrenotools packages (K11MCH1 v8xx, StevenMXZ v891) are listed and
  get adrenotools' file redirection, but were not tried.
- **Import from file…** (the system file picker) was not driven on the
  device; it feeds the same installer as the downloads (tested with four
  formats).
- `uiautomator dump` fails on the Thor; UI tests are by coordinates.
- The download list asks 7 repositories at once (7 of the 60 unauthenticated
  requests per hour; repeated lists are mostly 304s from the ETag cache).
- Mesa options (`RUSTDROID_VK_DRIVER_ENV`) were not needed on the Thor
  (no UBWC glitch seen); untested beyond being set.
