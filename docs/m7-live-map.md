# M7: a live race map on the bottom screen

_Started 2026-11-24 on branch `live-map`._ The AYN Thor's bottom screen
(the companion surface, `docs/dual-screen.md`) shows a live map of the race:
the whole course or a zoomed view following the player, the other riders'
positions and the standings, in a smooth outlined style or a pixel-art one.
Everything is read from guest RAM (never written), so the game stays
deterministic.

Code:

| Where | What |
| --- | --- |
| `crates/ssx3-racemap` | The data: riders (`race.rs`), the course's paths (`paths.rs`), trajectory outlines for courses without paths (`trail.rs`), a text dump (`dump.rs`); bounds-checked RAM reads (`guest.rs`). No dependencies; host tests. |
| `crates/ssx3-headless-android/src/racemap.rs` | `RUSTDROID_RACEMAP=N`: print the map's data every N frames; `RUSTDROID_RACEMAP_DUMP=file`: write it for the preview. |
| `crates/ssx3-rustdroid/src/map/` | The map: state and smoothing (`mod.rs`), the course's shape and fitting (`shape.rs`), the drawing (`draw.rs`), the two canvases (`canvas.rs`). Host-buildable. |
| `crates/ssx3-rustdroid/examples/map_preview.rs` | Draws a dump to PNGs on the host (a CPU port of the overlay shader): the design loop. |

## 1. The game data

All addresses are SLUS_207.72 (NTSC-U). Sources: `ssx3/docs/investigation/structs/`
(`world.md`: GameModule and the "AI" race manager; `rider.md`: `Rider`), the
C++ decompilation (DevvyDont/ssx3: `include/path/*.h`, `include/ai/rider.h`,
`src/ai/ai.cpp`; `config/symbol_addrs.txt` for `gPaths` and
`cBENewRaceInterface_newRace`) and `ssx3/crates/ssx3-game/src/event_boot.rs`
(the course records). Every value below was checked live in headless runs.

### Riders

```text
*(0x4a2c68)                 GameModule* (g_GameModule; 0 outside the game module)
  +0x0c                     AI* (the race manager, alloc "AI", 0xd0 bytes)
    +0x08                   AI frame count
    +0x0c                   race ticks (frames since the start)
    +0x28 + 4i              Rider* of rider i
    +0x74                   position mode: 0 none, 1 by distance to the finish (races), 2 by score (freestyle)
    +0x78 / +0x7c / +0x80   rider / player / CPU count
    +0xa0                   char* state name: GameInit, Freeride, PreRace, Countdown, Race, EndRace, Shutdown
Rider (cRider; the virtual base inside Player / ComputerActorRider)
  +0x0ec  race position, 0-based (recomputed every 6th frame)
  +0x110  position (vec4, cm; the world is Z up)
  +0x1b0  forward axis (the world matrix's y row, +0x1a0 is the matrix)
  +0x1e0  velocity (cm/s)
  +0x364  one-hot character bit: ids 0..9 (Moby, Kaori, Allegra, Mac, Zoe, Griff,
          Elise, Nate, Psymon, Viggo) -> 1, 4, 0x20, 2, 8, 0x100, 0x200, 0x80, 0x10, 0x40
  +0x470  finish timer (-1 while racing, >= 0 after the line); +0x480 force-finished
  +0x4d0  distance left to the finish along the race path (cm)
  +0x86c  slot, +0x870 view (0 = P1, -1 CPU), +0x874 human, +0x878 scripted actor
  +0x880  load step (7 = loaded: only then is the position valid)
```

The course: `cBENewRaceInterface_newRace` (0x535bc8) +0x40 is the course
index into the course records at 0x43d950 (17 × 100 bytes: name at +4,
code at +0x34): `BRA2` "Metro-City", `CRA3` "Ruthless Ridge", `ASS1` "R&B",
`ABC1` "Happiness", `ABA1` "Crow's Nest", ...

