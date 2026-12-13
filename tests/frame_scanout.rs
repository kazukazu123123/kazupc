use kazupc::{CoreState, DisplayConfig, Frame, KazuPC, KazuPCConfig};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

fn display(pc: &mut KazuPC, width: u32, height: u32) -> (u32, u64, u64) {
    let id = pc
        .add_display(DisplayConfig {
            width,
            height,
            refresh_rate: 1000,
        })
        .unwrap();
    (
        id,
        pc.enable_present(id).unwrap(),
        pc.get_display(id).unwrap().vram_addr,
    )
}

fn write(pc: &KazuPC, addr: u64, value: u32) {
    pc.write_memory(addr, &value.to_le_bytes()).unwrap();
}

fn rect(pc: &KazuPC, present: u64, xywh: [u32; 4]) {
    for (i, value) in xywh.into_iter().enumerate() {
        write(pc, present + 4 + 4 * i as u64, value);
    }
    write(pc, present, 2);
}

fn vsync(pc: &mut KazuPC) {
    pc.start();
    pc.tick(0);
    std::thread::sleep(Duration::from_millis(3));
    pc.tick(0);
}

fn pixel_image(pixels: &[[u8; 4]]) -> Vec<u8> {
    pixels.as_flattened().to_vec()
}

#[test]
fn full_and_partial_snapshots_compose_in_submit_order() {
    let mut pc = KazuPC::default();
    let (id, present, vram) = display(&mut pc, 5, 4);
    let a = [1, 2, 3, 4];
    let b = [5, 6, 7, 8];
    let c = [9, 10, 11, 12];
    let d = [13, 14, 15, 16];
    pc.write_memory(vram, &pixel_image(&[a; 20])).unwrap();
    write(&pc, present, 1);
    vsync(&mut pc);

    // The second rectangle clips and overwrites the overlap only.
    pc.write_memory(vram, &pixel_image(&[b; 20])).unwrap();
    rect(&pc, present, [0, 0, 3, 2]);
    pc.write_memory(vram, &pixel_image(&[c; 20])).unwrap();
    rect(&pc, present, [2, 1, u32::MAX, 1]);
    pc.write_memory(vram, &pixel_image(&[d; 20])).unwrap();
    assert_eq!(pc.capture_frame(id).unwrap().pixels, pixel_image(&[a; 20]));
    vsync(&mut pc);
    let mut expected = [b, b, b, a, a, b, b, c, c, c, a, a, a, a, a, a, a, a, a, a];
    assert_eq!(pc.capture_frame(id).unwrap().pixels, pixel_image(&expected));

    // A full present replaces earlier rects. A subsequent rect modifies
    // the full snapshot, not the previous front or the later VRAM contents.
    rect(&pc, present, [1, 0, 1, 1]);
    pc.write_memory(vram, &pixel_image(&[a; 20])).unwrap();
    write(&pc, present, 1);
    pc.write_memory(vram, &pixel_image(&[d; 20])).unwrap();
    rect(&pc, present, [4, 3, 1, 1]);
    pc.write_memory(vram, &pixel_image(&[c; 20])).unwrap();
    vsync(&mut pc);
    expected.fill(a);
    expected[19] = d;
    let frame = pc.capture_frame(id).unwrap();
    assert_eq!(frame.generation, 3);
    assert_eq!(frame.pixels, pixel_image(&expected));
    rect(&pc, present, [u32::MAX, 0, 1, 1]);
    vsync(&mut pc);
    assert_eq!(pc.capture_frame(id).unwrap().generation, 3);
}

#[test]
fn many_partial_presents_remain_bounded_and_keep_all_submitted_pixels() {
    let mut pc = KazuPC::default();
    let (id, present, vram) = display(&mut pc, 80, 64);
    let mut expected = [[0; 4]; 80 * 64];
    for value in 1..=75 {
        let x = (value * 3) % 71;
        let y = value % 2;
        let index = (80 * y + x) as usize;
        let pixel = [value as u8, 10, 20, 30];
        pc.write_memory(vram + (index * 4) as u64, &pixel).unwrap();
        rect(&pc, present, [x, y, 1, 1]);
        pc.write_memory(vram + (index * 4) as u64, &[255; 4])
            .unwrap();
        expected[index] = pixel;
    }
    vsync(&mut pc);
    let frame = pc.capture_frame(id).unwrap();
    assert_eq!(frame.generation, 1);
    assert_eq!(frame.pixels, pixel_image(&expected));
}

