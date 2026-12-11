use rsemu_core::space::{RamStore, Region};
use std::sync::Arc;

pub struct Ram {
    store: Arc<RamStore>,
}

impl Ram {
    pub fn new(size: u64) -> Result<Self, String> {
        Ok(Self {
            store: Arc::new(RamStore::try_new(size).map_err(|e| format!("{e:?}"))?),
        })
    }

    pub(crate) fn store(&self) -> Arc<RamStore> {
        Arc::clone(&self.store)
    }

    pub fn region(&self) -> Region {
        Region::ram("ram", Arc::clone(&self.store))
    }
}
