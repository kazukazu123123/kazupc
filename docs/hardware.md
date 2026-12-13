# Hardware and KazuPC Bus

Fixed address map (hexadecimal). Everything else is
auto-assigned:

| Base | Region |
|---|---|
| 0 | RAM (128 MiB desktop default; ram_mb = 1 minimum boots firmware and small guests; 64 KiB library default) |
| 10000000 | Console |
| 100000000 | Firmware ROM |
| 300009000 | KazuPC Bus configuration window (128 KiB) |

Device addresses are not fixed. Like PCI BAR allocation, each
device declares only its class and BAR size, and the host
assigns a base address from a host-internal allocator window at enumeration
(first-fit in the order devices are added, so a given machine
configuration always gets the same map). Each BAR is aligned
to the next power of two at or above its size, minimum 4 KiB.
Display VRAM is assigned the same way from a host-internal
allocator window. Display 0 is not special: its present, GPU
and VRAM BARs are auto-assigned and discovered exactly like
every other display's, and the VRAM base is read from the
GPU's VRAM low/high registers. The bus configuration window
is the one fixed device address, like the PCI ECAM window: it
is the discovery mechanism itself, and the allocator reserves
it so no BAR overlaps it. The allocator windows themselves
are host-internal and are not part of the guest ABI; guests
must not assume any BAR base. Firmware cannot be installed
inside either allocator window.
Removing a display releases its VRAM, present and GPU BARs
for reuse. Guests must discover every device by class or UUID through
the bus; the Setup System page shows each device's name and
assigned base.

KazuPC Bus ABI version 2 uses aligned read-only little-endian u32 registers; other widths, unaligned accesses and writes fault. Header offsets 0, 4, 8, 12, 16: magic 0x4B425553, version 2, count, record size 144, reserved (reads 0). Records start at offset 32, at most 910 of them in the 128 KiB window. Each 144-byte record holds, at offsets 0, 4, 8, 12, 16/20, 24/28: ID, class, reserved (reads 0), IRQ metadata, base low/high, size low/high; then the device-type UUID (16 bytes at offset 32, canonical byte order), the display name (32 bytes at offset 48) and a one-line description (64 bytes at offset 80), both printable ASCII, NUL-terminated and NUL-padded. Classes 0 Other, 1 Mouse, 2 Keyboard, 3 Timer, 4 Interrupt, 5 Present, 6 GPU, 7 Metrics, 8 NVRAM, 9 System, 10 SMP, 11 Storage, 12 RTC, 13 Custom, 14 Audio (user-defined devices, identified by UUID rather than class; no plugin mechanism yet). IRQ metadata is not a uniform routing ABI. IDs and assigned bases are not persistent, but each device type's UUID, name and description are stable across machines (declared in `devices.toml`, never reused for a different device type); discover by class or by UUID.

Mouse u32 offsets 0/4/8/12/16: x/y/buttons/signed wheel/display ID. The initial position (and the position after reset) is the center of display 0, so firmware and guests start with the cursor in the same place. Non-debug wheel reads consume delta. Keyboard: 256 HID bits. Input IRQ pending at 0, W1C at 4 (mouse bit 0, keyboard bit 1, storage bit 2, vsync bit 3 + display index, audio bit 7). Vsync raises on each display's refresh grid; guests pace animation by waiting for it (MEI) and acknowledging with W1C. Timer u64 elapsed microseconds at 0, compare at 8. Metrics u64 busy basis points at 0 (maximum virtual CPU busy percent across harts: the busiest hart's runnable share of wall time, executing plus speed-limit wait, excluding WFI; 10000 = 100%), RAM bytes at 8 (firmware and guest programs read this at entry to place their stack at the RAM top). System aligned u32 command at offset 0: 1 reset, 2 stop, 3 suppress held input. Commands 1 and 2 are latched and serviced between CPU slices, including during a device-only tick or while hart 0 waits for an interrupt. Reset clears the latch. Unaligned or non-u32 accesses fault. Command 3 applies synchronously in the write: every keyboard key and mouse button held at that moment reads as released (and raises no input IRQ on release) until it is physically released; the next press after that release reads and interrupts normally. Firmware issues it at boot handoff so the Enter or click that selected the boot entry cannot reach the guest as a fresh press, without waiting for the release. Other command values fault. RTC (class 12, 48 bytes) is read-only host wall-clock time in UTC: u32 offsets 0/4 Unix seconds low/high (also readable as one aligned u64 at 0), 8 sub-second nanoseconds, 12 UTC offset minutes (always 0; fields are UTC), 16 year, 20 month (1-12), 24 day (1-31), 28 hour, 32 minute, 36 second, 40 weekday (0 = Sunday), 44 day of year (1-366). Reading offset 0 latches a snapshot and the other registers report that same instant, so read Unix seconds first for a consistent date; the first read after reset also latches. Writes and out-of-range or misaligned-width accesses fault. Reset clears the latch; the clock itself always follows the host. NVRAM payload 4096 bytes, host file adds CRC32; no legacy migration.


