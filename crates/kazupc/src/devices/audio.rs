//! KazuPC Audio: s16 stereo 48 kHz PCM output from a
//! 8192-frame ring buffer in guest RAM (DMA). The guest fills
//! frames ahead of `write_pos` and publishes them by advancing
//! it; the host consumes at 48 kHz, resampling to the host
//! output rate when it differs, and plays silence (counted as
//! underrun frames) when the ring is empty. One frame is always
//! kept empty so full and empty are distinguishable: at most
//! 8191 frames (~171 ms) can be queued, so a guest that
//! refills once per frame has several frames of slack before
//! an underrun. When no host output is available
//! (non-Windows build, no device, stream error) the machine
//! tick consumes the ring on a timer instead, so guest-visible
//! timing and interrupts behave the same, just silently.

use crate::{BusError, InterruptSignal, MemAttrs, MemOps, MemResult};
use rsemu_core::space::AddressSpace;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

pub const AUDIO_SIZE: u64 = 64;
pub const AUDIO_SAMPLE_RATE: u32 = 48_000;
pub const AUDIO_CHANNELS: u32 = 2;
pub const AUDIO_BITS_PER_SAMPLE: u32 = 16;
pub const AUDIO_BUFFER_FRAMES: u32 = 8192;
/// Interrupt-controller bit raised when the ring drains to
/// half empty or less (if enabled in `irq_enable`).
pub const AUDIO_IRQ: u32 = 1 << 7;

const FRAME_BYTES: u64 = 4; // s16 stereo
const STATUS_RUNNING: u32 = 1;
const STATUS_HALF_EMPTY: u32 = 2;
const STATUS_HOST_OUTPUT: u32 = 4;
const IRQ_HALF_EMPTY: u32 = 1;

#[derive(Debug, Default)]
struct Registers {
    running: bool,
    dma: u64,
    write_pos: u32,
    read_pos: u32,
    underruns: u32,
    irq_enable: u32,
    irq_status: u32,
    frames_played: u64,
    host_output: bool,
    /// Fractional frame accumulator for timed consumption.
    service_credit: f64,
    last_service: Option<Instant>,
}

impl Registers {
    fn available(&self) -> u32 {
        (self.write_pos + AUDIO_BUFFER_FRAMES - self.read_pos) % AUDIO_BUFFER_FRAMES
    }

    fn free_frames(&self) -> u32 {
        AUDIO_BUFFER_FRAMES - 1 - self.available()
    }

    fn status(&self) -> u32 {
        let mut status = 0;
        if self.running {
            status |= STATUS_RUNNING;
        }
        if self.available() <= AUDIO_BUFFER_FRAMES / 2 {
            status |= STATUS_HALF_EMPTY;
        }
        if self.host_output {
            status |= STATUS_HOST_OUTPUT;
        }
        status
    }
}

#[derive(Debug)]
struct Inner {
    space: Weak<AddressSpace>,
    ram_size: u64,
    irq: Arc<InterruptSignal>,
    regs: Mutex<Registers>,
}

impl Inner {
    /// Latch the half-empty interrupt if the ring is at or
    /// below half full. Called with `regs` locked after any
    /// change to the queued frame count.
    fn update_irq(&self, regs: &mut Registers) {
        if regs.running && regs.available() <= AUDIO_BUFFER_FRAMES / 2 {
            regs.irq_status |= IRQ_HALF_EMPTY;
            if regs.irq_enable & IRQ_HALF_EMPTY != 0 {
                self.irq.notify(AUDIO_IRQ);
            }
        }
    }

