# Polaris360 design

What the app looks like today. The values live in [`theme.slint`](../crates/ui/ui/theme.slint); when the two disagree, fix one of them.

## Overview

A desktop app for copying games to a USB drive: paste links, pick the drive, copy.
It is plain on purpose, so that someone who has never done this can use it: a dark window, flat panels and one main action per screen. The Guide page explains the process and the symbols. It is made for mouse and keyboard, not for a gamepad.

Real screens: [`screenshots`](screenshots). Icon: [`brand/icon.svg`](brand/icon.svg).
The drawings that came before are in [`mockups/desktop-en`](mockups/desktop-en), and a brighter first version in [`mockups/desktop-v1`](mockups/desktop-v1). They also show a cover editor with zoom, which is not built.

The interface is in Spanish by default, or in English (Settings → Language). This document uses English names: Queue is *Descargas*, Library is *Mis juegos*, Covers is *Carátulas*, Copy to USB is *Copiar al USB*, Settings is *Ajustes*, Guide is *Guía*.

## Colors

Near-black greens with a single accent. There is no light theme.

| Token | Value | Use |
|---|---|---|
| `window` | `#131713` | Background |
| `bar` | `#161a17` | Sidebar, status bar and column headers |
| `panel` | `#1c211d` | Panels |
| `raised` / `hover` | `#242a25` / `#2f3831` | Buttons and drive cards, and the same under the pointer |
| `field` | `#101410` | Inside of text fields and tick boxes |
| `line` / `row-line` | `#2c342e` / `#232a24` | Panel borders, and lines between rows |
| `box` | `#6b7a66` | Edges of fields and tick boxes, faint icons |
| `outline` | `#4d5a4e` | Edges of buttons |
| `text` / `text-2` / `text-3` | `#eef4e4` / `#9aa892` / `#8b9884` | Main text, secondary text, counters |
| `accent` / `accent-hover` | `#b9ec2c` / `#d6ff4d` | Lime |
| `on-accent` | `#142008` | Text and icons on lime |
| `current` / `ticked` | `#23301a` / `#1a2214` | Chosen page, row, filter, option or drive; ticked rows |
| `done` | `#6f9a1c` | Finished steps in the details |
| `used` / `track` | `#707f6b` / `#2c342e` | Used space on the drive; empty part of every bar |
| `error` / `error-line` / `error-fill` | `#ff8a75` / `#6b3329` / `#e0513f` | Error text, edge of the problems filter, bars that do not fit |

- **One solid lime button per screen:** the main action. When a page offers links, that button is Download until the user answers.
- **What is chosen** uses the dark green `current` with a lime edge or mark, never a solid lime fill.
- Lime is also used for focus, progress, ticks, good news and "done" text. It is not decoration.
- **Contrast:** text is at least 4.5:1 on the surfaces where it rests. Field and tick box edges, the focus outline and the parts of the drive bar are at least 3:1. Button edges are quieter because the text or icon already identifies them.
- **Errors** always have an icon or a sentence, never colour alone.

## Typography

Selawik from `assets/fonts/selawik`, with the real weight files and no synthetic bold.

| Element | Size | Weight |
|---|---|---|
| `title`: name in the details | 27 | 600 |
| `heading`: section titles | 21 | 600 |
| `name`: games, pages, options | 18 | 600, also on the main button; 400 for pages, and for games not identified yet |
| `body`: text and buttons | 17 | 400 |
| `note`: filters, notes and compact buttons | 16 | 400; 600 when chosen |
| `small`: status bar, column headers | 15 | 400 |

A name that does not fit ends in an ellipsis. Explanations wrap instead.
Selawik has no U+2212 minus: use a hyphen for negative values.

## Layout

Measures are logical pixels.

| Area | Size | Content |
|---|---|---|
| Title bar | set by the system | Page and app: `Descargas — Polaris360` |
| Sidebar | 236 wide, 72 with icons only | The six pages, and a USB card at the bottom |
| Main | fills the rest | Notice, main panel of the page, then the list |
| Details | 380 wide | Case, name, state, facts, two buttons |
| Status bar | 32 high | What is running; free disk space |

The window opens at 1280x720. **The minimum is 940x460**, which is a 1920x1080 screen at 200% without its panel and title bar.

| When | What changes |
|---|---|
| 1400 wide or more | Details stay beside the list, and the buttons over the list show their text |
| Below 1400 wide | Details open over the list with Enter, a double click or their button |
| Below 1200 wide | The sidebar shows icons only |
| Below 1000 wide | Filters and search are narrower |
| Below 700 high | The paste field, the filters and the gaps are smaller |

