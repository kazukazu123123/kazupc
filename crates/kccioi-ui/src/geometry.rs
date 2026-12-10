#[derive(Clone, Copy)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(self, x: i32, y: i32) -> bool {
        crate::inside(x, y, self.x, self.y, self.w, self.h)
    }
    pub fn fill(self, ui: &crate::Ui, c: u32) {
        ui.rect(self.x, self.y, self.w, self.h, c)
    }
}
