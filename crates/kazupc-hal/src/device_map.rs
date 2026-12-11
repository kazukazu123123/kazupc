// Generated from devices.toml by cargo xtask gen-hal; do not edit.

pub const BUS_BASE: usize = 0x300009000;

pub const BUS_SIZE: usize = 0x10000;

pub const MMIO_WINDOW_BASE: usize = 0x300000000;

pub const MMIO_WINDOW_SIZE: usize = 0x10000000;

pub const VRAM_WINDOW_BASE: usize = 0x200000000;

pub const VRAM_WINDOW_SIZE: usize = 0x40000000;

pub const BUS_MAGIC: u32 = 0x4b425553;

pub const BUS_VERSION: u32 = 0x1;

pub const BUS_RECORD_SIZE: u32 = 0x20;

pub const BUS_HEADER_SIZE: u32 = 0x20;

pub const BUS_MAX_DEVICES: u32 = 0x7ff;

pub const CLASS_OTHER: u32 = 0x0;

pub const CLASS_MOUSE: u32 = 0x1;

pub const MOUSE_SIZE: u32 = 0x24;

pub const CLASS_KEYBOARD: u32 = 0x2;

pub const KEYBOARD_SIZE: u32 = 0x20;

pub const CLASS_TIMER: u32 = 0x3;

pub const TIMER_SIZE: u32 = 0x10;

pub const CLASS_INTERRUPT: u32 = 0x4;

pub const INTERRUPT_SIZE: u32 = 0x8;

pub const CLASS_PRESENT: u32 = 0x5;

pub const PRESENT_SIZE: u32 = 0x62c;

pub const CLASS_GPU: u32 = 0x6;

pub const GPU_SIZE: u32 = 0x3c;

pub const CLASS_METRICS: u32 = 0x7;

pub const METRICS_SIZE: u32 = 0x10;

pub const CLASS_NVRAM: u32 = 0x8;

pub const NVRAM_SIZE: u32 = 0x1000;

pub const CLASS_SYSTEM: u32 = 0x9;

pub const SYSTEM_SIZE: u32 = 0x4;

pub const CLASS_SMP: u32 = 0xa;

pub const SMP_SIZE: u32 = 0x1000;

pub const CLASS_STORAGE: u32 = 0xb;

pub const STORAGE_SIZE: u32 = 0x1000;

pub const CLASS_RTC: u32 = 0xc;

pub const RTC_SIZE: u32 = 0x30;

pub const MOUSE_X: u32 = 0x0;

pub const MOUSE_Y: u32 = 0x4;

pub const MOUSE_BUTTONS: u32 = 0x8;

pub const MOUSE_WHEEL: u32 = 0xc;

pub const MOUSE_DISPLAY: u32 = 0x10;

pub const MOUSE_MODE: u32 = 0x14;

pub const MOUSE_DELTA_X: u32 = 0x18;

pub const MOUSE_DELTA_Y: u32 = 0x1c;

pub const MOUSE_CAPTURED: u32 = 0x20;

pub const TIMER_NOW: u32 = 0x0;

pub const TIMER_COMPARE: u32 = 0x8;

pub const INTERRUPT_PENDING: u32 = 0x0;

pub const INTERRUPT_ACK: u32 = 0x4;

pub const PRESENT_COMMAND: u32 = 0x0;

pub const PRESENT_RECT_X: u32 = 0x4;

pub const PRESENT_RECT_Y: u32 = 0x8;

pub const PRESENT_RECT_W: u32 = 0xc;

pub const PRESENT_RECT_H: u32 = 0x10;

pub const PRESENT_CURSOR_X: u32 = 0x14;

pub const PRESENT_CURSOR_Y: u32 = 0x18;

pub const PRESENT_CURSOR_VISIBLE: u32 = 0x1c;

pub const PRESENT_CURSOR_PIXELS: u32 = 0x20;

pub const PRESENT_MODE_WIDTH: u32 = 0x620;

pub const PRESENT_MODE_HEIGHT: u32 = 0x624;

pub const PRESENT_MODE_APPLY: u32 = 0x628;

pub const GPU_X: u32 = 0x0;

pub const GPU_Y: u32 = 0x4;

pub const GPU_W: u32 = 0x8;

pub const GPU_H: u32 = 0xc;

pub const GPU_COLOR: u32 = 0x10;

pub const GPU_COMMAND: u32 = 0x14;

pub const GPU_STATE: u32 = 0x18;

