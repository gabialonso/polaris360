# Polaris360: guide for AI agents and contributors

Read this first. It holds what the code alone does not tell you. [README.md](README.md) is for users, [docs/design.md](docs/design.md) for the interface, [CHANGELOG.md](CHANGELOG.md) for history. [HANDOFF.md](HANDOFF.md) says where the work stands and what comes next.

Polaris360 is a Rust desktop app that prepares the user's own Xbox 360 games for a modded console with the Aurora dashboard:
links → download → extract → detect → convert → cover → verified copy to a FAT32 USB drive.

## Rules

- Everything in the repository is in English: code, comments, docs, commits. The only exception is `README.es.md`, the Spanish version of `README.md`: change both together. The app speaks Spanish (default) and English. The CLI speaks Spanish.
- Comments are only dividers: a multi-line block with a title and what the section does at a high level, why it is so, and its known limits. No comments on single lines, inside functions or as loose paragraphs, and no divider with only a title. Names and structure explain the rest. Unsafe code states why it is sound in the divider of its section.
- Indentation is what `cargo fmt` gives for Rust and `slint-lsp format -i crates/ui/ui/*.slint` for Slint.
- It has to work before it looks good. Try the real window from end to end before calling something done.
- Do not guess formats (`.asset`, STFS, GOD): read the reference code and check against real files.
- Never format a drive. Never delete or overwrite anything on one.
- Never commit game files, real covers, personal paths, real download links, console keys or NAND dumps.
- Commits carry no `Co-Authored-By` or other attribution line.
- Before adding a crate, check its version, maintenance and license. The project is GPL-3.0-only.
- Out of scope: bypassing captchas, waits or paid accounts; game catalogs, search, or lists of sources. Web pages can offer links through `polaris360:`; the app ships with none.
- No Microsoft logos, sounds or images. The only Microsoft font is Selawik (OFL 1.1), unmodified and with its license.
- Interface: dark, flat, lime accent, very few options, clear to someone who has never used it. Mouse and keyboard, not gamepad. If the app can decide, do not add an option.
- Publishing a release and installing it need the owner's explicit approval. The owner prefers sensible defaults to a stream of questions, and images to HTML mockups.

## Map

| Crate | Does |
|---|---|
| `crates/resolvers` | Turns a link into files: MediaFire, Pixeldrain, Internet Archive, direct |
| `crates/download` | Runs `aria2c` and talks to it over JSON-RPC |
| `crates/extract` | ZIP and 7z with 7-Zip, RAR with `unar` or the official 7-Zip; always into a new folder, with safety checks |
| `crates/xbox` | Detects ISO, XEX, XBE, GOD, DLC; ISO → GOD or folder; own XDVDFS reader |
| `crates/aurora` | Builds Aurora covers (`.asset`) |
| `crates/usb` | Lists drives, mounts, ejects, verified copy |
| `crates/core` | SQLite queue; joins the steps above; decides where things go on the drive |
| `crates/cli` | Binary `polaris` |
| `crates/ui` | Binary `polaris360` (Slint) |

Inside `crates/ui/src`: `engine.rs` runs slow work on threads and publishes it in `Live`; a 500 ms timer in `lib.rs` reads `Live` and the queue; `games.rs` turns them into rows and errors into plain words (`friendly`); `table.rs` holds filters, sorting and selection; `link.rs` keeps one window and receives links; `i18n.rs` holds the language. The `.slint` files have no logic of their own.

Data lives in `$XDG_DATA_HOME/polaris360` (default `~/.local/share/polaris360`): `queue.db`, `queue.lock`, `covers/`, `downloads/`.

On the drive:

| Content | Destination |
|---|---|
| Folder with XEX or XBE | `Games/<name>` |
| GOD, DLC | `Content/0000000000000000/<TitleID>/<type>/<file>` |
| Cover | `Caratulas/<name> (<TitleID>)/GC<TitleID>.asset` |

## Decisions

