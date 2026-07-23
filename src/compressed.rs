//! Decompressor for the C extension (16-bit compressed instructions).
//!
//! Approach: just translate each 16-bit instruction into an "equivalent 32-bit
//! instruction" and return it. Execution itself is left to the existing RV32I
//! executor, so C support is added without changing the executor at all.
//! (Only the call return address matters: an instruction length of len=2 is
//! passed to execute so it is handled correctly.)
//!
//! The compressed register fields rd'/rs' are 3 bits and refer to x8..x15.

// --- Encoders for 32-bit instructions (build the expanded target) ---

fn i(imm: i32, rs1: u32, f3: u32, rd: u32, op: u32) -> u32 {
    ((imm as u32) & 0xfff) << 20 | rs1 << 15 | f3 << 12 | rd << 7 | op
}
fn r(f7: u32, rs2: u32, rs1: u32, f3: u32, rd: u32, op: u32) -> u32 {
    f7 << 25 | rs2 << 20 | rs1 << 15 | f3 << 12 | rd << 7 | op
}
fn s(imm: i32, rs2: u32, rs1: u32, f3: u32, op: u32) -> u32 {
    let u = imm as u32;
    (u >> 5 & 0x7f) << 25 | rs2 << 20 | rs1 << 15 | f3 << 12 | (u & 0x1f) << 7 | op
}
fn b(imm: i32, rs2: u32, rs1: u32, f3: u32) -> u32 {
    let u = imm as u32;
    let bit = |h: u32, l: u32| (u >> l) & ((1 << (h - l + 1)) - 1);
    bit(12, 12) << 31 | bit(10, 5) << 25 | rs2 << 20 | rs1 << 15 | f3 << 12
        | bit(4, 1) << 8 | bit(11, 11) << 7 | 0x63
}
fn u_type(imm: i32, rd: u32) -> u32 {
    ((imm as u32) & 0xffff_f000) | rd << 7 | 0x37 // LUI
}
fn j(imm: i32, rd: u32) -> u32 {
    let u = imm as u32;
    let bit = |h: u32, l: u32| (u >> l) & ((1 << (h - l + 1)) - 1);
    bit(20, 20) << 31 | bit(10, 1) << 21 | bit(11, 11) << 20 | bit(19, 12) << 12
        | rd << 7 | 0x6f
}

/// Little helper to extract the bit range [hi:lo].
fn bits(x: u32, hi: u32, lo: u32) -> u32 {
    (x >> lo) & ((1 << (hi - lo + 1)) - 1)
}
/// Sign-extend a `w`-bit value.
fn sext(v: u32, w: u32) -> i32 {
    let sh = 32 - w;
    ((v << sh) as i32) >> sh
}
/// Compressed register (3 bits) -> actual register number (x8..x15).
fn rvc_reg(f: u32) -> u32 {
    8 + f
}

