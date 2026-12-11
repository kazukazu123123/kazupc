use kazupc::{DisplayConfig, KazuPC, KazuPCConfig, Metrics, State, VirtualDisk};
use std::sync::{Arc, atomic::Ordering};
use std::time::{Duration, Instant};

fn path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("kazupc-{name}-{}.kvd", std::process::id()))
}

#[test]
fn raw_boot_record_roundtrip() {
    let file = path("boot-record");
    let mut disk = VirtualDisk::create(&file, 4 * 1024 * 1024).unwrap();
    assert!(disk.install_boot(&[1, 2, 3], 0, 4).is_err());
    disk.install_boot(&[1, 2, 3], 0, 0).unwrap();
    let mut header = [0; 512];
    disk.read(0, &mut header).unwrap();
    assert_eq!(&header[..4], b"BOOT");
    assert_eq!(&header[4..8], &[0, 0, 0, 0]);
    assert_eq!(u64::from_le_bytes(header[8..16].try_into().unwrap()), 3);
    assert_eq!(u64::from_le_bytes(header[32..40].try_into().unwrap()), 1);
    let mut body = [0; 512];
    disk.read(1, &mut body).unwrap();
    assert_eq!(&body[..3], &[1, 2, 3]);
    assert_eq!(body[3], 0);
    drop(disk);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn firmware_boots_a_guest_from_kvd() {
    let file = path("boot-emulation");
    let instructions = [
        0x02a0_0293u32,
        0x0000_1337u32,
        0x0053_2023u32,
        0x0000_006fu32,
    ];
    let mut program = Vec::new();
    for instr in instructions {
        program.extend_from_slice(&instr.to_le_bytes());
    }
    {
        let mut disk = VirtualDisk::create(&file, 4 * 1024 * 1024).unwrap();
        disk.install_boot(&program, 0, 0).unwrap();
    }
    let mut pc = KazuPC::new(KazuPCConfig {
        ram_size: 128 * 1024 * 1024,
        ..Default::default()
    })
    .unwrap();
    let display = pc
        .add_display(DisplayConfig {
            width: 640,
            height: 480,
            vram_addr: 0x2_0000_0000,
            refresh_rate: 60,
        })
        .unwrap();
    pc.enable_present(display, 0x3_0000_4000).unwrap();
    pc.enable_gpu(display, 0x3_0000_5000).unwrap();
    pc.add_mouse(0x3_0000_0000).unwrap();
    pc.add_keyboard(0x3_0000_1000).unwrap();
    pc.add_timer(0x3_0000_2000).unwrap();
    pc.add_interrupt_controller(0x3_0000_3000).unwrap();
    pc.add_system_controller(0x3_0000_8000).unwrap();
    // Firmware entry reads RAM size from Metrics to place its stack.
    let metrics = Arc::new(Metrics::default());
    metrics.ram.store(128 * 1024 * 1024, Ordering::Relaxed);
    pc.add_device("metrics", 0x3_0000_6000, 16, metrics)
        .unwrap();
    let storage = pc.enable_storage(0x3_0000_a000).unwrap();
    storage
        .replace_disks(vec![Some(VirtualDisk::open(&file).unwrap())])
        .unwrap();
    pc.install_firmware(
        0x1_0000_0000,
        include_bytes!(concat!(env!("OUT_DIR"), "/kccioi.rom")),
    )
    .unwrap();
    pc.start();
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut succeeded = false;
    while Instant::now() < deadline {
        if pc.state() != State::Running {
            break;
        }
        if pc.read_memory(0x1000, 4).unwrap() == 42u32.to_le_bytes() {
            succeeded = true;
            break;
        }
        if pc.is_waiting() {
            pc.wait_for_work(Duration::from_millis(10));
        }
        pc.tick(10_000);
    }
    assert!(
        succeeded,
        "KCCIOI did not transfer control to the disk guest before timeout"
    );
    drop(storage);
    drop(pc);
    std::fs::remove_file(file).unwrap();
}
