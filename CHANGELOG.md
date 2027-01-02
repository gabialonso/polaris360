# Changelog

## [Unreleased]

## [0.5.1] — 2027-01-02

### Fixed
- Game updates (title updates) are no longer left out: they are listed and copied to the USB drive with the game.

## [0.5.0] — 2026-12-28

### Added
- **Windows 10 and 11**: an installer with aria2 and 7-Zip inside, which does not ask for an administrator. It does the same as on Linux: download, extract, convert, and copy to a FAT32 USB drive reading every file back. It also opens `polaris360:` links. It is not signed, so Windows may show a warning.

### Changed
- The README is in English and Spanish, with new pictures.

### Fixed
- Screen readers are told which section is selected.

## [0.4.0] — 2026-12-27

### Added
- **Flatpak** for any Linux distribution, with aria2 and 7-Zip inside. It replaces the RPM, which is no longer built. It keeps its own list of games and covers.

### Changed
- Folders with many small files copy to USB about 30% faster: they are written in larger batches, strictly in the order they have on the drive, and read back with half the requests. The progress bar follows the drive and cancelling takes less.
- Copying large files uses a quarter of the memory.
- Extracting many small archives no longer waits between steps.
- An open window no longer starts two programs every second to look at the drives and the free space.
- Drives are listed, mounted and ejected through UDisks, without `lsblk` or `udisksctl`. A USB drive that also holds LVM or RAID is no longer offered, because it may be the system disk.
- RAR files open with the official 7-Zip when `unar` is not installed.

## [0.3.2] — 2026-12-26

### Fixed
- An unknown error was shown in English when the app was in Spanish, and the number of parts of a file in Spanish when it was in English.
- Copy to USB was missing a space in the free space after copying.

## [0.3.1] — 2026-12-26

### Added
- **Language**: Settings → Language switches the app between Spanish (the default) and English. The texts are in English in the code; the Spanish is in `crates/ui/locales`.
- `polaris360:https://…` links, so that a web page can offer a file. Nothing is contacted until you accept.

### Changed
- The Spanish texts are neutral Spanish (`tú`), no longer voseo.
- Opening Polaris360 again calls the window that is already open.
- The window can be as small as 940x460, for laptops with a scaled screen. Questions appear one at a time so that the list stays in sight.
- Fields, tick boxes, the focus outline and the used space of the drive are easier to see. Only the main button is solid lime.
- The question before removing names every game that goes away. Esc cancels it.

### Fixed
- The window no longer freezes while it draws the covers, when it opens and after each copy.
- Downloads could pause saying that Polaris was open in another window when it was not.
- Remove in the menu of a row acted on the ticked games. It now removes that row, or all the ticked ones if it is ticked.
- Errors and the warning before closing during a copy were hidden in Settings and Guide.
- The warning before closing during a copy only appeared once. A later copy was cut without asking.
- A page that offers more than five links shows them all.
- The four steps of the empty list scroll instead of being cut.
- The guide scrolls and the list sorts from the keyboard. Screen readers no longer announce every change of speed.

## [0.3.0] — 2026-12-26

### Fixed
- The window follows the queue: progress, speed and errors appear on their own, and pasting links no longer freezes it.
- Copy to USB works. It used to look for a file named after the game and never found it. It now shows progress, can be cancelled, and resumes.
- Remove takes out the ticked download, not another one, and cancels it if it is running.
- Pause can be undone, and Retry actually downloads again, even when the server cannot resume.
- ISO conversion failures are reported, and the converted game replaces the ISO in the list.
- `recover()` is back to its earlier check. The 0.2.0 version read whole files into memory and left finished downloads without a hash stuck in an error.
- The help of `polaris` lists the commands that exist.

### Added
- RPM package for Fedora, with its dependencies, menu entry and icon; GitHub builds it on every push.
- Guide page (F1): the four steps, what each symbol means, and common questions. The empty list shows the steps too.
- An icon for each state, and icons on the buttons.
- Remove can also delete the downloaded files, after asking. The USB drive is never touched.
- New logo.
- Password field for protected archives; the password is never stored.
- Settings that are saved: download folder, simultaneous downloads, and ISO as GOD or as a folder.
- Covers from an image of yours, copied to `Caratulas` on the drive.
- Drives can be mounted and ejected from the window.

