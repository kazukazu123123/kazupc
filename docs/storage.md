# KazuPC Storage

## KVD v2 binary disk image

The native disk format uses `KVD\0` (4 bytes) and a little-endian u32 version (2) at offset 4, followed at offsets 8 and 16 by little-endian 64-bit sector count and block size (65536). The file header is 4096 bytes. Blocks are allocated only when written: each physical record is an 8-byte `KZBLOCK2` marker, a 64-bit logical block index and a 65536-byte data block. A record maps 128 consecutive 512-byte sectors. Missing records read as zero. The disk is a grow-only file; no discard, compaction, snapshots or crash transactions yet. Write protection is a per-slot controller property (below), not stored in the image. Incomplete, duplicate and corrupt records are rejected on open. Legacy KAZUKVD headers are not accepted.

`VirtualDisk::create(path, capacity_bytes)` requires a nonzero capacity divisible by 512 and refuses to overwrite an existing file. `VirtualDisk::open`, `read(lba,buffer)`, `write(lba,buffer)`, `flush`, `sectors` and `allocated_blocks` are available from Rust. The backing file grows by 65552 bytes for each newly allocated block, regardless of logical disk size.

## KPSC hardware

The KazuPC Storage Controller is a bus-discoverable MMIO device, class 11, default address `0x3_0000_a000`, size `0x1000`. Up to 8 KVD v2 disks can be mounted. Each disk has 512-byte logical sectors. All controller registers use **aligned little-endian 32-bit accesses**, including the low and high halves of 64-bit fields.

| MMIO offset | Register | Details |
|---|---|---|
| 0x00 | VERSION | 1 |
| 0x04 | FEATURES | 3 (DMA and IRQ) |
| 0x08 | STATUS | 0 idle, 1 queued, 2 completed, 3 error |
| 0x0C | DISK_COUNT | Number of mounted disks |
| 0x10 | DISK_SELECT | Slot 0–7 |
| 0x14 | COMMAND | Write command number |
| 0x18, 0x1C | LBA | Low and high 32 bits |
| 0x20 | SECTOR_COUNT | 1–128 per READ/WRITE |
| 0x24 | ERROR | 0 none, 1 no disk, 2 invalid range/count, 3 invalid DMA, 4 I/O, 5 bad command, 6 read-only slot |
| 0x28, 0x2C | DMA_ADDRESS | Low and high 32 bits |
| 0x30, 0x34 | CAPACITY | Selected disk's sector count |
| 0x38 | SECTOR_SIZE | 512 if mounted, otherwise 0 |
| 0x3C | DISK_FLAGS | Bit 0 present, bit 1 writable: 3 present+writable, 1 present read-only, 0 empty |
| 0x40 | IRQ_STATUS | Bit 0 completion |
| 0x44 | IRQ_ENABLE | Bit 0 enables completion IRQ |
| 0x48 | IRQ_ACK | Write bit 0 to clear |

Commands: READ (1), WRITE (2), FLUSH (3), IDENTIFY (4). WRITE to a read-only slot is rejected before any DMA or file access with STATUS 3 (error) and ERROR 6, leaving the image untouched; READ works normally and FLUSH succeeds as a no-op because nothing can be dirty. A command is queued by its MMIO write and serviced later on the CPU emulation thread (`KazuPC::tick` or `StorageController::service`), not inside MMIO; one command may be outstanding. The completion interrupt uses bit 4 of the shared interrupt controller (also reported in the Bus device record). The controller and general interrupt controller can both be acknowledged; writing KPSC IRQ_ACK clears its bit from both.

DMA targets are restricted to RAM (not VRAM or device MMIO), with 4-byte aligned addresses, checked ranges and at most 64 KiB per READ/WRITE. Interrupts are delivered when a queued command completes or fails. Reset clears controller state but retains mounted disks. The emulation thread performs host file I/O when servicing a command: it is queued/asynchronous from the guest's view, but does not run on a separate host I/O thread.

## Host disk management

Slot 0 is the fixed internal disk: `internal.kvd` in the working directory, created at 64 MiB on first run and always mounted. It cannot be inserted or ejected from the Disk menu, and it is always read-only for the guest (DISK_FLAGS reads 1, WRITE fails with ERROR 6), so guests can boot from it but never modify it. The host `kvd install-boot` CLI can still rewrite the file offline while the machine is not running. Removable slots 1-7 are writable. `kazupc --disk installer.kvd --disk data.kvd` assigns removable disks to slots 1 and 2, in command-line order, with a maximum of 7 removable disks.