pub const GPU_WIDTH: u32 = 0x1c;

pub const GPU_HEIGHT: u32 = 0x20;

pub const GPU_PITCH: u32 = 0x24;

pub const GPU_FORMAT: u32 = 0x28;

pub const GPU_VRAM_LO: u32 = 0x2c;

pub const GPU_VRAM_HI: u32 = 0x30;

pub const GPU_SOURCE_LO: u32 = 0x34;

pub const GPU_SOURCE_HI: u32 = 0x38;

pub const METRICS_BUSY: u32 = 0x0;

pub const METRICS_RAM_BYTES: u32 = 0x8;

pub const RTC_UNIX_LO: u32 = 0x0;

pub const RTC_UNIX_HI: u32 = 0x4;

pub const RTC_NANOS: u32 = 0x8;

pub const RTC_UTC_OFFSET_MINUTES: u32 = 0xc;

pub const RTC_YEAR: u32 = 0x10;

pub const RTC_MONTH: u32 = 0x14;

pub const RTC_DAY: u32 = 0x18;

pub const RTC_HOUR: u32 = 0x1c;

pub const RTC_MINUTE: u32 = 0x20;

pub const RTC_SECOND: u32 = 0x24;

pub const RTC_WEEKDAY: u32 = 0x28;

pub const RTC_DAY_OF_YEAR: u32 = 0x2c;

pub const STORAGE_VERSION: u32 = 0x0;

pub const STORAGE_FEATURES: u32 = 0x4;

pub const STORAGE_STATUS: u32 = 0x8;

pub const STORAGE_DISK_COUNT: u32 = 0xc;

pub const STORAGE_DISK_SELECT: u32 = 0x10;

pub const STORAGE_COMMAND: u32 = 0x14;

pub const STORAGE_LBA_LO: u32 = 0x18;

pub const STORAGE_LBA_HI: u32 = 0x1c;

pub const STORAGE_SECTOR_COUNT: u32 = 0x20;

pub const STORAGE_ERROR: u32 = 0x24;

pub const STORAGE_DMA_LO: u32 = 0x28;

pub const STORAGE_DMA_HI: u32 = 0x2c;

pub const STORAGE_CAPACITY_LO: u32 = 0x30;

pub const STORAGE_CAPACITY_HI: u32 = 0x34;

pub const STORAGE_SECTOR_SIZE: u32 = 0x38;

pub const STORAGE_DISK_FLAGS: u32 = 0x3c;

pub const STORAGE_IRQ_STATUS: u32 = 0x40;

pub const STORAGE_IRQ_ENABLE: u32 = 0x44;

pub const STORAGE_IRQ_ACK: u32 = 0x48;

pub const STORAGE_RAM_BYTES_LO: u32 = 0x50;

pub const STORAGE_RAM_BYTES_HI: u32 = 0x54;

pub const PRESENT_FULL: u32 = 0x1;

pub const PRESENT_RECT: u32 = 0x2;

pub const GPU_RECT: u32 = 0x1;

pub const GPU_GLYPH: u32 = 0x2;

pub const GPU_ALPHA_BLIT: u32 = 0x3;

pub const GPU_BITBLT: u32 = 0x4;

pub const SYSTEM_REBOOT: u32 = 0x1;

pub const SYSTEM_SHUTDOWN: u32 = 0x2;

pub const STORAGE_READ: u32 = 0x1;

pub const STORAGE_WRITE: u32 = 0x2;

pub const STORAGE_FLUSH: u32 = 0x3;

pub const STORAGE_IDENTIFY: u32 = 0x4;

pub const STORAGE_STATUS_IDLE: u32 = 0x0;

pub const STORAGE_STATUS_QUEUED: u32 = 0x1;

pub const STORAGE_STATUS_COMPLETED: u32 = 0x2;

pub const STORAGE_STATUS_ERROR: u32 = 0x3;

pub const STORAGE_MAX_DISKS: u32 = 0x8;

pub const STORAGE_MAX_SECTORS: u32 = 0x80;

pub const MOUSE_MODE_ABSOLUTE: u32 = 0x0;

pub const MOUSE_MODE_RELATIVE: u32 = 0x1;

pub const IRQ_MOUSE: u32 = 0x0;

pub const IRQ_KEYBOARD: u32 = 0x1;

pub const IRQ_STORAGE: u32 = 0x2;

pub const IRQ_VSYNC_BASE: u32 = 0x3;
