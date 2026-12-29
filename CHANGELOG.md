## v0.3.0 (2026-12-30)

### Added

- **File and line of a crash** in the crash banner, the `Console`, and `nak-pack symbolize` for a panic, a bad pointer, or an endless loop, with every caller listed and the line of the app named when the crash happens inside the SDK. `nak-pack build` writes them into the `.sym`. Existing apps need the settings of [Your First App](docs/01-first-app.md) in `.cargo/config.toml` and `Cargo.toml`, which change the size of most `.nak` files by less than 2%
- **Find in page** (`Ctrl+F`, or `Ctrl+Shift+F`, with `F3`/`Ctrl+G` and `Alt+C` for `Match case`) in every page and app, ignoring accents and capitals, matching across bold runs and links, finding rows of long lists outside the screen and text inside closed `ui.disclosure` and `<details>` sections (`Enter` opens the section and goes to the word), marking matches along the scrollbar, and keeping the active match selected after `Esc`
- **`Ui::request_search`** so an app with its own search can handle `Ctrl+F`, while `Ctrl+Shift+F` still opens the `nak` find bar
- **Restart** button on `about:updates` after an update, which starts the new version with the same options and closes the tabs of that window
- **Theme for apps** in `about:settings` (off by default) to recolor apps with a chosen theme while keeping text readable and pictures unchanged, plus **Keep the colors of this app** in an app's right-click menu
- **Edit colors** in the `Elements` tab of DevTools, opening the theme editor beside a running app so each change shows live, plus **Paste Rust code** in the editor to start from a `Palette` copied from source
- **`Frame::user_palette`** so an app can paint directly with the **Theme for apps** colors without Host recoloring
- **mdBook includes** in local pages and packed sites, expanding `{{#include}}` and `{{#rustdoc_include}}` directives (with live reload on save for local pages) and opening or packing a book's `src` directory directly with `nak my-book` and `nak-pack pack my-book`
- **Color helpers on `Palette`** (`toward_text`, `readable_on`, and `readable_text_on`) to derive shades and adjust app colors for readability on both dark and light palettes
- **Live catalog reload in `nakd`** via Enter in its terminal, `SIGHUP` on Linux and macOS, or `Server::reload_catalog`, serving updated `.nak` files without dropping open connections
- **Timestamps and severities in `nakd` logs**, with UTC timestamps, systemd journal priority prefixes (`journalctl -u nakd -p warning`), and separate failure warnings per route, static file, and upstream
- **Static file warnings in `nakd`** when a served file or folder lacks permission, fails to open or read, or shrinks while being served
- **On-demand status line in `nakd`** via `s` and Enter in a terminal or `SIGUSR1` on Linux and macOS, reporting uptime, apps, connections, memory, worker/file/upstream slots, waiting gates, and total requests and bytes sent
- **Top client addresses in `nakd` connection rejection summaries**, attributing proven peers (and IPv6 `/56` prefixes) responsible for at least one eighth of rejections
- **Specification of the `nak/1` protocol** in [docs/nak-1-protocol.md](docs/nak-1-protocol.md) for independent clients and servers
- **Room for additions in `nak/1`**, where a client ignores an unknown non-critical extension of a server certificate, `nakd` resets a request with an unknown operation or flag and keeps the connection, and both skip optional TCP frames (`v0.1.0` and `v0.2.0` refuse all three)
- **Per-request logging in `nakd`** via `--log-requests` or `ServeOptions::log_requests` (off by default), recording client address, transport, app, query-stripped path, result, bytes, and phase timings up to 200 lines per second

### Changed

- Building `nak`, `nakd`, `nak-pack`, or an app needs Rust 1.101, and `cargo build --release` keeps the folders of your machine out of the programs
- `Server::wait` takes `&self`, so a server in an `Arc` can reload from another thread
- `SIGTERM` shuts `nakd` down cleanly when running without a terminal, printing the pending summary, returning from `nakd::run`, and exiting with code 0
- The title bar of the window is dark or light with the theme of `nak`, whatever the system uses
- Rows of `about:settings` keep one description each, and a tooltip on an option explains what it does
- Markdown pages after the first one in a run open about 10 ms faster (down from 12 ms), since the embedded viewer is translated to machine code once per run
- Skipped file notices in `Site::notices` and `Server::reload_catalog` start with `warning: `
- Progressive JPEG pictures decode in 22% to 29% less time and most other JPEG pictures in 11% to 18% less
- The largest color JPEG that opens is 51 megapixels when progressive and 33 when each color has a separate scan (both down from 53)

### Fixed

- A JPEG with a very large color profile or extended metadata shows its picture
- A theme draft in `about:themes` keeps its colors for `nak` when switching to **Palette for an app**, which now uses its own separate draft file
- `nakd` keeps serving when stdout is closed, full, or failing to write
- On Windows, dragging a window up from below the bottom edge of the screen no longer lags behind the pointer (most noticeable on GPUs without `MAILBOX`, such as integrated AMD graphics)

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
