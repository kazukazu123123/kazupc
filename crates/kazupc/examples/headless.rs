//! Headless firmware boot on the brisk core.
//!
//! Builds the machine the same way `main.rs` does (128 MiB RAM, display
//! with present + GPU, mouse, keyboard, timer, interrupt and system
//! controllers, storage, metrics, NVRAM, firmware ROM at
//! 0x1_0000_0000), runs it at unlimited speed for a fixed wall-clock
//! window, and reports steps executed, guest execution MIPS (steps
//! divided by host time inside the CPU, excluding wfi/pacing waits),
//! machine state, and a framebuffer checksum of the observable
//! behavior.
//!
//! Usage: cargo run --release --example headless [seconds]

use kazupc::{DisplayConfig, KazuPC, KazuPCConfig, Metrics, Nvram, State};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn run(window: Duration) -> Result<(), String> {
    let metrics = Arc::new(Metrics::default());
    metrics.ram.store(128 * 1024 * 1024, Ordering::Relaxed);
    let mut pc = KazuPC::new(KazuPCConfig {
        cores: 1,
        ram_size: 128 * 1024 * 1024,
        ..Default::default()
    })?;
    let display = pc.add_display(DisplayConfig {
        width: 640,
        height: 480,
        vram_addr: 0x2_0000_0000,
        refresh_rate: 60,
    })?;
    pc.enable_present(display, 0x3_0000_4000)?;
    pc.enable_gpu(display, 0x3_0000_5000)?;
    pc.add_mouse(0x3_0000_0000)?;
    pc.add_keyboard(0x3_0000_1000)?;
    pc.add_timer(0x3_0000_2000)?;
    pc.add_interrupt_controller(0x3_0000_3000)?;
    pc.add_system_controller(0x3_0000_8000)?;
    pc.enable_storage(0x3_0000_a000)?;
    pc.add_device("metrics", 0x3_0000_6000, 16, metrics)?;
    let nvram_path = std::env::temp_dir().join("kazupc-headless.nvram");
    let _ = std::fs::remove_file(&nvram_path);
    pc.add_device(
        "nvram",
        0x3_0000_7000,
        kazupc::NVRAM_SIZE as u64,
        Arc::new(Nvram::open(&nvram_path).map_err(|e| e.to_string())?),
    )?;
    pc.install_firmware(
        0x1_0000_0000,
        include_bytes!(concat!(env!("OUT_DIR"), "/kccioi.rom")),
    )?;

    pc.start();
    let begin = Instant::now();
    let mut exec = Duration::ZERO;
    let mut next_sample = Duration::from_secs(1);
    while begin.elapsed() < window && pc.state() == State::Running {
        if pc.is_waiting() {
            pc.wait_for_work(Duration::from_millis(16));
        }
        pc.tick(100_000);
        exec += pc.take_exec_time();
        if begin.elapsed() >= next_sample {
            println!(
                "  t={:.1}s steps={} waiting={}",
                begin.elapsed().as_secs_f64(),
                pc.total_steps(),
                pc.is_waiting()
            );
            next_sample += Duration::from_secs(1);
        }
    }
    let steps = pc.total_steps();
    let frame = pc.capture_frame(display)?;
    let nonzero = frame.pixels.iter().filter(|&&b| b != 0).count();
    // FNV-1a over the framebuffer: a cheap observable-state fingerprint.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in &frame.pixels {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    println!(
        "firmware: state={:?} steps={steps} exec={:.3}s mips={:.2} \
         frame_nonzero_bytes={nonzero} frame_hash={hash:#018x} waiting={}",
        pc.state(),
        exec.as_secs_f64(),
        steps as f64 / exec.as_secs_f64() / 1e6,
        pc.is_waiting(),
    );
    Ok(())
}

/// Pure compute loop through the full machine (no firmware): the
/// CPU-bound MIPS figure, unlike the firmware boot above which is
/// paced by wfi/timer waits.
fn compute(window: Duration) -> Result<(), String> {
    let mut pc = KazuPC::new(KazuPCConfig {
        cores: 1,
        ram_size: 128 * 1024 * 1024,
        ..Default::default()
    })?;
    // addi x1, x1, 1; jal x0, -4
    pc.load_program(&[0x00108093, 0xffdff06f])
        .map_err(|e| format!("{e:?}"))?;
    pc.start();
    let begin = Instant::now();
    let mut exec = Duration::ZERO;
    while begin.elapsed() < window && pc.state() == State::Running {
        pc.tick(1_000_000);
        exec += pc.take_exec_time();
    }
    let steps = pc.total_steps();
    println!(
        "compute: state={:?} steps={steps} exec={:.3}s mips={:.2}",
        pc.state(),
        exec.as_secs_f64(),
        steps as f64 / exec.as_secs_f64() / 1e6,
    );
    Ok(())
}

fn main() -> Result<(), String> {
    let seconds: f64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(5.0);
    let window = Duration::from_secs_f64(seconds);
    run(window)?;
    compute(window)?;
    Ok(())
}
