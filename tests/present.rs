/// Run the machine past one refresh interval so the queued flip
/// scans out. Tests use a 1000 Hz refresh rate to keep this fast;
/// tick(0) services vsync without executing guest code.
fn flip(cpu: &mut kazupc::KazuPC) {
    cpu.start();
    cpu.tick(0);
    std::thread::sleep(std::time::Duration::from_millis(3));
    cpu.tick(0);
}

#[test]
fn tick_zero_services_vsync_without_executing() {
    // Guest RAM is all zeros (an illegal instruction); tick(0)
    // must not execute it, or the machine stops and the queued
    // flip below is never scanned out.
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 2,
            height: 2,
            refresh_rate: 1000,
        })
        .unwrap();
    let present = cpu.enable_present(id).unwrap();
    let vram = cpu.get_display(id).unwrap().vram_addr;
    cpu.write_memory(vram, &[1; 16]).unwrap();
    cpu.write_memory(present, &1u32.to_le_bytes()).unwrap();
    flip(&mut cpu);
    assert_eq!(cpu.state(), kazupc::State::Running);
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![1; 16]);
}

#[test]
fn present_is_atomic() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 2,
            height: 2,
            refresh_rate: 1000,
        })
        .unwrap();
    let present = cpu.enable_present(id).unwrap();
    let vram = cpu.get_display(id).unwrap().vram_addr;
    cpu.write_memory(vram, &[1; 16]).unwrap();
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![0; 16]);
    cpu.write_memory(present, &1u32.to_le_bytes()).unwrap();
    // Queued flip is not scanned out until vsync.
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![0; 16]);
    cpu.write_memory(vram, &[2; 16]).unwrap();
    flip(&mut cpu);
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![1; 16]);
}

#[test]
fn partial_present_preserves_other_pixels() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 3,
            height: 2,
            refresh_rate: 1000,
        })
        .unwrap();
    let present = cpu.enable_present(id).unwrap();
    let vram = cpu.get_display(id).unwrap().vram_addr;
    cpu.write_memory(vram, &[7; 24]).unwrap();
    for (i, v) in [1u32, 0, 9, 1].into_iter().enumerate() {
        cpu.write_memory(present + 4 + i as u64 * 4, &v.to_le_bytes())
            .unwrap();
    }
    cpu.write_memory(present, &2u32.to_le_bytes()).unwrap();
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![0; 24]);
    flip(&mut cpu);
    assert_eq!(
        cpu.capture_frame(id).unwrap().pixels,
        [vec![0; 4], vec![7; 8], vec![0; 12]].concat()
    );
}

#[test]
fn cursor_plane_does_not_modify_vram() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 2,
            height: 2,
            refresh_rate: 1000,
        })
        .unwrap();
    let present = cpu.enable_present(id).unwrap();
    let vram = cpu.get_display(id).unwrap().vram_addr;
    cpu.write_memory(present + 32, &0xffffffffu32.to_le_bytes())
        .unwrap();
    cpu.write_memory(present + 28, &1u32.to_le_bytes()).unwrap();
    // Cursor updates scan out at the next flip, like frames.
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![0; 16]);
    flip(&mut cpu);
    assert_eq!(
        &cpu.capture_frame(id).unwrap().pixels[..4],
        &[255, 255, 255, 0]
    );
    assert_eq!(cpu.read_memory(vram, 16).unwrap(), vec![0; 16]);
    cpu.write_memory(present + 28, &0u32.to_le_bytes()).unwrap();
    flip(&mut cpu);
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![0; 16]);
}

