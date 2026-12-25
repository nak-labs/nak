#![no_std]
#![no_main]

use nak_sdk::{Frame, Style, Ui, id, nak_main};

const GRAY: u32 = 0x8080_80FF;

fn render(_frame: &Frame, ui: &mut Ui) {
    ui.container(ui.style_page(), |ui| {
        ui.text(Style::new().font_size(20), "App mode");
        let styled = Style::new().id(id("styled")).w(8).h(8);
        ui.element(styled.radius(5).border(GRAY, 2).shadow(9));
    });
}

nak_main!(
    render,
    title = "App mode",
    description = "An app that prefers app mode",
    prefers_app_mode = true
);