- Panels are 14 apart, and 16 from the edge of the window.
- The columns of the list never hide: tick, cover, game, status, size.
- In a low window, the details drop the case and scroll their facts. Their buttons stay in sight.

## Elevation & Depth

Flat. No shadows, gloss, gradients, reflections or light beams. Depth comes from the background steps `window`, `panel` and `raised`, and a 1 px border.

The game case is the only illustration: a rendered image on the dark background, with no floor, shadow or reflection.

## Shapes

- Panels and drive cards have a 10 px radius; buttons, fields and options 8; pages in the sidebar 9; tick boxes 4. Filters are pills.
- Icons are single-colour line drawings, 20 px, from `assets/ui/icons`. Each state of a game has its own, and the Guide lists them.
- The app icon is an open lime ring with a light star in the gap, on a dark tile. Keep the tile.

## Components

### Buttons
40 high; 50 for the main ones, 34 over the list. An icon-only button keeps its name for screen readers and shows it in its tooltip. Disabled buttons are at 45% opacity.

### Focus
A 2 px lime outline, 3 px outside the control. The list and scrolling areas use the same lime at 50%, because they hold the focus most of the time.

### List
Rows are 56 high. A click selects, `Ctrl` ticks, `Shift` ticks a range. The headers sort. The right-click menu acts on its row, or on every ticked game when that row is ticked.

### Notices
At the top of every page, with one button to dismiss. Lime for good news, red for problems.

### Questions
A panel over the list with a coloured edge. Only one is open at a time: remove, then links from a page, then password.
- It names everything it affects. Long lists scroll inside the panel, so that the buttons stay in sight.
- When something can be lost, the focus starts on Cancel, and `Esc` cancels.

### Pages
- **Queue:** paste field and Copy to USB on top. Filters: All, In progress, Ready, With problems. Over the list: Pause, Retry and Remove, each only when it can do something. Empty, it shows the four steps of the Guide.
- **Library:** finished games. Filters: All, Not on the USB. Copy to USB is over the list.
- **Covers:** the same games. Filters: All, No cover. One button, Choose image, which replaces the cover.
- **Copy to USB:** one card per drive; one that cannot be used says why. A bar shows used space, what will be copied and what is left. Nothing on the drive is deleted or replaced, and the page says so.
- **Settings:** download folder, language (Español or English), and one closed row, Advanced options.
- **Guide:** the four steps, what each symbol means, and common questions.
- **Details:** speed, time left, size, format, TitleID and source, only when known; the engine's own words when something fails. Two buttons: Cover and Folder.

### Advanced options

| Option | Choices | Default |
|---|---|---|
| Simultaneous downloads | 1 to 5 | 2 |
| ISO images | Convert to GOD / Keep as a folder | Convert to GOD |

There are no others. Connections per file and verification after copying are fixed behaviour, not switches.

### Shortcuts
There is no shortcut panel: the tooltip of each button shows its own.

| Action | Keys |
|---|---|
| Queue, Library, Covers, Copy to USB, Settings | `Ctrl+1` to `Ctrl+5` |
| Guide | `F1` |
| Paste links | `Ctrl+V` |
| Copy to USB | `Ctrl+G` |
| Search | `Ctrl+F` |
| Select all | `Ctrl+A` |
| Cover of the current game | `Ctrl+E` |
| Pause or resume | `Ctrl+P` |
| Retry | `F5` |
| Remove | `Del` |
| Cancel, close the details, clear the search | `Esc` |

Inside a text field the usual text shortcuts win.

### Motion

| Change | Time |
|---|---|
| Hover and focus | 80 ms |
| Advanced options open or close | 160 ms |
| The case changes to another game | 200 ms |

Everything else is instant. With the system's *reduce motion*, these are too; it is read when the app starts.

## Do's and Don'ts

### Do
- **Do** keep one main action per screen, in solid lime.
- **Do** make every action work from the keyboard, with a visible focus.
- **Do** write short and plain: "Copy to USB", not "Export"; "Ready", not "Completed"; "Password needed", not "Authentication required". Spanish texts are neutral Spanish, without voseo (*Pega*, *Elige*).
- **Do** say what happened and what to do next when something fails.

### Don't
- **Don't** add options for things the app can decide.
- **Don't** add gloss, glass, gradients or glow. That was the first version.
- **Don't** use Microsoft logos, sounds or images.
- **Don't** delete, or replace something on a drive, without asking.
