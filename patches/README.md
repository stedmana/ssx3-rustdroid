# Engine patches

Changes to the `ssx3/` submodule (ssx3-decomp) that this front end needs and
that are not upstream (yet). Each is a plain `git diff` taken in the
submodule, applied in file-name order.

`scripts/build-headless.sh` and `scripts/build-native.sh` run
`scripts/apply-patches.sh` first, which applies each patch that is not
already in the submodule's working tree (one that reverse-applies is
skipped), so a fresh checkout builds with them and re-running is harmless.
By hand:

```sh
scripts/apply-patches.sh --check   # applied / missing, per patch
scripts/apply-patches.sh           # apply the missing ones
git -C ssx3 diff                   # = the patches, nothing else
```

The submodule therefore shows as modified (`git status`: `ssx3 (modified
content)`); its commit stays upstream's. To drop the patches:
`git -C ssx3 checkout -- .` (then rebuild).

When the submodule is bumped and a patch no longer applies, the script
stops with an error: redo the change on the new upstream code and replace
the patch with `git -C ssx3 diff -- <files> > patches/NNNN-name.patch`
(or delete it if upstream took it).

| Patch | What and why |
|---|---|
| `0001-gfx-bezier-clipper-arrays-for-adreno.patch` | `ssx3-gfx/src/gpuvu/bezier.wgsl`: the Bezier terrain clipper's two private polygon arrays get 16 entries instead of 9 (still at most 9 used, so the results are the same). With 8 or 9 entries the Adreno 740's proprietary Vulkan driver (Snapdragon 8 Gen 2, driver 0676.53 of 12/27/23, the AYN Thor's) fails to link the `vs_bezier` pipelines (`AdrenoVK: Failed to link shaders / Pipeline create failed`). wgpu maps that failure to `DeviceError::Unexpected` and loses the device, so the whole renderer stops when the first terrain is drawn. See [docs/m5-adreno.md](../docs/m5-adreno.md). Worth sending upstream. |
| `0002-gfx-pipeline-log.patch` | `ssx3-gfx/src/draw.rs`: `SSX3_GFX_PIPELOG=1` prints every draw pipeline the renderer creates (entry point, `LIT`, clip-depth mode, blend/depth key) before and after creating it. A driver that fails to compile a pipeline loses the device. The last line without a `done` after it names the pipeline that failed. Off by default (one environment lookup per pipeline creation). A diagnostic for the device matrix. |
| `0003-gfx-bezier-compute-prepass.patch` | `ssx3-gfx`: the Bezier terrain's GPU vertices (`mat1`/`mat2`, `gpuvu/bezier.wgsl`) come from a compute prepass. One thread per strip triangle (`cs_bezier_strips`) or per guard-band-crossing triangle (`cs_bezier_fans`, the program's clipper run once) writes the frame's Bezier vertices into a record buffer, and the draws read them (`vs_bezier_pre`: vertex index = record; jobs and record ranges from `Gs::gpu_draw`, the pass at the start of the frame's encoder in `lib.rs`, pipelines in `draw.rs` `BezierPrepass`). Before, `vs_bezier` evaluated the whole triangle in each of its 3 (or 21) vertices and carried the clipper's registers and private arrays in every vertex, in every bin of a tiled GPU: it kept the Adreno 740 saturated (27 → 12 ms per frame headless at 1080p with the prepass, below the CPU path's 12.2; same images byte for byte). `SSX3_BEZIER_PREPASS=0` (documented in `docs/options.md`) keeps the old shader, which also stays for the shadow pass; the prepass is off where the device has no compute shaders. `gs_vertex` gets a variant taking the call's GS qwords (`gs_vertex_q`). See [docs/m7-gpu-bezier-alloc.md](../docs/m7-gpu-bezier-alloc.md). Worth sending upstream. |
| `0010-gpu-front-end-instance.patch` | `ssx3-ps2/src/gpu.rs`: `gpu::set_instance(wgpu::Instance)` lets the front end hand over the instance the shared device is created on (before `Engine::boot`); the engine still picks the adapter and sets up the device as before, and falls back to its default instance if the given one yields no adapter or device. Without a call nothing changes. The app uses it for custom Vulkan drivers: a Mesa Turnip build loaded through libadrenotools and wrapped with `wgpu::Instance::from_hal` (`crates/ssx3-rustdroid/src/vkdriver.rs`, [docs/m7-turnip.md](../docs/m7-turnip.md)). The upstream proposal is [upstream.md](../docs/upstream.md) C1/E. |
| `0020-gfx-pcsx2-texture-packs.patch` | `ssx3-gfx` (`pcsx2.rs` new, `pack.rs`, `tex.rs`, `lib.rs`, `Cargo.toml`, `Cargo.lock`, `docs/options.md`): texture packs made for PCSX2 work as they are. The renderer computes each texture's PCSX2 names (XXH3 of the GS blocks and CLUT, rebuilt from the decoded texels) and looks them up next to upstream's own names; `.dds` replacements (BC1–3, BC7, uncompressed); several replacement folders (`SSX3_TEX_REPLACE=a:b`) searched with subfolders; `SSX3_TEX_REPLACE_MAX` (downscale), `SSX3_TEX_REPLACE_ASYNC` (worker-thread loading, default on), `SSX3_TEX_DUMP_NAMES=pcsx2\|both`, `SSX3_TEX_LOG=1`. Renderer only: the game's RAM is unchanged. Upstreamable: [docs/upstream.md](../docs/upstream.md) F, [docs/m7-texture-packs.md](../docs/m7-texture-packs.md). |
| `0050-tick-rider-slew-rates.patch` | `ssx3-game/src/tick.rs`: 16 more `PER_TICK` steps, for 120 fps (`RUSTDROID_FRAME_RATE=120`, [docs/m8-120fps.md](../docs/m8-120fps.md)). They are the rates of the rider's slewed parameters (`Rider +0x1f0` `{value, rate, target}` triples, moved once per update by `Rider_UpdateSlewedParams`). The cruise state (`RiderCruiseSub_HandleInput`, the carve and two pose rates, 1/30), the bump, the rail slide sub-state's enter and exit (1/15), the handplant exit, the spin pose (1/6) and leaving the ground (0.05, 5/3) set them from `.lit4` constants that did not follow the game rate, so at 120 Hz those poses (carving lean, landing compression, rail and spin poses) moved twice as fast. Upstream already converts the other setters the same way (prewind, natural air, finish line, uber grind, rail exit). Found with `RUSTDROID_SLEWPROBE=1` in `ssx3-headless-android` (every rate seen at 60 and 120 Hz); each constant is loaded at one site and stored straight into a rate (checked in the generated code). Nothing changes at 60 Hz (the race gate is identical). Worth sending upstream. |
| `0051-tick-spray-fade-air-swing.patch` | `ssx3-game/src/tick.rs`: two more `PER_TICK` entries, from the ssx3-120 project's census: the board spray's fade-in (`cDynamicSprayFX_UpdateEmitter8`, +0.01 per tick, a `Step`; its fade-out already uses the 1/60 step) and the chase camera's air swing (`ChaseCameraAlgorithm_ApplyAirSwing`, `axis = 0.8 axis + 0.2 new` per update, an `Affine` pair so the two shares stay complementary). Both run once per update (call profile: 60/s at 60 Hz, 120/s at 120 Hz). Nothing changes at 60 Hz. Worth sending upstream. |
| `0052-camera-heading-blend-rate.patch` | `ssx3-game/src/game/camera/trigger/cameratriggerfactory.rs`: `ChaseCameraAlgorithm_GatherRiderState` (0x162568) blends the chase camera's stored heading towards the rider's horizontal velocity by a kept share `r` (0.27–0.97, from the slope) once per update; off 60 Hz `r` becomes `r^(60/rate)`, so the camera follows turns at the same speed per second (it turned twice as eagerly at 120 Hz). Its two callers pass `.lit4` constants that nothing else converts. At 60 Hz the original bits. Worth sending upstream. |
