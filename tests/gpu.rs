use kazupc::{DisplayConfig, KazuPC};

#[test]
fn display_registers() {
    let mut pc = KazuPC::default();
    let id = pc
        .add_display(DisplayConfig {
            width: 800,
            height: 600,
            vram_addr: 0x2_0000_1000,
            refresh_rate: 60,
        })
        .unwrap();
    let base = 0x30000;
    pc.enable_gpu(id, base).unwrap();
    for (offset, value) in [
        (28, 800u32),
        (32, 600),
        (36, 3200),
        (40, 1),
        (44, 0x1000),
        (48, 2),
    ] {
        assert_eq!(
            pc.read_memory(base + offset, 4).unwrap(),
            value.to_le_bytes()
        );
        assert!(pc.write_memory(base + offset, &0u32.to_le_bytes()).is_err());
    }
    pc.reset();
    assert_eq!(pc.read_memory(base + 28, 4).unwrap(), 800u32.to_le_bytes());
}

#[test]
fn argb_rectangle_blends_and_clips() {
    let mut pc = KazuPC::default();
    let id = pc
        .add_display(DisplayConfig {
            width: 3,
            height: 2,
            vram_addr: 0x20000,
            refresh_rate: 60,
        })
        .unwrap();
    let base = 0x30000;
    pc.enable_gpu(id, base).unwrap();
    for state in 1u32..=3 {
        pc.write_memory(base + 24, &state.to_le_bytes()).unwrap();
    }
    let rect = |x: u32, y: u32, w: u32, h: u32, c: u32| {
        for (i, v) in [x, y, w, h, c, 1].into_iter().enumerate() {
            pc.write_memory(base + i as u64 * 4, &v.to_le_bytes())
                .unwrap();
        }
    };
    rect(0, 0, 3, 2, 0xffffffff);
    rect(1, 0, 9, 1, 0x33000000);
    rect(0, 0, 3, 2, 0x00ff0000);
    assert_eq!(
        pc.read_memory(0x20000, 24).unwrap(),
        [
            0xffffffu32,
            0xcccccc,
            0xcccccc,
            0xffffff,
            0xffffff,
            0xffffff
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>()
    );
}
