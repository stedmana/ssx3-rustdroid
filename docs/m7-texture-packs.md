# M7: HD texture packs (PCSX2 and ssx3 formats)

_Started 2026-11-24 on branch `texture-packs`._

Goal: HD texture packs made for the PS2 version of SSX 3 (PCSX2's texture
replacement, for example Bl4ckH4nd's HD pack or the "Xbox buttons" pack)
work in ssx3-rustdroid, next to packs in ssx3-decomp's own format, and the
launcher can import, order, enable and delete packs.

## 1. Pack formats

### PCSX2 (`textures/<SERIAL>/replacements/`)

Read from PCSX2's source (`pcsx2/GS/Renderers/HW/GSTextureReplacements.cpp`,
`GSTextureCache.cpp` `HashCacheKey::Create` / `HashTextureLevel`,
`GSClut.cpp`, `GSLocalMemory.cpp`; master of 2026-11):

- **Where.** `<textures>/SLUS-20772/replacements/**` (searched recursively,
  any subfolders), or a zip `<textures>/SLUS-20772.zip`. File extensions
  `.png` and `.dds` (case-insensitive). The dump goes to
  `<textures>/SLUS-20772/dumps/`.
- **Names** (hex numbers lowercase, *not* zero-padded except the last):

  | Kind | Name |
  | --- | --- |
  | direct colour | `<TEX0Hash>-<bits:08x>.png` |
  | paletted | `<TEX0Hash>-<CLUTHash>-<bits:08x>.png` |
  | with a region | `<TEX0Hash>[-<CLUTHash>]-r<W>x<H>-<bits:08x>.png` |
  | old region form | `<TEX0Hash>[-<CLUTHash>]-r<regionbits:x>-<bits:08x>.png` |
  | dumped mip level | `…-mip<N>.png` (dump only; not loaded as a replacement) |

- **`bits`** (32 bits): `PSM` (bits 0–5), `TW` (6–9), `TH` (10–13), bit 14
  (was `TCC`; ignored when parsing: older packs have it set, Bl4ckH4nd's
  does), `TEXA.TA0` (15–22), `TEXA.AEM` (23), `TEXA.TA1` (24–31). The TEXA
  fields are only set for direct 16/24-bit formats; for CT32 and the
  paletted formats they are 0.
