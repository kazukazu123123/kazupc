use kazupc::{DisplayConfig, KazuPC, KazuPCConfig, Metrics, State};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

fn run_until(pc: &mut KazuPC, description: &str, done: impl Fn(&KazuPC) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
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
        "Firmware did not reach {description}; last exit: {:?}, steps {}",
        pc.last_exit(),
        pc.total_steps()
    );
}

fn frame_pixel(pc: &KazuPC, display: u32, x: u32, y: u32) -> [u8; 3] {
    let frame = pc.capture_frame(display).unwrap();
    let offset = ((y * frame.width + x) * 4) as usize;
    frame.pixels[offset..offset + 3].try_into().unwrap()
}

/// A live [[display]] mode change clears scanout on the host;
/// the firmware must notice (no hotplug IRQ: it polls the GPU
/// geometry, woken by vsync), rebuild the Setup layout at the
/// new size and redraw fully, instead of drawing the old
/// layout into the resized frame.
#[test]
fn setup_redraws_after_live_display_resize() {
    let ram_size = 2 * 1024 * 1024;
    let mut pc = KazuPC::new(KazuPCConfig {
        ram_size,
        ..Default::default()
    })
    .unwrap();
    let display = pc
        .add_display(DisplayConfig {
            width: 640,
            height: 480,
            refresh_rate: 60,
        })
        .unwrap();
    pc.enable_present(display).unwrap();
    pc.enable_gpu(display).unwrap();
    pc.add_mouse().unwrap();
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

    keyboard.key(59, true); // F2
    pc.start();
    // Setup header bar is dark gray across the top.
    run_until(&mut pc, "Setup at 640x480", |pc| {
        frame_pixel(pc, display, 600, 10) == [0x33; 3]
            && frame_pixel(pc, display, 600, 465) == [0xe2; 3]
    });
    keyboard.key(59, false);

    // Grow live, the way the config watcher applies an edit:
    // pause, apply, resume. The new footer sits at y 572..600
    // and the header spans the full new width; both only appear
    // if Setup relayouts and redraws at 800x600.
    pc.pause();
    pc.set_display_config(
        display,
        DisplayConfig {
            width: 800,
            height: 600,
            refresh_rate: 60,
        },
    )
    .unwrap();
    pc.resume();
    run_until(&mut pc, "Setup redrawn at 800x600", |pc| {
        let frame = pc.capture_frame(display).unwrap();
        (frame.width, frame.height) == (800, 600)
            && frame_pixel(pc, display, 790, 10) == [0x33; 3]
            && frame_pixel(pc, display, 780, 585) == [0xe2; 3]
            && frame_pixel(pc, display, 700, 300) == [0xea, 0xee, 0xee]
    });

    // Shrink live too: footer moves up to y 332..360.
    pc.pause();
    pc.set_display_config(
        display,
        DisplayConfig {
            width: 640,
            height: 360,
            refresh_rate: 60,
        },
    )
    .unwrap();
    pc.resume();
    run_until(&mut pc, "Setup redrawn at 640x360", |pc| {
        let frame = pc.capture_frame(display).unwrap();
        (frame.width, frame.height) == (640, 360)
            && frame_pixel(pc, display, 600, 10) == [0x33; 3]
            && frame_pixel(pc, display, 600, 345) == [0xe2; 3]
    });
}
