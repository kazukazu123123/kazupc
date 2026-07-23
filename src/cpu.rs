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
    /// When true, system-call output is appended to `out` instead of being
    /// written to the host's stdout/stderr (used by the GUI to show a console).
    pub capture: bool,
    /// Captured output (only used when `capture` is true).
    pub out: String,
}

impl Cpu {
    pub fn new(mem: Memory, entry: u32) -> Self {
        Cpu {
            regs: [0; 32],
            fregs: [0; 32],
            pc: entry,
            mem,
            trace: false,
            capture: false,
            out: String::new(),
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
    pub fn fetch(&self, pc: u32) -> (u32, u32) {
        let low = self.mem.load16(pc);
        if low & 0x3 != 0x3 {
            (compressed::decompress(low, pc), 2) // compressed -> expand to 32-bit
        } else {
            (self.mem.load32(pc), 4)
        }
    }

    /// Advance by one instruction, returning `Some(exit_code)` if the program
    /// halted (via ecall exit, ebreak, or a return to the sentinel), else `None`.
    /// This is the single-step primitive shared by `run` and the GUI.
    pub fn step_once(&mut self) -> Option<i32> {
        if self.pc == RETURN_MAGIC {
            return Some(self.read_reg(10) as i32); // a0
        }
        match self.step() {
            Trap::Halt(code) => Some(code),
            Trap::Continue => None,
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
                let pc = self.pc;
                let (word, _len) = self.fetch(pc);
                let before = self.regs;
                let before_f = self.fregs;
                // Step without re-fetching: advance pc and execute directly.
                let raw_low = self.mem.load16(pc);
                let len = if raw_low & 0x3 != 0x3 { 2 } else { 4 };
                self.pc = pc.wrapping_add(len);
                let trap = instruction::execute(self, word, pc, len);
                self.print_trace(pc, word, &before, &before_f);
                if let Trap::Halt(code) = trap {
                    return code;
                }
            } else if let Trap::Halt(code) = self.step() {
                return code;
            }
        }
    }

    /// Print one trace line to stderr: address, disassembly, and the effect
    /// (integer or float register change, or a memory store). Trace goes to
    /// stderr so program stdout stays clean.
    fn print_trace(&self, pc: u32, word: u32, before: &[u32; 32], before_f: &[u64; 32]) {
        let mut effect = String::new();

        // Integer register change (x0 never changes).
        for i in 1..32 {
            if self.regs[i] != before[i] {
                effect = format!("{}={:#x}", crate::disasm::reg_name(i as u32), self.regs[i]);
                break;
            }
        }
        // Float register change (shown as f<N>, with the decoded double value).
        if effect.is_empty() {
            for i in 0..32 {
                if self.fregs[i] != before_f[i] {
                    effect = format!("f{i}={}", f64::from_bits(self.fregs[i]));
                    break;
                }
            }
        }
        // Memory store: recompute the effective address and read back the value.
        if effect.is_empty() {
            effect = self.store_effect(word);
        }

        eprintln!("{pc:#010x}: {:<24} {}", crate::disasm::disasm(word, pc), effect);
    }

    /// If `word` is a store (integer SB/SH/SW or float FSW/FSD), return a
    /// "[addr]=value" description; otherwise an empty string. Stores do not
    /// modify registers, so the base register still holds the pre-store value.
    fn store_effect(&self, word: u32) -> String {
        let opcode = word & 0x7f;
        let funct3 = (word >> 12) & 0x7;
        let rs1 = (word >> 15) & 0x1f;
        let imm = {
            let raw = ((word >> 25) << 5) | ((word >> 7) & 0x1f);
            ((raw << 20) as i32 >> 20) as u32 // sign-extend 12 bits
        };
        let addr = self.read_reg(rs1).wrapping_add(imm);
        match (opcode, funct3) {
            (0x23, 0x0) => format!("[{addr:#x}]={:#x}", self.mem.load8(addr)),
            (0x23, 0x1) => format!("[{addr:#x}]={:#x}", self.mem.load16(addr)),
            (0x23, 0x2) => format!("[{addr:#x}]={:#x}", self.mem.load32(addr)),
            (0x27, 0x2) => format!("[{addr:#x}]={}", f32::from_bits(self.mem.load32(addr))),
            (0x27, 0x3) => {
                let lo = self.mem.load32(addr) as u64;
                let hi = self.mem.load32(addr + 4) as u64;
                format!("[{addr:#x}]={}", f64::from_bits(lo | (hi << 32)))
            }
            _ => String::new(),
        }
    }
}
