use kazupc::VirtualDisk;
#[test]
fn virtual_disk_roundtrip() {
    let path = std::env::temp_dir().join(format!("kazupc-storage-{}.kvd", std::process::id()));
    let mut d = VirtualDisk::create(&path, 1024 * 1024).unwrap();
    assert_eq!(d.sectors(), 2048);
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 4096);
    let mut b = [1; 512];
    d.read(100, &mut b).unwrap();
    assert_eq!(b, [0; 512]);
    d.write(100, &[42; 512]).unwrap();
    d.flush().unwrap();
    drop(d);
    let mut d = VirtualDisk::open(&path).unwrap();
    d.read(100, &mut b).unwrap();
    assert_eq!(b, [42; 512]);
    assert!(d.write(2048, &b).is_err());
    drop(d);
    std::fs::remove_file(path).unwrap();
}
