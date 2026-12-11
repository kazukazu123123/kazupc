use crate::{Event, Rect, Ui, theme as t};

pub struct ComboBox<'a> {
    pub bounds: Rect,
    pub options: &'a [&'a str],
    pub selected: usize,
    pub open: bool,
    pub highlight: usize,
    pub viewport: Rect,
}

impl ComboBox<'_> {
    pub fn popup_bounds(&self) -> Rect {
        let v = self.viewport;
        let h = (self.options.len().min(i32::MAX as usize / 26) as i32 * 26).min(v.h.max(0));
        let w = self.bounds.w.min(v.w.max(0));
        let below = self.bounds.y + self.bounds.h;
        let y = if below + h <= v.y + v.h {
            below
        } else {
            self.bounds.y - h
        };
        Rect::new(
            self.bounds.x.clamp(v.x, v.x + v.w.max(0) - w),
            y.clamp(v.y, v.y + v.h.max(0) - h),
            w,
            h,
        )
    }

    pub fn row(&self, i: usize) -> Rect {
        let r = self.popup_bounds();
        let y = r.y + i as i32 * 26;
        Rect::new(r.x, y, r.w, (r.y + r.h - y).clamp(0, 26))
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        if self.open {
            (0..self.options.len()).find(|&i| self.row(i).h == 26 && self.row(i).contains(x, y))
        } else {
            None
        }
    }

    pub fn draw(&self, ui: &Ui, hover: bool, focus: bool) {
        let r = self.bounds;
        // 2px border inside the bounds, so layout and damage
        // regions (which use bounds) already include it.
        let border = if focus || self.open {
            t::ACTIVE
        } else if hover {
            t::BORDER_HOVER
        } else {
            t::BORDER
        };
        r.fill(ui, border);
        Rect::new(r.x + 2, r.y + 2, r.w - 4, r.h - 4)
            .fill(ui, if hover { t::FIELD_HOVER } else { t::FIELD });
        ui.text_fit(
            r.x + 10,
            r.y + 6,
            self.options.get(self.selected).copied().unwrap_or(""),
            t::TEXT,
            r.w - 32,
        );
        ui.text(r.x + r.w - 20, r.y + 6, "v", t::TEXT);
    }

    pub fn visible_bounds(&self, progress: u32) -> Rect {
        let r = self.popup_bounds();
        let h = (i64::from(r.h) * i64::from(progress.min(1024)) / 1024) as i32;
        Rect::new(
            r.x,
            if r.y < self.bounds.y {
                r.y + r.h - h
            } else {
                r.y
            },
            r.w,
            h,
        )
    }

    pub fn popup(&self, ui: &Ui, hover: Option<usize>) {
        self.popup_animated(ui, hover, if self.open { 1024 } else { 0 });
    }

    pub fn popup_animated(&self, ui: &Ui, hover: Option<usize>, progress: u32) {
        let clip = self.visible_bounds(progress);
        if clip.h <= 0 {
            return;
        }
        for (i, label) in self.options.iter().enumerate() {
            let r = self.row(i);
            if r.h < 26 {
                break;
            }
            let top = r.y.max(clip.y);
            let bottom = (r.y + r.h).min(clip.y + clip.h);
            if bottom <= top {
                continue;
            }
            let active = hover == Some(i) || self.highlight == i;
            ui.rect(
                r.x,
                top,
                r.w,
                bottom - top,
                if active { t::ACTIVE } else { t::FIELD },
            );
            ui.text_fit_clipped(
                r.x + 8,
                r.y + 5,
                label,
                if active { t::WHITE } else { t::TEXT },
                r.w - 16,
                top,
                bottom,
            );
        }
    }

    pub fn update(&mut self, e: &Event, x: i32, y: i32, focus: bool) -> bool {
        if self.options.is_empty() {
            return false;
        }
        if self.open {
            if e.click {
                if let Some(i) = self.hit(x, y) {
                    self.selected = i;
                }
                self.open = false;
                return true;
            }
            match e.key {
                41 | 43 => {
                    self.open = false;
                    return true;
                }
                82 => {
                    self.highlight = (self.highlight + self.options.len() - 1) % self.options.len()
                }
                81 => self.highlight = (self.highlight + 1) % self.options.len(),
                40 => {
                    self.selected = self.highlight;
                    self.open = false;
                }
                _ => return false,
            }
            return true;
        }
        if (e.click && self.bounds.contains(x, y)) || (focus && e.key == 40) {
            self.open = true;
            self.highlight = self.selected;
            return true;
        }
        if focus && matches!(e.key, 79 | 80) {
            self.selected = (self.selected
                + if e.key == 79 {
                    1
                } else {
                    self.options.len() - 1
                })
                % self.options.len();
            return true;
        }
        false
    }
}