Checked against the game's HUD: in the reference race (`BRA2`, Moby, the
scripted input) at frame 2400 the probe gives Moby rank 6 of 6, 312,747 cm
to go of 348,986 (10.4 %) at 241 cm/s; the HUD shows **6TH/6**, **10%** and
**5 MPH** (241 cm/s = 5.4 mph). Ranks follow the distances (the leader has
the least left). Positions move by velocity/60 per frame.

### The course's shape: the path system

The course's own path data, the one the AI steers by and the race
positions are measured on, is the static path system `gPaths` (`cPathSys`)
at **0x4d33a0**:

```text
cPathSys (0x50)
  +0x00 NumStartpoints   +0x04 tPathStartpoint* (0x28 each: Arg, Type, Pos @+8, Dir @+0x14, InitTrackPath, InitAIPath)
  +0x08 NumAIPaths       +0x0c cAIPath*    (0x40 each)
  +0x10 NumTrackPaths    +0x14 cTrackPath* (0x3c each)
  +0x18 tPathCheckpoint[6] {int TimeBonusSec; float DistanceLeft}
  +0x48 char* Data       +0x4c bool IsFileLoaded
cPath (base of both)
  +0x00 NumEvents  +0x04 tPathEventNode* (0x10: Type, Arg, ParamStart, ParamEnd)
  +0x08 NumNodes   +0x0c Start (vec3)   +0x18 tPathNode* (0x10: unit Dir vec3, Len)
  +0x1c MinBound   +0x28 MaxBound       +0x34 vptr
cTrackPath +0x38 BaseDistanceLeft (distance to the finish at the path's start)
cAIPath    +0x38 PathAttributes, +0x3c IsResetPath
```

A path is a polyline: from `Start`, each node goes `Len` cm along `Dir`.
**Track paths** are the race line: a chain of paths (about 1 km each) plus
the lead-in above the start gate; their `BaseDistanceLeft` matches the
riders' `distToFinish` (`Rider+0x4d0`) exactly at their starts. Event type 1
is the finish line (`cTrackPath_getFinishLineParam`; `ParamStart` is the
distance along that path); 11 and 18/20 are other markers and forks. **AI
paths** are the CPU racing lines (with the alternative routes) and, for most
of them, *reset* paths (`IsResetPath`, where a wiped-out rider is put back).
The path file comes with the world chunk (resource type 14 "BxStream
AIPATH"; `cAI_swaploadInjectedPathFile`), so `IsFileLoaded` and the pointers
change when the course changes: the map re-reads the paths only when that
signature changes.

Every event type has them (probe runs of 1,500 frames, `INPUT=none`):

| Event | Track paths | Race line | AI paths (reset) | Notes |
| --- | --- | --- | --- | --- |
| `BRA2` Metro City (race) | 8 (358 nodes) | 3,490 m (start at 348,986 cm to go) | 74 (54) | |
| `CRA3` Ruthless Ridge (race) | 8 (387) | 3,381 m | 91 (74) | |
| `ABC1` Happiness (backcountry) | 6 (340) | 3,140 m | 64 (49) | |
| `ASS1` R&B (slopestyle) | 5 (282) | | 95 (81) | position mode 2 (score); 2 checkpoints |
| `ABA1` Crow's Nest (big air) | 3 (82) | 457 m | 16 (16) | |

Reading the riders takes a few microseconds; reading every path (a few
thousand floats) about 0.1 ms, done once per path file.

So the preferred source (a) is there for every event tried. The fallbacks
are kept anyway: (c) trajectory outlines (`trail.rs`, below) for anything
without a path file (free ride on a peak, plugin worlds), and (b) the
terrain patches were not needed.

### Trajectory outlines (fallback)

When there are no paths, the riders' positions are recorded as polylines (a
point every 4 m; a jump of more than 60 m breaks the line; ground already
covered, on a 10 m grid, is not recorded twice) and saved per course code in
app storage (`files/maps/<CODE>.trail`, text), so later runs show the whole
map. They are user data derived from the game and are never committed.

### The probe

```sh
RUSTDROID_RACEMAP=60 RUSTDROID_RACEMAP_DUMP=racemap.txt ssx3-headless-android 3600
```