#[test]
fn guest_mode_set_changes_resolution() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 128,
            height: 96,
            refresh_rate: 1000,
        })
        .unwrap();
    let present = cpu.enable_present(id).unwrap();
    let vram = cpu.get_display(id).unwrap().vram_addr;
    let gpu = cpu.enable_gpu(id).unwrap();
    let read32 = |cpu: &kazupc::KazuPC, addr: u64| {
        u32::from_le_bytes(cpu.read_memory(addr, 4).unwrap().try_into().unwrap())
    };
    assert_eq!(read32(&cpu, present + 1568), 128);
    assert_eq!(read32(&cpu, present + 1572), 96);

    // Grow beyond the initial mode; VRAM capacity covers it.
    cpu.write_memory(present + 1568, &256u32.to_le_bytes())
        .unwrap();
    cpu.write_memory(present + 1572, &192u32.to_le_bytes())
        .unwrap();
    cpu.write_memory(present + 1576, &1u32.to_le_bytes())
        .unwrap();
    assert_eq!(read32(&cpu, present + 1568), 256);
    assert_eq!(read32(&cpu, gpu + 28), 256);
    assert_eq!(read32(&cpu, gpu + 32), 192);
    assert_eq!(read32(&cpu, gpu + 36), 1024);
    assert_eq!(cpu.get_display(id).unwrap().width, 256);
    let frame = cpu.capture_frame(id).unwrap();
    assert_eq!((frame.width, frame.height), (256, 192));
    assert_eq!(frame.pixels.len(), 256 * 192 * 4);
    assert!(frame.pixels.iter().all(|&b| b == 0));

    // Present copies at the new stride, visible after the flip.
    let last = vram + (191 * 256 + 255) * 4;
    cpu.write_memory(last, &[9, 8, 7, 0]).unwrap();
    cpu.write_memory(present, &1u32.to_le_bytes()).unwrap();
    flip(&mut cpu);
    let frame = cpu.capture_frame(id).unwrap();
    assert_eq!(&frame.pixels[frame.pixels.len() - 4..], &[9, 8, 7, 0]);

    // Invalid modes are ignored.
    for (w, h) in [(32u32, 192u32), (256, 4096)] {
        cpu.write_memory(present + 1568, &w.to_le_bytes()).unwrap();
        cpu.write_memory(present + 1572, &h.to_le_bytes()).unwrap();
        cpu.write_memory(present + 1576, &1u32.to_le_bytes())
            .unwrap();
        assert_eq!(read32(&cpu, present + 1568), 256);
        assert_eq!(read32(&cpu, present + 1572), 192);
    }
}

#[test]
fn latest_present_before_vblank_wins() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 2,
            height: 2,
            refresh_rate: 1000,
        })
        .unwrap();
    let present = cpu.enable_present(id).unwrap();
    let vram = cpu.get_display(id).unwrap().vram_addr;
    let counter = |cpu: &kazupc::KazuPC| {
        u32::from_le_bytes(cpu.read_memory(present, 4).unwrap().try_into().unwrap())
    };
    cpu.write_memory(vram, &[1; 16]).unwrap();
    cpu.write_memory(present, &1u32.to_le_bytes()).unwrap();
    cpu.write_memory(vram, &[2; 16]).unwrap();
    cpu.write_memory(present, &1u32.to_le_bytes()).unwrap();
    // Counter counts flips, not presents.
    assert_eq!(counter(&cpu), 0);
    flip(&mut cpu);
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![2; 16]);
    assert_eq!(counter(&cpu), 1);
    // A vsync with nothing queued does not bump the counter.
    flip(&mut cpu);
    assert_eq!(counter(&cpu), 1);
}

#[test]
fn reset_clears_queued_flip() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 2,
            height: 2,
            refresh_rate: 1000,
        })
        .unwrap();
    // Reset clears the queued flip.
    let present = cpu.enable_present(id).unwrap();
    let vram = cpu.get_display(id).unwrap().vram_addr;
    cpu.write_memory(vram, &[1; 16]).unwrap();
    cpu.write_memory(present, &1u32.to_le_bytes()).unwrap();
    cpu.reset();
    flip(&mut cpu);
    assert_eq!(cpu.capture_frame(id).unwrap().pixels, vec![0; 16]);
}

