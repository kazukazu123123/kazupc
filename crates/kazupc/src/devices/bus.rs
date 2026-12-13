use crate::{BusError, MemAttrs, MemOps, MemResult};
use std::sync::Mutex;

/// Fixed address of the KazuPC Bus configuration space. Like the
/// PCI ECAM window, this is the discovery mechanism itself, so it
/// cannot move; every device it enumerates is auto-assigned.
pub const BUS_BASE: u64 = 0x3_0000_9000;
pub const BUS_SIZE: u64 = 0x20000;

/// MMIO window the host allocator assigns device BARs from.
/// RAM, the console, firmware ROM and VRAM live outside it.
pub const MMIO_WINDOW_BASE: u64 = 0x3_0000_0000;
pub const MMIO_WINDOW_SIZE: u64 = 0x1000_0000;

/// Window display VRAM BARs are assigned from.
pub const VRAM_WINDOW_BASE: u64 = 0x2_0000_0000;
pub const VRAM_WINDOW_SIZE: u64 = 0x4000_0000;

/// First-fit BAR allocator over one address window. Allocation
/// order is the order devices are added, so a given machine
/// configuration always gets the same map. Each BAR is aligned
/// to the next power of two at or above its size (minimum one
/// 4 KiB page), like PCI BAR sizing.
#[derive(Debug)]
pub(crate) struct BarAllocator {
    base: u64,
    size: u64,
    used: Vec<(u64, u64)>,
}

impl BarAllocator {
    pub fn new(base: u64, size: u64) -> Self {
        Self {
            base,
            size,
            used: Vec::new(),
        }
    }

    /// Mark a range as unavailable (the bus window itself).
    pub fn reserve(&mut self, base: u64, size: u64) {
        self.used.push((base, size));
        self.used.sort_unstable();
    }

    pub fn allocate(&mut self, size: u64) -> Result<u64, String> {
        if size == 0 {
            return Err("Cannot allocate a zero-size BAR".into());
        }
        let align = size.next_power_of_two().max(0x1000);
        let end = self
            .base
            .checked_add(self.size)
            .ok_or("MMIO window overflow")?;
        let mut candidate = self.base;
        loop {
            candidate = candidate
                .checked_add(align - 1)
                .map(|v| v & !(align - 1))
                .ok_or("MMIO window exhausted")?;
            let Some(candidate_end) = candidate.checked_add(size) else {
                return Err("MMIO window exhausted".into());
            };
            if candidate_end > end {
                return Err("MMIO window exhausted".into());
            }
            match self
                .used
                .iter()
                .find(|&&(base, used_size)| candidate < base + used_size && base < candidate_end)
            {
                Some(&(base, used_size)) => candidate = base + used_size,
                None => {
                    self.used.push((candidate, size));
                    self.used.sort_unstable();
                    return Ok(candidate);
                }
            }
        }
    }

    pub fn release(&mut self, base: u64, size: u64) {
        self.used.retain(|&range| range != (base, size));
    }
}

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
    Rtc = 12,
    /// User-defined device; identified by its UUID, not class.
    Custom = 13,
    Audio = 14,
}

#[derive(Debug, Clone, Copy)]
pub struct DeviceInfo {
    pub id: u32,
    pub class: DeviceClass,
    pub base: u64,
    pub size: u64,
    pub irq: u32,
    /// Stable device-type UUID from `devices.toml`. The same
    /// UUID on every machine; unlike `id` and `base`, it does
    /// not depend on enumeration order or BAR assignment.
    pub uuid: [u8; 16],
    pub name: &'static str,
    pub description: &'static str,
}

