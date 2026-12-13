mod cpu;
mod devices;
mod hart;
pub mod host_config;
mod machine;
mod smp;

/// Guest physical address the KCCIOI firmware ROM is linked at;
/// install [`FIRMWARE_ROM`] here with
/// [`KazuPC::install_firmware`].
pub const FIRMWARE_BASE: u64 = 0x1_0000_0000;

/// KCCIOI firmware ROM image, built by this crate's build script.
/// Frontends (desktop GUI, headless CLI) install it at
/// [`FIRMWARE_BASE`] so every frontend boots the same firmware.
pub const FIRMWARE_ROM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/kccioi.rom"));
pub use cpu::{CpuSnapshot, format_crash_report, trap_cause_name};
pub use devices::audio::{
    AUDIO_BITS_PER_SAMPLE, AUDIO_BUFFER_FRAMES, AUDIO_CHANNELS, AUDIO_IRQ, AUDIO_SAMPLE_RATE,
    AUDIO_SIZE, Audio,
};
pub use devices::bus::{
    BUS_BASE, BUS_SIZE, DeviceClass, DeviceInfo, MMIO_WINDOW_BASE, MMIO_WINDOW_SIZE,
    VRAM_WINDOW_BASE, VRAM_WINDOW_SIZE,
};
pub use devices::display::{DisplayConfig, DisplayId, DisplayInfo, Frame};
pub use devices::input::{Keyboard, Mouse};
pub use devices::interrupt::InterruptSignal;
pub use devices::metrics::Metrics;
pub use devices::nvram::{NVRAM_SIZE, Nvram};
pub use devices::rtc::{RTC_SIZE, Rtc};
pub use hart::{HartMetrics, LimiterDecision, MachineMetrics, SpeedLimiter};
pub use machine::*;
pub use rsemu_core::BusError;
pub use rsemu_core::exec::{Access, Exit, ExitReason};
pub use rsemu_core::space::{MemAttrs, MemOps, MemResult, Region};
pub use smp::{CoreState, SMP_SIZE};

pub use devices::storage::controller::{
    MAX_DISKS, MAX_TRANSFER_SECTORS, STORAGE_IRQ, STORAGE_MMIO_SIZE, StorageController,
};
pub use devices::storage::{VirtualDisk, manager::DiskManager};
