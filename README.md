# KazuPC

KazuPC is a modular RISC-V virtual computer written in Rust. It
emulates a complete little PC — CPU, firmware, display, input,
storage, audio and more — that boots guest programs from disk
images, much like a real machine.

The CPU is [brisk](https://github.com/kazukazu123123/brisk), a
zero-dependency RV32/RV64 core (IMAFDC, M/S/U modes, Sv32/Sv39
MMU, PMP). KCCIOI is the built-in firmware: it shows a splash
screen, a setup utility (F2) and a boot menu (F12), then boots
the selected disk.

## Features

- **CPU**: RV64 (brisk), 1–64 harts, M/S/U privilege modes,
  Sv39 paging, PMP, trap delegation, exact soft-float.
- **Firmware (KCCIOI)**: graphical setup with boot-order editing,
  boot menu, persistent settings in NVRAM, device list.
- **Displays**: 1–4 windows, guest-selectable resolution up to
  3840x2160, vsync interrupts, hardware cursor plane, 2D GPU
  drawing commands (rectangles, glyphs, alpha blits).
- **Input**: absolute/relative mouse, USB HID keyboard state.
- **Storage**: up to 8 KVD disk images, DMA block transfers,
  sector-0 `BOOT` record boot protocol.
- **Audio**: s16 stereo PCM output at 48 kHz from an 8192-frame
  ring buffer in guest RAM.
- **Devices**: timer, interrupt controller, RTC (host wall
  clock), metrics, SMP control, system reset/shutdown.
- **KazuPC Bus**: PCI-style enumeration. Devices declare a
  class and BAR size; the host auto-assigns addresses. Every
  device type has a stable UUID, name and description that
  guests discover through the bus.
- **Guest SDK**: write guest programs in C/C++ with a small
  high-level API (`sdk/kazupc.h`) or the generated low-level
  HAL (`sdk/kazupc_hal.h`).

Interfaces are experimental and may change.

## Building

KazuPC depends on the brisk CPU crate as a sibling checkout:

```sh
git clone https://github.com/kazukazu123123/brisk
git clone https://github.com/kazukazu123123/kazupc
cd kazupc
rustup target add riscv64imac-unknown-none-elf
cargo build --release
```

The firmware builds automatically as part of the build; no
external objcopy is required. The desktop frontend uses the
same in-window menu on Windows, macOS, and Linux.

## Running

```sh
cargo run --release
cargo run --release -- --disk system.kvd --cores 4 --max
```

- F2 opens setup, F12 opens the boot menu.
- Machine settings live in `kazupc-machine.toml` in the working
  directory (created on first run); see
  `kazupc-machine.example.toml` for every option. Reset re-reads
  the file and applies it.
- Disks are KVD images. Create and prepare them with the
  built-in CLI:

```sh
kazupc kvd create disk0.kvd 64
kazupc kvd install-boot disk0.kvd program.kazupc
kazupc kvd info disk0.kvd
```

With no bootable disk the firmware shows a boot error. No
operating system is bundled; guest programs are separate.

## Writing guest programs

The `sdk/` folder has everything needed: `kazupc.h`
(high-level API), `kazupc_hal.h` (generated low-level HAL),
`start.S`, `link.ld` and an example. Users create the raw
`.kazupc` payload themselves (for example with
`objcopy -O binary` or their own tool); see the SDK README. A whole
program is a few lines:

```c
#include "kazupc.h"

int main(void) {
    kazupc_init();
    for (;;) {
        kazupc_clear(KAZUPC_DARK_BLUE);
        kazupc_text(16, 16, KAZUPC_WHITE, "HELLO KAZUPC");
        kazupc_rect(kazupc_mouse_x() - 4, kazupc_mouse_y() - 4, 8, 8,
                    kazupc_mouse_buttons() ? KAZUPC_RED : KAZUPC_WHITE);
        kazupc_present();
        kazupc_wait_vsync();
    }
}
```

See [sdk/README.md](sdk/README.md) for build commands
(zig cc / clang, riscv64 freestanding) and the full API.

The device map has a single source of truth in `devices.toml`;
`cargo xtask gen-hal` regenerates the Rust device map and the
C HAL headers from it, and a pre-commit hook checks they are
in sync.

## Documentation

- [Getting started](docs/getting-started.md)
- [Architecture](docs/architecture.md)
- [Hardware and KazuPC Bus](docs/hardware.md)
- [Graphics](docs/graphics.md)
- [Storage](docs/storage.md)
- [Firmware](docs/firmware.md)
- [SMP](docs/smp.md)
- [Development](docs/development.md)

## License

MIT. See [LICENSE](LICENSE). Third-party licenses are listed
in `THIRD_PARTY_LICENSES.html` (Help > Third-party Licenses on
Windows), including the IBM Plex Sans JP font (SIL OFL 1.1).
