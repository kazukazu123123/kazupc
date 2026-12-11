use crate::{BusError, MemAttrs, MemOps, MemResult};
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Debug, Default)]
pub(crate) struct SystemController(AtomicU32);

impl SystemController {
    pub fn take(&self) -> u32 {
        self.0.swap(0, Ordering::AcqRel)
    }
}

impl MemOps for SystemController {
    fn read(&self, o: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        if o != 0 || d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        d.copy_from_slice(&self.0.load(Ordering::Acquire).to_le_bytes());
        Ok(())
    }

    fn write(&self, o: u64, d: &[u8], _: MemAttrs) -> MemResult {
        if o != 0 || d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        let v = u32::from_le_bytes(d.try_into().unwrap());
        if v != 1 && v != 2 {
            return Err(BusError::BadAccess);
        }
        self.0.store(v, Ordering::Release);
        Ok(())
    }
}
