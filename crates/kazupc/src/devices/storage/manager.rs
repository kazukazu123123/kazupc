use super::{
    VirtualDisk,
    controller::{MAX_DISKS, StorageController},
};
use std::path::{Path, PathBuf};

/// Host-side disk assignments. Insertions and ejections are staged until Reset.
#[derive(Debug)]
pub struct DiskManager {
    active: Vec<Option<PathBuf>>,
    staged: Vec<Option<Option<PathBuf>>>,
}
impl Default for DiskManager {
    fn default() -> Self {
        Self::new()
    }
}
impl DiskManager {
    pub fn new() -> Self {
        Self {
            active: vec![None; MAX_DISKS],
            staged: vec![None; MAX_DISKS],
        }
    }
    pub fn active(&self, slot: usize) -> Option<&Path> {
        self.active.get(slot).and_then(Option::as_deref)
    }
    pub fn staged(&self, slot: usize) -> Option<Option<&Path>> {
        self.staged
            .get(slot)
            .and_then(|v| v.as_ref().map(Option::as_deref))
    }
    pub fn effective(&self, slot: usize) -> Option<&Path> {
        if let Some(Some(path)) = self.staged.get(slot) {
            return path.as_deref();
        }
        self.active(slot)
    }
    /// Validate and queue a KVD mount, or queue an ejection when path is None.
    pub fn stage(&mut self, slot: usize, path: Option<impl AsRef<Path>>) -> Result<(), String> {
        if slot >= MAX_DISKS {
            return Err(format!("Disk slot must be 0..{}", MAX_DISKS - 1));
        }
        let path = match path {
            Some(path) => {
                VirtualDisk::open(path.as_ref()).map_err(|e| format!("Invalid KVD: {e}"))?;
                Some(std::fs::canonicalize(path).map_err(|e| e.to_string())?)
            }
            None => None,
        };
        if let Some(p) = path.as_deref() {
            for other in 0..MAX_DISKS {
                if other != slot && self.effective(other) == Some(p) {
                    return Err(format!("Disk is already assigned to slot {other}"));
                }
            }
        }
        self.staged[slot] = Some(path);
        Ok(())
    }
    /// Called after a confirmed Reset, or once before the initial CPU start.
    /// Failed opens leave both active and staged configurations unchanged.
    pub fn apply(&mut self, controller: &StorageController) -> Result<(), String> {
        let desired = (0..MAX_DISKS)
            .map(|i| self.effective(i).map(Path::to_path_buf))
            .collect::<Vec<_>>();
        let disks = desired
            .iter()
            .map(|path| {
                path.as_ref()
                    .map(|p| VirtualDisk::open(p).map_err(|e| format!("{}: {e}", p.display())))
                    .transpose()
            })
            .collect::<Result<Vec<_>, _>>()?;
        controller.replace_disks(disks)?;
        // Slot 0 is the fixed internal disk and is always
        // read-only for the guest; removable slots are writable.
        for slot in 0..MAX_DISKS {
            controller.set_read_only(slot, slot == 0);
        }
        self.active = desired;
        self.staged.fill(None);
        Ok(())
    }
}
