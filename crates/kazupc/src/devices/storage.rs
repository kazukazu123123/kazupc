use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};
const MAGIC: &[u8; 8] = b"KAZUKVD1";
const HEADER: u64 = 4096;
const SECTOR: u64 = 512;
pub struct VirtualDisk {
    file: File,
    sectors: u64,
}
impl VirtualDisk {
    pub fn create(path: impl AsRef<Path>, bytes: u64) -> io::Result<Self> {
        if bytes == 0 || bytes % SECTOR != 0 || bytes.checked_add(HEADER).is_none() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(path)?;
        file.write_all(MAGIC)?;
        file.write_all(&(bytes / SECTOR).to_le_bytes())?;
        file.set_len(HEADER)?;
        file.sync_all()?;
        Ok(Self {
            file,
            sectors: bytes / SECTOR,
        })
    }
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut file = OpenOptions::new().read(true).write(true).open(path)?;
        let mut header = [0; 16];
        file.read_exact(&mut header)?;
        let sectors = u64::from_le_bytes(header[8..].try_into().unwrap());
        let len = file.metadata()?.len();
        if &header[..8] != MAGIC
            || sectors == 0
            || sectors
                .checked_mul(SECTOR)
                .and_then(|n| n.checked_add(HEADER))
                .is_none_or(|n| len > n)
            || len < HEADER
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self { file, sectors })
    }
    pub fn sectors(&self) -> u64 {
        self.sectors
    }
    fn offset(&self, lba: u64, len: usize) -> io::Result<u64> {
        if len % 512 != 0
            || lba
                .checked_add(len as u64 / SECTOR)
                .is_none_or(|end| end > self.sectors)
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(HEADER + lba * SECTOR)
    }
    pub fn read(&mut self, lba: u64, buf: &mut [u8]) -> io::Result<()> {
        let offset = self.offset(lba, buf.len())?;
        self.file.seek(SeekFrom::Start(offset))?;
        buf.fill(0);
        let mut n = 0;
        while n < buf.len() {
            let k = self.file.read(&mut buf[n..])?;
            if k == 0 {
                break;
            }
            n += k;
        }
        Ok(())
    }
    pub fn write(&mut self, lba: u64, buf: &[u8]) -> io::Result<()> {
        let offset = self.offset(lba, buf.len())?;
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.write_all(buf)
    }
    pub fn flush(&mut self) -> io::Result<()> {
        self.file.sync_all()
    }
}
