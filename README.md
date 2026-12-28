<div align="center">

<img src="docs/brand/icon.svg" width="96" alt="">

# Polaris360

Prepares your own Xbox 360 games for a modded console with the Aurora dashboard,<br>from the link to the USB drive.

<a href="README.md"><img src="docs/readme/lang-en-on.png" height="34" alt="English"></a> <a href="README.es.md"><img src="docs/readme/lang-es.png" height="34" alt="Español"></a>

<a href="https://github.com/gabialonso/polaris360/releases/latest/download/Polaris360-Setup.exe"><img src="docs/readme/download-windows-en.png" height="48" alt="Download for Windows"></a> &nbsp; <a href="https://github.com/gabialonso/polaris360/releases/latest/download/polaris360-x86_64.flatpak"><img src="docs/readme/download-linux-en.png" height="48" alt="Download for Linux"></a>

<sub>Free and open source · 64-bit Windows 10 or later · Linux with Flatpak · <a href="CHANGELOG.md">What is new</a></sub>

<br>

<img src="docs/readme/steps-en.webp" width="100%" alt="1. Paste the link of your game. 2. Wait while it downloads, extracts and converts. 3. Copy the game to a USB drive. The app checks it.">

<br><br>

<img src="docs/screenshots/queue-en.jpg" width="100%" alt="The list of downloads, with the progress of each game">

</div>

## What it does

- **Downloads** from MediaFire, Pixeldrain, Internet Archive or a direct link, and goes on from where it was if it is cut.
- **Extracts** ZIP, 7z and RAR, also in parts or with a password.
- **Recognizes** the game and converts it if needed.
- **Copies** each file to its place on a FAT32 USB drive and reads it back to check it.

## Copy to USB

<img src="docs/screenshots/usb-en.jpg" width="100%" alt="Choosing the USB drive and the games">

Tick your games, see whether they fit and press Copy. Nothing on the drive is deleted or replaced. If you pull it out halfway, connect it and copy again: the games that were finished stay.

The app has a guide inside (F1), in English and Spanish.

## Install

**Windows.** Open `Polaris360-Setup.exe`. It brings everything it needs and does not ask for an administrator. The installer is not signed, so Windows may show a warning: choose **More info** and then **Run anyway**.

**Linux.** Open the `.flatpak` with your software center, or run:

```sh
flatpak install --user ./polaris360-x86_64.flatpak
```

<details>
<summary>Where are my downloads?</summary>

<br>

You can choose the folder in Settings. Until then they are here:

| | |
|---|---|
| Windows | `%LOCALAPPDATA%\polaris360\downloads` |
| Linux | `~/.var/app/io.github.gabialonso.polaris360/data/polaris360/downloads` |

Uninstalling on Windows keeps them. On Linux they are deleted if you delete the data of the app.

</details>

<details>
<summary>Add an “Open in Polaris360” link to your website</summary>

<br>

```html
<a href="polaris360:https://example.org/my-homebrew.7z">Open in Polaris360</a>
```

Polaris360 shows the site and the address, and downloads nothing until you accept.

</details>

<details>
<summary>Build it yourself</summary>

<br>

On Linux you need UDisks, Rust 1.99 or later, `aria2c`, 7-Zip (`7zz` or `7z`) and, if your 7-Zip does not read RAR, `unar`.

```sh
sudo dnf install rustup gcc aria2 7zip unar && rustup-init   # Fedora

cargo build --release
./target/release/polaris360       # the window
./target/release/polaris doctor   # the command line; checks the tools it needs
```

The packages are made by [`packaging/io.github.gabialonso.polaris360.yml`](packaging/io.github.gabialonso.polaris360.yml) (Flatpak) and [`packaging/windows.ps1`](packaging/windows.ps1) (Windows). To contribute, by hand or with an AI agent, start with [AGENTS.md](AGENTS.md).

</details>

> [!NOTE]
> Polaris360 is young. Copying is tested on every change, but not every game, cover or console has been tried.

## What it does not do

It does not search for games, host them or recommend sources, and it does not bypass captchas, waiting times or paid accounts. Use it with games you own.

## Thanks to

[AuroraAssetEditor](https://github.com/XboxUnity/AuroraAssetEditor) (cover format) · [iso2god-rs](https://github.com/iliazeus/iso2god-rs) (GOD conversion, [MIT](crates/xbox/LICENSE-iso2god)) · [aria2](https://aria2.github.io) (downloads) · [7-Zip](https://www.7-zip.org) (extraction) · [Selawik](https://github.com/microsoft/Selawik) (font, OFL) · [Free60](https://free60.org) (documentation)

<div align="center">
<br>
<sub>Licensed under <a href="LICENSE">GPL-3.0-only</a>. Not affiliated with or endorsed by Microsoft. Xbox and Xbox 360 are trademarks of Microsoft.</sub>
</div>
