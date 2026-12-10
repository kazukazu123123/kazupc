pub mod controller;
pub mod manager;
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

const MAGIC: &[u8; 8] = b"KAZUKVD2";
const BLOCK_MAGIC: &[u8; 8] = b"KZBLOCK2";
const HEADER: u64 = 4096;
const SECTOR: u64 = 512;
const BLOCK: u64 = 64 * 1024;
const RECORD: u64 = 16 + BLOCK;

/// An append-only, dynamically allocated KVD v2 block disk.
///
/// Each allocated 64 KiB block occupies one record in the backing file.
/// Unallocated blocks read as zero. The in-memory index is rebuilt from
/// validated record headers when a disk is opened.
#[derive(Debug)]
pub struct VirtualDisk {
    file: File,
    sectors: u64,
    blocks: BTreeMap<u64, u64>,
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
        file.write_all(&BLOCK.to_le_bytes())?;
        file.set_len(HEADER)?;
        file.sync_all()?;
        Ok(Self {
            file,
            sectors: bytes / SECTOR,
            blocks: BTreeMap::new(),
        })
    }

    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut file = OpenOptions::new().read(true).write(true).open(path)?;
        let mut header = [0; 24];
        file.read_exact(&mut header)?;
        let sectors = u64::from_le_bytes(header[8..16].try_into().unwrap());
        let block_size = u64::from_le_bytes(header[16..24].try_into().unwrap());
        let len = file.metadata()?.len();
        if &header[..8] != MAGIC
            || sectors == 0
            || sectors.checked_mul(SECTOR).is_none()
            || block_size != BLOCK
            || len < HEADER
            || (len - HEADER) % RECORD != 0
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let max_block = ((sectors - 1) * SECTOR) / BLOCK;
        let mut blocks = BTreeMap::new();
        let mut position = HEADER;
        while position < len {
            file.seek(SeekFrom::Start(position))?;
            let mut record = [0; 16];
            file.read_exact(&mut record)?;
            let index = u64::from_le_bytes(record[8..16].try_into().unwrap());
            if &record[..8] != BLOCK_MAGIC
                || index > max_block
                || blocks.insert(index, position + 16).is_some()
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            position += RECORD;
        }
        Ok(Self {
            file,
            sectors,
            blocks,
        })
    }

    pub fn sectors(&self) -> u64 {
        self.sectors
    }

    pub fn allocated_blocks(&self) -> usize {
        self.blocks.len()
    }

    fn check(&self, lba: u64, len: usize) -> io::Result<u64> {
        if len % SECTOR as usize != 0
            || lba
                .checked_add(len as u64 / SECTOR)
                .is_none_or(|end| end > self.sectors)
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(lba * SECTOR)
    }

    pub fn read(&mut self, lba: u64, buf: &mut [u8]) -> io::Result<()> {
        let mut offset = self.check(lba, buf.len())?;
        buf.fill(0);
        for chunk in buf.chunks_mut(BLOCK as usize) {
            // Chunk boundaries must also account for a non-aligned starting LBA.
            let mut remaining = chunk;
            while !remaining.is_empty() {
                let index = offset / BLOCK;
                let in_block = offset % BLOCK;
                let n = remaining.len().min((BLOCK - in_block) as usize);
                if let Some(&start) = self.blocks.get(&index) {
                    self.file.seek(SeekFrom::Start(start + in_block))?;
                    self.file.read_exact(&mut remaining[..n])?;
                }
                remaining = &mut remaining[n..];
                offset += n as u64;
            }
        }
        Ok(())
    }

    pub fn write(&mut self, lba: u64, buf: &[u8]) -> io::Result<()> {
        let mut offset = self.check(lba, buf.len())?;
        let mut remaining = buf;
        while !remaining.is_empty() {
            let index = offset / BLOCK;
            let in_block = offset % BLOCK;
            let n = remaining.len().min((BLOCK - in_block) as usize);
            let start = if let Some(&start) = self.blocks.get(&index) {
                start
            } else {
                let position = self.file.seek(SeekFrom::End(0))?;
                let end = position
                    .checked_add(RECORD)
                    .ok_or(io::ErrorKind::InvalidInput)?;
                self.file.write_all(BLOCK_MAGIC)?;
                self.file.write_all(&index.to_le_bytes())?;
                self.file.set_len(end)?;
                self.blocks.insert(index, position + 16);
                position + 16
            };
            self.file.seek(SeekFrom::Start(start + in_block))?;
            self.file.write_all(&remaining[..n])?;
            remaining = &remaining[n..];
            offset += n as u64;
        }
        Ok(())
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.file.sync_all()
    }
}
