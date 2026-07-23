//! The core of the F (single precision) / D (double precision) extensions.
//!
//! Simplifying notes (a simple implementation for learning):
//!   - The rounding mode (rm) is ignored; we rely on Rust's default (round to nearest, ties to even).
//!   - Exception flags (fcsr) are not updated.
//!   - NaN handling is left to Rust's native floats (this differs in the details
//!     from RISC-V's canonical NaN and its NaN->INT_MAX rule on integer conversion).
//! The arithmetic itself is correct, and ordinary numeric computation works fine.

use crate::cpu::{Cpu, Trap};

/// Execute floating-point instructions (load/store/arithmetic/FMA).
/// The opcode passed in has already been distinguished by the caller (instruction.rs).
pub fn execute(cpu: &mut Cpu, inst: u32, pc: u32, opcode: u32) -> Trap {
    let rd = (inst >> 7) & 0x1f;
    let funct3 = (inst >> 12) & 0x7;
    let rs1 = (inst >> 15) & 0x1f;
    let rs2 = (inst >> 20) & 0x1f;
    let funct7 = (inst >> 25) & 0x7f;

    match opcode {
        // FLW / FLD: floating-point load
        0x07 => {
            let imm = sext12(inst >> 20);
            let addr = cpu.read_reg(rs1).wrapping_add(imm);
            match funct3 {
                0x2 => cpu.write_f32(rd, f32::from_bits(cpu.mem.load32(addr))), // FLW
                0x3 => {
                    let lo = cpu.mem.load32(addr) as u64;
                    let hi = cpu.mem.load32(addr + 4) as u64;
                    cpu.fregs[rd as usize] = lo | (hi << 32); // FLD
                }
                _ => warn(pc, inst),
            }
        }
        // FSW / FSD: floating-point store
        0x27 => {
            let imm = sext_s(inst);
            let addr = cpu.read_reg(rs1).wrapping_add(imm);
            match funct3 {
                0x2 => cpu.mem.store32(addr, cpu.read_f32(rs2).to_bits()), // FSW
                0x3 => {
                    let bits = cpu.fregs[rs2 as usize];
                    cpu.mem.store32(addr, bits as u32);
                    cpu.mem.store32(addr + 4, (bits >> 32) as u32); // FSD
                }
                _ => warn(pc, inst),
            }
        }
        // Fused multiply-add: FMADD/FMSUB/FNMSUB/FNMADD
        0x43 | 0x47 | 0x4b | 0x4f => {
            let rs3 = funct7 >> 2;
            let is_double = (funct7 & 0x3) == 1;
            if is_double {
                let (a, b, c) = (cpu.read_f64(rs1), cpu.read_f64(rs2), cpu.read_f64(rs3));
                cpu.write_f64(rd, fma(opcode, a, b, c));
            } else {
                let (a, b, c) = (cpu.read_f32(rs1), cpu.read_f32(rs2), cpu.read_f32(rs3));
                cpu.write_f32(rd, fma(opcode, a as f64, b as f64, c as f64) as f32);
            }
        }
        // OP-FP: unary/binary arithmetic, comparison, conversion, move
        0x53 => op_fp(cpu, inst, pc, rd, funct3, rs1, rs2, funct7),
        _ => warn(pc, inst),
    }
    Trap::Continue
}

/// Fused multiply-add per opcode (the a*b +/- c family).
fn fma(opcode: u32, a: f64, b: f64, c: f64) -> f64 {
    match opcode {
        0x43 => a.mul_add(b, c),   // FMADD:  a*b + c
        0x47 => a.mul_add(b, -c),  // FMSUB:  a*b - c
        0x4b => (-a).mul_add(b, c), // FNMSUB: -(a*b) + c
        _ => (-a).mul_add(b, -c),  // FNMADD: -(a*b) - c
    }
}

