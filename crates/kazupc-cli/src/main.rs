//! kazupc-cli: headless KazuPC frontend.
//!
//! Runs the machine with no window and no host audio device, and
//! serves it over TCP: frames (BGRA8888, row-diff encoded) and
//! 48 kHz s16 stereo audio go to the client; keyboard, mouse and
//! machine commands come back. One client at a time; the guest
//! keeps running between clients. See README.md for the protocol.

use kazupc::host_config::{self, HostConfig};
use kazupc::{
    Audio, DiskManager, DisplayConfig, FIRMWARE_BASE, FIRMWARE_ROM, KazuPC, KazuPCConfig, Keyboard,
    MAX_DISKS, Metrics, Mouse, Nvram, State,
};
use kazupc_cli::protocol::{self, FrameData, Reader};
use std::collections::HashMap;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const USAGE: &str = "\
Usage: kazupc-cli [options]

Headless KazuPC TCP server. Machine defaults come from
kazupc-machine.toml (or --config); options override them.

  --bind ADDR       listen address (default 127.0.0.1)
  --port N          listen port (default 6080)
  --config PATH     machine config file (must exist)
  --disk PATH       attach a KVD image to the lowest empty slot (repeatable)
  --cores N         hart count, 1-64
  --speed N         per-hart speed limit in IPS, 0 = unlimited
  --ram-mb N        guest RAM in MiB
  --displays N      display count, 1-4
  --width N         initial display width
  --height N        initial display height
  --refresh N       display refresh rate in Hz
  --fps N           max frames per second sent to the client (default 60)
  --nvram PATH      NVRAM file (default kccioi.nvram)
  --help            show this text

No authentication: keep the default loopback bind unless the
network is trusted.";

#[derive(Default, Clone)]
struct Args {
    bind: Option<String>,
    port: Option<u16>,
    config: Option<PathBuf>,
    disks: Vec<PathBuf>,
    cores: Option<u32>,
    speed: Option<u64>,
    ram_mb: Option<u64>,
    displays: Option<usize>,
    width: Option<u32>,
    height: Option<u32>,
    refresh: Option<u32>,
    fps: Option<u32>,
    nvram: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args::default();
    let mut it = std::env::args_os().skip(1);
    while let Some(v) = it.next() {
        let mut value = |name: &str| -> Result<String, String> {
            it.next()
                .map(|s| s.to_string_lossy().into_owned())
                .ok_or_else(|| format!("missing value for {name}"))
        };
        match v.to_string_lossy().as_ref() {
            "--help" | "-h" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            "--bind" => args.bind = Some(value("--bind")?),
            "--port" => {
                args.port = Some(value("--port")?.parse().map_err(|_| "invalid --port")?);
            }
            "--config" => args.config = Some(PathBuf::from(value("--config")?)),
            "--disk" => {
                if args.disks.len() >= MAX_DISKS {
                    return Err(format!("at most {MAX_DISKS} disks"));
                }
                args.disks.push(PathBuf::from(value("--disk")?));
            }
            "--cores" => {
                args.cores = Some(value("--cores")?.parse().map_err(|_| "invalid --cores")?);
            }
            "--speed" => {
                args.speed = Some(value("--speed")?.parse().map_err(|_| "invalid --speed")?);
            }
            "--ram-mb" => {
                args.ram_mb = Some(value("--ram-mb")?.parse().map_err(|_| "invalid --ram-mb")?);
            }
            "--displays" => {
                args.displays = Some(
                    value("--displays")?
                        .parse()
                        .map_err(|_| "invalid --displays")?,
                );
            }
            "--width" => {
                args.width = Some(value("--width")?.parse().map_err(|_| "invalid --width")?);
            }
            "--height" => {
                args.height = Some(value("--height")?.parse().map_err(|_| "invalid --height")?);
            }
            "--refresh" => {
                args.refresh = Some(
                    value("--refresh")?
                        .parse()
                        .map_err(|_| "invalid --refresh")?,
                );
            }
            "--fps" => args.fps = Some(value("--fps")?.parse().map_err(|_| "invalid --fps")?),
            "--nvram" => args.nvram = Some(PathBuf::from(value("--nvram")?)),
            other => return Err(format!("unknown option {other}\n{USAGE}")),
        }
    }
    Ok(args)
}