prints the paths once and the riders every 60 frames:

```text
[racemap] f2400 Race ai frame 2205 ticks 2025 mode 1 course Some("BRA2") (123 us)
[racemap]   #0 Moby    P rank 6 fin 0 dist  312747 pos ( -220579   100305 -481671) hdg  -68.8 speed   241
[racemap]   #1 Psymon    rank 1 fin 0 dist  275647 pos ( -210942    78493 -489510) hdg  -57.3 speed  3327
```

The reference race with the probe on leaves the reference RAM:
`7dcd94807ff07c8bb8cf6146dc73daa0b71f878aeaf5f0665f5b509d6ab87a65`.

## 2. The map

### Where it shows

The companion screen (the Thor's bottom screen, or any presentation
display) shows the map **during events** and the touch pad in the menus
(`RUSTDROID_COMPANION=map`, the default; `pad` keeps the pad). On the map,
**PAD** switches to the pad for good; on the pad, a **MAP** chip (under the
pause button) switches back. The physical controls work either way (the map
takes no pad input), and the map has its own pause button. With no race
the map screen says so ("NO RACE"); a course without paths shows
"MAPPING THE COURSE" until trajectories come in.

### Layout

Landscape (1240x1080, the Thor): the map on the left, a 360-unit panel on
the right with the course name and phase, the **standings** (place,
the rider's face (M8; a colour chip with initials before), name, gap to the leader in metres, or
FIN), the player's **place and speed**, a **progress strip** (every rider
on the race from start to the chequered flag, with the distance to go),
and four buttons: **VIEW** (course / follow), **STYLE** (smooth / pixel),
**PAD**, pause. Portrait screens put the panel below the map. Rows slide
when places change.

### Views

- **Course**: the whole course fitted to the map area, turned so that the
  run goes down the screen (within 35 degrees of straight down) or left to
  right (level to 55 degrees down, never uphill), whichever shows it
  larger; top to bottom wins ties. A green band marks the start gate, a
  chequered band the finish line.
- **Follow**: about 200 m ahead of the player (since M8: 150-340 m,
  with speed), **course-up**: the race line
  ahead of the player points up the screen (the direction from 30 m behind
  to 80 m ahead along the nearest line), smoothed over 0.35 s; the
  player's arrow shows where they actually face. Heading-up was tried first
  and reads badly: a rider turned across the slope (a trick, a wipeout)
  spins the whole map. Riders off the view are pinned to its edge as small
  dots (kept clear of the inset). An inset shows the whole course with
  every rider.

### Styles

- **Smooth** (MK8-like): the track is drawn with the overlay's SDF quads as
  capsules (a rounded box per segment, corner radius = half width), layer
  by layer so the joints merge: a dark-blue halo, a near-black border, a
  shaded underside and the snow lifted a few pixels off it. CPU racing
  lines away from the race line (shortcuts, alternative streets) are drawn
  thinner and muted. Riders are discs in their character's colour with the
  place number; the leader gets a gold rim, the player a white ring, a
  bigger disc and a heading arrow. Text uses the 5x7 pixel font. Since
  M8 (`docs/m8-map-polish.md`) the markers show the riders' faces (read
  from the disc) with a place tag, text uses a smooth distance-field font,
  side routes are thinned out and the follow view zooms with speed.
- **Pixel** (DS-like): the same drawing on a CPU canvas a fifth of the
  screen (248x216 for 1240x1080), hard edges, whole-pixel lines, text at
  whole multiples of the font, a dithered backdrop and a limited palette;
  the presenter uploads it to a texture and scales it up with
  nearest-neighbour filtering. The panel adapts (place digits, short
  names, gaps without units, FULL/ZOOM).

One drawing routine (`map/draw.rs`) serves both through the `Canvas`
trait (`map/canvas.rs`): `QuadCanvas` pushes `Quad`s, `PixelCanvas`
rasterises.

### Motion

The map reads the race at `RUSTDROID_MAP_FPS` (30) and redraws then.
Markers ease towards the latest position (time constant 50 ms) so uneven
sampling never shows; a jump of more than 30 m (a reset) is not animated.

