use crate::{BusError, MemAttrs, MemOps, MemResult};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
pub const BUS_BASE: u64 = 0x3_0000_9000;
pub const BUS_SIZE: u64 = 0x10000;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum DeviceClass {
    Other = 0,
    Mouse = 1,
    Keyboard = 2,
    Timer = 3,
    Interrupt = 4,
    Present = 5,
    Gpu = 6,
    Metrics = 7,
    Nvram = 8,
    System = 9,
    Smp = 10,
    Storage = 11,
}
#[derive(Debug, Clone, Copy)]
pub struct DeviceInfo {
    pub id: u32,
    pub class: DeviceClass,
    pub base: u64,
    pub size: u64,
    pub irq: u32,
}
#[derive(Debug, Default)]
pub(crate) struct Bus {
    pub bootable: AtomicBool,
    entries: Mutex<Vec<(rsemu_core::space::MappingId, DeviceInfo)>>,
}
impl Bus {
    pub fn list(&self) -> Vec<DeviceInfo> {
        self.entries.lock().unwrap().iter().map(|x| x.1).collect()
    }
    pub fn add(
        &self,
        m: rsemu_core::space::MappingId,
        class: DeviceClass,
        base: u64,
        size: u64,
        irq: u32,
    ) {
        let mut e = self.entries.lock().unwrap();
        let id = e.last().map_or(0, |x| x.1.id + 1);
        e.push((
            m,
            DeviceInfo {
                id,
                class,
                base,
                size,
                irq,
            },
        ));
    }
    pub fn remove(&self, m: rsemu_core::space::MappingId) {
        self.entries.lock().unwrap().retain(|x| x.0 != m);
    }
}
impl MemOps for Bus {
    fn read(&self, o: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        if d.len() != 4 || o % 4 != 0 {
            return Err(BusError::BadAccess);
        }
        let e = self.entries.lock().unwrap();
        let v = match o {
            0 => 0x4b425553,
            4 => 1,
            8 => e.len() as u32,
            12 => 32,
            16 => self.bootable.load(Ordering::Acquire) as u32,
            _ if o >= 32 => {
                let i = ((o - 32) / 32) as usize;
                let Some((_, a)) = e.get(i) else {
                    return Err(BusError::BadAccess);
                };
                match (o - 32) % 32 {
                    0 => a.id,
                    4 => a.class as u32,
                    8 => 0x00014b5a,
                    12 => a.irq,
                    16 => a.base as u32,
                    20 => (a.base >> 32) as u32,
                    24 => a.size as u32,
                    28 => (a.size >> 32) as u32,
                    _ => 0,
                }
            }
            _ => 0,
        };
        d.copy_from_slice(&v.to_le_bytes());
        Ok(())
    }
    fn write(&self, _: u64, _: &[u8], _: MemAttrs) -> MemResult {
        Err(BusError::BadAccess)
    }
}
