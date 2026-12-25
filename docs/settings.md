# Settings (`settings.cfg`)

The game reads its options from one file, `settings.cfg`, in the app's
internal files folder (the save root):
`/data/user/0/io.github.stedmana.ssx3rustdroid/files/settings.cfg`.

- **Who writes it:** the in-game menu's settings pages (`SettingsSchema.kt`, `PanelPages.kt`,
  through `SettingsFile.kt`) as soon as a value changes. A hand edit works too
  and is kept: `adb shell run-as io.github.stedmana.ssx3rustdroid vi files/settings.cfg`
  (or `cat`/`sed`).
- **Who reads it:** the `:game` process, once, at boot
  (`crates/ssx3-rustdroid/src/settings.rs`); `SsxActivity` (`GameHost.kt`)
  also reads `RUSTDROID_FRAME_RATE` (or a legacy `SSX3_TICK_HZ`) and
  `RUSTDROID_MATCH_REFRESH` for the display rate. **Changes apply at the next game start** (the engine's settings are
  process-wide; quit the game by removing it from Recents).

## Format

```
# comments start with '#'
RUSTDROID_FRAME_RATE=120
SSX3_TEX_REPLACE="/storage/emulated/0/Android/data/io.github.stedmana.ssx3rustdroid/files/My Pack"
SSX3_AO=
```

- One `KEY=VALUE` per line; blank lines and lines starting with `#` are
  ignored; whitespace around keys and values is trimmed.
- A value may be in double quotes (one pair is removed), which keeps
  surrounding blanks. Writers quote only when needed (`format_value`).
- **An empty value means unset** (the engine's rule): `SSX3_AO=` restores the
  default.
- Writers change the file with `update_text` (Rust) / `SettingsFile.update`
  (Kotlin): a key is changed in place, removed, or appended at the end;
  comments, unknown keys and the order are kept. Files are written to
  `settings.cfg.tmp`, synced, and renamed over the old one.
- Precedence in the game: the process environment (empty on Android), then
  this file, then the app's defaults (the disc image's path), then the
  engine's defaults.

## Engine keys (`SSX3_*`)

Every key of [`ssx3/docs/options.md`](../ssx3/docs/options.md) works in the
file. The in-game menu offers these:

