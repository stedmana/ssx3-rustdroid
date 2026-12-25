# M9: what limits the frame rate on the Thor, and what to do next

_Recorded 2026-11-29 on the AYN Thor (Snapdragon 8 Gen 2, Adreno 740 at up to
680 MHz, Android 13), top screen 1080p. Every run is the scripted Metro City
race (`SSX3_EVENT=BRA2`, the reference input, 75 s, CPU below 62 °C at the
start), `RUSTDROID_STATS=1`. "Heavy part" = the first ~45 s of that race
(the race start and the first city section), "steady" = after it. Runs are
single runs: differences under about ±1 fps or ±5 points of GPU busy are
noise._

## 1. The microstutter: the "T30 toasted" driver

A user report of 40–50 fps and 1% lows of 20–26 fps in Metro City (120 Hz
panel) reproduced with `purple-vturnip … t30-toasted` (PurpleVK 26.3.0-devel):

| Driver | fps (heavy part) | p99 frame time | render thread's encode step |
|---|---|---|---|
| T30 toasted | 40–53 | 27–48 ms | 15–20 ms |
| System (Qualcomm 0676.53) | 58.5–60 | 19–22 ms | ~3.5 ms |
| Turnip R3 (StevenMXZ v40) | 56–60 | 20–31 ms | ~3.5 ms |
| **Turnip R2 (StevenMXZ v39)** | **57–60** | **19–27 ms** | **1.5–4 ms** |

The renderer's code is the same for all of them and two other Turnip builds
encode in 3.5 ms, so the 15–20 ms is that build's. The texture pack made no
difference. **Recommended custom driver for an Adreno 7xx: Turnip 27.0.0-R2
(StevenMXZ v39)**, offered at the top of the GPU driver page
(`DriverStore.RECOMMENDED`). The `Gen8` zips of v39 are for the Adreno 8xx.

## 2. CPU or GPU?

**GPU, in the heavy part of a race, at 60 and at 120.**

60 Hz, Turnip R2, heavy part (steady in brackets):

| | Heavy | (Steady) |
|---|---|---|
| GPU busy | 74–91% at 615–680 MHz (680 = the top step) | (35–40%) |
| Engine thread (the game) | 41–57% of one mid core | (35%) |
| Render thread (build 4.4 ms, prepare 0.7, encode+submit 3–4) | 35–45% | (10–13%) |
| Frame build, VU workers | 12–15%, 15–22% | (4%, 5–7%) |
| Game time per image (includes the wait for the GPU's depth) | 5.8–8.2 ms, 1.5–5.8 ms of it waiting | (4.7 ms, 0) |

The GPU is busy for about 14 of the 16.7 ms, the CPU side is a pipeline of
threads that each use about half a core. No CPU thread is near its limit at
60 Hz.

120 Hz (`RUSTDROID_FRAME_RATE=120`), heavy part: 62–88 fps (it holds 114–120
in the steady part), GPU 88–91% at 680 MHz, and the engine thread at 65–71%
of a core, about 10 ms of CPU per frame against the 8.3 ms budget. So 120 in
the heavy part needs **both** about 30% less GPU work and a faster game
thread. The CPU ended the run at 86 °C.

## 3. What the GPU time is made of

Measured by changing one thing (heavy part, mean GPU busy over the first four
5 s windows, 60 Hz; slow presents = presents over 20 ms in the first six
windows):

| Run | GPU busy | slow presents | fps |
|---|---|---|---|
| R2 as is | 84% | 139 | 57–59 |
| `SSX3_RESOLUTION=75` (75% per axis: 56% of the pixels) | 71% | 48 | 59–60 |
| `SSX3_RESOLUTION=50` (50% per axis: 25% of the pixels) | 60% | 30 | 60 |
| `TU_DEBUG=noubwc` (no framebuffer compression) | 84–92% | many | 46–56; steady GPU 55% against 36% |

- **About 35–40% of the GPU's time scales with the pixel count** (the
  resolution setting scales each axis: 56% of the pixels took 15% off the GPU's
  busy time, 25% of the pixels took 28% off; fitting `busy = (1 - f) + f * pixels`
  gives f = 0.34 and 0.39). The rest is geometry, vertex work and the pass edges.
  (An earlier version of this note said "about half" and counted the setting
  as a share of the pixels, not of each axis.)
