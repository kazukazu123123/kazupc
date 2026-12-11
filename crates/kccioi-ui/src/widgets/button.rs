use crate::{Event, Rect, Ui, theme as t};

pub struct Button<'a> {
    pub bounds: Rect,
    pub label: &'a str,
}

impl Button<'_> {
    pub fn draw(&self, ui: &Ui, hover: bool, focus: bool) {
        self.bounds.fill(
            ui,
            if focus {
                if hover { 0xff666666 } else { t::ACTIVE }
            } else if hover {
                0xffbababa
            } else {
                t::PANEL
            },
        );
        ui.text_fit(
            self.bounds.x + 8,
            self.bounds.y + (self.bounds.h - 16) / 2,
            self.label,
            if focus { t::WHITE } else { t::TEXT },
            self.bounds.w - 16,
        );
    }

    pub fn activated(&self, e: &Event, x: i32, y: i32, focus: bool) -> bool {
        (e.click && self.bounds.contains(x, y)) || (focus && e.key == 40)
    }
}
