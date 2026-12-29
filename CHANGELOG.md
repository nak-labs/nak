## Unreleased

### Fixed

- `Tab` continues from the same place after the focused control is disabled or removed

## v0.3.0 (2026-12-30)

### Added

- **Find in page** (`Ctrl+F` and `Ctrl+Shift+F`) searches pages, long lists, and closed sections, with scrollbar marks
- **Theme for apps** in `about:settings` (off by default) recolors apps for readability, with a context-menu opt-out
- **Edit colors** in DevTools opens a live theme editor beside an app, with **Paste Rust code**
- **Restart** button on `about:updates` restarts `nak` with the same options after an update
- **File and line of a crash** in banners, `Console`, and `nak-pack symbolize` (existing apps see [Your First App](docs/01-first-app.md))
- **mdBook includes** (`{{#include}}` and `{{#rustdoc_include}}`) work in local pages and packed sites
- **`Ui::request_search`**, **`Frame::user_palette`**, and **`Palette` color helpers** (`toward_text`, `readable_on`, `readable_text_on`) for apps
- **Live catalog reload** in `nakd` via Enter, `SIGHUP`, or `Server::reload_catalog` updates served apps without dropping connections
- **`nakd` logs and status** add timestamps, severities, file warnings, `--log-requests`, rejection addresses, and `s` or `SIGUSR1` status lines
- **`nak/1` protocol specification** in [docs/nak-1-protocol.md](docs/nak-1-protocol.md), with room for additions that `v0.1.0` and `v0.2.0` refuse

### Changed

- Title bar follows the `nak` theme, and `about:settings` rows show one description with tooltips
- Progressive JPEGs decode in 22% to 29% less time, and most other JPEGs in 11% to 18% less
- Largest color JPEG drops from 53 megapixels to 51 (progressive) and 33 (separate color scans)
- Markdown pages after the first open about 10 ms faster (down from 12 ms)
- Building `nak`, `nakd`, `nak-pack`, or apps requires Rust 1.101, and release builds omit local machine paths
- `nakd` exits cleanly on `SIGTERM` without a terminal, and `Server::wait` now takes `&self`
- Skipped file notices in `Site::notices` and `Server::reload_catalog` start with `warning: `

### Fixed

- Dragging a window up from below the screen on Windows no longer lags behind the pointer
- JPEGs with very large color profiles or extended metadata display properly
- `about:themes` keeps the `nak` draft when switching to **Palette for an app**
- `nakd` keeps serving when stdout is closed, full, or failing to write

## v0.2.0 (2026-12-20)

### Markdown Viewer

- Opens `.md` and `.markdown` files with HTML tags, tables, sticky headers, links, inline pictures, and live reload on disk change (`nak` appears under Open with on Windows and Linux)
- Supports folders with `SUMMARY.md` or a generated sidebar menu, with mixed app and document catalogs
- `nak-pack pack` builds signed single-file sites from Markdown pages and linked assets, and `nakd` serves newer-ABI apps so clients know when to update

### Themes & Theme Editor

- Built-in themes, plus custom `.theme` files under `<data folder>/themes/`
- `about:themes` editor with live window preview, contrast warnings, drafts, and undo/redo

### Added

- **Context menus** for `nak` pages, tabs, the address bar, and guest apps (`Shift+F10` and `Menu` included)
- **Color picker** (`ui.color_picker`) and **form states** (`ui.label_for`, disabled, read-only, invalid)
- **Inline paragraphs** with links, bold, code, pictures, headings, page roles, and physical horizontal alignment
- **Mines** full-stack example game with server-tracked best times and right-click flagging, with a card beside `DOOM` on the home page
- **Extras:** `Ctrl+T` opens beside the active tab, `http://` links open in the system browser, `Query::take_changed`, `Style::selects_on_focus`, `TOGGLE_KNOB_SIZE`, and `--with-bars` / `--theme` on `nak --screenshot`

### Changed

- **ABI 2** (`v0.1.0` apps keep running) and a uniform 160 M instruction limit per render
- **Host-owned sliders** (`ui.slider` and `ui.slider_steps` emit `EVENT_VALUE_CHANGED`, `frame.find_changed_value` replaces `frame.update_slider*` and the four `slider_*_from_*` helpers)
- **Theme-aware defaults** (`Palette` rename with separate accent colors, `Palette::GRAY` and `Palette::LIGHT` as default frame palette, `--screenshot` follows active theme mode, `Ui<'p, S>` palette lifetime)
- **UI polish** on disabled primary buttons, toggles, checkboxes, radios, choice group borders (`palette.border` on `ui.style_choice_group`), and cut-text tooltips
- **Tighter SDK** (`ui.span`, `style_alt`, `title_copy`, and `read_input_text` removed, `icon_text`, `option_id`, and `select_list_id` no longer re-exported from `nak-sdk`, `TextInputBuffer` gains `as_str` and `set`, modal backdrop emits `is_dismissed`, `PointerEvent::button` bitmask, Reload keeps scroll, bare `name.md` refused)

### Fixed

- Word wrap keeps the last fitting word on the line and trims trailing spaces
- Tabs render as four spaces, carriage returns have zero width, and `\r\n` acts as a single line break across layout, caret movement, selection, and copy

## v0.1.0 (2026-12-15)

### Added

- Native desktop client for signed .nak apps, with tabs, split panes and a renderer that draws the whole window in one Vulkan draw call
- Memory-isolated RISC-V sandbox with an x86_64 JIT and an instruction budget per frame
- nak:// networking over QUIC and TCP with publisher key pinning and key rotation
- Built-in Home, Settings, Updates, Shortcuts and Licenses pages, and an F12 DevTools overlay
- Signed in-app updates from GitHub Releases

## v0.0.1 (2026-12-15)

### Added

- Initial signed release build for Windows and Linux to verify the release pipeline and in-app updates ahead of v0.1.0
