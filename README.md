# ssx3-rustdroid

An Android front end for [ssx3-decomp](https://github.com/andersfischernielsen/ssx3-decomp),
the native Rust port of SSX 3 (PS2). The game runs as `ssx3-engine`
(the `ssx3/` submodule), wrapped in a thin Rust + Kotlin Android shell: Vulkan via wgpu,
widescreen through the game's own projection, controllers, touch, and AYN Thor dual-screen
support planned.

> SSX 3 is © Electronic Arts. This repository contains **no game data and no game code**.
> The generated code in `ssx3/generated/` comes from **your own disc** (`ssx3/tools/setup.py`),
> and any APK built from it contains code translated from the game: it is for your own
> device only and must never be shared.

Status: early bring-up. See [`docs/PLAN.md`](docs/PLAN.md).
