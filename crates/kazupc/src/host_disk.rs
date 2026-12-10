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
        match VirtualDisk::create(&path, bytes) {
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
