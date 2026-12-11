use kazupc::{BUS_BASE, DeviceClass, KazuPC};
use std::collections::HashSet;

fn read32(pc: &KazuPC, addr: u64) -> u32 {
    u32::from_le_bytes(pc.read_memory(addr, 4).unwrap().try_into().unwrap())
}

fn read_bytes(pc: &KazuPC, addr: u64, len: usize) -> Vec<u8> {
    (0..len)
        .step_by(4)
        .flat_map(|i| read32(pc, addr + i as u64).to_le_bytes())
        .take(len)
        .collect()
}

fn c_string(bytes: &[u8]) -> &str {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    assert!(bytes[end..].iter().all(|&b| b == 0), "NUL padding");
    std::str::from_utf8(&bytes[..end]).unwrap()
}

#[test]
fn bus_records_carry_name_description_and_uuid() {
    let mut pc = KazuPC::default();
    pc.add_mouse().unwrap();
    pc.add_rtc().unwrap();

    // Header: magic, ABI version 2, count, 144-byte records.
    assert_eq!(read32(&pc, BUS_BASE), 0x4b425553);
    assert_eq!(read32(&pc, BUS_BASE + 4), 2);
    assert_eq!(read32(&pc, BUS_BASE + 12), 144);
    let count = read32(&pc, BUS_BASE + 8) as usize;
    let devices = pc.list_devices();
    assert_eq!(count, devices.len());

    let mut uuids = HashSet::new();
    for (i, device) in devices.iter().enumerate() {
        let record = BUS_BASE + 32 + i as u64 * 144;
        assert_eq!(read32(&pc, record), device.id);
        assert_eq!(read32(&pc, record + 4), device.class as u32);
        assert_eq!(read32(&pc, record + 8), 0, "reserved");
        assert_eq!(read32(&pc, record + 12), device.irq);
        let base = read32(&pc, record + 16) as u64 | (read32(&pc, record + 20) as u64) << 32;
        let size = read32(&pc, record + 24) as u64 | (read32(&pc, record + 28) as u64) << 32;
        assert_eq!((base, size), (device.base, device.size));
        assert_eq!(read_bytes(&pc, record + 32, 16), device.uuid);
        assert_eq!(c_string(&read_bytes(&pc, record + 48, 32)), device.name);
        assert_eq!(
            c_string(&read_bytes(&pc, record + 80, 64)),
            device.description
        );
        assert!(!device.name.is_empty() && !device.description.is_empty());
        assert!(uuids.insert(device.uuid), "duplicate UUID");
    }

    // Class discovery still works, and the mouse record is the
    // stable identity declared in devices.toml.
    let mouse = devices
        .iter()
        .find(|d| d.class == DeviceClass::Mouse)
        .unwrap();
    assert_eq!(pc.device_base(DeviceClass::Mouse), Some(mouse.base));
    assert_eq!(mouse.name, "KazuPC Mouse");
    assert_eq!(
        mouse.uuid,
        [
            0x89, 0x0b, 0xd9, 0x2d, 0xbf, 0xd6, 0x5d, 0x7d, 0xb5, 0x08, 0x3e, 0x68, 0xee, 0x06,
            0x6e, 0x6b
        ]
    );
}
