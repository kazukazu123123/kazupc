use kazupc::{DisplayConfig, KazuPC, KazuPCConfig, Metrics, State};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

const WIDTH: i32 = 640;
const HEIGHT: i32 = 480;

fn address(vram: u64, x: i32, y: i32) -> u64 {
    vram + ((y * WIDTH + x) * 4) as u64
}

fn pixel(pc: &KazuPC, vram: u64, x: i32, y: i32) -> [u8; 3] {
    pc.read_memory(address(vram, x, y), 4).unwrap()[..3]
        .try_into()
        .unwrap()
}

fn run_until(pc: &mut KazuPC, description: &str, done: impl Fn(&KazuPC) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline && pc.state() == State::Running {
        if done(pc) {
            return;
        }
        if pc.is_waiting() {
            pc.wait_for_work(Duration::from_millis(2));
        }
        pc.tick(10_000);
    }
    panic!(
        "Firmware did not reach {description}; last exit: {:?}",
        pc.last_exit()
    );
}

#[test]
fn setup_test_bench_runs_each_workload_and_returns_to_setup() {
    let ram_size = 2 * 1024 * 1024;
    let mut pc = KazuPC::new(KazuPCConfig {
        ram_size,
        ..Default::default()
    })
    .unwrap();
    let display = pc
        .add_display(DisplayConfig {
            width: WIDTH as u32,
            height: HEIGHT as u32,
            refresh_rate: 60,
        })
        .unwrap();
    let vram = pc.get_display(display).unwrap().vram_addr;
    pc.enable_present(display).unwrap();
    pc.enable_gpu(display).unwrap();
    let mouse = pc.add_mouse().unwrap();
    let keyboard = pc.add_keyboard().unwrap();
    pc.add_timer().unwrap();
    pc.add_interrupt_controller().unwrap();
    pc.add_system_controller().unwrap();
    let metrics = Arc::new(Metrics::default());
    metrics.ram.store(ram_size, Ordering::Relaxed);
    pc.add_device("metrics", 16, metrics).unwrap();
    pc.install_firmware(
        0x1_0000_0000,
        include_bytes!(concat!(env!("OUT_DIR"), "/kccioi.rom")),
    )
    .unwrap();

    let button_y = HEIGHT - 28 - 38 - 36;
    let panel = [0xd0, 0xd5, 0xd5];
    keyboard.key(59, true); // F2
    pc.start();
    run_until(&mut pc, "the Test bench button", |pc| {
        pixel(pc, vram, 9, button_y + 1) == panel
    });
    keyboard.key(59, false);

    let steps_before = pc.total_steps();
    mouse.position(20, button_y + 13, 0);
    mouse.button(0, true);
    run_until(&mut pc, "benchmark results", |pc| {
        // Back is only rendered once all three measurements finish.
        pixel(pc, vram, 21, 193) == [0x45; 3]
    });
    assert!(pc.total_steps() - steps_before >= 3 * 4096 * 4);
    mouse.button(0, false);

    for y in [84, 116, 148] {
        let text_x = WIDTH / 3;
        assert!(
            (y + 7..y + 24).any(|line| {
                pc.read_memory(address(vram, text_x, line), 144 * 4)
                    .unwrap()
                    .chunks_exact(4)
                    .any(|rgba| rgba[..3] != panel)
            }),
            "missing numeric result in row {y}"
        );
    }

    mouse.position(600, 440, 0);
    keyboard.key(40, true); // Enter activates Back.
    run_until(&mut pc, "Setup after closing benchmark results", |pc| {
        pixel(pc, vram, 9, button_y + 1) == [0x45; 3]
    });

    keyboard.key(40, false);
    mouse.position(20, button_y + 13, 0);
    mouse.button(0, true);
    run_until(&mut pc, "benchmark after reopening", |pc| {
        pixel(pc, vram, WIDTH / 3, 85) == panel
    });
    keyboard.key(41, true); // Esc cancels through the cached keyboard BAR.
    mouse.button(0, false);
    mouse.position(600, 440, 0);
    run_until(&mut pc, "Setup after cancelling benchmark", |pc| {
        pixel(pc, vram, 9, button_y + 1) == [0x45; 3]
    });
}
