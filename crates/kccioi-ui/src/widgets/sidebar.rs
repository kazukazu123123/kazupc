use crate::{Rect, Ui, theme as t};

pub struct Sidebar<'a> {
    pub bounds: Rect,
    pub labels: &'a [&'a str],
}

impl Sidebar<'_> {
    pub fn row(&self, i: usize) -> Rect {
        Rect::new(
            self.bounds.x + 8,
            self.bounds.y + 8 + i as i32 * 36,
            self.bounds.w - 16,
            30,
        )
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        (0..self.labels.len()).find(|&i| self.row(i).contains(x, y))
    }

    pub fn draw(&self, ui: &Ui, selected: usize, focus: bool, hover: Option<usize>) {
        self.bounds.fill(ui, t::PANEL);
        for (i, label) in self.labels.iter().enumerate() {
            let r = self.row(i);
            let active = selected == i || hover == Some(i);
            if active {
                r.fill(
                    ui,
                    if hover == Some(i) {
                        t::HOVER
                    } else if focus {
                        t::ACTIVE
                    } else {
                        0xff666666
                    },
                );
            }
            ui.text_fit(
                r.x + 10,
                r.y + 7,
                label,
                if active { t::WHITE } else { t::TEXT },
                r.w - 20,
            );
        }
    }
}
