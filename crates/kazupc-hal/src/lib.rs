#![no_std]

pub mod device_map;

use device_map::*;

pub fn gpu() -> usize {
    find(CLASS_GPU).unwrap_or(0)
}

pub fn nvram() -> usize {
    find(CLASS_NVRAM).unwrap_or(0)
}

pub fn read(a: usize) -> u32 {
    unsafe { core::ptr::read_volatile(a as *const u32) }
}

pub fn write(a: usize, v: u32) {
    unsafe { core::ptr::write_volatile(a as *mut u32, v) }
}

pub fn timer() -> u64 {
    unsafe { core::ptr::read_volatile(find(CLASS_TIMER).unwrap_or(0) as *const u64) }
}

/// Wall-clock Unix seconds from the RTC (UTC), 0 if absent.
/// Reading this latches the snapshot the date registers report.
pub fn rtc_unix() -> u64 {
    find(CLASS_RTC).map_or(0, |a| unsafe {
        core::ptr::read_volatile((a + RTC_UNIX_LO as usize) as *const u64)
    })
}

/// Broken-down UTC date/time from the RTC snapshot latched by
/// the last `rtc_unix` read (latched on first use if never read).
#[derive(Debug, Clone, Copy, Default)]
pub struct RtcDate {
    pub year: u32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub weekday: u32,
}

pub fn rtc_date() -> RtcDate {
    let Some(a) = find(CLASS_RTC) else {
        return RtcDate::default();
    };
    RtcDate {
        year: read(a + RTC_YEAR as usize),
        month: read(a + RTC_MONTH as usize),
        day: read(a + RTC_DAY as usize),
        hour: read(a + RTC_HOUR as usize),
        minute: read(a + RTC_MINUTE as usize),
        second: read(a + RTC_SECOND as usize),
        weekday: read(a + RTC_WEEKDAY as usize),
    }
}

pub fn deadline(v: u64) {
    unsafe {
        core::ptr::write_volatile(
            (find(CLASS_TIMER).unwrap_or(0) + TIMER_COMPARE as usize) as *mut u64,
            v,
        )
    }
}