fn load_config(args: &Args) -> Result<HostConfig, String> {
    let mut config = match &args.config {
        Some(path) => host_config::load_from(path)?,
        None => {
            let path = std::path::Path::new(host_config::CONFIG_FILE);
            if path.exists() {
                host_config::load_from(path)?
            } else {
                // Unlike the GUI, never create a config file on a
                // headless server; defaults plus CLI options apply.
                HostConfig::default()
            }
        }
    };
    if let Some(v) = args.cores {
        config.cores = v;
    }
    if let Some(v) = args.speed {
        config.speed = v;
    }
    if let Some(v) = args.ram_mb {
        config.ram_mb = v;
    }
    if let Some(v) = args.displays {
        config.set_display_count(v);
    }
    // --width/--height/--refresh apply to every display entry.
    for entry in &mut config.displays {
        if let Some(v) = args.width {
            entry.width = v;
        }
        if let Some(v) = args.height {
            entry.height = v;
        }
        if let Some(v) = args.refresh {
            entry.refresh = v;
        }
    }
    if !(1..=4).contains(&config.displays.len()) {
        return Err("display count must be 1..=4".into());
    }
    if config.ram_mb == 0 {
        return Err("ram_mb must be at least 1".into());
    }
    Ok(config)
}

/// Resolve config disk paths plus --disk images into slots, like
/// the GUI: a missing configured image leaves the slot empty with
/// a warning; --disk images fill the lowest empty slots and must
/// be valid KVD images.
fn resolve_slots(
    config: &HostConfig,
    cli_disks: &[PathBuf],
) -> Result<[Option<PathBuf>; MAX_DISKS], String> {
    let mut slots: [Option<PathBuf>; MAX_DISKS] = Default::default();
    for (slot, path) in config.disks.iter().enumerate() {
        if path.is_empty() {
            continue;
        }
        let path = PathBuf::from(path);
        if !path.exists() {
            eprintln!(
                "warning: disk{slot} image {} does not exist; slot {slot} is empty",
                path.display()
            );
            continue;
        }
        slots[slot] = Some(path);
    }
    for path in cli_disks {
        let Some(slot) = slots.iter().position(Option::is_none) else {
            return Err("no empty disk slot for --disk (all 8 slots are configured)".into());
        };
        slots[slot] = Some(path.clone());
    }
    Ok(slots)
}

enum Command {
    Reset,
    Speed(u64),
    Run(bool),
    /// A client connected: send status and a current frame even
    /// if the guest is static.
    ClientConnected,
    /// Force-send current frame(s); None means all displays.
    RequestFrame(Option<u32>),
}

struct Status {
    state: u8,
    speed: u64,
    total_ips: u64,
    total_steps: u64,
    audio_running: bool,
}

enum ServerMsg {
    Frame(FrameData),
    Audio(Vec<i16>),
    Status(Status),
    Pong(Vec<u8>),
    Error(String),
}

/// The one connected client's outbound channel, if any.
type ClientSlot = Arc<Mutex<Option<(u64, SyncSender<ServerMsg>)>>>;

fn send_to_client(slot: &ClientSlot, msg: ServerMsg) {
    if let Some((_, tx)) = &*slot.lock().unwrap() {
        // Drop rather than stall the machine on a slow client.
        // Frames diff against the last frame the writer actually
        // sent, so a dropped frame only delays the picture.
        let _ = tx.try_send(msg);
    }
}

struct Machine {
    pc: KazuPC,
    audio: Arc<Audio>,
    metrics: Arc<Metrics>,
    display_ids: Vec<u32>,
    reset_flag: Arc<AtomicBool>,
    slot: ClientSlot,
}

impl Machine {
    fn status(&self) -> Status {
        Status {
            state: match self.pc.state() {
                State::Stopped => 0,
                State::Running => 1,
                State::Paused => 2,
            },
            speed: self.pc.speed(),
            total_ips: self.pc.machine_metrics().total_ips as u64,
            total_steps: self.pc.total_steps() as u64,
            audio_running: self.audio.is_running(),
        }
    }

    fn send_status(&self) {
        send_to_client(&self.slot, ServerMsg::Status(self.status()));
    }

