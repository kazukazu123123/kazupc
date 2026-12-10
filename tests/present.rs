#[test]
fn present_is_atomic() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 2,
            height: 2,
            vram_addr: 0x20000000,
            refresh_rate: 60,
        })
        .unwrap();
    cpu.enable_present(id, 0x20001000).unwrap();
    cpu.write_memory(0x20000000, &[1; 16]).unwrap();
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![0; 16]);
    cpu.write_memory(0x20001000, &1u32.to_le_bytes()).unwrap();
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![1; 16]);
    cpu.write_memory(0x20000000, &[2; 16]).unwrap();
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
            refresh_rate: 60,
        })
        .unwrap();
    cpu.enable_present(id, 0x20001000).unwrap();
    cpu.write_memory(0x20000000, &[7; 24]).unwrap();
    for (i, v) in [1u32, 0, 9, 1].into_iter().enumerate() {
        cpu.write_memory(0x20001004 + i as u64 * 4, &v.to_le_bytes())
            .unwrap();
    }
    cpu.write_memory(0x20001000, &2u32.to_le_bytes()).unwrap();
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
            refresh_rate: 60,
        })
        .unwrap();
    cpu.enable_present(id, 0x20001000).unwrap();
    cpu.write_memory(0x20001020, &0xffffffffu32.to_le_bytes())
        .unwrap();
    cpu.write_memory(0x2000101c, &1u32.to_le_bytes()).unwrap();
    assert_eq!(
        &cpu.capture_frame(id).unwrap().pixels[..4],
        &[255, 255, 255, 0]
    );
    assert_eq!(cpu.read_memory(0x20000000, 16).unwrap(), vec![0; 16]);
    cpu.write_memory(0x2000101c, &0u32.to_le_bytes()).unwrap();
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![0; 16]);
}
