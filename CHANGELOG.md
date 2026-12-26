# Changelog

## [0.1.2] — 2026-12-26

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

[0.1.1]: https://github.com/galonso/forja360/compare/v0.1.0...v0.1.1
