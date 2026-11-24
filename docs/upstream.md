# Upstream proposals for ssx3-decomp (drafts)

_Drafted 2026-11-24 against ssx3-decomp `869b2ad`. Nothing here has been
sent yet._ These are ready-to-paste issue and pull-request texts for
[andersfischernielsen/ssx3-decomp](https://github.com/andersfischernielsen/ssx3-decomp).
Upstream's rule for front ends ([`docs/frontends.md`](../ssx3/docs/frontends.md),
"Using this repository from another one") is that anything a front end
needs from the engine belongs in `ssx3-engine`, so every front end gets it.
What this repository carries as [`patches/`](../patches/README.md) is meant
to go away that way.

Before sending: check each against upstream `main` (it moves daily), rebase
the patches, and run upstream's gates (`cargo test` of the touched crates,
`python3 tools/integrate_wave.py gate` for anything that could change the
RAM of the scripted race). Never attach logs or screenshots that show the
game beyond what is needed (upstream: no screenshots of large parts of the
game), and never the generated code.

Order of sending: A (a real bug, small), B (a diagnostic, small), the doc
fix in C6 (one line), then the API discussion C1–C5 as one issue (E is
C1's minimal form as a PR), F (a feature, medium) and D whenever the app is
public.

---

## A. PR: Bezier clipper arrays of 16, so Adreno 740 links `vs_bezier`

**Branch:** `gfx-bezier-adreno`. **Patch:** [`patches/0001-gfx-bezier-clipper-arrays-for-adreno.patch`](../patches/0001-gfx-bezier-clipper-arrays-for-adreno.patch).
**Evidence:** [`docs/m5-adreno.md`](m5-adreno.md).

> **Title:** gfx: give the Bezier clipper's polygon arrays 16 entries (Adreno 740 fails to link `vs_bezier` with 9)
>
> On Qualcomm's proprietary Vulkan driver for the Adreno 740 (Snapdragon 8
> Gen 2; driver build 0676.53 of 12/27/23, as shipped on the AYN Thor,
> Android 13), the GPU-vertex Bezier terrain pipeline (`vs_bezier` in
> `gpuvu/bezier.wgsl`) fails to link:
>
> ```
> I AdrenoVK-0: Failed to link shaders.
> I AdrenoVK-0: Pipeline create failed
> [gs] GPU device lost (Unknown): Unexpected error variant (driver implementation is at fault)
> ```
>
> wgpu-hal 30 maps any `vkCreateGraphicsPipelines` error other than
> out-of-memory to `DeviceError::Unexpected`, and wgpu-core treats that like
> a lost device, so the whole renderer stops the first time terrain is drawn
> (frame ~96 of a race; ~40 with a warm pipeline cache, when the prewarm
> thread compiles it). There is no GPU fault or hang (kgsl is quiet); it is
> the shader compiler.
>
> **Bisect** (a standalone wgpu probe creating just this pipeline, ~100 ms
> per variant on the device):
>
> | `bz_poly` / `bz_next` size (and loop bounds) | Result |
> | --- | --- |
> | 4, 6, 7, 10, 11, 12, 16 | links |
> | **8, 9** (upstream: 9) | **fails** |
> | 10, 12 or 16 with the bounds still 9 | links |
>
> Simplifying the clipper (no intersection math, one plane, no `break`, no
> `%`, no dynamic indexing, function-local instead of `var<private>`,
> fixed-count or `loop {}` loops) still fails: the trigger is the arrays'
> length, probably the compiler's register layout. Every other entry point
> links with every `LIT` value and both clip-depth modes; the shadow
> module's `vs_bezier` links because the clipper is dead code there. With
> `SSX3_GPU_VU_SKIP=mat1,mat2` (Bezier on the CPU) the device survives, which
> is how it was narrowed down.
>
> **Fix:** `array<BzVert, 16>` for both, with a comment. The clipper still
> caps polygons at 9 vertices (`m < 9u`, `min(m, 9u)`), and every index
> stays below 9 (writes are guarded, reads are `< n ≤ 9`, the fan read is
> `k + j ≤ k + 2 < n`), so the output is unchanged; the cost is a little
> more private memory in a path that only runs for triangles across the
> guard band.
>
> **Tested:** the scripted reference race (BRA2, moby, 3600 frames) on the
> Thor gives EE RAM byte-identical to the desktop
> (`7dcd9480…ab87a65`), with no device loss, also with
> `SSX3_FAST_MATH`, `SSX3_RENDER_SCALE=2`, FXAA/AO/modern bloom/snow and
> `SSX3_SHADOWS=1`. Desktop rendering is unaffected (same code path, same
> results).

