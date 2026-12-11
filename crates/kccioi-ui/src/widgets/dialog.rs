use crate::{Event, Focus, Rect, Ui, theme as t, widgets::Button};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogResult {
    Pending,
    Cancel,
    Confirm,
}

pub struct ConfirmDialog {
    pub bounds: Rect,
    focus: Focus,
}

impl ConfirmDialog {
    pub fn new(viewport: Rect) -> Self {
        let w = 400
            .max(2 * (Ui::text_width("Discard changes", false) + 16) + 36)
            .min(viewport.w);
        let h = 148.min(viewport.h);
        Self {
            bounds: Rect::new(
                viewport.x + (viewport.w - w) / 2,
                viewport.y + (viewport.h - h) / 2,
                w,
                h,
            ),
            focus: Focus::new(0),
        }
    }

    fn buttons(&self) -> [Button<'static>; 2] {
        let r = self.bounds;
        let w = (r.w - 36) / 2;
        [
            Button {
                bounds: Rect::new(r.x + 12, r.y + r.h - 42, w, 30),
                label: "Cancel",
            },
            Button {
                bounds: Rect::new(r.x + 24 + w, r.y + r.h - 42, w, 30),
                label: "Discard changes",
            },
        ]
    }

    pub fn hover(&self, x: i32, y: i32) -> bool {
        self.buttons().iter().any(|b| b.bounds.contains(x, y))
    }

    pub fn draw(&self, ui: &Ui, x: i32, y: i32) {
        let r = self.bounds;
        Rect::new(r.x + 4, r.y + 4, r.w, r.h).fill(ui, 0xff777777);
        r.fill(ui, 0xff333333);
        Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2).fill(ui, t::BACKGROUND);
        ui.rect(r.x + 1, r.y + 1, r.w - 2, 30, 0xff333333);
        ui.text_fit(r.x + 12, r.y + 8, "Unsaved changes", t::WHITE, r.w - 24);
        ui.text_fit(
            r.x + 12,
            r.y + 43,
            "Discard unsaved settings?",
            t::TEXT,
            r.w - 24,
        );
        ui.text_fit(
            r.x + 12,
            r.y + 65,
            "Your changes will be lost.",
            t::TEXT,
            r.w - 24,
        );
        for (i, b) in self.buttons().iter().enumerate() {
            b.draw(ui, b.bounds.contains(x, y), self.focus.current() == i);
        }
    }

    pub fn update(&mut self, e: &Event, x: i32, y: i32) -> DialogResult {
        if e.key == 41 {
            return DialogResult::Cancel;
        }
        for (i, b) in self.buttons().iter().enumerate() {
            if b.activated(e, x, y, self.focus.current() == i) {
                return if i == 0 {
                    DialogResult::Cancel
                } else {
                    DialogResult::Confirm
                };
            }
        }
        if matches!(e.key, 43 | 79 | 80 | 81 | 82) {
            self.focus
                .advance(&[0, 1], e.shift || e.key == 80 || e.key == 82);
        }
        DialogResult::Pending
    }
}