pub fn metric(i: usize) -> u64 {
    find(CLASS_METRICS).map_or(0, |a| unsafe {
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
    find(CLASS_KEYBOARD).is_some_and(|a| read(a + 4 * (k / 32)) & (1 << (k % 32)) != 0)
}

pub fn ack() {
    if let Some(a) = find(CLASS_INTERRUPT) {
        write(a + INTERRUPT_ACK as usize, read(a))
    }
}

/// Pending interrupt bits (mouse 0, keyboard 1, storage 2,
/// vsync 3 + display index).
pub fn pending() -> u32 {
    find(CLASS_INTERRUPT).map_or(0, read)
}

pub fn ack_mask(mask: u32) {
    if let Some(a) = find(CLASS_INTERRUPT) {
        write(a + INTERRUPT_ACK as usize, mask)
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
    if let Some(a) = find(CLASS_PRESENT) {
        write(a + PRESENT_COMMAND as usize, PRESENT_FULL)
    }
}

pub fn reboot() -> ! {
    if let Some(a) = find(CLASS_SYSTEM) {
        write(a, SYSTEM_REBOOT);
    }
    loop {
        idle()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Display {
    pub width: i32,
    pub height: i32,
    pub pitch: usize,
    pub base: usize,
}

impl Display {
    pub fn get() -> Self {
        Self {
            width: read(gpu() + GPU_WIDTH as usize) as i32,
            height: read(gpu() + GPU_HEIGHT as usize) as i32,
            pitch: read(gpu() + GPU_PITCH as usize) as usize / 4,
            base: ((read(gpu() + GPU_VRAM_HI as usize) as u64) << 32
                | read(gpu() + GPU_VRAM_LO as usize) as u64) as usize,
        }
    }

    pub fn pixel(&self, x: i32, y: i32, c: u32) {
        if x >= 0 && y >= 0 && x < self.width && y < self.height {
            write(self.base + 4 * (y as usize * self.pitch + x as usize), c)
        }
    }
}

pub const BUS: usize = BUS_BASE;

#[derive(Clone, Copy)]
pub struct Device {
    pub id: u32,
    pub class: u32,
    pub base: u64,
    pub size: u64,
    pub irq: u32,
    /// Stable device-type UUID (same on every machine).
    pub uuid: [u8; 16],
    /// Display name, ASCII and NUL-padded; use `name_str`.
    pub name: [u8; BUS_NAME_SIZE as usize],
    /// One-line description, ASCII and NUL-padded.
    pub description: [u8; BUS_DESCRIPTION_SIZE as usize],
}

impl Device {
    pub fn name_str(&self) -> &str {
        c_str(&self.name)
    }

    pub fn description_str(&self) -> &str {
        c_str(&self.description)
    }
}

fn c_str(bytes: &[u8]) -> &str {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    core::str::from_utf8(&bytes[..end]).unwrap_or("")
}

fn read_bytes<const N: usize>(addr: usize) -> [u8; N] {
    let mut out = [0u8; N];
    for (i, chunk) in out.chunks_mut(4).enumerate() {
        chunk.copy_from_slice(&read(addr + i * 4).to_le_bytes()[..chunk.len()]);
    }
    out
}

pub fn device_count() -> usize {
    if read(BUS) == BUS_MAGIC && read(BUS + 4) == BUS_VERSION {
        (read(BUS + 8) as usize).min(BUS_MAX_DEVICES as usize)
    } else {
        0
    }
}

fn record_address(index: usize) -> Option<usize> {
    (index < device_count())
        .then(|| BUS + BUS_HEADER_SIZE as usize + index * BUS_RECORD_SIZE as usize)
}

fn record_base(address: usize) -> u64 {
    read(address + 16) as u64 | ((read(address + 20) as u64) << 32)
}

pub fn device(i: usize) -> Option<Device> {
    let a = record_address(i)?;
    Some(Device {
        id: read(a),
        class: read(a + 4),
        irq: read(a + 12),
        base: record_base(a),
        size: read(a + 24) as u64 | ((read(a + 28) as u64) << 32),
        uuid: read_bytes(a + BUS_UUID_OFFSET as usize),
        name: read_bytes(a + BUS_NAME_OFFSET as usize),
        description: read_bytes(a + BUS_DESCRIPTION_OFFSET as usize),
    })
}

pub fn find(class: u32) -> Option<usize> {
    (0..device_count())
        .filter_map(record_address)
        .find(|&address| read(address + 4) == class)
        .map(|address| record_base(address) as usize)
}

/// All devices with this stable device-type UUID, in bus
/// enumeration order. A UUID identifies a device *type*, not a
/// single instance: several devices (for example two units of
/// the same model) may carry the same UUID, and that is not an
/// error. Matching records are copied into `out` up to its
/// length; the return value is the total number of matches,
/// which may exceed `out.len()`. Pick an instance by its index
/// in this enumeration order. The `*_UUID` constants in
/// `device_map` name the built-in device types.
pub fn devices_by_uuid(uuid: &[u8; 16], out: &mut [Device]) -> usize {
    let mut total = 0;
    for found in (0..device_count())
        .filter_map(device)
        .filter(|d| &d.uuid == uuid)
    {
        if total < out.len() {
            out[total] = found;
        }
        total += 1;
    }
    total
}

/// BAR bases of all devices with this device-type UUID, in bus
/// enumeration order. Fills `out` up to its length and returns
/// the total number of matches (see `devices_by_uuid`).
pub fn find_uuid_all(uuid: &[u8; 16], out: &mut [usize]) -> usize {
    let mut total = 0;
    for found in (0..device_count())
        .filter_map(device)
        .filter(|d| &d.uuid == uuid)
    {
        if total < out.len() {
            out[total] = found.base as usize;
        }
        total += 1;
    }
    total
}

/// First device with this device-type UUID in enumeration
/// order, if present. When several instances share the UUID
/// this is simply instance 0; use `devices_by_uuid` to see
/// them all.
pub fn device_by_uuid(uuid: &[u8; 16]) -> Option<Device> {
    (0..device_count())
        .filter_map(device)
        .find(|d| &d.uuid == uuid)
}

/// BAR base of the first device with this device-type UUID.
pub fn find_uuid_first(uuid: &[u8; 16]) -> Option<usize> {
    device_by_uuid(uuid).map(|d| d.base as usize)
}

/// Compatibility alias for `find_uuid_first`: only the first
/// matching instance. Prefer `find_uuid_all` when duplicates
/// are possible.
pub fn find_uuid(uuid: &[u8; 16]) -> Option<usize> {
    find_uuid_first(uuid)
}

pub fn mouse(offset: usize) -> u32 {
    find(CLASS_MOUSE).map_or(0, |a| read(a + offset))
}

pub fn mouse_mode(relative: bool) {
    if let Some(a) = find(CLASS_MOUSE) {
        write(a + MOUSE_MODE as usize, relative as u32);
    }
}

pub fn mouse_delta() -> (i32, i32) {
    find(CLASS_MOUSE).map_or((0, 0), |a| {
        (
            read(a + MOUSE_DELTA_X as usize) as i32,
            read(a + MOUSE_DELTA_Y as usize) as i32,
        )
    })
}

pub fn mouse_captured() -> bool {
    find(CLASS_MOUSE).is_some_and(|a| read(a + MOUSE_CAPTURED as usize) != 0)
}

pub fn present_rect(x: i32, y: i32, w: i32, h: i32) {
    if w <= 0 || h <= 0 {
        return;
    }
    if let Some(a) = find(CLASS_PRESENT) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let w = x.saturating_add(w).saturating_sub(x0);
        let h = y.saturating_add(h).saturating_sub(y0);
        if w <= 0 || h <= 0 {
            return;
        }
        for (i, v) in [x0, y0, w, h].into_iter().enumerate() {
            write(a + PRESENT_RECT_X as usize + i * 4, v as u32);
        }
        write(a + PRESENT_COMMAND as usize, PRESENT_RECT);
    }
}

pub fn storage_count() -> u32 {
    find(CLASS_STORAGE).map_or(0, |a| read(a + STORAGE_DISK_COUNT as usize))
}

pub fn storage_capacity(slot: u32) -> u64 {
    let Some(a) = find(CLASS_STORAGE) else {
        return 0;
    };
    if slot >= STORAGE_MAX_DISKS {
        return 0;
    }
    write(a + STORAGE_DISK_SELECT as usize, slot);
    (read(a + STORAGE_CAPACITY_LO as usize) as u64)
        | ((read(a + STORAGE_CAPACITY_HI as usize) as u64) << 32)
}

pub fn storage_ram_bytes() -> u64 {
    find(CLASS_STORAGE).map_or(0, |a| {
        (read(a + STORAGE_RAM_BYTES_LO as usize) as u64)
            | ((read(a + STORAGE_RAM_BYTES_HI as usize) as u64) << 32)
    })
}

/// Issue one asynchronous KPSC command and poll for completion.
pub fn storage_command(slot: u32, command: u32, lba: u64, count: u32, dma: usize) -> bool {
    if slot >= STORAGE_MAX_DISKS {
        return false;
    }
    if command != STORAGE_FLUSH
        && (count == 0 || count > STORAGE_MAX_SECTORS || !dma.is_multiple_of(4))
    {
        return false;
    }
    let Some(a) = find(CLASS_STORAGE) else {
        return false;
    };
    write(a + STORAGE_DISK_SELECT as usize, slot);
    write(a + STORAGE_LBA_LO as usize, lba as u32);
    write(a + STORAGE_LBA_HI as usize, (lba >> 32) as u32);
    write(a + STORAGE_SECTOR_COUNT as usize, count);
    write(a + STORAGE_DMA_LO as usize, dma as u32);
    write(a + STORAGE_DMA_HI as usize, ((dma as u64) >> 32) as u32);
    write(a + STORAGE_COMMAND as usize, command);
    let start = timer();
    loop {
        match read(a + STORAGE_STATUS as usize) {
            STORAGE_STATUS_COMPLETED => return true,
            STORAGE_STATUS_ERROR => return false,
            _ => {}
        }
        if timer().wrapping_sub(start) > 2_000_000 {
            return false;
        }
        core::hint::spin_loop();
    }
}

pub fn storage_read(slot: u32, lba: u64, count: u32, dma: usize) -> bool {
    storage_command(slot, STORAGE_READ, lba, count, dma)
}

pub fn storage_write(slot: u32, lba: u64, count: u32, dma: usize) -> bool {
    storage_command(slot, STORAGE_WRITE, lba, count, dma)
}

pub fn storage_flush(slot: u32) -> bool {
    storage_command(slot, STORAGE_FLUSH, 0, 0, 0)
}

/// Mask keys/buttons held right now out of the guest-visible
/// input state until each is physically released and pressed
/// again. Firmware calls this at boot handoff so the Enter or
/// click that selected the boot entry is not seen by the guest
/// as a fresh press; boot does not wait for the release.
pub fn suppress_held_input() {
    if let Some(a) = find(CLASS_SYSTEM) {
        write(a, SYSTEM_SUPPRESS_HELD_INPUT);
    }
}

pub fn shutdown() -> ! {
    if let Some(a) = find(CLASS_SYSTEM) {
        write(a, SYSTEM_SHUTDOWN);
    }
    loop {
        idle()
    }
}

/// GPU rectangle fill (straight ARGB8888, alpha blended).
pub fn gpu_rect(x: i32, y: i32, w: i32, h: i32, color: u32) {
    if w <= 0 || h <= 0 {
        return;
    }
    let a = gpu();
    if a == 0 {
        return;
    }
    write(a + GPU_X as usize, x as u32);
    write(a + GPU_Y as usize, y as u32);
    write(a + GPU_W as usize, w as u32);
    write(a + GPU_H as usize, h as u32);
    write(a + GPU_COLOR as usize, color);
    write(a + GPU_COMMAND as usize, GPU_RECT);
}

/// Start audio playback from an 8192-frame s16 stereo ring
/// buffer at `dma` in guest RAM (32768 bytes, 4-byte aligned).
/// Fill frames ahead of `audio_write_pos` and publish them
/// with `audio_set_write_pos`. Returns false if absent or the
/// DMA address was rejected.
pub fn audio_start(dma: usize) -> bool {
    let Some(a) = find(CLASS_AUDIO) else {
        return false;
    };
    write(a + AUDIO_CONTROL as usize, 0);
    write(a + AUDIO_DMA_LO as usize, dma as u32);
    write(a + AUDIO_DMA_HI as usize, ((dma as u64) >> 32) as u32);
    write(a + AUDIO_WRITE_POS as usize, 0);
    write(a + AUDIO_CONTROL as usize, AUDIO_CONTROL_ENABLE);
    read(a + AUDIO_STATUS as usize) & AUDIO_STATUS_RUNNING != 0
}

pub fn audio_stop() {
    if let Some(a) = find(CLASS_AUDIO) {
        write(a + AUDIO_CONTROL as usize, 0);
    }
}

pub fn audio_status() -> u32 {
    find(CLASS_AUDIO).map_or(0, |a| read(a + AUDIO_STATUS as usize))
}

pub fn audio_write_pos() -> u32 {
    find(CLASS_AUDIO).map_or(0, |a| read(a + AUDIO_WRITE_POS as usize))
}

pub fn audio_set_write_pos(pos: u32) {
    if let Some(a) = find(CLASS_AUDIO) {
        write(
            a + AUDIO_WRITE_POS as usize,
            pos % AUDIO_FORMAT_BUFFER_FRAMES,
        );
    }
}

pub fn audio_read_pos() -> u32 {
    find(CLASS_AUDIO).map_or(0, |a| read(a + AUDIO_READ_POS as usize))
}

/// Frames that can still be queued before the ring is full.
pub fn audio_free_frames() -> u32 {
    find(CLASS_AUDIO).map_or(0, |a| read(a + AUDIO_FREE_FRAMES as usize))
}

pub fn audio_underruns() -> u32 {
    find(CLASS_AUDIO).map_or(0, |a| read(a + AUDIO_UNDERRUN_COUNT as usize))
}