Optional follow-up for the same PR or a separate issue: a driver that
rejects one pipeline currently takes the whole device with it. Creating the
GPU-VU pipelines inside an error scope cannot catch it (wgpu loses the
device), but the engine could remember "this program failed on this
adapter" across runs (the pipeline cache directory is a natural place) and
route that program to the CPU VU path next time, the way
`SSX3_GPU_VU_SKIP` does by hand.

---

## B. PR: `SSX3_GFX_PIPELOG=1`, log each draw pipeline before and after creating it

**Branch:** `gfx-pipelog`. **Patch:** [`patches/0002-gfx-pipeline-log.patch`](../patches/0002-gfx-pipeline-log.patch).

> **Title:** gfx: `SSX3_GFX_PIPELOG=1` logs every draw pipeline the renderer creates
>
> When a driver fails to compile a pipeline, wgpu loses the device and the
> log only says "device lost". With `SSX3_GFX_PIPELOG=1`, `draw.rs` prints
> each pipeline it is about to create (`[pipelog] gpu <entry> lit <LIT> clip
> <mode> <key>`, `[pipelog] cpu <key>`, `[pipelog] shadow <program>`) and
> `[pipelog] done` after it. The last line without a `done` names the
> pipeline that failed. That is how the Adreno 740 `vs_bezier` failure (PR
> A) was found in one run instead of a bisect.
>
> Off by default; the cost is one settings lookup per pipeline creation
> (not per frame). Read through `ssx3_core::config`, so it also works from a
> front end's settings file (on Android there is no process environment).
> Documented in `docs/options.md` under the debug switches.

(Before sending: add the `docs/options.md` line; the patch here does not
touch upstream docs.)

---

## C. Issue: engine hooks a mobile front end needs