    /// Consume `out.len()` stereo frames at 48 kHz into `out`
    /// as interleaved s16 samples. Empty ring (or stopped)
    /// yields silence; silence while running counts as underrun.
    fn pull_frames(&self, out: &mut [i16]) {
        let mut regs = self.regs.lock().unwrap();
        let frames = out.len() / 2;
        if !regs.running {
            out.fill(0);
            return;
        }
        let space = self.space.upgrade();
        let mut produced = 0;
        while produced < frames && regs.available() > 0 {
            // Read one contiguous run from guest RAM.
            let run = (frames - produced)
                .min(regs.available() as usize)
                .min((AUDIO_BUFFER_FRAMES - regs.read_pos) as usize)
                .min(1024);
            let addr = regs.dma + u64::from(regs.read_pos) * FRAME_BYTES;
            let mut buf = [0u8; 1024 * FRAME_BYTES as usize];
            let buf = &mut buf[..run * FRAME_BYTES as usize];
            let read_ok = space
                .as_ref()
                .is_some_and(|s| s.read_bytes(addr, buf, MemAttrs::DEBUG).is_ok());
            for i in 0..run {
                let (l, r) = if read_ok {
                    (
                        i16::from_le_bytes([buf[i * 4], buf[i * 4 + 1]]),
                        i16::from_le_bytes([buf[i * 4 + 2], buf[i * 4 + 3]]),
                    )
                } else {
                    (0, 0)
                };
                out[(produced + i) * 2] = l;
                out[(produced + i) * 2 + 1] = r;
            }
            regs.read_pos = (regs.read_pos + run as u32) % AUDIO_BUFFER_FRAMES;
            regs.frames_played += run as u64;
            produced += run;
        }
        if produced < frames {
            out[produced * 2..].fill(0);
            regs.underruns = regs.underruns.saturating_add((frames - produced) as u32);
        }
        self.update_irq(&mut regs);
    }
}

/// The audio device. Clone the `Arc` from
/// [`crate::KazuPC::add_audio`] to pull frames from a host
/// backend or test; the desktop frontend starts cpal playback
/// on Windows when the guest starts the device.
pub struct Audio {
    inner: Arc<Inner>,
    /// An external consumer (headless frontend) pulls frames via
    /// [`Audio::pull_frames`] at 48 kHz. While set, no host
    /// playback stream is started and the machine tick does not
    /// drain the ring silently; the external consumer is the
    /// only reader.
    external: AtomicBool,
    #[cfg(windows)]
    stream: Mutex<Option<cpal::Stream>>,
}

impl std::fmt::Debug for Audio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Audio").finish_non_exhaustive()
    }
}

impl Audio {
    pub fn new(space: &Arc<AddressSpace>, ram_size: u64, irq: Arc<InterruptSignal>) -> Self {
        Self {
            inner: Arc::new(Inner {
                space: Arc::downgrade(space),
                ram_size,
                irq,
                regs: Mutex::new(Registers::default()),
            }),
            external: AtomicBool::new(false),
            #[cfg(windows)]
            stream: Mutex::new(None),
        }
    }

    /// Hand ring consumption to an external consumer that calls
    /// [`Audio::pull_frames`] at 48 kHz (for example a headless
    /// frontend streaming PCM to a client). Call before the
    /// guest starts the device. While external output is on, no
    /// host playback stream is opened and timed silent draining
    /// is disabled, so the external consumer is the only reader
    /// and guest-visible free-space/underrun/IRQ timing follows
    /// its pull rate. Turning it off resumes silent draining on
    /// the machine tick; host playback restarts on the next
    /// guest start.
    pub fn set_external_output(&self, external: bool) {
        self.external.store(external, Ordering::Release);
        if external {
            self.stop_playback();
        }
        let mut regs = self.inner.regs.lock().unwrap();
        regs.host_output = external;
        regs.last_service = None;
        regs.service_credit = 0.0;
    }

    pub fn reset(&self) {
        self.stop_playback();
        let mut regs = self.inner.regs.lock().unwrap();
        *regs = Registers::default();
        regs.host_output = self.external.load(Ordering::Acquire);
        drop(regs);
        self.inner.irq.clear(AUDIO_IRQ);
    }

    /// Consume frames into interleaved s16 stereo `out` at
    /// 48 kHz. This is what the host playback callback calls;
    /// tests use it to verify ring behavior without a device.
    pub fn pull_frames(&self, out: &mut [i16]) {
        self.inner.pull_frames(out);
    }

    pub fn is_running(&self) -> bool {
        self.inner.regs.lock().unwrap().running
    }

