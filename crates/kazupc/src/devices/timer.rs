use crate::{BusError, MemAttrs, MemOps, MemResult};
use std::{sync::Mutex, time::Instant};

#[derive(Debug)]
pub struct Timer {
    start: Mutex<Instant>,
    compare: Mutex<u64>,
}

impl Default for Timer {
    fn default() -> Self {
        Self {
            start: Mutex::new(Instant::now()),
            compare: Mutex::new(u64::MAX),
        }
    }
}

impl Timer {
    pub(crate) fn reset(&self) {
        *self.start.lock().unwrap() = Instant::now();
        *self.compare.lock().unwrap() = u64::MAX;
    }

    pub(crate) fn now(&self) -> u64 {
        self.start
            .lock()
            .unwrap()
            .elapsed()
            .as_micros()
            .min(u64::MAX as u128) as u64
    }

    pub(crate) fn remaining(&self) -> u64 {
        self.compare.lock().unwrap().saturating_sub(self.now())
    }
}

impl MemOps for Timer {
    fn read(&self, o: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        let v = match o {
            0 => self.now(),
            8 => *self.compare.lock().unwrap(),
            _ => return Err(BusError::BadAccess),
        };
        if d.len() != 8 {
            return Err(BusError::BadAccess);
        }
        d.copy_from_slice(&v.to_le_bytes());
        Ok(())
    }

    fn write(&self, o: u64, d: &[u8], _: MemAttrs) -> MemResult {
        if o != 8 || d.len() != 8 {
            return Err(BusError::BadAccess);
        }
        *self.compare.lock().unwrap() = u64::from_le_bytes(d.try_into().unwrap());
        Ok(())
    }
}