### Settings

| Key | Values (default first) | |
| --- | --- | --- |
| `RUSTDROID_COMPANION` | `map`, `pad`, `map-only`, `off` | What the second screen shows: map in races and pad in menus, always the pad, the map only (no touch controls; blank in menus), or a black screen. |
| `RUSTDROID_MAP_VIEW` | `course`, `follow` | The first view. |
| `RUSTDROID_MAP_STYLE` | `outline`, `pixel` | The first style. |
| `RUSTDROID_MAP_FPS` | `30` (5-60) | Map reads and redraws per second. |

The settings screen has the first three ("Race map").

### The design loop

```sh
sh run_host.sh LABEL     # headless race with RUSTDROID_RACEMAP=60 and a dump
cargo run --release -p ssx3-rustdroid --example map_preview -- racemap.txt out/ 1240 1080 [frames...]
```

writes `map-<frame>-<view>-<style>.png` (the Smooth style through a CPU
port of the overlay shader, blended in sRGB).

## 3. Testing

### Emulator (overlay display)

`settings put global overlay_display_devices 1240x1080/369` gives the AVD a
1240x1080 `FLAG_PRESENTATION` display (logical id 2, or 3 after re-adding;
screenshot it with `screencap -d <SurfaceFlinger virtual display id>` from
`dumpsys SurfaceFlinger --displays`, tap it with `input -d <logical id>`).
`SSX3_EVENT=BRA2`/`CRA3`, `SSX3_RIDER=moby` and the reference input in
`settings.cfg` boot straight into a race; the companion switched to the map
at the countdown, the VIEW, STYLE, PAD and pause buttons and the pad's MAP
chip all worked, and the second course (Ruthless Ridge) drew correctly.
The emulator presents the second surface slowly (about 7 ms per present
through gfxstream) and runs the game at 10-15 fps, so it is only good for
looks.

### AYN Thor (bottom screen, display 4, 1240x1080 landscape surface)

Metro City with the reference input, `RUSTDROID_STATS=1`, about 100 s per
run (2026-11-24, stock Adreno driver):

| Run | fps | frame p95 | over 20 ms | game p95 |
| --- | --- | --- | --- | --- |
| Race map (Smooth, then Pixel) | 60.0 | 18.0-18.7 ms | 0-1 per 5 s | 8.5-9.7 ms |
| `RUSTDROID_COMPANION=pad` | 60.0 | 18.0-18.8 ms | 0-1 per 5 s | 6.4-8.4 ms |

Per map frame (30 per second, on the engine thread): reading the race
0.02 ms, drawing 0.10 ms (Smooth: about 1,000 quads) or 0.5-0.8 ms (Pixel:
the CPU raster), presenting 0.55-0.85 ms (Mailbox). That is about 2-4 % of
the engine thread at 30 Hz; the game holds 60 fps either way. (The game-time
spread between the two runs is the race diverging, not the map: the map's
time is outside `game_ms`.)

The headless reference race with the probe reading every frame's worth of
data keeps the reference RAM (`7dcd9480...6ab87a65`): the map never writes
guest memory.

## 4. Limitations and next steps

- Markers are coloured discs with the place (or initial); character
  portraits (the game's own HUD icons) would read better, as in Mario Kart.
- The Smooth style's text is the 5x7 pixel font; a proper UI font (an SDF
  atlas) would look more polished.
- Metro City's start is a web of CPU racing lines through the streets; they
  are drawn thin and muted, but the follow view is busy there. A length or
  usage filter could drop the minor ones.
- The follow view's zoom is fixed (about 200 m ahead); it could zoom out
  with speed or in the air.
- Present on a helper thread if a device presents the second surface
  slowly (the emulator does); on the Thor it is under 1 ms.
- Trajectory outlines (`files/maps/<CODE>.trail`) are only used when a
  course has no path file; every event tried has one, so they are untested
  on a real course.
- Player 2 (split screen) is not marked separately.
