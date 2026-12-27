<div align="center">

<img src="docs/brand/icon.svg" width="96" alt="">

# Polaris360

**From a link to a USB drive ready for your Xbox 360.**

[![CI](https://github.com/gabialonso/polaris360/actions/workflows/ci.yml/badge.svg)](https://github.com/gabialonso/polaris360/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/gabialonso/polaris360)](https://github.com/gabialonso/polaris360/releases/latest)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

</div>

![Downloads](docs/screenshots/queue.jpg)

Polaris360 prepares your own games for a modded Xbox 360 with the Aurora dashboard. Paste the links and it does the rest:

1. **Downloads** from MediaFire, Pixeldrain, Internet Archive or a direct link, and resumes if it is cut.
2. **Extracts** ZIP, 7z and RAR, in parts or with a password.
3. **Identifies** each game and converts ISO images to Games on Demand (GOD).
4. **Copies** games and covers to a FAT32 USB drive, and reads every file back to check it.

The window is in Spanish or English and has a built-in guide (F1).

> **Early development.** The process is covered by tests and has copied to a real USB drive. Results on the console are not documented yet.

| Copy to USB | Guide |
|---|---|
| ![Copy to USB](docs/screenshots/usb.jpg) | ![Guide](docs/screenshots/guide.jpg) |

<sub>The games shown are made up.</sub>

## Install

| System | State |
|---|---|
| Linux (x86-64) | Download the `.flatpak` from [Releases](https://github.com/gabialonso/polaris360/releases/latest) and open it, or run `flatpak install --user ./polaris360-x86_64.flatpak` |
| Windows | Next. What it needs is listed in [AGENTS.md](AGENTS.md#windows) |
| macOS | Not planned for now |

The Flatpak keeps downloads in `~/.var/app/io.github.gabialonso.polaris360` unless you choose another folder in Settings. Deleting the app's data deletes them too.

## Safety

- Existing files are never overwritten, on the computer or on the drive.
- Archives are checked for paths and links that escape the destination folder.
- The system disk is never offered as a destination.

Polaris360 does not search for games, host them, or bypass captchas, waiting times or paid accounts. Use it with games you own.

## Links from a web page

```html
<a href="polaris360:https://example.org/my-homebrew.7z">Open in Polaris360</a>
```

Polaris360 shows the site and the address, and downloads nothing until you accept. It comes with no sources and does not recommend any.

## Build

You need Linux with UDisks, Rust 1.99 or later, `aria2c`, 7-Zip (`7zz` or `7z`) and, if your 7-Zip does not read RAR, `unar`. To build the Flatpak, see the first lines of [its recipe](packaging/io.github.gabialonso.polaris360.yml).

```sh
sudo dnf install rustup gcc aria2 7zip unar && rustup-init   # Fedora

cargo build --release
./target/release/polaris360       # the window
./target/release/polaris          # the command line; lists its commands
./target/release/polaris doctor   # checks the tools it needs
```

To contribute, by hand or with an AI agent, start with [AGENTS.md](AGENTS.md).

## Credits

- [AuroraAssetEditor](https://github.com/XboxUnity/AuroraAssetEditor) (Unlicense): the `.asset` format and texture encoding.
- [iso2god-rs](https://github.com/iliazeus/iso2god-rs) (MIT, Ilia Pozdnyakov): GOD conversion. License in [`crates/xbox/LICENSE-iso2god`](crates/xbox/LICENSE-iso2god).
- [Selawik](https://github.com/microsoft/Selawik) (SIL OFL 1.1): interface font, in `assets/fonts/selawik`.
- [Free60](https://free60.org): STFS documentation.

Licensed under [GPL-3.0-only](LICENSE). Not affiliated with or endorsed by Microsoft. Xbox and Xbox 360 are trademarks of Microsoft.