- **Bandwidth matters a lot.** Without UBWC the heavy part loses 5–12 fps and
  the steady GPU load rises by 19 points. The app already has UBWC on every
  image: `TU_DEBUG=perf` logged **no** "Disabling UBWC" line in a whole race
  (Bloodborne had to add `VkImageFormatListCreateInfo` for this; I did not
  check how wgpu creates our images, only that the driver reports none lost).
  Nothing to gain there, and a
  warning for new code: a texture with a view format outside its class would
  silently lose it.
- **The pass structure is heavy.** The renderer's own counters
  (`gfx per frame:` in logcat, every 10 s): 15–29 render passes per frame,
  5–18 colour snapshots per frame (a snapshot is a copy of the frame so far,
  made before every run of draws that sample the frame, and each one ends the
  pass), 8–11 target switches, 460–820 draws, and **440–840% of a frame's
  pixels copied to snapshots per frame**. On a tiler every pass ends with the
  tiles written out and the next one starts with them read back. I suspected
  this was the biggest share of the non-pixel half; the per-pass GPU timing of
  §8 measured it and it is not (the copies and pass boundaries are 1–2 ms of
  a 12–13 ms GPU frame).
- **LRZ is off in almost every pass.** The driver log has 36 500 lines in
  75 s (~8 per frame): 22 000 "Disabling LRZ write for the rest of the RP
  because 'Depth write + blending'" and 14 500 "Disabling LRZ because 'Depth
  write + ALWAYS/NOT_EQUAL'". Those are the GS's draw states (alpha-blended
  depth writes, depth test off with depth write), so they come with the game.

## 4. Driver knobs

| Setting (Turnip R2) | Heavy part | Steady | Verdict |
|---|---|---|---|
| default (autotune) | 74–91% busy, p99 20–25 ms | 39–45% | the baseline |
| `TU_DEBUG=sysmem` | 56–81% busy, p99 up to 32 ms | 64–71% | lower GPU load in the heavy part, hitches, and worse in light scenes: no |
| `TU_DEBUG=gmem` | 80–88% busy, p95 29–31 ms, 53–57 fps | 31% | worse |
| `TU_DEBUG=nobinmerging` | same as default | same | no change |

The default choice is right, as it was for Bloodborne (`prefer_gmem` −2.4
fps there). The driver-options field on the GPU driver page needs no preset
for these.

## 5. What the custom driver has that the system driver lacks

From `cmd gpu vkjson` (the system driver) and the extension names in Turnip
R2's library:

| Extension | System (Qualcomm 0676.53, Dec 2023) | Turnip R2 |
|---|---|---|
| `VK_KHR_dynamic_rendering_local_read` | no | yes |
| `VK_EXT_rasterization_order_attachment_access` | no | yes |
| `VK_EXT_attachment_feedback_loop_layout` | no | yes |
| `VK_KHR_unified_image_layouts` | no | yes |

These let a fragment shader read the pixel it is drawing over inside the same
render pass (framebuffer fetch: on a tiler the read comes from the tile
memory). That is what the renderer's frame snapshots work around with a copy
and a pass split, so it is the largest bandwidth lever there is: potentially
most of the 5–18 snapshots and half of the passes per frame. **wgpu does not
expose any of them**, and its resource tracking rejects a texture that is
both bound and attached. Using them means either a patched wgpu or raw Vulkan
around it, a path that exists only on the custom driver (the system driver
keeps the copies). It is a large piece of work; do §6 step 1 first to see
what the snapshots really cost.

