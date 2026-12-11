# Getting started

```sh
rustup target add riscv64imac-unknown-none-elf
cargo build --release
cargo run --release
cargo run --release -- --disk system.kvd --cores 4 --max
```

Firmware builds automatically from Rust ELF load segments. No external llvm-objcopy is required for firmware. The machine boots from the disks configured in the [disks] section of kazupc-machine.toml (disk0 through disk7, empty means not attached; the default is disk0 = "internal.kvd", created as a 64 MiB image on first run if missing) plus any images attached with --disk, which fill the lowest-numbered empty slots; with no bootable disk the firmware shows a boot error. Guest programs are installed into a KVD image with the kvd install-boot command (see docs/storage.md). F2 opens setup. --cores accepts 1-64 (default 1); --speed N limits boot-core steps per second; --max or zero removes that limit; --displays N (1-4, default 1) opens one window per display. Machine defaults live in kazupc-machine.toml in the working directory (created on first run): [machine] cores, speed, ram_mb, [display] count, width, height, refresh_rate and [disks] disk0-disk7 image paths. kazupc-machine.example.toml in the repository root documents every option with its default; copy it to kazupc-machine.toml to customize. Command line options override the file. Rendering runs on its own thread, so the guest screen keeps updating while a Windows menu is open. Display 0 keeps the legacy VRAM/present/GPU addresses firmware uses; extra displays get VRAM at 0x2_0000_0000 + N*0x1000_0000 and present/GPU MMIO in the 0x3_0010_0000 window, discoverable through the bus device list. The menu and status bar live on display 0; mouse position reports the display index it is over.


The desktop window starts at the configured display dimensions as its physical client size (640 x 480 by default). The config width/height are only the initial mode: the guest can change the resolution at runtime through the present mode registers (see docs/graphics.md) and the window follows. Mouse coordinates use the current display dimensions. User resizing and maximization are disabled; the initial client size is not scaled by DPI.

The initial window size uses physical pixels matching the configured resolution rather than DPI-scaled logical units.

The guest selects mouse mode through MMIO. Relative mode captures the focused window, hides the host cursor, and uses raw mouse motion. Ctrl+Alt+G or focus loss releases capture without changing mode. Click to recapture; the capture click is consumed. Absolute mode releases capture. The window title indicates active capture.

Windows host: the Machine menu has a Running checkbox (pause/resume), CPU Speed, CPU State (a live window showing the boot hart's pc, registers, mstatus/mie/mip/mtvec/mepc/mcause/mtval, privilege mode, wfi state and step count, refreshed from a worker snapshot; when the CPU stops on a trap with no guest handler, the window opens automatically with a crash report naming the trap cause, faulting pc and instruction bytes, and hints such as an all-zero instruction or mtvec being 0), Reset with confirmation, and Exit with confirmation. Closing the window also asks for confirmation. CPU control messages are applied on the worker thread.
