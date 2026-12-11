use kazupc::{KazuPC, KazuPCConfig, State};

fn brisk() -> KazuPC {
    KazuPC::new(KazuPCConfig::default()).unwrap()
}

#[test]
fn brisk_runs_and_stores() {
    let mut cpu = brisk();
    // addi x1, x0, 40; addi x1, x1, 2; sw x1, 0x100(x0); jal x0, 0
    cpu.load_program(&[0x02800093, 0x00208093, 0x10102023, 0x0000006f])
        .unwrap();
    cpu.start();
    cpu.tick(100);
    assert_eq!(cpu.state(), State::Running);
    assert_eq!(cpu.read_memory(0x100, 4).unwrap(), 42u32.to_le_bytes());
}

#[test]
fn brisk_wfi_input_wakes() {
    let mut cpu = brisk();
    let mouse = cpu.add_mouse(0x20000000).unwrap();
    // enable MEIE, WFI, write marker to RAM, loop
    cpu.load_program(&[
        0x000012b7, 0x0012d293, 0x30429073, 0x10500073, 0x02a00313, 0x10602023, 0x0000006f,
    ])
    .unwrap();
    cpu.start();
    cpu.tick(100);
    assert!(cpu.is_waiting());
    mouse.position(1, 2, 0);
    cpu.tick(100);
    cpu.tick(100);
    assert_eq!(cpu.read_memory(0x100, 4).unwrap(), 42u32.to_le_bytes());
}

#[test]
fn brisk_wfi_timer_wakes() {
    let mut cpu = brisk();
    cpu.add_timer(0x20000000).unwrap();
    // enable MTIE, WFI, write marker
    cpu.load_program(&[
        0x08000293, 0x30429073, 0x10500073, 0x02a00313, 0x10602023, 0x0000006f,
    ])
    .unwrap();
    cpu.start();
    cpu.tick(100);
    assert!(cpu.is_waiting());
    cpu.write_memory(0x20000008, &0u64.to_le_bytes()).unwrap();
    cpu.tick(100);
    cpu.tick(100);
    assert_eq!(cpu.read_memory(0x100, 4).unwrap(), 42u32.to_le_bytes());
}

#[test]
fn brisk_ecall_stops_machine() {
    let mut cpu = brisk();
    // ecall with no trap vector installed stops the machine.
    cpu.load_program(&[0x00000073, 0x0000006f]).unwrap();
    cpu.start();
    cpu.tick(100);
    assert_eq!(cpu.state(), State::Stopped);
}

#[test]
fn cpu_snapshot_reports_core() {
    let mut cpu = brisk();
    // addi x1, x0, 42; jal x0, 0
    cpu.load_program(&[0x02a00093, 0x0000006f]).unwrap();
    cpu.start();
    cpu.tick(10);
    let snap = cpu.cpu_snapshot();
    assert_eq!(snap.regs[1], 42);
    assert_eq!(snap.pc, 4);
    assert_eq!(snap.priv_mode, 3);
    assert!(!snap.waiting);
}

#[test]
fn crash_report_names_illegal_instruction() {
    let mut cpu = brisk();
    // addi x1, x0, 1; .word 0 (illegal)
    cpu.load_program(&[0x00100093, 0x00000000]).unwrap();
    cpu.start();
    cpu.tick(100);
    assert_eq!(cpu.state(), State::Stopped);
    let exit = cpu.last_exit().expect("crash exit recorded");
    let report = kazupc::format_crash_report(
        &exit,
        &cpu.cpu_snapshot(),
        cpu.total_steps(),
        Some([0, 0, 0, 0]),
    );
    assert!(report.contains("illegal instruction"), "{report}");
    assert!(report.contains("all-zero instruction"), "{report}");
    assert!(report.contains("mtvec is 0"), "{report}");
}

#[test]
fn vsync_irq_raises_on_refresh_grid() {
    let mut cpu = KazuPC::new(KazuPCConfig::default()).unwrap();
    let display = cpu
        .add_display(kazupc::DisplayConfig {
            width: 64,
            height: 64,
            vram_addr: 0x2_0000_0000,
            refresh_rate: 60,
        })
        .unwrap();
    cpu.enable_present(display, 0x3_0000_4000).unwrap();
    cpu.add_interrupt_controller(0x3_0000_3000).unwrap();
    cpu.load_program(&[0x10500073]).unwrap(); // wfi
    cpu.start();
    cpu.tick(10);
    let pending = cpu.read_memory(0x3_0000_3000, 4).unwrap();
    assert_eq!(u32::from_le_bytes(pending.try_into().unwrap()) & 8, 0);
    std::thread::sleep(std::time::Duration::from_millis(25));
    cpu.tick(10);
    let pending = cpu.read_memory(0x3_0000_3000, 4).unwrap();
    assert_ne!(u32::from_le_bytes(pending.try_into().unwrap()) & 8, 0);
}
