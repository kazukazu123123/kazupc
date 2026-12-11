use crate::InterruptSignal;
use crate::{BusError, MemAttrs, MemOps, MemResult};
use std::sync::{Arc, Mutex};

#[derive(Debug, Default)]
pub struct Mouse {
    state: Mutex<[i32; 9]>,
    signal: Mutex<Option<Arc<InterruptSignal>>>,
}

impl Mouse {
    pub(crate) fn reset(&self) {
        *self.state.lock().unwrap() = [0; 9];
    }

    /// Park the pointer at the display center without raising an
    /// interrupt. Used at machine construction and on reset, so
    /// firmware and guests start from the same cursor position.
    pub(crate) fn center(&self, x: i32, y: i32) {
        let mut s = self.state.lock().unwrap();
        s[0] = x;
        s[1] = y;
        s[4] = 0;
    }

    pub(crate) fn connect_interrupt(&self, signal: Arc<InterruptSignal>) {
        *self.signal.lock().unwrap() = Some(signal);
    }

    fn notify(&self) {
        if let Some(s) = self.signal.lock().unwrap().as_ref() {
            s.notify(1);
        }
    }

    pub fn position(&self, x: i32, y: i32, display: i32) {
        let mut s = self.state.lock().unwrap();
        if s[5] != 0 {
            return;
        }
        s[0] = x;
        s[1] = y;
        s[4] = display;
        self.notify();
    }

    pub fn relative_mode(&self) -> bool {
        self.state.lock().unwrap()[5] == 1
    }

    pub fn captured(&self) -> bool {
        self.state.lock().unwrap()[8] != 0
    }

    pub fn set_captured(&self, captured: bool) {
        let mut s = self.state.lock().unwrap();
        let v = (captured && s[5] == 1) as i32;
        if s[8] != v {
            s[8] = v;
            s[6] = 0;
            s[7] = 0;
            s[2] = 0;
            self.notify();
        }
    }

    pub fn motion(&self, dx: i32, dy: i32) {
        let mut s = self.state.lock().unwrap();
        if s[5] != 1 || s[8] == 0 {
            return;
        }
        s[6] = s[6].saturating_add(dx);
        s[7] = s[7].saturating_add(dy);
        self.notify();
    }

    pub fn button(&self, bit: u32, down: bool) {
        if bit > 1 {
            return;
        }
        let mut s = self.state.lock().unwrap();
        if down {
            s[2] |= 1 << bit;
        } else {
            s[2] &= !(1 << bit);
        }
        self.notify();
    }

    pub fn wheel(&self, delta: i32) {
        let mut s = self.state.lock().unwrap();
        s[3] = s[3].saturating_add(delta);
        self.notify();
    }

    pub fn release(&self) {
        self.state.lock().unwrap()[2] = 0;
        self.notify();
    }
}

impl MemOps for Mouse {
    fn read(&self, o: u64, d: &mut [u8], a: MemAttrs) -> MemResult {
        if o % 4 != 0 || o >= 36 || d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        let mut s = self.state.lock().unwrap();
        let i = (o / 4) as usize;
        d.copy_from_slice(&s[i].to_le_bytes());
        if matches!(i, 3 | 6 | 7) && !a.debug {
            s[i] = 0;
        }
        Ok(())
    }

    fn write(&self, o: u64, d: &[u8], _: MemAttrs) -> MemResult {
        if o != 20 || d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        let mode = u32::from_le_bytes(d.try_into().unwrap());
        if mode > 1 {
            return Err(BusError::BadAccess);
        }
        let mut s = self.state.lock().unwrap();
        if s[5] != mode as i32 {
            s[5] = mode as i32;
            s[6] = 0;
            s[7] = 0;
            s[8] = 0;
            s[2] = 0;
            s[3] = 0;
            self.notify();
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct Keyboard {
    keys: Mutex<[u32; 8]>,
    signal: Mutex<Option<Arc<InterruptSignal>>>,
}

impl Keyboard {
    pub(crate) fn reset(&self) {
        *self.keys.lock().unwrap() = [0; 8];
    }

    pub(crate) fn connect_interrupt(&self, signal: Arc<InterruptSignal>) {
        *self.signal.lock().unwrap() = Some(signal);
    }

    fn notify(&self) {
        if let Some(s) = self.signal.lock().unwrap().as_ref() {
            s.notify(2);
        }
    }

    pub fn key(&self, code: u8, down: bool) {
        let mut k = self.keys.lock().unwrap();
        let i = code as usize / 32;
        let b = 1u32 << (code % 32);
        if down {
            k[i] |= b;
        } else {
            k[i] &= !b;
        }
        self.notify();
    }

    pub fn release(&self) {
        *self.keys.lock().unwrap() = [0; 8];
        self.notify();
    }
}

impl MemOps for Keyboard {
    fn read(&self, o: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        if o % 4 != 0 || o >= 32 || d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        d.copy_from_slice(&self.keys.lock().unwrap()[(o / 4) as usize].to_le_bytes());
        Ok(())
    }

    fn write(&self, _: u64, _: &[u8], _: MemAttrs) -> MemResult {
        Err(BusError::BadAccess)
    }
}
