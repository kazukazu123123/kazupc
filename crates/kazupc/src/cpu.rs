use rsemu_core::Width;
use rsemu_core::exec::{Exit, ExitReason};
use rsemu_core::space::{AccessCache, AddressSpace, MemAttrs};
use std::sync::{Arc, Mutex};

/// Point-in-time view of a hart for the CPU State window: integer
/// registers, program counter, privilege mode, the machine CSRs that
/// decide interrupt and trap behavior, and whether the hart is parked
/// in `wfi`. Reading a snapshot never disturbs execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuSnapshot {
    pub pc: u64,
    pub regs: [u64; 32],
    /// Privilege mode bits: 0 = U, 1 = S, 3 = M.
    pub priv_mode: u8,
    pub mstatus: u64,
    pub mie: u64,
    pub mip: u64,
    pub mtvec: u64,
    pub mepc: u64,
    pub mcause: u64,
    pub mtval: u64,
    pub waiting: bool,
}

/// A hart driven by the brisk RISC-V core.
pub struct Cpu {
    core: Mutex<BriskCore>,
}

struct BriskCore {
    hart: brisk::Hart,
    space: Arc<AddressSpace>,
    ram_size: u64,
    /// Retains resolved RAM mappings across execution slices.
    accesses: AccessCache,
    /// Host-driven interrupt pending mask, in mip bit positions.
    /// The machine asserts/deasserts individual lines; brisk takes a
    /// whole replacement mask, so the current state is tracked here.
    irq_mask: u64,
}

/// brisk bus adapter over the shared rsemu address space.
///
/// The optional RAM slice fast path is deliberately not used: guest RAM
/// lives in an rsemu `RamStore` whose cells are interior-mutable and
/// shared with sibling harts and DMA devices (storage, GPU) through the
/// same `AddressSpace`, so handing brisk a `&mut [u8]` over it would be
/// unsound. Fixed-width accesses into little-endian system RAM use a
/// per-hart access cache backed by the shared address space. The cache
/// holds mappings and still reads current RAM contents. Writes keep
/// address-space monitoring and dirty-page tracking. Other regions keep
/// the byte-access path, including MMIO callbacks and accesses that
/// straddle the end of RAM.
///
/// Known semantic gaps, documented in docs/architecture.md: brisk's
/// bus trait does not distinguish instruction fetch from data reads,
/// so fetch permission is not checked separately; AMO/LR/SC are
/// read-modify-write sequences over the bus rather than
/// monitor-backed atomics, so cross-hart atomicity is not
/// guaranteed; and exceptions vector into the guest when a trap
/// vector is installed, surfacing to the machine only when the
/// guest has no handler.
struct SpaceBus<'a> {
    space: &'a AddressSpace,
    accesses: &'a mut AccessCache,
    ram_size: u64,
}

impl SpaceBus<'_> {
    fn in_ram(&self, addr: u64, size: u8) -> bool {
        // Machine maps the permanent system RAM region starting at zero.
        addr.checked_add(u64::from(size))
            .is_some_and(|end| end <= self.ram_size)
    }
}

impl brisk::Bus for SpaceBus<'_> {
    fn read(&mut self, addr: u64, size: u8) -> Result<u64, brisk::BusError> {
        let attrs = MemAttrs::default().with_secure(true).with_privileged(true);
        let width = Width::from_bytes(u64::from(size)).ok_or(brisk::BusError::AccessFault)?;
        if self.in_ram(addr, size) {
            return self
                .accesses
                .load(self.space, addr, width, attrs)
                .map_err(|_| brisk::BusError::AccessFault);
        }
        let mut buf = [0u8; 8];
        self.space
            .read_bytes(addr, &mut buf[..size as usize], attrs)
            .map_err(|_| brisk::BusError::AccessFault)?;
        Ok(u64::from_le_bytes(buf))
    }

    fn write(&mut self, addr: u64, size: u8, value: u64) -> Result<(), brisk::BusError> {
        let attrs = MemAttrs::default().with_secure(true).with_privileged(true);
        let width = Width::from_bytes(u64::from(size)).ok_or(brisk::BusError::AccessFault)?;
        if self.in_ram(addr, size) {
            return self
                .accesses
                .write(self.space, addr, width, value, attrs)
                .map_err(|_| brisk::BusError::AccessFault);
        }
        let buf = value.to_le_bytes();
        self.space
            .write_bytes(addr, &buf[..size as usize], attrs)
            .map_err(|_| brisk::BusError::AccessFault)
    }
}

pub struct RunResult {
    pub steps: usize,
    pub cycles: u64,
    pub exit: Option<Exit>,
}

impl Cpu {
    pub fn new(space: Arc<AddressSpace>, reset_vector: u64, id: u64, ram_size: u64) -> Self {
        Self {
            core: Mutex::new(BriskCore {
                hart: brisk::Hart::with_config(id, reset_vector, brisk::Config::rv64gc()),
                space,
                ram_size,
                accesses: AccessCache::new(),
                irq_mask: 0,
            }),
        }
    }