- `.asset` files come from `aurora-asset` and `aurora-image` (AuroraAssetEditor v2, pinned commit).
- ISO → GOD uses `iso2god` as a library and always writes to a new folder. Directories are read with our own XDVDFS reader because the one in `iso2god` stops at empty files. Images are not trimmed until a trimmed GOD works on a console.
- Packages: a Flatpak for Linux (`packaging/*.yml`) and an `.exe` for Windows. No RPM, deb, snap or others.
- Drives come from UDisks over D-Bus, because a Flatpak sees neither devices nor `lsblk`.
- RAR: `unar` if it is there, otherwise 7-Zip. The Flatpak carries the official 7-Zip, which reads RAR; Fedora's does not.
- Flathub requires disclosing AI-generated code, and accepts neither AI-assisted manifests nor pull requests opened by an agent. An agent must not prepare or send that submission.
- USB copy: every file is written under a temporary name, flushed, read back from the drive, compared, then renamed without replacing. Small files go in batches and in order, because syncs and seeks are what slow flash drives down. Do not trade this safety for speed.
- The window opens before the covers are drawn. Never do slow work on the window thread.
- Texts: write English in the code with `@tr("…")` in Slint and `t("…")` or `fill("…{}…", …)` in Rust, and add neutral Spanish (`tú`, no voseo) to `crates/ui/locales/es/LC_MESSAGES/polaris-ui.po`. A test fails if one is missing. The same English text cannot have two translations.
- Slint's own `ScrollView` ignores the keyboard: use `Scroller` from `widgets.slint`.

## Work

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run --bin polaris360 -- --demo      # made-up games; touches no data
XDG_DATA_HOME=$(mktemp -d) cargo run --bin polaris360   # real app, empty queue
```

The tests need `aria2c`, 7-Zip and `unar`. Use invented games for tests and screenshots.

**Release** (after approval): set the version in `Cargo.toml` and `packaging/*.metainfo.xml`; date the changelog section; run `cargo update --workspace`; commit; push `main`; push the tag `vX.Y.Z`. CI builds the Flatpak and the installer, tries both, also with the emulated USB drive, and publishes them if everything passed.

## State

Works, with tests: the whole process, from links to a copy on a folder that stands for the drive.

Never confirmed on real hardware:
- Copy speed on a real USB drive, and a large game on one. A 34 MB copy to `Content` from the Flatpak worked (December 2026).
- Any game, GOD or cover opened on a console. Whether Aurora scans `Content` depends on its configured paths.
- `User/Import/<TitleID>/cover.png` as another way to install a cover (not implemented).
- A RAR made by WinRAR and a complete ISO.
- Clicking a `polaris360:` link in a real browser, and a screen reader.

Not built: automatic covers, cover editor, macOS.

### Windows

Published since 0.5.0. Tested only on Windows Server 2022 and 2025, never on Windows 10 or 11 themselves, nor with a real USB drive or a real game. `ci.yml` copies to a virtual FAT32 disk, which uses the same file system driver but another way to be found and ejected. `usb.yml` covers that part: `tests/usb` starts an evaluation Windows in QEMU, logs in a user who is not an administrator, and plugs in, pulls out and ejects an emulated USB drive. It downloads 10 GB, so it only runs when `crates/usb` or the test change, by hand, or before a release, which needs it to pass.

What differs from Linux:

- `usb/src/tree.rs` is shared; `tree/linux.rs` and `tree/windows.rs` hold how each system flushes, reads back and renames. On Windows, flushing the root folder of a FAT drive flushes the volume, and paths name the volume and not its letter.
- `usb/src/windows.rs` offers only USB drives and removable media, never the disk Windows runs from. Debug builds also offer virtual disks, for the tests.
- Archives with links are refused, and so are names that Windows reserves (`extract/src/system.rs`, `check_entries`).
- `aria2c` gets no signal: its downloads are paused, which saves their progress, and then it is killed.
- Without OpenGL 2, Slint draws the window by software.
- The installer (`packaging/windows.ps1` and `windows.iss`) carries the official aria2 and 7-Zip, installs for one user and registers `polaris360:` links. It is not signed, so SmartScreen will probably warn.

### UI tests

`tests/ui` operates the real window on Windows through UI Automation, in `ui-tests.yml`. `Trace.psm1` records the steps, `Harness.psm1` finds and presses elements, `demo.ps1` is the example and `installed.ps1` tries the installer in `ci.yml`. Every run leaves an artifact with `trace.json`, pictures before and after each step, and the tree of elements when one fails. Pictures show the whole desktop, never only the window. Find elements by `accessible-id`, or by role and name; never by coordinates.