    fn send_frames(&self, only: Option<u32>) {
        for &id in &self.display_ids {
            if only.is_some_and(|want| want != id) {
                continue;
            }
            if let Ok(frame) = self.pc.capture_frame(id) {
                send_to_client(
                    &self.slot,
                    ServerMsg::Frame(FrameData {
                        display_id: frame.display_id,
                        generation: frame.generation,
                        width: frame.width,
                        height: frame.height,
                        pixels: frame.pixels,
                    }),
                );
            }
        }
    }

    fn run(mut self, commands: Receiver<Command>) {
        self.pc.start();
        let mut sample = Instant::now();
        let mut status_at = Instant::now();
        // Audio pull pacing: consume the ring at 48 kHz of wall
        // time, exactly like a host playback callback would.
        let mut audio_at = Instant::now();
        let mut audio_credit = 0.0f64;
        loop {
            while let Ok(command) = commands.try_recv() {
                match command {
                    Command::Reset => {
                        self.pc.reset();
                        self.pc.start();
                        self.send_frames(None);
                        self.send_status();
                    }
                    Command::Speed(n) => {
                        self.pc.set_speed(n);
                        self.send_status();
                    }
                    Command::Run(true) => match self.pc.state() {
                        State::Paused => self.pc.resume(),
                        State::Stopped => self.pc.start(),
                        State::Running => {}
                    },
                    Command::Run(false) => self.pc.pause(),
                    Command::ClientConnected => {
                        self.send_status();
                        self.send_frames(None);
                    }
                    Command::RequestFrame(id) => self.send_frames(id),
                }
                if matches!(command, Command::Run(_)) {
                    self.send_status();
                }
            }

            if self.pc.state() == State::Running {
                if self.pc.is_waiting() {
                    self.pc.wait_for_work(Duration::from_millis(16));
                }
                self.pc.tick(10_000);
                let _ = self.pc.take_exec_time();
                // Guest-initiated reset/shutdown already took
                // effect inside tick; resync the client's picture.
                if self.reset_flag.swap(false, Ordering::AcqRel) {
                    self.send_frames(None);
                    self.send_status();
                }
            } else {
                std::thread::sleep(Duration::from_millis(10));
            }
            if let Err(e) = self.pc.poll_displays() {
                eprintln!("kazupc-cli: poll_displays failed: {e}");
            }

            // Pull audio due since the last iteration. Cap the
            // catch-up after a host stall instead of bursting.
            let now = Instant::now();
            if self.audio.is_running() && self.pc.state() == State::Running {
                audio_credit += now.duration_since(audio_at).as_secs_f64()
                    * f64::from(kazupc::AUDIO_SAMPLE_RATE);
                let mut frames = audio_credit.floor() as usize;
                if frames > 4800 {
                    frames = 4800;
                    audio_credit = 0.0;
                } else {
                    audio_credit -= frames as f64;
                }
                while frames > 0 {
                    let chunk = frames.min(1024);
                    let mut samples = vec![0i16; chunk * 2];
                    self.audio.pull_frames(&mut samples);
                    send_to_client(&self.slot, ServerMsg::Audio(samples));
                    frames -= chunk;
                }
            } else {
                audio_credit = 0.0;
            }
            audio_at = now;

            if sample.elapsed() >= Duration::from_millis(500) {
                let metrics = self.pc.machine_metrics();
                self.metrics.busy.store(
                    (metrics.max_busy_percent * 100.0).min(10000.0) as u64,
                    Ordering::Relaxed,
                );
                sample = Instant::now();
            }
            if status_at.elapsed() >= Duration::from_secs(1) {
                self.send_status();
                status_at = Instant::now();
            }
        }
    }
}

