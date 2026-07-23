//! Decode and execute the RV32I base integer instruction set.
//!
//! Instructions are a fixed 32 bits. The bit layout is fixed per instruction
//! format (R/I/S/B/U/J), so we first extract the common fields and then branch
//! on the opcode.

use crate::cpu::{Cpu, Trap};
use crate::fpu;
use crate::syscall;

/// Helper to sign-extend a 12-bit / 20-bit (etc.) immediate to 32 bits.
/// `bits` is the effective bit width of that immediate.
#[inline]
fn sign_extend(value: u32, bits: u32) -> u32 {
    let shift = 32 - bits;
    ((value << shift) as i32 >> shift) as u32
}

/// Execute one instruction.
/// `pc` is this instruction's own address, `len` is the instruction length
/// (32-bit=4 / compressed=2). The function-call return address is pc+len
/// (it becomes +2 for compressed instructions).
pub fn execute(cpu: &mut Cpu, inst: u32, pc: u32, len: u32) -> Trap {
    // Fields common to all formats
    let opcode = inst & 0x7f;
    let rd = (inst >> 7) & 0x1f;
    let funct3 = (inst >> 12) & 0x7;
    let rs1 = (inst >> 15) & 0x1f;
    let rs2 = (inst >> 20) & 0x1f;
    let funct7 = (inst >> 25) & 0x7f;

    match opcode {
        // LUI: put the upper 20 bits straight into the register
        0x37 => {
            let imm = inst & 0xffff_f000;
            cpu.write_reg(rd, imm);
        }
        // AUIPC: PC + upper immediate
        0x17 => {
            let imm = inst & 0xffff_f000;
            cpu.write_reg(rd, pc.wrapping_add(imm));
        }
        // JAL: return address into rd, relative jump of PC
        0x6f => {
            let imm = decode_j_imm(inst);
            cpu.write_reg(rd, pc.wrapping_add(len));
            cpu.pc = pc.wrapping_add(imm);
        }
        // JALR: jump to rs1 + immediate (clear the lowest bit)
        0x67 => {
            let imm = sign_extend(inst >> 20, 12);
            let target = cpu.read_reg(rs1).wrapping_add(imm) & !1;
            cpu.write_reg(rd, pc.wrapping_add(len));
            cpu.pc = target;
        }
        // Branch instructions (BEQ/BNE/BLT/BGE/BLTU/BGEU)
        0x63 => {
            let a = cpu.read_reg(rs1);
            let b = cpu.read_reg(rs2);
            let take = match funct3 {
                0x0 => a == b,                         // BEQ
                0x1 => a != b,                         // BNE
                0x4 => (a as i32) < (b as i32),        // BLT
                0x5 => (a as i32) >= (b as i32),       // BGE
                0x6 => a < b,                          // BLTU
                0x7 => a >= b,                         // BGEU
                _ => false,
            };
            if take {
                let imm = decode_b_imm(inst);
                cpu.pc = pc.wrapping_add(imm);
            }
        }
        // Load instructions (LB/LH/LW/LBU/LHU)
        0x03 => {
            let imm = sign_extend(inst >> 20, 12);
            let addr = cpu.read_reg(rs1).wrapping_add(imm);
            let val = match funct3 {
                0x0 => sign_extend(cpu.mem.load8(addr) as u32, 8),   // LB
                0x1 => sign_extend(cpu.mem.load16(addr) as u32, 16), // LH
                0x2 => cpu.mem.load32(addr),                          // LW
                0x4 => cpu.mem.load8(addr) as u32,                    // LBU
                0x5 => cpu.mem.load16(addr) as u32,                   // LHU
                _ => 0,
            };
            cpu.write_reg(rd, val);
        }
        // Store instructions (SB/SH/SW)
        0x23 => {
            let imm = decode_s_imm(inst);
            let addr = cpu.read_reg(rs1).wrapping_add(imm);
            let val = cpu.read_reg(rs2);
            match funct3 {
                0x0 => cpu.mem.store8(addr, val as u8),   // SB
                0x1 => cpu.mem.store16(addr, val as u16),  // SH
                0x2 => cpu.mem.store32(addr, val),         // SW
                _ => {}
            }
        }
        // Immediate arithmetic (ADDI/SLTI/SLTIU/XORI/ORI/ANDI/SLLI/SRLI/SRAI)
        0x13 => {
            let a = cpu.read_reg(rs1);
            let imm = sign_extend(inst >> 20, 12);
            let shamt = (inst >> 20) & 0x1f;
            let val = match funct3 {
                0x0 => a.wrapping_add(imm),                          // ADDI
                0x2 => ((a as i32) < (imm as i32)) as u32,           // SLTI
                0x3 => (a < imm) as u32,                             // SLTIU
                0x4 => a ^ imm,                                      // XORI
                0x6 => a | imm,                                      // ORI
                0x7 => a & imm,                                      // ANDI
                0x1 => a << shamt,                                   // SLLI
                0x5 if funct7 == 0x00 => a >> shamt,                 // SRLI
                0x5 => ((a as i32) >> shamt) as u32,                 // SRAI
                _ => a,
            };
            cpu.write_reg(rd, val);
        }
        // Register arithmetic. funct7=0x01 is the M extension (mul/div).
        0x33 => {
            let a = cpu.read_reg(rs1);
            let b = cpu.read_reg(rs2);
            let shamt = b & 0x1f;
            if funct7 == 0x01 {
                cpu.write_reg(rd, mul_div(funct3, a, b));
                return Trap::Continue;
            }
            let val = match (funct3, funct7) {
                (0x0, 0x00) => a.wrapping_add(b),            // ADD
                (0x0, 0x20) => a.wrapping_sub(b),            // SUB
                (0x1, _) => a << shamt,                      // SLL
                (0x2, _) => ((a as i32) < (b as i32)) as u32, // SLT
                (0x3, _) => (a < b) as u32,                  // SLTU
                (0x4, _) => a ^ b,                           // XOR
                (0x5, 0x00) => a >> shamt,                   // SRL
                (0x5, 0x20) => ((a as i32) >> shamt) as u32, // SRA
                (0x6, _) => a | b,                           // OR
                (0x7, _) => a & b,                           // AND
                _ => a,
            };
            cpu.write_reg(rd, val);
        }
        // Floating-point (F/D): delegate load/store/arithmetic/FMA to fpu
        0x07 | 0x27 | 0x53 | 0x43 | 0x47 | 0x4b | 0x4f => {
            return fpu::execute(cpu, inst, pc, opcode);
        }
        // SYSTEM: ECALL / EBREAK
        0x73 => {
            let imm = inst >> 20;
            match imm {
                0x000 => return syscall::handle_ecall(cpu), // ECALL
                0x001 => return Trap::Halt(0),               // EBREAK is treated as halt
                _ => {}
            }
        }
        other => {
            eprintln!("[warn] unsupported opcode: {other:#04x} (pc={pc:#010x})");
        }
    }

    Trap::Continue
}

