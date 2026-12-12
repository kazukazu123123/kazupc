use crate::CoreState;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

/// Deterministic per-hart token-bucket speed limiter.
///
/// The limit is instructions per second for one hart; zero means
/// unlimited. Tokens accumulate for at most 25 ms, so waiting in
/// WFI, pause, park, or reset cannot build up an unbounded burst.
/// The capacity must exceed the host sleep granularity (about
/// 15.6 ms on Windows by default): with a smaller bucket, a
/// throttle wait that overshoots the capacity discards the
/// tokens earned during the overshoot and the hart runs
/// permanently below its limit (5 MIPS measured 3.27 MIPS
/// with a 10 ms bucket).
/// Time is supplied by the caller in nanoseconds, which makes the
/// algorithm testable without sleeping. Interrupt batches may go
/// into token debt so a pending interrupt is not delayed until a
/// whole batch has accumulated; later batches repay the debt, so
/// the long-term average still respects the limit.
#[derive(Debug, Clone)]
pub struct SpeedLimiter {
    /// Micro-instructions; negative values are interrupt debt.
    tokens: i128,
    last_ns: Option<u64>,
    limit: u64,
    reserved: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimiterDecision {
    Run(usize),
    Wait(Duration),
}

const MICRO: i128 = 1_000_000;
/// Burst capacity is 25 ms of the configured rate; see the
/// type-level comment for why it must exceed host sleep
/// granularity.
const BURST_MS: u64 = 25;
/// Largest slice handed to the CPU core in one batch.
pub(crate) const MAX_BATCH: usize = 10_000;
/// Preferred minimum batch; smaller batches are allowed when the
/// rate itself is very low.
const MIN_BATCH: usize = 256;

impl Default for SpeedLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl SpeedLimiter {
    pub fn new() -> Self {
        Self {
            tokens: 0,
            last_ns: None,
            limit: 0,
            reserved: 0,
        }
    }

    pub fn reset(&mut self) {
        self.tokens = 0;
        self.last_ns = None;
        self.reserved = 0;
    }

    fn capacity_micro(limit: u64) -> i128 {
        // limit instr/s * BURST_MS, in micro-instructions, at least
        // one instruction so very low rates still make progress.
        ((limit as i128) * (BURST_MS as i128) * 1_000).max(MICRO)
    }

    fn refill(&mut self, now_ns: u64, limit: u64) {
        if limit != self.limit {
            // A runtime speed change must not inherit a burst
            // sized for the old rate.
            self.limit = limit;
            self.tokens = self.tokens.min(Self::capacity_micro(limit));
            self.last_ns = Some(now_ns);
            return;
        }
        if let Some(last) = self.last_ns {
            let elapsed = now_ns.saturating_sub(last) as i128;
            // elapsed_ns * limit / 1e9 instructions, in micro units.
            let gained = elapsed * (limit as i128) / 1_000;
            self.tokens = (self.tokens + gained).min(Self::capacity_micro(limit));
        }
        self.last_ns = Some(now_ns);
    }

    /// Decide the next batch at `now_ns`. When `interrupt` is set,
    /// a small batch is always allowed and charged as debt.
    pub fn acquire(
        &mut self,
        now_ns: u64,
        limit: u64,
        max_steps: usize,
        interrupt: bool,
    ) -> LimiterDecision {
        let max_steps = max_steps.clamp(1, MAX_BATCH);
        if limit == 0 {
            self.limit = 0;
            self.last_ns = Some(now_ns);
            self.reserved = max_steps;
            return LimiterDecision::Run(max_steps);
        }
        self.refill(now_ns, limit);
        let capacity_steps = (Self::capacity_micro(limit) / MICRO) as usize;
        let wanted = max_steps.min(capacity_steps.max(1));
        let minimum = wanted.min(MIN_BATCH);
        let available = (self.tokens / MICRO).max(0) as usize;
        if available >= minimum {
            let batch = available.min(wanted).max(1);
            self.tokens -= batch as i128 * MICRO;
            self.reserved = batch;
            return LimiterDecision::Run(batch);
        }
        if interrupt && self.tokens >= 0 {
            // One small batch may go into debt so a pending
            // interrupt is not delayed, but the debt is bounded:
            // while tokens are negative, further interrupt
            // batches wait for refill like any other work.
            // Otherwise a level-triggered interrupt that stays
            // pending would bypass the limit entirely, 16
            // instructions per call with no pacing.
            let batch = minimum.min(16).max(1);
            self.tokens -= batch as i128 * MICRO;
            self.reserved = batch;
            return LimiterDecision::Run(batch);
        }
        // An interrupt batch only needs the debt repaid to zero;
        // ordinary work waits for a full minimum batch.
        let target_micro = if interrupt {
            0
        } else {
            minimum as i128 * MICRO
        };
        let missing_micro = target_micro - self.tokens;
        // missing instructions / limit, in nanoseconds, rounded up.
        let wait_ns = (missing_micro * 1_000 + limit as i128 - 1) / limit as i128;
        LimiterDecision::Wait(Duration::from_nanos(wait_ns.max(1) as u64))
    }

