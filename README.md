# ssx3-rustdroid

**SSX 3, running natively on Android.** An Android front end for
[ssx3-decomp](https://github.com/andersfischernielsen/ssx3-decomp), the native
Rust port of SSX 3 (PlayStation 2). No emulator: the game's code was
statically recompiled to Rust and runs as a library (`ssx3-engine`), with a
native renderer and native sound. This repository adds the Android shell
around it: a Rust `NativeActivity` library and a small Kotlin front end (setup screen and in-game menu).

- **Widescreen** through the game's own projection, any resolution, adjustable
  field of view, optional modern graphics (FXAA, ambient occlusion, bloom).
- **Vulkan** through wgpu (Vulkan 1.1 is required; GLES cannot run the renderer).
- **Controllers**: any Android gamepad, buttons mapped by position; keyboards too.
- **Touch controls** drawn on top of the game when no controller is in use.
- **AYN Thor dual screen**: the touch pad moves to the bottom screen, so the
  game keeps the whole top screen; during races the bottom screen shows a
  **live race map** (the course, every rider, the standings).
- **HD texture packs**: packs made for PCSX2 (for example Bl4ckH4nd's HD pack)
  work as they are, imported and ordered in the in-game menu.
- **Optional GPU drivers**: on Adreno, Mesa Turnip can replace the phone's
  Vulkan driver; driver packages are downloaded only when you ask for them.
- **Disc import**: pick your disc image in the app; it is checked (SSX 3 USA,
  `SLUS-20772`) and played in place or copied into app storage.
- Saves on the PS2 memory card, with export and import; an in-game menu with all settings;
  60 or 120 Hz game rate with display-rate matching.

> **Legal.** SSX 3 is © Electronic Arts; "SSX" is an EA trademark. This project
> is not affiliated with or endorsed by EA. **This repository contains no game
> data and no game code**, and its CI enforces that. You need your own copy of
> SSX 3 (USA). Everything made from your disc is for your own use only:
> the translated code in `ssx3/generated/`, the native library, and **every
> APK you build (it contains code translated from the game). Never share,
> upload or publish an APK of this app, or the generated code.** The same
> rules as ssx3-decomp apply ([its README](https://github.com/andersfischernielsen/ssx3-decomp#readme)).

## Requirements

**To play**
- Android 10 or newer (API 29), 64-bit ARM (`arm64-v8a`).
- Vulkan 1.1. In practice a recent Snapdragon, Dimensity, Exynos or Tensor.
- About 600 MB of free RAM while playing. The disc image is about 3 GB; it can
  stay where it is (for example in Downloads) or be copied into the app.
- Tested on the **AYN Thor** (Snapdragon 8 Gen 2, Adreno 740, Android 13) and
  on the **Android emulator** (x86_64, API 35, Vulkan through gfxstream).
  Other devices should work but are untested; reports are welcome.

**To build** (once per update, on a PC)
- Your **SSX 3 (USA)** disc image (`SLUS-20772`, Redump "SSX 3 (USA)", about
  3 GB), made from a disc you own. Other regions are not supported.
- Windows 10/11, Linux or macOS, about 25 GB of free disk (the generated game
  code and one Android build), 16 GB of RAM recommended.
- The toolchains below. The build script checks every one of them and says
  what to install.

## Building

### Quick start

You need your own disc image of **SSX 3 (USA)** and a PC (Windows, Linux or
macOS) with about 25 GB of free disk. Two commands:

```sh
git clone --recurse-submodules https://github.com/stedmana/ssx3-rustdroid
cd ssx3-rustdroid

scripts/setup-tools.sh                                  # once: installs what is missing
scripts/build-apk.sh --iso "/path/to/SSX 3 (USA).iso" --install
```

- **Windows**: use PowerShell and `.\scripts\setup-tools.ps1`, then
  `.\scripts\build-apk.ps1 --iso "D:\Games\SSX 3 (USA).iso" --install`.
  (Git for Windows is the only thing to have first; the script offers to
  install it.)
- **Linux / macOS**: the same two commands in a terminal. macOS needs Apple's
  command-line tools (`xcode-select --install`) and [Homebrew](https://brew.sh).
- **`setup-tools.sh`** looks at what you have, lists what it would install, and
  asks first (`--dry-run` only lists). It installs Rust and the Android
  targets, cargo-ndk, a JDK and the Android SDK/NDK (into
  `~/.ssx3-rustdroid/tools/`, nothing system-wide), and uses your package
  manager (apt, dnf, pacman, brew, winget) for git, Python and a C toolchain.
  Installing the Android SDK accepts Google's
  [licence](https://developer.android.com/studio/terms); it asks, and `--yes`
  means yes.
- **`build-apk.sh`** translates the game from your disc, builds the app and
  signs it with your own key. The first build takes 10-30 minutes; later ones
  only redo what changed. No accounts or API keys are involved.
- `--install` installs the APK over adb (USB debugging on, device connected).
  Without it, copy `dist/ssx3-rustdroid-*.apk` to the device and open it.

The APK is for your own devices only: see the note at the top.

### 1. Install the tools (by hand)

`scripts/setup-tools.sh` does this for you; this is what it installs.

| Tool | How |
| --- | --- |
| **Rust** (stable) | [rustup.rs](https://rustup.rs), then `rustup target add aarch64-linux-android` (and `x86_64-linux-android` for the emulator) |
| **cargo-ndk** | `cargo install cargo-ndk` |
| **Android SDK + NDK** | [Android Studio](https://developer.android.com/studio) (SDK Manager), or the command-line tools: `sdkmanager "platforms;android-36" "build-tools;36.0.0" "ndk;30.0.16248370" "platform-tools"` |
| **JDK 17+** | Android Studio's bundled one (`<Android Studio>/jbr`) or [Temurin 21](https://adoptium.net) |
| **Python 3.8+** | [python.org](https://www.python.org/downloads/) or your package manager |

Per platform:
- **Windows**: [Git for Windows](https://git-scm.com/download/win) (the scripts
  run in Git Bash) and the Visual Studio C++ Build Tools ("Desktop development
  with C++"; rustup offers them). Not WSL.
- **Linux**: `build-essential pkg-config libasound2-dev libudev-dev` (Debian/Ubuntu
  names; the game's code generator is built for your PC first).
- **macOS**: Xcode command-line tools (`xcode-select --install`).

The script finds the SDK in its default place (`%LOCALAPPDATA%\Android\Sdk`,
`~/Library/Android/sdk`, `~/Android/Sdk`) or through `ANDROID_HOME`, and the
JDK through `JAVA_HOME` or `PATH`. Paths for your machine can go in
`~/.ssx3-rustdroid/env.sh` (see [`scripts/common.sh`](scripts/common.sh)), for
example `export CARGO_TARGET_DIR=/a/disk/with/space`.

### 2. Build

```sh
git clone --recurse-submodules https://github.com/stedmana/ssx3-rustdroid
cd ssx3-rustdroid
scripts/build-apk.sh --iso "/path/to/SSX 3 (USA).iso"
```

On Windows, run that in Git Bash, or from PowerShell:
`.\scripts\build-apk.ps1 --iso "D:\Games\SSX 3 (USA).iso"`.

[`scripts/build-apk.sh`](scripts/build-apk.sh) does everything, and running it
again only redoes what changed:

1. checks the tools (`--check` stops after that);
2. fetches the `ssx3` submodule (ssx3-decomp) if needed;
3. translates the game from your disc into `ssx3/generated/` with
   `ssx3/tools/setup.py` (it verifies the executable's SHA-256; a few
   minutes; skipped when already done for the current ssx3-decomp commit);
4. applies this repository's engine patches ([`patches/`](patches/README.md));
5. builds the native library (5 minutes on a fast desktop, 20+ on a laptop);
6. builds a **release APK signed with your own key** and checks it (16 KB page
   alignment of the native library and the APK, the signature).

The APK lands in `dist/ssx3-rustdroid-<version>-arm64-v8a.apk`. Options:
`--install` (installs it over adb, `--serial S` picks the device), `--push-iso`
(copies the disc image to the device), `--abi x86_64` (the emulator), `--debug`,
`--help` for the rest.

**Your signing key.** The first run creates `~/.ssx3-rustdroid/release.keystore`
and `signing.properties` (its password). **Back up that folder.** Android only
updates an app with an APK signed by the same key: without it you have to
uninstall, which deletes your saves unless you exported them first. (A debug
build, `--debug` or Android Studio's, is signed with a different key: switching
between debug and release also needs an uninstall.)

**Your own icon.** Put a square picture at `~/.ssx3-rustdroid/icon.png` (any size;
needs `ffmpeg` on the PATH) and the build uses it as the launcher icon. It is not
in the repository, so art from the game stays out of it; without the file the
app keeps its generic icon.

### Updating

```sh
git pull
scripts/build-apk.sh --update-submodule --install
```

`--update-submodule` moves `ssx3/` to the commit this checkout expects
(taking the patches out first); the script then translates the game again,
since the recompiler may have changed (it needs `--iso` or `SSX3_ISO` for that).

## First run

1. Open **SSX 3 Rustdroid** and tap **Choose disc image…**. Pick your
   `SSX 3 (USA).iso` (in Downloads, on an SD card, anywhere the system file
   picker reaches). The app checks it, and says what it is doing: a wrong
   region, a bad dump or a non-ISO file is refused with the reason.
2. A verified disc waits for you on a **Start** screen. The image is read in
   place by default; if the picker gives a source that cannot seek (some cloud
   providers), or you want it independent of the original file, choose **Copy
   into the app** (needs about 3.3 GB free).
3. Tap **Start**. The first start compiles the GPU pipelines; later starts
   reuse them.

From then on, opening the app **boots straight into the game**: the setup
screen only comes back if the disc is missing or its access was lost, or when
you ask for it (menu → Disc → Change disc image).

Alternatively, `scripts/build-apk.sh --push-iso` (or
[`scripts/push-iso.sh`](scripts/push-iso.sh)) copies the image over adb to
`/sdcard/Android/data/io.github.stedmana.ssx3rustdroid/files/SSX 3 (USA).iso`,
where the app finds it without a pick.

## The in-game menu

Swipe in from the **left edge** (or tap the thin handle there), press **Back**,
or press the controller's **Guide** button: a panel slides in over the game,
and **the game pauses** while it is open. Everything that is not playing is in
it, one level deep (touch, controller d-pad/A/B and keyboard all work; Start or
Back to game closes it):

- **Graphics and display**, **Game**, **Controls and screens**: the settings.
  Changes are saved at once and apply when the game starts; a **Restart game**
  button appears in the panel when something is waiting for that.
- **GPU driver**: pick the system or a Turnip driver, download or import one.
- **Texture packs**, **Saves** (export or import the memory card), **Disc**
  (change the image), **About and credits**, **Quit game**.

Home puts the game in the background, paused; remove it from Recents to quit,
or use **Quit game**. Saves are written to the virtual memory card as on the
PS2. More in [docs/ui.md](docs/ui.md).

## Controls

A gamepad is picked up automatically; buttons map by **position** (bottom ✕,
right ○, left □, top △), with sticks, d-pad, L1/R1 and analog or digital
L2/R2. A keyboard works with the desktop bindings (arrows, X/S/Z/A, Q/W, 1/2,
Enter, Right Shift).

Without a controller, **touch controls** appear over the game (sticks or
d-pad, face buttons, shoulders, Start/Select, pause) and hide as soon as a
controller is used. On the **AYN Thor** the pad moves to the bottom screen,
larger and opaque. Details, layouts and options: [docs/controls.md](docs/controls.md)
and [docs/dual-screen.md](docs/dual-screen.md).

## Settings

The in-game menu's settings pages write `settings.cfg`, which the game reads
when it starts (so changes apply at the next start): frame rate (60/120 fps),
render resolution, aspect ratio, field of view, anti-aliasing, ambient
occlusion, bloom, snow sparkle, experimental real-time lighting, texture packs,
intro movies, a second player, touch-control options, an FPS counter (frame
rate, 1% low and frame time, in a corner or on the second screen), the race
map. Every ssx3-decomp option
(`SSX3_*`) also works in the file. Full list and format:
[docs/settings.md](docs/settings.md).

## Texture packs

The menu's **Texture packs** page imports HD texture packs (a zip or a
folder), orders them (the first wins where two replace the same texture),
switches each on or off and deletes them; it can also dump the game's
textures for pack makers. Packs made for PCSX2 (`textures/SLUS-20772/…`,
PNG or DDS) work as they are, as do packs in ssx3-decomp's own format.
Packs are files you add yourself; none come with the app. Details:
[docs/m7-texture-packs.md](docs/m7-texture-packs.md).

## Race map (AYN Thor)

On a device with a second screen, the bottom screen shows a live map during
races: the whole course or a view following you, every rider's position and
the standings, in a smooth or a pixel-art style (buttons on the map switch
them, and one switches to the touch pad; menus always get the pad). The map
only reads the game's memory, so the game runs exactly as without it.
Settings: *Controls and screens* in the menu. Details:
[docs/m7-live-map.md](docs/m7-live-map.md).

## GPU drivers (optional)

On Adreno GPUs the game can run on Mesa **Turnip** instead of the phone's own
Vulkan driver: the menu's **GPU driver** page downloads driver packages
(adrenotools zips) from the GitHub releases of several Turnip projects, or
imports one from a file, and chooses which one the game uses. If the game
does not start with a driver, the next start is back on the system driver
and the app says why at the next start. Nothing changes unless you choose a driver: the
system driver is the default. If you want a custom driver, use **Turnip
27.0.0-R2 (StevenMXZ v39)**, offered at the top of the page's "Get more": on
the AYN Thor it matched the system driver's smooth 60 fps in a Metro City
race, where another Turnip build ("T30 toasted") ran at 40–50 fps for the
first minute ([docs/m9-optimisation.md](docs/m9-optimisation.md)). The app's INTERNET permission is used for these
downloads only, and only when you open the download list or start a
download; the game itself never uses the network. (Building without it:
`NO_ADRENOTOOLS=1 scripts/build-native.sh`.) Details:
[docs/m7-turnip.md](docs/m7-turnip.md).

## Troubleshooting

- **Logs.** `adb logcat -s ssx3 ssx3-panic RustStdoutStderr wgpu_hal wgpu_core ssx3-launcher ssx3-host ssx3-companion`.
  `ssx3` is the front end, `RustStdoutStderr` the engine's own messages,
  `ssx3-panic` a Rust panic with its backtrace. Native crashes show as
  `DEBUG` tombstones: symbolize them with
  `ndk-stack -sym dist/ssx3-rustdroid-<version>-arm64-v8a-symbols/arm64-v8a`.
- **The picture stops, or "GPU device lost" in the log.** A GPU driver failed
  to compile one of the renderer's pipelines (wgpu then loses the device).
  Add `SSX3_GFX_PIPELOG=1` to `settings.cfg`
  ([how](docs/settings.md)): every pipeline is logged before and after it is
  created, so the last one without a `done` is the culprit. Also check
  `adb logcat -s AdrenoVK-0` (Qualcomm). Please open an issue with both logs
  and your device and driver version. [docs/m5-adreno.md](docs/m5-adreno.md)
  is the worked example (the Adreno 740 fix this repository carries).
- **"This disc boots SLES_…"** and similar: only SSX 3 for the USA
  (`SLUS-20772`) is supported, as upstream.
- **`INSTALL_FAILED_UPDATE_INCOMPATIBLE`**: the installed app was signed with
  another key (a debug build, or a lost key). Export your saves, uninstall,
  install, import.
- **Slow in races.** Known; see the status below. Lower *Render resolution*
  in Settings, keep the modern-graphics options off.
- **The build runs out of disk.** Set `CARGO_TARGET_DIR` (in
  `~/.ssx3-rustdroid/env.sh`) to a drive with 15+ GB free.

## Status

| Milestone | |
| --- | --- |
| M0–M1: desktop baseline; headless run on Android, EE RAM byte-identical to the desktop after a scripted race | done |
| M2–M3: the app (NativeActivity, Vulkan presenter, lifecycle), controllers, touch controls, AYN Thor dual screen | done |
| M4: disc import, AAudio sound with reconnect, settings, display-rate matching, save export/import | done |
| M5: performance and devices: the Adreno 740 fix is in; races run at 27–60 fps on the Thor, steady 60 is the current work | in progress |
| M6: one-command build, release signing, CI, docs, upstream proposals | in progress |
| M7: the terrain's GPU path fixed (60 fps in races on the Thor, less CPU) and mimalloc; optional Mesa Turnip drivers; HD texture packs (PCSX2 format); the live race map | done |

Next: an asynchronous depth readback (the largest per-frame cost on the
Thor), thread pinning and performance hints, more devices (Mali, Snapdragon
8 Elite). The plan and the per-milestone
records are in [docs/](docs/PLAN.md).

## Project layout

| Path | What |
| --- | --- |
| `ssx3/` | ssx3-decomp as a git submodule (the game as a library, plus `generated/` from your disc) |
| `crates/ssx3-rustdroid/` | the app's native library (`libssx3_rustdroid.so`): `android_main`, the engine thread, the Vulkan presenter, input and touch controls, the race map, AAudio, the disc check and reader, custom Vulkan drivers, settings |
| `crates/ssx3-racemap/` | the race map's data: riders and the course's paths, read from the game's memory |
| `crates/ssx3-headless-android/` | a headless runner for adb (scripted race, RAM dump), used to check the port against the desktop |
| `android/` | the Gradle project: the setup screen, the in-game side panel and its pages (settings, GPU drivers, texture packs, saves), disc import (Kotlin), the `NativeActivity` subclass, the second-screen `Presentation` |
| `patches/` | changes to ssx3-decomp this app needs that are not upstream yet ([README](patches/README.md)) |
| `third_party/bloodframe/` | The C API header (`bb_lsfg.h`) and licences of [Bloodframe](https://github.com/ducvd89/bloodframe) (MIT), which `scripts/build-bloodframe.sh` builds into `libbloodframe.so` for the frame generation |
| `third_party/libadrenotools/` | [libadrenotools](https://github.com/bylaws/libadrenotools) (BSD-2) as a git submodule: loads a custom Vulkan driver (`scripts/build-adrenotools.sh`) |
| `scripts/` | `build-apk.sh` (everything), `build-native.sh`, `apply-patches.sh`, `install-run.sh` (debug build, install, log), `push-iso.sh`, the headless-runner scripts |
| `docs/` | the plan, milestone records, controls, settings, dual screen, [upstream proposals](docs/upstream.md) |

For development: `scripts/build-native.sh arm64-v8a` (or `x86_64` for the
emulator) then `scripts/install-run.sh` builds a debug APK, installs it,
starts the game and follows the log. `cargo test -p ssx3-rustdroid` runs the
host tests (input mapping, touch layouts, the disc check, settings).

## Credits

This app is a thin Android shell. Nearly everything that makes SSX 3 run is
other people's work, and a very large thank-you goes to them.

### The big one: Anders Fischer-Nielsen and ssx3-decomp

[**ssx3-decomp**](https://github.com/andersfischernielsen/ssx3-decomp) by
**[Anders Fischer-Nielsen](https://github.com/andersfischernielsen)** is the
reason any of this exists. It turns SSX 3 into a native Rust library: the
statically recompiled game, the renderer, the sound, and a front-end API
clean enough that a port like this one is a few thousand lines instead of a
lifetime. It is hundreds of commits of patient reverse engineering, done in
the open and documented as it goes. If you enjoy playing this, go and star
the repository, read its docs, and say thank you to its author.

### Also built on, and inspired by

- **[Brad Richardson](https://github.com/brad-richardson)**:
  [ssx3-120](https://github.com/brad-richardson/ssx3-120), a C++ PS2Recomp
  port of SSX 3 with Android builds (the device, pacing and Adreno experience
  we leaned on), and his early `android-app` branch of ssx3-decomp.
- **[ssx3-web](https://github.com/andersfischernielsen/ssx3-web)**: the browser front end.
- **[ruffle-android](https://github.com/ruffle-rs/ruffle-android)**: Rust + wgpu on Android (Gradle, surfaces, AAudio).
- **[android-activity](https://github.com/rust-mobile/android-activity)**: the `NativeActivity` glue.
- **[libadrenotools](https://github.com/bylaws/libadrenotools)** by bylaws:
  loads custom Vulkan drivers. **ARMSX2**'s driver manager was the model for ours.
- **[Bloodframe](https://github.com/ducvd89/bloodframe)** (MIT, by ducvd89, on
  lsfg-vk by PancakeTAS) and **MAKO FG** by Eugenio Segala (CC BY-NC 4.0,
  non-commercial use only; downloaded by the app, never in the APK): the
  experimental frame generation, the way the Bloodborne Android port does it.
- **Mesa Turnip** and the people who build and publish Android driver packages:
  StevenMXZ, K11MCH1, nihui, MrPurple666, bmdhacks (armsx2-turnip), Weab-chan
  and Droid-Deck, whose GitHub releases the GPU driver screen downloads.
- **PCSX2** and the HD texture pack makers (Bl4ckH4nd's pack, among others):
  the texture pack format this app imports as it is.
- **The Bloodborne Android port**: the slide-open side panel that this app's
  in-game menu is modelled on.
- **EA Montreal / EA Canada**, for making SSX 3 in the first place.

If we missed you, open an issue and it will be fixed.

## License

The code in this repository is under the [MIT license](LICENSE), like
ssx3-decomp. It covers this repository's own code only: SSX 3 and everything
made from the game are EA's, and the legal notice above applies to them.
