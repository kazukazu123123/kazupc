use crate::devices::display::{
    Display, DisplayConfig, DisplayId, DisplayInfo, Frame, capture_buffer, mode_len,
};
use crate::{
    cpu::Cpu,
    devices::{console::Console, ram::Ram},
};
use rsemu_core::{
    exec::Exit,
    space::{AddressSpace, MappingId, MemAttrs, MemOps, MemResult, Region},
};
use std::collections::BTreeMap;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

pub const RAM_SIZE: u64 = 0x10000;
pub const RAM_BASE: u64 = 0;
pub const CONSOLE_ADDR: u64 = 0x1000_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Stopped,
    Running,
    Paused,
}

#[derive(Debug)]
pub enum StopReason {
    CpuExit(Exit),
    StepBudget,
    Requested,
}

#[derive(Debug)]
pub struct StoppedEvent {
    pub steps: usize,
    pub cycles: u64,
    pub reason: StopReason,
}

type Handler<T> = Box<dyn FnMut(&T)>;

#[derive(Debug, Clone, Copy)]
pub struct KazuPCConfig {
    pub cores: u32,
    pub ram_size: u64,
    pub speed: u64,
    pub console_addr: u64,
}

impl Default for KazuPCConfig {
    fn default() -> Self {
        Self {
            cores: 1,
            ram_size: RAM_SIZE,
            speed: 0,
            console_addr: CONSOLE_ADDR,
        }
    }
}

pub struct KazuPC {
    secondary: Vec<crate::smp::Secondary>,
    smp: Arc<crate::smp::Smp>,
    displays: BTreeMap<DisplayId, Display>,
    next_generation: u64,
    display_added: Vec<Handler<DisplayInfo>>,
    display_removed: Vec<Handler<DisplayInfo>>,
    frame_handlers: Vec<Handler<Arc<Frame>>>,
    config: KazuPCConfig,
    cpu: Cpu,
    reset_vector: u64,
    system: Option<Arc<crate::devices::system::SystemController>>,
    bus: Arc<crate::devices::bus::Bus>,
    mmio: crate::devices::bus::BarAllocator,
    vram: crate::devices::bus::BarAllocator,
    device_resets: Vec<Box<dyn Fn()>>,
    input_irq: Arc<crate::InterruptSignal>,
    mouse: Option<Arc<crate::Mouse>>,
    keyboard: Option<Arc<crate::Keyboard>>,
    timer: Option<Arc<crate::devices::timer::Timer>>,
    storage: Option<Arc<crate::StorageController>>,
    rtc: Option<Arc<crate::devices::rtc::Rtc>>,
    audio: Option<Arc<crate::devices::audio::Audio>>,
    space: Arc<AddressSpace>,
    _ram: Ram,
    icache_gen: Arc<AtomicU64>,
    state: State,
    steps: usize,
    cycles: u64,
    /// Per-hart speed limit in instructions per second, shared
    /// with every hart runner; zero means unlimited.
    speed: Arc<AtomicU64>,
    harts: Vec<Arc<crate::hart::HartShared>>,
    hart0: crate::hart::HartRunner,
    exec_time: Duration,
    started: Vec<Handler<()>>,
    stopped: Vec<Handler<StoppedEvent>>,
    paused: Vec<Handler<()>>,
    resumed: Vec<Handler<()>>,
    reset_handlers: Vec<Handler<()>>,
    exceptions: Vec<Handler<Exit>>,
    last_exit: Option<Exit>,
}

impl Default for KazuPC {
    fn default() -> Self {
        Self::new(KazuPCConfig::default()).expect("default configuration")
    }
}

