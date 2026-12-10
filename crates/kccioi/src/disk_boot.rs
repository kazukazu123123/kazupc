/// KCCIOI raw RV64 boot record in sector zero of a mounted KVD disk.
///
/// Magic KZBOOT01, then little-endian u64 image size, load address,
/// entry address and first payload LBA. All remaining bytes are reserved.
/// Only validated RAM ranges below 64 MiB are loaded; firmware stack is at 128 MiB.
pub fn find_boot_entry() -> Option<usize> {
    if kazupc_hal::storage_count() == 0 {
        return None;
    }
    let ram_size = kazupc_hal::storage_ram_bytes();
    // DMA into a 4-byte aligned stack buffer, safely outside the loader's
    // permitted destination range. Read via volatile loads after completion.
    let mut header = [0u32; 128];
    let dma = header.as_mut_ptr() as usize;
    for slot in 0..kazupc_hal::STORAGE_MAX_DISKS {
        let capacity = kazupc_hal::storage_capacity(slot);
        if capacity < 2 || !kazupc_hal::storage_read(slot, 0, 1, dma) {
            continue;
        }
        let word = |i: usize| unsafe { core::ptr::read_volatile(header.as_ptr().add(i)) };
        if word(0) != u32::from_le_bytes(*b"KZBO") || word(1) != u32::from_le_bytes(*b"OT01") {
            continue;
        }
        let field = |i: usize| u64::from(word(i)) | (u64::from(word(i + 1)) << 32);
        let bytes = field(2);
        let load = field(4);
        let entry = field(6);
        let start = field(8);
        let Some(padded) = bytes.checked_add(511).map(|n| n / 512 * 512) else {
            continue;
        };
        let sectors = padded / 512;
        let Some(end) = load.checked_add(padded) else {
            continue;
        };
        let Some(last) = start.checked_add(sectors) else {
            continue;
        };
        let Some(entry_limit) = load.checked_add(bytes) else {
            continue;
        };
        if bytes == 0
            || bytes > 32 * 1024 * 1024
            || load % 4 != 0
            || entry % 2 != 0
            || entry < load
            || entry >= entry_limit
            || end > ram_size
            || end > 64 * 1024 * 1024
            || start == 0
            || last > capacity
        {
            continue;
        }
        let mut count = sectors;
        let mut lba = start;
        let mut destination = load;
        let mut success = true;
        while count > 0 {
            let chunk = count.min(128) as u32;
            if !kazupc_hal::storage_read(slot, lba, chunk, destination as usize) {
                success = false;
                break;
            }
            lba += u64::from(chunk);
            destination += u64::from(chunk) * 512;
            count -= u64::from(chunk);
        }
        if success {
            return Some(entry as usize);
        }
    }
    None
}
