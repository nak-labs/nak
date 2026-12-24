#![no_std]
#![no_main]

use core::hint::black_box;
use core::ptr;

use nak_sdk::{Frame, Style, TextBuffer, Ui, Variant, id, nak_main};

const PANIC: u64 = id("panic");
const NULL_WRITE: u64 = id("null-write");
const NULL_FIELD_ADDRESS: usize = 0x10;

fn render(frame: &Frame, ui: &mut Ui) {
    match (frame.route_path(), frame.clicked_id()) {
        ("/panic", _) | (_, PANIC) => unwrap_missing_value(),
        ("/null-write", _) | (_, NULL_WRITE) => write_through_null_pointer(),
        ("/spin", _) => spin_forever(),
        ("/sdk-panic", _) => overflow_text_buffer(),
        ("/second-unwrap", _) => unwrap_second_value(),
        ("/null-copy", _) => copy_from_null_pointer(),
        _ => {}
    }
    let palette = ui.palette;
    ui.container(Style::new().pad(24).gap(16).bg(palette.bg), |ui| {
        ui.text(Style::new().font_size(24), "Crash");
        ui.text(
            Style::new(),
            "Each button stops this app with a fault. The banner then shows the address and the function of the fault.",
        );
        ui.row(Style::new().gap(8), |ui| {
            ui.button(PANIC, "Panic on unwrap", Variant::Primary);
            ui.button(NULL_WRITE, "Write through a null pointer", Variant::Secondary);
        });
    });
}

#[inline(never)]
fn unwrap_missing_value() {
    let missing: Option<u32> = black_box(None);
    black_box(missing.unwrap());
}

#[inline(never)]
fn write_through_null_pointer() {
    let field = black_box(NULL_FIELD_ADDRESS) as *mut u32;
    // @SAFETY The write is meant to fault, since the first 64 KB of the guest stay unmapped as a null guard
    unsafe { ptr::write_volatile(field, 0) };
}

#[inline(never)]
fn spin_forever() {
    while black_box(true) {}
}

#[inline(never)]
fn overflow_text_buffer() {
    black_box(TextBuffer::<4>::from_text(black_box("longer")));
}

#[inline(never)]
fn unwrap_second_value() {
    let [first, second]: [Option<u32>; 2] = black_box([Some(1), None]);
    black_box(first.unwrap());
    black_box(second.unwrap());
}

#[inline(never)]
fn copy_from_null_pointer() {
    let from = black_box(NULL_FIELD_ADDRESS) as *const u8;
    let mut bytes = [0; 64];
    // @SAFETY The copy is meant to fault on its first read, before it writes a byte
    unsafe { ptr::copy_nonoverlapping(from, bytes.as_mut_ptr(), black_box(bytes.len())) };
    black_box(bytes);
}

nak_main!(render, title = "Crash");
