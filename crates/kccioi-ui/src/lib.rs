#![no_std]
mod cursor;
mod geometry;
pub mod theme;
pub mod widgets;
pub use geometry::Rect;

pub use cursor::Cursor;
pub struct Ui {
    pub display: kazupc_hal::Display,
    gpu: usize,
    clip: core::cell::Cell<Option<Rect>>,
}
impl Ui {
    pub fn new() -> Self {
        Self {
            display: kazupc_hal::Display::get(),
            gpu: kazupc_hal::gpu(),
            clip: core::cell::Cell::new(None),
        }
    }
    pub fn set_clip(&self, clip: Option<Rect>) {
        self.clip.set(clip);
    }
    pub fn rect(&self, x: i32, y: i32, w: i32, hh: i32, c: u32) {
        let clip =
            self.clip
                .get()
                .unwrap_or(Rect::new(0, 0, self.display.width, self.display.height));
        let x0 = x.max(0).max(clip.x);
        let y0 = y.max(0).max(clip.y);
        let x1 = (x + w).min(self.display.width).min(clip.x + clip.w);
        let y1 = (y + hh).min(self.display.height).min(clip.y + clip.h);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        kazupc_hal::write(self.gpu, x0 as u32);
        kazupc_hal::write(self.gpu + 4, y0 as u32);
        kazupc_hal::write(self.gpu + 8, (x1 - x0) as u32);
        kazupc_hal::write(self.gpu + 12, (y1 - y0) as u32);
        kazupc_hal::write(self.gpu + 16, c);
        kazupc_hal::write(self.gpu + 20, 1);
    }
    pub fn rounded(&self, x: i32, y: i32, w: i32, hh: i32, c: u32) {
        self.rect(x + 3, y, w - 6, hh, c);
        self.rect(x, y + 3, w, hh - 6, c);
        self.rect(x + 1, y + 1, w - 2, hh - 2, c);
    }
    pub fn text(&self, x: i32, y: i32, s: &str, c: u32) {
        self.draw_text(x, y, s, c, false, i32::MIN, i32::MAX)
    }
    pub fn text_fit(&self, x: i32, y: i32, s: &str, c: u32, max_width: i32) {
        self.text_fit_clipped(x, y, s, c, max_width, i32::MIN, i32::MAX);
    }
    pub fn text_fit_clipped(
        &self,
        x: i32,
        y: i32,
        s: &str,
        c: u32,
        max_width: i32,
        top: i32,
        bottom: i32,
    ) {
        if max_width <= 0 {
            return;
        }
        if Self::text_width(s, false) <= max_width {
            self.draw_text(x, y, s, c, false, top, bottom);
            return;
        }
        let dots = Self::text_width("...", false);
        if dots > max_width {
            return;
        }
        let mut end = 0;
        for (i, ch) in s.char_indices() {
            let next = i + ch.len_utf8();
            if Self::text_width(&s[..next], false) + dots > max_width {
                break;
            }
            end = next;
        }
        self.draw_text(x, y, &s[..end], c, false, top, bottom);
        self.draw_text(
            x + Self::text_width(&s[..end], false),
            y,
            "...",
            c,
            false,
            top,
            bottom,
        );
    }
    pub fn heading(&self, x: i32, y: i32, s: &str, c: u32) {
        self.draw_text(x, y, s, c, true, i32::MIN, i32::MAX)
    }
    pub fn text_width(s: &str, large: bool) -> i32 {
        let (w, hh, data) = if large {
            (36, 38, &include_bytes!("font32.bin")[..])
        } else {
            (18, 20, &include_bytes!("font14.bin")[..])
        };
        let width: u32 = s
            .bytes()
            .map(|b| {
                let i = (if (32..=126).contains(&b) { b - 32 } else { 31 }) as usize * (3 + w * hh);
                u16::from_le_bytes([data[i], data[i + 1]]) as u32
            })
            .sum();
        ((width + 32) / 64) as i32
    }
    fn draw_text(&self, x: i32, y: i32, s: &str, c: u32, large: bool, top: i32, bottom: i32) {
        let (w, hh, data) = if large {
            (36, 38, &include_bytes!("font32.bin")[..])
        } else {
            (18, 20, &include_bytes!("font14.bin")[..])
        };
        let clip =
            self.clip
                .get()
                .unwrap_or(Rect::new(0, 0, self.display.width, self.display.height));
        let y0 = y.max(top).max(clip.y);
        let y1 = y.saturating_add(hh as i32).min(bottom).min(clip.y + clip.h);
        if y1 <= y0 {
            return;
        }
        let skip = (y0 - y) as usize * w;
        let mut pen = x as i64 * 64;
        for b in s.bytes() {
            let start = (if (32..=126).contains(&b) { b - 32 } else { 31 }) as usize * (3 + w * hh);
            let px = ((pen + 32).div_euclid(64)) as i32 + data[start + 2] as i8 as i32;
            let x0 = px.max(clip.x);
            let x1 = (px + w as i32).min(clip.x + clip.w);
            if x1 > x0 {
                let src = data[start + 3 + skip..].as_ptr() as usize as u64;
                if x0 == px && x1 == px + w as i32 {
                    self.mask(px, y0, w as u32, (y1 - y0) as u32, c, src);
                } else {
                    for row in 0..(y1 - y0) {
                        self.mask(
                            x0,
                            y0 + row,
                            (x1 - x0) as u32,
                            1,
                            c,
                            src + (row as usize * w + (x0 - px) as usize) as u64,
                        );
                    }
                }
            }
            pen += u16::from_le_bytes([data[start], data[start + 1]]) as i64;
        }
    }
    fn mask(&self, x: i32, y: i32, w: u32, h: u32, c: u32, src: u64) {
        kazupc_hal::write(self.gpu, x as u32);
        kazupc_hal::write(self.gpu + 4, y as u32);
        kazupc_hal::write(self.gpu + 8, w);
        kazupc_hal::write(self.gpu + 12, h);
        kazupc_hal::write(self.gpu + 16, c);
        kazupc_hal::write(self.gpu + 52, src as u32);
        kazupc_hal::write(self.gpu + 56, (src >> 32) as u32);
        kazupc_hal::write(self.gpu + 20, 3);
    }
    pub fn number(&self, x: i32, y: i32, mut n: u64, c: u32) {
        let mut b = [0u8; 20];
        let mut i = 20;
        loop {
            i -= 1;
            b[i] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        self.text(x, y, core::str::from_utf8(&b[i..]).unwrap_or(""), c)
    }
    pub fn bar(&self, x: i32, y: i32, w: i32, s: &str, bg: u32, fg: u32) {
        self.rect(x, y, w, 36, bg);
        self.text(x + 12, y + 11, s, fg)
    }
    pub fn alert(&self, title: &str, a: &str, b: &str) {
        let x = (self.display.width - 560) / 2;
        let y = (self.display.height - 190) / 2;
        let mut input = Input::new();
        let mut cursor = Cursor::new();
        {
            self.rect(0, 0, self.display.width, self.display.height, 0xff0b1120);
            self.rect(x, y, 560, 190, 0xffeeeeee);
            self.text(x + 20, y + 20, title, 0xff9b2020);
            self.text(x + 20, y + 60, a, 0xff202020);
            self.text(x + 20, y + 84, b, 0xff404040);
        }
        let button = widgets::Button {
            bounds: Rect::new(x + 400, y + 130, 140, 40),
            label: "OK",
        };
        let mut previous_hover = None;
        loop {
            let hover = button.bounds.contains(input.x, input.y);
            if previous_hover != Some(hover) {
                button.draw(self, hover, true);
                previous_hover = Some(hover);
            }
            cursor.show(self, input.x, input.y, hover);
            kazupc_hal::present();
            let e = input.wait();
            cursor.hide(self);
            if button.activated(&e, input.x, input.y, true) {
                return;
            }
        }
    }
}
pub fn release(k: usize) {
    loop {
        kazupc_hal::ack();
        if !kazupc_hal::key(k) {
            return;
        }
        kazupc_hal::idle()
    }
}
pub fn wait_key(keys: &[usize], held: &mut u32) -> usize {
    loop {
        kazupc_hal::ack();
        let mut mask = 0u32;
        for (i, k) in keys.iter().enumerate() {
            if kazupc_hal::key(*k) {
                mask |= 1 << i
            }
        }
        let edges = mask & !*held;
        *held = mask;
        if edges != 0 {
            return keys[edges.trailing_zeros() as usize];
        }
        kazupc_hal::idle()
    }
}

pub fn inside(x: i32, y: i32, l: i32, t: i32, w: i32, h: i32) -> bool {
    x >= l && x < l + w && y >= t && y < t + h
}
pub struct Event {
    pub key: usize,
    pub click: bool,
    pub wheel: i32,
    pub down: bool,
    pub shift: bool,
    pub ctrl: bool,
}
pub struct Input {
    pub x: i32,
    pub y: i32,
    down: bool,
    held: u64,
    // True until the host pointer first reports a position: the
    // mouse registers read (0, 0) before that, which would park
    // the cursor in the corner instead of the screen center.
    awaiting_pointer: bool,
}
impl Input {
    pub fn new() -> Self {
        Self {
            x: kazupc_hal::mouse(0) as i32,
            y: kazupc_hal::mouse(4) as i32,
            down: kazupc_hal::mouse(8) & 1 != 0,
            held: 0,
            awaiting_pointer: false,
        }
    }
    /// Start with the cursor centered; it follows the host pointer
    /// once that first reports a non-origin position.
    pub fn centered(width: i32, height: i32) -> Self {
        let mut input = Self::new();
        if input.x == 0 && input.y == 0 {
            input.x = width / 2;
            input.y = height / 2;
            input.awaiting_pointer = true;
        }
        input
    }
    pub fn wait(&mut self) -> Event {
        self.wait_inner(u64::MAX, false)
    }
    /// Wait for input or the next display 0 vsync, whichever first.
    /// Animation paced this way presents on the refresh grid
    /// instead of a free-running timer that judders against it.
    pub fn wait_frame(&mut self) -> Event {
        kazupc_hal::ack_mask(8);
        self.wait_inner(u64::MAX, true)
    }
    pub fn wait_until(&mut self, deadline: u64) -> Event {
        self.wait_inner(deadline, false)
    }
    fn wait_inner(&mut self, deadline: u64, vsync: bool) -> Event {
        kazupc_hal::deadline(deadline);
        let keys = [
            82, 81, 80, 79, 40, 41, 43, 42, 76, 44, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
            17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38,
            39,
        ];
        loop {
            let frame = vsync && kazupc_hal::pending() & 8 != 0;
            kazupc_hal::ack();
            // The firmware UI lives on display 0: pointer input over
            // another display must not move its cursor or click it.
            let on_display0 = kazupc_hal::mouse(16) == 0;
            let reported = (kazupc_hal::mouse(0) as i32, kazupc_hal::mouse(4) as i32);
            if self.awaiting_pointer && reported != (0, 0) {
                self.awaiting_pointer = false;
            }
            let (x, y) = if on_display0 && !self.awaiting_pointer {
                reported
            } else {
                (self.x, self.y)
            };
            let down = on_display0 && kazupc_hal::mouse(8) & 1 != 0;
            let click = down && !self.down;
            let changed = down != self.down;
            let wheel_read = kazupc_hal::mouse(12) as i32;
            let wheel = if on_display0 { wheel_read } else { 0 };
            let moved = x != self.x || y != self.y;
            self.x = x;
            self.y = y;
            self.down = down;
            let mut mask = 0u64;
            for (i, k) in keys.iter().enumerate() {
                if kazupc_hal::key(*k) {
                    mask |= 1 << i
                }
            }
            let edges = mask & !self.held;
            self.held = mask;
            if frame
                || moved
                || changed
                || wheel != 0
                || edges != 0
                || (deadline != u64::MAX && kazupc_hal::timer() >= deadline)
            {
                kazupc_hal::deadline(u64::MAX);
                return Event {
                    key: if edges == 0 {
                        0
                    } else {
                        keys[edges.trailing_zeros() as usize]
                    },
                    click,
                    wheel,
                    down,
                    shift: kazupc_hal::key(225) || kazupc_hal::key(229),
                    ctrl: kazupc_hal::key(224) || kazupc_hal::key(228),
                };
            }
            kazupc_hal::idle()
        }
    }
}
pub fn release_mouse() {
    loop {
        kazupc_hal::ack();
        if kazupc_hal::mouse(8) & 1 == 0 {
            return;
        }
        kazupc_hal::idle()
    }
}

mod focus;
pub use focus::Focus;

pub mod effects;

mod animation;
pub use animation::Animation;
