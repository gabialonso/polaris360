# Polaris360 design

One world: a bright white studio, lime light rising from a wall of slats, a glossy floor, and the 3D game case as the hero.
Reference screens are in [`mockups/final-en`](mockups/final-en). All measures are for a 1920x1080 canvas; scale them together.

## Colours

| Role | Value | Use |
|---|---|---|
| Text | `#1b2a0c` | Titles, values, help bar |
| Secondary text | `#3b4f26` | Subtitles, neighbouring channels |
| Far channel | `#50633b` | Last visible channel |
| Accent text | `#2f5a00` | Active channel, percentages, switch on |
| Lime | `#8fce00` | Focus ring, progress |
| Lime light | `#b9ec2c` | Selected row, "On USB" badge, crop frame |
| Done | `#5f9400` | Finished steps, selected row border |
| Error | `#b3261a` | Error badge, white text |
| Light panel | `#ffffff` to `#f6faee` (55%) to `#e4efd2` | Data panels, top to bottom |
| Dark caption | transparent to `#0e1c00` at 90% | Behind white text on art |

- Lime is never a text colour on white. Do not signal state by colour alone: errors and finished work also have words.
- Channel and profile text measured at least 5.0:1 against the darkest nearby background; the accent at least 5.4:1.
- Bright lime has little contrast with the studio (about 1.3:1). The dark outer line of the focus ring is required.

## Type

Selawik, bundled in `assets/fonts/selawik`. Use the real weight files, never synthetic bold. Titles inside covers keep their own lettering.

| Element | Size | Weight |
|---|---|---|
| Active channel | 66 | 700 |
| Next / far channel | about 34 / 26 | 400 |
| Large percentage | 92 to 104 | 300 |
| Game name beside the case | 52 | 600 |
| Data panel title | 42 to 46 | 600 |
| Art panel title | 42 | 600 |
| Clock | 46 | 300 |
| Settings row | 27 | 400, selected 600 |
| Body, help bar | 24 to 27 | 400 |
| Step labels, row notes | 20 to 21 | 400, current step 700 |

Selawik has no U+2212 minus sign: write negative values with a hyphen.

## Grid

- Margins: 112 left, 96 right. Channels start at y 50; the help bar is centred at y 1020.
- Focused panel: 700 to 900 wide, 460 to 540 high, bottom edge between y 798 and 880.
- Panels behind it recede to the right on the same floor: about 0.81 to 0.84 scale, then 0.66 to 0.70. Three at most.
- Cover sheet 900x600: back 427, spine 46, front 427. The case uses the same proportions, turned about 36 degrees.

## Components

- **Channels**: vertical list, one above the active channel and two below, wrapping around. Order: Home, Queue, Library, Covers, USB, Settings.
- **Panel**: radius 12, white border 4, soft green shadow, one diagonal highlight. Art panels carry white text on the dark caption.
- **Focus**: outside the white border, 6 of lime, then 3 of `#2f5a00`, then a lime glow.
- **Case**: front, spine, dark plastic edge, highlight, contact shadow and reflection.
- **Progress**: 10 to 18 high, always next to a number. The queue adds the eight steps: Link, Download, Extract, Detect, Convert, Cover, Copy, Verify.
- **Settings row**: 74 high, selected 92 with a one-line explanation. Switch 78x40; the knob position shows the state.
- **Crop frame**: lime 5 with a dark outline, four handles, thirds grid. The rest of the sheet is faded.
- **Help bar**: a diamond of four dots with one lit, plus the action. No platform button names, letters or colours.

## Motion

Starting values; they have not been tested in a running build.

| Change | Time | Curve |
|---|---|---|
| Focus ring | 120 ms | ease-out |
| Panel moves one place | 260 ms | ease-out cubic |
| Channel change | 320 ms | ease-out cubic; background cross-fades |
| Case quarter turn | 450 ms | ease-in-out |
| Progress value | 200 ms | linear |

Input is never blocked: a new key press retargets the movement. With **Reduce motion**, all of these are instant, including the case turn. Follow the system preference on first run.

## Prerendered or live

**Prerendered images**
- The six studio backgrounds, including slats, light and floor. The USB drive is part of its background.
- Panel art, contact shadows and the soft glow of the focus ring.
- The case with its perspective and reflection: generate it when a cover is saved and cache it. For rotation, cache a short frame sequence.

**Drawn live**
- All text, borders, focus ring, light panels, captions, progress, steps, switches, sliders and the crop frame.
- Panel position, scale and opacity. Panels face the viewer, so they need no perspective.
- Panel reflections, as a flipped copy of the art under a fade to the floor. Leave the text out; if this is slow, cache it too.

While the user drags the crop, update the flat sheet live and refresh the case when they stop.
