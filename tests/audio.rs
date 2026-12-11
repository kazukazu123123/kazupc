use kazupc::{DeviceClass, KazuPC};

const DMA: u64 = 0x8000;

fn read32(pc: &KazuPC, addr: u64) -> u32 {
    u32::from_le_bytes(pc.read_memory(addr, 4).unwrap().try_into().unwrap())
}

fn write32(pc: &KazuPC, addr: u64, value: u32) {
    pc.write_memory(addr, &value.to_le_bytes()).unwrap();
}

/// Fill ring frames [start, start+count) with a ramp so tests
/// can tell frames apart: left = frame index, right = -index.
fn fill(pc: &KazuPC, start: u32, count: u32) {
    for i in 0..count {
        let frame = (start + i) % 1024;
        let value = (frame as i16) as u16 as u32 | (((-(frame as i16)) as u16 as u32) << 16);
        write32(pc, DMA + u64::from(frame) * 4, value);
    }
}

#[test]
fn audio_ring_buffer_playback_and_underrun() {
    let mut pc = KazuPC::default();
    let audio = pc.add_audio().unwrap();
    assert!(pc.add_audio().is_err());
    let base = pc.device_base(DeviceClass::Audio).unwrap();
    let info = pc
        .list_devices()
        .into_iter()
        .find(|d| d.class == DeviceClass::Audio)
        .unwrap();
    assert_eq!(info.name, "KazuPC Audio");
    assert_eq!(info.size, 64);

    // Format registers are read-only constants.
    assert_eq!(read32(&pc, base + 32), 48_000);
    assert_eq!(read32(&pc, base + 36), 2);
    assert_eq!(read32(&pc, base + 40), 16);
    assert_eq!(read32(&pc, base + 44), 1024);
    assert!(pc.write_memory(base + 32, &0u32.to_le_bytes()).is_err());
    assert!(pc.read_memory(base + 64, 4).is_err());

    // Starting with a DMA buffer outside RAM faults.
    write32(&pc, base + 8, 0x10_0000);
    assert!(pc.write_memory(base + 4, &1u32.to_le_bytes()).is_err());
    assert_eq!(read32(&pc, base) & 1, 0);

    // Queue 600 frames and start.
    fill(&pc, 0, 600);
    write32(&pc, base + 8, DMA as u32);
    write32(&pc, base + 12, 0);
    write32(&pc, base + 16, 600);
    write32(&pc, base + 48, 1); // irq_enable
    write32(&pc, base + 4, 1); // start
    assert_eq!(read32(&pc, base) & 1, 1);
    assert_eq!(read32(&pc, base + 24), 423); // free = 1023 - 600

    // Pull 100 frames: ramp order, read_pos advances.
    let mut out = vec![0i16; 200];
    audio.pull_frames(&mut out);
    for i in 0..100 {
        assert_eq!(out[i * 2], i as i16);
        assert_eq!(out[i * 2 + 1], -(i as i16));
    }
    assert_eq!(read32(&pc, base + 20), 100);
    assert_eq!(read32(&pc, base + 56), 100); // frames_played
    assert_eq!(read32(&pc, base + 28), 0); // underruns

    // 500 queued: at/below half, half-empty IRQ latched.
    assert_ne!(read32(&pc, base) & 2, 0);
    assert_eq!(read32(&pc, base + 52), 1);
    write32(&pc, base + 52, 1); // W1C
    assert_eq!(read32(&pc, base + 52), 0);

    // Drain the rest plus 50 frames of underrun silence.
    let mut out = vec![7i16; 550 * 2];
    audio.pull_frames(&mut out);
    assert_eq!(out[499 * 2], 599);
    assert!(out[500 * 2..].iter().all(|&s| s == 0));
    assert_eq!(read32(&pc, base + 28), 50);
    assert_eq!(read32(&pc, base + 24), 1023);

    // Wrap: refill across the ring end and pull through it.
    fill(&pc, 600, 500);
    write32(&pc, base + 16, (600 + 500) % 1024);
    let mut out = vec![0i16; 500 * 2];
    audio.pull_frames(&mut out);
    for i in 0..500u32 {
        let frame = (600 + i) % 1024;
        assert_eq!(out[(i * 2) as usize], frame as i16, "frame {i}");
    }
    assert_eq!(read32(&pc, base + 20), 76);

    // DMA address cannot move while running; stop then move.
    assert!(pc.write_memory(base + 8, &0u32.to_le_bytes()).is_err());
    write32(&pc, base + 4, 0);
    assert_eq!(read32(&pc, base) & 1, 0);
    // Stopped pulls are silence and do not count underruns.
    let underruns = read32(&pc, base + 28);
    let mut out = vec![7i16; 20];
    audio.pull_frames(&mut out);
    assert!(out.iter().all(|&s| s == 0));
    assert_eq!(read32(&pc, base + 28), underruns);
}
