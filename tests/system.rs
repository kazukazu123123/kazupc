use kazupc::{DeviceClass, DisplayConfig, KazuPC, State};

#[test]
fn guest_reset_clears_devices_and_restarts() {
    let mut pc = KazuPC::default();
    let id = pc
        .add_display(DisplayConfig {
            width: 2,
            height: 2,
            refresh_rate: 60,
        })
        .unwrap();
    let vram = pc.get_display(id).unwrap().vram_addr;
    let present = pc.enable_present(id).unwrap();
    let gpu = pc.enable_gpu(id).unwrap();
    let system = pc.add_system_controller().unwrap();
    let key = pc.add_keyboard().unwrap();
    let timer = pc.add_timer().unwrap();
    let irq = pc.add_interrupt_controller().unwrap();
    let keyboard = pc.device_base(DeviceClass::Keyboard).unwrap();
    // jal x0, 0 (spin; the host drives the system controller)
    pc.load_program(&[0x0000006f]).unwrap();
    pc.write_memory(vram, &[255; 16]).unwrap();
    pc.write_memory(present, &1u32.to_le_bytes()).unwrap();
    pc.write_memory(gpu + 24, &1u32.to_le_bytes()).unwrap();
    key.key(59, true);
    pc.write_memory(timer + 8, &0u64.to_le_bytes()).unwrap();
    pc.start();
    pc.tick(4);
    assert_eq!(pc.state(), State::Running);
    // Guest reboot through the system controller.
    pc.write_memory(system, &1u32.to_le_bytes()).unwrap();
    pc.tick(4);
    assert_eq!(pc.state(), State::Running);
    assert_eq!(pc.capture_frame(id).unwrap().pixels, vec![0; 16]);
    assert_eq!(pc.read_memory(vram, 16).unwrap(), vec![0; 16]);
    assert_eq!(pc.read_memory(gpu + 24, 4).unwrap(), vec![0; 4]);
    assert_eq!(pc.read_memory(keyboard + 4, 4).unwrap(), vec![0; 4]);
    assert_eq!(pc.read_memory(irq, 4).unwrap(), vec![0; 4]);
    assert_eq!(pc.read_memory(timer + 8, 8).unwrap(), vec![255; 8]);
    pc.tick(4);
    assert_eq!(pc.state(), State::Running);
    pc.write_memory(system, &2u32.to_le_bytes()).unwrap();
    pc.tick(0);
    assert_eq!(pc.state(), State::Stopped);
}
