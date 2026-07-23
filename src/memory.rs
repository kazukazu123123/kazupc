//! Flat main memory. A simple byte array starting at address 0.
//! RISC-V is little-endian, so reads and writes are done that way.

pub struct Memory {
    bytes: Vec<u8>,
}

impl Memory {
    /// Create zero-initialized memory of `size` bytes.
    pub fn new(size: usize) -> Self {
        Memory { bytes: vec![0; size] }
    }

    /// Return the size of this memory in bytes.
    pub fn size(&self) -> usize {
        self.bytes.len()
    }

    /// Write a program (byte sequence) at the given address.
    pub fn load_program(&mut self, addr: u32, data: &[u8]) {
        let start = addr as usize;
        self.bytes[start..start + data.len()].copy_from_slice(data);
    }

    fn check(&self, addr: u32, len: u32) {
        let end = addr as usize + len as usize;
        assert!(
            end <= self.bytes.len(),
            "memory access out of bounds: addr={:#x}, len={}, mem_size={:#x}",
            addr,
            len,
            self.bytes.len()
        );
    }

    pub fn load8(&self, addr: u32) -> u8 {
        self.check(addr, 1);
        self.bytes[addr as usize]
    }

    pub fn load16(&self, addr: u32) -> u16 {
        self.check(addr, 2);
        let a = addr as usize;
        u16::from_le_bytes([self.bytes[a], self.bytes[a + 1]])
    }

    pub fn load32(&self, addr: u32) -> u32 {
        self.check(addr, 4);
        let a = addr as usize;
        u32::from_le_bytes([
            self.bytes[a],
            self.bytes[a + 1],
            self.bytes[a + 2],
            self.bytes[a + 3],
        ])
    }

    pub fn store8(&mut self, addr: u32, val: u8) {
        self.check(addr, 1);
        self.bytes[addr as usize] = val;
    }

    pub fn store16(&mut self, addr: u32, val: u16) {
        self.check(addr, 2);
        let a = addr as usize;
        self.bytes[a..a + 2].copy_from_slice(&val.to_le_bytes());
    }

    pub fn store32(&mut self, addr: u32, val: u32) {
        self.check(addr, 4);
        let a = addr as usize;
        self.bytes[a..a + 4].copy_from_slice(&val.to_le_bytes());
    }
}
