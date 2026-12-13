use kazupc::{CoreState, DeviceClass, DisplayConfig, KazuPC, KazuPCConfig, State};
use std::time::{Duration, Instant};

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
    assert_eq!(pc.tick(0), 0);
    assert_eq!(pc.state(), State::Stopped);
}

#[test]
fn secondary_hart_can_stop_machine_while_hart_zero_waits() {
    let mut pc = KazuPC::new(KazuPCConfig {
        cores: 2,
        ..Default::default()
    })
    .unwrap();
    let system = pc.add_system_controller().unwrap();
    pc.load_program(&[0x10500073]).unwrap(); // wfi
    pc.write_memory(0x100, &system.to_le_bytes()).unwrap();
    let program = [
        0x1000_3283u32, // ld t0, 0x100(zero)
        0x0020_0313,    // addi t1, zero, 2
        0x0062_a023,    // sw t1, 0(t0)
        0x1050_0073,    // wfi
    ];
    let code: Vec<_> = program.into_iter().flat_map(u32::to_le_bytes).collect();
    pc.write_memory(0x200, &code).unwrap();
    pc.start();
    pc.tick(1);
    assert!(pc.is_waiting());
    pc.start_core(1, 0x200).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while pc.core_state(1) != Some(CoreState::Waiting) {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(pc.read_memory(system, 4).unwrap(), 2u32.to_le_bytes());
    assert_eq!(pc.tick(1), 0);
    assert_eq!(pc.state(), State::Stopped);
    assert_eq!(pc.core_state(1), Some(CoreState::Parked));
    assert_eq!(pc.read_memory(system, 4).unwrap(), [0; 4]);
}

#[test]
fn suppress_held_input_masks_until_release_and_repress() {
    let mut pc = KazuPC::default();
    // System controller first: input added afterwards must still
    // be wired up for suppression.
    let system = pc.add_system_controller().unwrap();
    let keyboard_handle = pc.add_keyboard().unwrap();
    let mouse_handle = pc.add_mouse().unwrap();
    let irq = pc.add_interrupt_controller().unwrap();
    let keyboard = pc.device_base(DeviceClass::Keyboard).unwrap();
    let mouse = pc.device_base(DeviceClass::Mouse).unwrap();
    let word = |pc: &KazuPC, addr: u64| {
        u32::from_le_bytes(pc.read_memory(addr, 4).unwrap().try_into().unwrap())
    };

    // Enter (HID 40) and the left button held, as when picking a
    // Boot Menu entry.
    keyboard_handle.key(40, true);
    mouse_handle.button(0, true);
    assert_eq!(word(&pc, keyboard + 4), 1 << 8);
    assert_eq!(word(&pc, mouse + 8), 1);

    // Handoff suppression: both read as released immediately,
    // with no waiting for the physical release.
    pc.write_memory(system, &3u32.to_le_bytes()).unwrap();
    assert_eq!(word(&pc, keyboard + 4), 0);
    assert_eq!(word(&pc, mouse + 8), 0);

    // A different key pressed while Enter is still held (and
    // suppressed) is visible normally.
    keyboard_handle.key(4, true);
    assert_eq!(word(&pc, keyboard), 1 << 4);
    keyboard_handle.key(4, false);

    // Acknowledging the pending input IRQ, then physically
    // releasing the suppressed Enter/button, raises no new IRQ:
    // nothing guest-visible changed.
    pc.write_memory(irq + 4, &3u32.to_le_bytes()).unwrap();
    assert_eq!(word(&pc, irq), 0);
    keyboard_handle.key(40, false);
    mouse_handle.button(0, false);
    assert_eq!(word(&pc, irq), 0);
    assert_eq!(word(&pc, keyboard + 4), 0);
    assert_eq!(word(&pc, mouse + 8), 0);

    // Pressing again after the release is visible and interrupts.
    keyboard_handle.key(40, true);
    mouse_handle.button(0, true);
    assert_eq!(word(&pc, keyboard + 4), 1 << 8);
    assert_eq!(word(&pc, mouse + 8), 1);
    assert_eq!(word(&pc, irq), 3);

    // Unknown system commands still fault.
    assert!(pc.write_memory(system, &4u32.to_le_bytes()).is_err());
}
