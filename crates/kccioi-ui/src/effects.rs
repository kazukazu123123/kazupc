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
/// The pristine Setup frame is kept in scratch (full-resolution
/// when it fits, otherwise downsampled), so every animation
/// frame can re-capture the whole backdrop and re-blur it at a
/// strength from 0 (sharp, undarkened) to 1000 permille, which
/// the boot menu presents as level 5. Painting back is a
/// bilinear upscale. If the display mode changes after
/// capture, painting falls back to the plain dim.
pub struct BlurredBackdrop {
    width: i32,
    height: i32,
    base: usize,
    pitch: usize,
    small_w: usize,
    small_h: usize,
    factor: usize,
    full_copy: bool,
    valid: bool,
}

/// Blur radius in downsampled pixels for a strength in
/// permille (0..=1000, presented as levels 0..=5). Level 5
/// keeps the full-resolution radius near BLUR_RADIUS_PX at any
/// downsample factor; level 0 is no blur at all.
pub fn blur_radius(strength: u32, factor: usize) -> usize {
    let max = (BLUR_RADIUS_PX / factor.max(1)).max(1);
    max * strength.min(1000) as usize / 1000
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
            full_copy: false,
            valid: false,
        };
        if width <= 0 || height <= 0 || backdrop.base == 0 || backdrop.pitch == 0 {
            return backdrop;
        }
        let (w, h) = (width as usize, height as usize);
        let factor = 4usize
            .max(w.div_ceil(MAX_SMALL_W))
            .max(h.div_ceil(MAX_SMALL_H));
        let small_w = w.div_ceil(factor);
        let small_h = h.div_ceil(factor);
        let small = small_w * small_h;
        let frame = backdrop.pitch * h;
        // Scratch layout past the active frame: an optional
        // full-resolution pristine copy, then three downsampled
        // buffers (sharp source, blur work, blur ping-pong).
        // Prefer the full copy so strength 0 is truly sharp;
        // fall back to the downsampled source alone when the
        // mode is too large for both.
        backdrop.full_copy = frame + w * h + 3 * small <= VRAM_PIXELS;
        if !backdrop.full_copy && frame + 3 * small > VRAM_PIXELS {
            return backdrop;
        }
        backdrop.factor = factor;
        backdrop.small_w = small_w;
        backdrop.small_h = small_h;
        backdrop.valid = true;
        if backdrop.full_copy {
            let (full, sharp, _, _) = backdrop.scratch();
            let full = full.expect("full copy checked above");
            for y in 0..h {
                for x in 0..w {
                    full[y * w + x] =
                        kazupc_hal::read(backdrop.base + 4 * (y * backdrop.pitch + x));
                }
            }
            backdrop.downsample(full, w, sharp);
        } else {
            // No room for the pristine frame: downsample straight
            // from VRAM once; later frames re-blur this source.
            let (_, sharp, _, _) = backdrop.scratch();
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
                    sharp[sy * small_w + sx] =
                        (sum[0] / 4) | ((sum[1] / 4) << 8) | ((sum[2] / 4) << 16);
                }
            }
        }
        backdrop.capture_frame(1000);
        backdrop
    }

    /// Downsample a pristine frame (row stride `stride`) into
    /// the sharp source buffer with a 2x2 sample average per
    /// block; the blur that follows hides the aliasing.
    fn downsample(&self, src: &[u32], stride: usize, sharp: &mut [u32]) {
        let (w, h) = (self.width as usize, self.height as usize);
        let factor = self.factor;
        for sy in 0..self.small_h {
            for sx in 0..self.small_w {
                let mut sum = [0u32; 3];
                for dy in [factor / 4, (3 * factor) / 4] {
                    for dx in [factor / 4, (3 * factor) / 4] {
                        let x = (sx * factor + dx).min(w - 1);
                        let y = (sy * factor + dy).min(h - 1);
                        let c = src[y * stride + x];
                        sum[0] += c & 0xff;
                        sum[1] += (c >> 8) & 0xff;
                        sum[2] += (c >> 16) & 0xff;
                    }
                }
                sharp[sy * self.small_w + sx] =
                    (sum[0] / 4) | ((sum[1] / 4) << 8) | ((sum[2] / 4) << 16);
            }
        }
    }

    /// Re-capture the whole backdrop for one animation frame
    /// and blur it at `strength` permille (0..=1000, levels
    /// 0..=5): the pristine frame is downsampled again, two
    /// box-blur passes (a Gaussian approximation) run at the
    /// scaled radius, and the result is mixed back toward the
    /// sharp source and darkened in proportion to strength, so
    /// intermediate levels are smooth rather than stepped.
    /// The painted buffer is ready for `paint` afterwards.
    pub fn capture_frame(&self, strength: u32) {
        if !self.valid {
            return;
        }
        let strength = strength.min(1000);
        let (full, sharp, work, ping) = self.scratch();
        if let Some(full) = full {
            let w = self.width as usize;
            self.downsample(full, w, sharp);
        }
        work.copy_from_slice(sharp);
        let radius = blur_radius(strength, self.factor);
        if radius > 0 {
            box_blur(work, ping, self.small_w, self.small_h, radius);
            box_blur(ping, work, self.small_w, self.small_h, radius);
        }
        // Mix sharp -> blurred and darken 100% -> 75%, both in
        // proportion to strength.
        let t = strength * 256 / 1000;
        let brightness = 256 - 64 * strength / 1000;
        for (pixel, &sharp_pixel) in work.iter_mut().zip(sharp.iter()) {
            *pixel = scale_pixel(blend(sharp_pixel, *pixel, t), brightness);
        }
    }

    /// Capture this frame at `strength` permille and paint it.
    pub fn paint_strength(&self, ui: &Ui, exclude: Rect, strength: u32) {
        self.capture_frame(strength);
        self.paint(ui, exclude);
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
        let (_, _, small, _) = self.scratch();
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

    /// The scratch buffers in VRAM past the active frame: the
    /// optional full-resolution pristine copy, the downsampled
    /// sharp source, the blurred result `paint` reads, and the
    /// blur ping-pong. Only valid after the size checks in
    /// `capture`; `paint` re-checks the mode before use.
    fn scratch(
        &self,
    ) -> (
        Option<&'static mut [u32]>,
        &'static mut [u32],
        &'static mut [u32],
        &'static mut [u32],
    ) {
        let start = self.base + 4 * (self.pitch * self.height as usize);
        let full_len = if self.full_copy {
            self.width as usize * self.height as usize
        } else {
            0
        };
        let len = self.small_w * self.small_h;
        // SAFETY: capture verified every buffer fits in VRAM
        // capacity past the active frame, the ranges are
        // disjoint, and firmware is single-threaded here, so no
        // other code touches them while the backdrop is alive.
        unsafe {
            let full = if self.full_copy {
                Some(core::slice::from_raw_parts_mut(start as *mut u32, full_len))
            } else {
                None
            };
            let sharp_at = start + 4 * full_len;
            (
                full,
                core::slice::from_raw_parts_mut(sharp_at as *mut u32, len),
                core::slice::from_raw_parts_mut((sharp_at + 4 * len) as *mut u32, len),
                core::slice::from_raw_parts_mut((sharp_at + 8 * len) as *mut u32, len),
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

/// Scale one XRGB8888 pixel's brightness; `t` is 0..=256,
/// where 256 is unchanged and 192 is about 75%.
pub fn scale_pixel(c: u32, t: u32) -> u32 {
    let t = t.min(256);
    let rb = ((c & 0xff00ff) * t >> 8) & 0xff00ff;
    let g = ((c & 0x00ff00) * t >> 8) & 0x00ff00;
    rb | g
}

/// Darken one XRGB8888 pixel to about 75% brightness.
pub fn darken_pixel(c: u32) -> u32 {
    scale_pixel(c, 192)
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
