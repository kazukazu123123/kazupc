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

use kazupc::{LimiterDecision, SpeedLimiter};
use std::time::Duration as StdDuration;

#[test]
fn speed_limiter_is_deterministic_and_caps_burst() {
    let mut limiter = SpeedLimiter::new();
    // 10 MIPS: 10 ms burst capacity is 100k, batch capped at 10k.
    // No tokens at t=0, so the first decision waits for 256.
    assert!(matches!(
        limiter.acquire(0, 10_000_000, 10_000, false),
        LimiterDecision::Wait(_)
    ));
    // After 1 ms, 10k tokens have accumulated.
    assert_eq!(
        limiter.acquire(1_000_000, 10_000_000, 10_000, false),
        LimiterDecision::Run(10_000)
    );
    limiter.settle(10_000);
    // Idle for a whole second: still only the 10 ms burst.
    assert_eq!(
        limiter.acquire(1_001_000_000, 10_000_000, 10_000, false),
        LimiterDecision::Run(10_000)
    );
    limiter.settle(10_000);
    // The 10 ms burst at 10 MIPS is 100k instructions, so nine
    // more 10k batches run immediately before the bucket is empty.
    for _ in 0..9 {
        assert_eq!(
            limiter.acquire(1_001_000_000, 10_000_000, 10_000, false),
            LimiterDecision::Run(10_000)
        );
        limiter.settle(10_000);
    }
    assert!(matches!(
        limiter.acquire(1_001_000_000, 10_000_000, 10_000, false),
        LimiterDecision::Wait(_)
    ));
    // Runtime change to a lower rate drops the old burst.
    assert!(matches!(
        limiter.acquire(1_001_000_000, 1_000_000, 10_000, false),
        LimiterDecision::Wait(_)
    ));
    // Unlimited never waits.
    assert_eq!(
        limiter.acquire(1_001_000_000, 0, 10_000, false),
        LimiterDecision::Run(10_000)
    );
    // Interrupt batches run immediately and are charged as debt:
    // the following non-interrupt batch must wait longer.
    let mut limiter = SpeedLimiter::new();
    assert_eq!(
        limiter.acquire(0, 1_000_000, 10_000, true),
        LimiterDecision::Run(16)
    );
    limiter.settle(16);
    match limiter.acquire(0, 1_000_000, 10_000, false) {
        LimiterDecision::Wait(wait) => assert!(wait > StdDuration::from_micros(256)),
        other => panic!("expected wait, got {other:?}"),
    }
    // Unused reservation is refunded.
    let mut limiter = SpeedLimiter::new();
    assert!(matches!(
        limiter.acquire(0, 10_000_000, 10_000, false),
        LimiterDecision::Wait(_)
    ));
    assert_eq!(
        limiter.acquire(1_000_000, 10_000_000, 10_000, false),
        LimiterDecision::Run(10_000)
    );
    limiter.settle(0);
    assert_eq!(
        limiter.acquire(1_000_000, 10_000_000, 10_000, false),
        LimiterDecision::Run(10_000)
    );
}

fn loop_pc(cores: u32, speed: u64) -> KazuPC {
    let mut pc = KazuPC::new(KazuPCConfig {
        cores,
        ram_size: 1 << 20,
        speed,
        ..Default::default()
    })
    .unwrap();
    // addi x1,x1,1; jal zero,-4
    pc.load_program(&[0x00108093, 0xffdff06f]).unwrap();
    let bytes: Vec<u8> = [0x00108093u32, 0xffdff06f]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    pc.write_memory(0x200, &bytes).unwrap();
    pc.start();
    for id in 1..cores {
        pc.start_core(id, 0x200).unwrap();
    }
    pc
}

#[test]
fn speed_limit_applies_per_hart() {
    // 2 MIPS per hart on 4 harts for ~0.6 s: each hart should be
    // near 1.2M instructions, well under the unlimited rate, and
    // the total near four times the per-hart count. Bounds are
    // loose for loaded hosts; the limiter logic itself is
    // covered deterministically above.
    let mut pc = loop_pc(4, 2_000_000);
    let deadline = Instant::now() + Duration::from_millis(600);
    while Instant::now() < deadline {
        pc.tick(10_000);
    }
    let metrics = pc.machine_metrics();
    assert_eq!(metrics.harts.len(), 4);
    for hart in &metrics.harts {
        assert_eq!(hart.limit_ips, 2_000_000);
        assert!(
            hart.instructions > 400_000,
            "hart {} made too little progress: {}",
            hart.hart_id,
            hart.instructions
        );
        assert!(
            hart.instructions < 2_400_000,
            "hart {} exceeded its limit: {}",
            hart.hart_id,
            hart.instructions
        );
        assert!(hart.throttle_percent > 0.0);
        assert!(hart.busy_percent > 50.0);
    }
    assert!(metrics.total_ips > 0.0);
    pc.stop();
    assert_eq!(
        metrics.running_harts + metrics.waiting_harts + metrics.stopped_harts,
        4
    );
}

