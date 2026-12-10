# Architecture

The KazuPC CPU implementation (internal Rust type Cpu) wraps rsemu RV64GC harts and shares an AddressSpace for RAM, ROM and MMIO. Hart 0 runs on the coordinator; secondary harts use native threads. The desktop frontend uses winit and softbuffer.

| Path | Responsibility |
|---|---|
| crates/kazupc | Host machine, CPU, devices, frontend |
| crates/kazupc-hal | Guest no_std HAL |
| crates/kccioi | Firmware |
| crates/kccioi-ui | UI, input, cursor, font atlas |
| guests | Standalone guest samples and build helpers |
| tests | Integration tests |
| tools | Development utilities |

Warm reset retains RAM, ROM and NVRAM, resets built-in devices and parks secondary harts. Custom device reset is not automatic. Firmware hands off to address zero. No filesystem bootloader or guest SMP scheduler exists yet.

