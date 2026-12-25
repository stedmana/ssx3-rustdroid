# M10: frame generation (MAKO-FG)

Experimental. One generated frame between each two game frames: the game runs
at 60, a 120 Hz screen shows 120. Turn it on in the side panel, "Graphics and
display" → Frame generation (`RUSTDROID_FRAMEGEN=mako`,
[settings.md](settings.md)).

It is done the way the Bloodborne Android port does it: the same library
(Bloodframe), the same model, the same buffer sharing. What differs is the
renderer around it (wgpu here, a Vulkan renderer there).

## What runs

- **Bloodframe** (`libbloodframe.so`, MIT, <https://github.com/ducvd89/bloodframe>,
  built by `scripts/build-bloodframe.sh` at a pinned commit; its C API header is
  `third_party/bloodframe/bb_lsfg.h`). It starts a Vulkan instance and device of
  its own on the same GPU and driver, through our `vkGetInstanceProcAddr` (so a
  Turnip package chosen in the app is the one it uses too), and shares images
  with our device as `AHardwareBuffer`s.
- **MAKO FG V1.24** by Eugenio Segala, CC BY-NC 4.0: **non-commercial use
  only**, with attribution. The weights and shaders are about 100 KB. They are
  not part of the APK: the app downloads them from a fixed revision of
  <https://huggingface.co/eugeniosegala/MAKO-FG> when frame generation is on
  (`MakoModel.kt`) and keeps them only when every file has the pinned SHA-256
  (the pins are Bloodframe's `mako/release.json`; the library checks the
  weights and one shader again when it starts). Until they are there the game
  runs without frame generation.

## How a frame goes (`framegen.rs`, `present.rs`)

1. The renderer's image of the game frame (before the touch controls) is drawn
   into an RGBA8 `AHardwareBuffer` imported into our device as a wgpu texture
   (`texture_from_raw`), sRGB-encoded as the display shows it: that is what the
   model sees. Two input buffers alternate.
2. `bb_lsfg_present` hands it to the library. The first four frames only fill
   its history. After that it fills the output buffer(s) with the frame
   between the previous real frame and this one.
3. The presenter shows the generated frame, then the real one, both with the
   touch controls over them. The display therefore has to run at twice the game's
   rate: `settings::frame_rate` asks for 120 Hz and keeps the game's tick at 60
   (`SSX3_TICK_HZ`); on a screen that stays at 60 Hz frame generation stays off.

The shared images need Vulkan extensions on our device (the hardware buffer
import, `VK_EXT_queue_family_foreign`, sync files). The engine creates the
device, so patch `0080` lets the front end ask for extra extensions before it
boots.

### Waiting for each other

Two devices (ours and the library's) share the buffers, so their work needs
ordering. With sync files (default):

- the copy of a real frame signals a semaphore, exported as a sync file and
  handed to the library with the frame;
- the library hands back a sync file per generated frame and one for "done
  reading the input buffers"; they are imported into semaphores, and our
  submissions wait on them (the presenter's draw of a generated frame; the next
  copy into an input buffer).

The CPU never waits. `RUSTDROID_FRAMEGEN_SYNC=host` instead makes the CPU wait
for the copy and for the library (`bb_lsfg_wait`) on every frame: simpler,
slower, there for finding faults and as the fallback when the sync files fail.

## Costs and limits

- It is GPU work on top of the game's (at 1080p about 4 ms of GPU per real
  frame, according to Bloodframe's measurements on the same chip). Where the
  game was GPU-bound, the real frame rate drops: Bloodborne measured about
  23% at ×2. Where the CPU was the limit, it can be nearly free.
- It only looks right when the real rate is steady: the generated frame sits
  half-way between two real frames, and the display shows frames on a fixed
  120 Hz grid. At 60 real frames that is exactly a frame every 8.3 ms; below 60 the
  spacing is uneven.
- Fast, small things (the riders' tricks, spray, thin lines) can show artefacts.
  The model sees only the image: it has no depth or motion vectors from the game.
- The race map and controls are drawn on the second screen and over the game,
  not generated.
- Not for sale or any commercial use: the model's licence.

## Building

`scripts/build-bloodframe.sh` (Linux or WSL: needs a Linux NDK, cmake, ninja
and `glslangValidator`) builds `libbloodframe.so` and copies it, with the NDK's
`libc++_shared.so`, into `android/app/src/main/jniLibs/arm64-v8a/` (gitignored,
like the other native libraries). `scripts/build-apk.sh` packs whatever is
there. Without them, turning frame generation on logs
`frame generation is off: cannot load libbloodframe.so` and the game goes on.

## Measurements

AYN Thor, Turnip R2 v39, the BRA2 race with the reference input, 1080p, model
quality, motion search 50%, 2026-12-02. Without frame generation the same race
holds 60 fps.

| Mode | Real fps | Shown fps | Notes |
|---|---|---|---|
| Off | 60 | 60 | |
| `RUSTDROID_FRAMEGEN=mako`, sync files | 39 to 48 (about 45) | about 90 | The CPU never waits: 0.3 ms to record the copy and 0.1 ms in the library call per real frame. The GPU is the limit: frame generation costs about a quarter of the real frame rate here. |
| same, `RUSTDROID_FRAMEGEN_SYNC=host` | 20 | 40 | The CPU waits for the copy (about 1.4 ms) and the library (about 8 ms), then two presents each wait for a vsync: the game's frame, the copy, the library and two frames of display add up in a row. Only for finding faults. |

The library took 8 ms to start and 80 ms to make its context at 1920x1080. The
first run on a fresh install downloaded the model in about 2 s.

Not yet checked: how it looks in motion (artefacts around the rider, spray and
the HUD's moving parts), frame pacing at real rates between 60 and 40,
the 3x and 4x multipliers (a 120 Hz screen cannot show them at 60 real
frames), and the cost with a lower render resolution (the upscaler is a
separate stage and the library sees the display-size image).