Not a lever here: Bloodborne's UBWC format-list work (done already, §3),
`DONT_CARE` load/store ops (no gain there), fragment density maps (Turnip
has them, but they need the renderer to shade at variable rate, which the
GS-style draws do not allow cheaply).

## 6. Upscaling (GSR2 / FSR 3.1) and motion vectors

**What there is.** `SSX3_RESOLUTION` already renders a fraction of the
surface's pixels (the "Resolution" setting, 100/75/50%) and the presenter
scales it up with plain filtering. Section 3 shows 75% per axis takes 15% and 50%
per axis takes 28% off the GPU in the heavy part, so a good upscaler has something to
win, on the Thor and more on weaker SoCs. The renderer's post passes already
have a hook between the 3D image and the HUD (`hud_at`, `post::before_hud`),
and it holds the depth buffer (`Depth32Float`) and the camera's world↔screen
matrices (`post::cam_matrices`, used by the ambient occlusion and the sun
shadows).

**What is missing for a temporal upscaler (GSR2, FSR 3.1):**

1. **Motion vectors.** The PS2 game has none. Static scenery can get them
   from the depth buffer and the previous and current camera matrices
   (camera reprojection; the previous camera must be kept). Moving objects
   (riders, other boarders, particles) need their own: each draw has a
   `MatrixRecord` (view-projection and world→clip), but its index is not
   stable between frames, so a per-object previous matrix needs matching
   draws across frames (by texture and packet start, say). Without them,
   objects ghost or get a reactive mask.
2. **Sub-pixel jitter.** An offset added to the 3D draws' screen position
   (cheap: the renderer converts GS coordinates itself), but the game's own
   frame-sampling effects read the frame at unjittered texel positions, so
   they may smear slightly.
3. **A second, full-size target.** Today the HUD is drawn into the same
   target as the 3D image, so at 75% it is blurry. The upscaler must run
   before the HUD and the HUD must be drawn at display size: the main pass at
   scene size, the upscale pass, then the HUD items onto the full-size image.
4. **Shaders.** SGSR2 is BSD-3-Clause GLSL (`sgsr/v2`, "2-pass fs" is the
   mobile variant, about 0.9 ms at 1260×2800 on an 8 Gen 3, less at 1080p).
   FSR 3.1's upscaler is MIT. Both need a WGSL port or SPIR-V passthrough.
   The Bloodborne repo has an SGSR2 compute port with its own fixes
   (`host_shaders/gsr2_*.comp`) to start from. Frame generation is not
   worth it: it adds GPU work to a GPU-bound game.

**Order that costs least and shows results soonest:**

1. A spatial upscaler (FSR1 EASU+RCAS or SGSR1) in place of the presenter's
   filter, with the HUD at full size: no motion vectors, no jitter, and it
   gives 75% and 50% a clean picture. Most of the structure (item 3) is
   needed anyway.
2. Camera-only motion vectors + jitter + SGSR2, with a mask for the riders.
3. Per-object vectors if the ghosting is bad.

## 7. Where to go next, in order

1. **Per-pass GPU timestamps**: done (patch 0060, §8). Result: the pass
   structure is 1–4 ms of the GPU frame, so §5's framebuffer fetch is not
   the next step.
2. **Cut snapshots without new driver features**: for example, one snapshot
   per run of frame-sampling draws is already shared; look at which game
   effects cause 18 a frame at the race start (the log can name the draw)
   and whether adjacent runs can merge or sample the previous pass's result.
3. **Upscaler, step 1** (§6).
4. **Framebuffer fetch on custom drivers** (§5), if step 1 says the
   snapshots are a large share.
5. For 120 fps: the game thread's ~10 ms per frame in the heavy part is the
   second limit after the GPU.

## 8. Per-pass GPU timing, and what it says (patch 0060)

