#![no_std]

mod cursor;
mod geometry;
pub mod theme;
pub mod widgets;
pub use geometry::Rect;

pub use cursor::Cursor;

pub struct Ui {
    // Cached display geometry. A live [[display]] config edit can
    // change the mode under the running firmware (the host pauses
    // the machine while applying it and clears scanout), so this
    // is refreshed by polling the GPU registers; see
    // `refresh_display`. Interior mutability keeps every screen's
    // `&Ui` signature while letting the cache move.
    display: core::cell::Cell<kazupc_hal::Display>,
    gpu: core::cell::Cell<usize>,
    clip: core::cell::Cell<Option<Rect>>,
    /// Vertical translation applied to drawing coordinates, in
    /// screen pixels. Setup uses a large negative offset to
    /// scroll its content area while the sidebar and buttons
    /// stay fixed; the clip (also in screen coordinates) bounds
    /// what is actually drawn.
    offset_y: core::cell::Cell<i64>,
}

impl Default for Ui {
    fn default() -> Self {
        Self::new()
    }
}

impl Ui {
    pub fn new() -> Self {
        Self {
            display: core::cell::Cell::new(kazupc_hal::Display::get()),
            gpu: core::cell::Cell::new(kazupc_hal::gpu()),
            clip: core::cell::Cell::new(None),
            offset_y: core::cell::Cell::new(0),
        }
    }

    pub fn width(&self) -> i32 {
        self.display.get().width
    }

    pub fn height(&self) -> i32 {
        self.display.get().height
    }

    /// Re-read the display geometry from the GPU registers.
    /// Returns true when it changed since the last read: a live
    /// config edit resized (or reconnected) display 0 and cleared
    /// scanout to black, so the caller must rebuild its layout
    /// for the new size and redraw the whole screen; drawing
    /// with the stale geometry writes at the old stride/layout
    /// and the presented frame comes out garbled. Screens poll
    /// this on every frame/event (Input also reports it as
    /// `Event::display_changed`, woken by the vsync IRQ), which
    /// is the mode-change notification: there is no hotplug IRQ.
    pub fn refresh_display(&self) -> bool {
        let gpu = kazupc_hal::gpu();
        if gpu == 0 {
            return false;
        }
        let display = kazupc_hal::Display::get();
        if display.width <= 0 || display.height <= 0 {
            return false;
        }
        let changed = display != self.display.get() || gpu != self.gpu.get();
        self.display.set(display);
        self.gpu.set(gpu);
        changed
    }

    pub fn set_clip(&self, clip: Option<Rect>) {
        self.clip.set(clip);
    }

    pub fn set_offset_y(&self, offset_y: i64) {
        self.offset_y.set(offset_y);
    }

    pub fn rect(&self, x: i32, y: i32, w: i32, hh: i32, c: u32) {
        let clip = self
            .clip
            .get()
            .unwrap_or(Rect::new(0, 0, self.width(), self.height()));
        let y = i64::from(y).saturating_add(self.offset_y.get());
        let x0 = i64::from(x).max(0).max(i64::from(clip.x));
        let y0 = y.max(0).max(i64::from(clip.y));
        let x1 = (i64::from(x) + i64::from(w))
            .min(i64::from(self.width()))
            .min(i64::from(clip.x) + i64::from(clip.w));
        let y1 = (y + i64::from(hh))
            .min(i64::from(self.height()))
            .min(i64::from(clip.y) + i64::from(clip.h));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        kazupc_hal::write(self.gpu.get(), x0 as u32);
        kazupc_hal::write(self.gpu.get() + 4, y0 as u32);
        kazupc_hal::write(self.gpu.get() + 8, (x1 - x0) as u32);
        kazupc_hal::write(self.gpu.get() + 12, (y1 - y0) as u32);
        kazupc_hal::write(self.gpu.get() + 16, c);
        kazupc_hal::write(self.gpu.get() + 20, 1);
    }

    pub fn rounded(&self, x: i32, y: i32, w: i32, hh: i32, c: u32) {
        self.rect(x + 3, y, w - 6, hh, c);
        self.rect(x, y + 3, w, hh - 6, c);
        self.rect(x + 1, y + 1, w - 2, hh - 2, c);
    }

    pub fn text(&self, x: i32, y: i32, s: &str, c: u32) {
        self.draw_text(x, y, s, c, false, i32::MIN..i32::MAX)
    }

    pub fn text_fit(&self, x: i32, y: i32, s: &str, c: u32, max_width: i32) {
        self.text_fit_clipped(x, y, s, c, max_width, i32::MIN..i32::MAX);
    }

