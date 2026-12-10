use kazupc::{DiskManager, MAX_DISKS, VirtualDisk};
use muda::{MenuItem, Submenu};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};
use tinyfiledialogs::{MessageBoxIcon, YesNo};

pub struct HostDiskUi {
    pub manager: Arc<Mutex<DiskManager>>,
}
impl HostDiskUi {
    pub fn menu() -> Result<Submenu, String> {
        let menu = Submenu::new("Disk", true);
        menu.append(&MenuItem::with_id(
            "disk.create",
            "Create Disk...",
            true,
            None,
        ))
        .map_err(|e| e.to_string())?;
        for slot in 0..2 {
            let insert = MenuItem::with_id(format!("disk.{slot}.insert"), "Insert...", true, None);
            let eject = MenuItem::with_id(format!("disk.{slot}.eject"), "Eject...", true, None);
            let sub = Submenu::with_items(format!("Disk {slot}"), true, &[&insert, &eject])
                .map_err(|e| e.to_string())?;
            menu.append(&sub).map_err(|e| e.to_string())?;
        }
        menu.append(&MenuItem::with_id(
            "disk.manage",
            "Manage Disks...",
            true,
            None,
        ))
        .map_err(|e| e.to_string())?;
        Ok(menu)
    }
    fn message(text: &str, error: bool) {
        tinyfiledialogs::message_box_ok(
            "KazuPC Disk",
            text,
            if error {
                MessageBoxIcon::Error
            } else {
                MessageBoxIcon::Info
            },
        );
    }
    fn create(&self) {
        let Some(size) = tinyfiledialogs::input_box(
            "Create KazuPC Virtual Disk",
            "Disk size in MiB (positive integer):",
            "64",
        ) else {
            return;
        };
        let bytes = size
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|n| *n > 0)
            .and_then(|n| n.checked_mul(1024 * 1024));
        let Some(bytes) = bytes else {
            Self::message(
                "Invalid disk size. Specify a positive whole number of MiB.",
                true,
            );
            return;
        };
        let Some(file) = tinyfiledialogs::save_file_dialog_with_filter(
            "Save KVD disk",
            "new-disk.kvd",
            &["*.kvd"],
            "KazuPC Virtual Disk",
        ) else {
            return;
        };
        let path = Path::new(&file);
        let path = if path.extension().is_some() {
            path.to_path_buf()
        } else {
            path.with_extension("kvd")
        };
        let result = if path.exists() {
            let canonical = match std::fs::canonicalize(&path) {
                Ok(p) => p,
                Err(e) => {
                    Self::message(&e.to_string(), true);
                    return;
                }
            };
            if tinyfiledialogs::message_box_yes_no(
                "Overwrite Disk",
                &format!(
                    "Replace {}? All existing disk data will be lost.",
                    path.display()
                ),
                MessageBoxIcon::Warning,
                YesNo::No,
            ) != YesNo::Yes
            {
                return;
            }
            let manager = self.manager.lock().unwrap();
            if (0..MAX_DISKS).any(|slot| {
                manager.active(slot) == Some(canonical.as_path())
                    || manager.effective(slot) == Some(canonical.as_path())
            }) {
                Self::message(
                    "Cannot overwrite a mounted or pending disk. Eject it and reset first.",
                    true,
                );
                return;
            }
            VirtualDisk::overwrite(&canonical, bytes)
        } else {
            VirtualDisk::create(&path, bytes)
        };
        match result {
            Ok(_) => Self::message(
                "Disk created. Use Disk > Insert to mount it; Reset applies the mount.",
                false,
            ),
            Err(e) => Self::message(&format!("Could not create {}: {e}", path.display()), true),
        }
    }
    fn insert(&self, slot: usize) {
        let Some(path) = tinyfiledialogs::open_file_dialog(
            &format!("Insert KVD into Disk {slot}"),
            "",
            Some((&["*.kvd"], "KazuPC Virtual Disk")),
        ) else {
            return;
        };
        let result = self
            .manager
            .lock()
            .unwrap()
            .stage(slot, Some(path.as_str()));
        match result {
            Ok(()) => Self::message(
                "Insert queued. Machine > Reset is required to apply it.",
                false,
            ),
            Err(e) => Self::message(&e, true),
        }
    }
    fn eject(&self, slot: usize) {
        if tinyfiledialogs::message_box_yes_no(
            "Eject Disk",
            &format!("Queue ejection of Disk {slot}? The active disk remains mounted until Reset."),
            MessageBoxIcon::Question,
            YesNo::No,
        ) != YesNo::Yes
        {
            return;
        }
        let result = self.manager.lock().unwrap().stage(slot, None::<&Path>);
        match result {
            Ok(()) => Self::message(
                "Eject queued. Machine > Reset is required to apply it.",
                false,
            ),
            Err(e) => Self::message(&e, true),
        }
    }
    fn manage(&self) {
        let snapshot = {
            let m = self.manager.lock().unwrap();
            let mut lines = String::from("Current disk assignments:\n");
            for slot in 0..MAX_DISKS {
                let active = m.active(slot);
                let staged = m.staged(slot);
                if active.is_none() && staged.is_none() && slot >= 2 {
                    continue;
                }
                lines.push_str(&format!(
                    "Disk {slot}: {}",
                    active.map_or_else(|| "(empty)".into(), |p| p.display().to_string())
                ));
                if let Some(pending) = staged {
                    lines.push_str(&format!(
                        " -> {} (after Reset)",
                        pending.map_or_else(|| "(eject)".into(), |p| p.display().to_string())
                    ));
                }
                lines.push('\n');
            }
            lines
        };
        let prompt =
            format!("{snapshot}\nEnter: insert <0..31> or eject <0..31> (Cancel to close)");
        let Some(request) = tinyfiledialogs::input_box("Manage Disks", &prompt, "") else {
            return;
        };
        let parts = request.split_whitespace().collect::<Vec<_>>();
        if parts.len() != 2 {
            Self::message("Expected: insert 2 or eject 2", true);
            return;
        }
        let Ok(slot) = parts[1].parse::<usize>() else {
            Self::message("Invalid slot number", true);
            return;
        };
        if slot >= MAX_DISKS {
            Self::message("Disk slot must be 0..31", true);
            return;
        }
        match parts[0].to_ascii_lowercase().as_str() {
            "insert" => self.insert(slot),
            "eject" => self.eject(slot),
            _ => Self::message("Expected insert or eject", true),
        }
    }
    pub fn dispatch(&self, id: &str) {
        if id == "disk.create" {
            self.create();
            return;
        }
        if id == "disk.manage" {
            self.manage();
            return;
        }
        let parts = id.split('.').collect::<Vec<_>>();
        if parts.len() != 3 || parts[0] != "disk" {
            return;
        }
        let Ok(slot) = parts[1].parse::<usize>() else {
            return;
        };
        if slot >= MAX_DISKS {
            return;
        }
        match parts[2] {
            "insert" => self.insert(slot),
            "eject" => self.eject(slot),
            _ => {}
        }
    }
}

