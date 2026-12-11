use crate::{Event, Rect, Ui, theme as t};

pub struct TextBox<const N: usize> {
    pub bounds: Rect,
    bytes: [u8; N],
    len: usize,
    cursor: usize,
    anchor: usize,
}

impl<const N: usize> TextBox<N> {
    pub fn new(bounds: Rect) -> Self {
        Self {
            bounds,
            bytes: [0; N],
            len: 0,
            cursor: 0,
            anchor: 0,
        }
    }

    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn selection(&self) -> core::ops::Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    fn erase_selection(&mut self) -> bool {
        let r = self.selection();
        if r.is_empty() {
            return false;
        }
        self.bytes.copy_within(r.end..self.len, r.start);
        self.len -= r.len();
        self.cursor = r.start;
        self.anchor = r.start;
        true
    }

    pub fn insert(&mut self, b: u8) -> bool {
        if !(32..=126).contains(&b) || self.len - self.selection().len() == N {
            return false;
        }
        self.erase_selection();
        self.bytes
            .copy_within(self.cursor..self.len, self.cursor + 1);
        self.bytes[self.cursor] = b;
        self.cursor += 1;
        self.len += 1;
        self.anchor = self.cursor;
        true
    }

    pub fn update(&mut self, e: &Event, focus: bool) -> bool {
        if !focus {
            return false;
        }
        if e.ctrl {
            if e.key == 4 {
                self.anchor = 0;
                self.cursor = self.len;
                return true;
            }
            return false;
        }
        match e.key {
            79 | 80 => {
                let old = (self.cursor, self.anchor);
                let r = self.selection();
                self.cursor = if !e.shift && !r.is_empty() {
                    if e.key == 80 { r.start } else { r.end }
                } else if e.key == 80 {
                    self.cursor.saturating_sub(1)
                } else {
                    (self.cursor + 1).min(self.len)
                };
                if !e.shift {
                    self.anchor = self.cursor;
                }
                old != (self.cursor, self.anchor)
            }
            42 | 76 => {
                if self.erase_selection() {
                    return true;
                }
                if e.key == 42 && self.cursor > 0 {
                    self.anchor = self.cursor - 1;
                } else if e.key == 76 && self.cursor < self.len {
                    self.anchor = self.cursor + 1;
                } else {
                    return false;
                }
                self.erase_selection()
            }
            4..=29 => self.insert(if e.shift { b'A' } else { b'a' } + (e.key - 4) as u8),
            30..=39 => self.insert(if e.shift {
                b"!@#$%^&*()"[e.key - 30]
            } else {
                b"1234567890"[e.key - 30]
            }),
            44 => self.insert(b' '),
            _ => false,
        }
    }

    pub fn draw(&self, ui: &Ui, focus: bool) {
        let r = self.bounds;
        r.fill(ui, t::FIELD);
        let mut start = 0;
        while start < self.cursor
            && Ui::text_width(&self.text()[start..self.cursor], false) > r.w - 12
        {
            start += 1;
        }
        let selection = self.selection();
        let mut x = r.x + 6;
        for i in start..self.len {
            let ch = &self.text()[i..i + 1];
            let width = Ui::text_width(ch, false);
            if x + width > r.x + r.w - 6 {
                break;
            }
            let selected = focus && selection.contains(&i);
            if selected {
                ui.rect(x, r.y + 3, width, r.h - 6, t::ACTIVE);
            }
            ui.text(x, r.y + 6, ch, if selected { t::WHITE } else { t::TEXT });
            x += width;
        }
        if focus {
            let x = r.x + 6 + Ui::text_width(&self.text()[start..self.cursor], false);
            if x < r.x + r.w - 2 {
                ui.rect(x, r.y + 4, 1, r.h - 8, t::ACTIVE);
            }
        }
    }
}
