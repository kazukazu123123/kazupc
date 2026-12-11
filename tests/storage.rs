use kazupc::VirtualDisk;

#[test]
fn virtual_disk_roundtrip() {
    let path = std::env::temp_dir().join(format!("kazupc-storage-{}.kvd", std::process::id()));
    let mut d = VirtualDisk::create(&path, 1024 * 1024).unwrap();
    assert_eq!(d.sectors(), 2048);
    assert_eq!(&std::fs::read(&path).unwrap()[..8], b"KVD\0\x02\0\0\0");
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

#[test]
fn sparse_blocks_and_cross_boundary_io() {
    let path = std::env::temp_dir().join(format!("kazupc-sparse-{}.kvd", std::process::id()));
    let mut disk = VirtualDisk::create(&path, 128 * 1024 * 1024).unwrap();
    let data = vec![0x5au8; 1536];
    disk.write(127, &data).unwrap();
    assert_eq!(disk.allocated_blocks(), 2);
    assert_eq!(
        std::fs::metadata(&path).unwrap().len(),
        4096 + 2 * (16 + 65536)
    );
    let mut untouched = [9; 512];
    disk.read(1024, &mut untouched).unwrap();
    assert_eq!(untouched, [0; 512]);
    disk.flush().unwrap();
    drop(disk);
    let mut disk = VirtualDisk::open(&path).unwrap();
    assert_eq!(disk.allocated_blocks(), 2);
    let mut result = vec![0; 1536];
    disk.read(127, &mut result).unwrap();
    assert_eq!(result, data);
    disk.write(127, &[3; 512]).unwrap();
    assert_eq!(disk.allocated_blocks(), 2);
    drop(disk);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn invalid_kvd_header_is_rejected() {
    let path = std::env::temp_dir().join(format!("kazupc-invalid-{}.kvd", std::process::id()));
    let disk = VirtualDisk::create(&path, 1024 * 1024).unwrap();
    drop(disk);
    use std::io::{Seek, Write};
    let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.seek(std::io::SeekFrom::Start(0)).unwrap();
    file.write_all(b"KAZUKVD1").unwrap();
    drop(file);
    assert!(VirtualDisk::open(&path).is_err());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn overwrite_requires_explicit_request_and_clears_data() {
    let path = std::env::temp_dir().join(format!("kazupc-overwrite-{}.kvd", std::process::id()));
    let mut disk = VirtualDisk::create(&path, 1024 * 1024).unwrap();
    disk.write(0, &[42; 512]).unwrap();
    drop(disk);
    assert!(VirtualDisk::create(&path, 512).is_err());
    assert!(VirtualDisk::overwrite(&path, 0).is_err());
    let mut disk = VirtualDisk::open(&path).unwrap();
    let mut data = [0; 512];
    disk.read(0, &mut data).unwrap();
    assert_eq!(data, [42; 512]);
    drop(disk);
    let mut disk = VirtualDisk::overwrite(&path, 2 * 1024 * 1024).unwrap();
    assert_eq!(disk.sectors(), 4096);
    assert_eq!(disk.allocated_blocks(), 0);
    disk.read(0, &mut data).unwrap();
    assert_eq!(data, [0; 512]);
    drop(disk);
    std::fs::remove_file(path).unwrap();
}
