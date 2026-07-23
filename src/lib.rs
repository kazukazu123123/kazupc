//! kazucpu - a minimal RISC-V (RV32IMFDC) CPU emulator, exposed as a library
//! so both the CLI (src/main.rs) and the GUI (src/bin/gui.rs) can share it.

pub mod compressed;
pub mod cpu;
pub mod disasm;
pub mod elf;
pub mod fpu;
pub mod instruction;
pub mod memory;
pub mod syscall;
