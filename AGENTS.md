# Polaris360: guide for AI agents and contributors

Read this first. It holds what the code alone does not tell you. [README.md](README.md) is for users, [docs/design.md](docs/design.md) for the interface, [CHANGELOG.md](CHANGELOG.md) for history. [HANDOFF.md](HANDOFF.md) says where the work stands and what comes next.

Polaris360 is a Rust desktop app that prepares the user's own Xbox 360 games for a modded console with the Aurora dashboard:
links → download → extract → detect → convert → cover → verified copy to a FAT32 USB drive.

## Rules

- Everything in the repository is in English: code, comments, docs, commits. The app speaks Spanish (default) and English. The CLI speaks Spanish.
- It has to work before it looks good. Try the real window from end to end before calling something done.
- Do not guess formats (`.asset`, STFS, GOD): read the reference code and check against real files.
- Never format a drive. Never delete or overwrite anything on one.
- Never commit game files, real covers, personal paths, real download links, console keys or NAND dumps.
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

**Release** (after approval): set the version in `Cargo.toml` and `packaging/*.metainfo.xml`; date the changelog section; run `cargo update --workspace`; commit; push `main`; push the tag `vX.Y.Z`. CI builds the Flatpak and publishes the release.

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

**The app does not compile on Windows yet.** `xbox`, `aurora` and `resolvers` do: the `windows` job in CI builds and tests them. The other crates use `std::os::unix` or `nix` without a `cfg`. What is left to replace:

| Where | Linux only | On Windows |
|---|---|---|
| `usb/src/tree.rs` | `syncfs`, `sync_file_range`, `renameat2`, `/proc/self/fd`, `posix_fadvise` | Write-through or `FlushFileBuffers`, unbuffered read-back, rename that fails if the target exists |
| `usb/src/lib.rs` | UDisks over D-Bus | Volume and SetupAPI calls: only removable FAT32 volumes, never the system disk |
| `extract` | Unix permissions, `statvfs`, paths as bytes | `GetDiskFreeSpaceExW`; also reject reserved names, `:` and trailing dots |
| `core` | `/proc/thread-self`, `kill`, file modes, `XDG_DATA_HOME` | Job objects to stop child programs, `%LOCALAPPDATA%` |
| `download` | `kill`, `/dev/urandom`, `os::unix` | Child handle, a random source such as `getrandom` |
| `core/src/copy.rs` | `FileExt::read_exact_at` | `FileExt::seek_read` (it moves the cursor), as in `xbox/src/xdvdfs.rs` |
| `ui` | Portal file chooser, D-Bus single window and links, `xdg-open` | Native dialog, named pipe or mutex, link scheme in the registry, `ShellExecute` |
| `cli` | `/dev/tty`, `stty` | Console API |
| Packaging | Flatpak | Installer that brings `aria2c` and 7-Zip (the official one also reads RAR) |

Suggested order: `extract`, `download`, `core` and `cli`, adding each one to the `windows` job; then `usb`, with tests on a disposable drive; the window last. Keep Linux green in every step.

Until then, develop on Windows inside WSL2 (not tried yet). WSL2 does not see USB drives by itself.