pub fn command(args: &[std::ffi::OsString]) -> Result<(), String> {
    let usage = "Usage: kazupc kvd create disk.kvd SIZE_MIB | install-boot disk.kvd program.kazupc [LOAD_ADDR ENTRY_ADDR] | info disk.kvd";
    let Some(op) = args.first() else {
        return Err(usage.into());
    };
    match op.to_string_lossy().as_ref() {
        "create" if args.len() == 3 => {
            let size = args[2]
                .to_string_lossy()
                .parse::<u64>()
                .map_err(|_| "Invalid size")?
                .checked_mul(1024 * 1024)
                .ok_or("Disk size overflow")?;
            let disk = VirtualDisk::create(&args[1], size).map_err(|e| e.to_string())?;
            println!(
                "Created KVD v2: {} MiB, {} sectors",
                size / 1048576,
                disk.sectors()
            );
            Ok(())
        }
        "install-boot" if args.len() == 3 || args.len() == 5 => {
            let (load, entry) = if args.len() == 5 {
                (address(&args[3])?, address(&args[4])?)
            } else {
                (0, 0)
            };
            let metadata = std::fs::metadata(&args[2]).map_err(|e| e.to_string())?;
            if metadata.len() > 32 * 1024 * 1024 {
                return Err("Boot payload exceeds 32 MiB".into());
            }
            let payload = std::fs::read(&args[2]).map_err(|e| e.to_string())?;
            let mut disk = VirtualDisk::open(&args[1]).map_err(|e| e.to_string())?;
            disk.install_boot(&payload, load, entry)
                .map_err(|e| e.to_string())?;
            println!(
                "Installed boot payload ({} bytes, load {load:#x}, entry {entry:#x})",
                payload.len()
            );
            Ok(())
        }
        "info" if args.len() == 2 => {
            let mut disk = VirtualDisk::open(&args[1]).map_err(|e| e.to_string())?;
            let mut sector = [0; 512];
            disk.read(0, &mut sector).map_err(|e| e.to_string())?;
            println!(
                "KVD v2: {} sectors ({} bytes virtual), {} allocated blocks",
                disk.sectors(),
                disk.sectors() * 512,
                disk.allocated_blocks()
            );
            if &sector[..8] == b"KZBOOT01" {
                println!(
                    "Boot payload: {} bytes; load {:#x}; entry {:#x}",
                    u64::from_le_bytes(sector[8..16].try_into().unwrap()),
                    u64::from_le_bytes(sector[16..24].try_into().unwrap()),
                    u64::from_le_bytes(sector[24..32].try_into().unwrap())
                );
            } else {
                println!("No KCCIOI boot record");
            }
            Ok(())
        }
        _ => Err(usage.into()),
    }
}
fn address(value: &std::ffi::OsStr) -> Result<u64, String> {
    let value = value.to_string_lossy();
    if let Some(hex) = value.strip_prefix("0x") {
        u64::from_str_radix(hex, 16).map_err(|e| e.to_string())
    } else {
        value.parse::<u64>().map_err(|e| e.to_string())
    }
}
