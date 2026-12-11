// Generated from devices.toml by cargo xtask gen-hal; do not edit.

pub const BUS_BASE: usize = 0x300009000;

pub const BUS_SIZE: usize = 0x20000;

pub const MMIO_WINDOW_BASE: usize = 0x300000000;

pub const MMIO_WINDOW_SIZE: usize = 0x20000000;

pub const VRAM_WINDOW_BASE: usize = 0x200000000;

pub const VRAM_WINDOW_SIZE: usize = 0x40000000;

pub const BUS_MAGIC: u32 = 0x4b425553;

pub const BUS_VERSION: u32 = 0x2;

pub const BUS_RECORD_SIZE: u32 = 0x90;

pub const BUS_HEADER_SIZE: u32 = 0x20;

pub const BUS_MAX_DEVICES: u32 = 0x38e;

pub const BUS_UUID_OFFSET: u32 = 0x20;

pub const BUS_NAME_OFFSET: u32 = 0x30;

pub const BUS_NAME_SIZE: u32 = 0x20;

pub const BUS_DESCRIPTION_OFFSET: u32 = 0x50;

pub const BUS_DESCRIPTION_SIZE: u32 = 0x40;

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

pub const CLASS_AUDIO: u32 = 0xe;

pub const AUDIO_SIZE: u32 = 0x40;

pub const CLASS_CUSTOM: u32 = 0xd;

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

pub const AUDIO_STATUS: u32 = 0x0;

pub const AUDIO_CONTROL: u32 = 0x4;

pub const AUDIO_DMA_LO: u32 = 0x8;

pub const AUDIO_DMA_HI: u32 = 0xc;

pub const AUDIO_WRITE_POS: u32 = 0x10;

pub const AUDIO_READ_POS: u32 = 0x14;

pub const AUDIO_FREE_FRAMES: u32 = 0x18;

pub const AUDIO_UNDERRUN_COUNT: u32 = 0x1c;

pub const AUDIO_SAMPLE_RATE: u32 = 0x20;

pub const AUDIO_CHANNELS: u32 = 0x24;

pub const AUDIO_BITS_PER_SAMPLE: u32 = 0x28;

pub const AUDIO_BUFFER_FRAMES: u32 = 0x2c;

pub const AUDIO_IRQ_ENABLE: u32 = 0x30;

pub const AUDIO_IRQ_STATUS: u32 = 0x34;

pub const AUDIO_FRAMES_PLAYED_LO: u32 = 0x38;

pub const AUDIO_FRAMES_PLAYED_HI: u32 = 0x3c;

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

pub const SYSTEM_SUPPRESS_HELD_INPUT: u32 = 0x3;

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

pub const AUDIO_FORMAT_SAMPLE_RATE: u32 = 0xbb80;

pub const AUDIO_FORMAT_CHANNELS: u32 = 0x2;

pub const AUDIO_FORMAT_BITS_PER_SAMPLE: u32 = 0x10;

pub const AUDIO_FORMAT_BUFFER_FRAMES: u32 = 0x2000;

pub const AUDIO_STATUS_RUNNING: u32 = 0x1;

pub const AUDIO_STATUS_HALF_EMPTY: u32 = 0x2;

pub const AUDIO_STATUS_HOST_OUTPUT: u32 = 0x4;

pub const AUDIO_CONTROL_ENABLE: u32 = 0x1;

pub const AUDIO_IRQ_HALF_EMPTY: u32 = 0x1;

pub const IRQ_MOUSE: u32 = 0x0;

pub const IRQ_KEYBOARD: u32 = 0x1;

pub const IRQ_STORAGE: u32 = 0x2;

pub const IRQ_VSYNC_BASE: u32 = 0x3;

pub const IRQ_AUDIO: u32 = 0x7;

pub const OTHER_UUID: [u8; 16] = [
    0x9f, 0xfe, 0x68, 0xd2, 0x04, 0x52, 0x57, 0x38, 0xa6, 0xe6, 0x28, 0xba, 0xd4, 0xee, 0x46, 0xab,
];

pub const OTHER_NAME: &str = "KazuPC Other Device";

pub const OTHER_DESCRIPTION: &str = "Unclassified KazuPC device";

pub const MOUSE_UUID: [u8; 16] = [
    0x89, 0x0b, 0xd9, 0x2d, 0xbf, 0xd6, 0x5d, 0x7d, 0xb5, 0x08, 0x3e, 0x68, 0xee, 0x06, 0x6e, 0x6b,
];

pub const MOUSE_NAME: &str = "KazuPC Mouse";

pub const MOUSE_DESCRIPTION: &str = "Absolute and relative pointer input";

pub const KEYBOARD_UUID: [u8; 16] = [
    0xd0, 0x44, 0x95, 0xd3, 0xdc, 0xc3, 0x56, 0xf1, 0xb7, 0x11, 0xe0, 0x83, 0xab, 0x55, 0x4d, 0x75,
];

pub const KEYBOARD_NAME: &str = "KazuPC Keyboard";

pub const KEYBOARD_DESCRIPTION: &str = "USB HID keyboard state";

pub const TIMER_UUID: [u8; 16] = [
    0x9d, 0xdf, 0x95, 0x9a, 0xe5, 0x11, 0x5b, 0xfc, 0xa9, 0x80, 0xe4, 0xa1, 0x7e, 0xc9, 0xbd, 0x9b,
];

