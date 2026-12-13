use kazupc::{DisplayConfig, KazuPC, KazuPCConfig, Metrics, State, VirtualDisk};
use std::{
    hint::black_box,
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

fn write32(pc: &KazuPC, address: u64, value: u32) {
    pc.write_memory(address, &value.to_le_bytes()).unwrap();
}

#[test]
#[ignore = "manual timing; run in release with --nocapture"]
fn frame_transfer() {
    let iterations =
        std::env::var("KAZUPC_TRANSFER_ITERS").map_or(120, |n| n.parse::<u32>().unwrap());
    assert!(iterations > 0);
    let selected = std::env::var("KAZUPC_TRANSFER_CASE").ok();
    let dump = std::env::var_os("KAZUPC_TRANSFER_DUMP").map(std::path::PathBuf::from);
    let target_hz = std::env::var("KAZUPC_TRANSFER_HZ").map_or(1000, |n| n.parse::<u32>().unwrap());
    assert!((1..=1000).contains(&target_hz));
    let interval = Duration::from_secs_f64(1.0 / f64::from(target_hz));
    for (width, height) in [(640, 480), (1920, 1080), (3840, 2160)] {
        for (label, command) in [("full", 1), ("rect64", 2), ("cursor", 0)] {
            if selected
                .as_ref()
                .is_some_and(|case| *case != format!("{width}x{height}/{label}"))
            {
                continue;
            }
            let mut pc = KazuPC::default();
            let display = pc
                .add_display(DisplayConfig {
                    width,
                    height,
                    refresh_rate: target_hz,
                })
                .unwrap();
            let present = pc.enable_present(display).unwrap();
            let vram = pc.get_display(display).unwrap().vram_addr;
            pc.write_memory(vram, &vec![0x42; width as usize * height as usize * 4])
                .unwrap();
            for (i, v) in [17, 25, 64, 64].into_iter().enumerate() {
                write32(&pc, present + 4 + 4 * i as u64, v);
            }
            write32(&pc, present + 28, 1);
            write32(&pc, present + 32, 0xff012345);
            pc.start();
            pc.tick(0);
            let slot = Arc::new(Mutex::new(None));
            let producer = slot.clone();
            pc.on_shared_frame(move |frame| {
                let start = Instant::now();
                *producer.lock().unwrap() = Some((Arc::clone(frame), start));
            });
            // Stand-in for a native-size softbuffer pixel buffer, not a window or GDI blit.
            let mut surface = vec![0; width as usize * height as usize];
            let mut total = [Duration::ZERO; 6];
            let mut max_active = Duration::ZERO;
            let mut wall = Instant::now();
            let mut last_flip = Instant::now();
            for n in 0..iterations + 15 {
                if n == 15 {
                    wall = Instant::now();
                }
                if command == 0 {
                    write32(&pc, present + 20, n % width);
                }
                let start = Instant::now();
                write32(&pc, present, command);
                let submit = start.elapsed();
                let wait = if target_hz == 1000 {
                    interval
                } else {
                    // Keep the requested cadence when the workload fits; if it's
                    // late, wait only enough to service a new (not early) vblank.
                    interval.saturating_sub(last_flip.elapsed())
                };
                std::thread::sleep(wait);
                let start = Instant::now();
                pc.tick(0);
                let flip = start.elapsed();
                last_flip = start;
                let start = Instant::now();
                pc.poll_displays().unwrap();
                let published = Instant::now();
                let (frame, callback_start) = slot.lock().unwrap().clone().unwrap();
                let consumed = Instant::now();
                // The warmup also verifies that every iteration produced a distinct scanout.
                assert_eq!(frame.generation, u64::from(n) + 1);
                for (dst, &src) in surface.iter_mut().zip(frame.pixels.as_chunks::<4>().0) {
                    *dst = u32::from_le_bytes(src) & 0xffffff;
                }
                black_box(&surface);
                if n >= 15 {
                    let parts = [
                        submit,
                        flip,
                        callback_start - start,
                        published - callback_start,
                        consumed - published,
                        consumed.elapsed(),
                    ];
                    max_active = max_active.max(parts.iter().sum());
                    for (total, elapsed) in total.iter_mut().zip(parts) {
                        *total += elapsed;
                    }
                }
            }
            println!(
                "{width}x{height} {label}: submit/flip/capture/publish/consume/convert us = {:.2?}; active mean/max ms = {:.3}/{:.3}; wall FPS = {:.2}",
                total.map(|t| t.as_secs_f64() * 1e6 / f64::from(iterations)),
                total.iter().sum::<Duration>().as_secs_f64() * 1e3 / f64::from(iterations),
                max_active.as_secs_f64() * 1e3,
                f64::from(iterations) / wall.elapsed().as_secs_f64(),
            );
            if let Some(dir) = &dump {
                let guard = slot.lock().unwrap();
                let (frame, _) = guard.as_ref().unwrap();
                // Outside timing. Compare the bytes, including the unused X channel.
                std::fs::write(
                    dir.join(format!("{width}x{height}-{label}.xrgb")),
                    &frame.pixels,
                )
                .unwrap();
            }
        }
    }
}

#[test]
#[ignore = "requires an external bench3d KVD and the scenes symbol from the matching ELF"]
fn bench3d() {
    let disk = std::env::var_os("KAZUPC_BENCH3D_KVD").expect("set KAZUPC_BENCH3D_KVD");
    let scenes = std::env::var("KAZUPC_BENCH3D_SCENES").expect("set the ELF scenes symbol address");
    let scenes = u64::from_str_radix(scenes.trim_start_matches("0x"), 16).unwrap();
    let ram_size = 128 * 1024 * 1024;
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
    let storage = pc.enable_storage().unwrap();
    storage
        .replace_disks(vec![Some(VirtualDisk::open(disk).unwrap())])
        .unwrap();
    pc.install_firmware(
        0x1_0000_0000,
        include_bytes!(concat!(env!("OUT_DIR"), "/kccioi.rom")),
    )
    .unwrap();
    let mut slot = None;
    pc.on_shared_frame(move |f| {
        let _ = black_box(slot.replace(Arc::clone(f)));
    });
    pc.start();
    let pump = |pc: &mut KazuPC| {
        assert_eq!(pc.state(), State::Running, "{:?}", pc.last_exit());
        if pc.is_waiting() {
            pc.wait_for_work(Duration::from_millis(2));
        }
        pc.tick(10_000);
        pc.poll_displays().unwrap();
    };
    let run_for = |pc: &mut KazuPC, time| {
        let start = Instant::now();
        while start.elapsed() < time {
            pump(pc);
        }
    };
    // Wait for the guest's menu; hold each key across several vblanks.
    run_for(&mut pc, Duration::from_secs(4));
    for (name, i, key) in [("CUBE", 0, 30), ("STRESS", 4, 34)] {
        keyboard.key(key, true);
        run_for(&mut pc, Duration::from_millis(150));
        keyboard.key(key, false);
        keyboard.key(40, true);
        run_for(&mut pc, Duration::from_millis(150));
        keyboard.key(40, false);
        let deadline = Instant::now() + Duration::from_secs(8);
        // RV64 layout of `scene` in the unmodified guest binary (48 bytes).
        let result = loop {
            pump(&mut pc);
            let data = pc.read_memory(scenes + i * 48 + 20, 28).unwrap();
            let words: Vec<_> = data
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(u32::from_le_bytes)
                .collect();
            if words[0] == 1 {
                break words;
            }
            assert!(Instant::now() < deadline, "no result for {name}");
        };
        println!(
            "{name}: frames={} FPS={:.2} ms/frame={:.3} MIPS={}",
            result[1],
            f32::from_bits(result[2]),
            f32::from_bits(result[3]),
            result[5]
        );
    }
}
