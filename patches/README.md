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
| `0040-gfx-widescreen-hud.patch` | `ssx3-gfx` (`hud.rs` new, `gs.rs`, `lib.rs`, `options.rs`, `bin/gfx_replay.rs`), `ssx3-engine` (`render.rs`, `lib.rs`), `docs/options.md`: `SSX3_HUD=wide\|4:3` (default `wide`). On an output wider than 4:3, the HUD is laid out like a native widescreen game's instead of in a centred 4:3 box. Each HUD packet is a group with a bounding box. Full-width groups (backdrops, fades, tints, letterbox bars) fill the screen, and tall side backdrops extend to the screen's edge. In menu frames (first group full-screen) the rest stays centred. In race frames, touching groups form elements, anchored left, centred or right by which third of the 4:3 frame they sit in (hor+). Shapes are kept. Renderer only: the game's RAM is the same in both modes and at every size, and `4:3` is pixel-identical to before. `SSX3_HUD_LOG=1` prints the groups. See [docs/m8-widescreen.md](../docs/m8-widescreen.md). Upstreamable. |