    /// Return the unused part of the reserved batch (early exit,
    /// WFI, or a trap) so only executed instructions are charged.
    pub fn settle(&mut self, executed: usize) {
        let unused = self.reserved.saturating_sub(executed);
        if self.limit != 0 && unused > 0 {
            self.tokens =
                (self.tokens + unused as i128 * MICRO).min(Self::capacity_micro(self.limit));
        }
        self.reserved = 0;
    }
}

/// Per-hart performance snapshot. Rates are measured over the
/// interval since the previous snapshot of the same hart (the
/// machine snapshot samples every hart at one instant), with a
/// minimum sample interval: snapshots taken sooner than that
/// return the previous rates (with current cumulative counters
/// and state) instead of dividing a burst-sized instruction
/// delta by a near-zero interval.
///
/// `usage_percent` is the virtual CPU usage: time actually
/// spent executing guest instructions over the wall-clock
/// interval, excluding WFI waits and speed-limit waits. A
/// guest spinning under a low limit therefore shows low usage
/// even though it is continuously runnable; an unlimited guest
/// that never waits approaches 100%.
/// `busy_percent` counts time the guest was runnable: executing
/// plus waiting only because of the speed limit (usage plus
/// throttle), so a continuously runnable guest stays near
/// 100% even at a low limit. `wfi_percent` and
/// `throttle_percent` are the WFI-wait and speed-limit-wait
/// shares of the same interval, so usage + throttle + wfi is
/// at most 100 (apart from measurement boundaries).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HartMetrics {
    pub hart_id: u32,
    pub state: CoreState,
    pub instructions: u64,
    pub ips: f64,
    pub usage_percent: f64,
    pub busy_percent: f64,
    pub wfi_percent: f64,
    pub throttle_percent: f64,
    /// Per-hart limit in instructions per second; 0 = unlimited.
    pub limit_ips: u64,
}

impl HartMetrics {
    pub fn mips(&self) -> f64 {
        self.ips / 1_000_000.0
    }
}

/// Whole-machine performance snapshot over one sample interval.
#[derive(Debug, Clone, PartialEq)]
pub struct MachineMetrics {
    pub harts: Vec<HartMetrics>,
    pub total_ips: f64,
    pub average_usage_percent: f64,
    /// Busiest hart's busy percent. The displayed machine busy
    /// figure is the maximum, not the average, so one pinned
    /// hart is not diluted by idle siblings.
    pub max_busy_percent: f64,
    pub running_harts: usize,
    pub waiting_harts: usize,
    pub stopped_harts: usize,
}

impl MachineMetrics {
    pub fn total_mips(&self) -> f64 {
        self.total_ips / 1_000_000.0
    }
}

/// Shortest interval a rate snapshot is computed over. The
/// limiter's 25 ms burst can land inside a much shorter window
/// when two consumers sample back to back (for example the
/// headless frontend's 500 ms usage sample and its 1 s status
/// sample colliding), which reported tens of MIPS on a hart
/// limited to 1 MIPS. 250 ms keeps that burst contribution
/// negligible while staying responsive for status displays.
const MIN_SAMPLE_INTERVAL: Duration = Duration::from_millis(250);

struct Sample {
    at: Instant,
    instructions: u64,
    exec_ns: u64,
    wfi_ns: u64,
    throttle_ns: u64,
    /// Last computed rates, returned unchanged (apart from the
    /// cumulative counters and state) inside the minimum
    /// sample interval.
    last: Option<HartMetrics>,
}

