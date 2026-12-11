/// Run the machine past one refresh interval so the queued flip
/// scans out. Tests use a 1000 Hz refresh rate to keep this fast;
/// tick(0) services vsync without executing guest code.
fn flip(cpu: &mut kazupc::KazuPC) {
    cpu.start();
    cpu.tick(0);
    std::thread::sleep(std::time::Duration::from_millis(3));
    cpu.tick(0);
}

#[test]
fn present_is_atomic() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 2,
            height: 2,
            vram_addr: 0x20000000,
            refresh_rate: 1000,
        })
        .unwrap();
    cpu.enable_present(id, 0x20001000).unwrap();
    cpu.write_memory(0x20000000, &[1; 16]).unwrap();
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![0; 16]);
    cpu.write_memory(0x20001000, &1u32.to_le_bytes()).unwrap();
    // Queued flip is not scanned out until vsync.
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![0; 16]);
    cpu.write_memory(0x20000000, &[2; 16]).unwrap();
    flip(&mut cpu);
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![1; 16]);
}

#[test]
fn partial_present_preserves_other_pixels() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 3,
            height: 2,
            vram_addr: 0x20000000,
            refresh_rate: 1000,
        })
        .unwrap();
    cpu.enable_present(id, 0x20001000).unwrap();
    cpu.write_memory(0x20000000, &[7; 24]).unwrap();
    for (i, v) in [1u32, 0, 9, 1].into_iter().enumerate() {
        cpu.write_memory(0x20001004 + i as u64 * 4, &v.to_le_bytes())
            .unwrap();
    }
    cpu.write_memory(0x20001000, &2u32.to_le_bytes()).unwrap();
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![0; 24]);
    flip(&mut cpu);
    assert_eq!(
        cpu.capture_frame(id).unwrap().pixels,
        [vec![0; 4], vec![7; 8], vec![0; 12]].concat()
    );
}

#[test]
fn cursor_plane_does_not_modify_vram() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 2,
            height: 2,
            vram_addr: 0x20000000,
            refresh_rate: 1000,
        })
        .unwrap();
    cpu.enable_present(id, 0x20001000).unwrap();
    cpu.write_memory(0x20001020, &0xffffffffu32.to_le_bytes())
        .unwrap();
    cpu.write_memory(0x2000101c, &1u32.to_le_bytes()).unwrap();
    // Cursor updates scan out at the next flip, like frames.
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![0; 16]);
    flip(&mut cpu);
    assert_eq!(
        &cpu.capture_frame(id).unwrap().pixels[..4],
        &[255, 255, 255, 0]
    );
    assert_eq!(cpu.read_memory(0x20000000, 16).unwrap(), vec![0; 16]);
    cpu.write_memory(0x2000101c, &0u32.to_le_bytes()).unwrap();
    flip(&mut cpu);
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![0; 16]);
}

#[test]
fn guest_mode_set_changes_resolution() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 128,
            height: 96,
            vram_addr: 0x20000000,
            refresh_rate: 1000,
        })
        .unwrap();
    let present = 0x40000000u64;
    let gpu = 0x40001000u64;
    cpu.enable_present(id, present).unwrap();
    cpu.enable_gpu(id, gpu).unwrap();
    let read32 = |cpu: &kazupc::KazuPC, addr: u64| {
        u32::from_le_bytes(cpu.read_memory(addr, 4).unwrap().try_into().unwrap())
    };
    assert_eq!(read32(&cpu, present + 1568), 128);
    assert_eq!(read32(&cpu, present + 1572), 96);

    // Grow beyond the initial mode; VRAM capacity covers it.
    cpu.write_memory(present + 1568, &256u32.to_le_bytes())
        .unwrap();
    cpu.write_memory(present + 1572, &192u32.to_le_bytes())
        .unwrap();
    cpu.write_memory(present + 1576, &1u32.to_le_bytes())
        .unwrap();
    assert_eq!(read32(&cpu, present + 1568), 256);
    assert_eq!(read32(&cpu, gpu + 28), 256);
    assert_eq!(read32(&cpu, gpu + 32), 192);
    assert_eq!(read32(&cpu, gpu + 36), 1024);
    assert_eq!(cpu.get_display(id).unwrap().width, 256);
    let frame = cpu.capture_frame(id).unwrap();
    assert_eq!((frame.width, frame.height), (256, 192));
    assert_eq!(frame.pixels.len(), 256 * 192 * 4);
    assert!(frame.pixels.iter().all(|&b| b == 0));

    // Present copies at the new stride, visible after the flip.
    let last = 0x20000000 + (191 * 256 + 255) * 4;
    cpu.write_memory(last, &[9, 8, 7, 0]).unwrap();
    cpu.write_memory(present, &1u32.to_le_bytes()).unwrap();
    flip(&mut cpu);
    let frame = cpu.capture_frame(id).unwrap();
    assert_eq!(&frame.pixels[frame.pixels.len() - 4..], &[9, 8, 7, 0]);

    // Invalid modes are ignored.
    for (w, h) in [(32u32, 192u32), (256, 4096)] {
        cpu.write_memory(present + 1568, &w.to_le_bytes()).unwrap();
        cpu.write_memory(present + 1572, &h.to_le_bytes()).unwrap();
        cpu.write_memory(present + 1576, &1u32.to_le_bytes())
            .unwrap();
        assert_eq!(read32(&cpu, present + 1568), 256);
        assert_eq!(read32(&cpu, present + 1572), 192);
    }
}

#[test]
fn latest_present_before_vblank_wins() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 2,
            height: 2,
            vram_addr: 0x20000000,
            refresh_rate: 1000,
        })
        .unwrap();
    cpu.enable_present(id, 0x20001000).unwrap();
    let counter = |cpu: &kazupc::KazuPC| {
        u32::from_le_bytes(cpu.read_memory(0x20001000, 4).unwrap().try_into().unwrap())
    };
    cpu.write_memory(0x20000000, &[1; 16]).unwrap();
    cpu.write_memory(0x20001000, &1u32.to_le_bytes()).unwrap();
    cpu.write_memory(0x20000000, &[2; 16]).unwrap();
    cpu.write_memory(0x20001000, &1u32.to_le_bytes()).unwrap();
    // Counter counts flips, not presents.
    assert_eq!(counter(&cpu), 0);
    flip(&mut cpu);
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![2; 16]);
    assert_eq!(counter(&cpu), 1);
    // A vsync with nothing queued does not bump the counter.
    flip(&mut cpu);
    assert_eq!(counter(&cpu), 1);
}

#[test]
fn reset_clears_queued_flip() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 2,
            height: 2,
            vram_addr: 0x20000000,
            refresh_rate: 1000,
        })
        .unwrap();
    // Present far from VRAM: reset clears the full VRAM capacity.
    cpu.enable_present(id, 0x40000000).unwrap();
    cpu.write_memory(0x20000000, &[1; 16]).unwrap();
    cpu.write_memory(0x40000000, &1u32.to_le_bytes()).unwrap();
    cpu.reset();
    flip(&mut cpu);
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![0; 16]);
}