fn build_machine(
    config: &HostConfig,
    args: &Args,
    mouse: Arc<Mouse>,
    keyboard: Arc<Keyboard>,
    slot: ClientSlot,
) -> Result<Machine, String> {
    let mut pc = KazuPC::new(KazuPCConfig {
        cores: config.cores,
        ram_size: config.ram_mb * 1024 * 1024,
        ..Default::default()
    })?;
    let mut display_ids = Vec::new();
    for entry in &config.displays {
        let display = pc.add_display(DisplayConfig {
            width: entry.width,
            height: entry.height,
            refresh_rate: entry.refresh,
        })?;
        pc.enable_present(display)?;
        pc.enable_gpu(display)?;
        display_ids.push(display);
    }
    pc.add_mouse_with(mouse)?;
    pc.add_keyboard_with(keyboard)?;
    pc.add_timer()?;
    pc.add_interrupt_controller()?;
    pc.add_system_controller()?;
    pc.add_rtc()?;
    let audio = pc.add_audio()?;
    // The TCP client is the audio consumer; no host device.
    audio.set_external_output(true);
    let controller = pc.enable_storage()?;
    let slots = resolve_slots(config, &args.disks)?;
    let mut manager = DiskManager::new();
    for (slot, path) in slots.iter().enumerate() {
        if let Some(path) = path {
            manager.stage(slot, Some(path.as_path()))?;
        }
    }
    manager.apply(&controller)?;
    let reset_flag = Arc::new(AtomicBool::new(false));
    let flag = reset_flag.clone();
    pc.on_reset(move |_| flag.store(true, Ordering::Release));
    pc.set_speed(config.speed);
    let metrics = Arc::new(Metrics::default());
    metrics
        .ram
        .store(config.ram_mb * 1024 * 1024, Ordering::Relaxed);
    pc.add_device("metrics", 16, metrics.clone())?;
    let nvram_path = args
        .nvram
        .clone()
        .unwrap_or_else(|| PathBuf::from("kccioi.nvram"));
    pc.add_device(
        "nvram",
        kazupc::NVRAM_SIZE as u64,
        Arc::new(Nvram::open(&nvram_path).map_err(|e| e.to_string())?),
    )?;
    pc.install_firmware(FIRMWARE_BASE, FIRMWARE_ROM)?;

    // Stream presented frames to the connected client, capped at
    // --fps. The handler runs on the machine thread; try_send
    // keeps a slow client from stalling emulation.
    let fps = args.fps.unwrap_or(60).clamp(1, 240);
    let min_interval = Duration::from_secs_f64(1.0 / f64::from(fps));
    let frame_slot = slot.clone();
    let mut last_sent: HashMap<u32, Instant> = HashMap::new();
    pc.on_frame(move |frame| {
        let now = Instant::now();
        if last_sent
            .get(&frame.display_id)
            .is_some_and(|last| now.duration_since(*last) < min_interval)
        {
            return;
        }
        last_sent.insert(frame.display_id, now);
        send_to_client(
            &frame_slot,
            ServerMsg::Frame(FrameData {
                display_id: frame.display_id,
                generation: frame.generation,
                width: frame.width,
                height: frame.height,
                pixels: frame.pixels.clone(),
            }),
        );
    });

    Ok(Machine {
        pc,
        audio,
        metrics,
        display_ids,
        reset_flag,
        slot,
    })
}

fn hello_payload(config: &HostConfig) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&protocol::PROTOCOL_VERSION.to_le_bytes());
    out.push(config.displays.len() as u8);
    out.push(0);
    out.extend_from_slice(&kazupc::AUDIO_SAMPLE_RATE.to_le_bytes());
    out.push(kazupc::AUDIO_CHANNELS as u8);
    out.push(kazupc::AUDIO_BITS_PER_SAMPLE as u8);
    for (id, entry) in config.displays.iter().enumerate() {
        out.extend_from_slice(&(id as u32).to_le_bytes());
        out.extend_from_slice(&entry.width.to_le_bytes());
        out.extend_from_slice(&entry.height.to_le_bytes());
        out.extend_from_slice(&entry.refresh.to_le_bytes());
    }
    out
}

fn status_payload(status: &Status) -> Vec<u8> {
    let mut out = Vec::with_capacity(26);
    out.push(status.state);
    out.extend_from_slice(&status.speed.to_le_bytes());
    out.extend_from_slice(&status.total_ips.to_le_bytes());
    out.extend_from_slice(&status.total_steps.to_le_bytes());
    out.push(u8::from(status.audio_running));
    out
}

