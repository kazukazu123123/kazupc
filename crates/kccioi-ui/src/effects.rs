use crate::{Rect, Ui};

/// Dimmed backdrop for modal dialogs: a translucent black
/// rectangle over whatever is already in VRAM. Applied exactly
/// once; repainting it would darken the backdrop further.
pub fn backdrop(ui: &Ui) {
    ui.rect(0, 0, ui.display.width, ui.display.height, 0x33000000);
}

/// Largest downsampled backdrop kept for the blur. A 1280x720
/// frame downsamples by 4 to exactly this; larger modes use a
/// bigger factor so the scratch buffers stay capped.
const MAX_SMALL_W: usize = 320;
const MAX_SMALL_H: usize = 180;
/// Target blur radius in full-resolution pixels.
const BLUR_RADIUS_PX: usize = 12;
/// VRAM capacity in pixels (3840x2160 maximum mode). The
/// downsampled buffers live in VRAM past the active frame,
/// which present never scans out, so no RAM or BSS is needed.
const VRAM_PIXELS: usize = 3840 * 2160;

/// A blurred, darkened copy of the frame that was in VRAM when
/// captured, cached in VRAM scratch space while a menu is open.
/// Painting it back is a bilinear upscale; the capture (the
/// expensive part) happens once, so menu animation only ever
/// repaints the opaque panel. If the display mode changes
/// after capture, painting falls back to the plain dim.
pub struct BlurredBackdrop {
    width: i32,
    height: i32,
    base: usize,
    pitch: usize,
    small_w: usize,
    small_h: usize,
    factor: usize,
    valid: bool,
}

impl BlurredBackdrop {
    pub fn capture(ui: &Ui) -> Self {
        let width = ui.display.width;
        let height = ui.display.height;
        let mut backdrop = Self {
            width,
            height,
            base: ui.display.base,
            pitch: ui.display.pitch,
            small_w: 0,
            small_h: 0,
            factor: 4,
            valid: false,
        };
        if width <= 0 || height <= 0 || backdrop.base == 0 {
            return backdrop;
        }
        let (w, h) = (width as usize, height as usize);
        let factor = 4usize
            .max(w.div_ceil(MAX_SMALL_W))
            .max(h.div_ceil(MAX_SMALL_H));
        let small_w = w.div_ceil(factor);
        let small_h = h.div_ceil(factor);
        // Two ping-pong buffers past the active frame.
        if w * h + 2 * small_w * small_h > VRAM_PIXELS {
            return backdrop;
        }
        backdrop.factor = factor;
        backdrop.small_w = small_w;
        backdrop.small_h = small_h;
        let (buf_a, buf_b) = backdrop.buffers();
        // Downsample with a 2x2 sample average per block; the
        // blur that follows hides the aliasing.
        for sy in 0..small_h {
            for sx in 0..small_w {
                let mut sum = [0u32; 3];
                for dy in [factor / 4, (3 * factor) / 4] {
                    for dx in [factor / 4, (3 * factor) / 4] {
                        let x = (sx * factor + dx).min(w - 1);
                        let y = (sy * factor + dy).min(h - 1);
                        let c = kazupc_hal::read(backdrop.base + 4 * (y * backdrop.pitch + x));
                        sum[0] += c & 0xff;
                        sum[1] += (c >> 8) & 0xff;
                        sum[2] += (c >> 16) & 0xff;
                    }
                }
                buf_a[sy * small_w + sx] =
                    (sum[0] / 4) | ((sum[1] / 4) << 8) | ((sum[2] / 4) << 16);
            }
        }
        // Two box-blur passes approximate a Gaussian. Radius in
        // small pixels so the full-resolution radius stays near
        // BLUR_RADIUS_PX at any downsample factor.
        let radius = (BLUR_RADIUS_PX / factor).max(1);
        box_blur(buf_a, buf_b, small_w, small_h, radius);
        box_blur(buf_b, buf_a, small_w, small_h, radius);
        for pixel in buf_a.iter_mut() {
            *pixel = darken_pixel(*pixel);
        }
        backdrop.valid = true;
        backdrop
    }

    /// Paint the blurred backdrop over the whole frame except
    /// `exclude` (the opaque panel drawn afterwards). Falls
    /// back to a translucent black dim when the capture is
    /// invalid or the display mode changed since capture.
    pub fn paint(&self, ui: &Ui, exclude: Rect) {
        if !self.valid
            || ui.display.width != self.width
            || ui.display.height != self.height
            || ui.display.base != self.base
            || ui.display.pitch != self.pitch
        {
            ui.rect(0, 0, ui.display.width, ui.display.height, 0x66000000);
            return;
        }
        let (small, _) = self.buffers();
        let (w, h) = (self.width as usize, self.height as usize);
        // Vertical blend of two small rows, reused across the
        // output row; at most MAX_SMALL_W entries.
        let mut row = [0u32; MAX_SMALL_W];
        for y in 0..h {
            let sy = (y / self.factor).min(self.small_h - 1);
            let sy1 = (sy + 1).min(self.small_h - 1);
            let ty = ((y % self.factor) * 256 / self.factor) as u32;
            for sx in 0..self.small_w {
                row[sx] = blend(
                    small[sy * self.small_w + sx],
                    small[sy1 * self.small_w + sx],
                    ty,
                );
            }
            let ranges: [(usize, usize); 2] =
                if y as i32 >= exclude.y && (y as i32) < exclude.y + exclude.h {
                    [
                        (0, exclude.x.max(0) as usize),
                        ((exclude.x + exclude.w).max(0) as usize, w),
                    ]
                } else {
                    [(0, w), (0, 0)]
                };
            for (x0, x1) in ranges {
                for x in x0.min(w)..x1.min(w) {
                    let sx = (x / self.factor).min(self.small_w - 1);
                    let sx1 = (sx + 1).min(self.small_w - 1);
                    let tx = ((x % self.factor) * 256 / self.factor) as u32;
                    let c = blend(row[sx], row[sx1], tx);
                    kazupc_hal::write(self.base + 4 * (y * self.pitch + x), c);
                }
            }
        }
    }

