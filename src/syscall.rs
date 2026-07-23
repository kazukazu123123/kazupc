//! A minimal implementation of ecall (environment call).
//! The convention: the call number goes in a7 (=x17), and arguments in a0.. (=x10..).
//! The numbers are kazucpu-specific (unrelated to any OS):
//!   a7 = 1 : print a0 as a decimal integer
//!   a7 = 2 : write(a0=fd, a1=buffer address, a2=length). Returns the number of bytes written in a0.
//!   a7 = 4 : print a0 as a single character (ASCII)
//!   a7 = 5 : exit the program with a0 as the exit code
//!   a7 = 6 : read(a0=fd, a1=buffer address, a2=length). Returns the number of bytes read in a0.

use crate::cpu::{Cpu, Trap};
use std::io::{Read, Write};

// Register ABI name -> number
const A0: u32 = 10;
const A1: u32 = 11;
const A2: u32 = 12;
const A7: u32 = 17;

pub fn handle_ecall(cpu: &mut Cpu) -> Trap {
    let which = cpu.read_reg(A7);
    match which {
        1 => {
            // print a0 as a signed decimal, followed by a newline
            let s = format!("{}\n", cpu.read_reg(A0) as i32);
            emit(cpu, s.as_bytes());
            Trap::Continue
        }
        2 => sys_write(cpu),
        4 => {
            // print the lower 8 bits of a0 as a single character
            let byte = cpu.read_reg(A0) as u8;
            emit(cpu, &[byte]);
            Trap::Continue
        }
        5 => Trap::Halt(cpu.read_reg(A0) as i32),
        6 => sys_read(cpu),
        other => {
            eprintln!("[warn] unsupported ecall number: {other}");
            Trap::Continue
        }
    }
}

/// Send bytes to output: append to the capture buffer when `capture` is set
/// (GUI console), otherwise write straight to the host's stdout.
fn emit(cpu: &mut Cpu, bytes: &[u8]) {
    if cpu.capture {
        cpu.out.push_str(&String::from_utf8_lossy(bytes));
    } else {
        let mut out = std::io::stdout();
        let _ = out.write_all(bytes);
        let _ = out.flush();
    }
}

/// write(fd, buf, len): read a byte sequence from guest memory and send it to
/// the host's standard output (fd=1) / standard error (fd=2). Returns the number
/// of bytes written in a0.
fn sys_write(cpu: &mut Cpu) -> Trap {
    let fd = cpu.read_reg(A0);
    let ptr = cpu.read_reg(A1);
    let len = cpu.read_reg(A2);

    // Copy the guest range [ptr, ptr+len) out as-is.
    let mut buf = Vec::with_capacity(len as usize);
    for i in 0..len {
        buf.push(cpu.mem.load8(ptr.wrapping_add(i)));
    }

    let written = match fd {
        1 | 2 => {
            emit(cpu, &buf);
            buf.len()
        }
        _ => {
            eprintln!("[warn] write: unsupported fd={fd}");
            0
        }
    };

    // Return value into a0 (number of bytes written)
    cpu.write_reg(A0, written as u32);
    Trap::Continue
}

/// read(fd, buf, len): read bytes from the host's standard input (fd=0) into
/// the guest range [buf, buf+len). Returns the number of bytes read in a0
/// (0 on end-of-file).
fn sys_read(cpu: &mut Cpu) -> Trap {
    let fd = cpu.read_reg(A0);
    let ptr = cpu.read_reg(A1);
    let len = cpu.read_reg(A2);

    let n = if fd == 0 {
        let mut buf = vec![0u8; len as usize];
        let got = std::io::stdin().read(&mut buf).unwrap_or(0);
        for i in 0..got {
            cpu.mem.store8(ptr.wrapping_add(i as u32), buf[i]);
        }
        got
    } else {
        eprintln!("[warn] read: unsupported fd={fd}");
        0
    };

    // Return value into a0 (number of bytes read)
    cpu.write_reg(A0, n as u32);
    Trap::Continue
}
