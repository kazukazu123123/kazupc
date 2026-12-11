use kazupc::{MemAttrs, MemOps, Nvram};

#[test]
fn nvram_persists() {
    let path = std::env::temp_dir().join(format!("kazupc-test-{}.nvram", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let n = Nvram::open(&path).unwrap();
    n.write(0, &[1, 2, 3, 4], MemAttrs::DEBUG).unwrap();
    n.write(0, &[5, 6, 7, 8], MemAttrs::DEBUG).unwrap();
    assert!(n.write(4095, &[1, 2], MemAttrs::DEBUG).is_err());
    drop(n);
    let n = Nvram::open(&path).unwrap();
    let mut b = [0; 4];
    n.read(0, &mut b, MemAttrs::DEBUG).unwrap();
    assert_eq!(b, [5, 6, 7, 8]);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn nvram_corruption_and_recovery() {
    for truncated in [false, true] {
        let path = std::env::temp_dir().join(format!(
            "kazupc-corrupt-{}-{}.nvram",
            std::process::id(),
            truncated
        ));
        let _ = std::fs::remove_file(&path);
        let n = Nvram::open(&path).unwrap();
        n.write(0, &[1, 2, 3, 4], MemAttrs::DEBUG).unwrap();
        drop(n);
        let mut bytes = std::fs::read(&path).unwrap();
        if truncated {
            bytes.pop();
        } else {
            bytes[3000] ^= 1;
        }
        std::fs::write(&path, bytes).unwrap();
        let n = Nvram::open(&path).unwrap();
        let mut b = [0; 4];
        n.read(0, &mut b, MemAttrs::DEBUG).unwrap();
        assert_eq!(b, [255; 4]);
        n.write(0, &[5, 6, 7, 8], MemAttrs::DEBUG).unwrap();
        drop(n);
        let n = Nvram::open(&path).unwrap();
        n.read(0, &mut b, MemAttrs::DEBUG).unwrap();
        assert_eq!(b, [5, 6, 7, 8]);
        n.read(3000, &mut b, MemAttrs::DEBUG).unwrap();
        assert_eq!(b, [0; 4]);
        std::fs::remove_file(path).unwrap();
    }
}
