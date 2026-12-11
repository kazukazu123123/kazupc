use super::VirtualDisk;
use crate::{BusError, InterruptSignal, MemAttrs, MemOps, MemResult};
use rsemu_core::space::AddressSpace;
use std::sync::{Arc, Mutex, Weak};

pub const MAX_DISKS: usize = 8;
pub const STORAGE_IRQ: u32 = 4;
pub const STORAGE_MMIO_SIZE: u64 = 0x1000;
pub const MAX_TRANSFER_SECTORS: u32 = 128;

#[derive(Debug, Clone, Copy)]
struct Request {
    operation: u32,
    select: usize,
    lba: u64,
    count: u32,
    dma: u64,
}

#[derive(Debug, Default)]
struct Registers {
    select: usize,
    lba: u64,
    count: u32,
    dma: u64,
    status: u32,
    error: u32,
    irq_status: u32,
    irq_enable: u32,
    pending: Option<Request>,
}

/// Mounted disks plus their per-slot write-protect flags. Slot 0
/// (the fixed internal disk) is read-only by default and the disk
/// manager reasserts that on every apply, so guests can boot from
/// it but never modify it; installers target a removable slot.
#[derive(Debug)]
struct Slots {
    disks: Vec<Option<VirtualDisk>>,
    read_only: [bool; MAX_DISKS],
}

/// KazuPC Storage Controller: queued commands, bounded RAM-only DMA, completion IRQ.
#[derive(Debug)]
pub struct StorageController {
    space: Weak<AddressSpace>,
    ram_size: u64,
    irq: Arc<InterruptSignal>,
    slots: Mutex<Slots>,
    regs: Mutex<Registers>,
}
impl StorageController {
    pub fn new(space: &Arc<AddressSpace>, ram_size: u64, irq: Arc<InterruptSignal>) -> Self {
        Self {
            space: Arc::downgrade(space),
            ram_size,
            irq,
            slots: Mutex::new(Slots {
                disks: std::iter::repeat_with(|| None).take(MAX_DISKS).collect(),
                read_only: [true, false, false, false, false, false, false, false],
            }),
            regs: Mutex::new(Registers::default()),
        }
    }

    /// Replace the full set of disk slots. Call only with the machine stopped.
    pub fn replace_disks(&self, mut disks: Vec<Option<VirtualDisk>>) -> Result<(), String> {
        if disks.len() > MAX_DISKS {
            return Err("Too many disk slots".into());
        }
        disks.resize_with(MAX_DISKS, || None);
        let mut slots = self.slots.lock().unwrap();
        for disk in slots.disks.iter_mut().flatten() {
            disk.flush().map_err(|e| e.to_string())?;
        }
        slots.disks = disks;
        Ok(())
    }

    /// Set the write-protect flag for one slot. Writes to a
    /// read-only slot fail with ERROR 6 and leave the image
    /// untouched; reads and flush (a no-op, nothing is dirty)
    /// still succeed.
    pub fn set_read_only(&self, slot: usize, read_only: bool) {
        if slot < MAX_DISKS {
            self.slots.lock().unwrap().read_only[slot] = read_only;
        }
    }

    pub fn reset(&self) {
        *self.regs.lock().unwrap() = Registers::default();
        self.irq.clear(STORAGE_IRQ);
    }

    fn request(&self, r: Request) -> Result<(), u32> {
        match r.operation {
            1 | 2 => {
                if r.count == 0 || r.count > MAX_TRANSFER_SECTORS {
                    return Err(2);
                }
                let size = u64::from(r.count) * 512;
                if r.dma % 4 != 0
                    || r.dma
                        .checked_add(size)
                        .is_none_or(|end| end > self.ram_size)
                {
                    return Err(3);
                }
                let space = self.space.upgrade().ok_or(3u32)?;
                let mut buf = vec![0; size as usize];
                let mut slots = self.slots.lock().unwrap();
                if r.operation == 2 && slots.disks[r.select].is_some() && slots.read_only[r.select]
                {
                    // Reject before any DMA or file access so a
                    // read-only image is never partially written.
                    return Err(6);
                }
                let disk = slots
                    .disks
                    .get_mut(r.select)
                    .and_then(Option::as_mut)
                    .ok_or(1u32)?;
                if r.lba
                    .checked_add(u64::from(r.count))
                    .is_none_or(|end| end > disk.sectors())
                {
                    return Err(2);
                }
                if r.operation == 1 {
                    disk.read(r.lba, &mut buf).map_err(|_| 4u32)?;
                    space
                        .write_bytes(r.dma, &buf, MemAttrs::DEBUG)
                        .map_err(|_| 3u32)?;
                } else {
                    space
                        .read_bytes(r.dma, &mut buf, MemAttrs::DEBUG)
                        .map_err(|_| 3u32)?;
                    disk.write(r.lba, &buf).map_err(|_| 4u32)?;
                }
                Ok(())
            }
            3 => {
                let mut slots = self.slots.lock().unwrap();
                if slots.read_only[r.select] {
                    // Nothing can be dirty on a read-only slot.
                    return if slots.disks[r.select].is_some() {
                        Ok(())
                    } else {
                        Err(1)
                    };
                }
                let disk = slots
                    .disks
                    .get_mut(r.select)
                    .and_then(Option::as_mut)
                    .ok_or(1u32)?;
                disk.flush().map_err(|_| 4)
            }
            4 => {
                if self
                    .slots
                    .lock()
                    .unwrap()
                    .disks
                    .get(r.select)
                    .is_some_and(Option::is_some)
                {
                    Ok(())
                } else {
                    Err(1)
                }
            }
            _ => Err(5),
        }
    }