The Windows **Disk** menu offers **Create Disk...** (size in MiB) and **Manage Disks** (native submenus with Insert and Eject for slots 1 through 7; slot 0 is shown fixed read-only). Create only writes an image; it doesn't attach it. Insertions and ejections are queued; the active machine continues to see its existing disks until a machine reset (host menu or guest firmware/OS). Reset reopens and validates the selected images, flushes previous disks and applies all pending slot changes. Failed opens preserve the prior configuration and are reported in a host dialog. Disk paths cannot be assigned to more than one slot.

## KCCIOI disk boot

After its boot splash (F2 enters setup, F12 opens the boot menu), KCCIOI tries mounted KPSC disk slots in the saved boot order (default slot 0, the internal disk, then removable media in slots 1-7). The boot order is edited on the Setup Main page and persisted in NVRAM. The F12 boot menu lists Internal Disk and Disk 1-7 with their bootable payload size or empty/not bootable state and boots the chosen slot once; Esc falls back to the saved order. It reads sector 0 and checks for an 8-byte `KZBOOT01` record. If found and valid, it uses KPSC DMA to load the payload and jumps to the entry address. If no valid bootable image is found, it shows the No bootable device screen and the count of mounted disks. The Setup System page also reports mounted disks.

Sector 0 boot record (all integer fields are little-endian u64):

| Byte offset | Field |
|---|---|
| 0 | Magic `KZBOOT01` (8 bytes) |
| 8 | Raw payload length in bytes |
| 16 | RAM load address |
| 24 | RISC-V entry address |
| 32 | First payload LBA (normally 1) |
| 40–511 | Reserved, zero |

The firmware validates nonzero image length (at most 32 MiB), 4-byte aligned load address, 2-byte aligned entry within the payload, sector range on the selected disk, and that the rounded transfer fits installed RAM below a 256 KiB stack reserve at the RAM top (firmware and guest stacks live there, so small-RAM machines down to the 1 MiB configuration minimum can boot small payloads). Payload bytes are copied from consecutive 512-byte sectors directly into RAM (up to 128 sectors per controller command). This is a **raw RV64 binary boot protocol**, not an ELF, GPT or FAT32 loader. The guest's entry address must match the code's linked RAM address; for ordinary guests linked at 0, use the default load/entry values. At entry, `a0` holds the boot slot number (0-7) the payload was loaded from; other registers are unspecified. The bundled `guests/start.S` saves it in a `boot_slot` global.

To make and boot a disk image:

```powershell
cargo run -p kazupc --release -- kvd create system.kvd 64
cargo run -p kazupc --release -- kvd install-boot system.kvd guest.kazupc
cargo run -p kazupc --release -- kvd info system.kvd
cargo run -p kazupc --release -- --disk system.kvd
```

The `kvd install-boot` command also accepts optional decimal or `0x` hexadecimal LOAD_ADDR and ENTRY_ADDR arguments. For example: `kazupc kvd install-boot system.kvd guest.kazupc 0x10000 0x10000`. Do not modify a KVD image from the CLI while it is mounted by a running virtual machine.

The bundled installer guest (`guests/installer.kvd`, built from `guests/installer.c`) follows the same rule: it lists slots 1-7 with capacity and bootable state, lets the user pick the target disk, and writes the embedded payload there. The disk the installer itself booted from (reported in `a0`) is shown as INSTALLER and cannot be selected, so it cannot overwrite itself. Installing therefore requires attaching a writable target disk first (Disk menu Insert, or `--disk target.kvd` alongside the installer disk); with no writable disk attached the installer shows a message screen instead. After installation the saved boot order (internal disk first, then removable slots) falls through the read-only internal disk to the installed disk, unless the internal disk itself carries a boot record.

Raw disk boot does not add a bundled operating system. Disk filesystems, partition tables, ELF loading, snapshots and transactional storage remain out of scope.

The host Create Disk dialog explicitly confirms replacement of existing files (default No). Mounted or pending disk paths in this machine cannot be overwritten. CLI create still refuses existing files.
