# Handoff

State on 27 December 2026, for whoever continues. Read [AGENTS.md](AGENTS.md) first: it holds the rules, the map, the decisions and the commands. Update or delete this file as things change.

## Where it is

- Latest version: **0.4.0**, Linux only, as a Flatpak in Releases. The RPM was dropped; 0.3.2 was the last one.
- `main` holds everything. There are no pending branches or unpublished work.
- The Flatpak was tried on a real desktop: window, download, ZIP and RAR extraction, password prompt, `polaris360:` link, and a 34 MB copy to a real FAT32 USB drive.

## Next: Windows

The owner wants a Windows version, delivered as an `.exe`. Nothing has been written for it. AGENTS.md lists [what to replace and in which order](AGENTS.md#windows). To begin:

1. Add a `windows-latest` job to `.github/workflows/ci.yml` that builds and tests only `polaris-xbox`, `polaris-aurora` and `polaris-resolvers`. Add crates to it as they are ported.
2. Keep one public function per task and put each system behind `cfg` inside its crate, as `crates/ui/src/portal.rs` does. Do not add a layer of traits for it.
3. In `crates/extract`, RAR already works with only the official 7-Zip. Windows can carry `7zz.exe` or `7z.exe`; the code looks for a file named exactly `7zz` in `PATH`, which has to change there.
4. The copy to USB is the delicate part. Nothing in it may overwrite, and every file has to be read back from the drive, not from memory. It needs a real Windows computer and a disposable USB drive.
5. Without a paid code signing certificate, SmartScreen will probably warn about the installer. Tell the owner before deciding anything.

## Later, if the owner asks

- Trying games and covers on the console. The owner will do it; do not assume or write down a result.
- Automatic covers.
- Flathub. The owner has to write and send that submission: see the decision in AGENTS.md.

## Worth knowing

- Run `cargo test -p polaris-extract` also with a `PATH` that has the official `7zz` and no `unar`, as in the Flatpak. That found a dangerous hard link that the normal run did not.
- Copy tests can pass on one computer and fail on a slower one: a failure injected by count lands in another step. Wait for GitHub before calling a change done.
- Inside the Flatpak, `XDG_DATA_HOME` cannot be changed from outside: tests there write to the app's real data in `~/.var/app/io.github.gabialonso.polaris360`.
- `polaris360 --demo` shows made-up games without opening the queue. Use it for screenshots.
- The Flatpak recipe and the `flatpak` job share the runtime version (26.08) and have to change together. aria2 and 7-Zip are pinned with their checksums.
- Talk to the owner in Spanish, briefly and without jargon. Ask before publishing, installing, or writing to their USB drive.
