/// KCCIOI raw RV64 boot record in sector zero of a mounted KVD disk.
///
/// Magic KZBOOT01, then little-endian u64 image size, load address,
/// entry address and first payload LBA. All remaining bytes are reserved.
/// Payloads load into RAM below a 256 KiB stack reserve at the top of
/// installed RAM, where both the firmware and guest stacks live.
pub struct BootEntry {
    pub slot: u32,
    pub bytes: u64,
}

struct Header {
    bytes: u64,
    load: u64,
    entry: u64,
    start: u64,
    sectors: u64,
}

/// Read and validate the boot record on one slot without loading it.
/// Returns the payload size in bytes when the record is bootable.
pub fn probe(slot: u32) -> Option<u64> {
    read_header(slot).map(|header| header.bytes)
}

/// Validate one slot, DMA-load its payload and return the entry
/// address with the slot it came from. The slot is handed to the
/// guest in a0 (see the boot protocol in docs/storage.md) so a
/// program such as the installer can tell which disk it booted
/// from and avoid overwriting it.
pub fn boot_slot(slot: u32) -> Option<(usize, u32)> {
    let header = read_header(slot)?;
    let mut count = header.sectors;
    let mut lba = header.start;
    let mut destination = header.load;
    while count > 0 {
        let chunk = count.min(128) as u32;
        if !kazupc_hal::storage_read(slot, lba, chunk, destination as usize) {
            return None;
        }
        lba += u64::from(chunk);
        destination += u64::from(chunk) * 512;
        count -= u64::from(chunk);
    }
    Some((header.entry as usize, slot))
}

/// Try each slot in the given priority order until one boots.
pub fn boot_in_order(order: &[u32; 8]) -> Option<(usize, u32)> {
    order.iter().find_map(|&slot| boot_slot(slot))
}

fn read_header(slot: u32) -> Option<Header> {
    if kazupc_hal::storage_count() == 0 {
        return None;
    }
    let ram_size = kazupc_hal::ram_bytes();
    // DMA into a 4-byte aligned stack buffer, safely outside the loader's
    // permitted destination range. Read via volatile loads after completion.
    let mut header = [0u32; 128];
    let dma = header.as_mut_ptr() as usize;
    let capacity = kazupc_hal::storage_capacity(slot);
    if capacity < 2 || !kazupc_hal::storage_read(slot, 0, 1, dma) {
        return None;
    }
    let word = |i: usize| unsafe { core::ptr::read_volatile(header.as_ptr().add(i)) };
    if word(0) != u32::from_le_bytes(*b"KZBO") || word(1) != u32::from_le_bytes(*b"OT01") {
        return None;
    }
    let field = |i: usize| u64::from(word(i)) | (u64::from(word(i + 1)) << 32);
    let bytes = field(2);
    let load = field(4);
    let entry = field(6);
    let start = field(8);
    let padded = bytes.checked_add(511).map(|n| n / 512 * 512)?;
    let sectors = padded / 512;
    let end = load.checked_add(padded)?;
    let last = start.checked_add(sectors)?;
    let entry_limit = load.checked_add(bytes)?;
    if bytes == 0
        || bytes > 32 * 1024 * 1024
        || load % 4 != 0
        || entry % 2 != 0
        || entry < load
        || entry >= entry_limit
        || end > ram_size.saturating_sub(256 * 1024)
        || start == 0
        || last > capacity
    {
        return None;
    }
    Some(Header {
        bytes,
        load,
        entry,
        start,
        sectors,
    })
}
