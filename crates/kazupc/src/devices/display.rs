use rsemu_core::space::{MappingId, RamStore, Region};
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
    /// Last frame capture; captures are rate-limited, not gridded,
    /// so a vsync-paced present is captured immediately instead of
    /// waiting for an unrelated capture deadline (judder).
    pub last_capture: Option<Instant>,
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

pub(crate) fn allocate(c: DisplayConfig) -> Result<Region, String> {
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
    Ok(Region::ram("display-vram", Arc::new(store)))
}

#[derive(Debug)]
pub(crate) struct Present {
    space: std::sync::Weak<rsemu_core::space::AddressSpace>,
    address: u64,
    mode: DisplayMode,
    /// Configured mode restored on reset, like a real display
    /// returning to its firmware/default mode after a reboot.
    /// Behind a mutex so a live config edit can move it.
    initial: std::sync::Mutex<(u32, u32)>,
    /// Pending mode from the mode width/height registers; applied
    /// (and validated) when the guest writes 1 to the apply register.
    pending: std::sync::Mutex<(u32, u32)>,
    rect: std::sync::Mutex<[u32; 4]>,
    /// Cursor plane as written by the guest; becomes visible at
    /// the next flip, like the frame itself.
    cursor: std::sync::Mutex<[u32; 387]>,
    /// Cursor plane currently scanned out (composited by pixels()).
    shown_cursor: std::sync::Mutex<[u32; 387]>,
    cursor_dirty: std::sync::Mutex<bool>,
    /// Frame queued by present, scanned out at the next vsync
    /// flip. Present snapshots VRAM here, so the guest may redraw
    /// VRAM immediately; the latest present before vblank wins.
    pending_flip: std::sync::Mutex<Option<Vec<u8>>>,
    /// Scanned-out frame and flip counter (present counter read).
    pub front: std::sync::Mutex<(u64, Vec<u8>)>,
}

impl Present {
    pub fn new(
        space: &Arc<rsemu_core::space::AddressSpace>,
        address: u64,
        mode: DisplayMode,
    ) -> Self {
        let initial = *mode.lock().unwrap();
        Self {
            space: Arc::downgrade(space),
            address,
            mode,
            initial: std::sync::Mutex::new(initial),
            pending: std::sync::Mutex::new(initial),
            rect: std::sync::Mutex::new([0; 4]),
            cursor: std::sync::Mutex::new([0; 387]),
            shown_cursor: std::sync::Mutex::new([0; 387]),
            cursor_dirty: std::sync::Mutex::new(false),
            pending_flip: std::sync::Mutex::new(None),
            front: std::sync::Mutex::new((0, vec![0; mode_len(initial)])),
        }
    }

    fn dims(&self) -> (u32, u32) {
        *self.mode.lock().unwrap()
    }
}

impl Present {
    /// Vblank flip: scan out the queued frame and cursor plane.
    /// Called by the machine on the refresh grid before the vsync
    /// IRQ is raised, so a guest waking on vsync sees its previous
    /// frame on screen and draws the next one. Bumps the flip
    /// counter only when something actually changed.
    pub fn flip(&self) {
        let pending = self.pending_flip.lock().unwrap().take();
        let cursor_dirty = std::mem::take(&mut *self.cursor_dirty.lock().unwrap());
        if pending.is_none() && !cursor_dirty {
            return;
        }
        if cursor_dirty {
            *self.shown_cursor.lock().unwrap() = *self.cursor.lock().unwrap();
        }
        let mut f = self.front.lock().unwrap();
        if let Some(frame) = pending {
            // A mode change clears the queue, but a present racing
            // it could queue an old-size frame; never scan that out.
            if frame.len() == f.1.len() {
                f.1 = frame;
            }
        }
        f.0 = f.0.wrapping_add(1);
    }

    /// Reset scanout state: configured mode restored, black front
    /// buffer, no queued flip, cursor hidden. Returns the new
    /// flip counter.
    pub fn reset(&self) -> u64 {
        let initial = *self.initial.lock().unwrap();
        *self.mode.lock().unwrap() = initial;
        *self.pending.lock().unwrap() = initial;
        self.cursor.lock().unwrap().fill(0);
        self.shown_cursor.lock().unwrap().fill(0);
        *self.cursor_dirty.lock().unwrap() = false;
        *self.pending_flip.lock().unwrap() = None;
        let mut f = self.front.lock().unwrap();
        f.1 = vec![0; mode_len(initial)];
        f.0 = f.0.wrapping_add(1);
        f.0
    }

    /// Host-driven mode change (a live config edit): the new
    /// mode becomes the configured mode, takes effect
    /// immediately like a guest mode apply, and clears scanout
    /// to black so the host window resizes onto a fresh frame.
    /// Update only the configured mode a reset restores,
    /// without touching scanout: a config edit that lands on
    /// the mode the guest already selected must not clear the
    /// frame the guest is showing.
    pub fn host_set_initial(&self, width: u32, height: u32) {
        *self.initial.lock().unwrap() = (width, height);
        *self.pending.lock().unwrap() = (width, height);
    }

