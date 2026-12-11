use crate::{Event, Rect, Ui, theme as t};

pub struct ScrollBar {
    pub bounds: Rect,
    pub total: usize,
    pub visible: usize,
    pub offset: usize,
    pub drag: Option<i32>,
}

impl ScrollBar {
    pub fn max_offset(&self) -> usize {
        self.total.saturating_sub(self.visible)
    }

    pub fn thumb(&self) -> Rect {
        let r = self.bounds;
        let h = r.h.max(0);
        let size = if self.total == 0 {
            h
        } else {
            ((h as u128 * self.visible.min(self.total) as u128 / self.total as u128) as i32)
                .max(8)
                .min(h)
        };
        let max = self.max_offset();
        let y = if max == 0 {
            0
        } else {
            ((h - size) as u128 * self.offset.min(max) as u128 / max as u128) as i32
        };
        Rect::new(r.x, r.y + y, r.w, size)
    }

    pub fn draw(&self, ui: &Ui) {
        self.bounds.fill(ui, t::FIELD);
        self.thumb().fill(ui, t::ACTIVE);
    }

    pub fn update(&mut self, e: &Event, x: i32, y: i32) -> bool {
        let old = self.offset;
        let max = self.max_offset();
        self.offset = self.offset.min(max);
        if !e.down {
            self.drag = None;
        }
        if e.click && self.thumb().contains(x, y) {
            self.drag = Some(y - self.thumb().y);
        }
        if let Some(grab) = self.drag {
            let travel = self.bounds.h - self.thumb().h;
            if travel > 0 {
                let pos = (y as i64 - self.bounds.y as i64 - grab as i64).clamp(0, travel as i64);
                self.offset =
                    ((pos as u128 * max as u128 + travel as u128 / 2) / travel as u128) as usize;
            }
            return old != self.offset;
        }
        if self.bounds.contains(x, y) {
            if e.wheel > 0 {
                self.offset = self.offset.saturating_sub(1);
            } else if e.wheel < 0 {
                self.offset = self.offset.saturating_add(1).min(max);
            }
            if e.click {
                let r = self.thumb();
                if y < r.y {
                    self.offset = self.offset.saturating_sub(self.visible);
                } else if y >= r.y + r.h {
                    self.offset = self.offset.saturating_add(self.visible).min(max);
                }
            }
        }
        old != self.offset
    }
}
