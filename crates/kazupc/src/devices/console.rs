use rsemu_core::{
    BusError,
    space::{MemAttrs, MemOps, MemResult, Region},
};
use std::{
    io::{self, Write},
    sync::Arc,
};

#[derive(Debug)]
pub struct Console;

impl Console {
    pub fn region() -> Region {
        Region::io("console", 1, Arc::new(Self))
    }
}

impl MemOps for Console {
    fn read(&self, offset: u64, dst: &mut [u8], _attrs: MemAttrs) -> MemResult {
        if offset != 0 || dst.len() != 1 {
            return Err(BusError::BadAccess);
        }
        dst.fill(0);
        Ok(())
    }

    fn write(&self, offset: u64, src: &[u8], attrs: MemAttrs) -> MemResult {
        if offset != 0 || src.len() != 1 || attrs.debug {
            return Err(BusError::BadAccess);
        }
        let mut out = io::stdout().lock();
        out.write_all(src).map_err(|_| BusError::BadAccess)?;
        out.flush().map_err(|_| BusError::BadAccess)?;
        Ok(())
    }
}
