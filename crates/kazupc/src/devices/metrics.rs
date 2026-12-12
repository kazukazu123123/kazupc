use crate::{BusError, MemAttrs, MemOps, MemResult};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Default)]
pub struct Metrics {
    /// Average busy percent in basis points (10000 = 100%):
    /// runnable share, executing plus speed-limit wait,
    /// excluding WFI.
    pub busy: AtomicU64,
    pub ram: AtomicU64,
}

impl MemOps for Metrics {
    fn read(&self, o: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        let v = match o {
            0 => self.busy.load(Ordering::Relaxed),
            8 => self.ram.load(Ordering::Relaxed),
            _ => return Err(BusError::BadAccess),
        };
        if d.len() != 8 {
            return Err(BusError::BadAccess);
        }
        d.copy_from_slice(&v.to_le_bytes());
        Ok(())
    }

    fn write(&self, _: u64, _: &[u8], _: MemAttrs) -> MemResult {
        Err(BusError::BadAccess)
    }
}