    /// Timed consumption for when no host output stream is
    /// running: drain the ring at 48 kHz of wall time so
    /// free-space, underrun and IRQ behavior match playback.
    /// Called from the machine tick.
    pub fn service(&self) {
        let frames = {
            let mut regs = self.inner.regs.lock().unwrap();
            if !regs.running || regs.host_output {
                regs.last_service = None;
                return;
            }
            let now = Instant::now();
            let elapsed = regs
                .last_service
                .map_or(0.0, |last| now.duration_since(last).as_secs_f64());
            regs.last_service = Some(now);
            regs.service_credit += elapsed * f64::from(AUDIO_SAMPLE_RATE);
            let frames = regs.service_credit.floor();
            regs.service_credit -= frames;
            frames as usize
        };
        // Bound one tick's work; a long host stall counts the
        // excess as underrun in one pull instead of looping.
        let frames = frames.min(AUDIO_SAMPLE_RATE as usize);
        if frames > 0 {
            let mut discard = vec![0i16; frames * 2];
            self.inner.pull_frames(&mut discard);
        }
    }

    fn start(&self) -> Result<(), BusError> {
        {
            let mut regs = self.inner.regs.lock().unwrap();
            let bytes = u64::from(AUDIO_BUFFER_FRAMES) * FRAME_BYTES;
            if !regs.dma.is_multiple_of(4)
                || regs
                    .dma
                    .checked_add(bytes)
                    .is_none_or(|end| end > self.inner.ram_size)
            {
                return Err(BusError::BadAccess);
            }
            regs.running = true;
            regs.read_pos = 0;
            regs.underruns = 0;
            regs.service_credit = 0.0;
            regs.last_service = Some(Instant::now());
            regs.host_output = self.external.load(Ordering::Acquire);
            self.inner.update_irq(&mut regs);
        }
        if !self.external.load(Ordering::Acquire) {
            self.start_playback();
        }
        Ok(())
    }

    fn stop(&self) {
        self.stop_playback();
        let mut regs = self.inner.regs.lock().unwrap();
        regs.running = false;
        regs.host_output = self.external.load(Ordering::Acquire);
        regs.last_service = None;
    }

    #[cfg(windows)]
    fn start_playback(&self) {
        match playback::start(self.inner.clone()) {
            Ok(stream) => {
                *self.stream.lock().unwrap() = Some(stream);
                self.inner.regs.lock().unwrap().host_output = true;
            }
            Err(err) => {
                // No output device: service() drains silently.
                eprintln!("kazupc audio: host playback unavailable: {err}");
            }
        }
    }

    #[cfg(not(windows))]
    fn start_playback(&self) {}

    #[cfg(windows)]
    fn stop_playback(&self) {
        *self.stream.lock().unwrap() = None;
    }

    #[cfg(not(windows))]
    fn stop_playback(&self) {}
}

impl MemOps for Audio {
    fn read(&self, offset: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        if !offset.is_multiple_of(4) || d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        let regs = self.inner.regs.lock().unwrap();
        let value = match offset {
            0 => regs.status(),
            4 => u32::from(regs.running),
            8 => regs.dma as u32,
            12 => (regs.dma >> 32) as u32,
            16 => regs.write_pos,
            20 => regs.read_pos,
            24 => regs.free_frames(),
            28 => regs.underruns,
            32 => AUDIO_SAMPLE_RATE,
            36 => AUDIO_CHANNELS,
            40 => AUDIO_BITS_PER_SAMPLE,
            44 => AUDIO_BUFFER_FRAMES,
            48 => regs.irq_enable,
            52 => regs.irq_status,
            56 => regs.frames_played as u32,
            60 => (regs.frames_played >> 32) as u32,
            _ => return Err(BusError::BadAccess),
        };
        d.copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    fn write(&self, offset: u64, d: &[u8], _: MemAttrs) -> MemResult {
        if !offset.is_multiple_of(4) || d.len() != 4 {
            return Err(BusError::BadAccess);
        }
        let v = u32::from_le_bytes(d.try_into().unwrap());
        match offset {
            // Control: bit 0 start/stop, other bits rejected.
            4 if v & !1 == 0 => {
                if v == 1 {
                    self.start()
                } else {
                    self.stop();
                    Ok(())
                }
            }
            8 | 12 => {
                let mut regs = self.inner.regs.lock().unwrap();
                if regs.running {
                    return Err(BusError::BadAccess);
                }
                if offset == 8 {
                    regs.dma = (regs.dma & !0xffff_ffff) | u64::from(v);
                } else {
                    regs.dma = (regs.dma & 0xffff_ffff) | (u64::from(v) << 32);
                }
                Ok(())
            }
            16 if v < AUDIO_BUFFER_FRAMES => {
                self.inner.regs.lock().unwrap().write_pos = v;
                Ok(())
            }
            48 => {
                let mut regs = self.inner.regs.lock().unwrap();
                regs.irq_enable = v & IRQ_HALF_EMPTY;
                if regs.irq_enable != 0 && regs.irq_status != 0 {
                    self.inner.irq.notify(AUDIO_IRQ);
                }
                Ok(())
            }
            // irq_status is write-1-to-clear.
            52 => {
                let mut regs = self.inner.regs.lock().unwrap();
                regs.irq_status &= !(v & IRQ_HALF_EMPTY);
                if regs.irq_status == 0 {
                    self.inner.irq.clear(AUDIO_IRQ);
                }
                Ok(())
            }
            _ => Err(BusError::BadAccess),
        }
    }
}

/// Host playback through cpal (Windows). The callback pulls
/// 48 kHz stereo frames from the ring and linearly resamples
/// to the host device rate; channel counts other than stereo
/// are mapped by duplication / truncation.
#[cfg(windows)]
mod playback {
    use super::{AUDIO_SAMPLE_RATE, Inner};
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::sync::Arc;

