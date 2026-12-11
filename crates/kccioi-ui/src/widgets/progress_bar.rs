use crate::{Rect, Ui, theme as t};

pub struct ProgressBar {
    pub bounds: Rect,
    pub value: u64,
    pub max: u64,
}

impl ProgressBar {
    pub fn filled_width(&self) -> i32 {
        if self.max == 0 {
            0
        } else {
            (self.bounds.w.max(0) as u128 * self.value.min(self.max) as u128 / self.max as u128)
                as i32
        }
    }

    pub fn draw(&self, ui: &Ui) {
        self.bounds.fill(ui, t::FIELD);
        Rect::new(
            self.bounds.x,
            self.bounds.y,
            self.filled_width(),
            self.bounds.h,
        )
        .fill(ui, t::ACTIVE);
    }
}
