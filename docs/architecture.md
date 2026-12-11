# Architecture

The KazuPC CPU implementation (internal Rust type Cpu) wraps RV64GC harts and shares an AddressSpace for RAM, ROM and MMIO. Hart 0 runs on the coordinator; secondary harts use native threads. The desktop frontend uses winit and softbuffer.

The CPU core is brisk, a zero-dependency in-house RV64IMAFDC + M/S/U core with Sv39 MMU, PMP and a decoded basic-block cache, wrapped by the internal Cpu type. brisk uses the fixed-width AddressSpace interface for accesses wholly inside system RAM and the byte interface for other regions, including MMIO. Guest RAM is interior-mutable and shared with sibling harts and DMA devices. Known limitations: instruction fetch is not distinguished from data reads at the bus interface, so fetch permission is not checked separately; AMO/LR/SC are bus read-modify-write sequences, so cross-hart atomicity is not guaranteed; exceptions vector into the guest when a trap vector is installed and surface to the machine only when the guest has no handler. `examples/headless.rs` boots the real firmware headlessly and reports steps, execution MIPS and framebuffer state.

| Path | Responsibility |
|---|---|
| crates/kazupc | Host machine, CPU, devices, frontend |
| crates/kazupc-hal | Guest no_std HAL |
| crates/kccioi | Firmware |
| crates/kccioi-ui | UI, input, cursor, font atlas |
| tests | Integration tests |
| tools | Development utilities |

This repository contains only the PC core and firmware. Guest programs (samples and the installer) live in the separate kazupc-guests project, expected as a sibling directory; their boot payloads are built there and installed into KVD images with the host `kvd` CLI.

Warm reset retains RAM, ROM and NVRAM, resets built-in devices and parks secondary harts. Custom device reset is not automatic. Firmware hands off to address zero. No filesystem bootloader or guest SMP scheduler exists yet.
