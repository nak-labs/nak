#![no_std]
#![no_main]

use nak_sdk::{Frame, Style, TextBuffer, Ui, Variant, id, nak_main};

const SEARCH: u64 = id("search");
const NOTE: u64 = id("note");
const TOGGLE: u64 = id("toggle");
const FIELD_BYTES: usize = 32;

struct App {
    query: TextBuffer<FIELD_BYTES>,
    note: TextBuffer<FIELD_BYTES>,
    searches: u32,
    has_search: bool,
}

fn render(frame: &Frame, ui: &mut Ui, app: &mut App) {
    if frame.clicked_id() == TOGGLE {
        app.has_search = !app.has_search;
    }
    if app.has_search && ui.request_search() {
        app.searches += 1;
        ui.request_focus(SEARCH);
    }
    ui.container(ui.style_page().gap(8), |ui| {
        ui.text_field(SEARCH, &mut app.query, "Search");
        ui.text_field(NOTE, &mut app.note, "Note");
        ui.button(TOGGLE, "Turn the search on or off", Variant::Secondary);
        ui.text(Style::new(), ("Searches ", app.searches));
    });
}

nak_main!(
    render,
    state: App = App {
        query: TextBuffer::new(),
        note: TextBuffer::new(),
        searches: 0,
        has_search: true,
    },
    title = "Search"
);
