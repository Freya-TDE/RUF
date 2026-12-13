# Changelog

All notable changes to RUF (`ruf`) and RNCL (`rncl`). Both crates share one version.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), versions follow
[Semantic Versioning](https://semver.org/). Releases are on [crates.io](https://crates.io/crates/ruf),
the API documentation on [docs.rs](https://docs.rs/ruf).

*Alle wichtigen Änderungen an RUF und RNCL, neueste Version oben. Die Einträge sind englisch wie die
Commit-Messages; Erklärungen auf Deutsch stehen in der Doku unter `docs/`.*

## [0.4.5] – 2026-12-13

### Added
- `RnclTable`: reorder rows by dragging (`set_reorderable`, `on_row_moved`; `Widget::set_table_reorderable`,
  `on_table_row_moved`, `simulate_table_row_move`). A line shows where the row lands; works only without
  sorting. The table moves the row, reports it, then selects it. Example `positions` (item list with
  move up/down buttons).

## [0.4.4] – 2026-12-13

### Added
- `RnclTable` (`WidgetKind::Table`, GTK `GtkColumnView`): virtualized table for long lists. Columns with
  title, width, minimum width, alignment and stretch; rows with an id (selection and events follow the id
  across reloads and sorting, scroll position is kept). Sorting by header click with an arrow, done in the
  core per column kind (`SortKind::Text` in German order with natural numbers, `Number`, `Date`) or by a
  separate sort key per cell (`Row::sort_key`). Selection and activation (double click, Enter), selection by
  code, type-ahead, row colour, context menu. New types `Column`, `Row`, `Align`, `SortKind`, `SortOrder`;
  example `table`.

## [0.4.3] – 2026-12-06

### Added
- Window arranging API: visible window frame without the invisible shadow (`frame`/`set_frame`), work area
  of the window's screen (`work_area`), maximizable on/off (`set_maximizable`), maximize requests for own
  arrangements (`on_maximize_requested`), window shadow on/off (`set_shadow`).

### Changed
- macOS: the green title bar button zooms instead of switching to full screen.
- A tab dropped in the tab bar behind the last tab moves to the end instead of staying put.

### Fixed
- Windows: GTK's own title bar is counted into the default window size before the window is shown
  (windows shrank by 39 px at every restart).

## [0.4.2] – 2026-11-28

### Added
- Tabs can be reordered by dragging (`on_tab_moved`, `move_tab`).

### Changed
- RNCL: component and property descriptions and palette categories in English (Display, Input), also the
  common properties in `ruf::component`.
- Skills (`ruf-app`, `ruf-backend`, `rncl-component`) and the GTK init error message in English.

### Fixed
- macOS: the program registers with AppKit after `gtk::init` (on macOS 27 it never got the focus without
  `GtkApplication`); menu shortcuts use the Command key.
- Windows/macOS: windows learn the offset between requested and allocated content size and add it to
  every size request (windows lost the 39 px title bar at every start).
- No snap-back animation after a tab drag without a target; the drag icon no longer stays on screen
  (Windows 11).

## [0.4.1] – 2026-11-28 (on crates.io, no Git tag)

### Fixed
- Content sizes are ignored while a menu of the menu bar is open (on Windows the smaller window height was
  saved on File > Quit).

## [0.4.0] – 2026-11-25

### Added
- `ruf::i18n`: texts per language as TOML, `tr!` macro, English fallback, system language (taken over from
  the CT-Editor, for all RUF programs).

## [0.3.5] – 2026-11-25

### Fixed
- Windows with a menu bar keep their height across restarts.
- Positions are also sent as `_NET_MOVERESIZE_WINDOW` (KWin under XWayland kept windows inside a too small
  work area).

## [0.3.4] – 2026-11-25

### Fixed
- Windows no longer slide down by their frame when resized on X11.

## [0.3.3] – 2026-11-25

### Added
- `Application::on_color_scheme_changed`.

### Fixed
- A fixed light/dark choice switches to Adwaita (KDE's Breeze ignored it), "System" resets the theme.
- Window positions on X11 include the window frame (`_NET_FRAME_EXTENTS`).
- "Dragged out into nothing" is detected from the end of the drag (XWayland reported another reason).

## [0.3.2] – 2026-11-20

### Added
- Tab view: close button and middle click (`on_tab_close_requested`), tabs dragged out are reported
  (`on_tab_detach_requested`).

### Changed
- Drag and drop uses an own content type instead of text, so other programs no longer accept internal
  drags; the drag icon is a still image of the widget.

### Fixed
- The combo box keeps the cursor when its text is set unchanged.
- `bundle-windows.sh`: programs without MSYS2 DLLs (helpers) are allowed; `pipefail` aborted silently.

## [0.3.1] – 2026-11-17

### Fixed
- The program name is set from the executable, so `WM_CLASS` / the Wayland app id match the `.desktop`
  file.

## [0.3.0] – 2026-11-17

### Added
- Widgets `Image` and `ImageGallery`; RNCL components `RnclImageBox` and `RnclImageScrollBox`.
- Canvas images with gamma and opacity (`Image::with_tone`).
- `PropertyError::InvalidValue`.

## [0.2.1] – 2026-11-16

### Fixed
- The editable combo box shows its drop-down arrow.

## [0.2.0] – 2026-11-15

First release on crates.io.

- GTK 4 backend on Linux, Windows and macOS (the earlier Win32, Cocoa and Qt backends were removed); the
  `Backend` trait stays.
- Widgets for an IDE: canvas, tree view, menus and tool bars, file dialogs, tab views, code editor with
  GtkSourceView 5 (folding, marks, breakpoints and execution line), context menus, combo boxes with
  tooltips per entry.
- Window positions set and read natively (Windows `SetWindowPos`, macOS `NSWindow`, X11), anchors,
  drag and drop between widgets and windows.
- RNCL: component library on top of RUF with property descriptors.
- Automatic dialog answers for headless tests; skills in the open Agent Skills format
  (`.agents/skills`).

[0.4.5]: https://github.com/Freya-TDE/RUF/compare/v0.4.4...v0.4.5
[0.4.4]: https://github.com/Freya-TDE/RUF/compare/v0.4.3...v0.4.4
[0.4.3]: https://github.com/Freya-TDE/RUF/compare/v0.4.2...v0.4.3
[0.4.2]: https://github.com/Freya-TDE/RUF/compare/v0.4.0...v0.4.2
[0.4.1]: https://crates.io/crates/ruf/0.4.1
[0.4.0]: https://github.com/Freya-TDE/RUF/compare/v0.3.5...v0.4.0
[0.3.5]: https://github.com/Freya-TDE/RUF/compare/v0.3.4...v0.3.5
[0.3.4]: https://github.com/Freya-TDE/RUF/compare/v0.3.3...v0.3.4
[0.3.3]: https://github.com/Freya-TDE/RUF/compare/v0.3.2...v0.3.3
[0.3.2]: https://github.com/Freya-TDE/RUF/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/Freya-TDE/RUF/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/Freya-TDE/RUF/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/Freya-TDE/RUF/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/Freya-TDE/RUF/releases/tag/v0.2.0
