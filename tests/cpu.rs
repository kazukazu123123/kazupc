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
    let mouse = cpu.add_mouse().unwrap();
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
            refresh_rate: 60,
        })
        .unwrap();
    cpu.enable_present(display).unwrap();
    let irq = cpu.add_interrupt_controller().unwrap();
    cpu.load_program(&[0x10500073]).unwrap(); // wfi
    cpu.start();
    cpu.tick(10);
    let pending = cpu.read_memory(irq, 4).unwrap();
    assert_eq!(u32::from_le_bytes(pending.try_into().unwrap()) & 8, 0);
    std::thread::sleep(std::time::Duration::from_millis(25));
    cpu.tick(10);
    let pending = cpu.read_memory(irq, 4).unwrap();
    assert_ne!(u32::from_le_bytes(pending.try_into().unwrap()) & 8, 0);
}

#[test]
fn guest_ram_loads_and_stores_keep_their_widths_and_byte_order() {
    let mut cpu = brisk();
    let data = 0xefcd_ab89_6745_2301u64.to_le_bytes();
    cpu.write_memory(0x100, &data).unwrap();
    cpu.load_program(&[
        0x1000_0093, // addi x1, x0, 0x100
        0x0000_c103, // lbu x2, 0(x1)
        0x0000_d183, // lhu x3, 0(x1)
        0x0000_e203, // lwu x4, 0(x1)
        0x0000_b283, // ld x5, 0(x1)
        0x0050_b423, // sd x5, 8(x1)
        0x0030_9823, // sh x3, 16(x1)
        0x0020_8923, // sb x2, 18(x1)
        0x0010_b303, // ld x6, 1(x1), decomposed into bytes
        0x0000_006f, // jal x0, 0
    ])
    .unwrap();
    cpu.start();
    cpu.tick(20);
    assert_eq!(cpu.state(), State::Running);
    let regs = cpu.cpu_snapshot().regs;
    assert_eq!(
        &regs[2..6],
        &[0x01, 0x2301, 0x6745_2301, u64::from_le_bytes(data)]
    );
    assert_eq!(regs[6], 0x01ef_cdab_8967_4523);
    assert_eq!(cpu.read_memory(0x108, 8).unwrap(), data);
    assert_eq!(cpu.read_memory(0x110, 4).unwrap(), [0x01, 0x23, 0x01, 0]);
}

#[test]
fn doubleword_load_past_ram_end_faults() {
    let mut cpu = KazuPC::new(KazuPCConfig {
        ram_size: 0x1004,
        ..Default::default()
    })
    .unwrap();
    cpu.load_program(&[
        0x0000_10b7, // lui x1, 1, RAM has four bytes at this address
        0x0000_b103, // ld x2, 0(x1)
    ])
    .unwrap();
    cpu.start();
    cpu.tick(2);
    assert_eq!(cpu.state(), State::Stopped);
    let snap = cpu.cpu_snapshot();
    assert_eq!(snap.mcause, 5);
    assert_eq!(snap.mtval, 0x1000);
}

#[test]
fn sv39_walk_sets_accessed_on_fetch_and_dirty_on_store() {
    const ROOT: u64 = 0x1000;
    const LEAF: u64 = 0x10f; // Identity-mapped 1 GiB leaf with V/R/W/X and an RSW bit.
    const ACCESSED: u64 = 1 << 6;
    const DIRTY: u64 = 1 << 7;

    let mut cpu = brisk();
    let mut code = vec![
        0xfff0_0293, // addi x5, x0, -1
        0x3b02_9073, // csrw pmpaddr0, x5
        0x01f0_0293, // addi x5, x0, 31
        0x3a02_9073, // csrw pmpcfg0, x5 (NAPOT RWX)
        0x0080_0293, // addi x5, x0, 8
        0x03c2_9293, // slli x5, x5, 60
        0x0012_e293, // ori x5, x5, 1 (Sv39 root PPN)
        0x1802_9073, // csrw satp, x5
        0x0800_0293, // addi x5, x0, 0x80
        0x3412_9073, // csrw mepc, x5
        0x0010_0293, // addi x5, x0, 1
        0x00b2_9293, // slli x5, x5, 11 (MPP = S)
        0x3002_9073, // csrw mstatus, x5
        0x3020_0073, // mret
    ];
    let boot_steps = code.len();
    code.resize(0x80 / 4, 0x0000_0013);
    code.extend([
        0x02a0_0313, // addi x6, x0, 42
        0x1060_2023, // sw x6, 0x100(x0)
        0x1050_0073, // wfi
    ]);

    cpu.write_memory(ROOT, &LEAF.to_le_bytes()).unwrap();
    cpu.load_program(&code).unwrap();
    cpu.start();
    cpu.tick(boot_steps + 1);
    assert_eq!(cpu.cpu_snapshot().priv_mode, 1);
    assert_eq!(
        cpu.read_memory(ROOT, 8).unwrap(),
        (LEAF | ACCESSED).to_le_bytes()
    );
    cpu.tick(1);
    assert_eq!(cpu.read_memory(0x100, 4).unwrap(), 42u32.to_le_bytes());
    assert_eq!(
        cpu.read_memory(ROOT, 8).unwrap(),
        (LEAF | ACCESSED | DIRTY).to_le_bytes()
    );
}