`SSX3_GFX_GPUTIME=1` (`=2` for groups) times every render pass of the frame
on the GPU and the time between passes; see
[patches/README.md](../patches/README.md). Same race, Turnip R2, 60 Hz, a
frame's GPU timeline from the first pass's start to the last pass's end:

| Window | Timeline | Passes | Between passes (copies, post, pass edges) | Bezier prepass |
|---|---|---|---|---|
| Race start (5 s) | 12.1 ms | 11.1 ms | 0.95 ms | 0.16 ms |
| Heaviest (29 passes, 16 snapshots a frame) | 13.4 ms | 11.3 ms | 2.1 ms | 0.16 ms |
| Steady, light | 8.8 ms | 7.8 ms | 1.0 ms | 0.13 ms |

Where the pass time goes in the race start (ms per frame):

| What | Passes × draws | ms |
|---|---|---|
| The world: one big pass on the main target after the switch back from another target | 1 × 467 | **5.7** (47%) |
| Passes after a destination-alpha snapshot (alpha-tested effects, the HUD) | 2.7 × 91 | 2.2 |
| The first pass (depth/colour start, sky and the like) | 1 × 16 | 1.3 |
| Passes after a frame snapshot (main target) | 1 × 20 | 0.9 |
| One frame snapshot into a 1920×1234 target | 1 × 1 | 0.5 |
| Small targets (512×512, 1024×1024: reflections, lighting) | 7 × ~18 | 0.5 |
| Copies and pass boundaries between all of them | | 0.95 |

Readings:

- **The frame is draw work, not pass overhead.** The world pass alone is
  nearly half; 12–13 ms of GPU time for 460–820 draws.
- **A pass costs little by itself.** Across the windows, 13 destination-alpha
  passes took 4.4 ms and 2 took 2.5 ms: the time follows what they draw (the
  few big ones are full-screen blends), not how many there are. The most the
  pass structure could be costing in total is the "between passes" column plus
  an estimated 0.1–0.15 ms per pass edge: about 1–2 ms in a light window,
  2.5–4 ms in the heaviest one (20–30% there, 8–15% at the race start).
- **The shadow map pass did not run** in this configuration (it is not in
  the list).

### Framebuffer fetch: worth building?

Not now. Removing every snapshot copy and every pass that exists only to take
one would save at most the 1–4 ms above in the heaviest windows, and about 1 ms
in the rest, only on custom drivers. Resolution does more for less: 75% per axis (56% of the
pixels) took 15% off the GPU's load and 50% (25%) took 28% (§3), on every driver.

If it is wanted later, the facts for choosing a route:

- **No branch or fork to pick up.** wgpu 30.0.1's source has no input
  attachments, pixel-local storage, `dynamic_rendering_local_read` or
  rasterization-order attachment access (grep of `wgpu-types`, `wgpu-core`,
  `wgpu-hal`, `naga`). Dawn has an experimental `chromium_experimental_framebuffer_fetch`
  WGSL extension, but that is Dawn's own shader compiler, not usable in wgpu.
  `wgpu-hal`'s Vulkan backend still builds a classic `VkRenderPass` with one
  subpass, so framebuffer fetch would go through the older subpass-input
  route (`VK_EXT_rasterization_order_attachment_access`, which Turnip R2 has).
- **Patching wgpu** touches four layers: naga (a WGSL form for the read, its
  IR, the SPIR-V `SubpassData` + `InputAttachment` output), wgpu-core (a new
  binding type and its validation, pass state), wgpu-hal Vulkan (the subpass
  input reference, the subpass and pipeline flags, descriptors) and the wgpu
  API. Weeks, and a fork to rebase on every wgpu release (about every three
  months).
- **Raw Vulkan beside wgpu** (`CommandEncoder::as_hal_mut` between wgpu's own
  passes): our own render pass, pipelines and descriptor sets for the passes
  that read the frame, and a patch to the SPIR-V naga makes (the read of the
  snapshot texture becomes an `OpImageRead` of a subpass input), plus keeping
  wgpu's image layout tracking true. Contained in this repo and no fork, but
  fragile, and the pipelines for the many draw states would be built twice.
  About one to two weeks.
