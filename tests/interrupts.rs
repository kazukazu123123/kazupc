use kazupc::KazuPC;

#[test]
fn wfi_input_wakes() {
    let mut cpu = KazuPC::default();
    let mouse = cpu.add_mouse().unwrap();
    // enable MEIE, WFI, write marker to RAM, loop
    cpu.load_program(&[
        0x000012b7, 0x0012d293, 0x30429073, 0x10500073, 0x02a00313, 0x10602023, 0x0000006f,
    ])
    .unwrap();
    cpu.start();
    cpu.tick(100);
    assert!(cpu.is_waiting());
    cpu.tick(100);
    assert!(cpu.is_waiting());
    mouse.position(1, 2, 0);
    cpu.tick(100);
    cpu.tick(100);
    assert_eq!(cpu.read_memory(0x100, 4).unwrap(), 42u32.to_le_bytes());
}

#[test]
fn wfi_timer_wakes() {
    let mut cpu = KazuPC::default();
    let timer = cpu.add_timer().unwrap();
    // enable MTIE, WFI, write marker
    cpu.load_program(&[
        0x08000293, 0x30429073, 0x10500073, 0x02a00313, 0x10602023, 0x0000006f,
    ])
    .unwrap();
    cpu.start();
    cpu.tick(100);
    assert!(cpu.is_waiting());
    cpu.write_memory(timer + 8, &0u64.to_le_bytes()).unwrap();
    cpu.tick(100);
    cpu.tick(100);
    assert_eq!(cpu.read_memory(0x100, 4).unwrap(), 42u32.to_le_bytes());
}

#[test]
fn irq_ack() {
    let mut cpu = kazupc::KazuPC::default();
    let mouse = cpu.add_mouse().unwrap();
    let keyboard = cpu.add_keyboard().unwrap();
    let irq = cpu.add_interrupt_controller().unwrap();
    mouse.position(1, 2, 0);
    keyboard.key(4, true);
    assert_eq!(cpu.read_memory(irq, 4).unwrap(), 3u32.to_le_bytes());
    cpu.write_memory(irq + 4, &1u32.to_le_bytes()).unwrap();
    assert_eq!(cpu.read_memory(irq, 4).unwrap(), 2u32.to_le_bytes());
    cpu.write_memory(irq + 4, &2u32.to_le_bytes()).unwrap();
    assert_eq!(cpu.read_memory(irq, 4).unwrap(), 0u32.to_le_bytes());
}
