use crate::host_config;
use kazupc::{DiskManager, MAX_DISKS, VirtualDisk};
use muda::{MenuItem, PredefinedMenuItem, Submenu};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};
use tinyfiledialogs::{MessageBoxIcon, YesNo};

pub struct HostDiskUi {
    pub manager: Arc<Mutex<DiskManager>>,
    // Status and Eject item handles per slot, kept so they can
    // follow the current assignment (config reloads and staged
    // menu changes alike).
    status_items: Vec<MenuItem>,
    eject_items: Vec<MenuItem>,
    labels: Vec<String>,
}

impl HostDiskUi {
    pub fn new(manager: Arc<Mutex<DiskManager>>) -> Self {
        Self {
            manager,
            status_items: Vec::new(),
            eject_items: Vec::new(),
            labels: Vec::new(),
        }
    }

    /// Status line inside one slot submenu: the effective image
    /// name, marked while a staged change still waits for Reset.
    fn label(&self, slot: usize) -> String {
        let manager = self.manager.lock().unwrap();
        let state = match manager.effective(slot) {
            Some(path) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                format!("Connected ({name})")
            }
            None => "Not Connected".into(),
        };
        let pending =
            manager.staged(slot).is_some() && manager.effective(slot) != manager.active(slot);
        if pending {
            format!("{state} (pending reset)")
        } else {
            state
        }
    }

    /// Refresh slot labels when assignments changed, e.g. after a
    /// config reload on reset replaced the disk manager contents.
    pub fn sync_labels(&mut self) {
        for slot in 0..self.status_items.len() {
            let label = self.label(slot);
            if self.labels.get(slot) != Some(&label) {
                self.status_items[slot].set_text(&label);
                if slot < self.labels.len() {
                    self.labels[slot] = label;
                }
            }
            let connected = self.manager.lock().unwrap().effective(slot).is_some();
            self.eject_items[slot].set_enabled(connected);
        }
    }

    pub fn menu(&mut self) -> Result<Submenu, String> {
        let menu = Submenu::new("Disk", true);
        menu.append(&MenuItem::with_id(
            "disk.create",
            "Create Disk...",
            true,
            None,
        ))
        .map_err(|e| e.to_string())?;
        let manage = Submenu::new("Manage Disks", true);
        for slot in 0..MAX_DISKS {
            let label = self.label(slot);
            let status = MenuItem::with_id(format!("disk.{slot}.status"), &label, false, None);
            let insert = MenuItem::with_id(format!("disk.{slot}.insert"), "Insert...", true, None);
            let connected = self.manager.lock().unwrap().effective(slot).is_some();
            let eject = MenuItem::with_id(format!("disk.{slot}.eject"), "Eject", connected, None);
            let sub = Submenu::with_items(
                &format!("Disk {slot}"),
                true,
                &[&status, &PredefinedMenuItem::separator(), &insert, &eject],
            )
            .map_err(|e| e.to_string())?;
            manage.append(&sub).map_err(|e| e.to_string())?;
            self.status_items.push(status);
            self.eject_items.push(eject);
            self.labels.push(label);
        }
        menu.append(&manage).map_err(|e| e.to_string())?;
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
            .stage(slot, Some(path.as_str()))
            .and_then(|()| host_config::write_disk(slot, &path));
        match result {
            Ok(()) => Self::message(
                "Insert queued and written to kazupc-machine.toml. Machine > Reset is required to apply it.",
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
        let result = self
            .manager
            .lock()
            .unwrap()
            .stage(slot, None::<&Path>)
            .and_then(|()| host_config::write_disk(slot, ""));
        match result {
            Ok(()) => Self::message(
                "Eject queued and written to kazupc-machine.toml. Machine > Reset is required to apply it.",
                false,
            ),
            Err(e) => Self::message(&e, true),
        }
    }

    pub fn dispatch(&mut self, id: &str) {
        if id == "disk.create" {
            self.create();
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
        self.sync_labels();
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
            if &sector[..4] == b"BOOT" {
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