    /// The two downsampled scratch buffers in VRAM past the
    /// active frame. Only valid after the size checks in
    /// `capture`; `paint` re-checks the mode before use.
    fn buffers(&self) -> (&'static mut [u32], &'static mut [u32]) {
        let start = self.base + 4 * (self.width as usize * self.height as usize);
        let len = self.small_w * self.small_h;
        // SAFETY: capture verified both buffers fit in VRAM
        // capacity past the active frame, and firmware is
        // single-threaded here, so no other code touches them
        // while the backdrop is alive.
        unsafe {
            (
                core::slice::from_raw_parts_mut(start as *mut u32, len),
                core::slice::from_raw_parts_mut((start + 4 * len) as *mut u32, len),
            )
        }
    }
}

/// Blend two XRGB8888 pixels; `t` is 0..=256 toward `b`.
fn blend(a: u32, b: u32, t: u32) -> u32 {
    let rb = (((a & 0xff00ff) * (256 - t) + (b & 0xff00ff) * t) >> 8) & 0xff00ff;
    let g = (((a & 0x00ff00) * (256 - t) + (b & 0x00ff00) * t) >> 8) & 0x00ff00;
    rb | g
}

/// Darken one XRGB8888 pixel to about 75% brightness.
pub fn darken_pixel(c: u32) -> u32 {
    let r = ((c >> 16) & 0xff) * 3 / 4;
    let g = ((c >> 8) & 0xff) * 3 / 4;
    let b = (c & 0xff) * 3 / 4;
    (r << 16) | (g << 8) | b
}

/// Separable box blur of an XRGB8888 image with a sliding
/// window, so cost is independent of radius. `src` and `dst`
/// must both hold `w * h` pixels and must not overlap. Images
/// wider or taller than MAX_SMALL_W are left unchanged.
pub fn box_blur(src: &[u32], dst: &mut [u32], w: usize, h: usize, radius: usize) {
    if w == 0 || h == 0 || w > MAX_SMALL_W || h > MAX_SMALL_W {
        return;
    }
    if src.len() < w * h || dst.len() < w * h {
        return;
    }
    let radius = radius.min(w.max(h));
    let mut row = [0u32; MAX_SMALL_W];
    // Horizontal pass: src -> dst.
    for y in 0..h {
        blur_line(&src[y * w..(y + 1) * w], &mut row[..w], radius);
        dst[y * w..(y + 1) * w].copy_from_slice(&row[..w]);
    }
    // Vertical pass: dst -> dst column by column.
    let mut column = [0u32; MAX_SMALL_W];
    let mut blurred = [0u32; MAX_SMALL_W];
    for x in 0..w {
        for y in 0..h {
            column[y] = dst[y * w + x];
        }
        blur_line(&column[..h], &mut blurred[..h], radius);
        for y in 0..h {
            dst[y * w + x] = blurred[y];
        }
    }
}

/// One-dimensional sliding-window box blur with edge clamping.
fn blur_line(src: &[u32], dst: &mut [u32], radius: usize) {
    let n = src.len();
    if n == 0 {
        return;
    }
    let mut sum = [0u32; 3];
    for i in 0..=radius.min(n - 1) {
        add(&mut sum, src[i]);
    }
    // The window for output x covers [x - radius, x + radius]
    // clamped to the line; clamped samples count repeatedly,
    // which keeps edges from darkening.
    for _ in 0..radius {
        add(&mut sum, src[0]);
    }
    let count = (2 * radius + 1) as u32;
    for x in 0..n {
        dst[x] = (sum[0] / count) | ((sum[1] / count) << 8) | ((sum[2] / count) << 16);
        let leaving = src[x.saturating_sub(radius)];
        let entering = src[(x + radius + 1).min(n - 1)];
        sub(&mut sum, leaving);
        add(&mut sum, entering);
    }
}

fn add(sum: &mut [u32; 3], c: u32) {
    sum[0] += c & 0xff;
    sum[1] += (c >> 8) & 0xff;
    sum[2] += (c >> 16) & 0xff;
}

fn sub(sum: &mut [u32; 3], c: u32) {
    sum[0] -= c & 0xff;
    sum[1] -= (c >> 8) & 0xff;
    sum[2] -= (c >> 16) & 0xff;
}
