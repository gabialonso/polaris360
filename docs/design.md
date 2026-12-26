# Polaris360 design

A desktop app for copying games to a USB drive: paste links, pick the drive, copy.
It is plain on purpose: a dark window, flat panels and one main action per screen. The Guide page explains the process and the symbols.

Reference screens: [`mockups/desktop`](mockups/desktop) (Spanish) and [`mockups/desktop-en`](mockups/desktop-en). The first, brighter version is kept in [`mockups/desktop-v1`](mockups/desktop-v1) for reference only. Icon: [`brand/icon.svg`](brand/icon.svg). Measures are logical pixels in a maximised 1920x1080 window.

## Look

- **Dark by default.** Background `#131713`, sidebar `#161a17`, panels `#1c211d`, borders `#2c342e`.
- **Text:** `#eef4e4` main, `#9aa892` secondary. Both pass AA on every panel.
- **Edges:** `#6b7a66` for fields, tick boxes and faint icons, at least 3:1 on every surface. Buttons use the quieter `#4d5a4e`, because their text already identifies them.
- **Chosen filters and options** use a dark green fill `#23301a` with a lime edge, so that the only solid lime is the main button. When a page offers links, that button is Download.
- **Accent lime `#b9ec2c`** only for: focus outline, the selected page, the main button, progress and "done" text. Its dark text is `#142008`.
- **Errors** are `#ff8a75` text with a short sentence, never colour alone.
- **Flat:** no gloss, no reflections, no glass gradients and no light beams. Panels are one solid colour with a 1 px border and a 10 px radius.
- **The game case** is the only illustration: a rendered image on the dark background, with no floor, no shadow and no reflection.

## Window

| Area | Size | Content |
|---|---|---|
| Title bar | set by the system | Breeze style; the mockups draw one. Title: `Queue — Polaris360` |
| Sidebar | 236 wide | Queue, Library, Covers, Copy to USB, Settings, Guide; USB card at the bottom |
| Main | fills the rest | Paste field, then the list |
| Details | 380 wide | Case, title, a few facts, two buttons |
| Status bar | 32 high | What is running; free disk space |

**Minimum window: 940x460**, which is a 1920x1080 screen at 200% without its panel and title bar.
- Below 700 high, the paste field, the filters and the gaps are smaller.
- Only one question is open at a time: remove, then links from a page, then password.
- A question with many names or links scrolls inside its panel, so its buttons stay in sight.
- Below 1400 wide, the details panel closes; a row click or a button opens it over the list.
- Below 1200 wide, the sidebar shows icons only.
- Table columns hide in this order: size, status detail. Name and status always stay.

## Queue, one main action

- **Main action:** "Copy to USB (4)" at the top right, big and lime. It is the only lime button on the screen.
- **Paste field:** always visible above the list. Enter adds the links.
- **Filters:** All, In progress, Ready, With problems. Nothing else.
- **Columns:** tick, cover, game, status (with a bar for progress), size. TitleID, speed and time left live in the details panel.
- **Status wording:** plain and short: "Converting · 62%", "Ready to copy", "Not enough space", "Password needed", "Waiting".
- **Details:** case, name, one line, then TitleID, speed, time left and source. Two buttons: Pause and Remove.

## Other screens

- **Library:** the same list with tick, cover, game, size, "On USB" and cover state. Filters: All, Not copied, No cover.
- **Covers:** list of games (missing ones marked "Missing"), then a crop sheet with one zoom slider. Drag the image to move it. Buttons: Choose another image, Reset, Save cover.
- **Copy to USB:** two drive cards (a drive that is not FAT32 says why it cannot be used), a bar showing free space, then "Left after copying". The big button copies. The line under it says nothing on the drive is deleted or replaced.
- **Settings:** Language, Download folder, and one closed row, **Advanced options**. Nothing else.

## Advanced options (closed by default)

| Option | Choices | Default |
|---|---|---|
| Simultaneous downloads | 1 to 4 | 2 |
| ISO images | Convert to GOD / Keep XEX folder | Convert to GOD |

No other option is shown. Things that used to be options (connections per file, verification after copying, deleting temporary files) are fixed behaviour, not switches.

## Shortcuts

No shortcut panel. Each button shows its shortcut in its tooltip only:

| Action | Keys |
|---|---|
| Paste links | `Ctrl+V` |
| Copy to USB | `Ctrl+G` |
| Search | `Ctrl+F` |
| Select all | `Ctrl+A` |
| Remove from list | `Del` |

Inside a text field the usual text shortcuts win. Every action must work from the keyboard, with a visible 2 px `#b9ec2c` outline on the focused control.

## Words

Short and plain, with no jargon in the main path. Use "Copy to USB", not "Export"; "Ready", not "Completed"; "Password needed", not "Authentication required". Spanish uses voseo (`Pegá`, `Elegí`).

## Type

Selawik from `assets/fonts/selawik`, using the real weight files and no synthetic bold.

| Element | Size | Weight |
|---|---|---|
| Details title, section title | 27 / 21 | 600 |
| Game name | 18 | 600 |
| Body, buttons | 17 | 400 |
| Status bar, column headers | 15 | 400 |

Selawik has no U+2212 minus: use a hyphen for negative values.

## Icon

A lime pole star in an open trail, on dark green, in `brand/icon.svg`. It stays readable at 16 px. Keep the dark tile.

## Motion

Starting values, not yet tested in a running build.

| Change | Time |
|---|---|
| Hover, focus | 80 ms |
| Page change | 120 ms |
| Details panel open or close | 160 ms |
| Case changes to another game | 200 ms |

With **Reduce motion**, all of these are instant. Follow the system preference on first run.
