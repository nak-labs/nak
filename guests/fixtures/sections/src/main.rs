#![no_std]
#![no_main]

use nak_sdk::{Frame, Style, Ui, Variant, VirtualList, VirtualRows, id, nak_main};

const FIRST: u64 = id("first");
const SECOND: u64 = id("second");
const LOCK: u64 = id("lock");
const BOX: u64 = id("box");
const LIST: u64 = id("list");
const BOX_HEIGHT: u16 = 200;
const ROWS: VirtualList = VirtualList {
    total: 100,
    row_height: 40,
    view_height: BOX_HEIGHT as u32,
    row_id_name: "row",
};

#[rustfmt::skip]
struct App {
    rows       : VirtualRows,
    open_group : u64,
    open_row   : Option<u32>,
    is_locked  : bool,
    presses    : u32,
}

fn render(frame: &Frame, ui: &mut Ui, app: &mut App) {
    let clicked = frame.clicked_id();
    app.is_locked |= clicked == LOCK;
    if [FIRST, SECOND].contains(&clicked) {
        app.presses += 1;
        if !app.is_locked {
            app.open_group = clicked;
        }
    }
    app.rows.update(frame.find_watch(LIST), &ROWS);
    ui.container(ui.style_page().gap(8), |ui| {
        for (header, text) in [(FIRST, "beta one before the row list"), (SECOND, "beta two")] {
            ui.disclosure(header, "One of two", app.open_group == header, |ui| {
                ui.text(Style::new(), text);
            });
        }
        let lock = ui.style_button(LOCK, Variant::Secondary).expanded(false);
        ui.text(lock, "Lock the sections");
        ui.text(Style::new(), "alpha always shown");
        write_list(clicked, ui, app);
        ui.text(Style::new(), ("Presses ", app.presses));
    });
}

// A press counts only in a frame that writes its row, and the header has the id of the row
fn write_list(clicked: u64, ui: &mut Ui, app: &mut App) {
    let rows = app.rows;
    ui.container(Style::new().expand_w().h(BOX_HEIGHT).scroll_y().id(BOX), |ui| {
        let list = Style::new().virtual_list(rows.above_height, rows.below_height);
        ui.container(list.id(LIST), |ui| {
            for row in rows.range() {
                let header = ROWS.row_id(row);
                if clicked == header {
                    app.presses += 1;
                    app.open_row = Some(row);
                }
                ui.disclosure(header, ("Row ", row + 1), app.open_row == Some(row), |ui| {
                    ui.text(Style::new(), ("delta ", row + 1));
                });
            }
        });
    });
}

nak_main!(
    render,
    state: App = App {
        rows: VirtualRows::new(),
        open_group: 0,
        open_row: None,
        is_locked: false,
        presses: 0,
    },
    title = "Closed sections"
);
