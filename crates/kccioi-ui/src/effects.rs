use crate::Ui;

pub fn backdrop(ui: &Ui) {
    ui.rect(0, 0, ui.display.width, ui.display.height, 0x33000000);
}