impl KazuPC {
    pub fn new(config: KazuPCConfig) -> Result<Self, String> {
        if config.ram_size == 0
            || config.ram_size > config.console_addr
            || config.console_addr == u64::MAX
        {
            return Err("Invalid RAM size or overlapping console address".into());
        }
        if !(1..=64).contains(&config.cores) {
            return Err("Core count must be 1..=64".into());
        }
        let ram = Ram::new(config.ram_size)?;
        let space = Arc::new(AddressSpace::new("mem", 64));
        {
            let mut t = space.topology();
            t.map(ram.region(), RAM_BASE)
                .map_err(|e| format!("{e:?}"))?;
            t.map(Console::region(), config.console_addr)
                .map_err(|e| format!("{e:?}"))?;
        }
        let bus = Arc::new(crate::devices::bus::Bus::default());
        space
            .topology()
            .map(
                Region::io("kazupc-bus", crate::BUS_SIZE, bus.clone()),
                crate::BUS_BASE,
            )
            .map_err(|e| format!("{e:?}"))?;
        // Devices declare only class and size; the host assigns
        // BARs from the MMIO window like PCI enumeration. The bus
        // configuration window itself is reserved inside it.
        let mut mmio = crate::devices::bus::BarAllocator::new(
            crate::MMIO_WINDOW_BASE,
            crate::MMIO_WINDOW_SIZE,
        );
        mmio.reserve(crate::BUS_BASE, crate::BUS_SIZE);
        let vram = crate::devices::bus::BarAllocator::new(
            crate::VRAM_WINDOW_BASE,
            crate::VRAM_WINDOW_SIZE,
        );
        let speed = Arc::new(AtomicU64::new(config.speed));
        let harts: Vec<_> = (0..config.cores)
            .map(|id| Arc::new(crate::hart::HartShared::new(id, speed.clone())))
            .collect();
        let icache_gen = Arc::new(AtomicU64::new(0));
        let secondary = (1..config.cores)
            .map(|id| {
                crate::smp::Secondary::new(
                    id,
                    space.clone(),
                    config.ram_size,
                    harts[id as usize].clone(),
                    ram.store(),
                    icache_gen.clone(),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let smp = Arc::new(crate::smp::Smp::new(&secondary));
        let smp_base = mmio.allocate(crate::SMP_SIZE)?;
        let mapping = space
            .topology()
            .map(Region::io("smp", crate::SMP_SIZE, smp.clone()), smp_base)
            .map_err(|e| format!("{e:?}"))?;
        bus.add(
            mapping,
            crate::DeviceClass::Smp,
            smp_base,
            crate::SMP_SIZE,
            0,
        );
        Ok(Self {
            smp,
            secondary,
            displays: BTreeMap::new(),
            next_generation: 0,
            display_added: vec![],
            display_removed: vec![],
            frame_handlers: vec![],
            config,
            input_irq: Arc::default(),
            mouse: None,
            keyboard: None,
            timer: None,
            storage: None,
            rtc: None,
            audio: None,
            cpu: Cpu::new(
                space.clone(),
                RAM_BASE,
                0,
                config.ram_size,
                ram.store(),
                icache_gen.clone(),
            ),
            reset_vector: RAM_BASE,
            system: None,
            bus,
            mmio,
            vram,
            device_resets: vec![],
            space,
            _ram: ram,
            icache_gen,
            state: State::Stopped,
            steps: 0,
            cycles: 0,
            hart0: crate::hart::HartRunner::new(harts[0].clone()),
            harts,
            speed,
            exec_time: Duration::ZERO,
            started: vec![],
            stopped: vec![],
            paused: vec![],
            resumed: vec![],
            reset_handlers: vec![],
            exceptions: vec![],
            last_exit: None,
        })
    }

    pub fn install_firmware(&mut self, address: u64, bytes: &[u8]) -> Result<(), String> {
        if self.state != State::Stopped || bytes.is_empty() {
            return Err("Invalid firmware or running PC".into());
        }
        // Firmware ROM must stay out of the auto-assigned BAR
        // windows so enumeration can never collide with it.
        let end = address
            .checked_add(bytes.len() as u64)
            .ok_or("Firmware address overflow")?;
        for (base, size) in [
            (crate::MMIO_WINDOW_BASE, crate::MMIO_WINDOW_SIZE),
            (crate::VRAM_WINDOW_BASE, crate::VRAM_WINDOW_SIZE),
        ] {
            if address < base + size && base < end {
                return Err("Firmware overlaps an auto-assigned BAR window".into());
            }
        }
        use rsemu_core::space::{RomStore, RomWrite};
        self.space
            .topology()
            .map(
                Region::rom(
                    "firmware",
                    Arc::new(RomStore::new(bytes.to_vec())),
                    RomWrite::Fault,
                ),
                address,
            )
            .map_err(|e| format!("{e:?}"))?;
        self.reset_vector = address;
        self.cpu = Cpu::new(
            self.space.clone(),
            address,
            0,
            self.config.ram_size,
            self._ram.store(),
            self.icache_gen.clone(),
        );
        Ok(())
    }

    pub fn core_count(&self) -> u32 {
        self.config.cores
    }

    pub fn core_state(&self, id: u32) -> Option<crate::CoreState> {
        if id == 0 {
            return Some(match self.state {
                State::Stopped => crate::CoreState::Parked,
                State::Running if self.cpu.is_waiting() => crate::CoreState::Waiting,
                State::Running => crate::CoreState::Running,
                State::Paused => crate::CoreState::Paused,
            });
        }
        self.secondary.get((id - 1) as usize).map(|c| c.state())
    }

    pub fn start_core(&self, id: u32, entry: u64) -> Result<(), String> {
        if self.state != State::Running || id == 0 || !entry.is_multiple_of(2) {
            return Err("Invalid core start".into());
        }
        self.secondary
            .get((id - 1) as usize)
            .ok_or("Invalid core ID")?
            .start(entry)
    }

    pub fn park_core(&self, id: u32) -> Result<(), String> {
        if id == 0 {
            return Err("Cannot park boot core".into());
        }
        self.secondary
            .get((id - 1) as usize)
            .ok_or("Invalid core ID")?
            .park();
        Ok(())
    }

    pub fn ram_size(&self) -> u64 {
        self.config.ram_size
    }

    pub fn console_addr(&self) -> u64 {
        self.config.console_addr
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn on_started(&mut self, f: impl FnMut(&()) + 'static) {
        self.started.push(Box::new(f));
    }

    pub fn on_stopped(&mut self, f: impl FnMut(&StoppedEvent) + 'static) {
        self.stopped.push(Box::new(f));
    }

    pub fn on_paused(&mut self, f: impl FnMut(&()) + 'static) {
        self.paused.push(Box::new(f));
    }

    pub fn on_resumed(&mut self, f: impl FnMut(&()) + 'static) {
        self.resumed.push(Box::new(f));
    }

    pub fn on_reset(&mut self, f: impl FnMut(&()) + 'static) {
        self.reset_handlers.push(Box::new(f));
    }

    pub fn on_exception(&mut self, f: impl FnMut(&Exit) + 'static) {
        self.exceptions.push(Box::new(f));
    }

    pub fn start(&mut self) {
        if self.state != State::Stopped {
            return;
        }
        self.steps = 0;
        self.cycles = 0;
        for hart in &self.harts {
            hart.reset();
        }
        self.hart0.reset();
        self.harts[0].set_state(crate::CoreState::Running);
        self.last_exit = None;
        self.state = State::Running;
        self.smp.enable(true);
        for f in &mut self.started {
            f(&());
        }
    }

    pub fn pause(&mut self) {
        if self.state == State::Running {
            for c in &self.secondary {
                c.pause();
            }
            self.state = State::Paused;
            self.harts[0].set_state(crate::CoreState::Paused);
            self.smp.enable(false);
            for f in &mut self.paused {
                f(&());
            }
        }
    }

    pub fn resume(&mut self) {
        if self.state == State::Paused {
            for c in &self.secondary {
                c.resume();
            }
            self.state = State::Running;
            self.harts[0].set_state(crate::CoreState::Running);
            self.hart0.reset();
            self.smp.enable(true);
            for f in &mut self.resumed {
                f(&());
            }
        }
    }

    fn finish(&mut self, reason: StopReason) {
        self.smp.enable(false);
        for c in &self.secondary {
            c.park();
        }
        self.state = State::Stopped;
        self.harts[0].set_state(crate::CoreState::Parked);
        let event = StoppedEvent {
            steps: self.steps,
            cycles: self.cycles,
            reason,
        };
        for f in &mut self.stopped {
            f(&event);
        }
    }

    pub fn stop(&mut self) {
        if self.state != State::Stopped {
            self.finish(StopReason::Requested);
        }
    }

    /// Park the mouse at the center of display 0 (or the first
    /// display) in absolute coordinates.
    fn center_mouse(&self) {
        let (Some(mouse), Some(display)) = (&self.mouse, self.displays.values().next()) else {
            return;
        };
        let (width, height) = *display.mode.lock().unwrap();
        mouse.center(width as i32 / 2, height as i32 / 2);
    }

    /// Warm reset: retain RAM, ROM and NVRAM; reset built-in devices.
    pub fn reset(&mut self) {
        self.stop();
        self.smp.reset();
        self.cpu = Cpu::new(
            self.space.clone(),
            self.reset_vector,
            0,
            self.config.ram_size,
            self._ram.store(),
            self.icache_gen.clone(),
        );
        // Displays return to their configured mode on reset;
        // a guest-selected resolution does not survive a reboot.
        // Present::reset below does the same for its scanout
        // state, and displays without a present device rely on
        // this alone.
        for d in self.displays.values() {
            *d.mode.lock().unwrap() = (d.info.width, d.info.height);
        }
        for reset in &self.device_resets {
            reset();
        }
        if let Some(t) = &self.timer {
            t.reset();
        }
        self.input_irq.reset();
        self.center_mouse();
        if let Some(s) = &self.system {
            s.take();
        }
        for d in self.displays.values_mut() {
            let (width, height) = *d.mode.lock().unwrap();
            // Clear the active mode only; the rest of the VRAM
            // capacity is not scanned out and may sit next to
            // other device mappings in small test layouts.
            let pixels = vec![0; mode_len((width, height))];
            self.space
                .write_bytes(d.info.vram_addr, &pixels, MemAttrs::DEBUG)
                .expect("mapped VRAM");
            // The reset frame carries the present flip counter,
            // like capture_frame: using the display's static
            // generation here sent the frame generation backwards
            // (and could collide with the last drawn generation),
            // so hosts skipped the reset frame and kept scaling
            // the guest's last mode into the restored window.
            let generation = if let Some((_, p, last)) = &mut d.present {
                *last = p.reset();
                *last
            } else {
                d.info.generation
            };
            d.last_capture = None;
            d.last_frame = None;
            d.spare_pixels = Vec::new();
            d.next_vsync = None;
            if !self.frame_handlers.is_empty() {
                let (width, height) = *d.mode.lock().unwrap();
                let frame = Arc::new(Frame {
                    display_id: d.info.id,
                    generation,
                    width,
                    height,
                    pixels: vec![0; mode_len((width, height))],
                });
                for f in &mut self.frame_handlers {
                    f(&frame);
                }
            }
        }
        self.steps = 0;
        self.cycles = 0;
        for hart in &self.harts {
            hart.reset();
        }
        self.hart0.reset();
        for f in &mut self.reset_handlers {
            f(&());
        }
    }

    /// Per-hart speed limit in instructions per second, applied
    /// independently to every hart; zero means unlimited. A
    /// runtime change takes effect on all harts without letting
    /// accumulated budget burst.
    pub fn set_speed(&mut self, steps_per_second: u64) {
        self.speed.store(steps_per_second, Ordering::Release);
    }

    pub fn speed(&self) -> u64 {
        self.speed.load(Ordering::Acquire)
    }

    /// Per-hart metrics over the interval since the previous
    /// metrics snapshot. See `HartMetrics` for definitions.
    pub fn hart_metrics(&self, id: u32) -> Option<crate::HartMetrics> {
        self.harts
            .get(id as usize)
            .map(|hart| hart.snapshot(Instant::now()))
    }

    /// All-hart metrics sampled at one instant. Total IPS is
    /// the sum of the per-hart rates, so it always agrees with
    /// the hart rows even when a hart returns its cached rates
    /// inside the minimum sample interval.
    pub fn machine_metrics(&self) -> crate::MachineMetrics {
        let now = Instant::now();
        let harts: Vec<_> = self.harts.iter().map(|hart| hart.snapshot(now)).collect();
        let count = harts.len().max(1) as f64;
        crate::MachineMetrics {
            total_ips: harts.iter().map(|h| h.ips).sum(),
            average_usage_percent: harts.iter().map(|h| h.usage_percent).sum::<f64>() / count,
            max_busy_percent: harts.iter().map(|h| h.busy_percent).fold(0.0, f64::max),
            running_harts: harts
                .iter()
                .filter(|h| h.state == crate::CoreState::Running)
                .count(),
            waiting_harts: harts
                .iter()
                .filter(|h| h.state == crate::CoreState::Waiting)
                .count(),
            stopped_harts: harts
                .iter()
                .filter(|h| {
                    matches!(
                        h.state,
                        crate::CoreState::Parked
                            | crate::CoreState::Paused
                            | crate::CoreState::Halted
                    )
                })
                .count(),
            harts,
        }
    }

    /// Host time spent executing guest code since the last call,
    /// excluding speed-limit pacing sleeps.
    pub fn take_exec_time(&mut self) -> Duration {
        std::mem::take(&mut self.exec_time)
    }

    /// Total guest instructions executed by all harts since the
    /// last reset or start.
    pub fn total_steps(&self) -> usize {
        self.harts
            .iter()
            .map(|hart| hart.instructions())
            .sum::<u64>()
            .min(usize::MAX as u64) as usize
    }

    /// Execute a cooperative slice; does not stop on slice exhaustion.
    pub fn is_waiting(&self) -> bool {
        self.cpu.is_waiting()
    }

    /// Snapshot of the boot hart for the CPU State window.
    pub fn cpu_snapshot(&self) -> crate::CpuSnapshot {
        self.cpu.snapshot()
    }

    /// The CPU exit that stopped the machine, if any. Cleared on start.
    pub fn last_exit(&self) -> Option<Exit> {
        self.last_exit
    }

    pub(crate) fn set_interrupt(&self, mask: u64, asserted: bool) {
        self.cpu.set_interrupt(mask, asserted);
    }

    /// Add the system controller; returns its assigned BAR base.
    pub fn add_system_controller(&mut self) -> Result<u64, String> {
        if self.system.is_some() {
            return Err("System controller already mapped".into());
        }
        let s = Arc::new(crate::devices::system::SystemController::default());
        if let Some(keyboard) = &self.keyboard {
            s.connect_keyboard(keyboard.clone());
        }
        if let Some(mouse) = &self.mouse {
            s.connect_mouse(mouse.clone());
        }
        let (_, base) = self.add_device("system", 4, s.clone())?;
        self.system = Some(s);
        Ok(base)
    }

    /// Add the interrupt controller; returns its assigned base.
    pub fn add_interrupt_controller(&mut self) -> Result<u64, String> {
        let (_, base) = self.add_device("interrupt-controller", 8, self.input_irq.clone())?;
        Ok(base)
    }

    /// Add the timer; returns its assigned BAR base.
    pub fn add_timer(&mut self) -> Result<u64, String> {
        if self.timer.is_some() {
            return Err("Timer already mapped".into());
        }
        let timer = Arc::new(crate::devices::timer::Timer::default());
        let (_, base) = self.add_device("timer", 16, timer.clone())?;
        self.timer = Some(timer);
        Ok(base)
    }

    /// Add the real-time clock; returns its assigned BAR base.
    pub fn add_rtc(&mut self) -> Result<u64, String> {
        if self.rtc.is_some() {
            return Err("RTC already mapped".into());
        }
        let rtc = Arc::new(crate::devices::rtc::Rtc::default());
        let (_, base) = self.add_device("rtc", crate::RTC_SIZE, rtc.clone())?;
        self.rtc = Some(rtc.clone());
        self.device_resets.push(Box::new(move || rtc.reset()));
        Ok(base)
    }

    /// Add the audio device; returns its handle for host
    /// playback/tests. The assigned BAR base is discoverable
    /// through the bus (class Audio).
    pub fn add_audio(&mut self) -> Result<Arc<crate::devices::audio::Audio>, String> {
        if self.audio.is_some() {
            return Err("Audio already mapped".into());
        }
        let audio = Arc::new(crate::devices::audio::Audio::new(
            &self.space,
            self.config.ram_size,
            self.input_irq.clone(),
        ));
        self.add_device("audio", crate::AUDIO_SIZE, audio.clone())?;
        self.audio = Some(audio.clone());
        let reset = audio.clone();
        self.device_resets.push(Box::new(move || reset.reset()));
        Ok(audio)
    }

    pub fn enable_storage(&mut self) -> Result<Arc<crate::StorageController>, String> {
        if self.storage.is_some() {
            return Err("Storage controller already enabled".into());
        }
        let c = Arc::new(crate::StorageController::new(
            &self.space,
            self.config.ram_size,
            self.input_irq.clone(),
        ));
        self.add_device("storage", crate::STORAGE_MMIO_SIZE, c.clone())?;
        self.storage = Some(c.clone());
        let reset = c.clone();
        self.device_resets.push(Box::new(move || reset.reset()));
        Ok(c)
    }

    /// Vblank: flip each display's queued frame to scanout, then
    /// raise its vsync IRQ bit (8 << display index) on the refresh
    /// grid. Guests pace animation by waiting for this interrupt
    /// instead of running their own timer, and a guest waking on
    /// vsync sees its previous frame already on screen.
    fn service_vsync(&mut self) {
        let now = Instant::now();
        for (index, d) in self.displays.values_mut().enumerate() {
            let interval = Duration::from_secs_f64(1.0 / f64::from(d.info.refresh_rate));
            let mut deadline = d.next_vsync.unwrap_or(now + interval);
            if now >= deadline {
                if let Some((_, p, _)) = &d.present {
                    p.flip();
                }
                self.input_irq.notify(8 << index);
                while deadline <= now {
                    deadline += interval;
                }
            }
            d.next_vsync = Some(deadline);
        }
    }

    pub fn wait_for_work(&self, limit: Duration) {
        let vsync = self
            .displays
            .values()
            .filter_map(|d| d.next_vsync)
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
            .min();
        let timeout = self
            .timer
            .as_ref()
            .map(|t| Duration::from_micros(t.remaining()))
            .unwrap_or(limit)
            .min(limit)
            .min(vsync.unwrap_or(limit));
        // Silent (timed) audio consumption drains the ring in
        // service(); wake often enough to keep it paced.
        let timeout = if self.audio.as_ref().is_some_and(|a| a.is_running()) {
            timeout.min(Duration::from_millis(10))
        } else {
            timeout
        };
        // An expired timer the guest ignores (wfi with MTIE clear)
        // would otherwise make the worker spin at full CPU: the
        // deadline is already visible to the guest, so a short wait
        // only paces the host loop. Input still wakes it instantly.
        let timeout = if timeout.is_zero() {
            Duration::from_millis(2)
        } else {
            timeout
        };
        self.input_irq.wait(timeout);
    }

    /// Execute one cooperative slice of hart 0 and return the
    /// instructions executed. Secondary harts run on their own
    /// threads under the same per-hart speed limit. When hart 0
    /// is throttled, this waits at most 10 ms (waking early on
    /// input) and may return zero; callers should loop.
    /// `tick(0)` only services devices (including vsync flips)
    /// and executes no guest instructions.
    pub fn tick(&mut self, max_steps: usize) -> usize {
        self.tick_inner(max_steps).0
    }

    fn service_system_command(&mut self, executed: usize) -> bool {
        use crate::devices::system::{COMMAND_RESET, COMMAND_STOP};

        let restart = match self.system.as_ref().map_or(0, |s| s.take()) {
            COMMAND_RESET => true,
            COMMAND_STOP => false,
            _ => return false,
        };
        self.steps = self.steps.saturating_add(executed);
        self.reset();
        if restart {
            self.start();
        }
        true
    }

    fn tick_inner(&mut self, max_steps: usize) -> (usize, bool) {
        if self.state != State::Running {
            return (0, false);
        }
        // A command can arrive from a secondary hart while hart 0 is in
        // WFI or the caller is servicing devices without running any code.
        if self.service_system_command(0) {
            return (0, false);
        }
        if let Some(storage) = &self.storage {
            storage.service();
        }
        if let Some(audio) = &self.audio {
            audio.service();
        }
        self.service_vsync();
        let input = self.input_irq.pending();
        let timer = self.timer.as_ref().is_some_and(|t| t.remaining() == 0);
        self.set_interrupt(1 << 11, input);
        let local = self.smp.pending(0);
        self.set_interrupt(8, local & 8 != 0);
        self.set_interrupt(1 << 7, timer || local & 128 != 0);
        let interrupt = input || timer || local != 0;
        if max_steps == 0 {
            // Device service only (above): the speed limiter
            // would clamp a zero budget up to one instruction,
            // which can trap and stop the machine before the
            // next vsync flip is ever serviced.
            return (0, self.is_waiting() && !interrupt);
        }
        if self.is_waiting() && !interrupt {
            self.harts[0].set_state(crate::CoreState::Waiting);
            return (0, true);
        }
        let batch = match self.hart0.begin(max_steps, interrupt) {
            crate::hart::LimiterDecision::Run(batch) => batch,
            crate::hart::LimiterDecision::Wait(wait) => {
                // Sleep in a bounded slice so host commands and
                // interrupts stay responsive at very low limits.
                let slice = wait.min(Duration::from_millis(10));
                self.input_irq.wait_throttle(slice);
                return (0, false);
            }
        };
        self.harts[0].set_state(crate::CoreState::Running);
        let begin = Instant::now();
        let result = self.cpu.run(batch);
        let exec = begin.elapsed();
        let waiting = self.cpu.is_waiting() && result.exit.is_none();
        self.hart0.finish(result.steps, exec, waiting);
        if waiting {
            self.harts[0].set_state(crate::CoreState::Waiting);
        }
        if self.service_system_command(result.steps) {
            return (result.steps, false);
        }
        self.steps = self.steps.saturating_add(result.steps);
        self.cycles = self.cycles.saturating_add(result.cycles);
        self.exec_time += exec;
        if let Some(exit) = result.exit {
            for f in &mut self.exceptions {
                f(&exit);
            }
            self.last_exit = Some(exit);
            self.finish(StopReason::CpuExit(exit));
        }
        (result.steps, waiting)
    }

    pub fn run(&mut self) {
        self.run_for(10_000);
    }

    pub fn run_for(&mut self, max_steps: usize) {
        self.start();
        if self.state != State::Running {
            return;
        }
        let mut left = max_steps;
        while left > 0 && self.state == State::Running {
            let chunk = left.min(1024);
            let (steps, waiting) = self.tick_inner(chunk);
            if steps == 0 && waiting {
                // WFI with nothing to wake it: the budget is
                // considered spent, as before.
                break;
            }
            left -= steps.min(left);
        }
        if self.state == State::Running {
            self.finish(StopReason::StepBudget);
        }
    }

    pub fn read_memory(&self, address: u64, size: usize) -> MemResult<Vec<u8>> {
        let mut data = vec![0; size];
        self.space.read_bytes(address, &mut data, MemAttrs::DEBUG)?;
        Ok(data)
    }

    pub fn write_memory(&self, address: u64, data: &[u8]) -> MemResult {
        self.space.write_bytes(address, data, MemAttrs::DEBUG)
    }

    pub fn load_program(&self, program: &[u32]) -> MemResult {
        let data: Vec<u8> = program.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.write_memory(RAM_BASE, &data)
    }

    /// Add a display. Allowed while stopped or paused (hotplug:
    /// pause first so no hart is executing against the address
    /// space while mappings change; hart 0 only runs inside
    /// `tick`, so the caller thread is the only hart-0 executor).
    /// The guest sees the new present/GPU devices on its next bus
    /// enumeration; there is no hotplug interrupt.
    pub fn add_display(&mut self, config: DisplayConfig) -> Result<DisplayId, String> {
        if self.state == State::Running {
            return Err("Pause CPU before adding display".into());
        }
        let id = (0..=u32::MAX)
            .find(|id| !self.displays.contains_key(id))
            .ok_or("No free display ID")?;
        let generation = self
            .next_generation
            .checked_add(1)
            .ok_or("Generation exhausted")?;
        let vram = crate::devices::display::allocate(config)?;
        let region = Region::ram("display-vram", vram.clone());
        let vram_addr = self
            .vram
            .allocate(crate::devices::display::VRAM_CAPACITY as u64)?;
        let mapping = match self.space.topology().map(region, vram_addr) {
            Ok(mapping) => mapping,
            Err(e) => {
                self.vram
                    .release(vram_addr, crate::devices::display::VRAM_CAPACITY as u64);
                return Err(format!("{e:?}"));
            }
        };
        let info = DisplayInfo {
            id,
            generation,
            width: config.width,
            height: config.height,
            vram_addr,
            refresh_rate: config.refresh_rate,
        };
        self.next_generation = generation;
        self.displays.insert(
            id,
            Display {
                info,
                mode: Arc::new(Mutex::new((config.width, config.height))),
                mapping,
                vram,
                last_capture: None,
                last_frame: None,
                spare_pixels: Vec::new(),
                next_vsync: None,
                present: None,
                present_base: None,
                gpu: None,
            },
        );
        if self.displays.len() == 1 {
            self.center_mouse();
        }
        for f in &mut self.display_added {
            f(&info);
        }
        Ok(id)
    }

    /// Enable a display GPU; returns its assigned BAR base.
    pub fn enable_gpu(&mut self, id: DisplayId) -> Result<u64, String> {
        let d = self.displays.get(&id).ok_or("Unknown display")?;
        if d.gpu.is_some() {
            return Err("GPU already enabled".into());
        }
        let gpu = Arc::new(crate::devices::gpu::Gpu::new(
            &self.space,
            d.info.vram_addr,
            d.mode.clone(),
        ));
        let (mapping, base) = self.add_device("gpu", 60, gpu.clone())?;
        self.displays.get_mut(&id).unwrap().gpu = Some((mapping, base));
        self.device_resets.push(Box::new(move || gpu.reset()));
        Ok(base)
    }

    /// Enable a display present device; returns its assigned base.
    pub fn enable_present(&mut self, id: DisplayId) -> Result<u64, String> {
        if self.state == State::Running {
            return Err("Pause CPU first".into());
        }
        let d = self.displays.get_mut(&id).ok_or("Unknown display")?;
        if d.present.is_some() {
            return Err("Present already enabled".into());
        }
        let p = Arc::new(crate::devices::display::Present::new(
            d.vram.clone(),
            d.mode.clone(),
        ));
        let address = self.mmio.allocate(1580)?;
        let mapping = match self
            .space
            .topology()
            .map(Region::io("display-present", 1580, p.clone()), address)
        {
            Ok(mapping) => mapping,
            Err(e) => {
                self.mmio.release(address, 1580);
                return Err(format!("{e:?}"));
            }
        };
        self.bus
            .add(mapping, crate::DeviceClass::Present, address, 1580, 0);
        // u64::MAX = nothing captured yet, so the first poll
        // delivers the initial black frame even before the
        // guest presents (a hotplugged display's window is not
        // left showing stale pixels).
        d.present = Some((mapping, p, u64::MAX));
        d.present_base = Some(address);
        Ok(address)
    }

    /// Remove a display; same pause requirement as
    /// [`Self::add_display`]. A guest still using the removed
    /// BARs faults on its next access, like unplugging a monitor
    /// a driver has not released.
    pub fn remove_display(&mut self, id: DisplayId) -> Result<(), String> {
        if self.state == State::Running {
            return Err("Pause CPU before removing display".into());
        }
        let d = self.displays.get(&id).ok_or("Unknown display")?;
        self.space
            .topology()
            .unmap(d.mapping)
            .map_err(|e| format!("{e:?}"))?;
        if let Some((mapping, _, _)) = &d.present {
            self.space
                .topology()
                .unmap(*mapping)
                .map_err(|e| format!("{e:?}"))?;
        }
        if let Some((mapping, _, _)) = &d.present {
            self.bus.remove(*mapping);
        }
        if let Some(base) = d.present_base {
            self.mmio.release(base, 1580);
        }
        if let Some((mapping, base)) = d.gpu {
            self.space
                .topology()
                .unmap(mapping)
                .map_err(|e| format!("{e:?}"))?;
            self.bus.remove(mapping);
            self.mmio.release(base, 60);
        }
        self.vram.release(
            d.info.vram_addr,
            crate::devices::display::VRAM_CAPACITY as u64,
        );
        let info = self.displays.remove(&id).unwrap().current_info();
        for f in &mut self.display_removed {
            f(&info);
        }
        Ok(())
    }

    /// Apply a new configured mode/refresh to a live display
    /// (config edit hotplug). A size change takes effect
    /// immediately and clears scanout; a refresh-only change
    /// just moves the vsync grid. Same pause requirement as
    /// [`Self::add_display`].
    pub fn set_display_config(
        &mut self,
        id: DisplayId,
        config: DisplayConfig,
    ) -> Result<(), String> {
        if self.state == State::Running {
            return Err("Pause CPU before changing display".into());
        }
        if config.width == 0
            || config.width > crate::devices::display::MAX_WIDTH
            || config.height == 0
            || config.height > crate::devices::display::MAX_HEIGHT
            || config.refresh_rate == 0
            || config.refresh_rate > 1000
        {
            return Err("Invalid display configuration".into());
        }
        let d = self.displays.get_mut(&id).ok_or("Unknown display")?;
        // Compare against the mode actually scanned out, not
        // the previously configured one: the guest may have
        // selected a different mode since, and an edit landing
        // on that mode must not clear its frame, while an edit
        // back to the old configured size is a real resize.
        let resized = *d.mode.lock().unwrap() != (config.width, config.height);
        d.info.width = config.width;
        d.info.height = config.height;
        d.info.refresh_rate = config.refresh_rate;
        d.next_vsync = None;
        if resized {
            d.last_frame = None;
            d.spare_pixels = Vec::new();
        }
        match &d.present {
            Some((_, present, _)) if resized => present.host_set_mode(config.width, config.height),
            Some((_, present, _)) => present.host_set_initial(config.width, config.height),
            None if resized => *d.mode.lock().unwrap() = (config.width, config.height),
            None => {}
        }
        Ok(())
    }

    pub fn list_displays(&self) -> Vec<DisplayInfo> {
        self.displays.values().map(|d| d.current_info()).collect()
    }

    pub fn get_display(&self, id: DisplayId) -> Option<DisplayInfo> {
        self.displays.get(&id).map(|d| d.current_info())
    }

    pub fn display_count(&self) -> usize {
        self.displays.len()
    }

    pub fn has_display(&self, id: DisplayId) -> bool {
        self.displays.contains_key(&id)
    }

    pub fn on_display_added(&mut self, f: impl FnMut(&DisplayInfo) + 'static) {
        self.display_added.push(Box::new(f));
    }

    pub fn on_display_removed(&mut self, f: impl FnMut(&DisplayInfo) + 'static) {
        self.display_removed.push(Box::new(f));
    }

    pub fn on_frame(&mut self, mut f: impl FnMut(&Frame) + 'static) {
        self.on_shared_frame(move |frame| f(frame));
    }

    /// Receive the same captured image as [`Self::on_frame`], with shared
    /// ownership for frontends that pass frames to another thread.
    pub fn on_shared_frame(&mut self, f: impl FnMut(&Arc<Frame>) + 'static) {
        self.frame_handlers.push(Box::new(f));
    }

    pub fn capture_frame(&self, id: DisplayId) -> Result<Frame, String> {
        let d = self.displays.get(&id).ok_or("Unknown display")?;
        Self::capture_display(d, Vec::new())
    }

    fn capture_display(d: &Display, pixels: Vec<u8>) -> Result<Frame, String> {
        if let Some((_, p, _)) = &d.present {
            return Ok(p.capture(d.info.id, pixels));
        }
        let (width, height) = *d.mode.lock().unwrap();
        let len = mode_len((width, height));
        let mut pixels = capture_buffer(pixels, len);
        pixels.resize(len, 0);
        d.vram
            .read_at(0, &mut pixels)
            .map_err(|e| format!("{e:?}"))?;
        Ok(Frame {
            display_id: d.info.id,
            generation: d.info.generation,
            width,
            height,
            pixels,
        })
    }

    pub fn poll_displays(&mut self) -> Result<(), String> {
        if self.frame_handlers.is_empty() {
            return Ok(());
        }
        let now = Instant::now();
        for d in self.displays.values_mut() {
            // Capture a new flip immediately, rate-limited to just under
            // the refresh interval. An independent capture grid judders
            // against vsync-paced guests as the phases drift apart.
            let since_capture = d.last_capture.map(|last| now.duration_since(last));
            if since_capture.is_some_and(|since| {
                since < Duration::from_secs_f64(0.9 / f64::from(d.info.refresh_rate))
            }) {
                continue;
            }
            if let Some((_, p, last)) = &d.present
                && p.generation() == *last
            {
                if since_capture.is_some_and(|since| since >= Duration::from_secs(1))
                    && (d.last_frame.is_some() || !d.spare_pixels.is_empty())
                {
                    d.last_frame = None;
                    d.spare_pixels = Vec::new();
                    p.release_spares();
                }
                continue;
            }
            // Borrowed-only consumers already released the previous frame.
            // A mailbox consumer normally releases it after publication below.
            let retired = d
                .last_frame
                .take()
                .and_then(|frame| match Arc::try_unwrap(frame) {
                    Ok(frame) => {
                        d.spare_pixels = frame.pixels;
                        None
                    }
                    Err(frame) => Some(frame),
                });
            let pixels = std::mem::take(&mut d.spare_pixels);
            let frame = Arc::new(Self::capture_display(d, pixels)?);
            d.last_capture = Some(now);
            if let Some((_, _, last)) = &mut d.present {
                *last = frame.generation;
            }
            for f in &mut self.frame_handlers {
                f(&frame);
            }
            if let Some(old) = retired.and_then(Arc::into_inner)
                && (old.width, old.height) == (frame.width, frame.height)
            {
                d.spare_pixels = old.pixels;
            }
            d.last_frame = Some(frame);
        }
        Ok(())
    }

    pub fn add_mouse(&mut self) -> Result<Arc<crate::Mouse>, String> {
        self.add_mouse_with(Arc::new(crate::Mouse::default()))
    }

    /// Map an existing mouse device, e.g. one shared with a host UI
    /// across a machine rebuild. The device is reset and centered
    /// on display 0, as on a warm reset.
    pub fn add_mouse_with(
        &mut self,
        device: Arc<crate::Mouse>,
    ) -> Result<Arc<crate::Mouse>, String> {
        device.reset();
        device.connect_interrupt(self.input_irq.clone());
        self.add_device("mouse", 36, device.clone())?;
        let reset = device.clone();
        self.device_resets.push(Box::new(move || reset.reset()));
        if let Some(system) = &self.system {
            system.connect_mouse(device.clone());
        }
        self.mouse = Some(device.clone());
        self.center_mouse();
        Ok(device)
    }

    pub fn add_keyboard(&mut self) -> Result<Arc<crate::Keyboard>, String> {
        self.add_keyboard_with(Arc::new(crate::Keyboard::default()))
    }

    /// Map an existing keyboard device shared with a host UI across
    /// a machine rebuild. The device is reset, as on a warm reset.
    pub fn add_keyboard_with(
        &mut self,
        device: Arc<crate::Keyboard>,
    ) -> Result<Arc<crate::Keyboard>, String> {
        device.reset();
        device.connect_interrupt(self.input_irq.clone());
        self.add_device("keyboard", 32, device.clone())?;
        let reset = device.clone();
        self.device_resets.push(Box::new(move || reset.reset()));
        if let Some(system) = &self.system {
            system.connect_keyboard(device.clone());
        }
        self.keyboard = Some(device.clone());
        Ok(device)
    }

    /// Map a device at an auto-assigned BAR base in the MMIO
    /// window. Devices declare class (by name) and size only;
    /// guests discover the assigned base through the bus.
    pub fn add_device(
        &mut self,
        name: &str,
        size: u64,
        device: Arc<dyn MemOps>,
    ) -> Result<(MappingId, u64), String> {
        // Paused is fine (display hotplug maps a GPU while the
        // machine is paused); running is not, secondary harts
        // could execute against the changing topology.
        if self.state == State::Running {
            return Err("Pause CPU before mapping devices".into());
        }
        let (class, irq) = match name {
            "mouse" => (crate::DeviceClass::Mouse, 1),
            "keyboard" => (crate::DeviceClass::Keyboard, 2),
            "timer" => (crate::DeviceClass::Timer, 128),
            "interrupt-controller" => (crate::DeviceClass::Interrupt, 2048),
            "gpu" => (crate::DeviceClass::Gpu, 0),
            "metrics" => (crate::DeviceClass::Metrics, 0),
            "nvram" => (crate::DeviceClass::Nvram, 0),
            "system" => (crate::DeviceClass::System, 0),
            "storage" => (crate::DeviceClass::Storage, crate::STORAGE_IRQ),
            "rtc" => (crate::DeviceClass::Rtc, 0),
            "audio" => (crate::DeviceClass::Audio, crate::AUDIO_IRQ),
            _ => (crate::DeviceClass::Other, 0),
        };
        let address = self.mmio.allocate(size)?;
        let m = match self
            .space
            .topology()
            .map(Region::io(name, size, device), address)
        {
            Ok(m) => m,
            Err(e) => {
                self.mmio.release(address, size);
                return Err(format!("{e:?}"));
            }
        };
        self.bus.add(m, class, address, size, irq);
        Ok((m, address))
    }

    pub fn list_devices(&self) -> Vec<crate::DeviceInfo> {
        self.bus.list()
    }

    /// Assigned BAR base of the first device of a class.
    pub fn device_base(&self, class: crate::DeviceClass) -> Option<u64> {
        self.bus
            .list()
            .into_iter()
            .find(|d| d.class == class)
            .map(|d| d.base)
    }
}