### Changed
- USB copy: small files are written and checked in batches, and large ones are read and written at the same time.
- Pausing and closing no longer wait about 3 s for aria2, which now writes to disk in larger blocks.
- The window follows the reference screens: no toolbar, paste field and main button above the list, quieter borders.

### Removed
- Placeholder covers, which were written next to the downloaded game.

## [0.2.0] — 2026-12-26

### Fixed
- **Critical: `recover()` marked files as `done` without verifying content** (crates/core/src/lib.rs). Now requires a stored hash (SHA-1/SHA-256) and verifies it against the file on disk before marking complete. Files without a hash stay `pending` and will be re-downloaded. Fixes links that appeared "Done" with no actual content, and Retry re-marking them as Done.
- **Added `verify_hash()`** to `Queue` — reads the file on disk and compares SHA-1/SHA-256 against the stored hash.
- **Made `File::id` public** and added `Queue::remove_file()` so the UI can remove queued files.
- **Spanish UI**: all user-visible strings hardcoded in Spanish (voseo: `Pegá`, `Elegí`, `Marcá`, etc.). The Slint bundled-translations mechanism did not work in this version.
- **CLI translated to Spanish**: all messages (`Done`, `Error`, `The queue is empty`, `Downloading`, `Extracting`, `Ready`, `USAGE`, etc.) now in Spanish.

### Added
- **UI actions connected**: `Pause`, `Remove`, `Copy to USB` now do something real instead of "not connected yet" notices.
- **`table_changed()` actually refreshes the screen** — group events now update the UI table in real time via `refresh_screen()`.
- **Placeholder cover generation** (crates/core/src/groups.rs): after detection, each detected game gets a placeholder cover image derived from its TitleID, saved via `aurora::make_cover()`.
- **ISO→GOD conversion connected** (crates/core/src/groups.rs): after detection, ISO games are automatically converted to GOD with `iso_to_god()`.
- **`case` field changed from `&'static [u8]` to `slint::Image`** — allows dynamic cover images in the UI.
- **`table::untick_all()`** added for clearing selection after actions.

### Changed
- **UI theme matches `docs/design.md` exactly**: background `#131713`, sidebar `#161a17`, panels `#1c211d`, borders `#2c342e`, text `#eef4e4`, accent lime `#b9ec2c`, errors `#ff8a75`.
- **Sidebar width**: fixed at 236px per the design (was 248px).
- **Workspace version**: bumped to `0.2.0`.

### Dependencies added
- `sha1`, `sha2` (workspace) — for hash verification in `recover()`.
- `image` (workspace) — for placeholder cover generation.
- `polaris-usb`, `polaris-xbox`, `polaris-aurora` — connected to the UI and core flow.

## [0.1.3] — 2026-12-26

### Fixed
- **Spanish UI**: removed the forced `LC_ALL=es_ES.UTF-8`/`LANG` override (the `es_ES.UTF-8` locale is not generated on this system, which caused errors). The bundled Spanish translation is now loaded via `slint::select_bundled_translation("es")` alone, which works regardless of system locales.

### Changed
- **UI theme ("Glowstick")**: bright lime accent (`#b9ec2c`) on near-black backgrounds (`#000000` window, `#0a0a0a` bar, `#111111` panels), replacing the previous sober dark-green palette.
- **Desktop entry**: dropped `LC_ALL` from the `Exec` line since the UI language is now forced from code.

## [0.1.1] — 2026-12-26

### Fixed
- **Wayland/X11 window backend**: the Slint UI now explicitly selects the winit platform backend with Wayland and X11 support, so the application window opens on Wayland desktops (KDE, GNOME, Sway, etc.) as well as under XWayland. Previously the app failed with `No default Slint platform was selected`.

### Added
- **Desktop entry**: `polaris360.desktop` so the app can be launched from the application menu. It runs with `LC_ALL=es_ES.UTF-8`.
- **Spanish (es) translation**: user-visible strings are marked with `@tr()` and bundled as a Spanish translation. The UI defaults to Spanish.
- **Changelog**: this file.

### Changed
- **UI theme**: toned down the bright lime green accent to a more sober dark-green/gray palette (`#7a9a6e` accent, `#0c140e` window, etc.) so the interface is less overwhelming.
- **Workspace version**: bumped to `0.1.1`.

[0.1.1]: https://github.com/gabialonso/polaris360/compare/v0.1.0...v0.1.1