- On balance the raw route is cheaper to own and the wgpu patch is the
  cleaner one if it could go upstream, but neither pays for a gain this size.

### Order from here

1. Make the pixels cheaper: the upscaler of §6 step 1 (renderer at 50–75% of
   the pixels, HUD at full size). It attacks the biggest measured share and
   works on every driver and every SoC.
2. Look at the world pass (467 draws, 5.7 ms) and the destination-alpha passes
   (2.2–4.4 ms) for what they draw: with `SSX3_GFX_GPUTIME=2` they are
   already separated.
3. Framebuffer fetch only if the passes become the largest item after 1 and 2.

## 9. The upscaler (patch 0070): what is built, and what the temporal path still needs

`SSX3_UPSCALE=spatial` with `SSX3_RESOLUTION` below 100 (the app's
**Upscaling** setting). The frame is drawn like this:

1. The 3D scene, at the render size, as before.
2. At the first HUD draw: a pass makes the display-size image from the scene
   (`upscale.rs`, Catmull-Rom bicubic on the colour, the nearest texel for the
   alpha, which holds the GS's destination alpha and must keep its values).
3. From there the HUD, the menus and the game's display-buffer copy (the
   frame through its colour filter, into its own target) are drawn on
   display-size targets: their scissors are scaled, their frame snapshots and
   bind groups use display-size snapshots, and the image that is presented is
   the display-size copy. Text and widgets are sharp at any render size.

Checked on the Thor (Turnip R2, 60% per axis, Metro City): 60 fps, the same
scene and colours as without it, the HUD at full size. GPU cost at 1080p, per
frame: the upscale pass 0.71 ms, the HUD pass 0.24 ms, the display copy at
full size about 0.5 ms more than at the render size (about 1.5 ms in all; GPU
busy was 5–8 points higher than with the plain presenter in the heavy part).
So at 60% it pays only where the saved pixels (see §3) outweigh that; the
point of this stage is the quality and the place where a temporal upscaler
goes.

**What the temporal path (GSR2 / FSR 3.1) still needs**, in order:

1. **Jitter.** A sub-pixel offset added to the 3D draws' screen position,
   not the HUD's, from a Halton sequence; `Upscaler::run` already takes it.
   The draws' shaders (`draw.wgsl`, `gpuvu.wgsl`, the Bezier prepass and the
   shadow caster) need one common place for it.
2. **Motion vectors**, a render-size `Rg16Float` texture of previous minus
   current position in render pixels (the layout the Bloodborne GSR2 port
   reads). First the camera's, from the depth buffer and the previous and
   current camera matrices (`post::cam_matrices`, kept one frame), which
   covers terrain and scenery; `Upscaler::run` takes the texture. Then the
   riders and other moving objects, whose `MatrixRecord`s do not keep an
   index between frames; until then a mask makes the upscaler trust history
   less there.
3. **The shaders.** SGSR2 (BSD-3) converted to WGSL: the Bloodborne repo has
   a GLSL compute port of both passes
   (`gpu/shadps4/video_core/host_shaders/gsr2_convert.comp`,
   `gsr2_upscale.comp`) that already reads such a motion image. History
   textures live in `upscale.rs`.
4. **The scene's HUD dependencies.** The game's own frame-sampling effects in
   the scene read the frame at unjittered positions; check for smearing.

Known limits of the spatial stage: the display copy's draw is still labelled
with the render size in `SSX3_GFX_GPUTIME=2` (cosmetic), a frame whose
display-buffer target is not found falls back to the plain presenter scaling,
and a pass that samples the *previous* display buffer would see a stale one
(none seen in a race and the menus).

### Stage 1 of the temporal path: camera motion vectors (patch 0070)

