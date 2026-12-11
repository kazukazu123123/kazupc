mod host_config;
mod host_disk;
use host_disk::HostDiskUi;
use kazupc::{
    CpuSnapshot, DiskManager, DisplayConfig, KazuPC, KazuPCConfig, Keyboard, MAX_DISKS, Mouse,
    State, VirtualDisk, format_crash_report,
};
use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, Submenu};
use std::{
    num::NonZeroU32,
    path::PathBuf,
    sync::mpsc::{self, Sender},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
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
const STATUS_BAR_HEIGHT: u32 = if cfg!(windows) { 22 } else { 0 };
// The Win32 menu bar eats into the requested inner height, so the
// window must be taller by this much for the guest frame to map
// dot-by-dot instead of being scaled down by the menu height.
const MENU_BAR_HEIGHT: u32 = if cfg!(windows) { 20 } else { 0 };
#[cfg(windows)]
fn fmt_mips(v: f64) -> String {
    if v >= 100.0 {
        format!("{v:.0}")
    } else if v >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}
/// Render a CPU snapshot as fixed-width text for the CPU State window.
#[cfg(windows)]
fn format_cpu_state(snapshot: &CpuSnapshot, steps: usize, state: State) -> String {
    const ABI: [&str; 32] = [
        "zero", "ra", "sp", "gp", "tp", "t0", "t1", "t2", "s0", "s1", "a0", "a1", "a2", "a3", "a4",
        "a5", "a6", "a7", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11", "t3", "t4",
        "t5", "t6",
    ];
    let priv_name = match snapshot.priv_mode {
        0 => "U",
        1 => "S",
        3 => "M",
        _ => "?",
    };
    let mut out = format!(
        "core    brisk\nstate   {:?}{}\npriv    {} ({})\npc      {:#018x}\nsteps   {}\n\n\
         mstatus {:#018x}\nmie     {:#018x}\nmip     {:#018x}\nmtvec   {:#018x}\n\
         mepc    {:#018x}\nmcause  {:#018x}\nmtval   {:#018x}\n\n",
        state,
        if snapshot.waiting { " (wfi)" } else { "" },
        priv_name,
        snapshot.priv_mode,
        snapshot.pc,
        steps,
        snapshot.mstatus,
        snapshot.mie,
        snapshot.mip,
        snapshot.mtvec,
        snapshot.mepc,
        snapshot.mcause,
        snapshot.mtval,
    );
    for i in 0..16 {
        out += &format!(
            "x{:<2} {:<4} {:#018x}   x{:<2} {:<4} {:#018x}\n",
            i,
            ABI[i],
            snapshot.regs[i],
            i + 16,
            ABI[i + 16],
            snapshot.regs[i + 16],
        );
    }
    out
}
enum MachineCommand {
    Run(bool),
    Speed(u64),
    Reset,
}
type SharedFrames = Arc<(Mutex<Vec<Option<kazupc::Frame>>>, Condvar)>;
struct App {
    menu: Option<Menu>,
    speed: u64,
    #[cfg(windows)]
    licenses: Option<(wry::WebView, Window)>,
    #[cfg(windows)]
    cpu_window: Option<(wry::WebView, Window)>,
    #[cfg(windows)]
    cpu_next_update: Instant,
    // Latest boot-hart snapshot from the worker, shown by the Windows
    // CPU State window.
    #[allow(dead_code)]
    cpu_state: Arc<Mutex<Option<(CpuSnapshot, usize, State)>>>,
    // Latest crash report (step count, text) from the worker; the CPU
    // State window opens automatically when a new one appears.
    #[allow(dead_code)]
    crash_report: Arc<Mutex<Option<(usize, String)>>>,
    #[cfg(windows)]
    crash_shown: Option<usize>,
    #[cfg(windows)]
    status_bar: Option<isize>,
    #[cfg(windows)]
    status_text: [String; 3],
    // Read by the Windows status bar.
    #[allow(dead_code)]
    actual_ips: Arc<AtomicU64>,
    running_item: Option<CheckMenuItem>,
    running_state: Arc<AtomicBool>,
    commands: Sender<MachineCommand>,
    disks: HostDiskUi,
    worker_error: Arc<Mutex<Option<String>>>,
    displays: Vec<kazupc::DisplayInfo>,
    frames: SharedFrames,
    mouse: Arc<Mouse>,
    keyboard: Arc<Keyboard>,
    windows: Vec<Option<Arc<Window>>>,
    // Drawn frames per second on display 0, from the render thread.
    #[allow(dead_code)]
    fps: Arc<AtomicU64>,
    // Guest presents per second on display 0 (frame generation rate).
    #[allow(dead_code)]
    present_fps: Arc<AtomicU64>,
    shutdown: Arc<AtomicBool>,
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

fn draw_one(
    window: &Window,
    surface: &mut softbuffer::Surface<Arc<Window>, Arc<Window>>,
    frame: Option<&(u64, u32, u32, Vec<u8>)>,
    index: usize,
) -> Result<(), String> {
    let size = window.inner_size();
    let (Some(x), Some(y)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
        return Ok(());
    };
    surface.resize(x, y).map_err(|e| e.to_string())?;
    let mut b = surface.buffer_mut().map_err(|e| e.to_string())?;
    // No frame presented yet: an uninitialized display is black,
    // not whatever the window buffer happened to contain.
    let Some((_, frame_width, frame_height, pixels)) = frame else {
        b.fill(0);
        return b.present().map_err(|e| e.to_string());
    };
    let display_height = size
        .height
        .saturating_sub(if index == 0 { STATUS_BAR_HEIGHT } else { 0 });
    if display_height == 0 {
        return Ok(());
    }
    if size.width == *frame_width && display_height == *frame_height {
        // Native size: straight copy, no per-pixel scaling math.
        for (dst, src) in b.iter_mut().zip(pixels.chunks_exact(4)) {
            *dst = u32::from_le_bytes(src.try_into().unwrap()) & 0xffffff;
        }
    } else {
        for yy in 0..display_height as usize {
            let src_row = yy * *frame_height as usize / display_height as usize;
            for xx in 0..size.width as usize {
                let i = (src_row * *frame_width as usize
                    + xx * *frame_width as usize / size.width as usize)
                    * 4;
                b[yy * size.width as usize + xx] =
                    u32::from_le_bytes(pixels[i..i + 4].try_into().unwrap()) & 0xffffff;
            }
        }
    }
    b.present().map_err(|e| e.to_string())
}

/// WebView for static local pages (licenses, CPU state): incognito
/// so no persistent data directory is created, navigation and new
/// windows denied, context menu and drag-and-drop suppressed.
#[cfg(windows)]
fn locked_webview(html: &str) -> wry::WebViewBuilder<'_> {
    wry::WebViewBuilder::new()
        .with_incognito(true)
        .with_html(html)
        .with_navigation_handler(|url| {
            // The initial with_html document is not about:blank on
            // every platform; deny anything that leaves the page.
            !(url.starts_with("http://")
                || url.starts_with("https://")
                || url.starts_with("file://"))
        })
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_initialization_script(
            "addEventListener('contextmenu',e=>e.preventDefault());\
             addEventListener('dragstart',e=>e.preventDefault());\
             addEventListener('drop',e=>e.preventDefault());\
             addEventListener('dragover',e=>e.preventDefault());",
        )
}

impl App {
    fn capture(&mut self) {
        if !self.focused || !self.mouse.relative_mode() || self.grabbed {
            return;
        }
        if let Some(w) = self.windows.first().and_then(Option::as_ref) {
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
        if let Some(w) = self.windows.first().and_then(Option::as_ref) {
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
            "machine.speed" => {
                self.uncapture();
                if let Some(value) = tinyfiledialogs::input_box(
                    "CPU speed",
                    "MIPS (0 = Unlimited):",
                    &format!("{}", self.speed as f64 / 1_000_000.0),
                ) {
                    if let Ok(n) = value.trim().parse::<f64>() {
                        if n.is_finite() && n >= 0.0 && n <= 1_000_000.0 {
                            self.speed = if n == 0.0 {
                                0
                            } else {
                                (n * 1_000_000.0).round().max(1.0) as u64
                            };
                            let _ = self.commands.send(MachineCommand::Speed(self.speed));
                        }
                    }
                }
            }
            #[cfg(windows)]
            "help.licenses" => {
                self.uncapture();
                if let Some((_, window)) = &self.licenses {
                    window.focus_window();
                } else {
                    let result = (|| -> Result<_, String> {
                        let window = el
                            .create_window(
                                Window::default_attributes()
                                    .with_title("Third-party Licenses")
                                    .with_inner_size(winit::dpi::LogicalSize::new(800, 600)),
                            )
                            .map_err(|e| e.to_string())?;
                        let view =
                            locked_webview(include_str!("../../../THIRD_PARTY_LICENSES.html"))
                                .build(&window)
                                .map_err(|e| e.to_string())?;
                        Ok((view, window))
                    })();
                    match result {
                        Ok(pair) => self.licenses = Some(pair),
                        Err(e) => {
                            tinyfiledialogs::message_box_ok("Licenses", &e, MessageBoxIcon::Error)
                        }
                    }
                }
            }
            #[cfg(windows)]
            "machine.cpu_state" => {
                self.uncapture();
                if let Some((_, window)) = &self.cpu_window {
                    window.focus_window();
                } else {
                    let result = (|| -> Result<_, String> {
                        let window = el
                            .create_window(
                                Window::default_attributes()
                                    .with_title("CPU State")
                                    .with_inner_size(winit::dpi::LogicalSize::new(620, 560)),
                            )
                            .map_err(|e| e.to_string())?;
                        let view = locked_webview(
                                "<!doctype html><meta charset=utf-8>                                 <style>body{margin:12px;background:#101418;color:#d6e2ee;                                 font:13px/1.5 Consolas,monospace}pre{margin:0}</style>                                 <pre id=s>Waiting for snapshot...</pre>",
                            )
                            .build(&window)
                            .map_err(|e| e.to_string())?;
                        Ok((view, window))
                    })();
                    match result {
                        Ok(pair) => {
                            self.cpu_window = Some(pair);
                            self.cpu_next_update = Instant::now();
                        }
                        Err(e) => {
                            tinyfiledialogs::message_box_ok("CPU State", &e, MessageBoxIcon::Error)
                        }
                    }
                }
            }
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
    fn start_render_thread(
        &self,
        windows: Vec<Arc<Window>>,
        mut surfaces: Vec<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    ) {
        // Rendering runs on its own thread: the Windows menu modal
        // loop blocks the winit event loop while a menu is open, and
        // the guest screen must keep updating through it.
        let frames = self.frames.clone();
        let fps = self.fps.clone();
        let shutdown = self.shutdown.clone();
        std::thread::spawn(move || {
            let mut drawn: Vec<Option<u64>> = vec![None; windows.len()];
            let mut frame_dims: Vec<Option<(u32, u32)>> = vec![None; windows.len()];
            let mut fps_count = 0u64;
            let mut fps_since = Instant::now();
            while !shutdown.load(Ordering::Acquire) {
                let (lock, wake) = &*frames;
                let guard = lock.lock().unwrap();
                let (guard, _) = wake
                    .wait_timeout(guard, Duration::from_millis(100))
                    .unwrap();
                drop(guard);
                let guard = lock.lock().unwrap();
                let snapshot: Vec<Option<(u64, u32, u32, Vec<u8>)>> = guard
                    .iter()
                    .enumerate()
                    .map(|(index, f)| {
                        f.as_ref()
                            .filter(|f| drawn[index] != Some(f.generation))
                            .map(|f| (f.generation, f.width, f.height, f.pixels.clone()))
                    })
                    .collect();
                drop(guard);
                for (index, frame) in snapshot.iter().enumerate() {
                    if let Some((generation, _, _, _)) = frame {
                        if drawn[index] == Some(*generation) {
                            continue;
                        }
                    } else if drawn[index].is_some() {
                        // Unchanged frame already on screen; drawing
                        // the None case would fill it black.
                        continue;
                    }
                    // Guest mode set: follow the frame size with
                    // the host window (display 0 keeps room for
                    // the status bar, as at creation).
                    if let Some((_, width, height, _)) = frame {
                        if frame_dims[index].is_some_and(|dims| dims != (*width, *height)) {
                            let bar = if index == 0 {
                                STATUS_BAR_HEIGHT + MENU_BAR_HEIGHT
                            } else {
                                0
                            };
                            let _ = windows[index].request_inner_size(
                                winit::dpi::PhysicalSize::new(*width, height + bar),
                            );
                        }
                        frame_dims[index] = Some((*width, *height));
                    }
                    if draw_one(&windows[index], &mut surfaces[index], frame.as_ref(), index)
                        .is_ok()
                        && index == 0
                        && frame.is_some()
                    {
                        fps_count += 1;
                        if fps_since.elapsed() >= Duration::from_secs(1) {
                            fps.store(fps_count, Ordering::Relaxed);
                            fps_count = 0;
                            fps_since = Instant::now();
                        }
                    }
                    if let Some(frame) = frame {
                        drawn[index] = Some(frame.0);
                    }
                }
            }
        });
    }
    fn fail(&mut self, e: String, el: &ActiveEventLoop) {
        self.error = Some(e);
        el.exit();
    }
    #[cfg(windows)]
    fn update_status(&mut self) {
        let Some(bar) = self.status_bar else {
            return;
        };
        let actual = self.actual_ips.load(Ordering::Relaxed) as f64 / 1_000_000.0;
        let cpu = if self.speed == 0 {
            format!(
                "CPU: {} MIPS  {} fps (present {})",
                fmt_mips(actual),
                self.fps.load(Ordering::Relaxed),
                self.present_fps.load(Ordering::Relaxed)
            )
        } else {
            format!(
                "CPU: {} / {} MIPS  {} fps (present {})",
                fmt_mips(actual),
                fmt_mips(self.speed as f64 / 1_000_000.0),
                self.fps.load(Ordering::Relaxed),
                self.present_fps.load(Ordering::Relaxed)
            )
        };
        let mouse = if self.grabbed {
            "Mouse: Captured (Ctrl+Alt+G to release)"
        } else if self.mouse.relative_mode() {
            "Mouse: Click to capture"
        } else {
            "Mouse: Absolute"
        };
        let parts = [
            if self.running_state.load(Ordering::Acquire) {
                "Running".to_string()
            } else {
                "Paused".to_string()
            },
            cpu,
            mouse.to_string(),
        ];
        for (i, text) in parts.into_iter().enumerate() {
            if self.status_text[i] != text {
                let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
                // SAFETY: bar is the live status bar child window and wide is
                // a null-terminated UTF-16 string valid for the call.
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(
                        bar as windows_sys::Win32::Foundation::HWND,
                        windows_sys::Win32::UI::Controls::SB_SETTEXTW,
                        i,
                        wide.as_ptr() as isize,
                    );
                }
                self.status_text[i] = text;
            }
        }
    }
}
impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.windows.iter().any(Option::is_some) {
            return;
        }
        let result = (|| -> Result<(), String> {
            // One window per display; menu and status bar live on the
            // first, extra displays are plain frame windows.
            let mut first = None;
            let mut surfaces = Vec::new();
            let mut render_windows = Vec::new();
            for (index, display) in self.displays.iter().enumerate() {
                let w = Arc::new(
                    el.create_window(
                        Window::default_attributes()
                            .with_title(format!("KazuPC Display {index}"))
                            .with_resizable(false)
                            .with_enabled_buttons(
                                winit::window::WindowButtons::CLOSE
                                    | winit::window::WindowButtons::MINIMIZE,
                            )
                            .with_inner_size(winit::dpi::PhysicalSize::new(
                                display.width,
                                display.height
                                    + if index == 0 {
                                        STATUS_BAR_HEIGHT + MENU_BAR_HEIGHT
                                    } else {
                                        0
                                    },
                            )),
                    )
                    .map_err(|e| e.to_string())?,
                );
                let c = softbuffer::Context::new(w.clone()).map_err(|e| e.to_string())?;
                surfaces.push(softbuffer::Surface::new(&c, w.clone()).map_err(|e| e.to_string())?);
                render_windows.push(w.clone());
                if index == 0 {
                    first = Some(w.clone());
                }
                self.windows[index] = Some(w);
            }
            #[allow(unused_variables)]
            let w = first.ok_or("No displays")?;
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
                let speed = MenuItem::with_id("machine.speed", "CPU Speed...", true, None);
                let cpu_state = MenuItem::with_id("machine.cpu_state", "CPU State...", true, None);
                let machine = Submenu::with_items(
                    "Machine",
                    true,
                    &[&running, &speed, &cpu_state, &reset, &exit],
                )
                .map_err(|e| e.to_string())?;
                menu.append(&machine).map_err(|e| e.to_string())?;
                menu.append(&HostDiskUi::menu()?)
                    .map_err(|e| e.to_string())?;
                let licenses =
                    MenuItem::with_id("help.licenses", "Third-party Licenses...", true, None);
                let help =
                    Submenu::with_items("Help", true, &[&licenses]).map_err(|e| e.to_string())?;
                menu.append(&help).map_err(|e| e.to_string())?;
                // SAFETY: h.hwnd belongs to the live Win32 window retained by App.
                unsafe { menu.init_for_hwnd(h.hwnd.get()) }.map_err(|e| e.to_string())?;
                self.menu = Some(menu);
                self.running_item = Some(running);
                // SAFETY: h.hwnd belongs to the live Win32 window retained by App.
                unsafe {
                    use windows_sys::Win32::{
                        Foundation::{HWND, RECT},
                        UI::{
                            Controls::{
                                ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
                                SB_SETPARTS, STATUSCLASSNAMEW,
                            },
                            WindowsAndMessaging::{
                                CreateWindowExW, GWLP_HINSTANCE, GetClientRect, GetWindowLongPtrW,
                                SendMessageW, WS_CHILD, WS_VISIBLE,
                            },
                        },
                    };
                    let parent = h.hwnd.get() as HWND;
                    let icc = INITCOMMONCONTROLSEX {
                        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                        dwICC: ICC_BAR_CLASSES,
                    };
                    InitCommonControlsEx(&icc);
                    let mut rect = RECT::default();
                    GetClientRect(parent, &mut rect);
                    let bar = CreateWindowExW(
                        0,
                        STATUSCLASSNAMEW,
                        std::ptr::null(),
                        WS_CHILD | WS_VISIBLE,
                        0,
                        rect.bottom - STATUS_BAR_HEIGHT as i32,
                        rect.right,
                        STATUS_BAR_HEIGHT as i32,
                        parent,
                        std::ptr::null_mut(),
                        GetWindowLongPtrW(parent, GWLP_HINSTANCE)
                            as windows_sys::Win32::Foundation::HINSTANCE,
                        std::ptr::null(),
                    );
                    if bar.is_null() {
                        return Err("Failed to create status bar".into());
                    }
                    let widths: [i32; 3] = [90, 360, -1];
                    SendMessageW(bar, SB_SETPARTS, widths.len(), widths.as_ptr() as isize);
                    self.status_bar = Some(bar as isize);
                }
            }
            self.start_render_thread(render_windows, surfaces);
            Ok(())
        })();
        if let Err(e) = result {
            self.fail(e, el);
        }
    }
    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        #[cfg(windows)]
        if self.licenses.as_ref().is_some_and(|(_, w)| w.id() == id) {
            if matches!(event, WindowEvent::CloseRequested) {
                self.licenses = None;
            }
            return;
        }
        #[cfg(windows)]
        if self.cpu_window.as_ref().is_some_and(|(_, w)| w.id() == id) {
            if matches!(event, WindowEvent::CloseRequested) {
                self.cpu_window = None;
            }
            return;
        }
        let index = self
            .windows
            .iter()
            .position(|w| w.as_ref().is_some_and(|w| w.id() == id))
            .unwrap_or(0);
        self.sync_mouse();
        match event {
            WindowEvent::Resized(size) => {
                #[cfg(windows)]
                if let Some(bar) = self.status_bar {
                    // SAFETY: bar is the live status bar child window.
                    unsafe {
                        windows_sys::Win32::UI::WindowsAndMessaging::MoveWindow(
                            bar as windows_sys::Win32::Foundation::HWND,
                            0,
                            size.height.saturating_sub(STATUS_BAR_HEIGHT) as i32,
                            size.width as i32,
                            STATUS_BAR_HEIGHT as i32,
                            1,
                        );
                    }
                }
                #[cfg(not(windows))]
                let _ = size;
            }
            WindowEvent::CloseRequested => self.menu_event("machine.exit", el),
            WindowEvent::RedrawRequested => {
                // The render thread owns drawing.
                let _ = index;
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(w) = &self.windows[index] {
                    let display = &self.displays[index];
                    let bar = if index == 0 { STATUS_BAR_HEIGHT } else { 0 };
                    let s = w.inner_size();
                    if s.width > 0 && s.height > bar {
                        self.mouse.position(
                            (position.x * display.width as f64 / s.width as f64)
                                .clamp(0.0, (display.width - 1) as f64)
                                as i32,
                            (position.y * display.height as f64 / (s.height - bar) as f64)
                                .clamp(0.0, (display.height - 1) as f64)
                                as i32,
                            index as i32,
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
    fn user_event(&mut self, _el: &ActiveEventLoop, _event: ()) {}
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
        #[cfg(windows)]
        self.update_status();
        #[cfg(windows)]
        {
            let crash_steps = self
                .crash_report
                .lock()
                .unwrap()
                .as_ref()
                .map(|(steps, _)| *steps);
            if crash_steps.is_some() && crash_steps != self.crash_shown {
                self.crash_shown = crash_steps;
                self.menu_event("machine.cpu_state", el);
            }
        }
        #[cfg(windows)]
        if let Some((view, _)) = &self.cpu_window {
            if Instant::now() >= self.cpu_next_update {
                self.cpu_next_update = Instant::now() + Duration::from_millis(200);
                if let Some((snapshot, steps, state)) = *self.cpu_state.lock().unwrap() {
                    let mut text = String::new();
                    if let Some((_, report)) = &*self.crash_report.lock().unwrap() {
                        text += report;
                        text += "\n";
                    }
                    text += &format_cpu_state(&snapshot, steps, state);
                    let _ = view.evaluate_script(&format!(
                        "document.getElementById('s').textContent = `{text}`"
                    ));
                }
            }
        }
        self.sync_mouse();
        let now = Instant::now();
        if now >= self.next {
            for w in self.windows.iter().flatten() {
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
    // kazupc-machine.toml supplies defaults; CLI options override.
    let config = host_config::load()?;
    let mut speed = config.speed;
    let mut cores = config.cores;
    let mut display_count = config.display_count;
    let mut disk_paths: Vec<PathBuf> = Vec::new();
    while let Some(v) = args.next() {
        if v == "--max" {
            speed = 0;
        } else if v == "--disk" {
            if disk_paths.len() >= MAX_DISKS {
                return Err(format!("At most {MAX_DISKS} disks"));
            }
            disk_paths.push(PathBuf::from(args.next().ok_or("Missing --disk path")?));
        } else if v == "--displays" {
            display_count = args
                .next()
                .ok_or("Missing display count")?
                .to_string_lossy()
                .parse::<usize>()
                .map_err(|_| "Invalid display count")?;
            if !(1..=4).contains(&display_count) {
                return Err("Display count must be 1..=4".into());
            }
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
        } else {
            return Err("Usage: kazupc [--disk image.kvd]... [--cores N] [--displays N] [--max | --speed N]".into());
        }
    }
    // All eight slots are plain disks from the [disks] config
    // section (empty path = not attached). A configured path that
    // does not exist yet is created as a 64 MiB image so a fresh
    // machine boots with its default disk0. --disk images fill the
    // lowest-numbered empty slots.
    let mut slots: [Option<PathBuf>; MAX_DISKS] = Default::default();
    for (slot, path) in config.disks.iter().enumerate() {
        if path.is_empty() {
            continue;
        }
        let path = PathBuf::from(path);
        if !path.exists() {
            VirtualDisk::create(&path, 64 * 1024 * 1024)
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        slots[slot] = Some(path);
    }
    for path in &disk_paths {
        let Some(slot) = slots.iter().position(Option::is_none) else {
            return Err("No empty disk slot for --disk (all 8 slots are configured)".into());
        };
        slots[slot] = Some(path.clone());
    }
    let disks = Arc::new(Mutex::new(DiskManager::new()));
    for (slot, path) in slots.iter().enumerate() {
        if let Some(path) = path {
            disks.lock().unwrap().stage(slot, Some(path.as_path()))?;
        }
    }
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    let frame_proxy = event_loop.create_proxy();
    let worker_disks = disks.clone();
    let worker_error = Arc::new(Mutex::new(None::<String>));
    let worker_errors = worker_error.clone();
    let frames: SharedFrames = Arc::new((
        Mutex::new((0..display_count).map(|_| None).collect::<Vec<_>>()),
        Condvar::new(),
    ));
    let shutdown = Arc::new(AtomicBool::new(false));
    let (command_tx, command_rx) = mpsc::channel::<MachineCommand>();
    let running_state = Arc::new(AtomicBool::new(true));
    let worker_running_state = running_state.clone();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let worker_frames = frames.clone();
    let worker_shutdown = shutdown.clone();
    let metrics = Arc::new(kazupc::Metrics::default());
    metrics
        .ram
        .store(config.ram_mb * 1024 * 1024, Ordering::Relaxed);
    let worker_metrics = metrics.clone();
    let cpu_state = Arc::new(Mutex::new(None));
    let worker_cpu_state = cpu_state.clone();
    let crash_report = Arc::new(Mutex::new(None));
    let worker_crash_report = crash_report.clone();
    let actual_ips = Arc::new(AtomicU64::new(0));
    let worker_ips = actual_ips.clone();
    let present_fps = Arc::new(AtomicU64::new(0));
    let worker_present_fps = present_fps.clone();
    let worker_frames_sample = frames.clone();
    let worker = std::thread::spawn(move || -> Result<(), String> {
        let mut cpu = KazuPC::new(KazuPCConfig {
            cores,
            ram_size: config.ram_mb * 1024 * 1024,
            ..Default::default()
        })?;
        // Display 0 keeps the legacy addresses firmware and guests
        // expect; extra displays sit in a high MMIO window and are
        // discoverable through the bus device list.
        let mut display_ids = Vec::new();
        for index in 0..display_count {
            let display = cpu.add_display(DisplayConfig {
                width: config.display_width,
                height: config.display_height,
                vram_addr: 0x2_0000_0000 + index as u64 * 0x1000_0000,
                refresh_rate: config.refresh_rate,
            })?;
            let (present, gpu) = if index == 0 {
                (0x3_0000_4000, 0x3_0000_5000)
            } else {
                (
                    0x3_0010_0000 + index as u64 * 0x1_0000,
                    0x3_0010_8000 + index as u64 * 0x1_0000,
                )
            };
            cpu.enable_present(display, present)?;
            cpu.enable_gpu(display, gpu)?;
            display_ids.push(display);
        }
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
        cpu.add_device("metrics", 0x3_0000_6000, 16, worker_metrics.clone())?;
        cpu.add_device(
            "nvram",
            0x3_0000_7000,
            kazupc::NVRAM_SIZE as u64,
            Arc::new(kazupc::Nvram::open("kccioi.nvram").map_err(|e| e.to_string())?),
        )?;
        cpu.install_firmware(
            0x1_0000_0000,
            include_bytes!(concat!(env!("OUT_DIR"), "/kccioi.rom")),
        )?;
        cpu.on_frame(move |f| {
            let _ = frame_proxy.send_event(());
            if let Ok(mut slots) = worker_frames.0.lock() {
                if let Some(slot) = slots.get_mut(f.display_id as usize) {
                    *slot = Some(kazupc::Frame {
                        display_id: f.display_id,
                        generation: f.generation,
                        width: f.width,
                        height: f.height,
                        pixels: f.pixels.clone(),
                    });
                }
            }
            worker_frames.1.notify_all();
        });
        let infos = display_ids
            .iter()
            .map(|id| cpu.get_display(*id).ok_or("Missing display"))
            .collect::<Result<Vec<_>, _>>()?;
        tx.send((mouse, keyboard, infos))
            .map_err(|e| e.to_string())?;
        cpu.start();
        let mut sample = Instant::now();
        let mut busy = Duration::ZERO;
        let mut last_steps = 0usize;
        let mut last_generation = 0u64;
        while !worker_shutdown.load(Ordering::Acquire) {
            while let Ok(command) = command_rx.try_recv() {
                match command {
                    MachineCommand::Run(true) => {
                        if cpu.state() == kazupc::State::Paused {
                            cpu.resume();
                        }
                    }
                    MachineCommand::Run(false) => cpu.pause(),
                    MachineCommand::Speed(n) => cpu.set_speed(n),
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
                cpu.tick(if cpu.speed() == 0 {
                    10000
                } else {
                    (cpu.speed() / 100).clamp(1, 10000) as usize
                });
                busy += cpu.take_exec_time();
            } else {
                std::thread::sleep(Duration::from_millis(10));
            }
            if sample.elapsed() >= Duration::from_millis(500) {
                worker_metrics.busy.store(
                    (busy.as_secs_f64() / sample.elapsed().as_secs_f64() * 10000.0).min(10000.0)
                        as u64,
                    Ordering::Relaxed,
                );
                let steps = cpu.total_steps();
                worker_ips.store(
                    (steps.saturating_sub(last_steps) as f64 / sample.elapsed().as_secs_f64())
                        as u64,
                    Ordering::Relaxed,
                );
                last_steps = steps;
                let generation = worker_frames_sample
                    .0
                    .lock()
                    .unwrap()
                    .first()
                    .and_then(|f| f.as_ref())
                    .map_or(0, |f| f.generation);
                worker_present_fps.store(
                    (generation.saturating_sub(last_generation) as f64
                        / sample.elapsed().as_secs_f64()) as u64,
                    Ordering::Relaxed,
                );
                last_generation = generation;
                sample = Instant::now();
                busy = Duration::ZERO;
                *worker_cpu_state.lock().unwrap() = Some((cpu.cpu_snapshot(), steps, cpu.state()));
                *worker_crash_report.lock().unwrap() = cpu.last_exit().map(|exit| {
                    let instruction = cpu
                        .read_memory(exit.pc, 4)
                        .ok()
                        .and_then(|bytes| bytes.try_into().ok());
                    (
                        steps,
                        format_crash_report(&exit, &cpu.cpu_snapshot(), steps, instruction),
                    )
                });
            }
            cpu.poll_displays()?;
        }
        cpu.stop();
        Ok(())
    });
    let (mouse, keyboard, displays) = match rx.recv() {
        Ok(v) => v,
        Err(_) => {
            return worker
                .join()
                .map_err(|_| "CPU worker panicked".to_string())?;
        }
    };
    let mut app = App {
        menu: None,
        speed,
        #[cfg(windows)]
        licenses: None,
        #[cfg(windows)]
        cpu_window: None,
        #[cfg(windows)]
        cpu_next_update: Instant::now(),
        cpu_state,
        crash_report,
        #[cfg(windows)]
        crash_shown: None,
        #[cfg(windows)]
        status_bar: None,
        #[cfg(windows)]
        status_text: Default::default(),
        actual_ips,
        running_item: None,
        running_state,
        commands: command_tx,
        disks: HostDiskUi::new(disks),
        worker_error,
        windows: vec![None; displays.len()],
        fps: Arc::new(AtomicU64::new(0)),
        present_fps,
        shutdown: shutdown.clone(),
        displays,
        frames,
        mouse,
        keyboard,
        next: Instant::now(),
        focused: false,
        grabbed: false,
        last_relative: false,
        modifiers: Default::default(),
        suppress_g: false,
        error: None,
    };
    let result = event_loop.run_app(&mut app).map_err(|e| e.to_string());
    shutdown.store(true, Ordering::Release);
    worker
        .join()
        .map_err(|_| "CPU worker panicked".to_string())??;
    result?;
    app.error.map_or(Ok(()), Err)
}
