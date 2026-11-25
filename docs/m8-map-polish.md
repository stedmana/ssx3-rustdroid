# M8: race map polish

Four refinements of the live race map (`docs/m7-live-map.md`): the riders'
faces on the markers, a smooth font for the Smooth style, fewer side-route
lines, and a follow view that zooms with speed. The map still only reads
guest RAM; the faces come from the user's own disc, read once at boot.

Status (2026-11-24, branch `map-polish`): all four done, checked on the
host previews of every course with a dump (15 events) and on the AYN Thor
(Metro City and Ruthless Ridge, both views and both styles).

## 1. Rider faces

**Source.** The character select screen's banners, `DATA/UI/CHARPIC.BIG`
on the disc: one `<name>_small_flat.ssh` (256x128, 8-bit indexed) per
rider. Nothing of the game is shipped or committed: the front end reads
the file at boot on a thread of its own (`map::portraits::load_in_background`,
through the engine's disc access, so a picked document works too), decodes
the ten banners, crops each to the rider's head and puts it in the overlay
atlas. 15 ms on the Thor (30-45 ms on the desktop's slower disc), long
before a race can start.

```text
CHARPIC.BIG   "BIGF", big-endian: +8 entry count, +16 entries (offset, size, C-string name)
SSH "SHPS"    +8 image count, +16 directory (4-byte tag, u32 offset)
  image       +0 format 2 (8-bit indexed), +1 next block (24 bits), +4 w, h (u16), +16 pixels
  palette     format 0x21 (32-bit), +16 256 entries in PS2 CSM1 order (8-15 <-> 16-23 of each 32), alpha 0..0x80
```

The crops (centre and side in banner pixels, `CROPS` in `portraits.rs`)
were picked by eye on the US disc; each is resampled to a 64x64 atlas cell
with a 4x4-tap box filter.

**Markers (Smooth).** The face in a disc, ringed in the rider's colour
(the colours of M7), with the place on a small tag at the lower right
(gold, silver, bronze for the first three, dark after). The player's
marker is larger, its ring white and wider, with a soft glow and the
heading arrow in front: it reads as "me" at a glance even in a pack. The
standings rows show the faces too.

**Pixel style.** The face is drawn into the low-resolution canvas: each
canvas pixel the average of the part of the face it covers, in six steps
per channel, hard-edged (about 11 canvas pixels across, 13 for the
player); the place tag sits outside the face. The standings keep the
colour dots (a face would be 5 pixels).

**Badges.** Without a face (the disc not read yet, or an unlockable
rider) the marker is a disc of the rider's colour with the first two
letters of their name ("MO", "MA": Moby and Mac share an initial), grey
with "?" for a rider the map cannot name. The map knows riders by the
one-hot character field (`Rider+0x364`), which `Rider_LoadStep` sets for
the ten main riders only (other ids get -1), so unlockables are likely
"?" (not tried in a race). The Pixel style has room for one glyph: the
place, else the initial.

## 2. The smooth font

**Map Sans SemiCondensed Bold** (`crates/ssx3-rustdroid/assets/fonts/`,
11 KB): a subset of [Saira SemiCondensed](https://github.com/google/fonts/tree/main/ofl/sairasemicondensed)
Bold (Omnibus-Type, SIL Open Font License 1.1, `OFL.txt` next to it) with
printable ASCII (U+0020-007E) and its kerning (GPOS) only. Saira is a
Reserved Font Name, so the modified version is renamed (name IDs 1, 3, 4,
6 and 16); the copyright and licence entries are kept. Saira was picked
among a few OFL condensed sans fonts (Barlow, Titillium) for its squared,
sporty capitals and its tight width: about as wide as the 5x7 font, so the
panel's layout did not change.

To redo the subset (fontTools):

```sh
pyftsubset SairaSemiCondensed-Bold.ttf --unicodes=U+0020-007E \
  --layout-features=kern --name-IDs='*' --output-file=sub.ttf
# then rename families 1/16 to "Map Sans SemiCondensed", 4 "Map Sans
# SemiCondensed Bold", 6 "MapSansSemiCondensed-Bold", 3 unique ID.
```

**Distance atlas, made at build time.** `build.rs` (the `ttf-parser`
build dependency, no runtime cost) flattens each glyph's outline and
writes a signed distance field: 16x6 cells of 64x64, the glyph scaled so
the tallest and widest fit with 7 pixels of padding, 128 on the edge,
+-127 over 6 atlas pixels. It also writes the advances, the capital height
and the kerning pairs (`font_gen.rs`). The font module (`map/font.rs`) lays
text out by capital height in pixels, the same convention as `ui::font`
(7 font pixels), so the drawing code is shared; one quad per glyph.

**The overlay's atlas** (`map/atlas.rs`): one 1024x448 RGBA texture for
every presenter, 16x7 cells of 64: the font's 96 cells (white, alpha the
distance), then 16 portrait slots. It is uploaded when its generation
changes (at the first present, again once the faces are in). Two quad
kinds were added to the overlay shader (`ui::kind`): `SDF_GLYPH` (cover
from the sampled distance, with an extra weight that makes small text a
little bolder) and `IMAGE` (an atlas cell in a disc). `ui::font` and the
5x7 glyph kind are unchanged; the touch pad and the FPS readout keep
using them, and so does the Pixel style.

## 3. Fewer side routes

The CPU racing lines are no longer all drawn (`map/routes.rs`): each line
is cut into stretches away from what is drawn already, taken longest
first; a stretch alongside a route already kept merges into it (one more
user); what is left must be long enough, stray far enough from the
network and go somewhere (no spurs; dead ends must be as long as a major
route). *Major* routes (long, or taken by several lines) are drawn thin,
the others thinner and dimmer; neither gets the race line's halo or lift.
The follow view uses metres (1.5 m merge distance, 60 m shortest route);
the course view scales the same rules to its pixels. Per course (follow
view / course view): BRA2 (Metro City) 9 / 4, CRA3 9 / 4, ERA5
(Gravitude) 9 / 3, ARA1 (Snow Jam) 8 / 3, slopestyle 2-7 / 2-6; the big
air and super pipe events have none. Built
once per course (2-7 ms on a desktop, 3-4 ms on the Thor).

## 4. Follow view zoom

`map/camera.rs`: the view reaches 110 m plus four seconds of travel over
the snow ahead of the player, 150 to 340 m. The speed is smoothed over
half a second, and the view follows the target as a critically damped
spring (no overshoot), out at 2.5/s and back in at 1/s, so landings and
wobbles hardly move it. The player keeps the fixed look-ahead offset (68 %
down the view); the track narrows a little as the view widens.

## 5. A corner for other overlays

The map area's **bottom left** (200x64 design units, 8 from the edges:
`draw::Layout::free_corner`) has no map UI: only the course may pass
under it, and riders pinned to the follow view's edge keep out of it (as
they do of the inset, top left). The FPS readout can go there.