/// Identity published in bus records, generated from
/// `devices.toml` into the HAL device map.
fn metadata(class: DeviceClass) -> ([u8; 16], &'static str, &'static str) {
    use kazupc_hal::device_map as map;
    match class {
        DeviceClass::Other => (map::OTHER_UUID, map::OTHER_NAME, map::OTHER_DESCRIPTION),
        DeviceClass::Mouse => (map::MOUSE_UUID, map::MOUSE_NAME, map::MOUSE_DESCRIPTION),
        DeviceClass::Keyboard => (
            map::KEYBOARD_UUID,
            map::KEYBOARD_NAME,
            map::KEYBOARD_DESCRIPTION,
        ),
        DeviceClass::Timer => (map::TIMER_UUID, map::TIMER_NAME, map::TIMER_DESCRIPTION),
        DeviceClass::Interrupt => (
            map::INTERRUPT_UUID,
            map::INTERRUPT_NAME,
            map::INTERRUPT_DESCRIPTION,
        ),
        DeviceClass::Present => (
            map::PRESENT_UUID,
            map::PRESENT_NAME,
            map::PRESENT_DESCRIPTION,
        ),
        DeviceClass::Gpu => (map::GPU_UUID, map::GPU_NAME, map::GPU_DESCRIPTION),
        DeviceClass::Metrics => (
            map::METRICS_UUID,
            map::METRICS_NAME,
            map::METRICS_DESCRIPTION,
        ),
        DeviceClass::Nvram => (map::NVRAM_UUID, map::NVRAM_NAME, map::NVRAM_DESCRIPTION),
        DeviceClass::System => (map::SYSTEM_UUID, map::SYSTEM_NAME, map::SYSTEM_DESCRIPTION),
        DeviceClass::Smp => (map::SMP_UUID, map::SMP_NAME, map::SMP_DESCRIPTION),
        DeviceClass::Storage => (
            map::STORAGE_UUID,
            map::STORAGE_NAME,
            map::STORAGE_DESCRIPTION,
        ),
        DeviceClass::Rtc => (map::RTC_UUID, map::RTC_NAME, map::RTC_DESCRIPTION),
        DeviceClass::Custom => (map::CUSTOM_UUID, map::CUSTOM_NAME, map::CUSTOM_DESCRIPTION),
        DeviceClass::Audio => (map::AUDIO_UUID, map::AUDIO_NAME, map::AUDIO_DESCRIPTION),
    }
}

#[derive(Debug, Default)]
pub(crate) struct Bus {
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
        let (uuid, name, description) = metadata(class);
        e.push((
            m,
            DeviceInfo {
                id,
                class,
                base,
                size,
                irq,
                uuid,
                name,
                description,
            },
        ));
    }

    pub fn remove(&self, m: rsemu_core::space::MappingId) {
        self.entries.lock().unwrap().retain(|x| x.0 != m);
    }
}

impl MemOps for Bus {
    fn read(&self, o: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        if d.len() != 4 || !o.is_multiple_of(4) {
            return Err(BusError::BadAccess);
        }
        let e = self.entries.lock().unwrap();
        let v = match o {
            0 => 0x4b425553,
            4 => 2,
            8 => e.len() as u32,
            12 => 144,
            16 => 0, // reserved
            _ if o >= 32 => {
                let i = ((o - 32) / 144) as usize;
                let Some((_, a)) = e.get(i) else {
                    return Err(BusError::BadAccess);
                };
                // Bus ABI v2 record (144 bytes): id, class,
                // reserved, IRQ, base lo/hi, size lo/hi, UUID
                // (16 bytes at 32), name (32 bytes at 48) and
                // description (64 bytes at 80), strings ASCII
                // and NUL-padded. Reads are aligned u32 only.
                let mut record = [0u8; 144];
                record[0..4].copy_from_slice(&a.id.to_le_bytes());
                record[4..8].copy_from_slice(&(a.class as u32).to_le_bytes());
                record[12..16].copy_from_slice(&a.irq.to_le_bytes());
                record[16..24].copy_from_slice(&a.base.to_le_bytes());
                record[24..32].copy_from_slice(&a.size.to_le_bytes());
                record[32..48].copy_from_slice(&a.uuid);
                record[48..48 + a.name.len()].copy_from_slice(a.name.as_bytes());
                record[80..80 + a.description.len()].copy_from_slice(a.description.as_bytes());
                let at = ((o - 32) % 144) as usize;
                u32::from_le_bytes(record[at..at + 4].try_into().unwrap())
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
