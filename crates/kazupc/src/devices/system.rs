use crate::{BusError, Keyboard, MemAttrs, MemOps, MemResult, Mouse};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// System command register values. Reset and stop are latched
/// for the machine loop to act on between CPU slices;
/// suppress-held-input applies synchronously in the write, so
/// the snapshot is exactly the input held at handoff.
pub(crate) const COMMAND_RESET: u32 = 1;
pub(crate) const COMMAND_STOP: u32 = 2;
pub(crate) const COMMAND_SUPPRESS_HELD_INPUT: u32 = 3;

#[derive(Debug, Default)]
pub(crate) struct SystemController {
    command: AtomicU32,
    keyboard: Mutex<Option<Arc<Keyboard>>>,
    mouse: Mutex<Option<Arc<Mouse>>>,
}

impl SystemController {
    pub fn take(&self) -> u32 {
        if self.command.load(Ordering::Acquire) == 0 {
            0
        } else {
            self.command.swap(0, Ordering::AcqRel)
        }
    }

    pub(crate) fn connect_keyboard(&self, keyboard: Arc<Keyboard>) {
        *self.keyboard.lock().unwrap() = Some(keyboard);
    }

    pub(crate) fn connect_mouse(&self, mouse: Arc<Mouse>) {
        *self.mouse.lock().unwrap() = Some(mouse);
    }

    fn suppress_held_input(&self) {
        if let Some(keyboard) = self.keyboard.lock().unwrap().as_ref() {
            keyboard.suppress_held();
        }
        if let Some(mouse) = self.mouse.lock().unwrap().as_ref() {
            mouse.suppress_held();
        }
    }
}

impl MemOps for SystemController {
    fn read(&self, o: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        if o != 0 || d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        d.copy_from_slice(&self.command.load(Ordering::Acquire).to_le_bytes());
        Ok(())
    }

    fn write(&self, o: u64, d: &[u8], _: MemAttrs) -> MemResult {
        if o != 0 || d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        let v = u32::from_le_bytes(d.try_into().unwrap());
        match v {
            COMMAND_RESET | COMMAND_STOP => {
                self.command.store(v, Ordering::Release);
                Ok(())
            }
            // Firmware boot handoff: keys/buttons still held from
            // selecting the boot entry read as released to the
            // guest until physically released and pressed again.
            // Boot proceeds immediately; nothing waits.
            COMMAND_SUPPRESS_HELD_INPUT => {
                self.suppress_held_input();
                Ok(())
            }
            _ => Err(BusError::BadAccess),
        }
    }
}
