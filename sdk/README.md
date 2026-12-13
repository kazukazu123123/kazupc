# KazuPC guest SDK

Everything needed to write a guest program for KazuPC in C (or C++):
guests are raw RV64 binaries linked at address 0, booted by the
KCCIOI firmware from a KVD disk image through the `BOOT` sector-0
record.

A whole program is a few lines. This is `examples/hello.c`:

```c
#include "../kazupc.h"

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

## High-level API (`kazupc.h`)

Include `kazupc.h` and call `kazupc_init()` once. Colors are
`0xAARRGGBB` (alpha 0 counts as opaque, so plain `0xRRGGBB`
works); `KAZUPC_RGB(r, g, b)`, `KAZUPC_RGBA(r, g, b, a)` and the
`KAZUPC_WHITE` / `KAZUPC_RED` / ... constants build them. Drawing
goes to display 0, clipped to the screen, and becomes visible at
the next vsync after `kazupc_present()`. Input is polled.

- `kazupc_init()` - set up interrupts and the GPU; returns 1 when
  a display is present.
- `kazupc_screen_width()`, `kazupc_screen_height()` - display 0
  size in pixels.
- `kazupc_get_resolution(&width, &height)` - read display 0
  size into two `int`s; either pointer may be `NULL`.
- `kazupc_set_resolution(width, height)` - change display 0
  mode (64..=3840 x 64..=2160); takes effect immediately and
  the host window resizes. Returns 1 on success.
- `kazupc_clear(color)` - fill the screen.
- `kazupc_rect(x, y, w, h, color)` - filled rectangle, alpha
  blended, clipped.
- `kazupc_draw_pixel(x, y, color)` - one pixel.
- `kazupc_text(x, y, color, "...")` - 5x7 text (uppercase
  letters, digits, `. / % :`; `\n` for a new line).
- `kazupc_present()` - queue the frame for the next vsync.
- `kazupc_wait_vsync()` - block until the next vsync; the usual
  frame pacing is draw, present, wait.
- `kazupc_mouse_x()`, `kazupc_mouse_y()`,
  `kazupc_mouse_buttons()` - pointer position and button bitmask
  (nonzero while a button is held). The cursor starts at the
  center of display 0.
- `kazupc_key_down(hid_code)` - 1 while a key is held. Codes are
  USB HID usages: `KAZUPC_KEY_ESC`, `KAZUPC_KEY_ENTER`,
  `KAZUPC_KEY_SPACE`, `KAZUPC_KEY_UP` / `DOWN` / `LEFT` / `RIGHT`,
  letters 4 (A) to 29 (Z), digits 30 (1) to 39 (0).
- `kazupc_time_ms()` - milliseconds since boot.
- `kazupc_rtc_unix()` - wall-clock Unix seconds (UTC) from the
  RTC, 0 if absent.
- `kazupc_rtc_date()` - broken-down UTC date/time as a
  `kazupc_date` struct (year, month, day, hour, minute, second,
  weekday with 0 = Sunday).
- `kazupc_sleep_ms(ms)` - sleep on the timer instead of spinning.
- `kazupc_audio_write(samples, frames)` - queue interleaved s16
  stereo 48 kHz samples for playback (starts the device on
  first use, blocks until queued; feed small chunks per frame).
  `kazupc_audio_stop_playback()` stops it. The low-level HAL
  ring API (`kazupc_audio_start`, `kazupc_audio_free_frames`,
  `kazupc_audio_write_pos`, half-empty IRQ bit
  `KAZUPC_IRQ_AUDIO`) is there for interrupt-driven feeding.
- `kazupc_device_by_uuid(KAZUPC_MOUSE_UUID, &dev)` - find a
  device by its stable device-type UUID; the record also carries
  its display name and description (`kazupc_device_name(&dev)`,
  `kazupc_device_description(&dev)`). A UUID names a device
  type, not one instance, so several devices may share it:
  `kazupc_devices_by_uuid(uuid, devs, max)` enumerates all of
  them in bus order (returning the total count), and
  `kazupc_find_uuid(uuid, bases, max)` does the same for BAR
  bases only. `kazupc_find_uuid_first(uuid)` returns just the
  first instance's BAR base, and class lookup
  (`kazupc_find(KAZUPC_CLASS_MOUSE)`) keeps working.

When you outgrow this layer, the generated low-level HAL
(`kazupc_hal.h`, included by `kazupc.h`) is still there: bus
enumeration by device class or UUID, storage, NVRAM, reboot/shutdown,
resolution changes. Device BAR addresses are auto-assigned by
the host; only the bus configuration window is fixed, so always
discover devices through the HAL helpers (for example
`kazupc_find(KAZUPC_CLASS_MOUSE)`).

## Contents

- `kazupc.h` - the high-level API above, hand-written on top of
  the HAL.
- `kazupc_hal.h` - generated C HAL. This file is generated from
  `../devices.toml` by `cargo xtask gen-hal` in the kazupc
  repository; do not edit it by hand. The `hal_header` test and
  the pre-commit hook fail while it is stale.
- `start.S` - shared startup: clears BSS (a warm reset preserves
  RAM), saves the boot slot from `a0` in the `boot_slot` global,
  and places the stack at the top of installed RAM (found by
  scanning the bus for Metrics). Then it calls `main`.
- `link.ld` - linker script: image at address 0, BSS bounds for
  `start.S`.
- `examples/hello.c` - the minimal guest above.

## Building

Requires zig (for `zig cc` and `zig objcopy`). From this directory:

```sh
zig cc -target riscv64-freestanding -mcpu=generic_rv64+m+a+c -O2 \
    -nostdlib -T link.ld start.S examples/hello.c -o hello.elf
zig objcopy -O binary hello.elf hello.kazupc
```

Clang works too, with a RISC-V target and the same linker script:

```sh
clang --target=riscv64-unknown-elf -march=rv64imac -O2 \
    -nostdlib -fuse-ld=lld -T link.ld start.S examples/hello.c \
    -o hello.elf
llvm-objcopy -O binary hello.elf hello.kazupc
```

The SDK does not ship a binary-extraction tool: create the raw
`.kazupc` payload yourself with `objcopy -O binary` (zig,
LLVM, or GNU) or your own tool. The payload must contain every
linked `PT_LOAD` segment's file bytes at its virtual address,
zero-filled between segments, starting at address 0; check
that your objcopy preserves all segments for your layout
before installing the result.

Your own program is just another C file with a `main` that
includes `kazupc.h`; there is no libc, so use the SDK helpers
and your own code only. In C++, declare it `extern "C" int
main(void)` so the startup code finds it.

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
already configures disks, `--disk` fills the lowest-numbered
empty slot, and F12 opens the boot menu to pick the disk.