## 6. Cost

See the table in `docs/m7-live-map.md` (section 3) for the method
(`race map: per map frame ...` log lines, 300 map frames each).

AYN Thor, stock Adreno driver, reference input, 2026-11-24 (M7 figures
from the same method on main earlier that day):

| Build, style | read | draw | present |
| --- | --- | --- | --- |
| M7, Smooth | 0.02 ms | 0.09-0.10 ms | 0.56-0.79 ms |
| M8, Smooth (Metro City, Ruthless Ridge) | 0.02 ms | 0.08-0.10 ms | 0.50-0.85 ms |
| M7, Pixel | 0.02 ms | 0.52-0.77 ms | 0.71-0.85 ms |
| M8, Pixel | 0.02 ms | 0.38-0.79 ms | 0.66-1.02 ms |

So no measurable change: the atlas lookups cost the GPU nothing visible
and the faces are a handful of quads. The game held 60 fps (frame p95
17.5-19.2 ms, 0-3 frames over 20 ms per 5 s). One-off costs on the Thor:
the faces 15 ms (own thread, at boot), the course's shape with the side
route thinning 3-4 ms (engine thread, once per course, when its paths
are first read), the atlas upload (1.8 MB) on the first present and again when
the faces arrive.

## 7. The design loop

`examples/map_preview.rs` draws dumps as before; with `SSX3_ISO` set to the
disc image it loads the faces first. Its CPU port of the shader samples
the same atlas (glyphs by bilinear distance, portraits bilinear).

## 8. Not done

- Unlockable riders: most likely a grey "?" badge (see section 1; the
  select screen's banners only cover the ten main riders, and no race
  with an unlockable was run). Naming them would need the rider's
  character id from another field.
- The crops are tuned for the US disc's banners; another region's
  pictures would need checking.
- The Pixel style's faces are tiny (11-13 canvas pixels): recognisable by
  hair and colours more than by face.
