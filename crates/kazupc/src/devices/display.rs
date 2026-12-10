use rsemu_core::space::{MappingId, RamStore, Region};
use std::{sync::Arc, time::Instant};
pub type DisplayId = u32;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayConfig {
    pub width: u32,
    pub height: u32,
    pub vram_addr: u64,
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
    pub mapping: MappingId,
    pub len: usize,
    pub last_frame: Option<Instant>,
    pub present: Option<(MappingId, Arc<Present>, u64)>,
}
pub(crate) fn allocate(c: DisplayConfig) -> Result<(Region, usize), String> {
    if c.width == 0
        || c.height == 0
        || c.refresh_rate == 0
        || c.refresh_rate > 1000
        || c.vram_addr % 4 != 0
    {
        return Err("Invalid display configuration".into());
    }
    let len = u64::from(c.width)
        .checked_mul(u64::from(c.height))
        .and_then(|n| n.checked_mul(4))
        .ok_or("VRAM overflow")?;
    c.vram_addr.checked_add(len).ok_or("Address overflow")?;
    let size = usize::try_from(len).map_err(|_| "VRAM too large")?;
    let store = RamStore::try_new(len).map_err(|e| format!("{e:?}"))?;
    Ok((Region::ram("display-vram", Arc::new(store)), size))
}

#[derive(Debug)]
pub(crate) struct Present {
    space: std::sync::Weak<rsemu_core::space::AddressSpace>,
    address: u64,
    width: u32,
    height: u32,
    rect: std::sync::Mutex<[u32; 4]>,
    cursor: std::sync::Mutex<[u32; 387]>,
    pub front: std::sync::Mutex<(u64, Vec<u8>)>,
}
impl Present {
    pub fn new(
        space: &Arc<rsemu_core::space::AddressSpace>,
        address: u64,
        len: usize,
        width: u32,
        height: u32,
    ) -> Self {
        Self {
            space: Arc::downgrade(space),
            address,
            width,
            height,
            rect: std::sync::Mutex::new([0; 4]),
            cursor: std::sync::Mutex::new([0; 387]),
            front: std::sync::Mutex::new((0, vec![0; len])),
        }
    }
}
impl Present {
    pub fn reset_cursor(&self) {
        self.cursor.lock().unwrap().fill(0);
    }
    pub fn pixels(&self) -> Vec<u8> {
        let mut pixels = self.front.lock().unwrap().1.clone();
        let c = self.cursor.lock().unwrap();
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
                    || x >= i64::from(self.width)
                    || y >= i64::from(self.height)
                {
                    continue;
                }
                let k = (y as usize * self.width as usize + x as usize) * 4;
                pixels[k..k + 4].copy_from_slice(&(color & 0xffffff).to_le_bytes());
            }
        }
        pixels
    }
}
impl crate::MemOps for Present {
    fn read(&self, o: u64, d: &mut [u8], _: crate::MemAttrs) -> crate::MemResult {
        if o != 0 || d.len() != 4 {
            return Err(crate::BusError::BadAccess);
        }
        d.copy_from_slice(&(self.front.lock().unwrap().0 as u32).to_le_bytes());
        Ok(())
    }
    fn write(&self, o: u64, d: &[u8], _: crate::MemAttrs) -> crate::MemResult {
        if d.len() != 4 {
            return Err(crate::BusError::BadAccess);
        }
        let v = u32::from_le_bytes(d.try_into().unwrap());
        if (20..1568).contains(&o) && o % 4 == 0 {
            self.cursor.lock().unwrap()[((o - 20) / 4) as usize] = v;
            let mut f = self.front.lock().unwrap();
            f.0 = f.0.wrapping_add(1);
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
        let mut f = self.front.lock().unwrap();
        if v == 1 {
            space.read_bytes(self.address, &mut f.1, crate::MemAttrs::DEBUG)?;
        } else {
            let [x, y, w, h] = *self.rect.lock().unwrap();
            let w = w.min(self.width.saturating_sub(x));
            let h = h.min(self.height.saturating_sub(y));
            if w == 0 || h == 0 {
                return Ok(());
            }
            for row in y..y + h {
                let start = ((row as usize * self.width as usize) + x as usize) * 4;
                space.read_bytes(
                    self.address + start as u64,
                    &mut f.1[start..start + w as usize * 4],
                    crate::MemAttrs::DEBUG,
                )?;
            }
        }
        f.0 = f.0.wrapping_add(1);
        Ok(())
    }
}