    pub fn snapshot(&self) -> CpuSnapshot {
        let core = self.core.lock().unwrap();
        let hart = &core.hart;
        CpuSnapshot {
            pc: hart.pc,
            regs: hart.regs,
            priv_mode: hart.priv_mode as u8,
            mstatus: hart.csr.mstatus,
            mie: hart.csr.mie,
            mip: hart.csr.mip_sw | hart.csr.mip_ext,
            mtvec: hart.csr.mtvec,
            mepc: hart.csr.mepc,
            mcause: hart.csr.mcause,
            mtval: hart.csr.mtval,
            waiting: hart.is_waiting(),
        }
    }

    pub fn is_waiting(&self) -> bool {
        self.core.lock().unwrap().hart.is_waiting()
    }

    pub fn set_interrupt(&self, mask: u64, asserted: bool) {
        let mut core = self.core.lock().unwrap();
        if asserted {
            core.irq_mask |= mask;
        } else {
            core.irq_mask &= !mask;
        }
        let mask = core.irq_mask;
        core.hart.set_interrupt(mask);
    }

    pub fn run(&self, max_steps: usize) -> RunResult {
        let mut core = self.core.lock().unwrap();
        let BriskCore {
            hart,
            space,
            ram_size,
            accesses,
            ..
        } = &mut *core;
        let result = hart.run(
            &mut SpaceBus {
                space,
                ram_size: *ram_size,
                accesses,
            },
            max_steps as u64,
        );
        // Map brisk exits onto the rsemu-core exit shape the machine
        // consumes. `Wfi` is not an exit at this layer: the machine
        // polls `is_waiting`. Ecall/ebreak/trap only surface from
        // brisk when the guest has no trap vector installed
        // (mtvec == 0), which is the firmware's configuration; with
        // a vector installed brisk vectors into the guest instead
        // of stopping the machine.
        let exit = match result.exit {
            None | Some(brisk::Exit::Wfi) => None,
            Some(brisk::Exit::Ecall) => Some(Exit::new(ExitReason::SYSCALL, hart.pc, 0)),
            Some(brisk::Exit::Ebreak) => Some(Exit::new(ExitReason::BREAKPOINT, hart.pc, 0)),
            Some(brisk::Exit::Trap(cause)) => {
                Some(Exit::new(ExitReason::FAULT, hart.pc, 0).with_detail(cause))
            }
        };
        RunResult {
            steps: result.steps as usize,
            // brisk does not model bus-access cycles; one cycle per
            // step keeps the machine's cycle accounting monotonic.
            cycles: result.steps,
            exit,
        }
    }
}

/// Plain-language name for a RISC-V trap cause code.
pub fn trap_cause_name(cause: u64) -> &'static str {
    match cause {
        0 => "instruction address misaligned",
        1 => "instruction access fault",
        2 => "illegal instruction",
        3 => "breakpoint",
        4 => "load address misaligned",
        5 => "load access fault",
        6 => "store/AMO address misaligned",
        7 => "store/AMO access fault",
        8 => "environment call from U-mode",
        9 => "environment call from S-mode",
        11 => "environment call from M-mode",
        12 => "instruction page fault",
        13 => "load page fault",
        15 => "store/AMO page fault",
        _ => "unknown trap",
    }
}

/// Human-readable crash report for a CPU exit with no guest handler:
/// what happened, where, the faulting instruction bytes when readable,
/// and the register state that explains it.
pub fn format_crash_report(
    exit: &Exit,
    snapshot: &CpuSnapshot,
    steps: usize,
    instruction: Option<[u8; 4]>,
) -> String {
    let headline = match exit.reason {
        ExitReason::FAULT => format!("{} (mcause {})", trap_cause_name(exit.detail), exit.detail),
        ExitReason::SYSCALL => "environment call (ecall) with no handler".to_string(),
        ExitReason::BREAKPOINT => "breakpoint (ebreak)".to_string(),
        other => format!("cpu exit: {other}"),
    };
    let mut out = format!(
        "CRASH: {headline}\ncore brisk, privilege {}, after {steps} steps\npc      {:#018x}\n",
        snapshot.priv_mode, exit.pc
    );
    if let Some(bytes) = instruction {
        let word = u32::from_le_bytes(bytes);
        out += &format!(
            "inst    {word:#010x} (bytes {:02x} {:02x} {:02x} {:02x})\n",
            bytes[0], bytes[1], bytes[2], bytes[3]
        );
        if word == 0 {
            out += "note    all-zero instruction: jumped into empty or uninitialized memory\n";
        }
    }
    if exit.address != 0 {
        out += &format!("address {:#018x} ({:?})\n", exit.address, exit.access);
    }
    if snapshot.mtval != 0 {
        out += &format!("mtval   {:#018x}\n", snapshot.mtval);
    }
    out += &format!(
        "mstatus {:#018x}  mie {:#018x}  mip {:#018x}\nmtvec   {:#018x}  mepc {:#018x}\n",
        snapshot.mstatus, snapshot.mie, snapshot.mip, snapshot.mtvec, snapshot.mepc
    );
    if snapshot.mtvec == 0 {
        out += "note    mtvec is 0: the guest installed no trap handler\n";
    }
    out
}
