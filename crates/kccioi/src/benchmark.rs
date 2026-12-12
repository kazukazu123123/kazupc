use core::{
    arch::asm,
    fmt::{self, Write},
    sync::atomic::{AtomicU32, AtomicU64, Ordering},
};
use kazupc_hal::device_map::{CLASS_KEYBOARD, CLASS_SMP, CLASS_TIMER};
use kccioi_ui::{Cursor, Input, Rect, Ui, effects, theme, widgets::Button};

const SAMPLE_US: u64 = 5_000_000;
/// Lead time before a multi-hart sample starts, so every worker
/// observes the release and begins on the same wall-clock edge.
const START_LEAD_US: u64 = 30_000;
const ESCAPE: usize = 41;
const ENTER: usize = 40;
const SPACE: usize = 44;
const TAB: usize = 43;
const LEFT: usize = 80;
const RIGHT: usize = 79;
const DOWN: usize = 81;
const UP: usize = 82;
const ITERATIONS: u64 = 4096;
const BATCH_INSTRUCTIONS: u64 = ITERATIONS * 4;
pub const MIN_WIDTH: i32 = 320;
pub const MIN_HEIGHT: i32 = 156;
const MAX_HARTS: usize = 64;

// Multi-hart runs share state through a fixed low-RAM scratch
// block: the firmware ROM is read-only and BSS is not cleared,
// so there is nowhere else for writable state every hart can
// reach (secondary harts start with zeroed registers and no
// stack). The block and the per-hart worker stacks sit below
// 1 MiB, the minimum RAM size, in space the setup utility does
// not otherwise use; a guest payload loaded later overwrites
// it. Hart 0's own stack stays at the RAM top.
const SHARED_ADDR: usize = 0x1_0000;
const STACK_BASE: usize = 0x2_0000;
const STACK_SIZE: usize = 0x2000;

#[repr(C)]
struct Shared {
    /// Bumped by hart 0 to release the workers for one sample
    /// (or to stop them, when `stop` is set).
    seq: AtomicU32,
    stop: AtomicU32,
    cancel: AtomicU32,
    workload: AtomicU32,
    ready: AtomicU32,
    done: AtomicU32,
    timer: AtomicU64,
    start_us: AtomicU64,
    deadline_us: AtomicU64,
    instructions: [AtomicU64; MAX_HARTS],
}

fn shared() -> &'static Shared {
    // SAFETY: SHARED_ADDR is RAM scratch reserved for this
    // module (see above); hart 0 initializes it before any
    // secondary hart is started, and every field is atomic.
    unsafe { &*(SHARED_ADDR as *const Shared) }
}