#[test]
fn runtime_speed_change_and_unlimited() {
    let mut pc = loop_pc(2, 1_000_000);
    let deadline = Instant::now() + Duration::from_millis(300);
    while Instant::now() < deadline {
        pc.tick(10_000);
    }
    let limited = pc.hart_metrics(1).unwrap().instructions;
    assert!(limited < 900_000, "secondary not limited: {limited}");
    pc.set_speed(0);
    assert_eq!(pc.speed(), 0);
    let before = pc.hart_metrics(1).unwrap().instructions;
    std::thread::sleep(Duration::from_millis(200));
    let after = pc.hart_metrics(1).unwrap().instructions;
    assert!(
        after - before > 1_000_000,
        "unlimited secondary too slow: {}",
        after - before
    );
    pc.stop();
}

#[test]
fn metrics_cover_64_harts_and_reset_clears_counters() {
    let mut pc = loop_pc(64, 0);
    std::thread::sleep(Duration::from_millis(100));
    pc.tick(10_000);
    let metrics = pc.machine_metrics();
    assert_eq!(metrics.harts.len(), 64);
    assert_eq!(
        metrics.running_harts + metrics.waiting_harts + metrics.stopped_harts,
        64
    );
    pc.reset();
    let metrics = pc.machine_metrics();
    assert!(metrics.harts.iter().all(|h| h.instructions == 0));
    assert_eq!(pc.core_state(63), Some(CoreState::Parked));
}

#[test]
fn pause_resume_and_park_secondary() {
    let mut pc = loop_pc(2, 0);
    std::thread::sleep(Duration::from_millis(50));
    pc.pause();
    let frozen = pc.hart_metrics(1).unwrap().instructions;
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(pc.hart_metrics(1).unwrap().instructions, frozen);
    assert_eq!(pc.core_state(1), Some(CoreState::Paused));
    pc.resume();
    std::thread::sleep(Duration::from_millis(50));
    assert!(pc.hart_metrics(1).unwrap().instructions > frozen);
    pc.park_core(1).unwrap();
    assert_eq!(pc.core_state(1), Some(CoreState::Parked));
    let parked = pc.hart_metrics(1).unwrap().instructions;
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(pc.hart_metrics(1).unwrap().instructions, parked);
    // Restart after park works.
    pc.start_core(1, 0x200).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert!(pc.hart_metrics(1).unwrap().instructions > parked);
    pc.stop();
}

#[test]
fn amoadd_no_lost_updates_across_harts() {
    let mut pc = KazuPC::new(KazuPCConfig {
        cores: 4,
        ..Default::default()
    })
    .unwrap();
    // lui x2,1 ; addi x3,x0,1 ; addi x4,x0,2000 ;
    // loop: amoadd.w x0,x3,(x2) ; addi x4,x4,-1 ; bnez x4,loop ; wfi
    let code = [
        0x0000_1137u32,
        0x0010_0193,
        0x7d0_00213,
        0x0031_202f,
        0xfff2_0213,
        0xfe02_1ce3,
        0x1050_0073,
    ];
    pc.load_program(&code).unwrap();
    pc.start();
    for id in 1..4 {
        pc.start_core(id, 0).unwrap();
    }
    // Drive hart 0 while secondaries run on their own threads.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pc.tick(4096);
        let secondaries_done = (1..4).all(|id| pc.core_state(id) == Some(CoreState::Waiting));
        if secondaries_done && pc.core_state(0) == Some(CoreState::Waiting) {
            break;
        }
        assert!(Instant::now() < deadline, "harts did not finish");
        std::thread::yield_now();
    }
    let value = pc.read_memory(0x1000, 4).unwrap();
    assert_eq!(u32::from_le_bytes(value.try_into().unwrap()), 8000);
}
