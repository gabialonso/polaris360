<img src="docs/brand/icon-256.png" width="96" alt="">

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
| Graphical interface | Covers the whole process, in Spanish; the design is still changing |

Polaris360 does not search for games, host them, or bypass captchas, waiting times or paid accounts. Use it with games you own.

## Design

Concept images: the interface does not look like this yet. The games shown are made up. Measures and colours are in [docs/design.md](docs/design.md).

![Queue](docs/mockups/desktop-en/01-queue.jpg)

| | |
|---|---|
| ![Library](docs/mockups/desktop-en/02-library.jpg) | ![Cover editor](docs/mockups/desktop-en/03-cover-editor.jpg) |
| ![Copy to USB](docs/mockups/desktop-en/04-usb-copy.jpg) | ![Settings](docs/mockups/desktop-en/05-settings.jpg) |

## Build

You need Rust 1.99 or later, `aria2c`, 7-Zip (`7zz` or `7z`) and `unar`.

```sh
# Fedora
sudo dnf install rust cargo aria2 7zip unar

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
