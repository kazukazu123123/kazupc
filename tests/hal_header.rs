use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The C HAL header and the Rust device map are generated from
/// devices.toml; this fails when either drifts from the source.
#[test]
fn generated_hal_files_match_devices_toml() {
    let root = root();
    let out = Command::new(env!("CARGO"))
        .args(["xtask", "gen-hal", "--check"])
        .current_dir(&root)
        .output()
        .expect("run cargo xtask gen-hal --check");
    assert!(
        out.status.success(),
        "cargo xtask gen-hal --check failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn header_and_device_map_carry_key_constants() {
    let root = root();
    let header = std::fs::read_to_string(root.join("include/kazupc_hal.h")).unwrap();
    let map = std::fs::read_to_string(root.join("crates/kazupc-hal/src/device_map.rs")).unwrap();
    for (c_name, rust_name) in [
        ("KAZUPC_CLASS_STORAGE", "CLASS_STORAGE"),
        ("KAZUPC_STORAGE_COMMAND", "STORAGE_COMMAND"),
        ("KAZUPC_BUS_BASE", "BUS_BASE"),
        ("KAZUPC_IRQ_VSYNC_BASE", "IRQ_VSYNC_BASE"),
    ] {
        assert!(header.contains(c_name), "header missing {c_name}");
        assert!(map.contains(rust_name), "device_map missing {rust_name}");
    }
    for (c_name, rust_name) in [
        ("KAZUPC_MOUSE_UUID", "MOUSE_UUID"),
        ("KAZUPC_MOUSE_NAME", "MOUSE_NAME"),
        ("KAZUPC_RTC_DESCRIPTION", "RTC_DESCRIPTION"),
    ] {
        assert!(header.contains(c_name), "header missing {c_name}");
        assert!(map.contains(rust_name), "device_map missing {rust_name}");
    }
    assert!(header.contains("kazupc_find_uuid("));
    assert!(header.contains("kazupc_find_uuid_first"));
    assert!(header.contains("kazupc_device_name"));
    assert!(header.contains("kazupc_storage_read"));
    assert!(header.contains("kazupc_present_rect"));
    let sdk_header = std::fs::read_to_string(root.join("sdk/kazupc_hal.h")).unwrap();
    assert_eq!(sdk_header, header, "sdk header drifted from include header");
}