    /// Complete a queued command on the emulation thread, never inside MMIO write.
    pub fn service(&self) {
        let command = self.regs.lock().unwrap().pending.take();
        let Some(command) = command else { return };
        let result = self.request(command);
        let mut r = self.regs.lock().unwrap();
        r.status = if result.is_ok() { 2 } else { 3 };
        r.error = result.err().unwrap_or(0);
        r.irq_status |= 1;
        if r.irq_enable & 1 != 0 {
            self.irq.notify(STORAGE_IRQ);
        }
    }
}

impl MemOps for StorageController {
    fn read(&self, offset: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        if offset % 4 != 0 || d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        let r = self.regs.lock().unwrap();
        let slots = self.slots.lock().unwrap();
        let disks = &slots.disks;
        let selected = disks.get(r.select).and_then(Option::as_ref);
        let capacity = selected.map_or(0, VirtualDisk::sectors);
        let value = match offset {
            0 => 1,
            4 => 3,
            8 => r.status,
            12 => disks.iter().filter(|d| d.is_some()).count() as u32,
            16 => r.select as u32,
            20 => 0,
            24 => r.lba as u32,
            28 => (r.lba >> 32) as u32,
            32 => r.count,
            36 => r.error,
            40 => r.dma as u32,
            44 => (r.dma >> 32) as u32,
            48 => capacity as u32,
            52 => (capacity >> 32) as u32,
            56 => {
                if selected.is_some() {
                    512
                } else {
                    0
                }
            }
            60 => {
                // Bit 0 present, bit 1 writable.
                if selected.is_some() {
                    if slots.read_only[r.select] { 1 } else { 3 }
                } else {
                    0
                }
            }
            64 => r.irq_status,
            68 => r.irq_enable,
            72 => 0,
            80 => self.ram_size as u32,
            84 => (self.ram_size >> 32) as u32,
            _ => return Err(BusError::BadAccess),
        };
        d.copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    fn write(&self, offset: u64, d: &[u8], _: MemAttrs) -> MemResult {
        if offset % 4 != 0 || d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        let v = u32::from_le_bytes(d.try_into().unwrap());
        let mut r = self.regs.lock().unwrap();
        match offset {
            16 if r.status != 1 && (v as usize) < MAX_DISKS => r.select = v as usize,
            24 if r.status != 1 => r.lba = (r.lba & !0xffff_ffff) | u64::from(v),
            28 if r.status != 1 => r.lba = (r.lba & 0xffff_ffff) | (u64::from(v) << 32),
            32 if r.status != 1 => r.count = v,
            40 if r.status != 1 => r.dma = (r.dma & !0xffff_ffff) | u64::from(v),
            44 if r.status != 1 => r.dma = (r.dma & 0xffff_ffff) | (u64::from(v) << 32),
            68 => {
                r.irq_enable = v & 1;
                if r.irq_enable != 0 && r.irq_status != 0 {
                    self.irq.notify(STORAGE_IRQ);
                }
            }
            72 => {
                r.irq_status &= !(v & 1);
                if r.irq_status == 0 {
                    self.irq.clear(STORAGE_IRQ);
                }
            }
            20 if r.status != 1 => {
                r.pending = Some(Request {
                    operation: v,
                    select: r.select,
                    lba: r.lba,
                    count: r.count,
                    dma: r.dma,
                });
                r.status = 1;
                r.error = 0;
                r.irq_status = 0;
                self.irq.clear(STORAGE_IRQ);
            }
            _ => return Err(BusError::BadAccess),
        }
        Ok(())
    }
}