- **`CLUTHash`** (paletted formats only, else absent/0):
  `XXH3_64bits` of the CLUT as PCSX2's `GSClut` reads it: 16 or 256 entries
  of 32 bits (little-endian RGBA, alpha in GS units 0..0x80), in *logical*
  index order (CSM1's swap of entries 8–15/16–23 undone), from `CSA`; a
  16-bit CLUT is expanded with TEXA first.
- **`TEX0Hash`**: `XXH3_64bits` (seed 0, streaming) over the texture as it is
  in GS memory, depending on its size and format:
  - **Block path** (width ≥ block width, height ≥ block height, a format
    whose bits fill the 32-bit word: `PSMCT32`, `PSMT8`, `PSMT4`, `PSMCT16`,
    `PSMZ32`…, no region): the raw 256-byte GS memory **blocks** covering the
    texture, row by row of blocks (block sizes: CT32 8×8, CT16 16×8, T8
    16×16, T4 32×16 texels). A block's bytes depend only on the texels in it
    (the GS's fixed swizzle inside a block), not on TBP/TBW.
  - **Expanded path** (smaller than a block, or `PSMCT24`, `PSMT8H`,
    `PSMT4HL`, `PSMT4HH`, or a region): the texture unswizzled, row by row:
    one byte per texel (the palette index) for paletted formats, 4 bytes
    (RGBA8, TEXA-expanded, GS alpha) for direct ones.
  - **Mipmaps**: with PCSX2's "mipmapping" on (the default, `HWMipmap`),
    a draw that uses mip levels (`TEX1.MXL > 0`, a mip `MMIN`, and the
    draw's LOD reaching above 0) hashes levels `lod.x..MXL` into the same
    hash; other draws hash the base level only. So a mipmapped game
    texture can have two names (base only, and with its chain).
  - **Regions**: `CLAMP` region modes, or a recent upload smaller than
    TW×TH, make PCSX2 hash a sub-rectangle and add `-r<W>x<H>`.
- **Images**: PNG (any size; PCSX2 generates mipmaps), DDS: BC1, BC2, BC3,
  BC7 (`DX10` header, DXGI 71/74/77/98) or uncompressed A8R8G8B8, X8R8G8B8,
  A8B8G8R8, X8B8G8R8, R8G8B8, with their own mip chains.
- **Alpha**: a replacement's alpha is used as is, as GS alpha: 0x80 = 1.0
  (PCSX2 dumps keep the GS's 0..0x80; values above 0x80 are > 1.0, as on
  the GS). ssx3-decomp's own dumps double it instead (0xFF = opaque).

### Bl4ckH4nd's HD pack (the user's example family)

The gbatemp thread of the Xbox-button pack (and Bl4ckH4nd's "My PS2 packs"
thread, <https://gbatemp.net/threads/my-ps2-packs.621422/>) answer
automated requests with HTTP 403. Bl4ckH4nd's SSX 3 HD pack is, however,
redistributed with EA's approval in koenhendriks/SSX3-recomp (the Xbox
recompilation): `hd-textures/` in its v0.2.7 release zip. That copy was
downloaded to `F:\dev\work\texpacks\packs\bl4ckh4nd-hd\` (outside git) for
testing:

- 1640 `.dds` files, all **BC7** (`DX10`, DXGI 98) with full mip chains,
  373 MB; 64×64 to 2048×2048 (mostly 4× the original: 128×128 → 512×512).
- PCSX2 names without regions; formats (bits): T4 128×128 (`5dd4`, 335),
  T4 64×128 / … , T8 (`5993` 64×64, …), CT32 (`5540` 32×32, `6100`…),
  T8H 256×256 (`621b`, 38); bit 14 set in all (an older PCSX2).
- The recomp cannot use the names (the Xbox textures are different data) and
  pairs files with its textures by comparing images; it notes that many files
  keep the PS2's 0..0x80 alpha. The Xbox-button pack has the same
  format (a PCSX2 pack) and could not be downloaded here.

### ssx3-decomp (upstream)

`textures/replace/<name>.png`, `name` = 16 hex digits, an FNV-1a hash of the
decoded texture's source bytes in EE RAM, its TexMan format, TEX0 (without
TBP/CBP) and TEXA (`ssx3-gfx/src/pack.rs`). Alpha doubled. PNG only.

## 2. Approach: PCSX2's names computed in the renderer

The native renderer never has GS memory: it decodes each texture from the
game's TexMan `TexInfo` in EE RAM (`ssx3-gfx/src/tex.rs`). But everything
PCSX2 hashes can be rebuilt exactly from what the decoder has:

- **The blocks.** The game uploads a texture level linearly in its own PSM
  (or, for formats 10/0xc, pre-swizzled as CT32, which the decoder already
  undoes with the GS swizzle model). The bytes of a GS block depend only on
  the texels in it: the swizzle inside a block is fixed per format and
  independent of TBP and TBW. So the hash input is: for each block, row by
  row, place its texels (indices or colours) at their element offsets in the
  block (`Surface::elem` of the first block of a page), and hash the 256
  bytes. A unit test checks this against the swizzle model writing a whole
  texture into VRAM and reading the blocks back.
- **Small and partial-word formats** hash the unswizzled indices or the
  TEXA-expanded RGBA (PCSX2's `Expand16to32`/`Expand24to32`).
- **The CLUT** is the decoder's CLUT in index order (CSM1 undone), 32 bits
  an entry.
- **Mip levels**: TexInfo has the levels (`mip count`, each level after the
  previous, at least 256 bytes; MIPTBP1/2 give their buffer widths), so the
  names with mip levels are computed too: base only, then `b..MXL` for each
  `b`.

So option (a) of the plan works: no conversion step, no mapping file. A
texture is looked up under its ssx3 name, then under its PCSX2 names, in
every enabled folder; a pack folder can hold either format, in any layout.

Cost: only when a texture is first decoded and a PCSX2 pack (or a PCSX2-named
dump) is active: a few XXH3 passes over the texture (≤ 1 MB). Textures are
cached by content as before.

### Engine patch `patches/0020-gfx-pcsx2-texture-packs.patch`

`ssx3-gfx` only (renderer; the game's RAM is unaffected):

- `pcsx2.rs` (new): `Key` (TEX0Hash, CLUTHash, bits), name parsing (all
  six PCSX2 forms; region names counted and skipped; bit 14 cleared),
  `keys()` (hashing as above). Dependencies: `xxhash-rust` (xxh3) and
  `bcdec_rs` (BC1–BC7 decoding), both pure Rust.
- `tex.rs`: `decode` split into `raw` (a level's texels as stored: indices,
  16/24/32-bit) + `clut` + `texel_rgba`; `raw` reads mip levels too.
- `pack.rs`: several folders (`SSX3_TEX_REPLACE=a:b`, first wins),
  searched recursively (skipping `dumps/`); `.dds` (BC1, BC2, BC3, BC7,
  uncompressed RGB(A); their own mip chains, completed by box filtering when
  a file has only the base); PCSX2 files keep their alpha as GS alpha;
  `SSX3_TEX_REPLACE_MAX` (downscale on load); the folder listed first wins
  whichever kind of name (ssx3 or PCSX2) it has a texture under; worker-thread loading
  (`SSX3_TEX_REPLACE_ASYNC`, default on; two threads; the original texture
  shows until the replacement is uploaded); `SSX3_TEX_DUMP_NAMES=pcsx2|both`
  (dumps PCSX2 can load); `SSX3_TEX_LOG=1`.
- `lib.rs`: computes the PCSX2 names when needed, swaps loaded replacements
  in at the start of a frame.

DDS: decoded to RGBA8 when loaded. BC textures are not uploaded as BC:
Adreno and Mali have no BC support in Vulkan (ETC2/ASTC only), and
transcoding at import would need an encoder; RGBA8 with a size cap is
simpler. Memory: a 512×512 replacement with mips is 1.4 MB of GPU memory;
textures unused for 600 frames are dropped as before.

## 3. Results on the desktop (headless, Windows, Metro City `BRA2`)

With Bl4ckH4nd's pack (1640 files) and `SSX3_TEX_LOG=1`: **156 of the 187
textures** decoded in 650 frames of the race (menus skipped) were found in
the pack by name, all under their base-level name. The 31 others are
textures the pack does not have (eight are CT32 128×128, a format with no
file in the pack). That the hashes are right is shown by the 156 matches:
a single wrong byte in the hashed data would make none match.

Screens (1920×1080, frame 600): the 7up billboard, building windows and the
HUD font from the pack; no alpha problems seen.

Synthetic packs (`F:\dev\work	expacks	ools\make_test_packs.py`, from
a dump): an ssx3-format PNG (the HUD font sheet, 4× with green striped
glyphs) and a PCSX2 zip (`textures/SLUS-20772/replacements/…`: the 7up
billboard as a 4× PNG in a subfolder, the Peel billboard as an uncompressed
DDS, plus a `dumps/` file and another game's folder that the importer must
skip) both show in the race with the background loader.

## 4. The app: Texture packs screen

Launcher → **Texture packs** (`TexturePacksActivity.kt`, model and import in
`TexturePacks.kt`):

- **Use texture packs** (master switch).
- **Import zip…** (`ACTION_OPEN_DOCUMENT`) and **Import folder…**
  (`ACTION_OPEN_DOCUMENT_TREE`). Only `.png`/`.dds` files with an ssx3 or
  PCSX2 name are copied, keeping their folders; `dumps/` folders and other
  games' serial folders (`SLES-…`, anything that is not `SLUS-20772`) are
  skipped; zips inside the zip or the folder (PCSX2's `SLUS-20772.zip`) are
  unpacked; entries with `..` are refused. The copy goes to
  `textures/packs/.import-<name>` and is renamed when complete; a pack with
  no usable file is refused with an explanation. Progress and Cancel on the
  screen (a background thread that survives the screen being recreated). The
  format needs no choosing: the game reads both name kinds from any folder.
- **Installed packs**, in priority order: on/off checkbox, "N PCSX2 + M ssx3
  images, size" (counted in the background), **Up/Down**, **Delete** (with
  a confirmation). Packs copied over USB into
  `/sdcard/Android/data/io.github.stedmana.ssx3rustdroid/files/textures/packs/<name>/`
  appear by themselves (new ones at the end, on); the engine's own
  `textures/replace/` shows as "Loose files (textures/replace)" when it has
  files. Order and on/off live in the `texpacks` preferences.
- **Options**: Largest texture size (`SSX3_TEX_REPLACE_MAX`: any, 2048,
  1024, 512), Loading (`SSX3_TEX_REPLACE_ASYNC`: in the background / right
  away).
- **For pack authors**: Dump textures (Off / ssx3 names / PCSX2 names /
  both: `SSX3_TEX_DUMP=<data>/textures/dump` + `SSX3_TEX_DUMP_NAMES`), the
  dump folder's path and file count, "Delete the dumped textures".
- Every change writes `settings.cfg` at once; `SSX3_TEX_REPLACE` is the
  enabled folders joined with `:` (or `0`), rewritten also at each Play (so
  USB-copied packs count). The settings screen's old "Texture pack folder"
  text field is gone (a note points to the new screen).

### Pack author workflow

1. Texture packs → Dump textures: "On, PCSX2 names" (files PCSX2 loads
   too; alpha 0x80 = opaque) or "On, ssx3 names" (alpha 0xFF = opaque).
2. Play: every texture shown is written once to
   `Android/data/io.github.stedmana.ssx3rustdroid/files/textures/dump/`.
   `SSX3_TEX_LOG=1` in `settings.cfg` logs each texture's names (logcat tag
   `RustStdoutStderr`, `[tex]` lines) to find a texture's file.
3. Copy the files to edit over USB, edit/upscale them (any size, same aspect
   ratio; PNG or DDS), keep the names.
4. Put them in `files/textures/replace/` (Loose files) or a folder under
   `files/textures/packs/`, or zip them and import the zip. Turn dumping off.

## 5. Results on the emulator (x86_64, app UI driven with agent-device)

- Synthetic packs, imported through the screen: the PCSX2 zip ("Imported
  test-pcsx2: 2 PCSX2 images, 538 kB"; the `dumps/`, other-serial and
  readme entries skipped) and the ssx3 folder (1 ssx3 image). In the race:
  the green striped 4× place indicator ("6TH/6", ssx3 format) and the
  blue/yellow 4× Peel billboard (PCSX2 name, uncompressed DDS) both shown,
  loaded in the background.
- Reorder, disable, delete: `SSX3_TEX_REPLACE` follows (`…/test-ssx3:…/test-pcsx2`,
  then `0` with the remaining pack off).
- Dumping with PCSX2 names: 224 files after a minute of the race.
- **Bl4ckH4nd's pack** imported from a 386 MB zip (1640 DDS in
  `textures/SLUS-20772/replacements/`; a few seconds): **226 of 274**
  textures decoded in the race found by name (all by their base-level name),
  no load errors; HUD, billboards, buildings, rider from the pack.
- Priority: with "Loose files" (the green test font, ssx3 name) below the HD
  pack (the same texture under its PCSX2 name), the HD pack's font shows;
  moved up, the green one. (The first build let any ssx3 name win over any
  PCSX2 name; fixed by ranking by folder.)

Screenshots (not in git): `F:\dev\work	expacks\shots\emu-*.png`,
desktop ones in `F:\dev\work	expacks\desk\`.

## 6. Results on the AYN Thor (arm64, Adreno 740, one session)

Bl4ckH4nd's pack imported through the screen from the 386 MB zip in about
15 s ("1640 PCSX2 images, 385.6 MB"). Metro City race: **196 of 242**
textures found in the pack (base-level names), the HD HUD font,
billboards, buildings and rider shown, no load errors. With
`RUSTDROID_STATS=1`: **60 fps** from t=10 s on (frame time p99 18–19 ms, at
most 3 frames over 20 ms per 5 s while new replacements stream in); the
first 5 s window, the race loading in, had one 275 ms frame. RAM: the
desktop reference race with the patch gives `7dcd9480…6ab87a65`, as
before (renderer-only change).

Screenshots (not in git): `F:\dev\work	expacks\shots	hor-hd-pack-*.png`.

## 7. Limitations

- PCSX2 **region** textures (`-r<W>x<H>-` names: CLAMP region modes or a
  recent upload smaller than the texture) are not matched; they are counted
  and reported when a pack is indexed (none in Bl4ckH4nd's pack).
- The names with **mip levels** (what current PCSX2 gives draws that sample
  mip levels with "mipmapping" on) are computed but unverified: Bl4ckH4nd's
  pack only has base-level names, and every match used one. Dumps use the
  base-level name for the same reason.
- PCSX2's **"estimate texture region"** hack, texture **shuffles** and
  textures PCSX2 takes from render targets have different or no names
  there; the game's few render-target textures are not textures here
  either.
- Replacements are **RGBA8** on the GPU (BC is not uploaded as BC; Adreno
  lacks BC). Bl4ckH4nd's pack fully loaded would be ~1.5 GB; only what a
  course uses is loaded, unused textures drop after 600 frames. Use
  "Largest texture size" on 4–6 GB phones.
- Imports run in the app's process without a foreground service; leaving
  the app during a big import can stop it (the partial folder is removed
  the next time the screen opens).
- The Xbox-button pack itself could not be fetched (gbatemp answers 403 to
  automated requests); it is a PCSX2 pack like Bl4ckH4nd's HD pack, so it
  should work the same way: import its zip.
