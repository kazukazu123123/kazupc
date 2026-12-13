use kazupc::{CoreState, DisplayConfig, KazuPC, KazuPCConfig, Metrics, State};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

const WIDTH: i32 = 640;

fn address(vram: u64, x: i32, y: i32) -> u64 {
    vram + ((y * WIDTH + x) * 4) as u64
}

fn pixel(pc: &KazuPC, vram: u64, x: i32, y: i32) -> [u8; 3] {
    pc.read_memory(address(vram, x, y), 4).unwrap()[..3]
        .try_into()
        .unwrap()
}

fn run_until(pc: &mut KazuPC, description: &str, done: impl Fn(&KazuPC) -> bool) {
    // The benchmark runs three five-second workloads before showing Back.
    let deadline = Instant::now() + Duration::from_secs(25);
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
    exercise_test_bench(480, (8, 378), [84, 116, 148], 192, 1);
}

#[test]
fn short_setup_keeps_system_and_benchmark_back_clickable() {
    exercise_test_bench(188, (520, 6), [38, 63, 88], 125, 1);
}

#[test]
fn test_bench_thread_popup_runs_on_secondary_harts() {
    // The popup defaults to every hart; Enter starts the run and
    // the secondary harts are parked again afterwards.
    exercise_test_bench(480, (8, 378), [84, 116, 148], 192, 4);
}

fn exercise_test_bench(
    height: u32,
    (button_x, button_y): (i32, i32),
    result_rows: [i32; 3],
    back_y: i32,
    cores: u32,
) {
    let ram_size = 2 * 1024 * 1024;
    let mut pc = KazuPC::new(KazuPCConfig {
        ram_size,
        cores,
        ..Default::default()
    })
    .unwrap();
    let display = pc
        .add_display(DisplayConfig {
            width: WIDTH as u32,
            height,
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

    let panel = [0xd0, 0xd5, 0xd5];
    let compact = height == 188;
    keyboard.key(59, true); // F2
    pc.start();
    run_until(&mut pc, "the Test bench button", |pc| {
        pixel(pc, vram, button_x + 1, button_y + 1) == panel
    });
    keyboard.key(59, false);

    if compact {
        mouse.position(24, 100, 0);
        mouse.button(0, true);
        run_until(&mut pc, "System after clicking its sidebar row", |pc| {
            pixel(pc, vram, 9, 51) == panel && pixel(pc, vram, 9, 87) == [0x55; 3]
        });
        mouse.button(0, false);
        mouse.position(120, 126, 0);
        run_until(&mut pc, "System after releasing the mouse button", |pc| {
            pixel(pc, vram, 9, 87) == [0x45; 3]
        });
    }

    // Clicking Test bench opens the thread-count popup; its Start
    // button sits in the centered 320x168 panel. The focused
    // thread field border is part of the check: on the short
    // display the Start position alone already reads as panel
    // color in Setup, which
    // would let the test press Enter before the popup exists (the
    // popup snapshots held keys, so that Enter would be lost).
    let panel_x = (WIDTH - 320) / 2;
    let panel_y = (height as i32 - 168) / 2;
    let start_x = (WIDTH - 320) / 2 + 24 + (320 - 36) / 2;
    let start_y = panel_y + 168 - 42;
    let steps_before = pc.total_steps();
    mouse.position(button_x + 12, button_y + 13, 0);
    mouse.button(0, true);
    run_until(&mut pc, "thread-count popup", |pc| {
        pixel(pc, vram, start_x + 1, start_y + 1) == panel
            && pixel(pc, vram, panel_x + 222, panel_y + 44) == [0x45; 3]
    });
    mouse.button(0, false);
    keyboard.key(40, true); // Enter starts with the default thread count.
    run_until(&mut pc, "benchmark running", |pc| {
        pixel(pc, vram, WIDTH / 3, result_rows[0] + 1) == panel
    });
    keyboard.key(40, false);
    run_until(&mut pc, "benchmark results", |pc| {
        // Back is only rendered once all three measurements finish.
        pixel(pc, vram, 21, back_y + 1) == [0x45; 3]
    });
    assert!(pc.total_steps() - steps_before >= 3 * 4096 * 4);
    for hart in 1..cores {
        assert_eq!(pc.core_state(hart), Some(CoreState::Parked));
    }

    for y in result_rows {
        let text_x = WIDTH / 3;
        assert!(
            (y + 7..y + 21).any(|line| {
                pc.read_memory(address(vram, text_x, line), 144 * 4)
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|rgba| rgba[..3] != panel)
            }),
            "missing numeric result in row {y}"
        );
    }

    if compact {
        mouse.position(28, back_y + 8, 0);
        run_until(&mut pc, "Back after moving the pointer onto it", |pc| {
            pixel(pc, vram, 21, back_y + 1) == [0x66; 3]
        });
        mouse.button(0, true);
    } else {
        mouse.position(600, 440, 0);
        keyboard.key(40, true); // Enter activates Back.
    }
    run_until(&mut pc, "Setup after closing benchmark results", |pc| {
        pixel(pc, vram, button_x + 1, button_y + 1) == [0x45; 3]
    });

    keyboard.key(40, false);
    mouse.button(0, false);
    mouse.position(button_x + 12, button_y + 13, 0);
    run_until(
        &mut pc,
        "Test bench after moving the pointer onto it",
        |pc| pixel(pc, vram, button_x + 1, button_y + 1) == [0x66; 3],
    );
    mouse.button(0, true);
    run_until(&mut pc, "thread-count popup after reopening", |pc| {
        pixel(pc, vram, start_x + 1, start_y + 1) == panel
            && pixel(pc, vram, panel_x + 222, panel_y + 44) == [0x45; 3]
    });
    keyboard.key(41, true); // Esc cancels through the cached keyboard BAR.
    mouse.button(0, false);
    mouse.position(600, height as i32 - 40, 0);
    run_until(&mut pc, "Setup after cancelling benchmark", |pc| {
        pixel(pc, vram, button_x + 1, button_y + 1) == [0x45; 3]
    });

    if compact {
        assert_eq!(pixel(&pc, vram, 9, 87), [0x66; 3]);
    }
}