| Key | Screen | Values (default first) | Notes |
| --- | --- | --- | --- |
| `SSX3_TICK_HZ` | (not on the screen) | unset = the frame rate | The engine's tick rate. The app sets it from `RUSTDROID_FRAME_RATE` (below) before boot; a value in the file wins over that (experiments: `SSX3_TICK_HZ=60` with `RUSTDROID_FRAME_RATE=120` runs a 60 Hz game on a 120 Hz screen). The old settings screen's "Game rate" row wrote it; the screen moves such a value to `RUSTDROID_FRAME_RATE`. |
| `SSX3_CATCHUP` | Keep speed when slow | unset = on, `0` | Extra game updates when the phone falls behind; keeps the AAudio stream fed. |
| `SSX3_SKIP_MOVIES` | Intro movies | unset = skip (the app's default), `0` = play | |
| `SSX3_PAD2` | Second player | unset = off, `1` | Pad 2 (a second controller). |
| `SSX3_RESOLUTION` | Render resolution | unset = 100, `50`, `60`, `75`, `150`, `200` | Percent of the surface's width and height, so `75` is 56% of the pixels and `50` is 25% (engine clamps 25..200). |
| `SSX3_UPSCALE` | Upscaling | unset = off, `spatial`, `gsr2` (experimental temporal: jitter, camera motion vectors, Snapdragon GSR2), `mv-debug` (debug: the camera motion vectors as a picture) | With `SSX3_RESOLUTION` below 100: the 3D image is drawn at the render size, a bicubic pass makes the screen-size image just before the HUD, and the HUD, menus and the display copy are drawn on it at the screen size (sharp text at any render size). Costs about 1.5 ms of GPU time at 1080p on the Thor. Patch 0070, [m9-optimisation.md](m9-optimisation.md). `SSX3_GFX_GPUTIME=1` (2: grouped) logs per-pass GPU timing (patch 0060). |
| `SSX3_ASPECT` | Aspect ratio | unset = fill (widescreen), `16:9`, `4:3` | |
| `SSX3_HUD` | HUD layout | unset = `wide`, `4:3` | On a screen wider than 4:3: `wide` puts the race HUD's elements at the screen's edges and lets menu backgrounds, fades and tints fill the screen (menus stay centred, nothing is stretched); `4:3` keeps the HUD and menus in a centred 4:3 box, as before. Renderer only (patch 0040, [m8-widescreen.md](m8-widescreen.md)). |
| `SSX3_FOV` | Field of view | unset = 1.0, `0.9`..`1.5` | |
| `SSX3_ANISO` | Anisotropic filtering | unset = 16, `1`, `2`, `4`, `8` | Only affects texture-pack replacements (mipmapped). |
| `SSX3_AA` | Anti-aliasing | unset = off, `fxaa` | Modern graphics: off by default on mobile. |
| `SSX3_AO` | Ambient occlusion | unset = off, `1` | |
| `SSX3_BLOOM` | Bloom | unset = original, `modern`, `off` | |
| `SSX3_SNOW` | Snow sparkle | unset = off, `1` | |
| `SSX3_SHADOWS` | Real-time lighting | unset = off, `1` | Experimental and expensive. |
| `SSX3_LOD_BIAS` | Texture sharpness | unset = 0, `0.5`, `-0.5`, `-1` | |
| `SSX3_TEX_REPLACE` | Texture packs (own screen) | unset = `textures/replace` in the data folder (`/sdcard/Android/data/<package>/files`), `0` = off, or folders separated by `:` (the first wins) | **Written by the Texture packs screen** ([m7-texture-packs.md](m7-texture-packs.md)): the enabled packs in their order, `0` when none is on or packs are off. A hand edit is replaced at the next change on that screen or the next Play. |
| `SSX3_TEX_REPLACE_MAX` | Texture packs → Largest texture size | unset = any, `2048`, `1024`, `512` | Replacements larger than this are scaled down when loaded (their own smaller mip levels where a DDS has them). |
| `SSX3_TEX_REPLACE_ASYNC` | Texture packs → Loading | unset = in the background, `0` = right away | Background: worker threads load replacements, the original texture shows until then. |
| `SSX3_TEX_DUMP` | Texture packs → Dump textures | unset = off, a folder | The screen sets `<data folder>/textures/dump` (reachable over USB). `1` would dump to the internal save folder. |
| `SSX3_TEX_DUMP_NAMES` | Texture packs → Dump textures | unset = ssx3 names, `pcsx2`, `both` | PCSX2 names: files PCSX2 also loads (GS alpha, 0x80 = opaque). |

Not offered on the screen, but useful in the file: `SSX3_TEX_LOG=1` (each
texture's names and replacement in logcat), `SSX3_ISO` (an image path;
ignored while a picked image is read in place), `SSX3_MEMCARD`, `SSX3_AUDIO`
(`0` = no sound; the app uses `pull` by default), `SSX3_FAST_MATH`,
`SSX3_RENDER_SIZE`, `SSX3_RENDER_SCALE`, the debug switches.

**App defaults for engine keys** (`settings::APP_DEFAULTS`, below the file;
an empty value in the file restores the engine's default): none at the
moment. Until M7 the app set `SSX3_GPU_VU_SKIP=mat1,mat2` (the Bezier
terrain's VU1 programs on the CPU: their GPU vertex shader kept the Adreno
740 saturated, [m5-performance.md](m5-performance.md)). The engine's Bezier
compute prepass (patch 0003) makes the GPU path faster than the CPU one and
lighter on the CPU, so the app uses the engine's default again
([m7-gpu-bezier-alloc.md](m7-gpu-bezier-alloc.md)). `SSX3_GPU_VU_SKIP=mat1,mat2`
in the file still puts the terrain on the CPU; `SSX3_BEZIER_PREPASS=0` keeps
the GPU terrain without the prepass (the old, slow shader).

Upstream has **no draw-distance option**; the "modern graphics" toggles above
are the full set (`ssx3/docs/plans/modern-graphics.md`).

## Front-end keys (`RUSTDROID_*`)

The engine never reads these. Switches are `1`/`0`; unset is the default.
They are listed in `crates/ssx3-rustdroid/src/settings.rs` (`frontend`).

| Key | Status | Values (default first) | Meaning |
| --- | --- | --- | --- |
| `RUSTDROID_FRAME_RATE` | **used** (M8) | unset = 60, `120` | On the screen ("Game" → Frame rate). The game's frame rate: `SsxActivity` asks the display for it (below), the engine's tick rate `SSX3_TICK_HZ` is set to it before boot (`settings::frame_rate`), and FIFO presentation follows the display. 120 needs a 120 Hz screen that the system lets the app switch to: Android 13 caps an app's request at the system's peak refresh rate (`settings get system peak_refresh_rate`; on the AYN Thor, the display settings' refresh rate). The game's tick rate is fixed at boot, so before boot the engine waits (at most 2.5 s, about 0.5 s on the Thor) for the display to actually switch; when it does not (the modes or the peak setting say 60, or a vendor policy ignores the request), the game runs at 60 and a toast says so. Experimental: [m8-120fps.md](m8-120fps.md) has the measurements and what still runs on 60 Hz timing. Other values are read as the offered rate at or below (90 → 60). |
| `RUSTDROID_FRAMEGEN` | **used** (M10, experimental) | unset = off, `mako` | On the screen ("Graphics and display" → Frame generation). MAKO-FG makes one frame between each two game frames: the game runs at 60 and a 120 Hz screen shows 120 (`settings::frame_rate` asks the display for 120 and keeps the game at 60; on a screen that stays at 60 Hz it stays off). Costs GPU time. The model is downloaded when it is turned on ([m10-frame-generation.md](m10-frame-generation.md)). |
| `RUSTDROID_FRAMEGEN_FLOW` | **used** (M10) | unset = 50, `25`, `75`, `100` | On the screen. The frame generation's motion search scale in percent: lower is faster and coarser. |
| `RUSTDROID_FRAMEGEN_SYNC` | **used** (M10) | unset = sync files, `host` | Not on the screen. `host`: the CPU waits for each copy and for the library instead of the two GPU devices waiting for each other (for finding faults; also what the app falls back to when the sync files fail). |
| `RUSTDROID_MATCH_REFRESH` | **used** (M4) | unset = on, `0` | Ask the display for the frame rate: `Surface.setFrameRate(rate, FIXED_SOURCE, CHANGE_FRAME_RATE_ALWAYS)` and `preferredDisplayModeId` = the mode at (or a multiple of) the frame rate. The rate the display then runs at goes to `Engine::set_display_hz`. Off: no requests, and the frame rate cannot be above the display's current rate. |
| `RUSTDROID_FPS` | **used** | unset = `off`, `top-left`, `top-right`, `bottom-left`, `bottom-right`, `companion` | The FPS readout ("Show FPS" on the settings screen): the main screen's frame rate, 1% low (the slowest 1 % of the last 10 s's frames, averaged) and frame time, with a frame-time graph, in a corner of the main screen (clear of the touch controls) or on the second screen (`companion`; top right without one). `fps.rs`, [controls.md](controls.md#fps-readout). |
| `RUSTDROID_SHOW_FPS` | older name | unset = off, `1` | The reserved switch it replaces: `1` = `RUSTDROID_FPS=top-left` when that is unset. |
| `RUSTDROID_TOUCH` | **used** (M3) | unset = `auto`, `on`, `off` | Touch controls; `auto` hides them while a gamepad is in use (older name: `TOUCH_CONTROLS`). |
| `RUSTDROID_TOUCH_OPACITY` | **used** (M3) | unset = 50, `10`..`100` | Touch controls' opacity in percent (older name: `TOUCH_OPACITY`, 0.1–1). |
| `RUSTDROID_TOUCH_SCALE` | **used** (M3) | unset = 100, `50`..`200` | Touch controls' size in percent (older name: `TOUCH_SCALE`, 0.5–2). |
| `RUSTDROID_DUAL_SCREEN` | **used** (M3) | unset = `auto`, `off` | Use a second display (AYN Thor) for the touch pad and map (`docs/dual-screen.md`). |
| `RUSTDROID_STATS` | **used** (M5) | unset = off, `1` | Frame statistics in logcat every 5 s (`stats:` lines, tag `ssx3`): fps, frame-time p50/p95/p99, game time, the engine's stage timings per window, per-thread CPU use and CPUs, clocks, GPU load, temperatures (`perf.rs`, [m5-performance.md](m5-performance.md)). |
| `RUSTDROID_AFFINITY` | **used** (M5) | unset = `off`, `auto`, `G/R` | Thread placement (`sched.rs`): `off` (default) leaves it to the system; `auto` keeps the engine's threads off the little cores; `G/R` gives CPU lists for the engine thread and the renderer's threads (`3-7/3-6`). Measured no gain on the Thor. |
| `RUSTDROID_ADPF` | **used** (M5) | unset = off, `1` | An ADPF performance hint session (Android 13+) for the engine and render threads, target one game frame. Measured no gain on the Thor. |
| `RUSTDROID_NICE` | **used** (M5) | unset = unchanged, `-20`..`19` | The engine thread's nice value. |
| `RUSTDROID_VK_DRIVER` | **used** (M7) | unset = the system driver, `system`, or a driver id | The Vulkan driver: a package under `files/drivers/<id>/` (the launcher's **GPU driver** screen installs and chooses them; `vkdriver.rs`, [m7-turnip.md](m7-turnip.md)). The game sets it back to unset when the driver fails to load or crashed the previous start. |
| `RUSTDROID_VK_DRIVER_ENV` | **used** (M7) | unset = none | Mesa variables for a custom driver, `NAME=value` pairs separated by blanks or `;` (only `FD_`, `TU_`, `IR3_`, `MESA_` names), set before it loads, e.g. `TU_DEBUG=sysmem`. On the settings screen ("GPU driver"). |
| `RUSTDROID_COMPANION` | **used** (M7) | unset = `map`, `pad`, `map-only`, `off` | What a second screen (AYN Thor) shows: the live race map in races and the pad in menus (`map`; a chip on each switches), always the touch pad, the map only (no touch controls, blank in menus), or a black screen. ([m7-live-map.md](m7-live-map.md)) |
| `RUSTDROID_MAP_VIEW` | **used** (M7) | unset = `course`, `follow` | The race map's first view. Once you change it with the map's button, the last choice is remembered (`maps/companion.prefs` in the app's saves) and used instead. |
| `RUSTDROID_MAP_STYLE` | **used** (M7) | unset = `outline`, `pixel` | The race map's first style; remembered like the view. |
| `RUSTDROID_MAP_FPS` | **used** (M7) | unset = 30, `5`..`60` | Race map reads and redraws per second. |
| `RUSTDROID_INPUT` | **used** (M5, measurements) | unset = none | Scripted pad 1 presses by frame, the headless runner's `SSX3_INPUT` format, or `@/path/file` (e.g. `scripts/bra2_input.txt` pushed to the device). |

The touch, second-screen and FPS keys are on the settings screen (section
"Controls and screens"). Read them in Rust with `Settings::get(frontend::TOUCH)`
etc.; the game reads them once at start (`options.rs`).

## What is not in this file

- The picked disc image (its `content://` URI, in-place or copied): the
  launcher's `disc` SharedPreferences (`DiscImport.kt`), handed to the game
  as an Intent extra and a file descriptor.
- The memory card: `ssx3-mc0.ps2` next to this file (export/import from the
  launcher).
- Installed GPU drivers: `files/drivers/<id>/` (`meta.json`, the library,
  `origin.json`), the start marker `files/drivers/.starting` and the
  launcher's notice `files/drivers/.notice` ([m7-turnip.md](m7-turnip.md)).