    pub fn host_set_mode(&self, width: u32, height: u32) {
        *self.initial.lock().unwrap() = (width, height);
        *self.pending.lock().unwrap() = (width, height);
        *self.mode.lock().unwrap() = (width, height);
        *self.pending_flip.lock().unwrap() = None;
        *self.cursor_dirty.lock().unwrap() = false;
        let mut f = self.front.lock().unwrap();
        f.1 = vec![0; mode_len((width, height))];
        f.0 = f.0.wrapping_add(1);
    }

    pub fn pixels(&self) -> Vec<u8> {
        let (width, height) = self.dims();
        let mut pixels = self.front.lock().unwrap().1.clone();
        let c = self.shown_cursor.lock().unwrap();
        if c[2] == 0 {
            return pixels;
        }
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
                if k + 4 > pixels.len() {
                    continue;
                }
                pixels[k..k + 4].copy_from_slice(&(color & 0xffffff).to_le_bytes());
            }
        }
        pixels
    }
}

impl crate::MemOps for Present {
    fn read(&self, o: u64, d: &mut [u8], _: crate::MemAttrs) -> crate::MemResult {
        if d.len() != 4 {
            return Err(crate::BusError::BadAccess);
        }
        let value = match o {
            0 => self.front.lock().unwrap().0 as u32,
            // Mode registers read back the current mode, not the
            // pending values.
            1568 => self.dims().0,
            1572 => self.dims().1,
            _ => return Err(crate::BusError::BadAccess),
        };
        d.copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    fn write(&self, o: u64, d: &[u8], _: crate::MemAttrs) -> crate::MemResult {
        if d.len() != 4 {
            return Err(crate::BusError::BadAccess);
        }
        let v = u32::from_le_bytes(d.try_into().unwrap());
        if o == 1568 || o == 1572 {
            let mut pending = self.pending.lock().unwrap();
            if o == 1568 {
                pending.0 = v;
            } else {
                pending.1 = v;
            }
            return Ok(());
        }
        if o == 1576 {
            if v != 1 {
                return Err(crate::BusError::BadAccess);
            }
            let pending = *self.pending.lock().unwrap();
            // Invalid modes are ignored; the current mode stays.
            if (64..=MAX_WIDTH).contains(&pending.0) && (64..=MAX_HEIGHT).contains(&pending.1) {
                // Mode change takes effect immediately, not at the
                // next flip; any queued frame is for the old mode.
                *self.mode.lock().unwrap() = pending;
                *self.pending_flip.lock().unwrap() = None;
                *self.cursor_dirty.lock().unwrap() = false;
                *self.shown_cursor.lock().unwrap() = *self.cursor.lock().unwrap();
                let mut f = self.front.lock().unwrap();
                f.1 = vec![0; mode_len(pending)];
                f.0 = f.0.wrapping_add(1);
            }
            return Ok(());
        }
        if (20..1568).contains(&o) && o % 4 == 0 {
            self.cursor.lock().unwrap()[((o - 20) / 4) as usize] = v;
            *self.cursor_dirty.lock().unwrap() = true;
            return Ok(());
        }
        if (4..=16).contains(&o) && o % 4 == 0 {
            self.rect.lock().unwrap()[(o / 4 - 1) as usize] = v;
            return Ok(());
        }
        if o != 0 || v > 2 {
            return Err(crate::BusError::BadAccess);
        }
        if v == 0 {
            return Ok(());
        }
        let space = self.space.upgrade().ok_or(crate::BusError::BadAccess)?;
        let (width, height) = self.dims();
        // Present only queues a flip for the next vsync; the front
        // buffer and flip counter change in flip(), not here.
        if v == 1 {
            let mut frame = vec![0; mode_len((width, height))];
            space.read_bytes(self.address, &mut frame, crate::MemAttrs::DEBUG)?;
            *self.pending_flip.lock().unwrap() = Some(frame);
        } else {
            let [x, y, w, h] = *self.rect.lock().unwrap();
            let w = w.min(width.saturating_sub(x));
            let h = h.min(height.saturating_sub(y));
            if w == 0 || h == 0 {
                return Ok(());
            }
            let mut pending = self.pending_flip.lock().unwrap();
            // A rect present updates the queued frame, or starts
            // from the scanned-out frame when none is queued.
            let frame = pending.get_or_insert_with(|| self.front.lock().unwrap().1.clone());
            if frame.len() != mode_len((width, height)) {
                *frame = vec![0; mode_len((width, height))];
            }
            for row in y..y + h {
                let start = ((row as usize * width as usize) + x as usize) * 4;
                space.read_bytes(
                    self.address + start as u64,
                    &mut frame[start..start + w as usize * 4],
                    crate::MemAttrs::DEBUG,
                )?;
            }
        }
        Ok(())
    }
}
