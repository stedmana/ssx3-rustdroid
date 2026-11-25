# The app's UI

Two parts, both plain Android Views (no AndroidX), sharing one small toolkit
([`Ui.kt`](../android/app/src/main/java/io/github/stedmana/ssx3rustdroid/Ui.kt)):
a **setup flow** that only shows until a disc is ready, and the **in-game
menu**, a side panel over the game. The design started as artboards
([`ui-rework/artboards.html`](ui-rework/artboards.html)); `ui-rework/before/` is
the old launcher and settings screens, `ui-rework/after/` the new setup screen.

## Setup flow (`LauncherActivity`)

```
first launch:  Welcome → Choose disc → Checking → Verified (waits for Start) → game
later:         app icon → game (the launcher starts it and finishes)
```

- The launcher is still the `MAIN` activity, so `--ez play true`, the scripts
  and existing shortcuts keep working. If a disc is available (picked and
  verified, a copy in app storage, or a development copy) it starts the game
  and finishes; the setup screen is shown only when there is no usable disc
  (never set up, or the grant was lost) or when the panel asks for it.
- **Verified** never starts by itself: it waits for **Start**, with the one
  choice left (play from the file, or copy into the app) as radio cards.
- A GPU driver that crashed the game's start, or failed in it, is explained in
  a dialog before the game starts (`DriverStore.checkCrash`/`takeNotice`), with
  a button that opens the menu on the GPU driver page.
- `LauncherActivity.EXTRA_ACTION` (`restart`, `setup`, `import_saves`) is how
  the panel hands over: the launcher waits for the `:game` process to end,
  then does the thing (and starts the game again).

## In-game menu (`SidePanel`, `PanelPages`)

- **Opening.** A swipe in from the left edge or a tap on the thin handle
  (`EdgeHandle`, a window of its own that also excludes itself from the
  system back gesture), **Back**, or the controller's **Guide** button.
- **A window of its own.** The game is a `NativeActivity` whose Rust input
  loop owns the touch and key queue, so the panel is a `Dialog` (and the
  handle a small `TYPE_APPLICATION_PANEL` window): they get their own input
  and focus, and the game's controls are released while the panel has focus.
- **Paused while open.** `NativeBridge.setPaused` (`bridge::paused` in Rust)
  stops the engine thread running and showing the game, as in the background:
  measured on the emulator at ~160% CPU playing, ~0.5% with the panel open.
  Audio stops with it.
- **Pages** (one level under home; the header arrow, Back and the pad's B go
  up one level, Start or *Back to game* close): Graphics and display
  (Display / Modern graphics tabs), Game, Controls and screens, GPU driver,
  Texture packs, Saves, Disc, About and credits. Settings are the same keys as
  before ([`SettingsSchema.kt`](../android/app/src/main/java/io/github/stedmana/ssx3rustdroid/SettingsSchema.kt),
  [settings.md](settings.md)); a choice of up to three short options is a
  segmented control, an On/Off pair a switch, anything longer a dropdown.
- **GPU driver.** Drivers are cards you pick; downloads and *Import from
  file…* are on the same page. The Mesa options (`RUSTDROID_VK_DRIVER_ENV`) are
  under *Advanced*, only shown while a custom driver is selected, with
  one-tap presets. There is no path to type.
- **Applying changes.** The engine boots once per process, so settings, the
  driver and texture packs apply at the next start. The panel remembers what
  the running game started with and shows **Restart game** whenever something
  differs (`SidePanel.pendingRestart`); it ends the `:game` process and starts
  it again (the launcher waits for the old process to go).
- **Controller and keyboard.** Every pressable thing is focusable with a focus
  ring: d-pad moves, A selects, B goes up a level, Start closes.
- **Credits.** *About and credits* thanks Anders Fischer-Nielsen (ssx3-decomp)
  first and in the most space, then the other projects this one stands on; the
  same text is in the README.
