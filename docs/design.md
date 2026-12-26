# Polaris360 design

A desktop app for getting games onto a USB drive quickly: paste links, pick the drive, copy.
The look is one bright white studio with lime light rising from a wall of slats, a glossy floor and a 3D game case. The work happens in dense, plain lists on top of it.

Reference screens: [`mockups/desktop-en`](mockups/desktop-en). Icon: [`brand/icon.svg`](brand/icon.svg). Measures are logical pixels, shown in a maximised 1920x1080 window.

## Window

| Area | Size | Content |
|---|---|---|
| Title bar | set by the system | Do not draw it; the mockups show a KDE one. Title: `Queue — Polaris360` |
| Toolbar | 66 high | Paste links, Copy to USB, selection total, search |
| Sidebar | 248 wide | Queue, Library, Covers, Copy to USB, Settings; the USB card is pinned at the bottom |
| Centre | fills the rest | The list or editor |
| Details | 420 wide | 3D case standing on the studio floor, data panel below |
| Status bar | 32 high | Download speed, current work, free disk space |

Gaps are 12 to 16. Panels have radius 12, a 1 px `#a9ba8f` border and a soft shadow.

**Minimum window: 1100x680.** These steps are proposals, not mockups:
- Below 1500 wide, the details panel closes; a button or double click opens it over the list.
- Below 1280 wide, the sidebar shows icons only (56 wide, with tooltips). The USB card becomes a drive icon with the space left.
- Table columns hide in this order: time left, speed, format, TitleID. Name, step and status always stay.
- Below 800 high, the list scrolls. The toolbar, paste field and USB card stay in place.

## Basic path

1. Paste links (`Ctrl+V` anywhere outside a text field, or the field on top of the queue).
2. Check the drive in the USB card. If only one is suitable, it is already chosen.
3. Copy to USB (`Ctrl+G`): opens the copy screen with the ticked games; its button starts the copy.

The app never formats, deletes or replaces anything on the drive. Drives that are not FAT32 are listed with the reason they cannot be used.

## Table

- Header 36 high, rows 48 to 56. Twelve queue items fit without scrolling at 1080.
- Queue columns: tick, cover, game, TitleID, size, format, step, status, speed, time left.
- Library columns: tick, cover, game, TitleID, size, format, cover state, on USB, date added.
- Numbers align right. Before detection, show the file name in regular weight, a blank cover and `-` for the TitleID.
- **Step** is eight segments plus the step name: Link, Download, Extract, Detect, Convert, Cover, Copy, Verify. Done is green, current is outlined lime, failed is red.
- **Status** says what is happening, with a percentage and bar, or the problem in words: "Needs 3.2 GB more", "Password needed".
- Click a header to sort; click again to reverse. The sorted header is bold with an arrow.
- Filters sit above the table with their counts. Problems have their own filter, in red.
- The ticked set and the current row are separate. Ticks feed batch actions and the USB card; the current row feeds the details panel. `Ctrl` or `Shift` click ticks several.
- Batch actions sit on the filter row and are disabled when they do not apply.

## USB card

Always visible: drive name and menu, capacity bar, free now, selected, **left after**, eject. The bar shows used space in solid dark green and the selection in striped lime. If the selection does not fit, "left after" turns red, says how much is missing, and copying is disabled.

## Advanced options

One folded line under the queue and the copy list, showing the current values. It opens in place; the same options are in Settings.

| Option | Default |
|---|---|
| Simultaneous downloads | 2 |
| Connections per file | 8 |
| ISO images | Convert to GOD (or keep an XEX folder) |
| Verify after copying | On |
| Delete temporary files when done | On |

## Shortcuts

Show them inside the buttons, and all together in Settings.

| Action | Keys |
|---|---|
| Paste links | `Ctrl+V` |
| Copy to USB | `Ctrl+G` |
| Search | `Ctrl+F` |
| Select all / toggle one | `Ctrl+A` / `Space` |
| Pause or resume | `Ctrl+P` |
| Retry | `F5` |
| Edit cover / change image / save | `Ctrl+E` / `Ctrl+O` / `Ctrl+S` |
| Remove from the list | `Del` |

Inside a text field, the normal text shortcuts win. Everything works with the keyboard alone, with a visible 2 px `#4d7f00` focus outline.

## Colours

| Role | Value |
|---|---|
| Text / secondary text | `#1b2a0c` / `#3b4f26` |
| Accent text, ticks, switches on | `#2f5a00` |
| Main button, top to bottom | `#d3f56f`, `#b0e52a`, `#a0da0c`, `#b9ec2c`; border `#4d7f00` |
| Current row and page | `#dcf791` to `#c6f04f`; border `#4d7f00` |
| Ticked row / alternate row | `#ecf8cd` / `#f4f8ec` |
| Progress | `#a4e020` to `#6ba800` |
| Finished step / used space | `#5f9400` / `#4d6b2a` |
| Error | `#a02015` text, `#b3261a` fill |
| Panels | white at 97% |

Lime is only a fill, with dark text on it. Never use it as text on white, and never signal state by colour alone.

## Type

Selawik from `assets/fonts/selawik`, using the real weight files and no synthetic bold. Titles inside covers keep their own lettering.

| Element | Size | Weight |
|---|---|---|
| Details title | 27 | 600 |
| Section title | 20 | 600 |
| Game name, sidebar | 18 | 600, 400 |
| Body, table, buttons | 17 | 400 |
| Filters, small buttons, notes | 16 | 400 |
| Table header, step name, status bar | 15 | 400 |
| Key hints | 14 | 400 |

Selawik has no U+2212 minus sign: use a hyphen for negative values.

## Icon

A lime pole star inside an open star trail, on dark green. Keep the tile: lime alone is hard to see on light title bars. It was checked at 16 px. Do not turn it into a full ring or an X.

## Motion

Starting values, not yet tested in a running build. Lists never animate while data updates.

| Change | Time | Curve |
|---|---|---|
| Hover, focus | 80 ms | ease-out |
| Page change | 120 ms | fade |
| Advanced options open | 160 ms | ease-out |
| Case changes to another game | 200 ms | fade |
| Case turn in the cover editor | 350 ms | ease-in-out |

With **Reduce motion**, all of these are instant. Follow the system preference on first run.

## Prerendered or live

- **Prerendered:** two backgrounds with the same camera, the empty studio and the one with the USB drive. Anchor them to the bottom right so the floor stays under the case.
- **Generated and cached:** the case with its perspective, shadow and reflection, made when a cover is saved. Cache a short frame sequence for turning it, and a small thumbnail for lists.
- **Live:** everything else. Panels are plain translucent white, with no background blur. While the crop is dragged, update the flat sheet live and the case when the user stops.
