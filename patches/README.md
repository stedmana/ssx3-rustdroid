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
| `0001-tick-rates-for-120hz.patch` | `ssx3-game-base/src/tick.rs`: per-tick constants upstream does not yet rescale, for 120 Hz (rider pose slew rates, spray fade-in, air camera swing). Nothing changes at 60 Hz. See [docs/m8-120fps.md](../docs/m8-120fps.md). |
| `0002-renderer-and-gpu.patch` | `ssx3-gfx`, `ssx3-ps2/src/gpu.rs`, `ssx3-engine`: what the app needs from the renderer and GPU device. Adreno Bezier array fix ([m5-adreno.md](../docs/m5-adreno.md)); pipeline log; Bezier compute prepass, which replaces upstream's fused two-layer draw for Bezier terrain ([m7](../docs/m7-gpu-bezier-alloc.md)); custom Vulkan instance and extra device extensions ([m7-turnip.md](../docs/m7-turnip.md), [m10](../docs/m10-frame-generation.md)); PCSX2 texture packs ([m7](../docs/m7-texture-packs.md)); GPU pass timing and the upscalers ([m9](../docs/m9-optimisation.md)); the renderer-side wide HUD (`SSX3_HUD=wide`), now off by default in favour of upstream's `SSX3_HUD_EDGE`. |
