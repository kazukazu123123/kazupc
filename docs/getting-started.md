# Getting started

```sh
rustup target add riscv64imac-unknown-none-elf
cargo build --release
cargo run --release
cargo run --release -- program.kazupc --cores 4 --max
```

Firmware builds automatically from Rust ELF load segments. No external llvm-objcopy is required for firmware. The optional image is raw code loaded at address zero. No image displays a firmware boot error; an invalid path is a host error. F2 opens setup. --cores accepts 1–64 (default 1); --speed N limits boot-core steps per second; --max or zero removes that limit.


The desktop window uses the configured GPU display dimensions as its fixed physical client size (640 x 480 by default). Mouse coordinates use the same display dimensions. Runtime display mode changes are not supported. User resizing and maximization are disabled; The initial client size is not scaled by DPI.

The initial fixed window size uses physical pixels matching the GPU resolution rather than DPI-scaled logical units.

The guest selects mouse mode through MMIO. Relative mode captures the focused window, hides the host cursor, and uses raw mouse motion. Ctrl+Alt+G or focus loss releases capture without changing mode. Click to recapture; the capture click is consumed. Absolute mode releases capture. The window title indicates active capture.

Windows host: the Machine menu has a Running checkbox (pause/resume), Reset with confirmation, and Exit with confirmation. Closing the window also asks for confirmation. CPU control messages are applied on the worker thread.
