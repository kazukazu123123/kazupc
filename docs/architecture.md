# Architecture

The KazuPC CPU implementation (internal Rust type Cpu) wraps RV64GC harts and shares an AddressSpace for RAM, ROM and MMIO. Hart 0 runs on the coordinator; secondary harts use native threads. The desktop frontend uses winit and softbuffer.

The CPU core is brisk, a zero-dependency in-house RV64IMAFDC + M/S/U core with Sv39 MMU, PMP and a decoded basic-block cache, wrapped by the internal Cpu type. Fixed-width accesses wholly inside system RAM use a per-hart rsemu access cache that validates its resolved mappings against the address-space generation. Each access uses the shared RAM contents, and writes retain address-space monitoring and dirty-page tracking. MMIO and accesses that cross the end of system RAM use the byte interface. Guest RAM is interior-mutable and shared with sibling harts and DMA devices. Known limitations: instruction fetch is not distinguished from data reads at the bus interface, so fetch permission is not checked separately; AMO and PTE A/D updates are host CAS operations on the RAM cells and LR/SC use the address space's exclusive monitor, so cross-hart atomicity holds (see docs/smp.md for the one same-value SC residual); exceptions vector into the guest when a trap vector is installed and surface to the machine only when the guest has no handler. `examples/headless.rs` boots the real firmware headlessly and reports steps, execution MIPS and framebuffer state.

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
