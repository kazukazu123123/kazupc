//! A minimal ELF32 (little-endian) loader.
//! Reads a statically linked RISC-V rv32 executable, places each PT_LOAD segment
//! at its virtual address (p_vaddr), and returns the entry point.
//!
//! It does not look at section headers or symbols. It only picks up from the
//! program headers what is needed to run the program: which bytes go where.

use crate::memory::Memory;

pub struct LoadedElf {
    /// Execution start address (e_entry)
    pub entry: u32,
}

/// Helpers to read a u16/u32 from the ELF32 header.
fn u16le(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}
fn u32le(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// Parse the ELF byte sequence and place each PT_LOAD into `mem`.
pub fn load(bytes: &[u8], mem: &mut Memory) -> Result<LoadedElf, String> {
    // --- ELF identification (first 16 bytes) ---
    if bytes.len() < 52 || &bytes[0..4] != b"\x7fELF" {
        return Err("invalid ELF magic".into());
    }
    if bytes[4] != 1 {
        return Err("not ELF32 (64-bit is unsupported)".into());
    }
    if bytes[5] != 1 {
        return Err("not little-endian".into());
    }

    // --- Required fields of the ELF header ---
    let e_entry = u32le(bytes, 24);
    let e_phoff = u32le(bytes, 28) as usize; // offset of the program header table
    let e_phentsize = u16le(bytes, 42) as usize; // size of each entry
    let e_phnum = u16le(bytes, 44) as usize; // number of entries

    // --- Look at each program header ---
    for i in 0..e_phnum {
        let ph = e_phoff + i * e_phentsize;
        let p_type = u32le(bytes, ph);
        if p_type != 1 {
            continue; // ignore anything other than PT_LOAD (=1)
        }
        let p_offset = u32le(bytes, ph + 4) as usize; // offset within the file
        let p_vaddr = u32le(bytes, ph + 8); // virtual address to place it at
        let p_filesz = u32le(bytes, ph + 16) as usize; // size in the file
        let p_memsz = u32le(bytes, ph + 20) as usize; // size in memory (>= filesz)

        // Copy the part present in the file
        let seg = &bytes[p_offset..p_offset + p_filesz];
        mem.load_program(p_vaddr, seg);
        // The filesz < memsz difference (.bss) stays zero (memory is zero-initialized, so this is fine)
        let _ = p_memsz;
    }

    Ok(LoadedElf { entry: e_entry })
}
