//! The CPU core. It holds 32 registers and a program counter (PC),
//! and runs fetch -> decode/execute one instruction at a time.

use crate::compressed;
use crate::instruction;
use crate::memory::Memory;

/// A sentinel return address. It poses as main's caller, so a `ret` to here
/// is treated as program termination (this lets us run main directly without
/// linking crt/libc). It is not a real address, so it is never fetched.
pub const RETURN_MAGIC: u32 = 0xffff_0000;

/// The result of executing one instruction: what to do next.
pub enum Trap {
    /// Continue (the normal case).
    Continue,
    /// Halt caused by an ecall. Carries the exit code.
    Halt(i32),
}

pub struct Cpu {
    /// Integer registers x0..x31. x0 is always zero.
    pub regs: [u32; 32],
    /// Floating-point registers f0..f31 (F/D extension).
    /// They are 64 bits wide (double precision). Single-precision values are
    /// stored with the upper 32 bits set to all ones (NaN-boxing).
    pub fregs: [u64; 32],
    /// The program counter.
    pub pc: u32,
    /// Main memory.
    pub mem: Memory,
    /// When true, print a disassembly trace line per instruction (to stderr).
    pub trace: bool,
}

impl Cpu {
    pub fn new(mem: Memory, entry: u32) -> Self {
        Cpu {
            regs: [0; 32],
            fregs: [0; 32],
            pc: entry,
            mem,
            trace: false,
        }
    }

    // --- Floating-point register accessors ---

    /// Read as double precision (D).
    #[inline]
    pub fn read_f64(&self, i: u32) -> f64 {
        f64::from_bits(self.fregs[i as usize])
    }
    /// Write as double precision (D).
    #[inline]
    pub fn write_f64(&mut self, i: u32, v: f64) {
        self.fregs[i as usize] = v.to_bits();
    }
    /// Read as single precision (S). Treats the lower 32 bits as an f32.
    #[inline]
    pub fn read_f32(&self, i: u32) -> f32 {
        f32::from_bits(self.fregs[i as usize] as u32)
    }
    /// Write as single precision (S). Sets the upper 32 bits to all ones (NaN-boxing).
    #[inline]
    pub fn write_f32(&mut self, i: u32, v: f32) {
        self.fregs[i as usize] = 0xffff_ffff_0000_0000 | v.to_bits() as u64;
    }

    /// Register read. x0 is always 0.
    #[inline]
    pub fn read_reg(&self, i: u32) -> u32 {
        self.regs[i as usize]
    }

    /// Register write. Writes to x0 are ignored (it is always zero).
    #[inline]
    pub fn write_reg(&mut self, i: u32, val: u32) {
        if i != 0 {
            self.regs[i as usize] = val;
        }
    }

    /// Fetch the instruction at `pc`, returning the (possibly expanded) 32-bit
    /// word and its length in bytes (4 for full, 2 for compressed). Pure: no
    /// state is changed, so it is also usable for tracing.
    ///
    /// In RISC-V, if the lower 2 bits are `11` it is a 32-bit instruction,
    /// otherwise it is a 16-bit instruction (C extension). A 16-bit instruction
    /// is expanded into an equivalent 32-bit one before being passed to the executor.
    fn fetch(&self, pc: u32) -> (u32, u32) {
        let low = self.mem.load16(pc);
        if low & 0x3 != 0x3 {
            (compressed::decompress(low, pc), 2) // compressed -> expand to 32-bit
        } else {
            (self.mem.load32(pc), 4)
        }
    }

    /// Advance by exactly one instruction.
    pub fn step(&mut self) -> Trap {
        let pc = self.pc;
        let (word, len) = self.fetch(pc);
        // By default, move to the next instruction. Branch/jump instructions overwrite pc inside execute.
        self.pc = pc.wrapping_add(len);
        instruction::execute(self, word, pc, len)
    }

    /// Run until halted. Returns the exit code.
    pub fn run(&mut self) -> i32 {
        loop {
            // When main returns to its caller (reaches the sentinel), exit with a0 as the exit code.
            if self.pc == RETURN_MAGIC {
                return self.read_reg(10) as i32; // a0
            }
            if self.trace {
                // Snapshot before executing so we can report which register changed.
                let pc = self.pc;
                let (word, _len) = self.fetch(pc);
                let before = self.regs;
                let trap = self.step();
                self.print_trace(pc, word, &before);
                if let Trap::Halt(code) = trap {
                    return code;
                }
            } else if let Trap::Halt(code) = self.step() {
                return code;
            }
        }
    }

    /// Print one trace line to stderr: address, disassembly, and any integer
    /// register change. Trace goes to stderr so program stdout stays clean.
    fn print_trace(&self, pc: u32, word: u32, before: &[u32; 32]) {
        // Find the first integer register whose value changed (x0 never does).
        let mut change = String::new();
        for i in 1..32 {
            if self.regs[i] != before[i] {
                change = format!("{}={:#x}", crate::disasm::reg_name(i as u32), self.regs[i]);
                break;
            }
        }
        eprintln!("{pc:#010x}: {:<24} {}", crate::disasm::disasm(word, pc), change);
    }
}
