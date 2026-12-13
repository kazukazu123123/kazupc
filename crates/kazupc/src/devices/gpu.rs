use crate::devices::display::DisplayMode;
use crate::{BusError, MemAttrs, MemOps, MemResult};
use rsemu_core::space::AddressSpace;
use std::sync::{Arc, Mutex, Weak};

#[derive(Debug)]
pub(crate) struct Gpu {
    space: Weak<AddressSpace>,
    vram_addr: u64,
    mode: DisplayMode,
    regs: Mutex<[u32; 7]>,
    source: Mutex<[u32; 2]>,
}

impl Gpu {
    pub(crate) fn reset(&self) {
        *self.regs.lock().unwrap() = [0; 7];
        *self.source.lock().unwrap() = [0; 2];
    }

    pub fn new(space: &Arc<AddressSpace>, vram_addr: u64, mode: DisplayMode) -> Self {
        Self {
            space: Arc::downgrade(space),
            vram_addr,
            mode,
            regs: Mutex::new([0; 7]),
            source: Mutex::new([0; 2]),
        }
    }
}

impl MemOps for Gpu {
    fn read(&self, o: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        if d.len() != 4 || !o.is_multiple_of(4) {
            return Err(BusError::BadAccess);
        }
        let (width, height) = *self.mode.lock().unwrap();
        let value = match o {
            0..=24 => self.regs.lock().unwrap()[(o / 4) as usize],
            28 => width,
            32 => height,
            36 => width * 4,
            40 => 1, // XRGB8888, little endian
            44 => self.vram_addr as u32,
            48 => (self.vram_addr >> 32) as u32,
            52 | 56 => self.source.lock().unwrap()[((o - 52) / 4) as usize],
            _ => return Err(BusError::BadAccess),
        };
        d.copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    fn write(&self, o: u64, d: &[u8], _: MemAttrs) -> MemResult {
        if d.len() == 4 && matches!(o, 52 | 56) {
            self.source.lock().unwrap()[((o - 52) / 4) as usize] =
                u32::from_le_bytes(d.try_into().unwrap());
            return Ok(());
        }
        if !o.is_multiple_of(4) || o >= 28 || d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        let v = u32::from_le_bytes(d.try_into().unwrap());
        let mut r = self.regs.lock().unwrap();
        if o == 24 {
            if v == 0 || v == r[6] || v == r[6] + 1 && v <= 3 {
                r[6] = v;
            }
            return Ok(());
        }
        r[(o / 4) as usize] = v;
        if o != 20 || r[6] != 3 {
            return Ok(());
        }
        let space = self.space.upgrade().ok_or(BusError::BadAccess)?;
        let [x, y, w, h, c, _, _] = *r;
        let (width, height) = *self.mode.lock().unwrap();
        if v != 3 && (x >= width || y >= height) {
            return Ok(());
        }
        if v == 1 {
            let w = w.min(width - x);
            let h = h.min(height - y);
            let a = c >> 24;
            if a == 0 {
                return Ok(());
            }
            let mut row = (c & 0xffffff).to_le_bytes().repeat(w as usize);
            for j in y..y + h {
                let dst = self.vram_addr + (u64::from(j) * u64::from(width) + u64::from(x)) * 4;
                if a != 255 {
                    space.read_bytes(dst, &mut row, MemAttrs::DEBUG)?;
                    for pixel in row.as_chunks_mut::<4>().0 {
                        blend(pixel, c, a);
                    }
                }
                space.write_bytes(dst, &row, MemAttrs::DEBUG)?;
            }
        } else if v == 3 {
            // Alpha8 mask in guest memory, tightly packed, signed destination.
            if w == 0 || h == 0 || w > 4096 || h > 4096 || u64::from(w) * u64::from(h) > 1048576 {
                return Err(BusError::BadAccess);
            }
            let src = *self.source.lock().unwrap();
            let addr = u64::from(src[0]) | (u64::from(src[1]) << 32);
            let mut mask = vec![0; w as usize * h as usize];
            space.read_bytes(addr, &mut mask, MemAttrs::DEBUG)?;
            let dx = x as i32 as i64;
            let dy = y as i32 as i64;
            let x0 = dx.max(0);
            let x1 = (dx + i64::from(w)).min(i64::from(width));
            let y0 = dy.max(0);
            let y1 = (dy + i64::from(h)).min(i64::from(height));
            if x1 <= x0 || y1 <= y0 {
                return Ok(());
            }
            let mut row = vec![0; (x1 - x0) as usize * 4];
            for py in y0..y1 {
                let dst = self.vram_addr + (py as u64 * u64::from(width) + x0 as u64) * 4;
                space.read_bytes(dst, &mut row, MemAttrs::DEBUG)?;
                for (i, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let a =
                        (u32::from(mask[(py - dy) as usize * w as usize + (x0 - dx) as usize + i])
                            * (c >> 24)
                            + 127)
                            / 255;
                    if a == 0 {
                        continue;
                    }
                    blend(pixel, c, a);
                }
                space.write_bytes(dst, &row, MemAttrs::DEBUG)?;
            }
        } else if v == 4 {
            // Overlap-safe VRAM rectangle copy; source registers are x/y.
            let [sx, sy] = *self.source.lock().unwrap();
            if sx >= width || sy >= height {
                return Ok(());
            }
            let w = w.min(width - x).min(width - sx);
            let h = h.min(height - y).min(height - sy);
            let mut row = vec![0; w as usize * 4];
            for j in 0..h {
                let j = if y > sy { h - 1 - j } else { j };
                let src =
                    self.vram_addr + (u64::from(sy + j) * u64::from(width) + u64::from(sx)) * 4;
                let dst = self.vram_addr + (u64::from(y + j) * u64::from(width) + u64::from(x)) * 4;
                space.read_bytes(src, &mut row, MemAttrs::DEBUG)?;
                space.write_bytes(dst, &row, MemAttrs::DEBUG)?;
            }
        } else if v == 2 {
            let glyph = font(w as u8);
            for (j, bits) in glyph.iter().enumerate() {
                for i in 0..5 {
                    if bits & (1 << (4 - i)) != 0 && x + i < width && y + (j as u32) < height {
                        let a = c >> 24;
                        if a == 0 {
                            continue;
                        }
                        let dst = self.vram_addr
                            + (u64::from(y + j as u32) * u64::from(width) + u64::from(x + i)) * 4;
                        let mut pixel = (c & 0xffffff).to_le_bytes();
                        if a != 255 {
                            space.read_bytes(dst, &mut pixel, MemAttrs::DEBUG)?;
                            blend(&mut pixel, c, a);
                        }
                        space.write_bytes(dst, &pixel, MemAttrs::DEBUG)?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn blend(pixel: &mut [u8], c: u32, a: u32) {
    for (k, p) in pixel[..3].iter_mut().enumerate() {
        *p = ((((c >> (k * 8)) & 255) * a + u32::from(*p) * (255 - a) + 127) / 255) as u8;
    }
    pixel[3] = 0;
}

fn font(c: u8) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        b'A' => [14, 17, 17, 31, 17, 17, 17],
        b'B' => [30, 17, 17, 30, 17, 17, 30],
        b'C' => [14, 17, 16, 16, 16, 17, 14],
        b'D' => [30, 17, 17, 17, 17, 17, 30],
        b'E' => [31, 16, 16, 30, 16, 16, 31],
        b'F' => [31, 16, 16, 30, 16, 16, 16],
        b'G' => [14, 17, 16, 23, 17, 17, 14],
        b'H' => [17, 17, 17, 31, 17, 17, 17],
        b'I' => [14, 4, 4, 4, 4, 4, 14],
        b'J' => [7, 2, 2, 2, 18, 18, 12],
        b'K' => [17, 18, 20, 24, 20, 18, 17],
        b'L' => [16, 16, 16, 16, 16, 16, 31],
        b'M' => [17, 27, 21, 21, 17, 17, 17],
        b'N' => [17, 25, 21, 19, 17, 17, 17],
        b'O' => [14, 17, 17, 17, 17, 17, 14],
        b'P' => [30, 17, 17, 30, 16, 16, 16],
        b'Q' => [14, 17, 17, 17, 21, 18, 13],
        b'R' => [30, 17, 17, 30, 20, 18, 17],
        b'S' => [15, 16, 16, 14, 1, 1, 30],
        b'T' => [31, 4, 4, 4, 4, 4, 4],
        b'U' => [17, 17, 17, 17, 17, 17, 14],
        b'V' => [17, 17, 17, 17, 17, 10, 4],
        b'W' => [17, 17, 17, 21, 21, 21, 10],
        b'X' => [17, 17, 10, 4, 10, 17, 17],
        b'Y' => [17, 17, 10, 4, 4, 4, 4],
        b'Z' => [31, 1, 2, 4, 8, 16, 31],
        b'0' => [14, 17, 19, 21, 25, 17, 14],
        b'1' => [4, 12, 4, 4, 4, 4, 14],
        b'2' => [14, 17, 1, 2, 4, 8, 31],
        b'3' => [30, 1, 1, 14, 1, 1, 30],
        b'4' => [2, 6, 10, 18, 31, 2, 2],
        b'5' => [31, 16, 16, 30, 1, 1, 30],
        b'6' => [14, 16, 16, 30, 17, 17, 14],
        b'7' => [31, 1, 2, 4, 8, 8, 8],
        b'8' => [14, 17, 17, 14, 17, 17, 14],
        b'9' => [14, 17, 17, 15, 1, 1, 14],
        b'.' => [0, 0, 0, 0, 0, 12, 12],
        b'/' => [1, 2, 2, 4, 8, 8, 16],
        b'%' => [17, 2, 4, 8, 17, 0, 0],
        b':' => [0, 4, 4, 0, 4, 4, 0],
        b' ' => [0; 7],
        _ => [14, 17, 1, 2, 4, 0, 4],
    }
}
