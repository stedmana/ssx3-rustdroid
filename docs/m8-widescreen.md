# M8: a native-looking widescreen HUD and UI

Upstream already widens the game's 3D view to the screen's aspect (hor+,
`ssx3_ps2::frame_sink::set_view`) and draws the HUD narrowed by
`hud_squeeze` = (4/3) / (screen aspect), so its art keeps its shape. All of
the HUD and all front-end screens then sat in a centred 4:3 box. Menus had
black pillars, the race HUD sat in from the screen's edges, and front-end
snowflakes and pause art spilled into the pillars.

Patch [`0040-gfx-widescreen-hud.patch`](../patches/0040-gfx-widescreen-hud.patch)
places the HUD the way a game made for the wide screen would. One setting
controls it:

| `SSX3_HUD` | Settings screen ("Display" → "HUD layout") | Effect |
| --- | --- | --- |
| unset / `wide` | Widescreen (default) | The race HUD at the screen's edges; menus centred on backdrops that fill the screen; fades and tints fill it. Nothing is stretched except full-screen backdrops and tints. |
| `4:3` | 4:3 (original) | Everything in the centred 4:3 box: **pixel-identical** to the renderer without the patch. |

It is renderer-only (approach (a) of the task): guest RAM is never read or
written for it, so the game runs identically in both modes (see
[Determinism](#determinism)). At 4:3 output (`hud_squeeze` = 1) the patch
does nothing.

## Where it lives

- `ssx3/crates/ssx3-gfx/src/hud.rs` (new): `Hud` (the setting), the
  classification (`layout`, `is_menu`), the placing (`transform`), unit
  tests. `SSX3_HUD_LOG=1` prints each frame's groups, boxes and anchors.
- `gs.rs`: with `hud_wide`, HUD primitives on the main target are drawn
  *unsqueezed* and recorded into the current group: CPU vertex ranges, GPU
  calls (uniform base and bounds), and the bounding box in frame pixels.
  `hud_place` runs at the end of the frame build, before the frame-blend
  packet. It classifies the groups and applies `x' = k·x + d` to each
  group's CPU vertices. For its GPU calls it writes `k` and the matching
  centre into the call's squeeze uniforms (qword 29 `.z/.w`, which
  `gs_vertex_q` in `gpuvu.wgsl` already applies). It also recomputes the
  batches' bounds. Batches are keyed on the HUD tag and the target, so a
  batch never mixes placed and unplaced calls.
- `lib.rs`: each event of the frame (one VU call, direct packet, native draw
  or PATH3 packet) closes the current group (`hud_group_end`). `hud_place`
  is called before the flip blend.
- `options.rs` (`Options::hud`), `ssx3-engine/src/render.rs` (read from the
  settings), `ssx3-engine/src/lib.rs` (`SSX3_HUD` among the renderer keys,
  so the desktop applies a change live), `gfx_replay` (reads `SSX3_HUD`),
  `docs/options.md`.
- Front end: `SettingsActivity.kt` (the "HUD layout" choice),
  [settings.md](settings.md), `crates/ssx3-rustdroid/src/options.rs`
  (`HUD`, `hud_wide`, for overlays of our own that care about the HUD's
  corners; the engine reads the key itself from `settings.cfg`).

## How elements are classified

What the game draws on HUD layers (draw layer ≥ 9, `gs::Tag::hud`) is cut
into **groups**: one group per packet of a HUD draw. A group is one strip,
one string of glyphs, one sprite batch or one GPU call list. Each group has
a bounding box in the 512-wide GS frame. GPU-only calls whose bounds are
unknown (the front end's 3D riders and props) have no box and stay centred.
Then, in order:

1. **Fill.** A group that spans the frame's width (within 2 % of both edges)
   is a backdrop, a fade, a tint or a letterbox bar. It is stretched over the
   whole output, so fades, tints and menu backgrounds fill the wide screen.
2. **Extend.** A tall (≥ 95 % of the height), wide (≥ 25 % of the width)
   backdrop that reaches *one* side of the frame keeps its inner edge where
   the centred 4:3 layout puts it, and its outer edge is pulled out to the
   screen's edge. Examples are the main menu's white gradient on the right
   and Setup Character's stripes. No race HUD group is that large.
3. **Menu frames.** If the frame's first group with a box covers the whole
   frame, the frame is a *menu*: front end, loading screens, the pause
   menu. Its layout is composed as a whole, so apart from Fill and Extend
   everything stays centred, as a wide-screen game keeps its menus in a
   centred safe area. (Anchoring menu pieces to the edges was tried first.
   On Select Character it pulled the stat values and the SSX logo away from
   their bars, and on the main menu it pulled the button legend away from
   its icons.) A fade drawn over the race HUD comes *after* the HUD, so it
   does not make a race frame a menu.
4. **Elements** (other frames: the race HUD, the race intro, results). Groups
   whose boxes touch or overlap (within 1 px) are joined (union-find) into
   one element that moves as a whole: a panel and its text, the adrenaline
   coil and its marker, a frame's pieces. An element whose box is centred in
   the left third of the 4:3 frame is anchored to the screen's left edge,
   one in the right third to the right edge, and the rest stays centred.
   Each keeps its shape (narrowed by `hud_squeeze` as before); only its
   offset changes.

The classification is per frame, from geometry only, so it needs no list
of game functions or textures. It held on every captured screen (below).

## What moved where (16:9 and 20:9)

| Screen | Before (centred 4:3 box) | Now (`wide`) |
| --- | --- | --- |
| Race HUD: place (`5TH/6`), progress meter and `%`, speed (`MPH`) | in from the left edge by the pillar width | at the left edge |
| Race HUD: score, `SUPER/UBER`, trick points popup, adrenaline coil and `S` | in from the right edge | at the right edge |
| Race HUD: timer, combo counter, trick names, `RECOVER` bar, countdown, `GO!`, `FINISH!` | centred | centred (unchanged) |
| EA Radio "now playing" panel | inside the box, bottom left | bottom-left corner |
| Race intro briefing, results table, "6th place" panel | centred | centred |
| Front-end menus (title, main menu, character and course select, My Rules) | black pillars, snowflakes in the pillars | backdrops fill the screen, the menu stays centred, the side gradients and stripes reach the edges |
| Loading screens | black pillars | backdrop fills, layout centred |
| Pause menu | the 3D scene showing left of the menu | the pause tint fills the screen, the menu centred |
| Intro movies (EA, THX, intro) | pillarboxed 4:3 | pillarboxed 4:3, as authored (the movie's tiles touch: one centred element) |

## UI catalogue

| Item | Status | Notes |
| --- | --- | --- |
| In-race HUD anchoring | **fixed** | hor+ by thirds, per element |
| Centred HUD text (timer, combo, tricks, countdown, FINISH) | **fixed** (stays centred) | |
| Front-end menus and backgrounds | **fixed** | Fill and Extend for backdrops; contents centred |
| Character and course select | **fixed** | as menus |
| Loading screens (front end and in-race) | **fixed** | backdrop or tint fills |
| Pause menu | **fixed**, one leftover | the top and bottom chrome bars end at the 4:3 edges (each is a 205-px piece at one side; stretching thin bars by rule also caught the front end's orange frame, so they stay) |
| Results | **fixed** | one centred element; the race HUD behind it hor+ |
| Fades, tints, flashes | **fixed** by rule | any group spanning the frame's width fills the screen (unit-tested; seen on the pause tint and the in-race loading fade); no mid-fade frame was in the captures |
| Letterbox bars | **fixed** by rule | full-width groups fill; none in the captured frames (the race intro's black band at the bottom is the 3D camera's view, the same before) |
| FMVs | **as authored** | pillarboxed 4:3, not stretched (unchanged) |
| Speed and boost effects | **not HUD, unchanged** | the post passes (depth fog, bloom, colour filter: PATH3, `Tag::post`) and the 3D particles and trails already cover the widened frame |
| Snowflake wipe between the title and the main menu | **leftover** | a menu-frame transition: its flakes stay in the centred area (the sides show the backdrop meanwhile) |
| Menu art drawn past the 4:3 frame (overscan) | **leftover** (as before) | e.g. the pause menu's mountain and the main menu's "3" logo continue into the side areas; on the PS2 the TV cut it off |
| Front end's own touch pad over the HUD | **known** | with touch controls the pad can now cover the left- and right-anchored HUD (it hides when a gamepad is used; `options::hud_wide` lets an overlay know) |

## Determinism

The reference BRA2 race (3600 frames, `scripts/bra2_input.txt`, rider moby,
`SSX3_DEBUG_LENSFX_VIS=1`), desktop `ssx3-headless.exe` with the patch, EE
RAM sha256:

| Run | Output | RAM sha256 |
| --- | --- | --- |
| reference (M0/M1) | native 512×448 | `7dcd94807ff07c8bb8cf6146dc73daa0b71f878aeaf5f0665f5b509d6ab87a65` |
| `SSX3_HUD` unset (wide) | native | `7dcd94807ff07c8bb8cf6146dc73daa0b71f878aeaf5f0665f5b509d6ab87a65` |
| `SSX3_HUD=4:3` | native | `7dcd94807ff07c8bb8cf6146dc73daa0b71f878aeaf5f0665f5b509d6ab87a65` |
| without the patch | `SSX3_RENDER_SIZE=1920x1080` | `00242c772651ea11d24a39c185bfd1e9686d496ef3875234cbed2d78ca3afcdb` |
| wide / `4:3` | 1920x1080 | `00242c77…` / `00242c77…` (same) |
| without the patch | `SSX3_RENDER_SIZE=2400x1080` | `a9b0d6a0bd02c788aa587564dbcdef2e94cad14e68c2df7b030373452c8a4408` |
| wide / `4:3` | 2400x1080 | `a9b0d6a0…` / `a9b0d6a0…` (same) |

A wider render size changes the RAM by itself: upstream's view widening
gives the game's camera the screen's aspect. The HUD setting changes
nothing at any size, because the HUD is placed after the game has drawn.

Pixels: with `SSX3_HUD=4:3`, 67 replayed frame dumps (front end, race,
pause, results, movies) at 1920x1080, the 21 screens of the before/after set
at 1920x1080 and 2400x1080, and 48 live race shots at both sizes, are byte-identical to the renderer without the patch.

## On a device

Android emulator (1920x1080, arm64 + x86_64 debug APK of this branch, the
front-end input script `RUSTDROID_INPUT=@…` driving the menus into a race):
with the default the menus fill the screen and the race HUD is at the
edges. With `SSX3_HUD=4:3` in `settings.cfg` it is the old centred box with
pillars. With touch controls shown, the pad's L1/R1 buttons now sit over the
place and score readouts (see the catalogue).

The AYN Thor check is still to do: this branch's APK has versionCode 54,
and the Thor had 55 installed (a newer `main`), so `adb install -r` refused
the downgrade. Install with `adb install -r -d` or from a merged build.

## Testing it

Frame dumps (`SSX3_FRAME_DUMP=3`) replayed with `gfx_replay` make this quick:
`SSX3_RENDER_SIZE=2400x1080 SSX3_HUD=wide gfx_replay out.png frame-2.bin
frame-1.bin frame-0.bin` in a dump folder, with `SSX3_HUD_LOG=1` to see the
groups. Unit tests: `cargo test --profile game -p ssx3-gfx --lib hud`.
