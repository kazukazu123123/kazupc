use kazupc::{DisplayConfig, KazuPC, State};

#[test]
fn guest_reset_clears_devices_and_restarts() {
    let mut pc = KazuPC::default();
    let id = pc
        .add_display(DisplayConfig {
            width: 2,
            height: 2,
            vram_addr: 0x20000,
            refresh_rate: 60,
        })
        .unwrap();
    pc.enable_present(id, 0x21000).unwrap();
    pc.enable_gpu(id, 0x22000).unwrap();
    pc.add_system_controller(0x23000).unwrap();
    let key = pc.add_keyboard(0x24000).unwrap();
    pc.add_timer(0x25000).unwrap();
    pc.add_interrupt_controller(0x26000).unwrap();
    pc.load_program(&[0x000230b7, 0x00100113, 0x0020a023, 0x0000006f])
        .unwrap();
    pc.write_memory(0x20000, &[255; 16]).unwrap();
    pc.write_memory(0x21000, &1u32.to_le_bytes()).unwrap();
    pc.write_memory(0x22018, &1u32.to_le_bytes()).unwrap();
    key.key(59, true);
    pc.write_memory(0x25008, &0u64.to_le_bytes()).unwrap();
    pc.start();
    pc.tick(4);
    assert_eq!(pc.state(), State::Running);
    assert_eq!(pc.capture_frame(id).unwrap().pixels, vec![0; 16]);
    assert_eq!(pc.read_memory(0x20000, 16).unwrap(), vec![0; 16]);
    assert_eq!(pc.read_memory(0x22018, 4).unwrap(), vec![0; 4]);
    assert_eq!(pc.read_memory(0x24004, 4).unwrap(), vec![0; 4]);
    assert_eq!(pc.read_memory(0x26000, 4).unwrap(), vec![0; 4]);
    assert_eq!(pc.read_memory(0x25008, 8).unwrap(), vec![255; 8]);
    assert_eq!(pc.read_memory(0, 4).unwrap(), 0x000230b7u32.to_le_bytes());
    pc.tick(4);
    assert_eq!(pc.state(), State::Running);
    pc.write_memory(0x23000, &2u32.to_le_bytes()).unwrap();
    pc.tick(0);
    assert_eq!(pc.state(), State::Stopped);
}
