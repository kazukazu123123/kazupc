use kazupc::{CoreState, KazuPC, KazuPCConfig};
use std::time::{Duration, Instant};

#[test]
fn secondary_harts_share_memory() {
    let mut pc = KazuPC::new(KazuPCConfig {
        cores: 4,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(pc.core_count(), 4);
    // csrr a0,mhartid; sw a0,0x100(zero); wfi
    let code = [0xf1402573u32, 0x10a02023, 0x10500073];
    let bytes: Vec<u8> = code.iter().flat_map(|v| v.to_le_bytes()).collect();
    pc.write_memory(0x200, &bytes).unwrap();
    pc.start();
    assert_eq!(pc.core_state(2), Some(CoreState::Parked));
    pc.start_core(2, 0x200).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while pc.core_state(2) != Some(CoreState::Waiting) {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    let value = pc.read_memory(0x100, 4).unwrap();
    assert_eq!(u32::from_le_bytes(value.try_into().unwrap()), 2);
    pc.reset();
    assert_eq!(pc.core_state(2), Some(CoreState::Parked));
}

#[test]
fn repeated_ram_loads_observe_secondary_hart_and_host_writes() {
    let mut pc = KazuPC::new(KazuPCConfig {
        cores: 2,
        ..Default::default()
    })
    .unwrap();
    // ld x1,0x100(zero); jal zero,-4
    pc.load_program(&[0x10003083, 0xffdff06f]).unwrap();
    pc.write_memory(0x100, &7u64.to_le_bytes()).unwrap();
    // addi x2,zero,42; sd x2,0x100(zero); wfi
    let secondary = [0x02a00113u32, 0x10203023, 0x10500073];
    let bytes: Vec<u8> = secondary
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect();
    pc.write_memory(0x200, &bytes).unwrap();

    pc.start();
    pc.tick(4);
    assert_eq!(pc.cpu_snapshot().regs[1], 7);

    pc.start_core(1, 0x200).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while pc.core_state(1) != Some(CoreState::Waiting) {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    pc.tick(2);
    assert_eq!(pc.cpu_snapshot().regs[1], 42);

    pc.write_memory(0x100, &0x1234_5678_9abc_def0u64.to_le_bytes())
        .unwrap();
    pc.tick(2);
    assert_eq!(pc.cpu_snapshot().regs[1], 0x1234_5678_9abc_def0);
}