/// Counters shared between one hart's execution thread and any
/// reader. Updates happen once per execution batch, never per
/// instruction. The struct is cache-line aligned to limit false
/// sharing between harts.
#[repr(align(64))]
pub(crate) struct HartShared {
    pub id: u32,
    limit: Arc<AtomicU64>,
    instructions: AtomicU64,
    exec_ns: AtomicU64,
    wfi_ns: AtomicU64,
    throttle_ns: AtomicU64,
    state: AtomicU32,
    /// Bumped when the runner must drop accumulated budget
    /// (start, resume, reset).
    pub generation: AtomicU64,
    sample: Mutex<Sample>,
}

impl HartShared {
    pub fn new(id: u32, limit: Arc<AtomicU64>) -> Self {
        Self {
            id,
            limit,
            instructions: AtomicU64::new(0),
            exec_ns: AtomicU64::new(0),
            wfi_ns: AtomicU64::new(0),
            throttle_ns: AtomicU64::new(0),
            state: AtomicU32::new(CoreState::Parked as u32),
            generation: AtomicU64::new(0),
            sample: Mutex::new(Sample {
                at: Instant::now(),
                instructions: 0,
                exec_ns: 0,
                wfi_ns: 0,
                throttle_ns: 0,
                last: None,
            }),
        }
    }

    pub fn limit(&self) -> u64 {
        self.limit.load(Ordering::Acquire)
    }

    pub fn set_state(&self, state: CoreState) {
        self.state.store(state as u32, Ordering::Release);
    }

    pub fn state(&self) -> CoreState {
        match self.state.load(Ordering::Acquire) {
            1 => CoreState::Running,
            2 => CoreState::Paused,
            3 => CoreState::Halted,
            4 => CoreState::Waiting,
            _ => CoreState::Parked,
        }
    }

    pub fn instructions(&self) -> u64 {
        self.instructions.load(Ordering::Relaxed)
    }

    pub fn record(&self, steps: usize, exec: Duration, wfi: Duration, throttle: Duration) {
        if steps > 0 {
            self.instructions.fetch_add(steps as u64, Ordering::Relaxed);
        }
        if !exec.is_zero() {
            self.exec_ns
                .fetch_add(exec.as_nanos() as u64, Ordering::Relaxed);
        }
        if !wfi.is_zero() {
            self.wfi_ns
                .fetch_add(wfi.as_nanos() as u64, Ordering::Relaxed);
        }
        if !throttle.is_zero() {
            self.throttle_ns
                .fetch_add(throttle.as_nanos() as u64, Ordering::Relaxed);
        }
    }

    pub fn reset(&self) {
        self.instructions.store(0, Ordering::Relaxed);
        self.exec_ns.store(0, Ordering::Relaxed);
        self.wfi_ns.store(0, Ordering::Relaxed);
        self.throttle_ns.store(0, Ordering::Relaxed);
        self.generation.fetch_add(1, Ordering::AcqRel);
        let mut s = self.sample.lock().unwrap();
        *s = Sample {
            at: Instant::now(),
            instructions: 0,
            exec_ns: 0,
            wfi_ns: 0,
            throttle_ns: 0,
            last: None,
        };
    }

    /// Snapshot at `now`. Inside the minimum sample interval
    /// the previous rates are returned with current cumulative
    /// counters and state, and the baseline is left untouched,
    /// so back-to-back consumers cannot shrink each other's
    /// window (see `MIN_SAMPLE_INTERVAL`).
    pub fn snapshot(&self, now: Instant) -> HartMetrics {
        let instructions = self.instructions();
        let exec_ns = self.exec_ns.load(Ordering::Relaxed);
        let wfi_ns = self.wfi_ns.load(Ordering::Relaxed);
        let throttle_ns = self.throttle_ns.load(Ordering::Relaxed);
        let mut s = self.sample.lock().unwrap();
        let elapsed = now.saturating_duration_since(s.at);
        if elapsed < MIN_SAMPLE_INTERVAL {
            let mut metrics = s.last.unwrap_or(HartMetrics {
                hart_id: self.id,
                state: self.state(),
                instructions,
                ips: 0.0,
                usage_percent: 0.0,
                busy_percent: 0.0,
                wfi_percent: 0.0,
                throttle_percent: 0.0,
                limit_ips: self.limit(),
            });
            metrics.state = self.state();
            metrics.instructions = instructions;
            metrics.limit_ips = self.limit();
            return metrics;
        }
        let d_instructions = instructions.wrapping_sub(s.instructions);
        let d_exec = exec_ns.wrapping_sub(s.exec_ns);
        let d_wfi = wfi_ns.wrapping_sub(s.wfi_ns);
        let d_throttle = throttle_ns.wrapping_sub(s.throttle_ns);
        let secs = elapsed.as_secs_f64();
        let wall_ns = elapsed.as_nanos() as f64;
        let pct = |ns: u64| (ns as f64 / wall_ns * 100.0).min(100.0);
        let metrics = HartMetrics {
            hart_id: self.id,
            state: self.state(),
            instructions,
            ips: d_instructions as f64 / secs,
            usage_percent: pct(d_exec),
            busy_percent: pct(d_exec.saturating_add(d_throttle)),
            wfi_percent: pct(d_wfi),
            throttle_percent: pct(d_throttle),
            limit_ips: self.limit(),
        };
        *s = Sample {
            at: now,
            instructions,
            exec_ns,
            wfi_ns,
            throttle_ns,
            last: Some(metrics),
        };
        metrics
    }
}

