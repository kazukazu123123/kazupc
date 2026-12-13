pub mod controller;
pub mod manager;
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

const MAGIC: &[u8; 4] = b"KVD\0";
const VERSION: u32 = 2;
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
        Self::create_inner(path.as_ref(), bytes, false)
    }

    /// Explicitly replace an existing image. Caller must ensure it is not mounted.
    pub fn overwrite(path: impl AsRef<Path>, bytes: u64) -> io::Result<Self> {
        Self::create_inner(path.as_ref(), bytes, true)
    }

    fn create_inner(path: &Path, bytes: u64, overwrite: bool) -> io::Result<Self> {
        if bytes == 0 || !bytes.is_multiple_of(SECTOR) || bytes.checked_add(HEADER).is_none() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(!overwrite)
            .truncate(overwrite)
            .open(path)?;
        file.write_all(MAGIC)?;
        file.write_all(&VERSION.to_le_bytes())?;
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
        if &header[..4] != MAGIC
            || u32::from_le_bytes(header[4..8].try_into().unwrap()) != VERSION
            || sectors == 0
            || sectors.checked_mul(SECTOR).is_none()
            || block_size != BLOCK
            || len < HEADER
            || !(len - HEADER).is_multiple_of(RECORD)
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
        if !len.is_multiple_of(SECTOR as usize)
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

    /// Install a raw RV64 boot payload using the KCCIOI sector-0 boot record.
    /// The guest entry address must lie inside the loaded payload.
    pub fn install_boot(&mut self, image: &[u8], load: u64, entry: u64) -> io::Result<()> {
        const LIMIT: u64 = 32 * 1024 * 1024;
        const RAM_CEILING: u64 = 64 * 1024 * 1024;
        let len = image.len() as u64;
        let padded = len
            .checked_add(511)
            .map(|n| n / 512 * 512)
            .ok_or(io::ErrorKind::InvalidInput)?;
        let end = load
            .checked_add(padded)
            .ok_or(io::ErrorKind::InvalidInput)?;
        if image.is_empty()
            || len > LIMIT
            || !load.is_multiple_of(4)
            || !entry.is_multiple_of(2)
            || end > RAM_CEILING
            || entry < load
            || entry >= load + len
            || 1 + padded / 512 > self.sectors
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut payload = vec![0; padded as usize];
        payload[..image.len()].copy_from_slice(image);
        // Write data before committing the boot record, so a failed write
        // cannot create a new bootable header pointing to missing payload.
        self.write(1, &payload)?;
        self.flush()?;
        let mut header = [0u8; 512];
        header[..4].copy_from_slice(b"BOOT");
        header[8..16].copy_from_slice(&len.to_le_bytes());
        header[16..24].copy_from_slice(&load.to_le_bytes());
        header[24..32].copy_from_slice(&entry.to_le_bytes());
        header[32..40].copy_from_slice(&1u64.to_le_bytes());
        self.write(0, &header)?;
        self.flush()
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.file.sync_all()
    }
}
