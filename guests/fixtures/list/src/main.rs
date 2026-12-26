#![no_std]
#![no_main]

use nak_sdk::{Frame, Style, Ui, Variant, VirtualList, VirtualRows, id, nak_main};

const BOX: u64 = id("box");
const LIST: u64 = id("list");
const ADD: u64 = id("add");
const BREAK: u64 = id("break");
const SHORTEN: u64 = id("shorten");
const BOX_HEIGHT: u16 = 300;
const ROWS: VirtualList = VirtualList {
    total: 5_000,
    row_height: 20,
    view_height: BOX_HEIGHT as u32,
    row_id_name: "row",
};
const WHOLE_ROWS: u32 = 400;
const SHORTER_TOTALS: [u32; 2] = [60, 3];

#[rustfmt::skip]
struct App {
    rows      : VirtualRows,
    frames    : u32,
    last_row  : u32,
    clicks    : u32,
    is_broken : bool,
    shortened : usize,
}

fn render(frame: &Frame, ui: &mut Ui, app: &mut App) {
    app.frames += 1;
    app.clicks += u32::from(frame.clicked_id() == ADD);
    app.is_broken |= frame.clicked_id() == BREAK;
    app.shortened += usize::from(frame.clicked_id() == SHORTEN);
    let total = match app.shortened {
        0 => ROWS.total,
        times => SHORTER_TOTALS[times.min(SHORTER_TOTALS.len()) - 1],
    };
    app.rows.update(frame.find_watch(LIST), &VirtualList { total, ..ROWS });
    let rows = app.rows;
    app.last_row = app.last_row.max(rows.end);
    assert!(!app.is_broken || rows.end <= WHOLE_ROWS);
    ui.container(ui.style_page().gap(8), |ui| {
        ui.text(Style::new(), ("Frames ", app.frames));
        ui.text(Style::new(), ("Last row ", app.last_row));
        ui.text(Style::new(), ("Clicks ", app.clicks));
        ui.button(ADD, "Add a click", Variant::Secondary);
        ui.button(BREAK, "Break the rows past 400", Variant::Secondary);
        ui.button(SHORTEN, "Shorten the list", Variant::Secondary);
        ui.container(Style::new().expand_w().h(BOX_HEIGHT).scroll_y().id(BOX), |ui| {
            let list = Style::new().virtual_list(rows.above_height, rows.below_height);
            ui.container(list.id(LIST), |ui| {
                for row in rows.range() {
                    let style = Style::new().h(ROWS.row_height as u16).id(ROWS.row_id(row));
                    ui.text(style, ("Row ", row + 1, " after ", app.clicks));
                }
            });
        });
        ui.text(Style::new(), "Row 5000 is the last one");
    });
}

nak_main!(
    render,
    state: App = App {
        rows: VirtualRows::new(),
        frames: 0,
        last_row: 0,
        clicks: 0,
        is_broken: false,
        shortened: 0,
    },
    title = "Long list"
);