pub const TIMER_NAME: &str = "KazuPC Timer";

pub const TIMER_DESCRIPTION: &str = "Microsecond timer and deadline compare";

pub const INTERRUPT_UUID: [u8; 16] = [
    0x79, 0x8f, 0xa0, 0x8f, 0x09, 0x46, 0x54, 0x35, 0x87, 0x55, 0xc0, 0x50, 0xbd, 0x14, 0xe5, 0xc5,
];

pub const INTERRUPT_NAME: &str = "KazuPC Interrupt Controller";

pub const INTERRUPT_DESCRIPTION: &str = "Pending interrupt bits and acknowledgement";

pub const PRESENT_UUID: [u8; 16] = [
    0xeb, 0x09, 0x65, 0x21, 0x90, 0x20, 0x51, 0x63, 0x9f, 0x67, 0xec, 0xa3, 0x88, 0x11, 0x34, 0x8d,
];

pub const PRESENT_NAME: &str = "KazuPC Present";

pub const PRESENT_DESCRIPTION: &str = "Display scanout, cursor and mode control";

pub const GPU_UUID: [u8; 16] = [
    0x88, 0xe6, 0xcf, 0x3b, 0xd8, 0x7b, 0x51, 0xb1, 0x99, 0xb5, 0x8d, 0x37, 0xba, 0x74, 0x15, 0xf3,
];

pub const GPU_NAME: &str = "KazuPC GPU";

pub const GPU_DESCRIPTION: &str = "2D drawing commands and display information";

pub const METRICS_UUID: [u8; 16] = [
    0x42, 0xf2, 0x8e, 0xc9, 0x6b, 0x15, 0x52, 0xb9, 0xba, 0xab, 0x9f, 0x02, 0x48, 0xad, 0xd3, 0xd8,
];

pub const METRICS_NAME: &str = "KazuPC Metrics";

pub const METRICS_DESCRIPTION: &str = "Host CPU load and installed RAM size";

pub const NVRAM_UUID: [u8; 16] = [
    0x7d, 0x0a, 0xe8, 0x25, 0xd8, 0x48, 0x50, 0x4e, 0x8c, 0xa7, 0x9e, 0x90, 0x97, 0x6e, 0x34, 0x0a,
];

pub const NVRAM_NAME: &str = "KazuPC NVRAM";

pub const NVRAM_DESCRIPTION: &str = "Persistent firmware settings storage";

pub const SYSTEM_UUID: [u8; 16] = [
    0x46, 0xfa, 0xe3, 0xbe, 0x67, 0xf5, 0x57, 0xb6, 0xa5, 0x89, 0xab, 0x7c, 0xe4, 0x3b, 0x3e, 0x5e,
];

pub const SYSTEM_NAME: &str = "KazuPC System Controller";

pub const SYSTEM_DESCRIPTION: &str = "Machine reset and shutdown control";

pub const SMP_UUID: [u8; 16] = [
    0x58, 0x83, 0x4c, 0x2d, 0x0d, 0x52, 0x59, 0x9d, 0xad, 0xde, 0x7f, 0xe2, 0x05, 0x2f, 0x0d, 0xf2,
];

pub const SMP_NAME: &str = "KazuPC SMP Controller";

pub const SMP_DESCRIPTION: &str = "Secondary hart start and park control";

pub const STORAGE_UUID: [u8; 16] = [
    0x08, 0x70, 0x1d, 0xe4, 0x2c, 0xfd, 0x57, 0x75, 0xa2, 0x18, 0x69, 0xd4, 0x1e, 0xa5, 0xf5, 0x23,
];

pub const STORAGE_NAME: &str = "KazuPC Storage Controller";

pub const STORAGE_DESCRIPTION: &str = "Block storage controller (KPSC)";

pub const RTC_UUID: [u8; 16] = [
    0x0e, 0x27, 0x96, 0xdf, 0xd4, 0xcf, 0x5c, 0xad, 0x89, 0xec, 0x1b, 0xba, 0xe4, 0xe1, 0x3f, 0x53,
];

pub const RTC_NAME: &str = "KazuPC RTC";

pub const RTC_DESCRIPTION: &str = "Host wall-clock date and time in UTC";

pub const AUDIO_UUID: [u8; 16] = [
    0xbe, 0xba, 0x11, 0xd2, 0x49, 0xc9, 0x41, 0x20, 0xb2, 0x25, 0x8b, 0x90, 0xa0, 0xeb, 0xa5, 0x3e,
];

pub const AUDIO_NAME: &str = "KazuPC Audio";

pub const AUDIO_DESCRIPTION: &str = "Stereo PCM output, 48 kHz s16 ring buffer";

pub const CUSTOM_UUID: [u8; 16] = [
    0x85, 0xb7, 0x47, 0x45, 0xb2, 0x57, 0x53, 0xbb, 0x81, 0xca, 0x91, 0x2b, 0xa1, 0xee, 0x15, 0xab,
];

pub const CUSTOM_NAME: &str = "KazuPC Custom Device";

pub const CUSTOM_DESCRIPTION: &str = "User-defined device identified by UUID";
