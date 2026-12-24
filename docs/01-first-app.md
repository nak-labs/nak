# 1. Your First App

A NAK app (a **guest**) is a `#![no_std]` 32-bit RISC-V (`rv32im`) binary signed with an Ed25519 key. Between events a guest stays idle: the client (`nak`) invokes your `render()` function only when something the guest cares about happens, then runs its native layout and Vulkan renderer on the emitted UI tree.

## Prerequisites

Install the RISC-V target once and generate a local development signing key:

```bash
rustup target add riscv32im-unknown-none-elf
cargo run --release -p nak-pack -- keygen dev.key
```

## Minimal App

Copy `guests/hello` to `guests/<name>`, set `name = "<name>"` in its `Cargo.toml` (the package name feeds the manifest `app_id`), and add `"<name>"` to `members` in `guests/Cargo.toml`. For a standalone crate outside `guests/`, start from [`nak-template-rust`](https://github.com/nak-labs/nak-template-rust), or add `nak-sdk = "0.2"` (or a `path` dependency inside a local checkout) with the two files below.

`.cargo/config.toml`, where the four settings after `link.x` keep the line and the callers of every crash:

```toml
[build]
target = "riscv32im-unknown-none-elf"

[target.riscv32im-unknown-none-elf]
rustflags = [
    "-C", "link-arg=-Tlink.x",
    "-C", "force-unwind-tables=yes",
    "-C", "llvm-args=-enable-tail-merge=false",
    "-C", "llvm-args=-tail-dup-placement=false",
    "-C", "llvm-args=-enable-machine-outliner=never",
    "-C", "llvm-args=-max-store-memset=16",
    "-C", "llvm-args=-max-store-memcpy=16",
]
```

The release profile in `Cargo.toml`:

```toml
[profile.release]
opt-level = 3
lto = "fat"
codegen-units = 1
panic = "abort"
debug = "line-tables-only"
```

```rust
#![no_std]
#![no_main]

use nak_sdk::{Frame, Style, Ui, Variant, id, nak_main};

const ADD: u64 = id("add");

struct App {
    clicks: u32,
}

fn render(frame: &Frame, ui: &mut Ui, app: &mut App) {
    // Use the app theme picked in Settings, if any.
    if let Some(palette) = frame.user_palette() {
        ui.palette = palette;
    }

    // 1. Read frame input and update persistent state.
    if frame.clicked_id() == ADD {
        app.clicks += 1;
    }

    // 2. Emit the full UI tree from the updated state.
    let palette = ui.palette;
    ui.container(Style::new().pad(24).gap(12).bg(palette.bg), |ui| {
        ui.button(ADD, "Add", Variant::Primary);
        ui.label(("Clicks: ", app.clicks));
    });
}

nak_main!(render, state: App = App { clicks: 0 }, title = "Counter");
```

Build, sign, and open the app from the repository root:

```bash
cargo run --release -p nak-pack -- build guests/<name> --key dev.key --out <name>.nak
cargo run --release -p nak-host -- <name>.nak
```

`nak-pack build` runs `cargo build --release --target riscv32im-unknown-none-elf`, signs the ELF into `<name>.nak`, and writes a matching `<name>.sym` next to it with the functions and source lines of the app. The line it prints ends in `with line numbers`, or in `without line numbers` when the `debug` setting is missing.

## Mental Model: `frame`, `ui`, and `App`

Every `render(frame, ui, app)` call runs top to bottom in three steps:

1. **First-frame setup (optional):** check `if frame.is_first_frame()` to run one-time defaults or persistent heap allocations. Keep `App`'s initial value all zeros in `nak_main!` (see [Memory Layout](#memory-layout)).
2. **Read `frame`, mutate `app`:** reading `frame` (`clicked_id`, `pressed_id`, `submitted_id`, `focused_id`, `is_dismissed`, `events`, `find_watch`) is free and does not trigger extra wakes.
3. **Emit into `ui`:** build the UI tree and make any requests (`ui.title`, `ui.request_redraw`, `ui.request_focus`, `ui.viewport_width`, `ui.is_hovered`). Queries on `ui` tell the Host when to wake `render()` again.

## Memory Layout

![Guest memory layout with the regions of the 4 GiB address space and the parts of the Frame Arena](assets/memory-layout.png)

- **`.text` and `.rodata`:** compiled code and constants, string literals included. Mapped read-only by the sandbox. A `&str` literal stays valid for the whole life of the app.
- **`.data` and `.bss`:** the `App` struct and every `static`, which keep their values from frame to frame. `.data` holds non-zero initial values and is stored in the `.nak` file. `.bss` holds zero-initialized values and is omitted from the file, so an all-zero initial `App` keeps the `.nak` small even with large arrays or `TextBuffer`s.
- **Frame Arena:** rebuilt for every `render()`. The client writes the frame input into `FrameContext` at the start and into the input region at the end. `render()` writes UI elements upward from the start, and texts and styles downward from the input region. When the two meet, `ui.has_overflowed()` turns true and the rest of the frame is dropped. Its contents do not survive to the next frame, so `App` must not hold a reference into it.
- **`.heap`:** buffers that outlive a frame and are too large for `App`, such as a pixel canvas from `heap_alloc_slice`. Allocations are not freed, so allocate once and keep the slice in `App`. `nak_sdk::net` handles also take their receive buffers from here (32 KiB each, 64 KiB for a `Stream`).
- **Call stack:** the local variables of `render()` and the functions it calls. It starts at `0xFFFE_0000` and grows toward lower addresses. Exceeding `stack_size` hits the guard below and halts the app, so large local arrays belong in `App` or on the heap.
- **Guards:** unmapped gaps around every writable region and at both ends of the address space. Any access immediately halts the app and reports the fault in the pane, catching null pointers and stack overflows cleanly.

Two practical rules follow from this layout:

- **Text lifetimes:** `ui.text` and `ui.image_path` store only the address of a `&str`, and the Host reads the bytes after `render()` returns. String literals, `static`s, and `&TextBuffer` fields in `App` work directly. Numbers, `char`, `format_args!`, and tuples like `("Clicks: ", app.clicks)` are copied into the Frame Arena automatically. For temporary stack slices, use `ui.text_copy`. `ui.title` and link targets copy their text.
- **Settings in `nak_main!`:** override `frame_arena_size`, `heap_size`, `stack_size`, `title`, `description`, `app_version`, `prefetch_route`, and `prefers_app_mode` as trailing arguments to `nak_main!`. With `prefers_app_mode = true` a `.nak` file or a local app folder opened from the disk opens as a program without the bars of nak, and a link to it still opens in a tab. `nak --app <address>` opens any app that way.

## Debugging

- **DevTools (`F12`):** inspect live Frame Arena usage, configured heap size, per-frame instruction counts (`Performance` and `Memory`), layout boxes (`Elements`), network requests (`Network`), and logs (`Console`).
- **Logging:** call `nak_sdk::log::info` / `warn` / `error` (a `&str` or a tuple such as `("loaded ", count)`, without pulling `core::fmt`) or the `nak_sdk::info!` / `warn!` / `error!` macros. Pass `nak --log-stderr app.nak` to mirror `Console` lines to stderr.
- **Crashes:** a panic, a bad pointer, and an endless loop stop the app with a banner that names the function, file, and line, such as `crash::unwrap_missing_value at crash/src/main.rs:40`. The `Console` lists every caller. When the crash happens inside `nak-sdk` or `nak-ui`, the banner names the line of your app that called it.
- **Crash symbols:** the names and lines come from `<name>.sym` beside `<name>.nak`, on disk or on the server. Its paths start at the crate folder (`my-app/src/main.rs`), without the folders above it. To keep function names and lines private, publish only the `.nak`, and run `nak-pack symbolize <name>.nak <pc>` with the addresses of a crash banner to print functions, files, and lines. `nak-pack verify <name>.nak` checks the signature and the `.sym` hash.

## Guest Limits

| Resource | Default | Hard Limit | Notes |
| :--- | :--- | :--- | :--- |
| Instruction fuel | as used | 160,000,000 / frame | Exceeding fuel stops the app cleanly with a banner. Three frames in a row of at least 31,500,000, each within a second of the one before it, pause the app behind a banner with a Resume button. |
| Frame Arena | 1 MiB | 64 KiB to 16 MiB | Check `ui.has_overflowed()` to break early in large loops. |
| Persistent `.heap` | 1 MiB | up to 64 MiB | Bump-allocated, persists across frames. |
| Call stack | 256 KiB | up to 4 MiB | Guard-paged at both ends. |
| Code + `.rodata` / `.data` + `.bss` | as built | 16 MiB / 4 MiB | Verified at pack and load time. |
| Guest ABI types | integer logical px | integer-only | `f32`/`f64` stay out of `nak-abi` structs. |
| Remote image fetch | per `ui.image_path` | 128 MiB | Shared decoded/file cache across tabs defaults to 512 MiB. |

---

**Companion examples:** [`guests/hello`](../guests/hello/src/main.rs), [`guests/counter`](../guests/counter/src/main.rs) · **Next:** [2. Layout and Responsive UI](02-layout-and-responsive.md)
