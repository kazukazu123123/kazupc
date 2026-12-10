use kazupc::KazuPC;
const BASE: u64 = 0x20000;
fn reg(pc: &KazuPC, o: u64) -> i32 {
    i32::from_le_bytes(pc.read_memory(BASE + o, 4).unwrap().try_into().unwrap())
}
#[test]
fn mouse_modes_and_reset() {
    let mut pc = KazuPC::default();
    let m = pc.add_mouse(BASE).unwrap();
    assert_eq!(reg(&pc, 20), 0);
    m.position(12, 34, 0);
    assert_eq!(reg(&pc, 0), 12);
    pc.write_memory(BASE + 20, &1u32.to_le_bytes()).unwrap();
    m.motion(5, 6);
    assert_eq!(reg(&pc, 24), 0);
    m.set_captured(true);
    m.motion(5, -8);
    m.motion(7, 2);
    assert_eq!(reg(&pc, 24), 12);
    assert_eq!(reg(&pc, 28), -6);
    assert_eq!(reg(&pc, 32), 1);
    m.position(99, 99, 0);
    assert_eq!(reg(&pc, 0), 12);
    m.set_captured(false);
    assert_eq!(reg(&pc, 20), 1);
    assert_eq!(reg(&pc, 24), 0);
    assert!(pc.write_memory(BASE + 20, &2u32.to_le_bytes()).is_err());
    pc.reset();
    assert_eq!(reg(&pc, 20), 0);
    assert_eq!(reg(&pc, 32), 0);
}
#[test]
fn guest_reads_consume_relative_motion() {
    let mut pc = KazuPC::default();
    let m = pc.add_mouse(BASE).unwrap();
    // lui x1,0x20; addi x2,x0,1; sw x2,20(x1); lw x3,24(x1); sw x3,0x100(x0); lw x3,24(x1); sw x3,0x104(x0)
    pc.load_program(&[
        0x000200b7, 0x00100113, 0x0020aa23, 0x0180a183, 0x10302023, 0x0180a183, 0x10302223,
        0x0000006f,
    ])
    .unwrap();
    pc.start();
    pc.tick(3);
    assert_eq!(reg(&pc, 20), 1);
    m.set_captured(true);
    m.motion(-19, 8);
    assert_eq!(reg(&pc, 24), -19);
    pc.tick(4);
    assert_eq!(pc.read_memory(0x100, 4).unwrap(), (-19i32).to_le_bytes());
    assert_eq!(pc.read_memory(0x104, 4).unwrap(), [0; 4]);
}