    /// Linear-resampling source over the 48 kHz ring.
    struct Resampler {
        inner: Arc<Inner>,
        step: f64, // source frames per output frame
        phase: f64,
        current: [i16; 2],
        next: [i16; 2],
        started: bool,
    }

    impl Resampler {
        fn pull_one(&mut self) -> [i16; 2] {
            let mut frame = [0i16; 2];
            self.inner.pull_frames(&mut frame);
            frame
        }

        fn next_frame(&mut self) -> [f32; 2] {
            if !self.started {
                self.current = self.pull_one();
                self.next = self.pull_one();
                self.started = true;
            }
            let t = self.phase;
            let frame = [
                (f64::from(self.current[0]) * (1.0 - t) + f64::from(self.next[0]) * t) as f32
                    / 32768.0,
                (f64::from(self.current[1]) * (1.0 - t) + f64::from(self.next[1]) * t) as f32
                    / 32768.0,
            ];
            self.phase += self.step;
            while self.phase >= 1.0 {
                self.phase -= 1.0;
                self.current = self.next;
                self.next = self.pull_one();
            }
            frame
        }
    }

    pub fn start(inner: Arc<Inner>) -> Result<cpal::Stream, String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or("no default output device")?;
        let supported = device
            .default_output_config()
            .map_err(|e| format!("default output config: {e}"))?;
        let sample_format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let channels = usize::from(config.channels).max(1);
        let mut resampler = Resampler {
            inner,
            step: f64::from(AUDIO_SAMPLE_RATE) / f64::from(config.sample_rate),
            phase: 0.0,
            current: [0; 2],
            next: [0; 2],
            started: false,
        };
        let err_fn = |err| eprintln!("kazupc audio: stream error: {err}");
        // Fill one output buffer of interleaved f32, then
        // convert to the device sample format.
        macro_rules! build {
            ($sample:ty, $convert:expr) => {{
                let convert: fn(f32) -> $sample = $convert;
                device.build_output_stream(
                    config,
                    move |data: &mut [$sample], _| {
                        for frame in data.chunks_mut(channels) {
                            let stereo = resampler.next_frame();
                            for (i, out) in frame.iter_mut().enumerate() {
                                let value = match (channels, i) {
                                    (1, _) => (stereo[0] + stereo[1]) * 0.5,
                                    (_, 0) => stereo[0],
                                    (_, 1) => stereo[1],
                                    _ => 0.0,
                                };
                                *out = convert(value.clamp(-1.0, 1.0));
                            }
                        }
                    },
                    err_fn,
                    None,
                )
            }};
        }
        let stream = match sample_format {
            cpal::SampleFormat::F32 => build!(f32, |v| v),
            cpal::SampleFormat::I16 => build!(i16, |v| (v * 32767.0) as i16),
            cpal::SampleFormat::U16 => build!(u16, |v| ((v * 0.5 + 0.5) * 65535.0) as u16),
            other => return Err(format!("unsupported sample format {other:?}")),
        }
        .map_err(|e| format!("build output stream: {e}"))?;
        stream.play().map_err(|e| format!("play stream: {e}"))?;
        Ok(stream)
    }
}
