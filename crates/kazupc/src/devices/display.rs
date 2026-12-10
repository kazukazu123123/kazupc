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
    pub front: std::sync::Mutex<(u64, Vec<u8>)>,
}
impl Present {
    pub fn new(space: &Arc<rsemu_core::space::AddressSpace>, address: u64, len: usize) -> Self {
        Self {
            space: Arc::downgrade(space),
            address,
            front: std::sync::Mutex::new((0, vec![0; len])),
        }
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
        if o != 0 || d.len() != 4 {
            return Err(crate::BusError::BadAccess);
        }
        if u32::from_le_bytes(d.try_into().unwrap()) == 0 {
            return Ok(());
        }
        let space = self.space.upgrade().ok_or(crate::BusError::BadAccess)?;
        let mut f = self.front.lock().unwrap();
        space.read_bytes(self.address, &mut f.1, crate::MemAttrs::DEBUG)?;
        f.0 = f.0.wrapping_add(1);
        Ok(())
    }
}