fn writer_thread(
    mut stream: TcpStream,
    rx: Receiver<ServerMsg>,
    hello: Vec<u8>,
    slot: ClientSlot,
    session: u64,
) {
    let run = |stream: &mut TcpStream| -> std::io::Result<()> {
        protocol::write_msg(stream, protocol::MSG_HELLO, &hello)?;
        let mut prev: HashMap<u32, FrameData> = HashMap::new();
        while let Ok(msg) = rx.recv() {
            match msg {
                ServerMsg::Frame(frame) => {
                    let payload = protocol::encode_frame(prev.get(&frame.display_id), &frame);
                    protocol::write_msg(stream, protocol::MSG_FRAME, &payload)?;
                    prev.insert(frame.display_id, frame);
                }
                ServerMsg::Audio(samples) => {
                    let mut payload = Vec::with_capacity(4 + samples.len() * 2);
                    payload.extend_from_slice(&((samples.len() / 2) as u32).to_le_bytes());
                    for sample in samples {
                        payload.extend_from_slice(&sample.to_le_bytes());
                    }
                    protocol::write_msg(stream, protocol::MSG_AUDIO, &payload)?;
                }
                ServerMsg::Status(status) => {
                    protocol::write_msg(stream, protocol::MSG_STATUS, &status_payload(&status))?;
                }
                ServerMsg::Pong(data) => {
                    protocol::write_msg(stream, protocol::MSG_PONG, &data)?;
                }
                ServerMsg::Error(text) => {
                    protocol::write_msg(stream, protocol::MSG_ERROR, text.as_bytes())?;
                }
            }
            stream.flush()?;
        }
        Ok(())
    };
    if let Err(e) = run(&mut stream) {
        eprintln!("kazupc-cli: client writer ended: {e}");
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);
    let mut slot = slot.lock().unwrap();
    if slot.as_ref().is_some_and(|(id, _)| *id == session) {
        *slot = None;
    }
}

fn reader_thread(
    mut stream: TcpStream,
    mouse: Arc<Mouse>,
    keyboard: Arc<Keyboard>,
    commands: Sender<Command>,
    replies: SyncSender<ServerMsg>,
    slot: ClientSlot,
    session: u64,
) {
    let reply_error = |text: String| {
        let _ = replies.try_send(ServerMsg::Error(text));
    };
    loop {
        let msg = match protocol::read_msg(&mut stream) {
            Ok(Some(msg)) => msg,
            Ok(None) => break,
            Err(e) => {
                eprintln!("kazupc-cli: client reader ended: {e}");
                break;
            }
        };
        let (msg_type, payload) = msg;
        let mut r = Reader::new(&payload);
        match msg_type {
            protocol::MSG_KEY => match (r.u8(), r.u8()) {
                (Some(code), Some(down)) => keyboard.key(code, down != 0),
                _ => reply_error("malformed KEY".into()),
            },
            protocol::MSG_MOUSE_POS => match (r.i32(), r.i32(), r.i32()) {
                (Some(x), Some(y), Some(display)) => mouse.position(x, y, display),
                _ => reply_error("malformed MOUSE_POS".into()),
            },
            protocol::MSG_MOUSE_BUTTON => match (r.u8(), r.u8()) {
                (Some(bit), Some(down)) if bit <= 1 => mouse.button(u32::from(bit), down != 0),
                _ => reply_error("malformed MOUSE_BUTTON".into()),
            },
            protocol::MSG_MOUSE_WHEEL => match r.i32() {
                Some(delta) => mouse.wheel(delta),
                None => reply_error("malformed MOUSE_WHEEL".into()),
            },
            protocol::MSG_MOUSE_MOTION => match (r.i32(), r.i32()) {
                (Some(dx), Some(dy)) => mouse.motion(dx, dy),
                _ => reply_error("malformed MOUSE_MOTION".into()),
            },
            protocol::MSG_MOUSE_CAPTURE => match r.u8() {
                Some(on) => mouse.set_captured(on != 0),
                None => reply_error("malformed MOUSE_CAPTURE".into()),
            },
            protocol::MSG_RESET => {
                let _ = commands.send(Command::Reset);
            }
            protocol::MSG_SPEED => match r.u64() {
                Some(n) => {
                    let _ = commands.send(Command::Speed(n));
                }
                None => reply_error("malformed SPEED".into()),
            },
            protocol::MSG_RUN => match r.u8() {
                Some(on) => {
                    let _ = commands.send(Command::Run(on != 0));
                }
                None => reply_error("malformed RUN".into()),
            },
            protocol::MSG_PING => {
                let _ = replies.try_send(ServerMsg::Pong(payload));
            }
            protocol::MSG_REQUEST_FRAME => {
                // Empty payload means all displays.
                let id = if payload.is_empty() { None } else { r.u32() };
                let _ = commands.send(Command::RequestFrame(id));
            }
            other => reply_error(format!("unknown message type {other:#04x}")),
        }
    }
    // A disconnecting client must not leave keys or buttons held.
    keyboard.release();
    mouse.release();
    mouse.set_captured(false);
    // Free the client slot and unblock the writer thread: with
    // the slot's sender dropped and this thread's reply sender
    // about to drop, its channel closes and it exits.
    {
        let mut slot = slot.lock().unwrap();
        if slot.as_ref().is_some_and(|(id, _)| *id == session) {
            *slot = None;
        }
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);
    println!("kazupc-cli: client disconnected");
}

