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
| `0010-gpu-front-end-instance.patch` | `ssx3-ps2/src/gpu.rs`: `gpu::set_instance(wgpu::Instance)` lets the front end hand over the instance the shared device is created on (before `Engine::boot`); the engine still picks the adapter and sets up the device as before, and falls back to its default instance if the given one yields no adapter or device. Without a call nothing changes. The app uses it for custom Vulkan drivers: a Mesa Turnip build loaded through libadrenotools and wrapped with `wgpu::Instance::from_hal` (`crates/ssx3-rustdroid/src/vkdriver.rs`, [docs/m7-turnip.md](../docs/m7-turnip.md)). The upstream proposal is [upstream.md](../docs/upstream.md) C1/E. |