fn timer_now(timer: usize) -> u64 {
    // SAFETY: the timer BAR stays mapped for the Setup session;
    // offset zero is an aligned read-only microsecond register.
    unsafe { (timer as *const u64).read_volatile() }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Workload {
    Integer,
    Load,
    Store,
}

impl Workload {
    const ALL: [Self; 3] = [Self::Integer, Self::Load, Self::Store];

    fn label(self) -> &'static str {
        match self {
            Self::Integer => "Integer",
            Self::Load => "RAM load",
            Self::Store => "RAM store",
        }
    }

    fn from_index(index: u32) -> Self {
        match index {
            1 => Self::Load,
            2 => Self::Store,
            _ => Self::Integer,
        }
    }

    fn run_batch(self, word: &mut u64) {
        // Each iteration executes exactly four guest instructions, including
        // the loop update and branch. The RAM operand is an aligned, live
        // stack word and the assembly accesses only that word.
        unsafe {
            match self {
                Self::Integer => asm!(
                    "2:",
                    "addi {value}, {value}, 3",
                    "xor {value}, {value}, {left}",
                    "addi {left}, {left}, -1",
                    "bnez {left}, 2b",
                    value = inout(reg) 1u64 => _,
                    left = inout(reg) ITERATIONS => _,
                    options(nostack, nomem),
                ),
                Self::Load => asm!(
                    "2:",
                    "ld {loaded}, 0({address})",
                    "xor {value}, {value}, {loaded}",
                    "addi {left}, {left}, -1",
                    "bnez {left}, 2b",
                    address = in(reg) word as *mut u64,
                    loaded = out(reg) _,
                    value = inout(reg) 1u64 => _,
                    left = inout(reg) ITERATIONS => _,
                    options(nostack, readonly),
                ),
                Self::Store => asm!(
                    "2:",
                    "sd {value}, 0({address})",
                    "addi {value}, {value}, 3",
                    "addi {left}, {left}, -1",
                    "bnez {left}, 2b",
                    address = in(reg) word as *mut u64,
                    value = inout(reg) 1u64 => _,
                    left = inout(reg) ITERATIONS => _,
                    options(nostack),
                ),
            }
        }
    }

    /// Run batches until `deadline_us` (or cancellation), returning
    /// the instructions executed. Each hart runs this on its own
    /// stack word, so the RAM workloads measure aggregate
    /// per-hart throughput rather than contention on one word.
    fn run_until(self, timer: usize, deadline_us: u64, cancelled: impl Fn() -> bool) -> u64 {
        let mut word = 0x1234_5678_9abc_def0;
        let mut instructions = 0;
        loop {
            self.run_batch(&mut word);
            instructions += BATCH_INSTRUCTIONS;
            if cancelled() || timer_now(timer) >= deadline_us {
                return instructions;
            }
        }
    }

    fn measure(self, timer: usize, escape_word: Option<usize>) -> Option<Sample> {
        let start = timer_now(timer);
        let instructions = self.run_until(timer, start + SAMPLE_US, || {
            escape_word.is_some_and(|address| kazupc_hal::read(address) & (1 << (ESCAPE % 32)) != 0)
        });
        let elapsed_us = timer_now(timer).saturating_sub(start);
        if elapsed_us < SAMPLE_US {
            // The loop only exits early on Esc.
            return None;
        }
        Some(Sample {
            instructions,
            elapsed_us,
        })
    }
}

#[derive(Clone, Copy)]
struct Sample {
    instructions: u64,
    elapsed_us: u64,
}

struct Text {
    bytes: [u8; 64],
    len: usize,
}

