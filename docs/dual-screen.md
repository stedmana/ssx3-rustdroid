# AYN Thor: using the second screen (design note)

_Status: design only (no code yet). Written for M2 (2026-11-23); implementation belongs to M3/M4._

The AYN Thor has two touch screens:

| Screen | Panel | Role here |
| --- | --- | --- |
| Top (the default display) | about 6", 1920×1080, up to 120 Hz | the game, exactly as on any phone |
| Bottom (secondary display) | about 3.9", 1240×1080, touch | touch controls (M3), a course map, settings and diagnostics |

The game keeps working the same way on single-screen devices; the bottom
screen is an extra surface whenever Android reports a second display.

## Finding and owning the display

`DisplayManager.getDisplays(DisplayManager.DISPLAY_CATEGORY_PRESENTATION)`
lists the bottom panel (on the Thor it is a built-in presentation display, not
a mirrored one). A `DisplayManager.DisplayListener` follows it being added,
removed or changed (the Thor can turn the bottom screen off).

There are two ways to put a window on it:

1. **`android.app.Presentation`** (recommended). A `Dialog` subclass bound to
   a `Display`, owned by `SsxActivity`. It lives in the same process and
   follows the Activity's lifecycle: shown in `onResume` (or when the display
   appears), dismissed in `onPause`/`onDestroy` (or when the display goes).
   No second Activity, no second task, no extra `android_main`.
2. **A second Activity** started with
   `ActivityOptions.makeBasic().setLaunchDisplayId(id)`. It gets a lifecycle,
   task and back stack of its own (multi-resume, Android 10+), which is more
   than we need, and two Activities' lifecycles would have to be reconciled
   with the one engine. Keep it as the fallback if a Presentation turns out
   not to be allowed on some firmware.

### Input focus: the trap

Gamepad and keyboard events go to the **focused window**, and NativeActivity's
input queue only sees events for its own window. If a tap on the bottom
screen gives the Presentation focus, the controller stops reaching the game.
So the Presentation's window is `FLAG_NOT_FOCUSABLE` (touches are still
delivered to it; only key focus stays with the game) and also
`FLAG_NOT_TOUCH_MODAL`. To verify on the device: hold a direction on the pad
while tapping the bottom screen; the game must not see the release.

## Touch on the bottom screen

Touch events for the Presentation never enter NativeActivity's queue, so they
come from Kotlin: an `OnTouchListener` on the Presentation's view forwards
`(action, pointer id, x, y)` over JNI to Rust, into the same
`input::touch::TouchPad` the on-screen pad uses on single-screen phones (M3),
with the bottom surface's size as the coordinate space. The resulting
`PadState` is merged into pad 1 by `input::Controls::set_touch`, so the
game sees one pad whatever the source.

## Rendering on the bottom screen

The Presentation contains a `SurfaceView`. Its `SurfaceHolder.Callback`
hands the `Surface` to Rust (`ANativeWindow_fromSurface` over JNI), which
offers it in a **second `WindowSlot`** (`src/window.rs`): the same handoff as
the main window, so `surfaceDestroyed` blocks until the engine thread has
dropped its `wgpu::Surface`.

- **Same device.** The second `wgpu::Surface` is made on the engine's own
  instance and device (`ssx3_ps2::gpu::context()`), as the main presenter is.
  The bottom screen can then show GPU data without copies (e.g. a map drawn
  from the game's state, or a second camera later).
- **Pacing.** The main loop is paced by FIFO presentation on the top
  display. The bottom surface must never block it: present it with
  `Mailbox` (or `Immediate`) where supported, and only when its content
  changed (touch feedback, a few times a second for a map). If a driver only
  offers FIFO there, present it from a small helper thread (wgpu's `Device`
  and `Queue` are `Send + Sync`) with the latest content.
- **What draws it.** Two options, to be decided in M3:
  - wgpu in Rust (one code path for the single-screen overlay and the bottom
    screen; a little immediate-mode UI over textured quads);
  - plain Android Views/Canvas in the Presentation (fastest to build for
    settings screens; the touch pad would then be drawn twice, once per
    path).
  The likely split: the touch pad and map in Rust/wgpu, the settings screens
  as Views.

## What goes there

1. **Touch controls** (M3): the virtual pad, full size, never covering the
   game.
2. **Course map**: the rider's and the opponents' positions on the peak,
   read from game state each frame (needs addresses from the decomp).
3. **Settings and diagnostics** (M4): the `settings.cfg` options as toggles,
   FPS and frame-time graph (`Engine::timing_report`), the audio state.
4. When the bottom screen is off or absent, (1) falls back to the overlay on
   the main screen and (2)–(3) to a pause menu.

## Lifecycle summary

| Event | Top (SsxActivity) | Bottom (Presentation) |
| --- | --- | --- |
| Game starts | `InitWindow` → main presenter | display found → `Presentation.show()` → `surfaceCreated` → second slot offered |
| Home / Back | `TerminateWindow` → main surface dropped, engine paused | `onPause` → `dismiss()` → `surfaceDestroyed` → second surface dropped (blocking) |
| Return | `InitWindow` | shown again |
| Bottom screen turned off | unchanged | `onDisplayRemoved` → `dismiss()`; touch falls back to the main-screen overlay |
| Game ends | process exits | goes with it |

## Open questions to check on the device

- Does the Thor's firmware report the bottom panel as a presentation display
  (`DISPLAY_CATEGORY_PRESENTATION`) in every mode, and what refresh rates and
  present modes does its Vulkan surface offer?
- Does AYN's own dual-screen launcher/overlay ("dual-screen mode" settings)
  reserve the bottom screen when an app does not use it, and does a
  Presentation override that?
- Per-display focus: confirm `FLAG_NOT_FOCUSABLE` is enough with the Thor's
  window manager settings.