`motion.rs` / `motion.wgsl`: a pass before the upscale makes a render-size
`Rg16Float` texture of *previous minus current* position in render pixels,
from the scene's depth buffer and the previous and current camera (the same
world reconstruction the ambient occlusion uses; the previous camera is kept
one frame, rebased on the current frame's origin point for f32 precision).
Moving objects count as part of the world here: they are not in these vectors
yet. `SSX3_UPSCALE=mv-debug` shows them as a picture in place of the 3D image
(grey still; red/green = x/y motion, 0.05 colour per pixel).

Checked on the Thor (60% resolution, Metro City, rider in the air): a smooth
field with no noise or holes; the ground flows away from the centre and
downwards (previous position is up and outward of the current), the far
background is still, as it should be for a camera moving forward. 57–60 fps
with it on. This confirms the signs and the reconstruction by eye only; a
numeric check against a known camera move has not been done.

### Stage 2 of the temporal path: jitter and GSR2 (patch 0070)

`SSX3_UPSCALE=gsr2` (with `SSX3_RESOLUTION` below 100; the app's "Temporal
(experimental)"):

- **Jitter.** A Halton (2, 3) offset, 8 × (display / render)² phases (8–64),
  moves the 3D draws' clip position (`draw.wgsl` and `gs_vertex_q` in
  `gpuvu.wgsl`, through two words of the batch uniform that were padding).
  The HUD, the game's post passes and the other render targets are not
  jittered. The texture LOD bias follows the render size (−log2 of the scale).
- **Motion vectors.** `motion.rs` as in stage 1, now correcting for the
  jitter (the pixel's world point is reconstructed `jit` back).
- **Upscaler.** Snapdragon GSR2's two-pass fragment variant in WGSL
  (`gsr2.wgsl`, BSD-3, Qualcomm's notice kept): *convert* (vectors, a
  depth-edge weight; the depth is reversed here, so the shader reads
  `1 − depth`), *upscale* (nine samples, history from the last frame moved
  by the vectors, clamped to the neighbourhood's colour box). The upscale
  pass writes the history and the frame's colour target together; the alpha
  is the nearest scene texel's.
- **History.** Dropped (no history for the next frame) on a new size, in
  menus and HUD-only frames, and when there is no camera or no previous one.
  A camera cut inside a 3D frame is not detected yet.
- **Riders and particles** have no vectors of their own and there is no mask
  yet.

Checked on the Thor (60% resolution, Metro City, Turnip R2): 60 fps, no
validation errors, a sane picture with the HUD at full size; the shader files
pass the validator in `cargo test -p ssx3-gfx gsr2`. GPU cost of the two
passes: 1.52 ms at 1080p (the spatial filter 0.71 ms), with the full-size HUD
0.24 ms as before.

**Not judged yet:** whether it looks better than the spatial filter. The
scripted race puts the rider in a different place every run, and the one
static-scene comparison caught a wiped-out rider, so the frames could not be
compared fairly. Ghosting behind the rider and the spray is the thing to look
for. Next: a repeatable scene (a paused 3D frame, or a held pose) and a
sequence of frames, not single screenshots.

### Status: paused (2026-11-29)

**First play-test of `gsr2` on the Thor (by the owner):** the rider is slightly
transparent some of the time with the temporal setting. That is the expected
failure of camera-only vectors: the rider (and the spray) move on their own,
so the history behind them is wrong and the colour box lets it show through.
It confirms the next step the plan named: **per-object motion (or at least a
mask that makes the upscaler trust history less on moving draws)**. Both need
the draws' previous-frame transforms, which the renderer does not keep today:
each draw has a `MatrixRecord` (view-projection, world-to-clip) but its index
is not stable between frames, so previous matrices must be matched by draw
(by texture and packet start, say) or recorded by the game's own update. A
mask alone (a second colour output for draws from the skinned-rider program
and the particles) is the cheaper first try.

Work on the upscaler is paused here: the spatial filter (`spatial`) is the
setting to use; `gsr2` stays in the app as "Temporal (experimental)".
