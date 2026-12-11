use kazupc::{
    BUS_BASE, BUS_SIZE, DeviceClass, DisplayConfig, KazuPC, MMIO_WINDOW_BASE, MMIO_WINDOW_SIZE,
    MemAttrs, MemOps, MemResult, VRAM_WINDOW_BASE, VRAM_WINDOW_SIZE,
};
use std::sync::Arc;

#[derive(Debug)]
struct Device;

impl MemOps for Device {
    fn read(&self, _: u64, dst: &mut [u8], _: MemAttrs) -> MemResult {
        dst.fill(0);
        Ok(())
    }

    fn write(&self, _: u64, _: &[u8], _: MemAttrs) -> MemResult {
        Ok(())
    }
}

fn build() -> KazuPC {
    let mut pc = KazuPC::default();
    let display = pc
        .add_display(DisplayConfig {
            width: 640,
            height: 480,
            refresh_rate: 60,
        })
        .unwrap();
    pc.enable_present(display).unwrap();
    pc.enable_gpu(display).unwrap();
    pc.add_mouse().unwrap();
    pc.add_keyboard().unwrap();
    pc.add_timer().unwrap();
    pc.add_interrupt_controller().unwrap();
    pc.add_system_controller().unwrap();
    pc.enable_storage().unwrap();
    pc.add_device("metrics", 16, Arc::new(Device)).unwrap();
    pc.add_device("nvram", 4096, Arc::new(Device)).unwrap();
    pc
}

#[test]
fn bars_are_aligned_non_overlapping_and_inside_window() {
    let pc = build();
    let devices = pc.list_devices();
    assert!(devices.len() >= 10);
    for d in &devices {
        let align = d.size.next_power_of_two().max(0x1000);
        assert_eq!(d.base % align, 0, "{d:?} not {align}-aligned");
        assert!(d.base >= MMIO_WINDOW_BASE, "{d:?} below window");
        assert!(
            d.base + d.size <= MMIO_WINDOW_BASE + MMIO_WINDOW_SIZE,
            "{d:?} past window"
        );
        // The fixed bus configuration window is never assigned.
        assert!(
            d.base + d.size <= BUS_BASE || d.base >= BUS_BASE + BUS_SIZE,
            "{d:?} overlaps bus window"
        );
    }
    let mut ranges: Vec<(u64, u64)> = devices.iter().map(|d| (d.base, d.base + d.size)).collect();
    ranges.sort_unstable();
    for pair in ranges.windows(2) {
        assert!(pair[0].1 <= pair[1].0, "overlap: {pair:?}");
    }
}

#[test]
fn assignment_is_deterministic() {
    let a: Vec<(DeviceClass, u64, u64)> = build()
        .list_devices()
        .iter()
        .map(|d| (d.class, d.base, d.size))
        .collect();
    let b: Vec<(DeviceClass, u64, u64)> = build()
        .list_devices()
        .iter()
        .map(|d| (d.class, d.base, d.size))
        .collect();
    assert_eq!(a, b);
}

#[test]
fn vram_comes_from_vram_window_and_is_reused() {
    let mut pc = KazuPC::default();
    let config = DisplayConfig {
        width: 64,
        height: 64,
        refresh_rate: 60,
    };
    let a = pc.add_display(config).unwrap();
    let b = pc.add_display(config).unwrap();
    let va = pc.get_display(a).unwrap().vram_addr;
    let vb = pc.get_display(b).unwrap().vram_addr;
    for v in [va, vb] {
        assert!((VRAM_WINDOW_BASE..VRAM_WINDOW_BASE + VRAM_WINDOW_SIZE).contains(&v));
    }
    assert_ne!(va, vb);
    pc.remove_display(a).unwrap();
    let c = pc.add_display(config).unwrap();
    assert_eq!(pc.get_display(c).unwrap().vram_addr, va);
}

#[test]
fn removed_display_releases_its_bars() {
    let mut pc = KazuPC::default();
    let config = DisplayConfig {
        width: 64,
        height: 64,
        refresh_rate: 60,
    };
    let a = pc.add_display(config).unwrap();
    let present = pc.enable_present(a).unwrap();
    let gpu = pc.enable_gpu(a).unwrap();
    pc.remove_display(a).unwrap();
    assert!(pc.device_base(DeviceClass::Present).is_none());
    assert!(pc.device_base(DeviceClass::Gpu).is_none());
    let b = pc.add_display(config).unwrap();
    assert_eq!(pc.enable_present(b).unwrap(), present);
    assert_eq!(pc.enable_gpu(b).unwrap(), gpu);
}

#[test]
fn firmware_cannot_land_in_bar_windows() {
    let mut pc = KazuPC::default();
    assert!(pc.install_firmware(MMIO_WINDOW_BASE, &[0; 16]).is_err());
    assert!(pc.install_firmware(VRAM_WINDOW_BASE, &[0; 16]).is_err());
    assert!(pc.install_firmware(0x1_0000_0000, &[0; 16]).is_ok());
}
