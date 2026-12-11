use crate::{Event, Rect, Ui, theme as t};

pub struct ListBox<'a> {
    pub bounds: Rect,
    pub items: &'a [&'a str],
    pub selected: usize,
    pub offset: usize,
}

impl ListBox<'_> {
    pub fn visible(&self) -> usize {
        (self.bounds.h.max(0) / 26) as usize
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        if !self.bounds.contains(x, y) {
            return None;
        }
        let row = ((y - self.bounds.y) / 26) as usize;
        let i = self.offset.saturating_add(row);
        (row < self.visible() && i < self.items.len()).then_some(i)
    }

    pub fn draw(&self, ui: &Ui, hover: Option<usize>) {
        self.bounds.fill(ui, t::FIELD);
        for (row, label) in self
            .items
            .iter()
            .skip(self.offset)
            .take(self.visible())
            .enumerate()
        {
            let i = self.offset + row;
            let r = Rect::new(
                self.bounds.x,
                self.bounds.y + row as i32 * 26,
                self.bounds.w,
                26,
            );
            let active = i == self.selected || hover == Some(i);
            if active {
                r.fill(ui, t::ACTIVE);
            }
            ui.text_fit(
                r.x + 8,
                r.y + 5,
                label,
                if active { t::WHITE } else { t::TEXT },
                r.w - 16,
            );
        }
    }

    pub fn update(&mut self, e: &Event, x: i32, y: i32, focus: bool) -> bool {
        let old = (self.selected, self.offset);
        if self.items.is_empty() {
            self.selected = 0;
            self.offset = 0;
            return old != (0, 0);
        }
        let max = self.items.len() - 1;
        self.selected = self.selected.min(max);
        let visible = self.visible().max(1);
        if e.click {
            if let Some(i) = self.hit(x, y) {
                self.selected = i;
            }
        }
        if focus && matches!(e.key, 81 | 82) {
            self.selected = if e.key == 81 {
                self.selected.saturating_add(1).min(max)
            } else {
                self.selected.saturating_sub(1)
            };
            if self.selected < self.offset {
                self.offset = self.selected;
            } else if self.selected >= self.offset.saturating_add(visible) {
                self.offset = self.selected + 1 - visible;
            }
        }
        if self.bounds.contains(x, y) {
            if e.wheel > 0 {
                self.offset = self.offset.saturating_sub(1);
            } else if e.wheel < 0 {
                self.offset = self.offset.saturating_add(1);
            }
        }
        self.offset = self.offset.min(self.items.len().saturating_sub(visible));
        old != (self.selected, self.offset)
    }
}