Audio (class 14, 64 bytes) is s16 stereo PCM output at a fixed
48000 Hz from an 8192-frame ring buffer in guest RAM. All
registers are aligned u32. Offsets: 0 status (RO; bit 0 running,
bit 1 half-empty, bit 2 host output stream active), 4 control
(RW; write 1 to start, 0 to stop, other bits fault), 8/12 DMA
ring address low/high (RW, only while stopped; 4-byte aligned,
the 32768-byte ring must lie inside RAM or start faults), 16
write_pos (RW, 0..8191; the guest fills frames ahead of it and
publishes them by advancing it), 20 read_pos (RO, host consumer),
24 free_frames (RO), 28 underrun_count (RO, silence frames
played while running; cleared on start), 32 sample_rate (RO,
48000), 36 channels (RO, 2), 40 bits_per_sample (RO, 16), 44
buffer_frames (RO, 8192; guests should read this and
free_frames rather than assume a ring size), 48 irq_enable
(RW bit 0), 52
irq_status (bit 0 half-empty, write-1-to-clear), 56/60
frames_played low/high (RO). One ring frame is always kept
empty, so at most 8191 frames (~171 ms) can be queued. The host
consumes at 48 kHz and resamples linearly to the output
device's rate when it differs (cpal on Windows; other builds,
or no output device, drain the ring silently on the machine
tick with identical guest-visible timing). A headless frontend
may instead claim the ring as an external consumer
(`Audio::set_external_output`, used by kazupc-cli): no host
stream is opened, status bit 2 reads set, and the frontend's
48 kHz pull rate drives the same timing. An empty ring plays
silence and counts underrun frames. When the queued count
falls to half the buffer or less, irq_status bit 0 latches and,
if enabled, interrupt-controller bit 7 is raised. Reset stops
playback and clears all registers. Writes to read-only
registers, out-of-range offsets and misaligned widths fault.

Mouse MMIO size is 36 bytes. Offset 0x14 is RW mode (0 absolute, 1 relative; other values rejected). Offsets 0x18 and 0x1C are signed saturating relative X/Y accumulators, independently consumed by non-debug reads. Offset 0x20 is RO capture state. Reset selects absolute mode. Mode changes clear deltas and buttons. Relative motion is accepted only while captured; absolute coordinates retain their last value in relative mode.

## Guest HAL (Rust and C)

`devices.toml` at the repository root is the single source of truth for device classes, BAR sizes, names, descriptions, UUIDs, register offsets, command values and IRQ bits. `cargo xtask gen-hal` generates the Rust constants (`crates/kazupc-hal/src/device_map.rs`, re-exported through the `kazupc_hal` crate used by firmware) and the C header (`include/kazupc_hal.h` and the SDK copy `sdk/kazupc_hal.h`, inline functions for zig cc / clang riscv64 freestanding guests; see `sdk/README.md`) from it. Never edit the generated files by hand; edit `devices.toml` and regenerate:

```sh
cargo xtask gen-hal           # regenerate all generated files
cargo xtask gen-hal --check   # fail if any file is stale
```

The `hal_header` test runs the check, so drift between the device map, the Rust HAL and the C header fails the test suite. The kazupc-guests project keeps a copy of `kazupc_hal.h`; refresh it after regenerating.

A UUID identifies a device type, not a single instance. Several devices may carry the same UUID (for example two units of the same model, including future Custom devices); duplicates are allowed and are not an error. Guests enumerate every match in bus enumeration order and pick an instance by its index in that order: Rust `devices_by_uuid(uuid, out)` (records) and `find_uuid_all(uuid, out)` (BAR bases), C `kazupc_devices_by_uuid(uuid, out, max)` (SDK) and `kazupc_find_uuid(uuid, out_bases, max)`. Each fills the caller's buffer up to its length and returns the total match count, which may exceed the buffer. `device_by_uuid` / `find_uuid_first` (Rust) and `kazupc_device_by_uuid` / `kazupc_find_uuid_first` (C) return instance 0. Nothing stops a device from claiming another type's UUID, including a built-in one; that is accepted, because a future plugin device would be native host code and is trusted by construction, so guests should treat UUID identity as a type hint from a trusted machine configuration, not as authentication.
