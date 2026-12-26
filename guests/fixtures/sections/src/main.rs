#![no_std]
#![no_main]

use nak_sdk::{Frame, Style, Ui, Variant, VirtualList, VirtualRows, id, item_id, item_index, nak_main};

const WRAPPED: u64 = id("wrapped");
const FIRST: u64 = id("first");
const SECOND: u64 = id("second");
const OTHER: u64 = id("add");
const LOCK: u64 = id("lock");
const BOX: u64 = id("box");
const LIST: u64 = id("list");
const ROW_HEADER: &str = "row_header";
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
    is_wrapped : bool,
    is_locked  : bool,
    presses    : u32,
}

fn render(frame: &Frame, ui: &mut Ui, app: &mut App) {
    let clicked = frame.clicked_id();
    let row = item_index(clicked, ROW_HEADER);
    app.is_locked |= clicked == LOCK;
    app.presses += u32::from([WRAPPED, FIRST, SECOND].contains(&clicked) || row.is_some());
    if !app.is_locked {
        app.is_wrapped ^= clicked == WRAPPED;
        app.open_row = row.or(app.open_row);
        if [FIRST, SECOND].contains(&clicked) {
            app.open_group = if app.open_group == clicked { 0 } else { clicked };
        }
    }
    app.rows.update(frame.find_watch(LIST), &ROWS);
    ui.container(ui.style_page().gap(8), |ui| {
        ui.text(Style::new(), ("Presses ", app.presses));
        ui.container(Style::new().row().gap(8), |ui| {
            let header = ui.style_button(WRAPPED, Variant::Ghost).expanded(app.is_wrapped);
            ui.text(header, "Beside a button");
            ui.button(OTHER, "Other button", Variant::Secondary);
        });
        ui.text(Style::new(), "Always shown");
        if app.is_wrapped {
            ui.text(Style::new(), "alpha under the row");
        }
        for (header, text) in [(FIRST, "beta one"), (SECOND, "beta two")] {
            let is_open = app.open_group == header;
            let header = ui.style_button(header, Variant::Ghost).expanded(is_open);
            ui.text(header, "One of two");
            if is_open {
                ui.text(Style::new(), text);
            }
        }
        let lock = ui.style_button(LOCK, Variant::Secondary).expanded(false);
        ui.text(lock, "Lock the sections");
        write_list(ui, app);
    });
}

fn write_list(ui: &mut Ui, app: &App) {
    let rows = app.rows;
    ui.container(Style::new().expand_w().h(BOX_HEIGHT).scroll_y().id(BOX), |ui| {
        let list = Style::new().virtual_list(rows.above_height, rows.below_height);
        ui.container(list.id(LIST), |ui| {
            for row in rows.range() {
                ui.container(Style::new().id(ROWS.row_id(row)), |ui| {
                    let is_open = app.open_row == Some(row);
                    ui.disclosure(item_id(ROW_HEADER, row), ("Row ", row + 1), is_open, |ui| {
                        ui.text(Style::new(), ("delta ", row + 1));
                    });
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
        is_wrapped: false,
        is_locked: false,
        presses: 0,
    },
    title = "Closed sections"
);
