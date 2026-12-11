use std::{env, fs, path::PathBuf, process::Command};

fn u16_at(b: &[u8], p: usize) -> usize {
    u16::from_le_bytes(b[p..p + 2].try_into().unwrap()) as usize
}

fn u32_at(b: &[u8], p: usize) -> u32 {
    u32::from_le_bytes(b[p..p + 4].try_into().unwrap())
}

fn u64_at(b: &[u8], p: usize) -> u64 {
    u64::from_le_bytes(b[p..p + 8].try_into().unwrap())
}

fn rom(b: &[u8]) -> Vec<u8> {
    const BASE: u64 = 0x100000000;
    assert!(
        b.len() >= 64 && &b[..6] == b"\x7fELF\x02\x01" && u16_at(b, 18) == 243,
        "Expected little-endian RISC-V ELF64"
    );
    assert_eq!(u64_at(b, 24), BASE, "Invalid firmware entry");
    let off = usize::try_from(u64_at(b, 32)).unwrap();
    let size = u16_at(b, 54);
    let count = u16_at(b, 56);
    assert!(size >= 56);
    let mut out = Vec::new();
    for i in 0..count {
        let p = off + i * size;
        if u32_at(b, p) != 1 {
            continue;
        }
        let src = usize::try_from(u64_at(b, p + 8)).unwrap();
        let addr = u64_at(b, p + 24);
        let n = usize::try_from(u64_at(b, p + 32)).unwrap();
        if n == 0 {
            continue;
        }
        let dst = usize::try_from(addr.checked_sub(BASE).expect("ELF segment below ROM")).unwrap();
        let end = dst.checked_add(n).unwrap();
        assert!(end <= 16 * 1024 * 1024, "Firmware ROM too large");
        assert!(src.checked_add(n).unwrap() <= b.len());
        if out.len() < end {
            out.resize(end, 0)
        }
        out[dst..end].copy_from_slice(&b[src..src + n]);
    }
    assert!(!out.is_empty(), "Empty firmware ROM");
    out
}

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for p in [
        "Cargo.toml",
        "Cargo.lock",
        "crates/kccioi",
        "crates/kccioi-ui",
        "crates/kazupc-hal",
    ] {
        println!("cargo:rerun-if-changed={}", root.join(p).display());
    }
    let target = out.join("firmware-target");
    let status = Command::new(env::var_os("CARGO").unwrap())
        .current_dir(&root)
        .args([
            "build",
            "--locked",
            "-p",
            "kccioi",
            "--features",
            "firmware",
            "--release",
            "--target",
            "riscv64imac-unknown-none-elf",
            "--target-dir",
        ])
        .arg(&target)
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_BUILD_TARGET")
        .status()
        .expect("Cannot launch firmware cargo");
    assert!(
        status.success(),
        "Firmware build failed; install riscv64imac-unknown-none-elf with rustup target add"
    );
    let elf = fs::read(target.join("riscv64imac-unknown-none-elf/release/kccioi"))
        .expect("Missing firmware ELF");
    fs::write(out.join("kccioi.rom"), rom(&elf)).expect("Cannot write firmware ROM");
}
