//! kazucpu — a minimal RISC-V (RV32IMFDC) CPU emulator.
//!
//! Usage:
//!   cargo run -- path/to.elf   ... load and run a RISC-V rv32 ELF
//!
//! The ELF is expected to be statically linked with main as the direct entry
//! point, without crt/libc. When main returns, its return value (a0) is used as
//! the exit code and the emulator stops.
//! See SYSCALL.md for the system call ABI.

mod compressed;
mod cpu;
mod disasm;
mod elf;
mod fpu;
mod instruction;
mod memory;
mod syscall;

use cpu::{Cpu, RETURN_MAGIC};
use memory::Memory;

/// Memory size (16MB). Enough to hold the ELF load target and the stack.
const MEM_SIZE: usize = 16 * 1024 * 1024;
/// Initial stack pointer value (a little inside the end of memory, 16-byte aligned).
const STACK_TOP: u32 = (MEM_SIZE as u32 - 16) & !0xf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let prog = args.first().map(String::as_str).unwrap_or("kazucpu");

    // Options: --trace enables a per-instruction disassembly trace on stderr.
    // The first non-flag argument is the ELF path (required).
    let trace = args.iter().any(|a| a == "--trace");
    let path = match args.iter().skip(1).find(|a| !a.starts_with("--")) {
        Some(p) => p,
        None => {
            eprintln!("usage: {prog} [--trace] <program.elf>");
            std::process::exit(2);
        }
    };

    let mut mem = Memory::new(MEM_SIZE);
    let bytes = std::fs::read(path).expect("cannot read ELF file");
    let loaded = elf::load(&bytes, &mut mem).expect("failed to parse ELF");
    println!("=== kazucpu: running {path} (entry={:#010x}) ===", loaded.entry);

    let mut cpu = Cpu::new(mem, loaded.entry);
    cpu.trace = trace;
    // Set up the execution environment: stack pointer (sp=x2) and return address (ra=x1).
    cpu.write_reg(2, STACK_TOP);
    cpu.write_reg(1, RETURN_MAGIC);

    let code = cpu.run();
    println!("=== finished (exit code {code}) ===");
}