/// M extension: multiply, divide, remainder. RISC-V does not raise exceptions
/// on divide-by-zero or overflow; it returns specified values (see comments below).
fn mul_div(funct3: u32, a: u32, b: u32) -> u32 {
    let (sa, sb) = (a as i32, b as i32);
    match funct3 {
        0x0 => a.wrapping_mul(b),                                   // MUL (lower 32 bits)
        0x1 => (((sa as i64) * (sb as i64)) >> 32) as u32,          // MULH (upper of signed x signed)
        0x2 => (((sa as i64) * (b as i64)) >> 32) as u32,          // MULHSU (signed x unsigned)
        0x3 => (((a as u64) * (b as u64)) >> 32) as u32,           // MULHU (unsigned x unsigned)
        0x4 => {
            // DIV: divide-by-zero gives -1, i32::MIN / -1 gives i32::MIN
            if sb == 0 {
                u32::MAX
            } else {
                sa.wrapping_div(sb) as u32
            }
        }
        0x5 => {
            // DIVU: divide-by-zero gives all-ones
            if b == 0 { u32::MAX } else { a / b }
        }
        0x6 => {
            // REM: divide-by-zero gives the dividend itself
            if sb == 0 {
                a
            } else {
                sa.wrapping_rem(sb) as u32
            }
        }
        0x7 => {
            // REMU: divide-by-zero gives the dividend itself
            if b == 0 { a } else { a % b }
        }
        _ => 0,
    }
}

// --- Immediate assembly (for formats where the bits are scattered around) ---

/// S-format: imm[11:5]=inst[31:25], imm[4:0]=inst[11:7]
fn decode_s_imm(inst: u32) -> u32 {
    let imm = ((inst >> 25) << 5) | ((inst >> 7) & 0x1f);
    sign_extend(imm, 12)
}

/// B-format: imm[12|10:5|4:1|11], the lowest bit is always 0
fn decode_b_imm(inst: u32) -> u32 {
    let imm = ((inst >> 31) & 0x1) << 12
        | ((inst >> 7) & 0x1) << 11
        | ((inst >> 25) & 0x3f) << 5
        | ((inst >> 8) & 0xf) << 1;
    sign_extend(imm, 13)
}

/// J-format: imm[20|10:1|11|19:12], the lowest bit is always 0
fn decode_j_imm(inst: u32) -> u32 {
    let imm = ((inst >> 31) & 0x1) << 20
        | ((inst >> 12) & 0xff) << 12
        | ((inst >> 20) & 0x1) << 11
        | ((inst >> 21) & 0x3ff) << 1;
    sign_extend(imm, 21)
}