impl Text {
    fn new() -> Self {
        Self {
            bytes: [0; 64],
            len: 0,
        }
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl Write for Text {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// Secondary-hart entry: registers start zeroed and there is no
/// stack, so set `sp` from the hart ID (one 8 KiB stack per hart
/// in the scratch area) before calling into Rust.
core::arch::global_asm!(
    ".section .text.bench_worker",
    ".global kccioi_bench_worker_entry",
    "kccioi_bench_worker_entry:",
    "csrr t0, mhartid",
    "slli t1, t0, 13",
    "li sp, {stack_top}",
    "add sp, sp, t1",
    "call kccioi_bench_worker_main",
    "1:",
    "wfi",
    "j 1b",
    stack_top = const STACK_BASE + STACK_SIZE,
);

unsafe extern "C" {
    fn kccioi_bench_worker_entry();
}

#[unsafe(no_mangle)]
extern "C" fn kccioi_bench_worker_main() {
    let hart = {
        let id: u64;
        // SAFETY: reading mhartid has no side effects.
        unsafe { asm!("csrr {}, mhartid", out(reg) id, options(nostack, nomem)) };
        id as usize
    };
    let shared = shared();
    let timer = shared.timer.load(Ordering::Acquire) as usize;
    shared.ready.fetch_add(1, Ordering::Release);
    let mut seen = 0;
    loop {
        while shared.seq.load(Ordering::Acquire) == seen {
            core::hint::spin_loop();
        }
        seen = shared.seq.load(Ordering::Acquire);
        if shared.stop.load(Ordering::Acquire) != 0 {
            return;
        }
        let workload = Workload::from_index(shared.workload.load(Ordering::Acquire));
        let start_us = shared.start_us.load(Ordering::Acquire);
        let deadline_us = shared.deadline_us.load(Ordering::Acquire);
        while timer_now(timer) < start_us && shared.cancel.load(Ordering::Acquire) == 0 {
            core::hint::spin_loop();
        }
        let instructions = if shared.cancel.load(Ordering::Acquire) != 0 {
            0
        } else {
            workload.run_until(timer, deadline_us, || {
                shared.cancel.load(Ordering::Acquire) != 0
            })
        };
        if hart < MAX_HARTS {
            shared.instructions[hart].store(instructions, Ordering::Release);
        }
        shared.done.fetch_add(1, Ordering::Release);
    }
}

/// The secondary harts (1..threads) running the worker loop.
struct Workers {
    smp: usize,
    threads: usize,
}

impl Workers {
    fn record(&self, hart: usize) -> usize {
        self.smp + 0x20 + hart * 0x10
    }

    fn state(&self, hart: usize) -> u32 {
        kazupc_hal::read(self.record(hart))
    }

    /// Initialize the shared block and start harts 1..threads.
    /// Returns None (with every started hart parked again) when a
    /// hart is not parked or does not report ready in time.
    fn start(smp: usize, threads: usize, timer: usize) -> Option<Self> {
        // SAFETY: no secondary hart is running yet (checked
        // below before each start, and this is the only user of
        // the scratch block), so initializing it in place is
        // race-free.
        unsafe {
            core::ptr::write(
                SHARED_ADDR as *mut Shared,
                Shared {
                    seq: AtomicU32::new(0),
                    stop: AtomicU32::new(0),
                    cancel: AtomicU32::new(0),
                    workload: AtomicU32::new(0),
                    ready: AtomicU32::new(0),
                    done: AtomicU32::new(0),
                    timer: AtomicU64::new(timer as u64),
                    start_us: AtomicU64::new(0),
                    deadline_us: AtomicU64::new(0),
                    instructions: [const { AtomicU64::new(0) }; MAX_HARTS],
                },
            );
        }
        let workers = Self { smp, threads };
        let entry = kccioi_bench_worker_entry as *const () as usize;
        for hart in 1..threads {
            if workers.state(hart) != 0 {
                workers.stop();
                return None;
            }
            kazupc_hal::write(workers.record(hart) + 4, entry as u32);
            kazupc_hal::write(workers.record(hart) + 8, (entry >> 32) as u32);
            kazupc_hal::write(workers.record(hart) + 12, 1);
        }
        let deadline = timer_now(timer) + 2_000_000;
        while (shared().ready.load(Ordering::Acquire) as usize) < threads - 1 {
            if timer_now(timer) >= deadline {
                workers.stop();
                return None;
            }
            core::hint::spin_loop();
        }
        Some(workers)
    }

    /// Release the workers, park every secondary hart, and wait
    /// until each reports Parked.
    fn stop(&self) {
        let shared = shared();
        shared.stop.store(1, Ordering::Release);
        shared.seq.fetch_add(1, Ordering::Release);
        for hart in 1..self.threads {
            kazupc_hal::write(self.record(hart) + 12, 2);
        }
        // Park is a request that lands after the current batch;
        // a worker spinning on `seq` or sitting in `wfi` still
        // parks promptly. The wait is bounded so a wedged hart
        // cannot hang Setup (reset parks everything anyway).
        for _ in 0..2_000_000 {
            if (1..self.threads).all(|hart| self.state(hart) == 0) {
                return;
            }
            core::hint::spin_loop();
        }
    }

    fn measure(
        &self,
        workload: Workload,
        timer: usize,
        escape_word: Option<usize>,
    ) -> Option<Sample> {
        let shared = shared();
        let start_us = timer_now(timer) + START_LEAD_US;
        shared.done.store(0, Ordering::Release);
        shared.cancel.store(0, Ordering::Release);
        shared.workload.store(workload as u32, Ordering::Release);
        shared.start_us.store(start_us, Ordering::Release);
        shared
            .deadline_us
            .store(start_us + SAMPLE_US, Ordering::Release);
        shared.seq.fetch_add(1, Ordering::Release);

        let escaped = || {
            escape_word.is_some_and(|address| kazupc_hal::read(address) & (1 << (ESCAPE % 32)) != 0)
        };
        while timer_now(timer) < start_us && !escaped() {
            core::hint::spin_loop();
        }
        let mut instructions = if escaped() {
            shared.cancel.store(1, Ordering::Release);
            0
        } else {
            workload.run_until(timer, start_us + SAMPLE_US, escaped)
        };
        let elapsed_us = timer_now(timer).saturating_sub(start_us);
        if escaped() {
            shared.cancel.store(1, Ordering::Release);
        }
        // Wait for the workers to finish (or observe the cancel).
        // A halted worker means the sample is invalid.
        let wait_deadline = timer_now(timer) + 2_000_000;
        while (shared.done.load(Ordering::Acquire) as usize) < self.threads - 1 {
            if (1..self.threads).any(|hart| self.state(hart) == 3)
                || timer_now(timer) >= wait_deadline
            {
                return None;
            }
            core::hint::spin_loop();
        }
        if escaped() {
            return None;
        }
        for hart in 1..self.threads {
            instructions += shared.instructions[hart].load(Ordering::Acquire);
        }
        Some(Sample {
            instructions,
            elapsed_us: elapsed_us.max(SAMPLE_US),
        })
    }
}

fn draw(ui: &Ui, samples: &[Option<Sample>], running: Option<Workload>, threads: usize) -> i32 {
    // A mode change during a measurement cleared scanout;
    // the next draw uses the new geometry.
    ui.refresh_display();
    let w = ui.width();
    let h = ui.height();
    let compact = h < 222;
    let (row_top, row_step) = if compact { (38, 25) } else { (84, 32) };
    ui.rect(0, 0, w, h, theme::BACKGROUND);
    ui.rect(0, 0, w, if compact { 30 } else { 42 }, 0xff333333);
    let mut title = Text::new();
    let _ = if compact && threads > 1 {
        write!(title, "Test bench ({} threads)", threads)
    } else {
        write!(title, "Test bench")
    };
    ui.text_fit(
        20,
        if compact { 7 } else { 13 },
        title.as_str(),
        theme::WHITE,
        w - 40,
    );
    if !compact {
        let mut subtitle = Text::new();
        let _ = if threads > 1 {
            write!(subtitle, "{} threads wall-clock throughput", threads)
        } else {
            write!(subtitle, "Hart 0 wall-clock throughput")
        };
        ui.text_fit(20, 56, subtitle.as_str(), theme::TEXT, w - 40);
    }
    let value_x = (w / 3).max(112);
    for (i, (workload, sample)) in Workload::ALL.into_iter().zip(samples).enumerate() {
        let y = row_top + i as i32 * row_step;
        let text_y = y + (row_step - 18) / 2;
        ui.rect(20, y, w - 40, row_step - 2, theme::PANEL);
        ui.text_fit(28, text_y, workload.label(), theme::TEXT, value_x - 36);
        let mut text = Text::new();
        let value = match sample {
            Some(sample) => {
                // Instructions per microsecond is already in MIPS.
                let mips = (sample.instructions * 100 + sample.elapsed_us / 2) / sample.elapsed_us;
                let _ = write!(
                    text,
                    "{}.{:02} MIPS   {} ms",
                    mips / 100,
                    mips % 100,
                    sample.elapsed_us / 1000,
                );
                text.as_str()
            }
            None if running == Some(workload) => "Running...",
            None => "-",
        };
        ui.text_fit(value_x, text_y, value, theme::TEXT, w - value_x - 28);
    }
    row_top + Workload::ALL.len() as i32 * row_step + 12
}

/// Thread-count popup over the (empty) bench screen. Returns the
/// chosen count, or None when cancelled. The count defaults to
/// every available hart.
fn choose_threads(ui: &Ui, max_threads: usize) -> Option<usize> {
    // Thread count and focus survive a live mode change; the
    // popup layout is rebuilt at the new size.
    let mut state = (max_threads, 0usize);
    loop {
        if let Some(choice) = choose_threads_once(ui, max_threads, &mut state) {
            return choice;
        }
    }
}

/// One popup layout lifetime; None means the display mode
/// changed and the caller must rebuild at the new size.
fn choose_threads_once(
    ui: &Ui,
    max_threads: usize,
    state: &mut (usize, usize),
) -> Option<Option<usize>> {
    draw(ui, &[None; Workload::ALL.len()], None, max_threads);
    effects::backdrop(ui);

    let w = ui.width();
    let h = ui.height();
    let panel_w = 320.min(w - 32);
    let panel_h = 168.min(h - 16);
    let panel = Rect::new((w - panel_w) / 2, (h - panel_h) / 2, panel_w, panel_h);
    let compact = panel_h < 160;
    let selector_y = panel.y + if compact { 38 } else { 44 };
    let minus = Button {
        bounds: Rect::new(panel.x + panel_w - 140, selector_y, 36, 32),
        label: "-",
    };
    let plus = Button {
        bounds: Rect::new(panel.x + panel_w - 48, selector_y, 36, 32),
        label: "+",
    };
    let field = Rect::new(panel.x + panel_w - 100, selector_y, 48, 32);
    let button_w = (panel_w - 36) / 2;
    let cancel = Button {
        bounds: Rect::new(panel.x + 12, panel.y + panel_h - 42, button_w, 30),
        label: "Cancel",
    };
    let start = Button {
        bounds: Rect::new(
            panel.x + 24 + button_w,
            panel.y + panel_h - 42,
            button_w,
            30,
        ),
        label: "Start",
    };

    let mut threads = state.0.clamp(1, max_threads);
    // Focus: 0 = thread selector, 1 = Cancel, 2 = Start.
    let mut focus = state.1.min(2);
    let mut input = Input::new();
    let mut cursor = Cursor::new();
    let mut dirty = true;
    let mut last_hover = [false; 4];
    loop {
        if dirty {
            Rect::new(panel.x + 4, panel.y + 4, panel.w, panel.h).fill(ui, 0xff777777);
            panel.fill(ui, 0xff333333);
            Rect::new(panel.x + 1, panel.y + 1, panel.w - 2, panel.h - 2)
                .fill(ui, theme::BACKGROUND);
            ui.rect(panel.x + 1, panel.y + 1, panel.w - 2, 30, 0xff333333);
            ui.text_fit(
                panel.x + 12,
                panel.y + 8,
                "Test bench",
                theme::WHITE,
                panel.w - 24,
            );
            ui.text_fit(
                panel.x + 12,
                selector_y + 7,
                "Threads",
                theme::TEXT,
                minus.bounds.x - panel.x - 20,
            );
            minus.draw(ui, minus.bounds.contains(input.x, input.y), focus == 0);
            plus.draw(ui, plus.bounds.contains(input.x, input.y), focus == 0);
            field.fill(
                ui,
                if focus == 0 {
                    theme::FIELD_HOVER
                } else {
                    theme::FIELD
                },
            );
            if focus == 0 {
                ui.rect(field.x, field.y, field.w, 2, theme::ACTIVE);
                ui.rect(field.x, field.y + field.h - 2, field.w, 2, theme::ACTIVE);
                ui.rect(field.x, field.y, 2, field.h, theme::ACTIVE);
                ui.rect(field.x + field.w - 2, field.y, 2, field.h, theme::ACTIVE);
            }
            let mut value = Text::new();
            let _ = write!(value, "{}", threads);
            let value_w = Ui::text_width(value.as_str(), false);
            ui.text(
                field.x + (field.w - value_w) / 2,
                selector_y + 7,
                value.as_str(),
                theme::TEXT,
            );
            let mut info = Text::new();
            let _ = write!(info, "1 to {} harts (Shift: x8)", max_threads);
            ui.text_fit(
                panel.x + 12,
                selector_y + 40,
                info.as_str(),
                theme::TEXT,
                panel.w - 24,
            );
            cancel.draw(ui, cancel.bounds.contains(input.x, input.y), focus == 1);
            start.draw(ui, start.bounds.contains(input.x, input.y), focus == 2);
            kazupc_hal::present();
            dirty = false;
        }
        let hand = [minus.bounds, plus.bounds, cancel.bounds, start.bounds]
            .iter()
            .any(|b| b.contains(input.x, input.y));
        cursor.show(ui, input.x, input.y, hand);
        let event = input.wait();
        if event.display_changed {
            *state = (threads, focus);
            cursor.hide(ui);
            return None;
        }
        let step = if event.shift { 8 } else { 1 };
        let adjust = |threads: usize, delta: i32| {
            (threads as i32 + delta).clamp(1, max_threads as i32) as usize
        };
        if event.key == ESCAPE
            || (event.click && !panel.contains(input.x, input.y))
            || cancel.activated(&event, input.x, input.y, focus == 1)
        {
            cursor.hide(ui);
            return Some(None);
        }
        if start.activated(&event, input.x, input.y, focus == 2)
            || (focus == 0 && matches!(event.key, ENTER | SPACE))
        {
            cursor.hide(ui);
            return Some(Some(threads));
        }
        let before = (threads, focus);
        if event.click && minus.bounds.contains(input.x, input.y) {
            focus = 0;
            threads = adjust(threads, -step);
        } else if event.click && plus.bounds.contains(input.x, input.y) {
            focus = 0;
            threads = adjust(threads, step);
        } else if event.wheel != 0 && panel.contains(input.x, input.y) {
            focus = 0;
            threads = adjust(threads, event.wheel.signum() * step);
        } else {
            match event.key {
                TAB => {
                    focus = if event.shift {
                        (focus + 2) % 3
                    } else {
                        (focus + 1) % 3
                    };
                }
                LEFT | DOWN if focus == 0 => threads = adjust(threads, -step),
                RIGHT | UP if focus == 0 => threads = adjust(threads, step),
                LEFT | RIGHT => focus = if focus == 1 { 2 } else { 1 },
                _ => {}
            }
        }
        let hover = [minus.bounds, plus.bounds, cancel.bounds, start.bounds]
            .map(|b| b.contains(input.x, input.y));
        if (threads, focus) != before || hover != last_hover {
            dirty = true;
        }
        last_hover = hover;
    }
}

pub fn show(ui: &Ui) {
    ui.set_clip(None);
    ui.set_offset_y(0);

    let Some(timer) = kazupc_hal::find(CLASS_TIMER) else {
        return;
    };
    let escape_word = kazupc_hal::find(CLASS_KEYBOARD).map(|base| base + 4 * (ESCAPE / 32));
    let smp = kazupc_hal::find(CLASS_SMP);
    let max_threads = smp.map_or(1, |base| {
        (kazupc_hal::read(base + 4) as usize).clamp(1, MAX_HARTS)
    });
    // The scratch block and worker stacks must fit in RAM.
    let max_threads = if kazupc_hal::ram_bytes() >= (STACK_BASE + MAX_HARTS * STACK_SIZE) as u64 {
        max_threads
    } else {
        1
    };
    let Some(threads) = choose_threads(ui, max_threads) else {
        return;
    };
    let workers = if threads > 1 {
        match smp.and_then(|base| Workers::start(base, threads, timer)) {
            Some(workers) => Some(workers),
            None => return,
        }
    } else {
        None
    };

    let mut samples = [None; Workload::ALL.len()];
    let mut cancelled = false;
    for (i, workload) in Workload::ALL.into_iter().enumerate() {
        let footer_y = draw(ui, &samples, Some(workload), threads);
        ui.text_fit(
            20,
            footer_y - 4,
            "Esc: Cancel",
            theme::TEXT,
            ui.width() - 40,
        );
        kazupc_hal::present();
        let sample = match &workers {
            Some(workers) => workers.measure(workload, timer, escape_word),
            None => workload.measure(timer, escape_word),
        };
        match sample {
            Some(sample) => samples[i] = Some(sample),
            None => {
                cancelled = true;
                break;
            }
        }
    }
    if let Some(workers) = &workers {
        workers.stop();
    }
    if cancelled {
        return;
    }

    let mut footer_y = draw(ui, &samples, None, threads);
    let mut back = Button {
        bounds: Rect::new(20, footer_y, 112, 30),
        label: "Back",
    };
    let mut input = Input::new();
    let mut cursor = Cursor::new();
    let mut last_hover = None;
    loop {
        let hovered = back.bounds.contains(input.x, input.y);
        cursor.show(ui, input.x, input.y, hovered);
        if last_hover != Some(hovered) {
            back.draw(ui, hovered, true);
            kazupc_hal::present();
            last_hover = Some(hovered);
        }
        let event = input.wait();
        if event.display_changed {
            footer_y = draw(ui, &samples, None, threads);
            back.bounds = Rect::new(20, footer_y, 112, 30);
            last_hover = None;
            continue;
        }
        if event.key == ESCAPE || back.activated(&event, input.x, input.y, true) {
            cursor.hide(ui);
            return;
        }
    }
}
