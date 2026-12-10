# KazuPC Storage Controller (KPSC)

Status: proposed, not implemented. Register assignments and limits below are design candidates, not a stable ABI.

## Scope

A KazuPC Bus-discoverable MMIO controller with multiple block devices, 64-bit LBA, 512- or 4096-byte logical sectors, read-only media support, asynchronous bus-master DMA and completion interrupts. Start with one outstanding command and up to 32 disks. DMA must be restricted to validated guest RAM ranges, with checked arithmetic and bounded transfer sizes.

## Proposed registers

All values are little-endian; accesses use the listed natural widths.

| Offset (hex) | Register | Width |
|---|---|---|
| 00 | VERSION | 32 |
| 04 | FEATURES | 32 |
| 08 | STATUS | 32 |
| 0C | DISK_COUNT | 32 |
| 10 | DISK_SELECT | 32 |
| 14 | COMMAND | 32 |
| 18 | LBA | 64 |
| 20 | SECTOR_COUNT | 32 |
| 24 | ERROR | 32 |
| 28 | DMA_ADDRESS | 64 |
| 30 | CAPACITY (sectors) | 64 |
| 38 | SECTOR_SIZE | 32 |
| 3C | DISK_FLAGS | 32 |
| 40 | IRQ_STATUS | 32 |
| 44 | IRQ_ENABLE | 32 |
| 48 | IRQ_ACK | 32 |

Proposed commands: READ (1), WRITE (2), FLUSH (3), IDENTIFY (4), DISCARD (5, future). Define status bits, error codes, IRQ routing, reset and cancellation semantics before implementation.

## Backends and boot

Start with raw image files and a functional Rust BlockDevice trait. A future KazuPC Virtual Disk format may support dynamic allocation and snapshots. The controller does not interpret partitions or filesystems. Disk boot, GPT, FAT32 and ELF loading belong to firmware or guest software and are future work. No bundled OS is required.

Proposed CLI: kazupc --disk system.img --disk data.img. A future KCCIOI Storage page can list detected media and capacity. Neither is implemented yet.

KVD v1 backend implemented: 4096-byte header (KAZUKVD1 magic, little-endian u64 sector count at offset 8), followed by linear 512-byte sectors. Unwritten EOF reads return zero; file grows on writes. This is not yet a block allocation table or a sparse-file guarantee. Controller and GUI remain pending.

KVD v2 is the current native disk format (magic KAZUKVD2); v1 images are rejected, not silently reinterpreted. The 4096-byte header stores the 64-bit sector count and 64 KiB block size. A grow-only stream of 16-byte block headers plus 64 KiB payloads holds only written blocks; unallocated sectors read as zero. Record headers are indexed on open. Partial or corrupt records are rejected; this format does not yet support snapshots or crash-transactional writes.
