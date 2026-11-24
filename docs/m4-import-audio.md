# M4: disc import, audio, settings, display rate, saves

_Recorded 2026-11-24, ssx3-decomp `869b2ad`, on the emulator (`ssx3_test`,
x86_64, API 35, gfxstream Vulkan). No upstream change was needed
(`patches/` is not used)._

## Disc import

```
Launcher                                   :game process
--------                                   -------------
"Choose disc image…"                       SsxActivity.onCreate, before super.onCreate:
  ACTION_OPEN_DOCUMENT (*/*)                 openFileDescriptor(uri, "r").detachFd()
  takePersistableUriPermission               NativeBridge.setDiscFd(fd)  ──► bridge.rs: SharedImage::from_fd
  NativeBridge.validateDisc(pfd.fd)                                          (fstat size, pread, "CD001")
    (background thread, Rust iso9660.rs)   engine thread, before Engine::boot:
  disc prefs: uri, mode, seekable            bridge::take_disc() ──► iso_source::install
Play ──► Intent extra disc_uri               ssx3_core::iso::set_opener(|| ImageReader(Arc<File>))
```

- **Check** (`crates/ssx3-rustdroid/src/iso9660.rs`, host-tested): size (at
  least the system area; not shorter than the PVD's volume size → "incomplete"),
  ISO 9660 primary volume descriptor at sector 16 (a raw 2352-byte BIN is
  named as such), `SYSTEM.CNF`'s `BOOT2` executable, `SLUS_207.72` found
  through the directory records and its SHA-256 compared with
  `1b49d05c…7af7bc` (own SHA-256, `sha256.rs`, no new crate). Other regions get
  "This disc boots SLES_… (Europe (PAL)). Only SSX 3 for the USA (SLUS-20772)
  is supported"; a different `SLUS_207.72` gets "bad dump or modified disc".
  On the emulator the check of the real image takes 44 ms (it reads the PVD,
  two directories and the 4 MB executable).
- **Play in place** (default when the descriptor is seekable): the game reads
  the picked document through `pread` on one shared `Arc<File>`
  (`iso_source.rs`); the engine's opener is called for every open and each
  call gets a new reader over the same file. `/proc/<pid>/fd` of the game
  shows only `/storage/emulated/0/Download/SSX 3 (USA).iso` open (no copy
  is used). A descriptor that is not seekable, or not an ISO, is refused and
  closed; the game then looks for an image file as before.
- **Copy into app storage**: `DiscCopier` (`DiscImport.kt`) copies to
  `files/SSX 3 (USA).iso.partial` with a 4 MB buffer, progress every 200 ms,
  a free-space check (image + 256 MB), cancel, `fsync`, the same check on the
  copy, then the rename. `CopyService` (foreground, `dataSync`) keeps the
  process alive with a progress notification and a Cancel action. A
  `.partial` left by a killed copy is removed at the next launch.
  Non-seekable providers (`validateDisc` → `code=not_seekable`) can only be
  copied; the copy is checked before it is used.
- **Grants**: at every launcher resume `Disc.usable` checks the persisted
  grant *and* that the document still opens; otherwise the launcher says
  access was lost and falls back to a copy or the development paths.
  (Moving the file inside shared storage keeps the MediaStore document, so
  the grant survives that.)
- The adb-pushed image (`files/SSX 3 (USA).iso`, `scripts/push-iso.sh`) and
  `/data/local/tmp/ssx3/*.iso` still work. No storage permission is
  requested.

## Audio (`audio.rs`)

`EngineConfig::audio = Audio::Pull` (`SSX3_AUDIO` still overrides). An
`ssx3-audio` supervisor thread owns an `ndk::audio` stream: output, i16,
stereo, 48 kHz, `LowLatency`, shared, usage `Game`. The data callback calls
`ssx3_iop::audio::pull_into`, zero-fills the rest and
`report_buffered(buffer_size_in_frames)`, so catch-up (on by default) keeps
the ring at the pacer's lead plus what AAudio holds (frontends.md, "Audio").

- Error callback → message to the supervisor (never closes the stream on the
  callback thread); state `Disconnected` is also polled once a second. The
  stream is closed and reopened with a 100 ms → 5 s doubling backoff while
  opening fails.
- Pause/resume of the game → `request_pause` / `request_start` (the
  emulator's AudioFlinger shows the track `P`aused while the game is in the
  background, active after resume).
- Underruns: the buffer grows by one burst (up to capacity) when
  `x_run_count` rises; the silence the callback had to fill is logged at most
  every 10 s.
- Audio focus (`GameHost.kt`): `AUDIOFOCUS_GAIN` with `USAGE_GAME` while the
  game is resumed. `LOSS`/`LOSS_TRANSIENT` → `NativeBridge.setAudioFocus(false)`
  → `Engine::audio_suspend` (the game keeps running silently); `GAIN` →
  `audio_resume`. `CAN_DUCK` is left to the system. Verified with a Clock
  timer ringing over the game (`audio focus change -2` → "sound suspended",
  Stop → "focus back").
- Reopen test hook: `adb shell run-as <pkg> touch cache/ssx3-audio-reopen`
  makes the supervisor treat the stream as disconnected once (verified:
  reopened in 143 ms, track active again). A real disconnect could not be
  produced on the emulator: its streams are legacy AudioTrack-backed, which
  survive an audioserver restart by themselves.

## Settings

`SettingsActivity.kt` (plain Views) writes `settings.cfg`; the format and all
keys are in [settings.md](settings.md). Verified: choosing "120 Hz" writes
`SSX3_TICK_HZ=120`, and the next start logs
`[tick] 120 Hz`, `display 60.0 Hz, game 120 Hz, locked to the display` and
runs 118 VSyncs/s with 59.8 presents/s on the emulator's 60 Hz display.

## Display rate (`GameHost.kt`)

API 30+: `Surface.setFrameRate(SSX3_TICK_HZ, FIXED_SOURCE,
CHANGE_FRAME_RATE_ALWAYS)` (API 31+, two-argument form on 30) on the
NativeActivity surface, plus `preferredDisplayModeId` = the mode with the
current resolution whose refresh rate equals the game rate or a multiple of
it. A `DisplayListener` sends the rate actually in use to
`NativeBridge.setDisplayHz` → `Engine::set_display_hz` (the session's
`getRefreshRate` at `InitWindow` still runs too). The emulator has one 60 Hz
mode, so only the request path is verified; 60/120 switching on a 120 Hz
panel (AYN Thor) is still to check.

## Saves

`SaveTransfer.kt`: the card is `files/ssx3-mc0.ps2` (or `SSX3_MEMCARD`).
Export: `ACTION_CREATE_DOCUMENT` (byte-identical, SHA-256 checked). Import:
`ACTION_OPEN_DOCUMENT`; exactly 8,650,752 bytes (16384 × 528) and either the
`Sony PS2 Memory Card Format ` header or a blank card (first page 0xFF, which
is what a never-saved card is); the current card is copied to
`ssx3-mc0.ps2.bak`, the new one written to `.partial`, synced, renamed.
Refused while the game's process is alive.

## Tests

- Host: `CARGO_TARGET_DIR=F:\dev\build\rustdroid-host-m4 cargo test -p ssx3-rustdroid`
  (26 tests in all; new ones cover ISO 9660 parsing, verdicts, garbage inputs, SHA-256
  vectors, the shared-file source across threads, settings update/round-trip).
  `SSX3_ISO=... cargo test -p ssx3-rustdroid -- --ignored real_disc` checks
  your own image (passes, 0.28 s in a debug build).
- Emulator screenshots in `F:\dev\work\m4\` (not committed):
  `01` launcher with the adb copy, `02` a non-ISO rejected, `04` verified
  in place, `05`/`06` the game from the picked document (title, character
  select), `07` the timer taking the audio focus, `08` in place with a copy,
  `10`/`11` copy progress and done, `12` copy cancelled, `13`–`16` settings,
  `17` 120 Hz, `18`/`19` export, `21`/`22` import rejected/accepted,
  `23` access lost.

## Open issues

- Emulator only; the AYN Thor (another agent's) is untested: 120 Hz mode
  switching, `LowLatency`/MMAP audio, real `Disconnected` events (Bluetooth,
  USB headsets).
- Killing `audioserver` on the emulator left it in a state where everything
  (the GPU pipe too) was ~20× slower until a reboot; unrelated to the app,
  but noted for anyone repeating the test.
- The settings screen has no per-game-running live apply; everything applies
  at the next start (the engine could apply the image options live with
  `setting_changed`, a later step).
- `validateDisc` loads the 70 MB game library into the launcher process
  (once per launcher process); a small separate library would avoid it.
