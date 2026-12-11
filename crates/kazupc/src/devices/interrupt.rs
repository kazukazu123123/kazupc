use crate::{BusError, MemAttrs, MemOps, MemResult};
use std::sync::{Condvar, Mutex};

#[derive(Debug, Default)]
pub struct InterruptSignal {
    pending: Mutex<u32>,
    wake: Condvar,
}

impl InterruptSignal {
    pub(crate) fn reset(&self) {
        *self.pending.lock().unwrap() = 0;
    }

    pub(crate) fn notify(&self, bit: u32) {
        *self.pending.lock().unwrap() |= bit;
        self.wake.notify_all();
    }

    pub(crate) fn clear(&self, bit: u32) {
        *self.pending.lock().unwrap() &= !bit;
    }

    pub(crate) fn pending(&self) -> bool {
        *self.pending.lock().unwrap() != 0
    }

    pub(crate) fn wait(&self, duration: std::time::Duration) {
        let p = self.pending.lock().unwrap();
        let _guard = self
            .wake
            .wait_timeout_while(p, duration, |p| *p == 0)
            .unwrap();
    }
}

impl MemOps for InterruptSignal {
    fn read(&self, o: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        if o != 0 || d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        d.copy_from_slice(&self.pending.lock().unwrap().to_le_bytes());
        Ok(())
    }

    fn write(&self, o: u64, d: &[u8], _: MemAttrs) -> MemResult {
        if o != 4 || d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        *self.pending.lock().unwrap() &= !u32::from_le_bytes(d.try_into().unwrap());
        Ok(())
    }
}
