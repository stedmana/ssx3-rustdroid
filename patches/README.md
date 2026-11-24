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
| `0020-gfx-pcsx2-texture-packs.patch` | `ssx3-gfx` (`pcsx2.rs` new, `pack.rs`, `tex.rs`, `lib.rs`, `Cargo.toml`, `Cargo.lock`, `docs/options.md`): texture packs made for PCSX2 work as they are. The renderer computes each texture's PCSX2 names (XXH3 of the GS blocks and CLUT, rebuilt from the decoded texels) and looks them up next to upstream's own names; `.dds` replacements (BC1–3, BC7, uncompressed); several replacement folders (`SSX3_TEX_REPLACE=a:b`) searched with subfolders; `SSX3_TEX_REPLACE_MAX` (downscale), `SSX3_TEX_REPLACE_ASYNC` (worker-thread loading, default on), `SSX3_TEX_DUMP_NAMES=pcsx2\|both`, `SSX3_TEX_LOG=1`. Renderer only: the game's RAM is unchanged. Upstreamable: [docs/upstream.md](../docs/upstream.md) E, [docs/m7-texture-packs.md](../docs/m7-texture-packs.md). |