#[test]
fn reset_restores_configured_mode() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 128,
            height: 96,
            refresh_rate: 1000,
        })
        .unwrap();
    let present = cpu.enable_present(id).unwrap();
    let gpu = cpu.enable_gpu(id).unwrap();
    let read32 = |cpu: &kazupc::KazuPC, addr: u64| {
        u32::from_le_bytes(cpu.read_memory(addr, 4).unwrap().try_into().unwrap())
    };
    // Guest selects a different resolution, then leaves a
    // different pending mode unapplied.
    cpu.write_memory(present + 1568, &256u32.to_le_bytes())
        .unwrap();
    cpu.write_memory(present + 1572, &192u32.to_le_bytes())
        .unwrap();
    cpu.write_memory(present + 1576, &1u32.to_le_bytes())
        .unwrap();
    assert_eq!(cpu.get_display(id).unwrap().width, 256);
    cpu.write_memory(present + 1568, &320u32.to_le_bytes())
        .unwrap();
    cpu.write_memory(present + 1572, &240u32.to_le_bytes())
        .unwrap();

    cpu.reset();

    // Mode, GPU geometry, display info and scanout all return
    // to the configured mode; the pending mode is gone too, so
    // applying now keeps the configured mode.
    assert_eq!(read32(&cpu, present + 1568), 128);
    assert_eq!(read32(&cpu, present + 1572), 96);
    assert_eq!(read32(&cpu, gpu + 28), 128);
    assert_eq!(read32(&cpu, gpu + 32), 96);
    let info = cpu.get_display(id).unwrap();
    assert_eq!((info.width, info.height), (128, 96));
    let frame = cpu.capture_frame(id).unwrap();
    assert_eq!((frame.width, frame.height), (128, 96));
    assert_eq!(frame.pixels.len(), 128 * 96 * 4);
    cpu.write_memory(present + 1576, &1u32.to_le_bytes())
        .unwrap();
    assert_eq!(read32(&cpu, present + 1568), 128);
    assert_eq!(read32(&cpu, present + 1572), 96);
}

#[test]
fn reset_frame_generation_does_not_go_backwards() {
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 128,
            height: 96,
            refresh_rate: 1000,
        })
        .unwrap();
    let present = cpu.enable_present(id).unwrap();
    let frames = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = frames.clone();
    cpu.on_frame(move |frame| {
        sink.borrow_mut()
            .push((frame.generation, frame.width, frame.height));
    });

    // Guest changes resolution and presents, then changes back
    // and presents again, so the flip counter is well past the
    // display's static generation.
    for (width, height) in [(256u32, 192u32), (128, 96)] {
        cpu.write_memory(present + 1568, &width.to_le_bytes())
            .unwrap();
        cpu.write_memory(present + 1572, &height.to_le_bytes())
            .unwrap();
        cpu.write_memory(present + 1576, &1u32.to_le_bytes())
            .unwrap();
        cpu.write_memory(present, &1u32.to_le_bytes()).unwrap();
        flip(&mut cpu);
        cpu.poll_displays().unwrap();
    }
    let before = cpu.capture_frame(id).unwrap().generation;
    assert!(before > cpu.get_display(id).unwrap().generation);

    cpu.reset();

    // The reset frame is at the configured mode with a generation
    // past everything the guest presented, matching capture_frame;
    // a generation that went backwards let hosts skip it as
    // already drawn and keep the old scaling.
    let (generation, width, height) = *frames.borrow().last().unwrap();
    assert_eq!((width, height), (128, 96));
    assert!(generation > before);
    assert_eq!(generation, cpu.capture_frame(id).unwrap().generation);
}

#[test]
fn display_hotplug_while_paused() {
    // Live [[display]] config edits pause the machine, then
    // connect/disconnect/resize displays without a reset.
    let mut cpu = kazupc::KazuPC::default();
    let first = cpu
        .add_display(kazupc::DisplayConfig {
            width: 64,
            height: 64,
            refresh_rate: 60,
        })
        .unwrap();
    cpu.enable_present(first).unwrap();
    cpu.enable_gpu(first).unwrap();
    cpu.start();
    // Running: hotplug is refused, the caller must pause first.
    assert!(
        cpu.add_display(kazupc::DisplayConfig {
            width: 64,
            height: 64,
            refresh_rate: 60,
        })
        .is_err()
    );
    cpu.pause();

    // Connect a second display; its initial black frame is
    // delivered by the first poll, before any guest present.
    let second = cpu
        .add_display(kazupc::DisplayConfig {
            width: 128,
            height: 96,
            refresh_rate: 30,
        })
        .unwrap();
    cpu.enable_present(second).unwrap();
    cpu.enable_gpu(second).unwrap();
    assert_eq!(cpu.display_count(), 2);
    let frame = cpu.capture_frame(second).unwrap();
    assert_eq!((frame.width, frame.height), (128, 96));
    assert!(frame.pixels.iter().all(|&b| b == 0));

    // Resize + refresh change apply immediately and become the
    // configured mode a reset restores.
    cpu.set_display_config(
        second,
        kazupc::DisplayConfig {
            width: 80,
            height: 64,
            refresh_rate: 120,
        },
    )
    .unwrap();
    let info = cpu.get_display(second).unwrap();
    assert_eq!((info.width, info.height, info.refresh_rate), (80, 64, 120));
    let frame = cpu.capture_frame(second).unwrap();
    assert_eq!((frame.width, frame.height), (80, 64));

    // Disconnect; the ID is reused by the next connect.
    cpu.remove_display(second).unwrap();
    assert_eq!(cpu.display_count(), 1);
    assert!(!cpu.has_display(second));
    let again = cpu
        .add_display(kazupc::DisplayConfig {
            width: 64,
            height: 64,
            refresh_rate: 60,
        })
        .unwrap();
    assert_eq!(again, second);
    cpu.resume();
    assert_eq!(cpu.state(), kazupc::State::Running);
}

