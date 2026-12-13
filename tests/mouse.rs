use kazupc::KazuPC;

fn base(pc: &KazuPC) -> u64 {
    pc.device_base(kazupc::DeviceClass::Mouse).unwrap()
}

fn reg(pc: &KazuPC, o: u64) -> i32 {
    i32::from_le_bytes(pc.read_memory(base(pc) + o, 4).unwrap().try_into().unwrap())
}

#[test]
fn mouse_modes_and_reset() {
    let mut pc = KazuPC::default();
    let m = pc.add_mouse().unwrap();
    assert_eq!(reg(&pc, 20), 0);
    m.position(12, 34, 0);
    assert_eq!(reg(&pc, 0), 12);
    pc.write_memory(base(&pc) + 20, &1u32.to_le_bytes())
        .unwrap();
    m.motion(5, 6);
    assert_eq!(reg(&pc, 24), 0);
    m.set_captured(true);
    m.motion(5, -8);
    m.motion(7, 2);
    assert_eq!(reg(&pc, 24), 12);
    assert_eq!(reg(&pc, 28), -6);
    assert_eq!(reg(&pc, 32), 1);
    m.position(99, 99, 0);
    assert_eq!(reg(&pc, 0), 12);
    m.set_captured(false);
    assert_eq!(reg(&pc, 20), 1);
    assert_eq!(reg(&pc, 24), 0);
    assert!(
        pc.write_memory(base(&pc) + 20, &2u32.to_le_bytes())
            .is_err()
    );
    pc.reset();
    assert_eq!(reg(&pc, 20), 0);
    assert_eq!(reg(&pc, 32), 0);
}

#[test]
fn guest_reads_consume_relative_motion() {
    let mut pc = KazuPC::default();
    let m = pc.add_mouse().unwrap();
    // The discovered BAR is above 4 GiB. Load its full address from
    // guest RAM, then switch the device into relative mode.
    pc.write_memory(0x80, &base(&pc).to_le_bytes()).unwrap();
    pc.load_program(&[
        0x08003083, // ld x1, 0x80(zero)
        0x00100113, // addi x2, zero, 1
        0x0020aa23, // sw x2, 20(x1)
        0x0180a183, // lw x3, 24(x1)
        0x10302023, // sw x3, 0x100(zero)
        0x0180a183, // lw x3, 24(x1)
        0x10302223, // sw x3, 0x104(zero)
        0x0000006f, // j .
    ])
    .unwrap();
    pc.start();
    assert_eq!(pc.tick(3), 3);
    assert_eq!(reg(&pc, 20), 1);
    m.set_captured(true);
    m.motion(-19, 8);
    assert_eq!(reg(&pc, 24), -19);
    assert_eq!(pc.tick(4), 4);
    assert_eq!(pc.read_memory(0x100, 4).unwrap(), (-19i32).to_le_bytes());
    assert_eq!(pc.read_memory(0x104, 4).unwrap(), [0; 4]);
}

#[test]
fn shared_mouse_and_keyboard_survive_machine_rebuild() {
    // Config reload on reset rebuilds the machine around the same
    // host devices; they must reset and re-center like a warm reset.
    let mut pc = KazuPC::default();
    let mouse = pc.add_mouse().unwrap();
    let keyboard = pc.add_keyboard().unwrap();
    mouse.position(12, 34, 0);
    keyboard.key(4, true);

    let mut pc = KazuPC::new(kazupc::KazuPCConfig {
        cores: 2,
        ram_size: 0x20000,
        ..Default::default()
    })
    .unwrap();
    pc.add_display(kazupc::DisplayConfig {
        width: 640,
        height: 480,
        refresh_rate: 60,
    })
    .unwrap();
    pc.add_mouse_with(mouse.clone()).unwrap();
    pc.add_keyboard_with(keyboard.clone()).unwrap();
    assert_eq!(reg(&pc, 0), 320);
    assert_eq!(reg(&pc, 4), 240);
    let keys = pc
        .read_memory(pc.device_base(kazupc::DeviceClass::Keyboard).unwrap(), 4)
        .unwrap();
    assert_eq!(u32::from_le_bytes(keys.try_into().unwrap()), 0);
    mouse.position(1, 2, 0);
    assert_eq!(reg(&pc, 0), 1);
}
