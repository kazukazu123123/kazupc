use crate::{Event, Rect, Ui, theme as t};

pub struct CheckBox {
    pub bounds: Rect,
    pub checked: bool,
}

impl CheckBox {
    pub fn draw(&self, ui: &Ui, hover: bool, focus: bool) {
        let r = self.bounds;
        r.fill(ui, if hover { t::FIELD_HOVER } else { t::FIELD });
        Rect::new(r.x + 6, r.y + 6, 16, 16).fill(ui, if focus { t::ACTIVE } else { 0xff999999 });
        Rect::new(r.x + 8, r.y + 8, 12, 12).fill(ui, t::WHITE);
        if self.checked {
            for i in 0..8 {
                ui.rect(r.x + 10 + i, r.y + 10 + i, 1, 1, t::TEXT);
                ui.rect(r.x + 17 - i, r.y + 10 + i, 1, 1, t::TEXT);
            }
        }
        ui.text_fit(
            r.x + 30,
            r.y + 6,
            if self.checked { "Enabled" } else { "Disabled" },
            t::TEXT,
            r.w - 34,
        );
    }

    pub fn update(&mut self, e: &Event, x: i32, y: i32, focus: bool) -> bool {
        if (e.click && self.bounds.contains(x, y)) || (focus && matches!(e.key, 40 | 79 | 80 | 44))
        {
            self.checked = !self.checked;
            true
        } else {
            false
        }
    }
}
