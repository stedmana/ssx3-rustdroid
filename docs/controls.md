# Controls

_M3, 2026-11-24._ How Android input becomes the PS2's pad 1, and the touch
controls. Code: `crates/ssx3-rustdroid/src/input/` (mapping, merge, touch
hit-testing), `onscreen.rs` (visibility, pause), `ui.rs` + `overlay.rs`
(drawing), `companion.rs` + `CompanionScreen.kt` (second screen).

## Where input comes from

```
gamepad / keyboard ──key + joystick events──▶ session pump (Controls) ──Msg::Pad──┐
touchscreen (main) ──pointers down──────────▶ session pump ──────────Msg::Touch──┤
touchscreen (2nd screen) ──Kotlin Presentation ──JNI──▶ companion queue ─────────┤
                                                                                 ▼
                                engine thread: OnScreen (two TouchPads) + input::merge
                                       ▼
                                PressLatch ─▶ Engine::set_pad / set_sticks (pad 1)
```

- **Physical** sources (key events and joystick motion) are read by the
  session pump (`android_main`'s thread) from NativeActivity's input queue.
  Each joystick device keeps its own axes; buttons are ORed.
- **Touch** pointers are sent to the engine thread as *the set of pointers
  down after each event*; it owns the layouts (it knows the surface sizes)
  and hit-tests there.
- **Merge** (`input::merge`): all buttons ORed; each stick from the physical
  pad if it is deflected there, else from the touch pads.
- **PressLatch**: a press shorter than a VSync (a tap, `adb shell input
  keyevent`) is held for 4 VSyncs so the game sees it.

## Physical mapping

Buttons map by **position** (Android's `BUTTON_A` is the bottom face button on
every standard pad, whatever its label):

| Android | PS2 |
| --- | --- |
| `KEYCODE_BUTTON_A` (bottom) | ✕ |
| `KEYCODE_BUTTON_B` (right) | ○ |
| `KEYCODE_BUTTON_X` (left) | □ |
| `KEYCODE_BUTTON_Y` (top) | △ |
| `KEYCODE_BUTTON_L1` / `R1` | L1 / R1 |
| `KEYCODE_BUTTON_L2` / `R2` (digital triggers) | L2 / R2 |
| `AXIS_LTRIGGER` / `AXIS_RTRIGGER`, or `AXIS_BRAKE` / `AXIS_GAS` | L2 / R2: pressed above 0.50, released below 0.35 (hysteresis) |
| `KEYCODE_BUTTON_THUMBL` / `THUMBR` | L3 / R3 |
| `KEYCODE_BUTTON_START` / `SELECT` | Start / Select |
| `KEYCODE_DPAD_*`, or `AXIS_HAT_X` / `AXIS_HAT_Y` (±0.5) | d-pad (`DPAD_CENTER` = ✕) |
| `AXIS_X` / `AXIS_Y` | left stick |
| `AXIS_Z` / `AXIS_RZ` (or `AXIS_RX` / `AXIS_RY` when Z/RZ rest) | right stick |

Sticks: −1..1 → 0x00..0xFF with 0x80 centre, a 0.10 dead zone; Android's Y
axes are already down-positive like the PS2's.

Keyboard (the desktop bindings): arrows = d-pad, X/S/Z/A = ✕/○/□/△, Q/W =
L1/R1, 1/2 = L2/R2, Enter = Start, Right Shift = Select.

**Not used** (left to Android): `KEYCODE_BACK` (sends the game to the
background, paused), `KEYCODE_HOME`, `KEYCODE_BUTTON_MODE`, volume keys and
everything else unmapped. Mapped keys are consumed, so `BUTTON_B` does not
also act as Back.

### AYN Thor

The built-in controls are one input device, **"Odin Controller"**
(`/dev/input/event9`, USB `2020:0111`, sources `KEYBOARD | GAMEPAD | JOYSTICK`,
key layout `/system/usr/keylayout/Vendor_2020_Product_0111.kl`). What it
reports and where that lands:

| Thor control | Linux event | Android | PS2 |
| --- | --- | --- | --- |
| Left stick | `ABS_X`/`ABS_Y` (±32767, flat 15) | `AXIS_X`/`AXIS_Y` | left stick |
| Right stick | `ABS_Z`/`ABS_RZ` (±32767) | `AXIS_Z`/`AXIS_RZ` | right stick |
| L2 / R2 (analog) | `ABS_BRAKE` / `ABS_GAS` (0..32767) | `AXIS_BRAKE` / `AXIS_GAS` | L2 / R2 (threshold with hysteresis) |
| L2 / R2 (digital) | `BTN_TL2` / `BTN_TR2` | `BUTTON_L2` / `BUTTON_R2` | L2 / R2 |
| D-pad | `BTN_DPAD_*` (and `ABS_HAT0X/Y`) | `DPAD_*` / `AXIS_HAT_X/Y` | d-pad |
| Face buttons | `BTN_SOUTH`/`EAST`/`NORTH`(0x133)/`WEST`(0x134) | `BUTTON_A`/`B`/`X`/`Y` | ✕ / ○ / □ / △ by Android's convention (A bottom, B right, X left, Y top) |
| L1 / R1 | `BTN_TL` / `BTN_TR` | `BUTTON_L1` / `BUTTON_R1` | L1 / R1 |
| Stick clicks | `BTN_THUMBL` / `BTN_THUMBR` | `BUTTON_THUMBL/R` | L3 / R3 |
| Select / Start | `BTN_SELECT` / `BTN_START` | `BUTTON_SELECT/START` | Select / Start |
| Home, Back, recents, `BTN_MODE`, volume | | left to Android | — |

The key layout also lists `BUTTON_C`/`BUTTON_Z` (0x132/0x135); the Thor
doesn't send them. The kernel's `BTN_NORTH` (0x133) is mapped to Android's
`BUTTON_X`, which is the usual (if confusing) Linux arrangement: AYN's
firmware sends it for the left face button, so positions come out right. If
the system's "swap A/B" (Nintendo layout) option is on, ✕ and ○ swap too.
Verified from the device's descriptors (`getevent -lp`, `dumpsys input`);
the per-button positions still need a hands-on check.

## Touch controls

The virtual pad is drawn in Rust, on the same present pass as the game: a
list of quads (`ui.rs`) drawn by one instanced draw whose fragment shader
(`overlay.rs`) evaluates a signed distance function per quad (rounded boxes
and rings, ✕, △, and a 5×7 pixel font for labels), antialiased to the
pixel. No textures, no Android views, nothing between the game's surface and
the display.

### Layouts (`input/touch.rs`)

- **Overlay** (main screen, landscape): L2/L1 top left, R2/R1 top right,
  the left stick bottom left (a `DPAD`/`STICK` chip above it switches it to
  an 8-way d-pad and back), ✕○□△ bottom right, Select/Start bottom centre,
  pause top centre. Sized from the screen's short side (1080 units).
- **Companion** (a screen of its own): the same controls, larger and
  opaque, with the stick *and* the d-pad and L3/R3. A tall design
  (1080×1240) and a wide one (1240×1080, DualShock-like) are chosen by the
  surface's aspect.

### Behaviour

- A pointer belongs to what it first touched until it lifts: the stick
  follows the thumb anywhere (full deflection at 0.75 of the radius,
  clamped to the circle), the d-pad reads the direction from its centre (8
  sectors of 45°, dead centre 25%).
- A pointer that went down on a button **slides**: it presses whichever
  button it is over (rolling from ✕ to ○ works).
- Every control accepts touches a little outside its outline (×1.2; ×1.5
  for the stick and d-pad); where they overlap the nearest wins.
- Multi-touch: every pointer does its own thing; buttons are ORed.
- **Auto-hide** (`RUSTDROID_TOUCH=auto`): the overlay shows at start, hides
  as soon as a gamepad or keyboard changes the pad (what it held is let go),
  and comes back with a touch. That touch only reveals it: it presses
  nothing until it lifts. While a companion screen has the pad, the overlay
  stays off.
- **Race map** (companion screen, M7): during events the companion shows
  the live race map instead of the pad (`RUSTDROID_COMPANION=map`, the
  default); its **PAD** button brings the pad back, the pad's **MAP** chip
  (under the pause button) the map. The map takes no pad input; the
  physical controls work either way. See [m7-live-map.md](m7-live-map.md).
- **Pause** (the ‖ button, on either pad): pauses the engine (no game time,
  sound silent); the last image stays, dimmed, with "PAUSED" over it; the
  same button resumes. It is the place the settings menu will hang from.

### FPS readout

`RUSTDROID_FPS` (the settings screen's **Show FPS**; default off) shows a
small panel with the main screen's frame rate, made by the same quads and
5×7 font as the controls (`fps.rs`, drawn from `onscreen.rs`):

```
FPS     60.0      images per second over the last 0.5 s
1% LOW  57.9      the slowest 1 % of the last 10 s's frames, averaged
MS      16.7      the mean frame time over the last 0.5 s
▁▁▁▁█▁▁▁▁▁▁▁      the last 10 s: the longest frame per 0.2 s
```

- **Measured** from present to present on the top screen (the engine
  loop's `PresentClock`, which also feeds `RUSTDROID_STATS`), not from game
  ticks, so it works the same at 60 and 120 Hz. A pause is not a slow frame.
- **1% low** = the mean frame time of the slowest `ceil(n / 100)` frames of
  the last 10 s, as fps (CapFrameX's and Afterburner's "1% low average"):
  the 6 slowest frames at 60 fps, the 12 slowest at 120.
- **Updates** every 0.5 s. The graph's columns are scaled to three times
  the median frame time (a faint line at the median): green up to 1.5×,
  amber to 2.5×, red above.
- **Where**: `top-left`, `top-right`, `bottom-left`, `bottom-right`: 24
  pixels in from that corner of the main screen (8 font pixels); while the
  touch overlay shows, it slides along the edge until it is clear of every
  control (×1.2 of its outline, which also covers the stick's knob), e.g.
  between L2 and the pause button. `companion`: on the second screen,
  bottom right below the pad's controls, or in the race map's side panel
  above its buttons (the portrait map: between the standings and the
  buttons, smaller); without a second screen it goes top right.
- **Cost**: on the AYN Thor, 2–3.5 µs a frame on the engine thread
  (recording the frame, the rebuild every 0.5 s, placing the 74 quads; the
  app logs it every 30 s: `fps readout: … us per frame`, tag `ssx3`), about
  0.02 % of a 60 Hz frame. The BRA2 race with `RUSTDROID_STATS=1` ran the
  same with and without it (59.9 fps, p50 16.65 / 16.66 ms, p99 19.8 /
  19.7 ms over 10–60 s). On the host (release build) it is about 0.2 µs a
  frame, the rebuild at most about 30 µs.

### Settings (`settings.cfg` in the save folder)

| Key | Default | |
| --- | --- | --- |
| `RUSTDROID_TOUCH` (or `TOUCH_CONTROLS`) | `auto` | `auto`, `on` (always shown), `off` |
| `RUSTDROID_TOUCH_OPACITY` (percent; or `TOUCH_OPACITY` 0.1–1) | `50` | 10–100 |
| `RUSTDROID_TOUCH_SCALE` (percent; or `TOUCH_SCALE` 0.5–2) | `100` | 50–200 (the companion pad only shrinks) |
| `RUSTDROID_DUAL_SCREEN` (or `DUAL_SCREEN`) | `auto` | `off`: never use a second screen for the pad or map |
| `RUSTDROID_FPS` | `off` | `top-left`, `top-right`, `bottom-left`, `bottom-right`, `companion` (the FPS readout) |
| `PERF_LOG` | `10` | seconds between pacing lines in logcat, `0` off |

Push one with:

```sh
printf 'RUSTDROID_TOUCH_OPACITY=60\nPERF_LOG=5\n' > settings.cfg
adb push settings.cfg /data/local/tmp/ && adb shell run-as io.github.stedmana.ssx3rustdroid \
    cp /data/local/tmp/settings.cfg files/settings.cfg
```

## Tests

`cargo test -p ssx3-rustdroid` (host): the key and axis mapping (positions,
hysteresis, Z/RZ vs RX/RY, BRAKE/GAS, hat diagonals), two joysticks, the
merge rule, layouts fitting their surfaces without overlapping, face
buttons by position, press/release/slide, multi-touch, stick deflection and
clamping, the 8-way d-pad, the pause button firing once per touch, the
stick/d-pad toggle, ignored (revealing) pointers, auto-hide, the companion
taking the pad, glyph bits. The FPS readout (`fps.rs`): steady 60 and
120 Hz, the 1% low's definition (slowest hundredth, rounding up, under 100
frames), hitches leaving the 10 s window, the 0.5 s cadence, the readout
inside its box, every corner of the main screen clear of the overlay at
1920×1080, 2400×1080 and 1280×720 for every touch size and both left
controls, the companion pad (both designs), and the race map (both
orientations, both views, both styles: nothing drawn under it).
