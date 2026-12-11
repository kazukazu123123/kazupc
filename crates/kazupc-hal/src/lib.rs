#![no_std]

pub fn gpu() -> usize {
    find(6).unwrap_or(0)
}

pub fn nvram() -> usize {
    find(8).unwrap_or(0)
}

pub fn read(a: usize) -> u32 {
    unsafe { core::ptr::read_volatile(a as *const u32) }
}

pub fn write(a: usize, v: u32) {
    unsafe { core::ptr::write_volatile(a as *mut u32, v) }
}

pub fn timer() -> u64 {
    unsafe { core::ptr::read_volatile(find(3).unwrap_or(0) as *const u64) }
}

pub fn deadline(v: u64) {
    unsafe { core::ptr::write_volatile((find(3).unwrap_or(0) + 8) as *mut u64, v) }
}

pub fn metric(i: usize) -> u64 {
    find(7).map_or(0, |a| unsafe {
        core::ptr::read_volatile((a + 8 * i) as *const u64)
    })
}

/// Installed RAM size in bytes (Metrics offset 8). Falls back to
/// the storage controller's copy when Metrics reports zero.
pub fn ram_bytes() -> u64 {
    match metric(1) {
        0 => storage_ram_bytes(),
        n => n,
    }
}

pub fn key(k: usize) -> bool {
    find(2).is_some_and(|a| read(a + 4 * (k / 32)) & (1 << (k % 32)) != 0)
}

pub fn ack() {
    if let Some(a) = find(4) {
        write(a + 4, read(a))
    }
}

/// Pending interrupt bits (mouse 0, keyboard 1, storage 2,
/// vsync 3 + display index).
pub fn pending() -> u32 {
    find(4).map_or(0, read)
}

pub fn ack_mask(mask: u32) {
    if let Some(a) = find(4) {
        write(a + 4, mask)
    }
}

pub fn idle() {
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::arch::asm!("wfi")
    }
}

pub fn interrupts(on: bool) {
    #[cfg(target_arch = "riscv64")]
    unsafe {
        if on {
            core::arch::asm!("csrs mie, {}",in(reg)2176usize)
        } else {
            core::arch::asm!("csrc mie, {}",in(reg)2176usize)
        }
    }
    #[cfg(not(target_arch = "riscv64"))]
    let _ = on;
}

pub fn present() {
    if let Some(a) = find(5) {
        write(a, 1)
    }
}

pub fn reboot() -> ! {
    if let Some(a) = find(9) {
        write(a, 1);
    }
    loop {
        idle()
    }
}

pub struct Display {
    pub width: i32,
    pub height: i32,
    pub pitch: usize,
    pub base: usize,
}

impl Display {
    pub fn get() -> Self {
        Self {
            width: read(gpu() + 28) as i32,
            height: read(gpu() + 32) as i32,
            pitch: read(gpu() + 36) as usize / 4,
            base: ((read(gpu() + 48) as u64) << 32 | read(gpu() + 44) as u64) as usize,
        }
    }

    pub fn pixel(&self, x: i32, y: i32, c: u32) {
        if x >= 0 && y >= 0 && x < self.width && y < self.height {
            write(self.base + 4 * (y as usize * self.pitch + x as usize), c)
        }
    }
}

pub const BUS: usize = 0x300009000;

pub struct Device {
    pub id: u32,
    pub class: u32,
    pub base: u64,
    pub size: u64,
    pub irq: u32,
}

pub fn device_count() -> usize {
    if read(BUS) == 0x4b425553 && read(BUS + 4) == 1 {
        (read(BUS + 8) as usize).min(2047)
    } else {
        0
    }
}

pub fn device(i: usize) -> Option<Device> {
    if i >= device_count() {
        return None;
    }
    let a = BUS + 32 + i * 32;
    Some(Device {
        id: read(a),
        class: read(a + 4),
        irq: read(a + 12),
        base: read(a + 16) as u64 | ((read(a + 20) as u64) << 32),
        size: read(a + 24) as u64 | ((read(a + 28) as u64) << 32),
    })
}

pub fn find(class: u32) -> Option<usize> {
    (0..device_count())
        .filter_map(device)
        .find(|d| d.class == class)
        .map(|d| d.base as usize)
}

pub fn mouse(offset: usize) -> u32 {
    find(1).map_or(0, |a| read(a + offset))
}

pub fn mouse_mode(relative: bool) {
    if let Some(a) = find(1) {
        write(a + 20, relative as u32);
    }
}

pub fn mouse_delta() -> (i32, i32) {
    find(1).map_or((0, 0), |a| (read(a + 24) as i32, read(a + 28) as i32))
}

pub fn mouse_captured() -> bool {
    find(1).is_some_and(|a| read(a + 32) != 0)
}

pub fn present_rect(x: i32, y: i32, w: i32, h: i32) {
    if w <= 0 || h <= 0 {
        return;
    }
    if let Some(a) = find(5) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let w = x.saturating_add(w).saturating_sub(x0);
        let h = y.saturating_add(h).saturating_sub(y0);
        if w <= 0 || h <= 0 {
            return;
        }
        for (i, v) in [x0, y0, w, h].into_iter().enumerate() {
            write(a + 4 + i * 4, v as u32);
        }
        write(a, 2);
    }
}

pub fn storage_count() -> u32 {
    find(11).map_or(0, |a| read(a + 12))
}

pub fn storage_capacity(slot: u32) -> u64 {
    let Some(a) = find(11) else {
        return 0;
    };
    if slot >= STORAGE_MAX_DISKS {
        return 0;
    }
    write(a + 16, slot);
    (read(a + 48) as u64) | ((read(a + 52) as u64) << 32)
}

pub fn storage_ram_bytes() -> u64 {
    find(11).map_or(0, |a| (read(a + 80) as u64) | ((read(a + 84) as u64) << 32))
}

/// Issue one asynchronous KPSC READ and poll for completion.
pub fn storage_read(slot: u32, lba: u64, count: u32, dma: usize) -> bool {
    if slot >= STORAGE_MAX_DISKS || count == 0 || count > 128 || dma % 4 != 0 {
        return false;
    }
    let Some(a) = find(11) else {
        return false;
    };
    write(a + 16, slot);
    write(a + 24, lba as u32);
    write(a + 28, (lba >> 32) as u32);
    write(a + 32, count);
    write(a + 40, dma as u32);
    write(a + 44, ((dma as u64) >> 32) as u32);
    write(a + 20, 1);
    let start = timer();
    loop {
        match read(a + 8) {
            2 => return true,
            3 => return false,
            _ => {}
        }
        if timer().wrapping_sub(start) > 2_000_000 {
            return false;
        }
        core::hint::spin_loop();
    }
}

pub const STORAGE_MAX_DISKS: u32 = 8;
