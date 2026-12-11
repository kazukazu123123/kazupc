use crate::cpu::Cpu;
use crate::hart::{HartRunner, HartShared, LimiterDecision};
use rsemu_core::space::{AddressSpace, RamStore};
use std::{
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreState {
    Parked,
    Running,
    Paused,
    Halted,
    Waiting,
}

struct Control {
    state: CoreState,
    entry: Option<u64>,
    quit: bool,
    /// A batch is executing on the hart thread.
    busy: bool,
    /// Park was requested but the current batch has not finished.
    /// The reported state stays Running/Waiting until `busy`
    /// clears, so Parked is never reported for a hart that can
    /// still execute. MMIO park only sets this flag, which makes
    /// self-park and mutual park deadlock-free.
    stopping: bool,
}

impl Control {
    fn reported_state(&self) -> CoreState {
        if self.stopping && self.busy {
            CoreState::Running
        } else {
            self.state
        }
    }
}

pub(crate) struct Secondary {
    irq: Arc<LocalIrq>,
    control: Arc<(Mutex<Control>, Condvar)>,
    shared: Arc<HartShared>,
    thread: Option<JoinHandle<()>>,
}

impl Secondary {
    pub fn new(
        id: u32,
        space: Arc<AddressSpace>,
        ram_size: u64,
        shared: Arc<HartShared>,
        ram_store: Arc<RamStore>,
        icache_gen: Arc<AtomicU64>,
    ) -> Result<Self, String> {
        let control = Arc::new((
            Mutex::new(Control {
                state: CoreState::Parked,
                entry: None,
                quit: false,
                busy: false,
                stopping: false,
            }),
            Condvar::new(),
        ));
        let c = control.clone();
        let irq = Arc::new(LocalIrq::new());
        let local = irq.clone();
        let thread_shared = shared.clone();
        let thread = thread::Builder::new()
            .name(format!("kazupc-hart-{id}"))
            .spawn(move || {
                let mut cpu = None;
                let mut runner = HartRunner::new(thread_shared.clone());
                let (lock, wake) = &*c;
                loop {
                    let mut s = lock.lock().unwrap();
                    // Wait until runnable, servicing WFI wakeups.
                    while !s.quit && (s.state != CoreState::Running || s.stopping) {
                        if s.stopping && !s.busy {
                            s.state = CoreState::Parked;
                            s.stopping = false;
                            s.entry = None;
                            thread_shared.set_state(CoreState::Parked);
                            wake.notify_all();
                            continue;
                        }
                        if s.state == CoreState::Waiting && !s.stopping {
                            if local.pending() != 0 {
                                s.state = CoreState::Running;
                                thread_shared.set_state(CoreState::Running);
                                break;
                            }
                            let begin = Instant::now();
                            s = wake.wait_timeout(s, Duration::from_millis(1)).unwrap().0;
                            runner.note_wfi(begin.elapsed());
                            continue;
                        }
                        thread_shared.set_state(s.reported_state());
                        s = wake.wait(s).unwrap();
                    }
                    if s.quit {
                        break;
                    }
                    if let Some(entry) = s.entry.take() {
                        cpu = Some(Cpu::new(
                            space.clone(),
                            entry,
                            id as u64,
                            ram_size,
                            ram_store.clone(),
                            icache_gen.clone(),
                        ));
                        runner.reset();
                    }
                    let core = cpu.as_ref().expect("started core");
                    // Speed limiting is shared with hart 0 through
                    // HartRunner. While throttled, sleep on the
                    // condvar in 1 ms slices so park, pause, quit,
                    // and interrupts stay responsive.
                    let pending = local.pending();
                    let batch = match runner.begin(4096, pending != 0) {
                        LimiterDecision::Run(batch) => batch,
                        LimiterDecision::Wait(wait) => {
                            let slice = wait.min(Duration::from_millis(1));
                            let begin = Instant::now();
                            let (guard, _) = wake.wait_timeout(s, slice).unwrap();
                            s = guard;
                            runner.note_throttle(begin.elapsed());
                            drop(s);
                            continue;
                        }
                    };
                    s.busy = true;
                    thread_shared.set_state(CoreState::Running);
                    drop(s);
                    let pending = local.pending();
                    core.set_interrupt(8, pending & 8 != 0);
                    core.set_interrupt(128, pending & 128 != 0);
                    let begin = Instant::now();
                    let result = core.run(batch);
                    let busy_time = begin.elapsed();
                    let waiting = core.is_waiting() && result.exit.is_none();
                    runner.finish(result.steps, busy_time, waiting);
                    let mut s = lock.lock().unwrap();
                    s.busy = false;
                    if s.stopping {
                        s.state = CoreState::Parked;
                        s.stopping = false;
                        s.entry = None;
                    } else if s.state == CoreState::Running && result.exit.is_some() {
                        s.state = CoreState::Halted;
                    } else if s.state == CoreState::Running && waiting {
                        s.state = CoreState::Waiting;
                    }
                    thread_shared.set_state(s.reported_state());
                    wake.notify_all();
                    drop(s);
                    if !waiting {
                        thread::yield_now();
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            irq,
            control,
            shared,
            thread: Some(thread),
        })
    }

    pub fn state(&self) -> CoreState {
        self.control.0.lock().unwrap().reported_state()
    }

    pub fn start(&self, entry: u64) -> Result<(), String> {
        let mut s = self.control.0.lock().unwrap();
        if s.stopping || !matches!(s.state, CoreState::Parked | CoreState::Halted) {
            return Err("Core already active".into());
        }
        s.entry = Some(entry);
        s.state = CoreState::Running;
        self.shared.set_state(CoreState::Running);
        self.shared
            .generation
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.control.1.notify_one();
        Ok(())
    }

    pub fn pause(&self) {
        let mut s = self.control.0.lock().unwrap();
        if matches!(s.state, CoreState::Running | CoreState::Waiting) && !s.stopping {
            s.state = CoreState::Paused;
            while s.busy {
                s = self.control.1.wait(s).unwrap();
            }
            self.shared.set_state(CoreState::Paused);
        }
    }

    pub fn resume(&self) {
        let mut s = self.control.0.lock().unwrap();
        if s.state == CoreState::Paused {
            s.state = CoreState::Running;
            self.shared.set_state(CoreState::Running);
            // Drop any budget that could have accumulated.
            self.shared
                .generation
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            self.control.1.notify_one();
        }
    }

    /// Host park: request the stop and wait for the current
    /// batch to finish, so Parked means no longer executing.
    pub fn park(&self) {
        let mut s = self.control.0.lock().unwrap();
        if s.state == CoreState::Parked && !s.busy {
            s.stopping = false;
            self.shared.set_state(CoreState::Parked);
            return;
        }
        s.stopping = true;
        s.entry = None;
        self.control.1.notify_all();
        while s.busy {
            s = self.control.1.wait(s).unwrap();
        }
        s.state = CoreState::Parked;
        s.stopping = false;
        self.shared.set_state(CoreState::Parked);
        self.control.1.notify_all();
    }
}

impl Drop for Secondary {
    fn drop(&mut self) {
        {
            let mut s = self.control.0.lock().unwrap();
            s.quit = true;
            s.stopping = true;
            self.control.1.notify_all();
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
use crate::{BusError, MemAttrs, MemOps, MemResult};
use std::sync::{
    Weak,
    atomic::{AtomicBool, Ordering},
};

pub const SMP_SIZE: u64 = 0x1000;

pub(crate) struct Smp {
    irqs: Vec<Arc<LocalIrq>>,
    cores: Vec<Weak<(Mutex<Control>, Condvar)>>,
    enabled: AtomicBool,
    entries: Mutex<Vec<u64>>,
}

impl std::fmt::Debug for Smp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Smp").finish()
    }
}

impl Smp {
    pub fn new(cores: &[Secondary]) -> Self {
        Self {
            irqs: std::iter::once(Arc::new(LocalIrq::new()))
                .chain(cores.iter().map(|c| c.irq.clone()))
                .collect(),
            cores: cores.iter().map(|c| Arc::downgrade(&c.control)).collect(),
            enabled: AtomicBool::new(false),
            entries: Mutex::new(vec![0; cores.len()]),
        }
    }

    pub fn enable(&self, v: bool) {
        self.enabled.store(v, Ordering::Release);
    }

    pub fn reset(&self) {
        self.entries.lock().unwrap().fill(0);
        for irq in &self.irqs {
            irq.reset();
        }
    }
}

impl MemOps for Smp {
    fn read(&self, o: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        if o >= 0x800 {
            return self.irq_read(o, d);
        }
        if d.len() != 4 || o % 4 != 0 {
            return Err(BusError::BadAccess);
        }

        let v = match o {
            0 => 1,
            4 => self.cores.len() as u32 + 1,
            _ if o >= 32 => {
                let id = ((o - 32) / 16) as usize;
                let reg = (o - 32) % 16;
                if id == 0 {
                    match reg {
                        0 => {
                            if self.enabled.load(Ordering::Acquire) {
                                1
                            } else {
                                0
                            }
                        }
                        _ => 0,
                    }
                } else {
                    let c = self
                        .cores
                        .get(id - 1)
                        .and_then(Weak::upgrade)
                        .ok_or(BusError::BadAccess)?;
                    match reg {
                        0 => c.0.lock().unwrap().reported_state() as u32,
                        4 => self.entries.lock().unwrap()[id - 1] as u32,
                        8 => (self.entries.lock().unwrap()[id - 1] >> 32) as u32,
                        12 => 0,
                        _ => return Err(BusError::BadAccess),
                    }
                }
            }
            _ => 0,
        };
        d.copy_from_slice(&v.to_le_bytes());
        Ok(())
    }

    fn write(&self, o: u64, d: &[u8], _: MemAttrs) -> MemResult {
        if o >= 0x800 {
            return self.irq_write(o, d);
        }
        if d.len() != 4 || o < 48 || o % 4 != 0 || !self.enabled.load(Ordering::Acquire) {
            return Err(BusError::BadAccess);
        }
        let id = ((o - 32) / 16) as usize;
        let reg = (o - 32) % 16;
        let v = u32::from_le_bytes(d.try_into().unwrap());
        let c = self
            .cores
            .get(id - 1)
            .and_then(Weak::upgrade)
            .ok_or(BusError::BadAccess)?;
        match reg {
            4 | 8 => {
                let mut e = self.entries.lock().unwrap();
                let a = &mut e[id - 1];
                if reg == 4 {
                    *a = (*a & 0xffffffff00000000) | v as u64
                } else {
                    *a = (*a & 0xffffffff) | ((v as u64) << 32)
                }
            }
            12 => {
                let mut s = c.0.lock().unwrap();
                if !self.enabled.load(Ordering::Acquire) {
                    return Err(BusError::BadAccess);
                }
                match v {
                    1 => {
                        let entry = self.entries.lock().unwrap()[id - 1];
                        if entry % 2 != 0
                            || !matches!(s.state, CoreState::Parked | CoreState::Halted)
                        {
                            return Err(BusError::BadAccess);
                        }
                        if s.stopping {
                            return Err(BusError::BadAccess);
                        }
                        s.entry = Some(entry);
                        s.state = CoreState::Running;
                        c.1.notify_one();
                    }
                    2 => {
                        // Request only; the hart thread reports
                        // Parked after its current batch. Waiting
                        // here would deadlock on self-park.
                        s.stopping = true;
                        s.entry = None;
                        c.1.notify_all();
                    }
                    _ => return Err(BusError::BadAccess),
                }
            }
            _ => return Err(BusError::BadAccess),
        }
        Ok(())
    }
}

use std::sync::atomic::AtomicU64;

struct LocalIrq {
    ipi: AtomicBool,
    compare: AtomicU64,
    epoch: Mutex<Instant>,
}

impl LocalIrq {
    fn new() -> Self {
        Self {
            ipi: AtomicBool::new(false),
            compare: AtomicU64::new(u64::MAX),
            epoch: Mutex::new(Instant::now()),
        }
    }

    fn now(&self) -> u64 {
        self.epoch.lock().unwrap().elapsed().as_micros() as u64
    }

    fn pending(&self) -> u64 {
        (if self.ipi.load(Ordering::Acquire) {
            8
        } else {
            0
        }) | (if self.now() >= self.compare.load(Ordering::Acquire) {
            128
        } else {
            0
        })
    }

    fn reset(&self) {
        self.ipi.store(false, Ordering::Release);
        self.compare.store(u64::MAX, Ordering::Release);
        *self.epoch.lock().unwrap() = Instant::now();
    }
}

impl Smp {
    pub fn pending(&self, id: usize) -> u64 {
        self.irqs[id].pending()
    }

    fn irq_read(&self, o: u64, d: &mut [u8]) -> MemResult {
        let id = ((o - 0x800) / 32) as usize;
        let r = (o - 0x800) % 32;
        let q = self.irqs.get(id).ok_or(BusError::BadAccess)?;
        match (r, d.len()) {
            (0, 4) => d.copy_from_slice(&(q.ipi.load(Ordering::Acquire) as u32).to_le_bytes()),
            (4, 4) => d.copy_from_slice(&(q.pending() as u32).to_le_bytes()),
            (8, 8) => d.copy_from_slice(&q.now().to_le_bytes()),
            (16, 8) => d.copy_from_slice(&q.compare.load(Ordering::Acquire).to_le_bytes()),
            _ => return Err(BusError::BadAccess),
        }
        Ok(())
    }

    fn irq_write(&self, o: u64, d: &[u8]) -> MemResult {
        let id = ((o - 0x800) / 32) as usize;
        let r = (o - 0x800) % 32;
        let q = self.irqs.get(id).ok_or(BusError::BadAccess)?;
        match (r, d.len()) {
            (0, 4) => q.ipi.store(
                u32::from_le_bytes(d.try_into().unwrap()) != 0,
                Ordering::Release,
            ),
            (16, 8) => q
                .compare
                .store(u64::from_le_bytes(d.try_into().unwrap()), Ordering::Release),
            _ => return Err(BusError::BadAccess),
        }
        if id > 0 {
            if let Some(c) = self.cores[id - 1].upgrade() {
                c.1.notify_one();
            }
        }
        Ok(())
    }
}
