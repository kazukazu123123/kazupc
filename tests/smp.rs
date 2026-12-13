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
    // 10 MIPS: 25 ms burst capacity is 250k, batch capped at 10k.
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
    // Idle for a whole second: still only the 25 ms burst.
    assert_eq!(
        limiter.acquire(1_001_000_000, 10_000_000, 10_000, false),
        LimiterDecision::Run(10_000)
    );
    limiter.settle(10_000);
    // The 25 ms burst at 10 MIPS is 250k instructions, so 24
    // more 10k batches run immediately before the bucket is empty.
    // The capacity exceeds the default Windows sleep granularity
    // (about 15.6 ms); a smaller bucket discards tokens earned
    // during a throttle-wait overshoot and the hart then runs
    // permanently below its limit.
    for _ in 0..24 {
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
    // A still-pending interrupt cannot keep borrowing: while in
    // debt it waits, and only runs again once the debt is repaid
    // (16 instructions at 1 MIPS take 16 us to earn back).
    assert!(matches!(
        limiter.acquire(0, 1_000_000, 10_000, true),
        LimiterDecision::Wait(_)
    ));
    assert_eq!(
        limiter.acquire(16_000, 1_000_000, 10_000, true),
        LimiterDecision::Run(16)
    );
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
        // Usage excludes the speed-limit wait: a hart spinning
        // at 2 MIPS is runnable (busy) almost all the time but
        // actually executing only a small share of it.
        assert!(
            hart.usage_percent < hart.busy_percent,
            "hart {} usage {} not below busy {}",
            hart.hart_id,
            hart.usage_percent,
            hart.busy_percent
        );
        assert!(hart.usage_percent < 50.0);
        assert!(
            hart.usage_percent + hart.throttle_percent + hart.wfi_percent <= 101.0,
            "hart {} shares exceed wall time",
            hart.hart_id
        );
    }
    assert!(metrics.total_ips > 0.0);
    assert!(metrics.average_usage_percent < metrics.max_busy_percent);
    pc.stop();
    assert_eq!(
        metrics.running_harts + metrics.waiting_harts + metrics.stopped_harts,
        4
    );
}

#[test]
fn back_to_back_metrics_do_not_spike_total_ips() {
    // Regression: two consumers sampling back to back (the
    // headless usage sample and status sample colliding) divided
    // a burst-sized delta by a near-zero interval and reported
    // 22.6 MIPS total on one hart limited to 1 MIPS/hart.
    let mut pc = loop_pc(1, 1_000_000);
    let deadline = Instant::now() + Duration::from_millis(600);
    while Instant::now() < deadline {
        pc.tick(10_000);
    }
    let first = pc.machine_metrics();
    assert_eq!(first.harts.len(), 1);
    assert!(
        first.total_ips > 500_000.0 && first.total_ips < 1_500_000.0,
        "total IPS off the 1 MIPS limit: {}",
        first.total_ips
    );
    // More execution, then an immediate second sample: rates
    // must be the cached ones, not a short-window spike, while
    // the cumulative counter still advances.
    pc.tick(10_000);
    let second = pc.machine_metrics();
    assert_eq!(second.total_ips, first.total_ips);
    assert_eq!(second.harts[0].ips, first.harts[0].ips);
    assert!(second.harts[0].instructions >= first.harts[0].instructions);
    pc.stop();
}

#[test]
fn busy_stays_high_at_very_low_limit_with_pending_vsync() {
    // Regression: at 0.1 MIPS with a display attached, the
    // unacknowledged vsync pending bit made the throttle wait
    // return immediately, so the worker spun unclassified and
    // busy read ~4% for a continuously runnable guest.
    let mut pc = KazuPC::new(KazuPCConfig {
        cores: 1,
        ram_size: 1 << 20,
        speed: 100_000,
        ..Default::default()
    })
    .unwrap();
    pc.add_display(kazupc::DisplayConfig {
        width: 64,
        height: 64,
        refresh_rate: 60,
    })
    .unwrap();
    // addi x1,x1,1; jal zero,-4 (spin, never WFI, never acks IRQ)
    pc.load_program(&[0x00108093, 0xffdff06f]).unwrap();
    pc.start();
    let deadline = Instant::now() + Duration::from_millis(600);
    while Instant::now() < deadline {
        pc.tick(10_000);
    }
    let metrics = pc.machine_metrics();
    let hart = &metrics.harts[0];
    assert!(
        hart.instructions > 30_000 && hart.instructions < 120_000,
        "0.1 MIPS limit not held: {} instructions",
        hart.instructions
    );
    assert!(
        hart.busy_percent > 50.0,
        "busy too low at 0.1 MIPS: {} (throttle {}, wfi {})",
        hart.busy_percent,
        hart.throttle_percent,
        hart.wfi_percent
    );
    assert_eq!(metrics.max_busy_percent, hart.busy_percent);
    pc.stop();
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

#[test]
fn fence_i_during_another_harts_slice_is_seen_on_its_next_slice() {
    use kazupc::{MemAttrs, MemOps, MemResult};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    // Hart 0 stops in a device read after executing the old instruction.
    // Hart 1 replaces it, issues FENCE.I and releases that read. No
    // host-side write_memory call can invalidate the cached block for us.
    #[derive(Debug, Default)]
    struct Rendezvous {
        entered: AtomicBool,
        released: AtomicBool,
    }

    impl MemOps for Rendezvous {
        fn read(&self, offset: u64, dst: &mut [u8], _: MemAttrs) -> MemResult {
            dst.fill(0);
            if offset == 0 {
                self.entered.store(true, Ordering::Release);
                let limit = Instant::now() + Duration::from_secs(5);
                while !self.released.load(Ordering::Acquire) {
                    assert!(Instant::now() < limit, "secondary did not finish");
                    std::thread::yield_now();
                }
            } else {
                dst[0] = u8::from(self.entered.load(Ordering::Acquire));
            }
            Ok(())
        }

        fn write(&self, _: u64, _: &[u8], _: MemAttrs) -> MemResult {
            self.released.store(true, Ordering::Release);
            Ok(())
        }
    }

    let mut pc = KazuPC::new(KazuPCConfig {
        cores: 2,
        ..Default::default()
    })
    .unwrap();
    let (_, base) = pc
        .add_device("rendezvous", 8, Arc::new(Rendezvous::default()))
        .unwrap();
    // addi x3,zero,1; ld x1,256(zero); lw zero,0(x1); jal zero,-12
    pc.load_program(&[0x00100193, 0x10003083, 0x0000a003, 0xff5ff06f])
        .unwrap();
    pc.write_memory(256, &base.to_le_bytes()).unwrap();
    pc.write_memory(264, &0x00200193u32.to_le_bytes()).unwrap();
    let worker = [
        0x10003083u32, // ld x1,256(zero)
        0x0040a103,    // lw x2,4(x1)
        0xfe010ee3,    // beqz x2,-4
        0x10802103,    // lw x2,264(zero)
        0x00202023,    // sw x2,0(zero)
        0x0000100f,    // fence.i
        0x0000a023,    // sw zero,0(x1)
        0x10500073,    // wfi
    ];
    let bytes: Vec<_> = worker.iter().flat_map(|x| x.to_le_bytes()).collect();
    pc.write_memory(512, &bytes).unwrap();
    pc.start();
    pc.start_core(1, 512).unwrap();
    assert_eq!(pc.tick(4), 4);
    assert_eq!(pc.cpu_snapshot().regs[3], 1);
    assert_eq!(pc.tick(1), 1);
    assert_eq!(pc.cpu_snapshot().regs[3], 2);
}