> **Title:** Front-end API: a few hooks for mobile front ends (Android)
>
> I am writing an Android front end
> ([ssx3-rustdroid](https://github.com/stedmana/ssx3-rustdroid), a
> NativeActivity + wgpu/Vulkan app using ssx3-decomp as a submodule, as
> `docs/frontends.md` describes). The engine API covers almost everything:
> boot once per process, `set_pad`/`set_sticks`, `advance`, `pause`/`resume`,
> `Audio::Pull` with `report_buffered`, `set_display_hz`, the settings
> closure, the `iso::set_opener` disc source, surface loss. Thank you for
> designing it that way. These are the gaps, roughly in order of value. I
> am happy to send PRs for whichever you agree with, in the shape you
> prefer.

### C1. GPU backend selection, or an injected instance/context

`ssx3_ps2::gpu::create_context` builds
`wgpu::Instance::new(InstanceDescriptor::new_without_display_handle())`
with every backend, then picks the high-performance adapter. On Android:

- **A Vulkan-only instance.** The renderer needs storage buffers in the
  vertex stage and compute, so GLES can never run it (Mali's GLES has zero
  vertex SSBOs). A device without Vulkan 1.1 should get a clear capability
  error at boot ("this GPU lacks X"), not a GL adapter that fails later.
- **An injected instance** for alternative drivers. On Adreno, ssx3-120
  ships Mesa Turnip because the vendor driver misrenders; wgpu 30 can wrap
  one (`ash::Entry::load_from("libvulkan_freedreno.so")` →
  `wgpu_hal::vulkan::Instance::from_raw` → `wgpu::Instance::from_hal`), but
  the engine has no way to receive it.

This repository now carries the smallest version of the second point as
[`patches/0010-gpu-front-end-instance.patch`](../patches/0010-gpu-front-end-instance.patch)
(`gpu::set_instance`, PR draft E below), and the Android app uses it to run
on Mesa Turnip loaded through libadrenotools ([m7-turnip.md](m7-turnip.md)).

Proposal: `EngineConfig::gpu: GpuChoice` with `Default` (today's
behaviour), `Backends(wgpu::Backends)`, and `Instance(wgpu::Instance)` (or
a whole `GpuContext` for a front end that already made a device), plus a
`boot` error variant for "no adapter with the required features/limits"
listing what is missing. The front end already shares the engine's device
for presenting (`ssx3_ps2::gpu::context()`), so injecting it is symmetric.

### C2. A log sink instead of `eprintln!`

There are about 420 `eprintln!` calls in the crates. Android discards
stderr, so a front end has to redirect fd 2 into logcat with a reader
thread (android-activity does this; every line then has the same tag and
priority, and multi-line messages get split). iOS has the same problem.

Proposal: a small `ssx3_core::log` facade, e.g. `ssx3_log!(level, "[gs]
...")` backed by a `set_sink(fn(Level, &str, &str))` that defaults to
`eprintln!`; or adopt the `log` crate with the bracketed prefix as the
target. Front ends route it to logcat/os_log/console; desktop output is
unchanged. It can be done crate by crate.

### C3. Thread-start hooks and worker counts

The engine starts its own threads (`ssx3-gfx`, `ssx3-gfx-depth`,
`pipeline-prewarm`, `ssx3-frame-build`, `gs-raster-N`, the scoped VU
workers in `ssx3-gfx` that size themselves from `available_parallelism`).
On a phone the front end wants to:

- pin the render and frame-build threads to the prime/performance cores and
  keep helpers off them (big.LITTLE: `available_parallelism` counts the
  little cores too, which makes the VU split slower, not faster);
- add them to an ADPF performance-hint session (Android's
  `APerformanceHintManager` needs the thread IDs) with a 16.67 ms target;
- name/priority them.

Proposal: `EngineConfig::on_thread_start: Option<Arc<dyn Fn(ThreadRole) +
Send + Sync>>`, called on each engine thread as it starts (`ThreadRole::
Render`, `DepthReadback`, `FrameBuild`, `Prewarm`, `Raster(i)`,
`VuWorker(i)`), plus a setting for the VU worker count (like
`SSX3_GS_THREADS` for the raster pool). The per-frame scoped VU threads
could also become a persistent pool through `vu::set_offload`, which
already exists; a hook would let the front end's pool be that.

### C4. `trim_memory`

Android asks apps to release memory (`onTrimMemory`, levels from
"running low" to "about to be killed"). The game's own memory is fixed, but
the renderer holds caches (pipelines, texture-pack mipmaps, readback
buffers, the GS pool's buffers) that could be dropped and rebuilt.
Proposal: `Engine::trim_memory(level)` that frees what can be recreated:
while paused in the background (level `UI_HIDDEN` or worse) everything
cacheable; while running, nothing. Peak RSS on the Thor is about 494 MB in
a race, so this is about staying alive in the background rather than
playing.

### C5. Recycling the stacks of dormant guest threads

Every EE thread gets a 64 MiB `corosensei` stack (`ssx3-ps2/src/threads.rs`,
`DefaultStack::new(64 << 20)`), mapped for the life of the coroutine. The
untouched part is only address space, but every page a thread ever touched
stays resident until its coroutine is dropped, also while the guest thread
is dormant or finished. On a phone, where the system kills background apps
by resident memory, that is memory the game no longer uses. Proposal:
return the stacks of threads that exit to a small free list (or
`madvise(MADV_DONTNEED)` them), and make the size a setting
(`SSX3_THREAD_STACK_MB`) once there is data on the deepest stack in a full
playthrough. Measure first: peak RSS in a race on the Thor is 494 MB in
total, and how much of it is stacks is not known yet.

### C6. Doc fix: "saves stay in ./saves on Android"

`docs/frontends.md`, "Using this repository from another one", ends the
platform list with "none on Android, so saves stay in `./saves`". An
Android app's working directory is `/`, which is not writable, so a front
end that relies on the default fails to save. Suggested wording:

> … elsewhere `$XDG_DATA_HOME/ssx3` (or `~/.local/share/ssx3`; an empty or
> relative variable counts as unset). Android has no default: its working
> directory is `/` (not writable), so an Android front end must set
> `save_root` (and `data_root`, `cache_root`) to the app's own folders, e.g.
> `Context.getFilesDir()` and `getCacheDir()`.

A one-line PR; could go with any of the above.

---

## D. README: listing the Android front end

ssx3-decomp's README lists the platforms in "Runs on macOS, Windows and
Linux, plus an experimental browser build in its own repository
([ssx3-web](https://github.com/andersfischernielsen/ssx3-web))." Suggested
change, once this repository is public:

> - Runs on macOS, Windows and Linux. Front ends in their own repositories:
>   an experimental browser build ([ssx3-web](https://github.com/andersfischernielsen/ssx3-web))
>   and an Android app ([ssx3-rustdroid](https://github.com/stedmana/ssx3-rustdroid):
>   Vulkan, controllers, touch controls, AYN Thor dual screen; you build the
>   APK yourself from your own disc).

If upstream prefers a table (as the front-end list grows):

| Front end | Platform | Repository | Status |
| --- | --- | --- | --- |
| `ssx3` | macOS, Windows, Linux | this repository | playable |
| ssx3-web | browsers (WebGPU, JSPI) | [ssx3-web](https://github.com/andersfischernielsen/ssx3-web) | experimental |
| ssx3-rustdroid | Android 10+, arm64, Vulkan 1.1 | [ssx3-rustdroid](https://github.com/stedmana/ssx3-rustdroid) | playable; performance work in progress (27–60 fps in races on Snapdragon 8 Gen 2) |

---

## E. PR: `gpu::set_instance`, a front-end supplied wgpu instance

> **Title:** gpu: let a front end supply the wgpu instance (custom Vulkan drivers)
>
> `ssx3_ps2::gpu::set_instance(wgpu::Instance) -> bool`, called before the
> shared device exists (before `Engine::boot`), makes `create_context` use
> that instance instead of `wgpu::Instance::new(...)`. The adapter choice and
> the device's features and limits are unchanged; if the given instance has
> no usable adapter or device, the default instance is used as before (and
> the reason printed). Without a call nothing changes. 30 lines in
> `gpu.rs`; no new dependencies.
>
> Why: an Android front end can load another Vulkan driver than the
> phone's, e.g. Mesa Turnip on Adreno through libadrenotools (as Yuzu,
> Skyline and Winlator do), and wrap it with
> `wgpu::hal::vulkan::Instance::from_raw` + `wgpu::Instance::from_hal`. The
> engine owns device creation, so it needs to be handed the instance. On an
> AYN Thor (Adreno 740) the game runs correctly on Turnip 27.0-devel with
> this (`docs/m7-turnip.md` of ssx3-rustdroid has numbers). It is the minimal
> form of C1; an `EngineConfig` field would do as well if you prefer that.

The patch: `patches/0010-gpu-front-end-instance.patch` (test: the app with
and without a custom driver; the headless reference race is unaffected,
it never calls it).

---

## F. PR: PCSX2 texture packs, DDS, several pack folders, background loading

**Branch:** `gfx-pcsx2-packs`. **Patch:** [`patches/0020-gfx-pcsx2-texture-packs.patch`](../patches/0020-gfx-pcsx2-texture-packs.patch).
Details and measurements: [m7-texture-packs.md](m7-texture-packs.md).

> **Title:** gfx: load texture packs made for PCSX2 (and DDS replacements)
>
> HD packs for SSX 3 exist for PCSX2 (`textures/SLUS-20772/replacements/`),
> named by PCSX2's hashes of the texture *in GS memory*
> (`<TEX0Hash>-<CLUTHash>-<bits>`), which the draw-layer renderer never
> has. This computes the same names from what `tex.rs` decodes: a GS
> block's 256 bytes depend only on the texels in it (the swizzle inside a
> block is fixed per format), so the blocks PCSX2 hashes (XXH3-64, row by
> row of blocks) are rebuilt from the texels; small and partial-word
> formats hash the unswizzled indices / TEXA-expanded colours, as PCSX2
> does; the CLUT hash is XXH3 of the index-ordered 32-bit CLUT. Mipmapped
> textures also get the names PCSX2 gives draws that sample their mip
> levels.
>
> With Bl4ckH4nd's HD pack (1640 BC7 DDS files, made in PCSX2), 156 of the
> 187 textures of the Metro City race match by name; the rest are not in
> the pack.
>
> Also: `.dds` replacements (BC1, BC2, BC3, BC7 via `bcdec_rs`, or
> uncompressed; their own mip chains); `SSX3_TEX_REPLACE` takes several
> folders (`PATH`-style, the first wins) and searches subfolders, so a
> PCSX2 pack folder can be dropped in as is; `SSX3_TEX_REPLACE_MAX` scales
> big replacements down on load; replacements load on two worker threads
> (`SSX3_TEX_REPLACE_ASYNC=0` for the old synchronous behaviour);
> `SSX3_TEX_DUMP_NAMES=pcsx2|both` dumps under PCSX2's names (packs that
> work in both); `SSX3_TEX_LOG=1` prints each texture's names. Renderer
> only (the scripted race's RAM is unchanged). New dependencies:
> `xxhash-rust` (xxh3 feature) and `bcdec_rs`, both pure Rust, no
> transitive dependencies. Documented in `docs/options.md`.

(Before sending: rebase; check that the browser build still compiles (the
loader threads are off on wasm32); no pack files or screenshots in the PR.)