/// Execution management shared by hart 0 and secondary harts:
/// batch sizing, speed limiting, and metric accounting. The
/// caller owns the CPU, interrupt delivery, and how it sleeps
/// while throttled (condvar for secondary harts, input wait for
/// hart 0), but the algorithms live only here.
pub(crate) struct HartRunner {
    pub shared: Arc<HartShared>,
    limiter: SpeedLimiter,
    epoch: Instant,
    generation: u64,
    last_finish: Option<Instant>,
    was_waiting: bool,
    /// Set when `begin` last returned `Wait`: the guest was
    /// runnable from that instant until the next `begin`, so
    /// the whole gap is throttle time however the caller
    /// slept (or failed to sleep) in between.
    throttle_since: Option<Instant>,
}

impl HartRunner {
    pub fn new(shared: Arc<HartShared>) -> Self {
        Self {
            generation: shared.generation.load(Ordering::Acquire),
            shared,
            limiter: SpeedLimiter::new(),
            epoch: Instant::now(),
            last_finish: None,
            was_waiting: false,
            throttle_since: None,
        }
    }

    fn sync_generation(&mut self) {
        let generation = self.shared.generation.load(Ordering::Acquire);
        if generation != self.generation {
            self.generation = generation;
            self.limiter.reset();
            self.last_finish = None;
            self.was_waiting = false;
            self.throttle_since = None;
        }
    }

    /// Attribute the gap since the previous batch to WFI when the
    /// hart was waiting, then decide the next batch.
    pub fn begin(&mut self, max_steps: usize, interrupt: bool) -> LimiterDecision {
        self.sync_generation();
        let now = Instant::now();
        if self.was_waiting {
            if let Some(last) = self.last_finish {
                self.shared
                    .record(0, Duration::ZERO, now.duration_since(last), Duration::ZERO);
            }
            self.was_waiting = false;
        }
        if let Some(since) = self.throttle_since.take() {
            self.shared
                .record(0, Duration::ZERO, Duration::ZERO, now.duration_since(since));
        }
        let decision = self.limiter.acquire(
            now.duration_since(self.epoch).as_nanos() as u64,
            self.shared.limit(),
            max_steps,
            interrupt,
        );
        if matches!(decision, LimiterDecision::Wait(_)) {
            self.throttle_since = Some(now);
        }
        decision
    }

    /// Record a finished batch. `waiting` means the hart entered
    /// WFI; the following idle gap is charged to WFI in `begin`.
    pub fn finish(&mut self, steps: usize, exec: Duration, waiting: bool) {
        self.limiter.settle(steps);
        self.shared
            .record(steps, exec, Duration::ZERO, Duration::ZERO);
        self.last_finish = Some(Instant::now());
        self.was_waiting = waiting;
    }

    pub fn note_wfi(&mut self, wait: Duration) {
        self.shared.record(0, Duration::ZERO, wait, Duration::ZERO);
        // The gap was already accounted; do not charge it again.
        self.was_waiting = false;
    }

    pub fn reset(&mut self) {
        self.limiter.reset();
        self.last_finish = None;
        self.was_waiting = false;
        self.throttle_since = None;
        self.generation = self.shared.generation.load(Ordering::Acquire);
    }
}
