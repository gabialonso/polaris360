# Handoff

State on 28 December 2026, for whoever continues. Read [AGENTS.md](AGENTS.md) first: it holds the rules, the map, the decisions and the commands. Update or delete this file as things change.

## Where it is

- Latest version: **0.5.0**, a Flatpak for Linux and an installer for Windows, both in Releases. It is the first one for Windows.
- `main` holds everything.
- The Flatpak was tried on a real desktop: window, download, ZIP and RAR extraction, password prompt, `polaris360:` link, and a 34 MB copy to a real FAT32 USB drive.
- Windows was only tried in GitHub's virtual computers; AGENTS.md says [with what and what differs there](AGENTS.md#windows).

## Next

1. Windows 10 or 11 with a real USB drive and a real game or ISO. The owner has a computer for it but prefers that tests replace theirs where they can.
2. On Windows, choosing a cover picture has no test. Tests for links, permissions, `PATH_MAX` and Ctrl+C run only on Linux.
3. The installer is not signed, so SmartScreen will probably warn.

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