/// Expand the 16-bit compressed instruction `c` into an equivalent 32-bit one.
/// Unsupported or invalid ones return 0 (the executor warns as unsupported).
pub fn decompress(c16: u16, _pc: u32) -> u32 {
    let c = c16 as u32;
    let op = c & 0x3; // lower 2 bits = quadrant
    let f3 = bits(c, 15, 13); // upper 3 bits = function

    match (op, f3) {
        // ===== Quadrant 0 =====
        // C.ADDI4SPN: addi rd', sp, nzuimm (multiple of 4)
        (0, 0b000) => {
            let rd = rvc_reg(bits(c, 4, 2));
            let imm = (bits(c, 10, 7) << 6 | bits(c, 12, 11) << 4
                | bits(c, 5, 5) << 3 | bits(c, 6, 6) << 2) as i32;
            if imm == 0 {
                return 0; // reserved (invalid)
            }
            i(imm, 2, 0x0, rd, 0x13)
        }
        // C.LW: lw rd', off(rs1')
        (0, 0b010) => {
            let rd = rvc_reg(bits(c, 4, 2));
            let rs1 = rvc_reg(bits(c, 9, 7));
            let off = (bits(c, 5, 5) << 6 | bits(c, 12, 10) << 3 | bits(c, 6, 6) << 2) as i32;
            i(off, rs1, 0x2, rd, 0x03)
        }
        // C.SW: sw rs2', off(rs1')
        (0, 0b110) => {
            let rs2 = rvc_reg(bits(c, 4, 2));
            let rs1 = rvc_reg(bits(c, 9, 7));
            let off = (bits(c, 5, 5) << 6 | bits(c, 12, 10) << 3 | bits(c, 6, 6) << 2) as i32;
            s(off, rs2, rs1, 0x2, 0x23)
        }

        // ===== Quadrant 1 =====
        // C.ADDI (rd!=0) / C.NOP (rd==0): addi rd, rd, imm
        (1, 0b000) => {
            let rd = bits(c, 11, 7);
            let imm = sext(bits(c, 12, 12) << 5 | bits(c, 6, 2), 6);
            i(imm, rd, 0x0, rd, 0x13)
        }
        // C.JAL (RV32 only): jal ra, off
        (1, 0b001) => j(cj_imm(c), 1),
        // C.LI: addi rd, x0, imm
        (1, 0b010) => {
            let rd = bits(c, 11, 7);
            let imm = sext(bits(c, 12, 12) << 5 | bits(c, 6, 2), 6);
            i(imm, 0, 0x0, rd, 0x13)
        }
        // C.ADDI16SP (rd==2) / C.LUI (otherwise)
        (1, 0b011) => {
            let rd = bits(c, 11, 7);
            if rd == 2 {
                // addi sp, sp, nzimm (multiple of 16)
                let imm = sext(
                    bits(c, 12, 12) << 9 | bits(c, 4, 3) << 7 | bits(c, 5, 5) << 6
                        | bits(c, 2, 2) << 5 | bits(c, 6, 6) << 4,
                    10,
                );
                i(imm, 2, 0x0, 2, 0x13)
            } else {
                // lui rd, nzimm (upper bits)
                let imm = sext(bits(c, 12, 12) << 17 | bits(c, 6, 2) << 12, 18);
                u_type(imm, rd)
            }
        }
        // C.SRLI / C.SRAI / C.ANDI / register ops (SUB/XOR/OR/AND)
        (1, 0b100) => {
            let rd = rvc_reg(bits(c, 9, 7));
            let f2 = bits(c, 11, 10);
            match f2 {
                0b00 => r(0x00, bits(c, 12, 12) << 5 | bits(c, 6, 2), rd, 0x5, rd, 0x13), // SRLI
                0b01 => r(0x20, bits(c, 12, 12) << 5 | bits(c, 6, 2), rd, 0x5, rd, 0x13), // SRAI
                0b10 => {
                    let imm = sext(bits(c, 12, 12) << 5 | bits(c, 6, 2), 6);
                    i(imm, rd, 0x7, rd, 0x13) // ANDI
                }
                _ => {
                    let rs2 = rvc_reg(bits(c, 4, 2));
                    match bits(c, 6, 5) {
                        0b00 => r(0x20, rs2, rd, 0x0, rd, 0x33), // SUB
                        0b01 => r(0x00, rs2, rd, 0x4, rd, 0x33), // XOR
                        0b10 => r(0x00, rs2, rd, 0x6, rd, 0x33), // OR
                        _ => r(0x00, rs2, rd, 0x7, rd, 0x33),    // AND
                    }
                }
            }
        }
        // C.J: jal x0, off
        (1, 0b101) => j(cj_imm(c), 0),
        // C.BEQZ: beq rs1', x0, off
        (1, 0b110) => b(cb_imm(c), 0, rvc_reg(bits(c, 9, 7)), 0x0),
        // C.BNEZ: bne rs1', x0, off
        (1, 0b111) => b(cb_imm(c), 0, rvc_reg(bits(c, 9, 7)), 0x1),

        // ===== Quadrant 2 =====
        // C.SLLI: slli rd, rd, shamt
        (2, 0b000) => {
            let rd = bits(c, 11, 7);
            let sh = bits(c, 12, 12) << 5 | bits(c, 6, 2);
            r(0x00, sh, rd, 0x1, rd, 0x13)
        }
        // C.LWSP: lw rd, off(sp)
        (2, 0b010) => {
            let rd = bits(c, 11, 7);
            let off = (bits(c, 3, 2) << 6 | bits(c, 12, 12) << 5 | bits(c, 6, 4) << 2) as i32;
            i(off, 2, 0x2, rd, 0x03)
        }
        // C.JR / C.MV / C.EBREAK / C.JALR / C.ADD
        (2, 0b100) => {
            let bit12 = bits(c, 12, 12);
            let rd = bits(c, 11, 7);
            let rs2 = bits(c, 6, 2);
            match (bit12, rd, rs2) {
                (0, _, 0) => i(0, rd, 0x0, 0, 0x67),       // C.JR: jalr x0, 0(rd)
                (0, _, _) => r(0x00, rs2, 0, 0x0, rd, 0x33), // C.MV: add rd, x0, rs2
                (_, 0, 0) => 0x0010_0073,                   // C.EBREAK
                (_, _, 0) => i(0, rd, 0x0, 1, 0x67),        // C.JALR: jalr ra, 0(rd)
                _ => r(0x00, rs2, rd, 0x0, rd, 0x33),        // C.ADD: add rd, rd, rs2
            }
        }
        // C.SWSP: sw rs2, off(sp)
        (2, 0b110) => {
            let rs2 = bits(c, 6, 2);
            let off = (bits(c, 8, 7) << 6 | bits(c, 12, 9) << 2) as i32;
            s(off, rs2, 2, 0x2, 0x23)
        }

        _ => 0, // unsupported (floating-point ones like C.FLD land here)
    }
}

/// The 11-bit jump immediate of C.J / C.JAL (in bytes, signed).
fn cj_imm(c: u32) -> i32 {
    let v = bits(c, 12, 12) << 11
        | bits(c, 8, 8) << 10
        | bits(c, 10, 9) << 8
        | bits(c, 6, 6) << 7
        | bits(c, 7, 7) << 6
        | bits(c, 2, 2) << 5
        | bits(c, 11, 11) << 4
        | bits(c, 5, 3) << 1;
    sext(v, 12)
}

/// The 8-bit branch immediate of C.BEQZ / C.BNEZ (in bytes, signed).
fn cb_imm(c: u32) -> i32 {
    let v = bits(c, 12, 12) << 8
        | bits(c, 6, 5) << 6
        | bits(c, 2, 2) << 5
        | bits(c, 11, 10) << 3
        | bits(c, 4, 3) << 1;
    sext(v, 9)
}
