# Handoff

State on 27 December 2026, for whoever continues. Read [AGENTS.md](AGENTS.md) first: it holds the rules, the map, the decisions and the commands. Update or delete this file as things change.

## Where it is

- Latest version: **0.4.0**, Linux only, as a Flatpak in Releases. The RPM was dropped; 0.3.2 was the last one.
- `main` is Linux as released, plus the first part of Windows. The rest of Windows is on the `windows` branch. What came after 0.4.0 is not released yet.
- The Flatpak was tried on a real desktop: window, download, ZIP and RAR extraction, password prompt, `polaris360:` link, and a 34 MB copy to a real FAT32 USB drive.

## Next: Windows

The owner wants the next release to carry the Windows `.exe`. On the `windows` branch the copy, the window and the installer work; AGENTS.md lists [what differs there](AGENTS.md#windows). To go on:

1. Check that a drive Windows sees as USB is found and ejected, by a user who is not an administrator. The virtual disk of CI does not show it. The owner has a Windows computer but prefers that tests replace theirs where they can.
2. Then the README, the changelog and the release, with the owner's approval.
3. Tests for links, permissions, `PATH_MAX` and Ctrl+C run only on Linux.
4. No real game or ISO has been tried on Windows, only made-up ones.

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
