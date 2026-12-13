use rsemu_core::exec::{Exit, ExitReason};
use rsemu_core::space::{AccessCache, AddressSpace, MemAttrs, MonitorSlot, RamStore};
use rsemu_core::{Endian, Width};
use std::sync::atomic::{AtomicU64, Ordering};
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
    /// Shared system RAM store, for atomic RMW via host CAS.
    ram_store: Arc<RamStore>,
    /// This hart's slot in the address space's exclusive monitor
    /// (8-byte reservation granule), for LR/SC.
    monitor: Option<MonitorSlot>,
    /// Shared instruction-cache generation: bumped by any hart's
    /// fence.i; a hart whose seen generation is stale invalidates
    /// its decoded-block cache before running.
    icache_gen: Arc<AtomicU64>,
    seen_icache_gen: u64,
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
/// unsound. Fixed-width system RAM and aligned VRAM accesses use the
/// per-hart access cache backed by the shared address space. It holds
/// mappings, not pixels, and preserves monitoring and dirty tracking.
/// MMIO and accesses straddling the end of system RAM keep the byte path.
///
/// Atomics: AMO and PTE A/D updates are host compare-exchange
/// operations on the RAM cells themselves (`RamStore::update_value`),
/// so they are atomic against plain stores from other harts and
/// DMA. LR/SC use the address space's exclusive monitor (every
/// store through the space breaks reservations). AMO/LR/SC to
/// non-RAM addresses fault, as the architecture requires for
/// regions without atomic support. `fence` is a full host fence;
/// `fence.i` bumps a shared generation so sibling harts drop stale
/// decoded blocks before their next run slice.
///
/// Known semantic gaps, documented in docs/architecture.md: brisk's
/// bus trait does not distinguish instruction fetch from data reads,
/// so fetch permission is not checked separately; and exceptions
/// vector into the guest when a trap vector is installed, surfacing
/// to the machine only when the guest has no handler.
struct SpaceBus<'a> {
    space: &'a AddressSpace,
    accesses: &'a mut AccessCache,
    ram_size: u64,
    ram_store: &'a RamStore,
    monitor: Option<&'a MonitorSlot>,
    icache_gen: &'a AtomicU64,
    seen_icache_gen: &'a mut u64,
}

impl SpaceBus<'_> {
    fn in_ram(&self, addr: u64, size: u8) -> bool {
        // Machine maps the permanent system RAM region starting at zero.
        addr.checked_add(u64::from(size))
            .is_some_and(|end| end <= self.ram_size)
    }

    #[inline]
    fn cached_access(&self, addr: u64, size: u8) -> bool {
        // Only little-endian RAM mappings live in this reserved window.
        // Keep the old byte path for unaligned accesses; the cache handles
        // unmapped addresses and invalidates mappings after hotplug.
        self.in_ram(addr, size)
            || (addr.wrapping_sub(crate::VRAM_WINDOW_BASE) < crate::VRAM_WINDOW_SIZE
                && addr.is_multiple_of(u64::from(size)))
    }
}

