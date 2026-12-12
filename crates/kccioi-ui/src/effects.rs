use crate::Ui;

pub fn backdrop(ui: &Ui) {
    ui.rect(0, 0, ui.width(), ui.height(), 0x33000000);
}
