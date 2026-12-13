use crate::{BusError, MemAttrs, MemOps, MemResult};
use rsemu_core::space::{MappingId, RamStore};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

/// Largest mode a guest can select through the present mode
/// registers. VRAM is allocated for this size up front so growing
/// the resolution never needs a remap.
pub(crate) const MAX_WIDTH: u32 = 3840;
pub(crate) const MAX_HEIGHT: u32 = 2160;
pub(crate) const VRAM_CAPACITY: usize = MAX_WIDTH as usize * MAX_HEIGHT as usize * 4;

/// Current display mode, shared by the display, its present device
/// and its GPU. The host config only sets the initial mode; the
/// guest changes it through the present mode registers.
pub(crate) type DisplayMode = Arc<Mutex<(u32, u32)>>;

pub(crate) fn mode_len(mode: (u32, u32)) -> usize {
    mode.0 as usize * mode.1 as usize * 4
}

pub type DisplayId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayConfig {
    pub width: u32,
    pub height: u32,
    pub refresh_rate: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayInfo {
    pub id: DisplayId,
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    pub vram_addr: u64,
    pub refresh_rate: u32,
}

pub struct Frame {
    pub display_id: DisplayId,
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub(crate) struct Display {
    pub info: DisplayInfo,
    pub mode: DisplayMode,
    pub mapping: MappingId,
    pub vram: Arc<RamStore>,
    /// Last frame capture; captures are rate-limited, not gridded,
    /// so a vsync-paced present is captured immediately instead of
    /// waiting for an unrelated capture deadline (judder).
    pub last_capture: Option<Instant>,
    /// At most one retired capture is kept for pixel storage reuse.
    pub last_frame: Option<Arc<Frame>>,
    pub spare_pixels: Vec<u8>,
    /// Next vsync deadline; raises the display's IRQ bit.
    pub next_vsync: Option<Instant>,
    pub present: Option<(MappingId, Arc<Present>, u64)>,
    /// Assigned present BAR base, released on display removal.
    pub present_base: Option<u64>,
    /// Assigned GPU mapping and BAR base, released on removal.
    pub gpu: Option<(MappingId, u64)>,
}

impl Display {
    /// DisplayInfo with the current guest-selected mode filled in.
    pub fn current_info(&self) -> DisplayInfo {
        let (width, height) = *self.mode.lock().unwrap();
        DisplayInfo {
            width,
            height,
            ..self.info
        }
    }
}

/// Keep exact-size capture buffers only, so a mode change doesn't retain
/// an old large allocation or grow it with amortized Vec capacity.
pub(crate) fn capture_buffer(pixels: Vec<u8>, len: usize) -> Vec<u8> {
    if pixels.capacity() == len {
        pixels
    } else {
        Vec::with_capacity(len)
    }
}

pub(crate) fn allocate(c: DisplayConfig) -> Result<Arc<RamStore>, String> {
    if c.width == 0
        || c.width > MAX_WIDTH
        || c.height == 0
        || c.height > MAX_HEIGHT
        || c.refresh_rate == 0
        || c.refresh_rate > 1000
    {
        return Err("Invalid display configuration".into());
    }
    // Allocate the full max-mode capacity regardless of the initial
    // mode so the guest can grow the resolution later.
    let len = VRAM_CAPACITY as u64;
    let store = RamStore::try_new(len).map_err(|e| format!("{e:?}"))?;
    Ok(Arc::new(store))
}

#[derive(Debug)]
pub(crate) struct Present {
    // The same RAM allocation mapped as this display's VRAM. Reads
    // through RamStore are atomic and have no bus side effects.
    vram: Arc<RamStore>,
    mode: DisplayMode,
    scanout: Mutex<Scanout>,
    // Keep vblank independent of full VRAM reads on secondary harts.
    full_submit: Mutex<()>,
}

type Cursor = [u32; 387];

#[derive(Debug)]
struct Scanout {
    initial_mode: (u32, u32),
    pending_mode: (u32, u32),
    mode: (u32, u32),
    rect: [u32; 4],
    cursor: Cursor,
    shown_cursor: Cursor,
    cursor_dirty: bool,
    pending: Pending,
    front: Vec<u8>,
    generation: u64,
    mode_epoch: u64,
}

#[derive(Debug, Default)]
struct Pending {
    full: bool,
    pixels: Vec<u8>,
    // Assigned lazily if another full present arrives before the queued
    // image flips. Never reuse a buffer that can still be scanned out.
    spare_full: Vec<u8>,
    patches: Vec<(Rect, usize)>,
    patch_bytes: Vec<u8>,
    patch_used: usize,
}

#[derive(Debug, Clone, Copy)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

impl Rect {
    fn clipped([x, y, w, h]: [u32; 4], (width, height): (u32, u32)) -> Option<Self> {
        let w = w.min(width.saturating_sub(x));
        let h = h.min(height.saturating_sub(y));
        (w != 0 && h != 0).then_some(Self {
            x: x as usize,
            y: y as usize,
            w: w as usize,
            h: h as usize,
        })
    }

    fn rows(self, width: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
        (self.y..self.y + self.h).map(move |y| {
            let start = (y * width + self.x) * 4;
            start..start + self.w * 4
        })
    }
}

impl Pending {
    fn clear_patches(&mut self) {
        self.patches.clear();
        self.patch_used = 0;
    }

    fn apply_patches(patches: &[(Rect, usize)], bytes: &[u8], front: &mut [u8], width: usize) {
        for &(rect, offset) in patches {
            for (i, row) in rect.rows(width).enumerate() {
                let start = offset + i * rect.w * 4;
                front[row].copy_from_slice(&bytes[start..start + rect.w * 4]);
            }
        }
    }

    fn full(&mut self, vram: &RamStore, len: usize) -> MemResult {
        self.pixels.resize(len, 0);
        vram.read_at(0, &mut self.pixels)?;
        self.full = true;
        self.clear_patches();
        Ok(())
    }

    fn partial(&mut self, vram: &RamStore, front: &[u8], width: usize, rect: Rect) -> MemResult {
        let len = rect.w * rect.h * 4;
        let end = self.patch_used + len;
        // Bound the queued work and extra allocation even when the
        // guest submits many overlapping rectangles before vblank.
        if !self.full && (self.patches.len() == 64 || end > (front.len() / 2).min(1024 * 1024)) {
            self.pixels.resize(front.len(), 0);
            self.pixels.copy_from_slice(front);
            // Keep earlier patches, including overlaps, in submit order.
            Self::apply_patches(&self.patches, &self.patch_bytes, &mut self.pixels, width);
            self.full = true;
            self.clear_patches();
        }
        if self.full {
            if rect.w == width {
                let start = rect.y * width * 4;
                vram.read_at(start as u64, &mut self.pixels[start..start + len])?;
            } else {
                for row in rect.rows(width) {
                    vram.read_at(row.start as u64, &mut self.pixels[row])?;
                }
            }
        } else {
            if self.patch_bytes.len() < end {
                self.patch_bytes.resize(end, 0);
            }
            let bytes = &mut self.patch_bytes[self.patch_used..end];
            if rect.w == width {
                vram.read_at((rect.y * width * 4) as u64, bytes)?;
            } else {
                for (row, dst) in rect.rows(width).zip(bytes.chunks_exact_mut(rect.w * 4)) {
                    vram.read_at(row.start as u64, dst)?;
                }
            }
            self.patches.push((rect, self.patch_used));
            self.patch_used = end;
        }
        Ok(())
    }
}

impl Present {
    pub fn new(vram: Arc<RamStore>, mode: DisplayMode) -> Self {
        let initial_mode = *mode.lock().unwrap();
        Self {
            vram,
            mode,
            scanout: Mutex::new(Scanout {
                initial_mode,
                pending_mode: initial_mode,
                mode: initial_mode,
                rect: [0; 4],
                cursor: [0; 387],
                shown_cursor: [0; 387],
                cursor_dirty: false,
                pending: Pending::default(),
                front: vec![0; mode_len(initial_mode)],
                generation: 0,
                mode_epoch: 0,
            }),
            full_submit: Mutex::new(()),
        }
    }

    fn submit_full(&self) -> MemResult {
        let _submit = self.full_submit.lock().unwrap();
        let (epoch, len, mut pixels) = {
            let mut s = self.scanout.lock().unwrap();
            let spare = if s.pending.full {
                &mut s.pending.spare_full
            } else {
                &mut s.pending.pixels
            };
            let pixels = std::mem::take(spare);
            (s.mode_epoch, s.front.len(), pixels)
        };
        pixels.resize(len, 0);
        self.vram.read_at(0, &mut pixels)?;
        let mut s = self.scanout.lock().unwrap();
        // Reset and mode apply discard earlier submissions, even for a
        // mode with the same pixel count. Do not resurrect a stale snapshot.
        if s.mode_epoch == epoch {
            let old = std::mem::replace(&mut s.pending.pixels, pixels);
            if !old.is_empty() && s.pending.spare_full.is_empty() {
                s.pending.spare_full = old;
            }
            s.pending.full = true;
            s.pending.clear_patches();
        }
        Ok(())
    }

    /// Scan out the queued snapshots before the machine raises the vsync IRQ.
    pub fn flip(&self) {
        let mut s = self.scanout.lock().unwrap();
        let Scanout {
            pending,
            front,
            mode,
            ..
        } = &mut *s;
        let changed = if pending.full {
            std::mem::swap(front, &mut pending.pixels);
            pending.full = false;
            true
        } else if !pending.patches.is_empty() {
            Pending::apply_patches(
                &pending.patches,
                &pending.patch_bytes,
                front,
                mode.0 as usize,
            );
            pending.clear_patches();
            true
        } else {
            false
        };
        if std::mem::take(&mut s.cursor_dirty) {
            s.shown_cursor = s.cursor;
        } else if !changed {
            return;
        }
        s.generation = s.generation.wrapping_add(1);
    }

    fn set_mode(&self, s: &mut Scanout, mode: (u32, u32)) {
        s.mode = mode;
        s.mode_epoch = s.mode_epoch.wrapping_add(1);
        s.pending = Pending::default();
        s.cursor_dirty = false;
        s.front = vec![0; mode_len(mode)];
        s.generation = s.generation.wrapping_add(1);
        *self.mode.lock().unwrap() = mode;
    }

    /// Restore the configured mode and clear scanout, the cursor and any queued flip.
    pub fn reset(&self) -> u64 {
        let mut s = self.scanout.lock().unwrap();
        let initial = s.initial_mode;
        s.pending_mode = initial;
        s.cursor.fill(0);
        s.shown_cursor.fill(0);
        self.set_mode(&mut s, initial);
        s.generation
    }

    /// A config edit landing on the guest's current mode only changes the reset default.
    pub fn host_set_initial(&self, width: u32, height: u32) {
        let mut s = self.scanout.lock().unwrap();
        s.initial_mode = (width, height);
        s.pending_mode = s.initial_mode;
    }

    pub fn host_set_mode(&self, width: u32, height: u32) {
        let mut s = self.scanout.lock().unwrap();
        let mode = (width, height);
        s.initial_mode = mode;
        s.pending_mode = mode;
        self.set_mode(&mut s, mode);
    }

    pub fn generation(&self) -> u64 {
        self.scanout.lock().unwrap().generation
    }

    pub fn release_spares(&self) {
        let mut s = self.scanout.lock().unwrap();
        s.pending.spare_full = Vec::new();
        if !s.pending.full {
            s.pending.pixels = Vec::new();
        }
    }

    pub fn capture(&self, display_id: DisplayId, pixels: Vec<u8>) -> Frame {
        let (generation, (width, height), mut pixels, cursor) = {
            let s = self.scanout.lock().unwrap();
            let mut pixels = capture_buffer(pixels, s.front.len());
            pixels.clear();
            pixels.extend_from_slice(&s.front);
            (
                s.generation,
                s.mode,
                pixels,
                (s.shown_cursor[2] != 0).then(|| s.shown_cursor),
            )
        };
        if let Some(c) = cursor {
            for j in 0..24 {
                for i in 0..16 {
                    let x = i64::from(c[0] as i32) + i;
                    let y = i64::from(c[1] as i32) + j;
                    let color = c[3 + (j * 16 + i) as usize];
                    if color >> 24 == 0
                        || x < 0
                        || y < 0
                        || x >= i64::from(width)
                        || y >= i64::from(height)
                    {
                        continue;
                    }
                    let k = (y as usize * width as usize + x as usize) * 4;
                    pixels[k..k + 4].copy_from_slice(&(color & 0xffffff).to_le_bytes());
                }
            }
        }
        Frame {
            display_id,
            generation,
            width,
            height,
            pixels,
        }
    }
}

impl MemOps for Present {
    fn read(&self, o: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        if d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        let s = self.scanout.lock().unwrap();
        let value = match o {
            0 => s.generation as u32,
            1568 => s.mode.0,
            1572 => s.mode.1,
            _ => return Err(BusError::BadAccess),
        };
        d.copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    fn write(&self, o: u64, d: &[u8], _: MemAttrs) -> MemResult {
        let v = u32::from_le_bytes(d.try_into().map_err(|_| BusError::BadAccess)?);
        if o == 0 {
            match v {
                0 => return Ok(()),
                1 => return self.submit_full(),
                _ => {}
            }
        }
        let mut s = self.scanout.lock().unwrap();
        match o {
            1568 => s.pending_mode.0 = v,
            1572 => s.pending_mode.1 = v,
            1576 if v == 1 => {
                let mode = s.pending_mode;
                if (64..=MAX_WIDTH).contains(&mode.0) && (64..=MAX_HEIGHT).contains(&mode.1) {
                    s.shown_cursor = s.cursor;
                    self.set_mode(&mut s, mode);
                }
            }
            20..1568 if o.is_multiple_of(4) => {
                s.cursor[((o - 20) / 4) as usize] = v;
                s.cursor_dirty = true;
            }
            4..=16 if o.is_multiple_of(4) => s.rect[(o / 4 - 1) as usize] = v,
            0 if v == 2 => {
                if let Some(rect) = Rect::clipped(s.rect, s.mode) {
                    let Scanout {
                        pending,
                        front,
                        mode,
                        ..
                    } = &mut *s;
                    if (rect.w, rect.h) == (mode.0 as usize, mode.1 as usize) {
                        pending.full(&self.vram, front.len())?;
                    } else {
                        pending.partial(&self.vram, front, mode.0 as usize, rect)?;
                    }
                }
            }
            _ => return Err(BusError::BadAccess),
        }
        Ok(())
    }
}
