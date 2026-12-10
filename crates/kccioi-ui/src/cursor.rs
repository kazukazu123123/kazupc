use crate::Ui;
const ARROW: [&[u8; 16]; 24] = [
    b"X...............",
    b"XX..............",
    b"XWX.............",
    b"XWWX............",
    b"XWWWX...........",
    b"XWWWWX..........",
    b"XWWWWWX.........",
    b"XWWWWWWX........",
    b"XWWWWWWWX.......",
    b"XWWWWWWWWX......",
    b"XWWWWWWWWWX.....",
    b"XWWWWWWWWWWX....",
    b"XWWWWWWWWWWWX...",
    b"XWWWWWWWWWWWWX..",
    b"XWWWWWWXXXXXXX..",
    b"XWWWXWWX........",
    b"XWWX.XWWX.......",
    b"XWX..XWWX.......",
    b"XX....XWWX......",
    b"X.....XWWX......",
    b".......XWWX.....",
    b".......XWWX.....",
    b"........XX......",
    b"................",
];
const HAND: [&[u8; 16]; 24] = [
    b"....XXX.........",
    b"...XWWWX........",
    b"...XWWWX........",
    b"...XWWWX........",
    b"...XWWWX........",
    b"...XWWWX........",
    b"...XWWWXXXX.....",
    b"...XWWWXWWXXX...",
    b"...XWWWXWWXWWXX.",
    b"...XWWWXWWXWWXWX",
    b"XXXWWWWWWWWWWWWX",
    b"XWWXWWWWWWWWWWWX",
    b".XWWWWWWWWWWWWWX",
    b".XWWWWWWWWWWWWWX",
    b"..XWWWWWWWWWWWX.",
    b"..XWWWWWWWWWWWX.",
    b"...XWWWWWWWWWX..",
    b"....XWWWWWWWWX..",
    b"....XWWWWWWWX...",
    b"....XWWWWWWWX...",
    b"....XXXXXXXXX...",
    b"................",
    b"................",
    b"................",
];
pub struct Cursor {
    saved: [u32; 384],
    x: i32,
    y: i32,
    visible: bool,
}
impl Cursor {
    pub const fn new() -> Self {
        Self {
            saved: [0; 384],
            x: 0,
            y: 0,
            visible: false,
        }
    }
    pub fn bounds(&self) -> crate::Rect {
        crate::Rect::new(self.x, self.y, 16, 24)
    }
    pub fn hide(&mut self, ui: &Ui) {
        if !self.visible {
            return;
        }
        for j in 0..24 {
            for i in 0..16 {
                ui.display
                    .pixel(self.x + i, self.y + j, self.saved[(j * 16 + i) as usize])
            }
        }
        self.visible = false;
    }
    pub fn show(&mut self, ui: &Ui, x: i32, y: i32, hand: bool) {
        self.hide(ui);
        self.x = x - if hand { 5 } else { 0 };
        self.y = y;
        let shape = if hand { &HAND } else { &ARROW };
        for j in 0..24 {
            for i in 0..16 {
                let px = self.x + i;
                let py = self.y + j;
                if px < 0 || py < 0 || px >= ui.display.width || py >= ui.display.height {
                    continue;
                }
                let a = ui.display.base + 4 * (py as usize * ui.display.pitch + px as usize);
                self.saved[(j * 16 + i) as usize] = kazupc_hal::read(a);
                let c = shape[j as usize][i as usize];
                if c != b'.' {
                    ui.display
                        .pixel(px, py, if c == b'W' { 0xffffff } else { 0x080c14 })
                }
            }
        }
        self.visible = true;
    }
}
