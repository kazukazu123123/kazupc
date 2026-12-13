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
    x: i32,
    y: i32,
    shape: Option<bool>,
}

impl Default for Cursor {
    fn default() -> Self {
        Self::new()
    }
}

impl Cursor {
    pub const fn new() -> Self {
        Self {
            x: 0,
            y: 0,
            shape: None,
        }
    }

    pub fn bounds(&self) -> crate::Rect {
        crate::Rect::new(self.x, self.y, 0, 0)
    }

    pub fn hide(&mut self, _: &Ui) {
        self.shape = None;
        if let Some(a) = kazupc_hal::find(5) {
            kazupc_hal::write(a + 28, 0);
        }
    }

    pub fn show(&mut self, _: &Ui, x: i32, y: i32, hand: bool) {
        let Some(a) = kazupc_hal::find(5) else {
            return;
        };
        let nx = x - if hand { 5 } else { 0 };
        if self.shape == Some(hand) && self.x == nx && self.y == y {
            return;
        }
        self.x = nx;
        self.y = y;
        if self.shape != Some(hand) {
            let shape = if hand { &HAND } else { &ARROW };
            for (j, row) in shape.iter().enumerate() {
                for (i, c) in row.iter().enumerate() {
                    kazupc_hal::write(
                        a + 32 + (j * 16 + i) * 4,
                        match c {
                            b'W' => 0xffffffff,
                            b'X' => 0xff080c14,
                            _ => 0,
                        },
                    );
                }
            }
            self.shape = Some(hand);
        }
        kazupc_hal::write(a + 20, self.x as u32);
        kazupc_hal::write(a + 24, self.y as u32);
        kazupc_hal::write(a + 28, 1);
    }
}
