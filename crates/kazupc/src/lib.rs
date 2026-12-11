mod cpu;
mod devices;
mod hart;
mod machine;
mod smp;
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
