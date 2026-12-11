use crate::{BusError, MemAttrs, MemOps, MemResult};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

pub const NVRAM_SIZE: usize = 4096;

fn checksum(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

#[derive(Debug)]
pub struct Nvram {
    path: PathBuf,
    data: Mutex<([u8; NVRAM_SIZE], bool)>,
}

impl Nvram {
    pub fn open(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let path = path.as_ref().to_owned();
        let mut data = [0; NVRAM_SIZE];
        let mut corrupt = false;
        match std::fs::read(&path) {
            Ok(v)
                if v.len() == NVRAM_SIZE + 4
                    && checksum(&v[..NVRAM_SIZE]).to_le_bytes() == v[NVRAM_SIZE..] =>
            {
                data.copy_from_slice(&v[..NVRAM_SIZE])
            }
            Ok(_) => {
                data.fill(0xff);
                corrupt = true;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        Ok(Self {
            path,
            data: Mutex::new((data, corrupt)),
        })
    }
}

impl MemOps for Nvram {
    fn read(&self, o: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        let o = usize::try_from(o).map_err(|_| BusError::BadAccess)?;
        let end = o.checked_add(d.len()).ok_or(BusError::BadAccess)?;
        let data = self.data.lock().unwrap();
        d.copy_from_slice(data.0.get(o..end).ok_or(BusError::BadAccess)?);
        Ok(())
    }

    fn write(&self, o: u64, d: &[u8], _: MemAttrs) -> MemResult {
        let o = usize::try_from(o).map_err(|_| BusError::BadAccess)?;
        let end = o.checked_add(d.len()).ok_or(BusError::BadAccess)?;
        let mut data = self.data.lock().unwrap();
        if end > NVRAM_SIZE {
            return Err(BusError::BadAccess);
        }
        let mut next = if data.1 { [0; NVRAM_SIZE] } else { data.0 };
        next[o..end].copy_from_slice(d);
        if !data.1 && next == data.0 {
            return Ok(());
        }
        let tmp = self.path.with_extension("nvram.tmp");
        let result = (|| -> std::io::Result<()> {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(&next)?;
            f.write_all(&checksum(&next).to_le_bytes())?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp, &self.path)
        })();
        if result.is_err() {
            return Err(BusError::BadAccess);
        }
        *data = (next, false);
        Ok(())
    }
}
