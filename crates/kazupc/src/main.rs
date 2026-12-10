mod host_disk;
use host_disk::HostDiskUi;
use kazupc::{DiskManager, DisplayConfig, KazuPC, KazuPCConfig, Keyboard, MAX_DISKS, Mouse};
use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, Submenu};
use std::{
    num::NonZeroU32,
    path::PathBuf,
    sync::mpsc::{self, Sender},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tinyfiledialogs::{MessageBoxIcon, YesNo};
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorGrabMode, Window, WindowId},
};
enum MachineCommand {
    Run(bool),
    Reset,
}
struct App {
    menu: Option<Menu>,
    running_item: Option<CheckMenuItem>,
    running_state: Arc<AtomicBool>,
    commands: Sender<MachineCommand>,
    disks: HostDiskUi,
    worker_error: Arc<Mutex<Option<String>>>,
    display: kazupc::DisplayInfo,
    frame: Arc<Mutex<Option<kazupc::Frame>>>,
    mouse: Arc<Mouse>,
    keyboard: Arc<Keyboard>,
    window: Option<Arc<Window>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    next: Instant,
    focused: bool,
    grabbed: bool,
    last_relative: bool,
    modifiers: winit::keyboard::ModifiersState,
    suppress_g: bool,
    error: Option<String>,
}
fn key(k: KeyCode) -> Option<u8> {
    use KeyCode::*;
    Some(match k {
        KeyA => 4,
        KeyB => 5,
        KeyC => 6,
        KeyD => 7,
        KeyE => 8,
        KeyF => 9,
        KeyG => 10,
        KeyH => 11,
        KeyI => 12,
        KeyJ => 13,
        KeyK => 14,
        KeyL => 15,
        KeyM => 16,
        KeyN => 17,
        KeyO => 18,
        KeyP => 19,
        KeyQ => 20,
        KeyR => 21,
        KeyS => 22,
        KeyT => 23,
        KeyU => 24,
        KeyV => 25,
        KeyW => 26,
        KeyX => 27,
        KeyY => 28,
        KeyZ => 29,
        Digit1 => 30,
        Digit2 => 31,
        Digit3 => 32,
        Digit4 => 33,
        Digit5 => 34,
        Digit6 => 35,
        Digit7 => 36,
        Digit8 => 37,
        Digit9 => 38,
        Digit0 => 39,
        Enter => 40,
        Escape => 41,
        Backspace => 42,
        Tab => 43,
        Space => 44,
        Minus => 45,
        Equal => 46,
        BracketLeft => 47,
        BracketRight => 48,
        Backslash => 49,
        Semicolon => 51,
        Quote => 52,
        Backquote => 53,
        Comma => 54,
        Period => 55,
        Slash => 56,
        CapsLock => 57,
        F1 => 58,
        F2 => 59,
        F3 => 60,
        F4 => 61,
        F5 => 62,
        F6 => 63,
        F7 => 64,
        F8 => 65,
        F9 => 66,
        F10 => 67,
        F11 => 68,
        F12 => 69,
        Insert => 73,
        Home => 74,
        PageUp => 75,
        Delete => 76,
        End => 77,
        PageDown => 78,
        ArrowRight => 79,
        ArrowLeft => 80,
        ArrowDown => 81,
        ArrowUp => 82,
        ControlLeft => 224,
        ShiftLeft => 225,
        AltLeft => 226,
        SuperLeft => 227,
        ControlRight => 228,
        ShiftRight => 229,
        AltRight => 230,
        SuperRight => 231,
        _ => return None,
    })
}
impl App {
    fn capture(&mut self) {
        if !self.focused || !self.mouse.relative_mode() || self.grabbed {
            return;
        }
        if let Some(w) = &self.window {
            if w.set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| w.set_cursor_grab(CursorGrabMode::Confined))
                .is_ok()
            {
                w.set_cursor_visible(false);
                self.grabbed = true;
                self.mouse.set_captured(true);
                w.set_title("KazuPC Display 0 - Ctrl+Alt+G to release");
            }
        }
    }
    fn uncapture(&mut self) {
        if let Some(w) = &self.window {
            if self.grabbed {
                let _ = w.set_cursor_grab(CursorGrabMode::None);
                w.set_cursor_visible(true);
                w.set_title("KazuPC Display 0");
            }
        }
        self.grabbed = false;
        self.mouse.set_captured(false);
        self.mouse.release();
    }
    fn sync_mouse(&mut self) {
        let relative = self.mouse.relative_mode();
        if !relative {
            if self.grabbed {
                self.uncapture();
            }
        } else if !self.last_relative {
            self.capture();
        } else if self.grabbed && !self.mouse.captured() {
            self.uncapture();
        }
        self.last_relative = relative;
    }
    fn confirm(message: &str) -> bool {
        tinyfiledialogs::message_box_yes_no("KazuPC", message, MessageBoxIcon::Question, YesNo::No)
            == YesNo::Yes
    }
    fn menu_event(&mut self, id: &str, el: &ActiveEventLoop) {
        match id {
            "machine.running" => {
                if let Some(item) = &self.running_item {
                    let _ = self.commands.send(MachineCommand::Run(item.is_checked()));
                }
            }
            "machine.reset" => {
                if Self::confirm("Reset the machine? Unsaved guest work will be lost.") {
                    self.uncapture();
                    let _ = self.commands.send(MachineCommand::Reset);
                }
            }
            "machine.exit" => {
                if Self::confirm("Exit KazuPC? Unsaved guest work will be lost.") {
                    self.uncapture();
                    el.exit();
                }
            }
            other if other.starts_with("disk.") => {
                self.uncapture();
                self.keyboard.release();
                self.disks.dispatch(other);
            }
            _ => {}
        }
    }
    fn draw(&mut self) -> Result<(), String> {
        let w = self.window.as_ref().unwrap();
        let size = w.inner_size();
        let (Some(x), Some(y)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(());
        };
        let guard = self.frame.lock().map_err(|e| e.to_string())?;
        let Some(frame) = guard.as_ref() else {
            return Ok(());
        };
        let s = self.surface.as_mut().unwrap();
        s.resize(x, y).map_err(|e| e.to_string())?;
        let mut b = s.buffer_mut().map_err(|e| e.to_string())?;
        for yy in 0..size.height as usize {
            for xx in 0..size.width as usize {
                let i = ((yy * frame.height as usize / size.height as usize)
                    * frame.width as usize
                    + xx * frame.width as usize / size.width as usize)
                    * 4;
                b[yy * size.width as usize + xx] =
                    u32::from_le_bytes(frame.pixels[i..i + 4].try_into().unwrap()) & 0xffffff;
            }
        }
        b.present().map_err(|e| e.to_string())
    }
    fn fail(&mut self, e: String, el: &ActiveEventLoop) {
        self.error = Some(e);
        el.exit();
    }
}
impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let result = (|| -> Result<(), String> {
            let w = Arc::new(
                el.create_window(
                    Window::default_attributes()
                        .with_title("KazuPC Display 0")
                        .with_resizable(false)
                        .with_enabled_buttons(
                            winit::window::WindowButtons::CLOSE
                                | winit::window::WindowButtons::MINIMIZE,
                        )
                        .with_inner_size(winit::dpi::PhysicalSize::new(
                            self.display.width,
                            self.display.height,
                        )),
                )
                .map_err(|e| e.to_string())?,
            );
            let c = softbuffer::Context::new(w.clone()).map_err(|e| e.to_string())?;
            self.surface =
                Some(softbuffer::Surface::new(&c, w.clone()).map_err(|e| e.to_string())?);
            #[cfg(target_os = "windows")]
            {
                use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
                let handle = w.window_handle().map_err(|e| e.to_string())?;
                let RawWindowHandle::Win32(h) = handle.as_raw() else {
                    return Err("Win32 window handle required".into());
                };
                let menu = Menu::new();
                let running =
                    CheckMenuItem::with_id("machine.running", "Running", true, true, None);
                let reset = MenuItem::with_id("machine.reset", "Reset...", true, None);
                let exit = MenuItem::with_id("machine.exit", "Exit...", true, None);
                let machine = Submenu::with_items("Machine", true, &[&running, &reset, &exit])
                    .map_err(|e| e.to_string())?;
                menu.append(&machine).map_err(|e| e.to_string())?;
                menu.append(&HostDiskUi::menu()?)
                    .map_err(|e| e.to_string())?;
                // SAFETY: h.hwnd belongs to the live Win32 window retained by App.
                unsafe { menu.init_for_hwnd(h.hwnd.get()) }.map_err(|e| e.to_string())?;
                self.menu = Some(menu);
                self.running_item = Some(running);
            }
            self.window = Some(w);
            Ok(())
        })();
        if let Err(e) = result {
            self.fail(e, el);
        }
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        self.sync_mouse();
        match event {
            WindowEvent::CloseRequested => self.menu_event("machine.exit", el),
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.draw() {
                    self.fail(e, el);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(w) = &self.window {
                    let s = w.inner_size();
                    if s.width > 0 && s.height > 0 {
                        self.mouse.position(
                            (position.x * self.display.width as f64 / s.width as f64)
                                .clamp(0.0, (self.display.width - 1) as f64)
                                as i32,
                            (position.y * self.display.height as f64 / s.height as f64)
                                .clamp(0.0, (self.display.height - 1) as f64)
                                as i32,
                            0,
                        );
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if self.mouse.relative_mode() && !self.grabbed {
                    if state == ElementState::Pressed {
                        self.capture();
                    }
                    return;
                }
                let bit = match button {
                    MouseButton::Left => 0,
                    MouseButton::Right => 1,
                    _ => return,
                };
                self.mouse.button(bit, state == ElementState::Pressed);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.mouse.relative_mode() && !self.grabbed {
                    return;
                }
                let n = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 120.0,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32,
                };
                self.mouse.wheel(n.round() as i32);
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::KeyboardInput { event, .. } => {
                if event.physical_key == PhysicalKey::Code(KeyCode::KeyG) {
                    if event.state == ElementState::Pressed
                        && self.grabbed
                        && self.modifiers.control_key()
                        && self.modifiers.alt_key()
                    {
                        self.uncapture();
                        self.suppress_g = true;
                        return;
                    }
                    if self.suppress_g {
                        if event.state == ElementState::Released {
                            self.suppress_g = false;
                        }
                        return;
                    }
                }
                if let PhysicalKey::Code(k) = event.physical_key {
                    if let Some(code) = key(k) {
                        self.keyboard
                            .key(code, event.state == ElementState::Pressed);
                    }
                }
            }
            WindowEvent::Focused(true) => {
                self.focused = true;
            }
            WindowEvent::Focused(false) => {
                self.focused = false;
                self.uncapture();
                self.suppress_g = false;
                self.modifiers = Default::default();
                self.mouse.release();
                self.keyboard.release();
            }
            _ => {}
        }
    }
    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if self.grabbed && self.focused {
            if let DeviceEvent::MouseMotion { delta: (x, y) } = event {
                self.mouse.motion(x.round() as i32, y.round() as i32);
            }
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let message = self.worker_error.lock().unwrap().take();
        if let Some(message) = message {
            tinyfiledialogs::message_box_ok("KazuPC Disk", &message, MessageBoxIcon::Error);
        }
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            self.menu_event(&event.id.0, el);
        }
        if let Some(item) = &self.running_item {
            item.set_checked(self.running_state.load(Ordering::Acquire));
        }
        self.sync_mouse();
        let now = Instant::now();
        if now >= self.next {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
            self.next = now + Duration::from_millis(16);
        }
        el.set_control_flow(ControlFlow::WaitUntil(self.next));
    }
}
fn main() -> Result<(), String> {
    if std::env::args_os().nth(1) == Some(std::ffi::OsString::from("kvd")) {
        return host_disk::command(&std::env::args_os().skip(2).collect::<Vec<_>>());
    }
    let mut args = std::env::args_os().skip(1);
    let mut path = None;
    let mut speed = 0;
    let mut cores = 1;
    let mut disk_paths: Vec<PathBuf> = Vec::new();
    while let Some(v) = args.next() {
        if v == "--max" {
            speed = 0;
        } else if v == "--disk" {
            if disk_paths.len() >= MAX_DISKS {
                return Err(format!("At most {MAX_DISKS} disks"));
            }
            disk_paths.push(PathBuf::from(args.next().ok_or("Missing --disk path")?));
        } else if v == "--cores" {
            cores = args
                .next()
                .ok_or("Missing core count")?
                .to_string_lossy()
                .parse::<u32>()
                .map_err(|_| "Invalid core count")?;
        } else if v == "--speed" {
            speed = args
                .next()
                .ok_or("Missing speed")?
                .to_string_lossy()
                .parse::<u64>()
                .map_err(|_| "Invalid speed")?;
        } else if v.to_string_lossy().starts_with('-') || path.is_some() {
            return Err("Usage: kazupc [program.kazupc] [--disk image.kvd]... [--cores N] [--max | --speed N]".into());
        } else {
            path = Some(v);
        }
    }
    let program = path
        .map(|p| std::fs::read(&p).map_err(|e| format!("{p:?}: {e}")))
        .transpose()?;
    let disks = Arc::new(Mutex::new(DiskManager::new()));
    for (slot, path) in disk_paths.iter().enumerate() {
        disks.lock().unwrap().stage(slot, Some(path.as_path()))?;
    }
    let worker_disks = disks.clone();
    let worker_error = Arc::new(Mutex::new(None::<String>));
    let worker_errors = worker_error.clone();
    let frame = Arc::new(Mutex::new(None));
    let shutdown = Arc::new(AtomicBool::new(false));
    let (command_tx, command_rx) = mpsc::channel::<MachineCommand>();
    let running_state = Arc::new(AtomicBool::new(true));
    let worker_running_state = running_state.clone();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let worker_frame = frame.clone();
    let worker_shutdown = shutdown.clone();
    let worker = std::thread::spawn(move || -> Result<(), String> {
        let mut cpu = KazuPC::new(KazuPCConfig {
            cores,
            ram_size: 128 * 1024 * 1024,
            ..Default::default()
        })?;
        let display = cpu.add_display(DisplayConfig {
            width: 640,
            height: 480,
            vram_addr: 0x2_0000_0000,
            refresh_rate: 60,
        })?;
        cpu.enable_present(display, 0x3_0000_4000)?;
        cpu.enable_gpu(display, 0x3_0000_5000)?;
        let mouse = cpu.add_mouse(0x3_0000_0000)?;
        let keyboard = cpu.add_keyboard(0x3_0000_1000)?;
        cpu.add_timer(0x3_0000_2000)?;
        cpu.add_interrupt_controller(0x3_0000_3000)?;
        cpu.add_system_controller(0x3_0000_8000)?;
        let controller = cpu.enable_storage(0x3_0000_a000)?;
        worker_disks.lock().unwrap().apply(&controller)?;
        cpu.on_reset(move |_| {
            if let Err(e) = worker_disks.lock().unwrap().apply(&controller) {
                *worker_errors.lock().unwrap() = Some(format!("Disk reset failed: {e}"));
            }
        });

        cpu.set_speed(speed);
        let metrics = Arc::new(kazupc::Metrics::default());
        metrics.ram.store(128 * 1024 * 1024, Ordering::Relaxed);
        cpu.add_device("metrics", 0x3_0000_6000, 16, metrics.clone())?;
        cpu.add_device(
            "nvram",
            0x3_0000_7000,
            kazupc::NVRAM_SIZE as u64,
            Arc::new(kazupc::Nvram::open("kccioi.nvram").map_err(|e| e.to_string())?),
        )?;
        if let Some(program) = program {
            cpu.load_binary(&program)?;
        }
        cpu.install_firmware(
            0x1_0000_0000,
            include_bytes!(concat!(env!("OUT_DIR"), "/kccioi.rom")),
        )?;
        cpu.on_frame(move |f| {
            if let Ok(mut slot) = worker_frame.lock() {
                *slot = Some(kazupc::Frame {
                    display_id: f.display_id,
                    generation: f.generation,
                    width: f.width,
                    height: f.height,
                    pixels: f.pixels.clone(),
                });
            }
        });
        let info = cpu.get_display(display).ok_or("Missing display")?;
        tx.send((mouse, keyboard, info))
            .map_err(|e| e.to_string())?;
        cpu.start();
        let mut sample = Instant::now();
        let mut busy = Duration::ZERO;
        while !worker_shutdown.load(Ordering::Acquire) {
            while let Ok(command) = command_rx.try_recv() {
                match command {
                    MachineCommand::Run(true) => {
                        if cpu.state() == kazupc::State::Paused {
                            cpu.resume();
                        }
                    }
                    MachineCommand::Run(false) => cpu.pause(),
                    MachineCommand::Reset => {
                        cpu.reset();

                        cpu.start();
                    }
                }
            }
            worker_running_state.store(cpu.state() == kazupc::State::Running, Ordering::Release);
            if cpu.state() == kazupc::State::Running {
                if cpu.is_waiting() {
                    cpu.wait_for_work(Duration::from_millis(16));
                }
                let t = Instant::now();
                cpu.tick(10000);
                busy += t.elapsed();
            } else {
                std::thread::sleep(Duration::from_millis(10));
            }
            if sample.elapsed() >= Duration::from_millis(500) {
                metrics.busy.store(
                    (busy.as_secs_f64() / sample.elapsed().as_secs_f64() * 10000.0).min(10000.0)
                        as u64,
                    Ordering::Relaxed,
                );
                sample = Instant::now();
                busy = Duration::ZERO;
            }
            cpu.poll_displays()?;
        }
        cpu.stop();
        Ok(())
    });
    let (mouse, keyboard, display) = match rx.recv() {
        Ok(v) => v,
        Err(_) => {
            return worker
                .join()
                .map_err(|_| "CPU worker panicked".to_string())?;
        }
    };
    let mut app = App {
        menu: None,
        running_item: None,
        running_state,
        commands: command_tx,
        disks: HostDiskUi { manager: disks },
        worker_error,
        display,
        frame,
        mouse,
        keyboard,
        window: None,
        surface: None,
        next: Instant::now(),
        focused: false,
        grabbed: false,
        last_relative: false,
        modifiers: Default::default(),
        suppress_g: false,
        error: None,
    };
    let result = EventLoop::new()
        .map_err(|e| e.to_string())
        .and_then(|el| el.run_app(&mut app).map_err(|e| e.to_string()));
    shutdown.store(true, Ordering::Release);
    worker
        .join()
        .map_err(|_| "CPU worker panicked".to_string())??;
    result?;
    app.error.map_or(Ok(()), Err)
}