    /// Fit text to `max_width` and clip it to the given vertical range.
    pub fn text_fit_clipped(
        &self,
        x: i32,
        y: i32,
        s: &str,
        c: u32,
        max_width: i32,
        clip_y: core::ops::Range<i32>,
    ) {
        if max_width <= 0 {
            return;
        }
        if Self::text_width(s, false) <= max_width {
            self.draw_text(x, y, s, c, false, clip_y);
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
        self.draw_text(x, y, &s[..end], c, false, clip_y.clone());
        self.draw_text(
            x + Self::text_width(&s[..end], false),
            y,
            "...",
            c,
            false,
            clip_y,
        );
    }

    pub fn heading(&self, x: i32, y: i32, s: &str, c: u32) {
        self.draw_text(x, y, s, c, true, i32::MIN..i32::MAX)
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

    fn draw_text(
        &self,
        x: i32,
        y: i32,
        s: &str,
        c: u32,
        large: bool,
        clip_y: core::ops::Range<i32>,
    ) {
        let (w, hh, data) = if large {
            (36, 38, &include_bytes!("font32.bin")[..])
        } else {
            (18, 20, &include_bytes!("font14.bin")[..])
        };
        let clip = self
            .clip
            .get()
            .unwrap_or(Rect::new(0, 0, self.width(), self.height()));
        let offset_y = self.offset_y.get();
        let y = i64::from(y).saturating_add(offset_y);
        let top = i64::from(clip_y.start).saturating_add(offset_y);
        let bottom = i64::from(clip_y.end).saturating_add(offset_y);
        let y0 = y.max(top).max(i64::from(clip.y));
        let y1 = (y + hh as i64)
            .min(bottom)
            .min(i64::from(clip.y) + i64::from(clip.h));
        if y1 <= y0 {
            return;
        }
        let y0 = y0 as i32;
        let y1 = y1 as i32;
        let skip = (i64::from(y0) - y) as usize * w;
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
        kazupc_hal::write(self.gpu.get(), x as u32);
        kazupc_hal::write(self.gpu.get() + 4, y as u32);
        kazupc_hal::write(self.gpu.get() + 8, w);
        kazupc_hal::write(self.gpu.get() + 12, h);
        kazupc_hal::write(self.gpu.get() + 16, c);
        kazupc_hal::write(self.gpu.get() + 52, src as u32);
        kazupc_hal::write(self.gpu.get() + 56, (src >> 32) as u32);
        kazupc_hal::write(self.gpu.get() + 20, 3);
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
        let mut input = Input::new();
        let mut cursor = Cursor::new();
        let mut previous_hover = None;
        let mut redraw = true;
        loop {
            // A live mode change clears scanout and moves the
            // centered panel; rebuild the layout and repaint
            // everything instead of drawing at the old geometry.
            if self.refresh_display() {
                redraw = true;
                previous_hover = None;
            }
            let x = (self.width() - 560) / 2;
            let y = (self.height() - 190) / 2;
            let button = widgets::Button {
                bounds: Rect::new(x + 400, y + 130, 140, 40),
                label: "OK",
            };
            if redraw {
                self.rect(0, 0, self.width(), self.height(), 0xff0b1120);
                self.rect(x, y, 560, 190, 0xffeeeeee);
                self.text(x + 20, y + 20, title, 0xff9b2020);
                self.text(x + 20, y + 60, a, 0xff202020);
                self.text(x + 20, y + 84, b, 0xff404040);
                redraw = false;
            }
            let hover = button.bounds.contains(input.x, input.y);
            if previous_hover != Some(hover) {
                button.draw(self, hover, true);
                previous_hover = Some(hover);
            }
            cursor.show(self, input.x, input.y, hover);
            kazupc_hal::present();
            let e = input.wait();
            cursor.hide(self);
            if e.display_changed {
                redraw = true;
                previous_hover = None;
                continue;
            }
            if button.activated(&e, input.x, input.y, true) {
                return;
            }
        }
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
            return KEYS[edges.trailing_zeros() as usize];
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
    /// Display 0's mode changed under the firmware (a live
    /// [[display]] config edit). There is no hotplug IRQ, so
    /// Input polls the GPU geometry on every wakeup (the vsync
    /// IRQ guarantees regular wakeups) and reports the change
    /// here; the screen must rebuild its layout at the new size
    /// and redraw fully, because the host cleared scanout.
    pub display_changed: bool,
}

pub struct Input {
    pub x: i32,
    pub y: i32,
    down: bool,
    held: u64,
    /// Key currently auto-repeating, 0 for none. The host only
    /// reports held state, so repeat is synthesized here: a fresh
    /// press of a repeatable key arms this, and `wait_inner`
    /// re-emits the key edge every `REPEAT_INTERVAL` after an
    /// initial `REPEAT_DELAY`. Keys already held when the Input
    /// was created (snapshot) never repeat until released and
    /// pressed again.
    /// Last seen display 0 geometry, for `display_changed`.
    display: kazupc_hal::Display,
    repeat_key: usize,
    /// Timer value (microseconds) of the next repeat emission.
    repeat_at: u64,
}

/// Initial delay before key repeat starts, in microseconds.
const REPEAT_DELAY: u64 = 400_000;
/// Interval between repeat emissions, in microseconds.
const REPEAT_INTERVAL: u64 = 50_000;

/// Keys that auto-repeat while held: arrows, Tab, Backspace and
/// Delete. Enter, Esc and Space are excluded because they
/// activate or toggle controls; repeating them would fire the
/// action over and over.
fn repeatable(key: usize) -> bool {
    matches!(key, 82 | 81 | 80 | 79 | 43 | 42 | 76)
}

/// Keys reported as press edges in `Event::key`.
const KEYS: [usize; 46] = [
    82, 81, 80, 79, 40, 41, 43, 42, 76, 44, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18,
    19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39,
];

fn held_mask() -> u64 {
    let mut mask = 0u64;
    for (i, k) in KEYS.iter().enumerate() {
        if kazupc_hal::key(*k) {
            mask |= 1 << i;
        }
    }
    mask
}

impl Default for Input {
    fn default() -> Self {
        Self::new()
    }
}

impl Input {
    pub fn new() -> Self {
        Self {
            x: kazupc_hal::mouse(0) as i32,
            y: kazupc_hal::mouse(4) as i32,
            down: kazupc_hal::mouse(8) & 1 != 0,
            // Snapshot keys already down so the press that opened
            // this screen (e.g. Enter into the boot menu) is not
            // re-detected as a fresh edge. New presses still
            // edge-trigger at the moment they are pressed.
            held: held_mask(),
            display: kazupc_hal::Display::get(),
            repeat_key: 0,
            repeat_at: 0,
        }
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
        loop {
            // Wake at whichever comes first: the caller's deadline
            // or the next key-repeat emission.
            let wake = if self.repeat_key != 0 {
                deadline.min(self.repeat_at)
            } else {
                deadline
            };
            kazupc_hal::deadline(wake);
            let display = kazupc_hal::Display::get();
            let display_changed =
                display.width > 0 && display.height > 0 && display != self.display;
            if display_changed {
                self.display = display;
            }
            let frame = vsync && kazupc_hal::pending() & 8 != 0;
            kazupc_hal::ack();
            // The firmware UI lives on display 0: pointer input over
            // another display must not move its cursor or click it.
            let on_display0 = kazupc_hal::mouse(16) == 0;
            // Absolute host coordinates. The host initializes the
            // mouse at the display center, so the firmware cursor
            // and a guest booted afterwards start at the same place.
            let (x, y) = if on_display0 {
                (kazupc_hal::mouse(0) as i32, kazupc_hal::mouse(4) as i32)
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
            let mask = held_mask();
            let edges = mask & !self.held;
            self.held = mask;
            let now = kazupc_hal::timer();
            let mut key = 0;
            if edges != 0 {
                key = KEYS[edges.trailing_zeros() as usize];
                // The most recent press owns repeat. Pressing a
                // non-repeatable key stops any repeat in progress.
                if repeatable(key) {
                    self.repeat_key = key;
                    self.repeat_at = now.saturating_add(REPEAT_DELAY);
                } else {
                    self.repeat_key = 0;
                }
            } else if self.repeat_key != 0 {
                let held = KEYS
                    .iter()
                    .position(|&k| k == self.repeat_key)
                    .is_some_and(|i| mask & (1 << i) != 0);
                if !held {
                    self.repeat_key = 0;
                } else if now >= self.repeat_at {
                    key = self.repeat_key;
                    // Advance on the repeat grid, skipping missed
                    // slots instead of bursting to catch up.
                    self.repeat_at = self.repeat_at.saturating_add(REPEAT_INTERVAL);
                    if self.repeat_at <= now {
                        self.repeat_at = now.saturating_add(REPEAT_INTERVAL);
                    }
                }
            }
            if display_changed
                || frame
                || moved
                || changed
                || wheel != 0
                || key != 0
                || (deadline != u64::MAX && now >= deadline)
            {
                kazupc_hal::deadline(u64::MAX);
                return Event {
                    key,
                    click,
                    wheel,
                    down,
                    shift: kazupc_hal::key(225) || kazupc_hal::key(229),
                    ctrl: kazupc_hal::key(224) || kazupc_hal::key(228),
                    display_changed,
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