#[test]
fn retained_shared_frames_are_immutable_across_reuse_resize_and_reset() {
    let mut pc = KazuPC::default();
    let (id, present, vram) = display(&mut pc, 128, 64);
    let (_, other, other_vram) = display(&mut pc, 64, 64);
    let seen = Rc::new(RefCell::new(Vec::<Arc<Frame>>::new()));
    let sink = seen.clone();
    pc.on_shared_frame(move |f| sink.borrow_mut().push(f.clone()));
    pc.write_memory(vram, &[7; 128 * 64 * 4]).unwrap();
    pc.write_memory(other_vram, &[42; 64 * 64 * 4]).unwrap();
    write(&pc, present, 1);
    write(&pc, other, 1);
    vsync(&mut pc);
    pc.poll_displays().unwrap();
    let first = seen.borrow()[0].clone();

    // Cursor with partial alpha and signed coordinates remains opaque at
    // the in-bounds pixel; moving it restores the underlying XRGB bytes.
    write(&pc, present + 20, (-1i32) as u32);
    write(&pc, present + 28, 1);
    write(&pc, present + 36, 0x01810203);
    vsync(&mut pc);
    pc.poll_displays().unwrap();
    let cursor_frame = seen.borrow().last().unwrap().clone();
    assert_eq!(&cursor_frame.pixels[..8], &[3, 2, 129, 0, 7, 7, 7, 7]);
    write(&pc, present + 20, 0);
    vsync(&mut pc);
    pc.poll_displays().unwrap();
    let moved = seen.borrow().last().unwrap().clone();
    assert_eq!(&moved.pixels[..8], &[7, 7, 7, 7, 3, 2, 129, 0]);

    // Same byte count, different stride. An old queued snapshot must
    // not be scanned out on the new geometry, even with a matching length.
    rect(&pc, present, [10, 10, 20, 20]);
    write(&pc, present + 1568, 64);
    write(&pc, present + 1572, 128);
    write(&pc, present + 1576, 1);
    let mode_generation = pc.capture_frame(id).unwrap().generation;
    vsync(&mut pc);
    pc.poll_displays().unwrap();
    let resized = seen.borrow().last().unwrap().clone();
    assert_eq!(
        (resized.width, resized.height, resized.generation),
        (64, 128, mode_generation)
    );
    assert_eq!(&resized.pixels[..8], &[0, 0, 0, 0, 3, 2, 129, 0]);
    assert!(resized.pixels[8..].iter().all(|&b| b == 0));
    pc.reset();

    let frames = seen.borrow();
    let reset = &frames[frames.len() - 2];
    assert_eq!((reset.display_id, reset.width, reset.height), (id, 128, 64));
    assert_eq!(reset.generation, pc.capture_frame(id).unwrap().generation);
    assert!(reset.pixels.iter().all(|&b| b == 0));
    assert!(first.pixels.iter().all(|&b| b == 7));
    assert!(frames[1].pixels.iter().all(|&b| b == 42));
    assert_eq!(&cursor_frame.pixels[..4], &[3, 2, 129, 0]);
}

#[test]
fn guest_uses_aligned_vram_and_present_caches_do_not_survive_hot_unplug() {
    let mut pc = KazuPC::default();
    let (id, present, vram) = display(&mut pc, 64, 64);
    assert_eq!(vram, kazupc::VRAM_WINDOW_BASE);
    pc.load_program(&[
        0x0020_0293, // addi t0, zero, 2
        0x0202_9293, // slli t0, t0, 32 (VRAM base)
        0x02a0_0313, // addi t1, zero, 42
        0x0062_a023, // sw t1, 0(t0)
        0x0002_a383, // lw t2, 0(t0)
        0x1070_2023, // sw t2, 256(zero)
        0xff5f_f06f, // j -12 (repeat the VRAM access)
    ])
    .unwrap();
    pc.start();
    pc.tick(16);
    assert_eq!(pc.read_memory(vram, 4).unwrap(), 42u32.to_le_bytes());
    assert_eq!(pc.read_memory(256, 4).unwrap(), 42u32.to_le_bytes());
    write(&pc, present, 1);
    vsync(&mut pc);
    assert_eq!(
        &pc.capture_frame(id).unwrap().pixels[..4],
        &42u32.to_le_bytes()
    );
    pc.pause();
    pc.remove_display(id).unwrap();
    assert!(pc.read_memory(vram, 4).is_err());
    let (replacement, _, new_vram) = display(&mut pc, 64, 64);
    assert_eq!((replacement, new_vram), (id, vram));
    assert_eq!(pc.read_memory(vram, 4).unwrap(), [0; 4]);
    // Run the same hart against the replacement mapping without resetting its cache.
    pc.resume();
    pc.tick(16);
    assert_eq!(pc.read_memory(vram, 4).unwrap(), 42u32.to_le_bytes());
}

#[test]
fn secondary_full_submissions_can_flip_and_reset_at_4k() {
    let mut pc = KazuPC::new(KazuPCConfig {
        cores: 2,
        ..Default::default()
    })
    .unwrap();
    let (id, present, vram) = display(&mut pc, 3840, 2160);
    let irq = pc.add_interrupt_controller().unwrap();
    let len = 3840 * 2160 * 4;
    let mut pixels = vec![0; len];
    pixels[..4].copy_from_slice(&[1, 2, 3, 4]);
    pixels[len - 4..].copy_from_slice(&[5, 6, 7, 8]);
    pc.write_memory(vram, &pixels).unwrap();
    pc.write_memory(0x100, &present.to_le_bytes()).unwrap();
    let program = [
        0x1000_3283u32, // ld t0, 256(zero)
        0x0010_0313,    // addi t1, zero, 1
        0x0062_a023,    // sw t1, 0(t0)
        0xffdf_f06f,    // j -4 (keep submitting full presents)
    ];
    let bytes: Vec<_> = program.into_iter().flat_map(u32::to_le_bytes).collect();
    pc.write_memory(0x200, &bytes).unwrap();
    pc.start();
    pc.start_core(1, 0x200).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while pc.read_memory(present, 4).unwrap() == [0; 4] {
        assert!(Instant::now() < deadline, "4K flip did not complete");
        std::thread::sleep(Duration::from_millis(1));
        pc.tick(0);
    }
    assert_ne!(pc.read_memory(irq, 4).unwrap()[0] & 8, 0);
    assert_eq!(pc.capture_frame(id).unwrap().pixels, pixels);
    pc.reset();
    assert_eq!(pc.core_state(1), Some(CoreState::Parked));
    vsync(&mut pc);
    assert!(pc.capture_frame(id).unwrap().pixels.iter().all(|&b| b == 0));
}
