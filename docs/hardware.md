# Hardware and KazuPC Bus

Default desktop addresses (hexadecimal):

| Base | Device |
|---|---|
| 0 | RAM (128 MiB desktop default; ram_mb = 1 minimum boots firmware and small guests; 64 KiB library default) |
| 10000000 | Console |
| 100000000 | Firmware ROM |
| 200000000 | VRAM |
| 300000000 | Mouse |
| 300001000 | Keyboard |
| 300002000 | Timer |
| 300003000 | Input IRQ |
| 300004000 | Present |
| 300005000 | GPU |
| 300006000 | Metrics |
| 300007000 | NVRAM |
| 300008000 | System |
| 300009000 | KazuPC Bus |
| 30001A000 | SMP |

KazuPC Bus uses aligned read-only little-endian u32 registers. Header offsets 0,4,8,12,16: magic 0x4B425553, version 1, count, record size 32, reserved (reads 0). Records start at 32; offsets 0,4,8,12,16/20,24/28: ID, class, placeholder identifier, IRQ metadata, base low/high, size low/high. Classes 0 Other, 1 Mouse, 2 Keyboard, 3 Timer, 4 Interrupt, 5 Present, 6 GPU, 7 Metrics, 8 NVRAM, 9 System, 10 SMP. IRQ metadata is not a uniform routing ABI. IDs are not persistent. Discover by class.

Mouse u32 offsets 0/4/8/12/16: x/y/buttons/signed wheel/display ID. The initial position (and the position after reset) is the center of display 0, so firmware and guests start with the cursor in the same place. Non-debug wheel reads consume delta. Keyboard: 256 HID bits. Input IRQ pending at 0, W1C at 4 (mouse bit 0, keyboard bit 1, storage bit 2, vsync bit 3 + display index). Vsync raises on each display's refresh grid; guests pace animation by waiting for it (MEI) and acknowledging with W1C. Timer u64 elapsed microseconds at 0, compare at 8. Metrics u64 busy basis points at 0, RAM bytes at 8 (firmware and guest programs read this at entry to place their stack at the RAM top). System u32 command at 0: 1 reset, 2 stop. NVRAM payload 4096 bytes, host file adds CRC32; no legacy migration.


Mouse MMIO size is 36 bytes. Offset 0x14 is RW mode (0 absolute, 1 relative; other values rejected). Offsets 0x18 and 0x1C are signed saturating relative X/Y accumulators, independently consumed by non-debug reads. Offset 0x20 is RO capture state. Reset selects absolute mode. Mode changes clear deltas and buttons. Relative motion is accepted only while captured; absolute coordinates retain their last value in relative mode.

## Guest HAL (Rust and C)

`devices.toml` at the repository root is the single source of truth for device classes, default bases, register offsets, command values and IRQ bits. `cargo xtask gen-hal` generates the Rust constants (`crates/kazupc-hal/src/device_map.rs`, re-exported through the `kazupc_hal` crate used by firmware) and the C header (`include/kazupc_hal.h`, inline functions for zig cc / clang riscv64 freestanding guests) from it. Never edit the generated files by hand; edit `devices.toml` and regenerate:

```sh
cargo xtask gen-hal           # regenerate both files
cargo xtask gen-hal --check   # fail if either file is stale
```

The `hal_header` test runs the check, so drift between the device map, the Rust HAL and the C header fails the test suite. The kazupc-guests project keeps a copy of `kazupc_hal.h`; refresh it after regenerating.