impl brisk::Bus for SpaceBus<'_> {
    fn read(&mut self, addr: u64, size: u8) -> Result<u64, brisk::BusError> {
        let attrs = MemAttrs::default().with_secure(true).with_privileged(true);
        let width = Width::from_bytes(u64::from(size)).ok_or(brisk::BusError::AccessFault)?;
        if self.cached_access(addr, size) {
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
        if self.cached_access(addr, size) {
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

    fn atomic_rmw(
        &mut self,
        addr: u64,
        size: u8,
        op: brisk::AtomicOp,
        operand: u64,
        order: brisk::MemOrder,
    ) -> Result<u64, brisk::BusError> {
        if !self.in_ram(addr, size) {
            return Err(brisk::BusError::AccessFault);
        }
        let width = Width::from_bytes(u64::from(size)).ok_or(brisk::BusError::AccessFault)?;
        order.fence_before();
        // Break reservations on both sides of the transfer, like a
        // plain store through the space.
        self.space.monitor().note_store(addr, u64::from(size));
        let updated = self
            .ram_store
            .update_value(addr, width, Endian::Little, |old| {
                op.compute(old, operand, size)
            })
            .map_err(|_| brisk::BusError::AccessFault)?;
        let old = match updated {
            Some(old) => old,
            None => {
                // Host cannot CAS this width/alignment: fall back to
                // a bus-locked read-modify-write (atomic against
                // other atomics; a racing plain store can still
                // interleave, the documented rsemu residual).
                let _guard = self.space.bus_lock().acquire();
                let attrs = MemAttrs::default().with_secure(true).with_privileged(true);
                let old = self
                    .accesses
                    .load(self.space, addr, width, attrs)
                    .map_err(|_| brisk::BusError::AccessFault)?;
                self.accesses
                    .write(
                        self.space,
                        addr,
                        width,
                        op.compute(old, operand, size),
                        attrs,
                    )
                    .map_err(|_| brisk::BusError::AccessFault)?;
                old
            }
        };
        self.space.monitor().note_store(addr, u64::from(size));
        order.fence_after();
        Ok(old)
    }

    fn compare_exchange(
        &mut self,
        addr: u64,
        size: u8,
        expected: u64,
        value: u64,
    ) -> Result<bool, brisk::BusError> {
        let bytes = u64::from(size);
        if !matches!(size, 4 | 8) || !addr.is_multiple_of(bytes) || !self.in_ram(addr, size) {
            return Err(brisk::BusError::AccessFault);
        }
        let width = if size == 4 { Width::U32 } else { Width::U64 };
        let monitor = self.space.monitor();
        let old = self
            .ram_store
            .update_value(addr, width, Endian::Little, |old| {
                if old == expected {
                    monitor.note_store(addr, bytes);
                    value
                } else {
                    old
                }
            })
            .map_err(|_| brisk::BusError::AccessFault)?
            .ok_or(brisk::BusError::AccessFault)?;

        let stored = old == expected;
        if stored {
            monitor.note_store(addr, bytes);
        }
        Ok(stored)
    }

    fn load_reserved(
        &mut self,
        addr: u64,
        size: u8,
        order: brisk::MemOrder,
    ) -> Result<u64, brisk::BusError> {
        if !self.in_ram(addr, size) {
            return Err(brisk::BusError::AccessFault);
        }
        // Reserve before reading, so a concurrent store cannot slip
        // between the read and the reservation.
        if let Some(monitor) = self.monitor {
            monitor.reserve(addr);
        }
        let result = self.read(addr, size);
        if result.is_err()
            && let Some(monitor) = self.monitor
        {
            monitor.clear();
        }
        order.fence_after();
        result
    }

    fn store_conditional(
        &mut self,
        addr: u64,
        size: u8,
        value: u64,
        order: brisk::MemOrder,
    ) -> Result<bool, brisk::BusError> {
        if !self.in_ram(addr, size) {
            return Err(brisk::BusError::AccessFault);
        }
        let Some(monitor) = self.monitor else {
            return Ok(false);
        };
        if !monitor.holds() {
            monitor.clear();
            return Ok(false);
        }
        let width = Width::from_bytes(u64::from(size)).ok_or(brisk::BusError::AccessFault)?;
        order.fence_before();
        // CAS on the value, re-checking the reservation on every
        // retry: a plain store that changed the value makes the CAS
        // fail and the retry observe the broken reservation. (A
        // same-value plain store racing the final CAS is the
        // documented rsemu residual.)
        let mut success = false;
        let updated = self
            .ram_store
            .update_value(addr, width, Endian::Little, |old| {
                if monitor.holds() {
                    success = true;
                    value
                } else {
                    success = false;
                    old
                }
            })
            .map_err(|_| brisk::BusError::AccessFault)?;
        if updated.is_none() {
            let _guard = self.space.bus_lock().acquire();
            if !monitor.holds() {
                monitor.clear();
                return Ok(false);
            }
            let attrs = MemAttrs::default().with_secure(true).with_privileged(true);
            self.accesses
                .write(self.space, addr, width, value, attrs)
                .map_err(|_| brisk::BusError::AccessFault)?;
            success = true;
        }
        monitor.clear();
        if success {
            self.space.monitor().note_store(addr, u64::from(size));
        }
        Ok(success)
    }

    fn reservation_clear(&mut self) {
        if let Some(monitor) = self.monitor {
            monitor.clear();
        }
    }

    fn fence_i(&mut self) {
        // Brisk has just invalidated this hart. Acknowledge only the
        // generation we publish here, never a later fence from a sibling.
        *self.seen_icache_gen = self
            .icache_gen
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
    }
}

pub struct RunResult {
    pub steps: usize,
    pub cycles: u64,
    pub exit: Option<Exit>,
}

impl Cpu {
    pub fn new(
        space: Arc<AddressSpace>,
        reset_vector: u64,
        id: u64,
        ram_size: u64,
        ram_store: Arc<RamStore>,
        icache_gen: Arc<AtomicU64>,
    ) -> Self {
        // 8-byte reservation granule (shift 3), RISC-V's minimum.
        let monitor = MonitorSlot::new(space.clone(), 3);
        let seen_icache_gen = icache_gen.load(Ordering::SeqCst);
        Self {
            core: Mutex::new(BriskCore {
                hart: brisk::Hart::with_config(id, reset_vector, brisk::Config::rv64gc()),
                space,
                ram_size,
                accesses: AccessCache::new(),
                ram_store,
                monitor,
                icache_gen,
                seen_icache_gen,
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
        let generation = core.icache_gen.load(Ordering::SeqCst);
        if generation != core.seen_icache_gen {
            core.seen_icache_gen = generation;
            core.hart.invalidate_cache();
        }
        let BriskCore {
            hart,
            space,
            ram_size,
            accesses,
            ram_store,
            monitor,
            icache_gen,
            seen_icache_gen,
            ..
        } = &mut *core;
        let result = hart.run(
            &mut SpaceBus {
                space,
                ram_size: *ram_size,
                accesses,
                ram_store,
                monitor: monitor.as_ref(),
                icache_gen,
                seen_icache_gen,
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
