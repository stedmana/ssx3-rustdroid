# M0: desktop baseline

_Recorded 2026-11-23 on the build PC, against ssx3-decomp `869b2ad`._

M0 produces the reference that M1 (and every later Android build) is checked
against: the final EE RAM of a scripted race run by the desktop headless
runner. The recompiled game is deterministic when stepped one VSync at a
time, so a correct port must leave all 32 MiB of EE RAM **byte-identical**.

## Machine

| | |
|---|---|
| CPU / RAM | Intel Core i9-13900K (32 threads), 32 GB |
| GPU | NVIDIA GeForce RTX 4090, driver 621.24 (wgpu picks Vulkan) |
| OS | Windows 11, Git Bash; Rust 1.100.0 (MSVC host) |
| Disc | `SSX 3 (USA).iso`, 3,005,415,424 bytes, SHA-256 `3c2f8eb1…61ebf5`; `orig/SLUS_207.72` matches the SSX 3 USA hash |
| Layout | toolchains and SDKs on `F:\dev` (`. /f/dev/env.sh`), target dirs `F:\dev\build\{desktop,android}`, outputs `F:\dev\work\{m0,m1}` (never in a repo) |

## Generate and build

From the submodule (`ssx3/`), with `SSX3_ISO` pointing at the disc:

| Step | Command | Time |
|---|---|---|
| Code generation | `python tools/setup.py` (extracts `orig/`, `vu_recomp`, `recomp-ee`: 13,306 EE functions, 813,495 instructions, 16 shards, 57 MB of Rust; 656 IOP functions) | 112 s |
| Desktop build | `CARGO_TARGET_DIR=F:\dev\build\desktop cargo build --profile game -p ssx3` (`ssx3.exe` and `ssx3-headless.exe`) | 5 min 18 s (clean) |

`generated/` is target-independent, so the same tree is cross-compiled for
Android in M1.

## The reference race

`F:\dev\work\m0\run_ref.sh LABEL` runs `ssx3-headless.exe 3600` from the
submodule directory with:

| Setting | Value |
|---|---|
| `SSX3_EVENT` / `SSX3_RIDER` | `BRA2` / `moby` (boots straight into the event) |
| `SSX3_INPUT` | the 78 presses in [`scripts/bra2_input.txt`](../scripts/bra2_input.txt) (frames 600–2488, pad 1) |
| `SSX3_DEBUG_LENSFX_VIS` | `1` (`NATIVE_LENSFX=1` unsets it) |
| `SSX3_MEMCARD` | a fresh path per run (the race does not write it) |
| `SSX3_RAM_DUMP` | `<run>/ram.bin`, written at exit |
| Frames | 3600 VSyncs, no screenshots, no `SSX3_BENCH` |

The runner's own defaults apply as well: movies skipped, full-length memory
card screens, `Audio::Off`, settings from the environment.

## Reference result

| Run | EE RAM SHA-256 | Wall |
|---|---|---|
| refA | `7dcd94807ff07c8bb8cf6146dc73daa0b71f878aeaf5f0665f5b509d6ab87a65` | 59.1 s |
| refB | `7dcd94807ff07c8bb8cf6146dc73daa0b71f878aeaf5f0665f5b509d6ab87a65` | 47.9 s |

The two runs are identical, and so are their logs apart from timings: 60
status lines (one every 60 frames), `halted: None`, `misses: {}`. The
disc was read from a slow USB drive. The same race takes 30.8 s when it is the
only job on the machine (below).

**Reference hash: `7dcd9480…6ab87a65`.**

## Performance

`SSX3_BENCH=1000:3600` was not part of the reference runs. These numbers come
from M1's host build of `ssx3-headless-android`, which runs the same frame
loop over the same engine and leaves the same RAM (see
[m1-headless.md](m1-headless.md)). It was the only job on the machine:

| Metric | Value |
|---|---|
| 3600 frames | 29.7 s, 121 fps (8.25 ms/frame); boot 0.86 s |
| Bench 1000..3600 (game thread wall per frame) | mean 8.33 ms, p50 7.85, p95 14.06, p99 17.67, max 59.2 ms |
| Frame sink (game thread) | 0.20 ms per frame; typed frame 1.19 ms; waits for depth 0.07 ms |
| Render thread | build 3.79 ms, prepare 0.48 ms, encode+submit 1.69 ms; 491 draws, 18.3 passes per frame |

The window front end paces at 59.94 Hz, so there is plenty of headroom.