#[test]
fn host_config_edit_compares_against_guest_mode() {
    // The guest selected 256x192 over the configured 128x96.
    // A config edit landing on the guest's mode must not clear
    // its frame; an edit back to the old configured size is a
    // real resize even though the config value did not change.
    let mut cpu = kazupc::KazuPC::default();
    let id = cpu
        .add_display(kazupc::DisplayConfig {
            width: 128,
            height: 96,
            refresh_rate: 1000,
        })
        .unwrap();
    let present = cpu.enable_present(id).unwrap();
    let vram = cpu.get_display(id).unwrap().vram_addr;
    cpu.enable_gpu(id).unwrap();
    cpu.write_memory(present + 1568, &256u32.to_le_bytes())
        .unwrap();
    cpu.write_memory(present + 1572, &192u32.to_le_bytes())
        .unwrap();
    cpu.write_memory(present + 1576, &1u32.to_le_bytes())
        .unwrap();
    cpu.write_memory(vram, &[7, 7, 7, 0]).unwrap();
    cpu.write_memory(present, &1u32.to_le_bytes()).unwrap();
    flip(&mut cpu);
    assert_eq!(&cpu.capture_frame(id).unwrap().pixels[..4], &[7, 7, 7, 0]);

    cpu.pause();
    cpu.set_display_config(
        id,
        kazupc::DisplayConfig {
            width: 256,
            height: 192,
            refresh_rate: 60,
        },
    )
    .unwrap();
    // Same size as scanned out: frame preserved, and the new
    // size becomes the configured mode a reset restores.
    assert_eq!(&cpu.capture_frame(id).unwrap().pixels[..4], &[7, 7, 7, 0]);
    cpu.reset();
    let frame = cpu.capture_frame(id).unwrap();
    assert_eq!((frame.width, frame.height), (256, 192));

    // Guest back at the configured mode; editing the config to
    // the size it had before the guest mode set still resizes.
    cpu.write_memory(present + 1568, &128u32.to_le_bytes())
        .unwrap();
    cpu.write_memory(present + 1572, &96u32.to_le_bytes())
        .unwrap();
    cpu.write_memory(present + 1576, &1u32.to_le_bytes())
        .unwrap();
    assert_eq!(cpu.get_display(id).unwrap().width, 128);
    cpu.pause();
    cpu.set_display_config(
        id,
        kazupc::DisplayConfig {
            width: 256,
            height: 192,
            refresh_rate: 60,
        },
    )
    .unwrap();
    let frame = cpu.capture_frame(id).unwrap();
    assert_eq!((frame.width, frame.height), (256, 192));
}

#[test]
fn multiple_displays_created_at_once_deliver_initial_black_frames() {
    // Regression coverage for the host side of a white extra
    // display: every display connected in one batch must deliver
    // its initial black frame on the first poll, including
    // display 2, so no window depends on a guest present to it.
    let mut cpu = kazupc::KazuPC::default();
    let frames = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = frames.clone();
    cpu.on_frame(move |frame| {
        sink.borrow_mut().push((
            frame.display_id,
            frame.generation,
            frame.width,
            frame.height,
            frame.pixels.iter().all(|&b| b == 0),
        ));
    });
    for (width, height) in [(64, 64), (128, 96), (80, 64)] {
        let id = cpu
            .add_display(kazupc::DisplayConfig {
                width,
                height,
                refresh_rate: 60,
            })
            .unwrap();
        cpu.enable_present(id).unwrap();
        cpu.enable_gpu(id).unwrap();
    }
    cpu.poll_displays().unwrap();
    assert_eq!(
        *frames.borrow(),
        vec![
            (0, 0, 64, 64, true),
            (1, 0, 128, 96, true),
            (2, 0, 80, 64, true),
        ]
    );
}