/// The body of OP-FP (opcode 0x53). The upper 5 bits of funct7 select the operation, the lower 2 bits the precision.
#[allow(clippy::too_many_arguments)]
fn op_fp(cpu: &mut Cpu, inst: u32, pc: u32, rd: u32, funct3: u32, rs1: u32, rs2: u32, funct7: u32) {
    let is_double = (funct7 & 0x3) == 1;
    let op5 = funct7 >> 2;

    // Wrap binary arithmetic in a closure so S/D are handled by the same branch.
    macro_rules! bin {
        ($f:expr) => {{
            if is_double {
                let r = ($f)(cpu.read_f64(rs1), cpu.read_f64(rs2));
                cpu.write_f64(rd, r);
            } else {
                let r = ($f)(cpu.read_f32(rs1) as f64, cpu.read_f32(rs2) as f64);
                cpu.write_f32(rd, r as f32);
            }
        }};
    }

    match op5 {
        0x00 => bin!(|a: f64, b: f64| a + b), // FADD
        0x01 => bin!(|a: f64, b: f64| a - b), // FSUB
        0x02 => bin!(|a: f64, b: f64| a * b), // FMUL
        0x03 => bin!(|a: f64, b: f64| a / b), // FDIV
        0x0b => {
            // FSQRT (rs2==0)
            if is_double {
                cpu.write_f64(rd, cpu.read_f64(rs1).sqrt());
            } else {
                cpu.write_f32(rd, cpu.read_f32(rs1).sqrt());
            }
        }
        0x04 => sign_inject(cpu, rd, rs1, rs2, funct3, is_double), // FSGNJ[N/X]
        0x05 => {
            // FMIN (funct3=0) / FMAX (funct3=1)
            let is_min = funct3 == 0;
            if is_double {
                let (a, b) = (cpu.read_f64(rs1), cpu.read_f64(rs2));
                cpu.write_f64(rd, if is_min { a.min(b) } else { a.max(b) });
            } else {
                let (a, b) = (cpu.read_f32(rs1), cpu.read_f32(rs2));
                cpu.write_f32(rd, if is_min { a.min(b) } else { a.max(b) });
            }
        }
        0x14 => {
            // Comparison FEQ(2)/FLT(1)/FLE(0). The result goes to an integer register.
            let r = if is_double {
                let (a, b) = (cpu.read_f64(rs1), cpu.read_f64(rs2));
                match funct3 {
                    0x2 => a == b,
                    0x1 => a < b,
                    _ => a <= b,
                }
            } else {
                let (a, b) = (cpu.read_f32(rs1), cpu.read_f32(rs2));
                match funct3 {
                    0x2 => a == b,
                    0x1 => a < b,
                    _ => a <= b,
                }
            };
            cpu.write_reg(rd, r as u32);
        }
        0x18 => {
            // Float -> integer. rs2: 0=signed (W), 1=unsigned (WU).
            let f = if is_double { cpu.read_f64(rs1) } else { cpu.read_f32(rs1) as f64 };
            let v = if rs2 == 0 { f as i32 as u32 } else { f as u32 };
            cpu.write_reg(rd, v);
        }
        0x1a => {
            // Integer -> float. rs2: 0=signed, 1=unsigned.
            let x = cpu.read_reg(rs1);
            let f = if rs2 == 0 { x as i32 as f64 } else { x as f64 };
            if is_double {
                cpu.write_f64(rd, f);
            } else {
                cpu.write_f32(rd, f as f32);
            }
        }
        0x08 => {
            // Precision conversion FCVT.S.D / FCVT.D.S (rs2 indicates the source precision)
            if is_double {
                // FCVT.D.S: single -> double
                cpu.write_f64(rd, cpu.read_f32(rs1) as f64);
            } else {
                // FCVT.S.D: double -> single
                cpu.write_f32(rd, cpu.read_f64(rs1) as f32);
            }
        }
        0x1c => {
            // FMV.X.W (funct3=0): move the float's bits straight into an integer register
            // FCLASS (funct3=1) is not implemented
            if funct3 == 0 {
                cpu.write_reg(rd, cpu.fregs[rs1 as usize] as u32);
            } else {
                warn(pc, inst);
            }
        }
        0x1e => {
            // FMV.W.X: move the integer's bits straight into a single-precision register
            cpu.write_f32(rd, f32::from_bits(cpu.read_reg(rs1)));
        }
        _ => warn(pc, inst),
    }
}

/// FSGNJ / FSGNJN / FSGNJX: combine only the sign bit.
fn sign_inject(cpu: &mut Cpu, rd: u32, rs1: u32, rs2: u32, funct3: u32, is_double: bool) {
    if is_double {
        let a = cpu.read_f64(rs1).to_bits();
        let b = cpu.read_f64(rs2).to_bits();
        let sign = match funct3 {
            0x0 => b & (1 << 63),             // FSGNJ: sign of rs2
            0x1 => !b & (1 << 63),            // FSGNJN: negation of the sign of rs2
            _ => (a ^ b) & (1 << 63),         // FSGNJX: XOR of the two signs
        };
        cpu.fregs[rd as usize] = (a & !(1u64 << 63)) | sign;
    } else {
        let a = cpu.read_f32(rs1).to_bits();
        let b = cpu.read_f32(rs2).to_bits();
        let sign = match funct3 {
            0x0 => b & (1 << 31),
            0x1 => !b & (1 << 31),
            _ => (a ^ b) & (1 << 31),
        };
        cpu.write_f32(rd, f32::from_bits((a & !(1u32 << 31)) | sign));
    }
}

fn sext12(v: u32) -> u32 {
    (((v & 0xfff) << 20) as i32 >> 20) as u32
}
fn sext_s(inst: u32) -> u32 {
    let imm = ((inst >> 25) << 5) | ((inst >> 7) & 0x1f);
    (((imm & 0xfff) << 20) as i32 >> 20) as u32
}
fn warn(pc: u32, inst: u32) {
    eprintln!("[warn] unsupported floating-point instruction: inst={inst:#010x} (pc={pc:#010x})");
}
