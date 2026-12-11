use kazupc::{DeviceClass, KazuPC};
use std::time::{SystemTime, UNIX_EPOCH};

fn read32(pc: &KazuPC, addr: u64) -> u32 {
    u32::from_le_bytes(pc.read_memory(addr, 4).unwrap().try_into().unwrap())
}

#[test]
fn rtc_reports_host_wall_clock_utc() {
    let mut pc = KazuPC::default();
    let base = pc.add_rtc().unwrap();
    assert_eq!(pc.device_base(DeviceClass::Rtc), Some(base));
    assert!(pc.add_rtc().is_err());

    let before = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    // Reading unix_lo latches the snapshot the fields report.
    let lo = read32(&pc, base) as u64;
    let hi = read32(&pc, base + 4) as u64;
    let unix = lo | hi << 32;
    let after = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    assert!((before..=after).contains(&unix), "unix {unix}");

    let nanos = read32(&pc, base + 8);
    assert!(nanos < 1_000_000_000);
    assert_eq!(read32(&pc, base + 12), 0); // UTC offset minutes

    let year = read32(&pc, base + 16);
    let month = read32(&pc, base + 20);
    let day = read32(&pc, base + 24);
    let hour = read32(&pc, base + 28);
    let minute = read32(&pc, base + 32);
    let second = read32(&pc, base + 36);
    let weekday = read32(&pc, base + 40);
    let day_of_year = read32(&pc, base + 44);
    assert!((2024..=2100).contains(&year), "year {year}");
    assert!((1..=12).contains(&month));
    assert!((1..=31).contains(&day));
    assert!(hour < 24 && minute < 60 && second < 60);
    assert!(weekday < 7);
    assert!((1..=366).contains(&day_of_year));
    // Broken-down time must agree with the latched Unix seconds.
    assert_eq!(hour as u64, (unix % 86_400) / 3600);
    assert_eq!(minute as u64, (unix % 3600) / 60);
    assert_eq!(second as u64, unix % 60);
    assert_eq!(weekday as u64, (unix / 86_400 + 4) % 7);

    // Read-only: writes and out-of-range reads fault.
    assert!(pc.write_memory(base, &0u32.to_le_bytes()).is_err());
    assert!(pc.read_memory(base + 48, 4).is_err());
}