fn main() -> Result<(), String> {
    let args = parse_args()?;
    let config = load_config(&args)?;
    let bind = args.bind.clone().unwrap_or_else(|| "127.0.0.1".into());
    let port = args.port.unwrap_or(6080);

    let mouse = Arc::new(Mouse::default());
    let keyboard = Arc::new(Keyboard::default());
    let slot: ClientSlot = Arc::new(Mutex::new(None));
    let (command_tx, command_rx) = mpsc::channel::<Command>();
    // KazuPC is not Send (its event handlers are plain FnMut), so
    // build and run the machine on its own thread, like the GUI
    // worker does, and only start listening once it is up.
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
    {
        let (config, args, mouse, keyboard, slot) = (
            config.clone(),
            args.clone(),
            mouse.clone(),
            keyboard.clone(),
            slot.clone(),
        );
        std::thread::spawn(
            move || match build_machine(&config, &args, mouse, keyboard, slot) {
                Ok(machine) => {
                    let _ = ready_tx.send(Ok(()));
                    machine.run(command_rx);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            },
        );
    }
    ready_rx
        .recv()
        .map_err(|_| "machine thread died during startup".to_string())??;

    let listener =
        TcpListener::bind((bind.as_str(), port)).map_err(|e| format!("bind {bind}:{port}: {e}"))?;
    println!(
        "kazupc-cli: listening on {} ({} core(s), {} display(s) {}x{}@{})",
        listener.local_addr().map_err(|e| e.to_string())?,
        config.cores,
        config.displays.len(),
        config.displays[0].width,
        config.displays[0].height,
        config.displays[0].refresh,
    );

    let sessions = AtomicU64::new(0);
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(e) => {
                eprintln!("kazupc-cli: accept failed: {e}");
                continue;
            }
        };
        let peer = stream
            .peer_addr()
            .map(|a| a.to_string())
            .unwrap_or_else(|_| "?".into());
        if slot.lock().unwrap().is_some() {
            eprintln!("kazupc-cli: rejecting {peer}: a client is already connected");
            let mut stream = stream;
            let _ = protocol::write_msg(
                &mut stream,
                protocol::MSG_ERROR,
                b"another client is already connected",
            );
            continue;
        }
        let _ = stream.set_nodelay(true);
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let session = sessions.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = mpsc::sync_channel::<ServerMsg>(64);
        *slot.lock().unwrap() = Some((session, tx.clone()));
        println!("kazupc-cli: client connected from {peer}");
        match stream.try_clone() {
            Ok(read_half) => {
                let (mouse, keyboard, commands, replies, reader_slot) = (
                    mouse.clone(),
                    keyboard.clone(),
                    command_tx.clone(),
                    tx.clone(),
                    slot.clone(),
                );
                std::thread::spawn(move || {
                    reader_thread(
                        read_half,
                        mouse,
                        keyboard,
                        commands,
                        replies,
                        reader_slot,
                        session,
                    )
                });
            }
            Err(e) => {
                eprintln!("kazupc-cli: cannot clone client stream: {e}");
                *slot.lock().unwrap() = None;
                continue;
            }
        }
        let hello = hello_payload(&config);
        let writer_slot = slot.clone();
        std::thread::spawn(move || writer_thread(stream, rx, hello, writer_slot, session));
        let _ = command_tx.send(Command::ClientConnected);
    }
    Ok(())
}
