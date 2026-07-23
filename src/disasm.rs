//! A tiny disassembler: turn a 32-bit instruction word into a readable mnemonic.
//!
//! Compressed (C) instructions are already expanded to their 32-bit equivalent
//! before they reach here, so this only needs to understand the 32-bit forms.
//! Covers RV32I + M and the common system instructions; anything else is shown
//! generically (e.g. floating-point as "fp-op" or a raw ".word").

/// ABI register names (x0..x31), so output reads like real assembly.
const REG: [&str; 32] = [
    "zero", "ra", "sp", "gp", "tp", "t0", "t1", "t2", "s0", "s1", "a0", "a1", "a2", "a3", "a4",
    "a5", "a6", "a7", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11", "t3", "t4",
    "t5", "t6",
];

fn r(i: u32) -> &'static str {
    REG[(i & 0x1f) as usize]
}

/// Public ABI name lookup (used by the tracer to label register changes).
pub fn reg_name(i: u32) -> &'static str {
    REG[(i & 0x1f) as usize]
}

fn sext(value: u32, bits: u32) -> i32 {
    let shift = 32 - bits;
    ((value << shift) as i32) >> shift
}

/// Disassemble `inst` located at address `pc` (pc is needed to resolve
/// branch/jump targets to absolute addresses).
pub fn disasm(inst: u32, pc: u32) -> String {
    let opcode = inst & 0x7f;
    let rd = (inst >> 7) & 0x1f;
    let funct3 = (inst >> 12) & 0x7;
    let rs1 = (inst >> 15) & 0x1f;
    let rs2 = (inst >> 20) & 0x1f;
    let funct7 = (inst >> 25) & 0x7f;

    match opcode {
        0x37 => format!("lui   {}, {:#x}", r(rd), inst >> 12),
        0x17 => format!("auipc {}, {:#x}", r(rd), inst >> 12),
        0x6f => {
            let imm = decode_j_imm(inst);
            format!("jal   {}, {:#010x}", r(rd), pc.wrapping_add(imm as u32))
        }
        0x67 => {
            let imm = sext(inst >> 20, 12);
            format!("jalr  {}, {}({})", r(rd), imm, r(rs1))
        }
        0x63 => {
            let name = ["beq", "bne", "?", "?", "blt", "bge", "bltu", "bgeu"][funct3 as usize];
            let imm = decode_b_imm(inst);
            format!("{:<5} {}, {}, {:#010x}", name, r(rs1), r(rs2), pc.wrapping_add(imm as u32))
        }
        0x03 => {
            let name = match funct3 {
                0x0 => "lb", 0x1 => "lh", 0x2 => "lw", 0x4 => "lbu", 0x5 => "lhu", _ => "l?",
            };
            format!("{:<5} {}, {}({})", name, r(rd), sext(inst >> 20, 12), r(rs1))
        }
        0x23 => {
            let name = match funct3 { 0x0 => "sb", 0x1 => "sh", 0x2 => "sw", _ => "s?" };
            let imm = ((inst >> 25) << 5) | ((inst >> 7) & 0x1f);
            format!("{:<5} {}, {}({})", name, r(rs2), sext(imm, 12), r(rs1))
        }
        0x13 => {
            let imm = sext(inst >> 20, 12);
            let shamt = (inst >> 20) & 0x1f;
            match funct3 {
                0x0 => format!("addi  {}, {}, {}", r(rd), r(rs1), imm),
                0x2 => format!("slti  {}, {}, {}", r(rd), r(rs1), imm),
                0x3 => format!("sltiu {}, {}, {}", r(rd), r(rs1), imm),
                0x4 => format!("xori  {}, {}, {}", r(rd), r(rs1), imm),
                0x6 => format!("ori   {}, {}, {}", r(rd), r(rs1), imm),
                0x7 => format!("andi  {}, {}, {}", r(rd), r(rs1), imm),
                0x1 => format!("slli  {}, {}, {}", r(rd), r(rs1), shamt),
                0x5 if funct7 == 0x00 => format!("srli  {}, {}, {}", r(rd), r(rs1), shamt),
                0x5 => format!("srai  {}, {}, {}", r(rd), r(rs1), shamt),
                _ => format!(".word {inst:#010x}"),
            }
        }
        0x33 => {
            if funct7 == 0x01 {
                let name = ["mul", "mulh", "mulhsu", "mulhu", "div", "divu", "rem", "remu"]
                    [funct3 as usize];
                return format!("{:<5} {}, {}, {}", name, r(rd), r(rs1), r(rs2));
            }
            let name = match (funct3, funct7) {
                (0x0, 0x00) => "add", (0x0, 0x20) => "sub", (0x1, _) => "sll",
                (0x2, _) => "slt", (0x3, _) => "sltu", (0x4, _) => "xor",
                (0x5, 0x00) => "srl", (0x5, 0x20) => "sra", (0x6, _) => "or",
                (0x7, _) => "and", _ => "?",
            };
            format!("{:<5} {}, {}, {}", name, r(rd), r(rs1), r(rs2))
        }
        // Floating-point: shown generically (not decoded in detail here)
        0x07 | 0x27 | 0x53 | 0x43 | 0x47 | 0x4b | 0x4f => format!("fp-op {inst:#010x}"),
        0x73 => match inst >> 20 {
            0x000 => "ecall".into(),
            0x001 => "ebreak".into(),
            _ => format!("system {inst:#010x}"),
        },
        _ => format!(".word {inst:#010x}"),
    }
}

fn decode_b_imm(inst: u32) -> i32 {
    let imm = ((inst >> 31) & 0x1) << 12
        | ((inst >> 7) & 0x1) << 11
        | ((inst >> 25) & 0x3f) << 5
        | ((inst >> 8) & 0xf) << 1;
    sext(imm, 13)
}

fn decode_j_imm(inst: u32) -> i32 {
    let imm = ((inst >> 31) & 0x1) << 20
        | ((inst >> 12) & 0xff) << 12
        | ((inst >> 20) & 0x1) << 11
        | ((inst >> 21) & 0x3ff) << 1;
    sext(imm, 21)
}
