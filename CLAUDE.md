# Polaris360

Rust desktop app: links → download → extract → convert → Aurora cover → USB.

## Rules
- Everything in the repository is in English: code, comments, messages, docs, commits.
- One phase at a time. The core comes first, with a CLI and tests. The UI (Slint) has no logic of its own.
- Do not guess formats (`.asset`, STFS, GOD): read the reference code and check against real files.
- Before adding a crate, check its version, maintenance and license. The project is GPL-3.0-only.
- Never format, delete or overwrite anything on a USB drive without confirmation.
- Never commit game files, covers, personal paths or real download links.
- Out of scope: bypassing captchas, waits or paid accounts; game catalogs or search.
- No Microsoft logos, sounds or images. The only Microsoft font is Selawik (OFL 1.1), bundled unmodified
  in `assets/fonts/selawik` with its license.

## Decisions
- `.asset` files come from `aurora-asset` and `aurora-image` (AuroraAssetEditor v2, pinned commit).
- `User/Import/<TitleID>/cover.png` is the second way to install a cover; not yet confirmed on a console.
- ISO → GOD uses `iso2god` as a library and always writes to a new folder. Directories are read with our
  own XDVDFS reader, because the one in `iso2god` stops at empty files. Images are not trimmed until a
  trimmed GOD has been confirmed on a console.
- Fedora's `7z` has no RAR support: RAR files are extracted with `unar`.

## Checks
- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets --locked -- -D warnings`
- `cargo test --workspace --locked`
- Use a temporary `XDG_DATA_HOME` to try the CLI without touching the real queue.
