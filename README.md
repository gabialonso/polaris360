<img src="docs/brand/icon.svg" width="96" alt="">

# Polaris360

Polaris360 prepares your own Xbox 360 games for a modded console running the Aurora dashboard. The goal: paste links, and it downloads and extracts them, identifies each game, converts ISO images to Games on Demand (GOD), builds the Aurora cover and copies everything to a USB drive.

**Early development.** Nothing it produces has been confirmed on a real console yet. Linux comes first; Windows and macOS are planned.

## Status

| Part | State |
|---|---|
| Downloads: MediaFire, Pixeldrain, Internet Archive, direct links | Works and resumes after an interruption; tested mostly against a local server |
| Extraction: ZIP, 7z, RAR, multi-part, passwords | Works, runs after each download; not tested with RAR files made by WinRAR |
| Detection: ISO, XEX folder, GOD, DLC and updates | Works, runs after extraction; not tested with a complete ISO |
| ISO → GOD or folder | Runs after detection; GOD output matches `iso2god` on test images |
| Aurora covers (`.asset`) | Same structure as real files; not yet seen on a console |
| Verified USB copy (FAT32) | Works from the window; not yet tested on a real drive |
| Graphical interface | Covers the whole process, in Spanish or English, with a built-in guide |

Polaris360 does not search for games, host them, or bypass captchas, waiting times or paid accounts. Use it with games you own.

## Screenshots

The games shown are made up. Measures and colours are in [docs/design.md](docs/design.md).

![Downloads](docs/screenshots/queue.jpg)

| | |
|---|---|
| ![Copy to USB](docs/screenshots/usb.jpg) | ![Guide](docs/screenshots/guide.jpg) |

## Install on Fedora

Download the `.rpm` from [Releases](https://github.com/gabialonso/polaris360/releases) and open it, or run:

```sh
sudo dnf install ./polaris360-*.rpm
```

It brings everything it needs and appears in the application menu. The **Guía** page (F1) explains the whole process.

## Links from a web page

A page can offer a file with `polaris360:` followed by its full address:

```html
<a href="polaris360:https://example.org/my-homebrew.7z">Open in Polaris360</a>
```

Polaris360 shows the site and the address, and downloads nothing until you accept. It comes with no sources and does not recommend any.

## Build

You need Rust 1.99 or later, `aria2c`, 7-Zip (`7zz` or `7z`) and `unar`.

```sh
# Fedora
sudo dnf install rustup gcc aria2 7zip unar && rustup-init

cargo build --release
./target/release/polaris360       # opens the window
./target/release/polaris doctor   # checks the external tools
./target/release/polaris          # lists the commands
./target/release/polaris add <links>   # downloads, extracts and identifies; Ctrl+C stops
./target/release/polaris resume        # continues where it stopped
./target/release/polaris queue         # shows every download and the games found
```

## Safety

- Existing files are never overwritten.
- Archives are checked for paths and links that escape the destination folder.
- USB copies are read back and compared, and the system disk is never listed as a destination.

## Credits

- [AuroraAssetEditor](https://github.com/XboxUnity/AuroraAssetEditor) (Unlicense): the `.asset` format and texture encoding.
- [iso2god-rs](https://github.com/iliazeus/iso2god-rs) (MIT, Ilia Pozdnyakov): GOD conversion. License in `crates/xbox/LICENSE-iso2god`.
- [Selawik](https://github.com/microsoft/Selawik) (SIL OFL 1.1): interface font, in `assets/fonts/selawik`.
- [Free60](https://free60.org): STFS documentation.

## License

[GPL-3.0-only](LICENSE).

Not affiliated with or endorsed by Microsoft. Xbox and Xbox 360 are trademarks of Microsoft.
