# KazuPC guest SDK

Everything needed to write a guest program for KazuPC in C (or C++):
guests are raw RV64 binaries linked at address 0, booted by the
KCCIOI firmware from a KVD disk image through the `BOOT` sector-0
record.

## Contents

- `kazupc_hal.h` - generated C HAL: bus discovery by device class,
  mouse/keyboard, timer, GPU/present, storage, NVRAM, reboot/shutdown.
  Device BAR addresses are auto-assigned by the host; only the bus
  configuration window is fixed, so always discover devices through
  the header helpers (for example `kazupc_find(KAZUPC_CLASS_MOUSE)`).
  This file is generated from `../devices.toml` by
  `cargo xtask gen-hal` in the kazupc repository; do not edit it by
  hand. The `hal_header` test and the pre-commit hook fail while it
  is stale.
- `start.S` - shared startup: clears BSS (a warm reset preserves
  RAM), saves the boot slot from `a0` in the `boot_slot` global, and
  places the stack at the top of installed RAM (found by scanning
  the bus for Metrics). Then it calls `main`.
- `link.ld` - linker script: image at address 0, BSS bounds for
  `start.S`.
- `make_binary.py` - extracts the raw binary (`.kazupc`) from the
  linked ELF PT_LOAD segments. zig objcopy drops the first segment
  when a later segment starts at a nonzero address, so guests are
  extracted this way instead.
- `examples/hello.c` - minimal guest: dark blue screen, a square
  following the mouse, presented every vsync.

## Building

Requires zig (for `zig cc`) and Python 3. From this directory:

```sh
zig cc -target riscv64-freestanding -mcpu=generic_rv64+m+a+c -O2 \
    -nostdlib -T link.ld start.S examples/hello.c -o hello.elf
python3 make_binary.py hello.elf hello.kazupc
```

Clang works too, with a RISC-V target and the same linker script:

```sh
clang --target=riscv64-unknown-elf -march=rv64imac -O2 \
    -nostdlib -fuse-ld=lld -T link.ld start.S examples/hello.c \
    -o hello.elf
python3 make_binary.py hello.elf hello.kazupc
```

Your own program is just another C file with a `main` that includes
`kazupc_hal.h`; there is no libc, so use the HAL helpers and your
own code only.

## Installing to a disk and running

Use the kazupc host CLI to put the payload on a disk image, then
boot from it:

```sh
kazupc kvd create hello.kvd 64
kazupc kvd install-boot hello.kvd hello.kazupc
kazupc kvd info hello.kvd
kazupc --disk hello.kvd
```

`kvd create` makes a 64 MiB virtual disk image; `install-boot`
writes the `BOOT` record and payload. If `kazupc-machine.toml`
already configures disks, `--disk` fills the lowest-numbered empty
slot, and F12 opens the boot menu to pick the disk.
