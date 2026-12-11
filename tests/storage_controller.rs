use kazupc::{DiskManager, KazuPC, KazuPCConfig, VirtualDisk};
const BASE: u64 = 0x3_0000_a000;
fn put(pc: &KazuPC, offset: u64, value: u32) {
    pc.write_memory(BASE + offset, &value.to_le_bytes())
        .unwrap();
}
fn get(pc: &KazuPC, offset: u64) -> u32 {
    u32::from_le_bytes(
        pc.read_memory(BASE + offset, 4)
            .unwrap()
            .try_into()
            .unwrap(),
    )
}

#[test]
fn controller_dma_irq_and_bounds() {
    let path = std::env::temp_dir().join(format!("kazupc-kpsc-{}.kvd", std::process::id()));
    let mut pc = KazuPC::new(KazuPCConfig {
        ram_size: 1024 * 1024,
        ..Default::default()
    })
    .unwrap();
    pc.add_interrupt_controller(0x3_0000_3000).unwrap();
    let storage = pc.enable_storage(BASE).unwrap();
    storage
        .replace_disks(vec![Some(VirtualDisk::create(&path, 1024 * 1024).unwrap())])
        .unwrap();
    // Slot 0 is read-only by default; this test exercises DMA
    // writes, so opt out explicitly (see internal_disk_is_read_only).
    assert_eq!(get(&pc, 60), 1);
    storage.set_read_only(0, false);
    assert_eq!(get(&pc, 60), 3);
    assert_eq!(get(&pc, 0), 1);
    assert_eq!(get(&pc, 12), 1);
    assert_eq!(get(&pc, 48), 2048);
    assert_eq!(get(&pc, 56), 512);
    pc.write_memory(0x2000, &[0x53u8; 512]).unwrap();
    put(&pc, 68, 1);
    put(&pc, 24, 9);
    put(&pc, 32, 1);
    put(&pc, 40, 0x2000);
    put(&pc, 20, 2);
    assert_eq!(get(&pc, 8), 1);
    storage.service();
    assert_eq!(get(&pc, 8), 2);
    assert_eq!(get(&pc, 64), 1);
    assert_eq!(
        u32::from_le_bytes(
            pc.read_memory(0x3_0000_3000, 4)
                .unwrap()
                .try_into()
                .unwrap()
        ) & 4,
        4
    );
    put(&pc, 72, 1);
    assert_eq!(get(&pc, 64), 0);
    assert_eq!(
        u32::from_le_bytes(
            pc.read_memory(0x3_0000_3000, 4)
                .unwrap()
                .try_into()
                .unwrap()
        ) & 4,
        0
    );
    put(&pc, 40, 0x3000);
    put(&pc, 20, 1);
    storage.service();
    assert_eq!(get(&pc, 8), 2);
    assert_eq!(pc.read_memory(0x3000, 512).unwrap(), vec![0x53; 512]);
    put(&pc, 40, 0x2000_0000);
    put(&pc, 20, 1);
    storage.service();
    assert_eq!(get(&pc, 8), 3);
    assert_eq!(get(&pc, 36), 3);
    drop(storage);
    drop(pc);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn disk_changes_apply_only_on_reset() {
    let path = std::env::temp_dir().join(format!("kazupc-manager-{}.kvd", std::process::id()));
    VirtualDisk::create(&path, 1024 * 1024).unwrap();
    let mut pc = KazuPC::default();
    let controller = pc.enable_storage(BASE).unwrap();
    let mut manager = DiskManager::new();
    manager.stage(0, Some(&path)).unwrap();
    assert!(manager.active(0).is_none());
    assert_eq!(get(&pc, 12), 0);
    manager.apply(&controller).unwrap();
    assert!(manager.active(0).is_some());
    assert_eq!(get(&pc, 12), 1);
    assert!(manager.stage(1, Some(&path)).is_err());
    manager.stage(0, None::<&std::path::Path>).unwrap();
    assert_eq!(get(&pc, 12), 1);
    manager.apply(&controller).unwrap();
    assert_eq!(get(&pc, 12), 0);
    drop(pc);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn host_and_guest_reset_apply_staged_disks() {
    use std::sync::{Arc, Mutex};
    let path = std::env::temp_dir().join(format!("kazupc-reset-{}.kvd", std::process::id()));
    VirtualDisk::create(&path, 1024 * 1024).unwrap();
    let mut pc = KazuPC::default();
    let controller = pc.enable_storage(BASE).unwrap();
    pc.add_system_controller(0x3_0000_8000).unwrap();
    let manager = Arc::new(Mutex::new(DiskManager::new()));
    let m = manager.clone();
    pc.on_reset(move |_| m.lock().unwrap().apply(&controller).unwrap());
    manager.lock().unwrap().stage(0, Some(&path)).unwrap();
    assert_eq!(get(&pc, 12), 0);
    pc.reset();
    assert_eq!(get(&pc, 12), 1);
    manager
        .lock()
        .unwrap()
        .stage(0, None::<&std::path::Path>)
        .unwrap();
    pc.load_program(&[0x0000006f]).unwrap();
    pc.start();
    pc.write_memory(0x3_0000_8000, &1u32.to_le_bytes()).unwrap();
    pc.tick(1);
    assert_eq!(get(&pc, 12), 0);
    drop(pc);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn internal_disk_is_read_only() {
    let internal = std::env::temp_dir().join(format!("kazupc-ro0-{}.kvd", std::process::id()));
    let target = std::env::temp_dir().join(format!("kazupc-ro1-{}.kvd", std::process::id()));
    VirtualDisk::create(&internal, 1024 * 1024).unwrap();
    VirtualDisk::create(&target, 1024 * 1024).unwrap();
    let mut pc = KazuPC::new(KazuPCConfig {
        ram_size: 1024 * 1024,
        ..Default::default()
    })
    .unwrap();
    let controller = pc.enable_storage(BASE).unwrap();
    let mut manager = DiskManager::new();
    manager.stage(0, Some(&internal)).unwrap();
    manager.stage(1, Some(&target)).unwrap();
    manager.apply(&controller).unwrap();

    let command = |slot: u32, operation: u32, lba: u32, dma: u32| {
        put(&pc, 16, slot);
        put(&pc, 24, lba);
        put(&pc, 32, 1);
        put(&pc, 40, dma);
        put(&pc, 20, operation);
        controller.service();
        (get(&pc, 8), get(&pc, 36))
    };

    // DISK_FLAGS: slot 0 present but not writable, slot 1 both.
    put(&pc, 16, 0);
    assert_eq!(get(&pc, 60), 1);
    put(&pc, 16, 1);
    assert_eq!(get(&pc, 60), 3);

    pc.write_memory(0x2000, &[0xa5u8; 512]).unwrap();
    // WRITE to the internal disk is rejected with ERROR 6 and the
    // image is untouched (sector still reads back as zeros).
    assert_eq!(command(0, 2, 0, 0x2000), (3, 6));
    assert_eq!(command(0, 1, 0, 0x3000), (2, 0));
    assert_eq!(pc.read_memory(0x3000, 512).unwrap(), vec![0; 512]);
    // FLUSH on the read-only slot succeeds as a no-op.
    assert_eq!(command(0, 3, 0, 0), (2, 0));
    // The removable slot accepts the same write.
    assert_eq!(command(1, 2, 0, 0x2000), (2, 0));
    assert_eq!(command(1, 3, 0, 0), (2, 0));
    assert_eq!(command(1, 1, 0, 0x3000), (2, 0));
    assert_eq!(pc.read_memory(0x3000, 512).unwrap(), vec![0xa5; 512]);

    drop(controller);
    drop(pc);
    std::fs::remove_file(internal).unwrap();
    std::fs::remove_file(target).unwrap();
}
