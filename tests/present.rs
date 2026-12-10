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
