mod host_config;
mod host_disk;
use host_disk::HostDiskUi;
use kazupc::{
    CpuSnapshot, DiskManager, DisplayConfig, KazuPC, KazuPCConfig, Keyboard, MAX_DISKS, Mouse,
    State, StorageController, format_crash_report,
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
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorGrabMode, Window, WindowId},
};

const STATUS_BAR_HEIGHT: u32 = if cfg!(windows) { 22 } else { 0 };
// The Win32 menu bar eats into the requested inner height, so the
// window must be taller by this much for the guest frame to map
// dot-by-dot instead of being scaled down by the menu height.
const MENU_BAR_HEIGHT: u32 = if cfg!(windows) { 20 } else { 0 };
// Windows and frame slots are preallocated for the maximum display
// count so a config reload on reset can add or remove displays
// without recreating the render thread.
const MAX_DISPLAYS: usize = 4;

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
    // Shared context for the static-page WebViews. Declared after
    // the WebViews so it (and its temp data directory) drops last.
    #[cfg(windows)]
    web_context: Option<wry::WebContext>,
    #[cfg(windows)]
    web_data_dir: Option<WebDataDir>,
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
    // Display list published by the worker; changes when a reset
    // reloads the config with a different display setup.
    displays_shared: Arc<Mutex<Vec<kazupc::DisplayInfo>>>,
    // Effective speed published by the worker (menu changes and
    // config reloads both land here).
    speed_shared: Arc<AtomicU64>,
    synced_speed: u64,
    // A --speed/--max override wins over the file on every reset
    // reload, so menu speed changes are not written to the file.
    speed_from_cli: bool,
    frames: SharedFrames,
    frame_epoch: Arc<AtomicU64>,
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
    // Rows below the guest frame belong to the status bar child
    // window; paint them black so any part it does not cover is
    // not leftover white buffer.
    let guest_rows = display_height as usize * size.width as usize;
    if guest_rows < b.len() {
        b[guest_rows..].fill(0);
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

/// Temp user-data directory for the WebView2 environment, removed
/// on drop. Incognito alone does not stop WebView2 from creating
/// its environment folder (kazupc.exe.WebView2 beside the exe);
/// pointing the context at a temp directory keeps it out of the
/// install folder, and incognito still keeps page data ephemeral.
#[cfg(windows)]
struct WebDataDir(PathBuf);

#[cfg(windows)]
impl Drop for WebDataDir {
    fn drop(&mut self) {
        // Best effort: WebView2 helper processes may still hold
        // files briefly after the WebViews are dropped, so retry
        // for a moment. A leftover temp folder is harmless.
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// WebView for static local pages (licenses, CPU state): incognito
/// with a temp data directory, navigation and new windows denied,
/// context menu and drag-and-drop suppressed.
#[cfg(windows)]
fn locked_webview<'a>(html: &'a str, context: &'a mut wry::WebContext) -> wry::WebViewBuilder<'a> {
    wry::WebViewBuilder::new_with_web_context(context)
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

    /// Shared WebView context backed by a per-process temp data
    /// directory, created on first use and removed when the app
    /// exits (the guard field drops after the WebViews).
    #[cfg(windows)]
    fn web_context(&mut self) -> &mut wry::WebContext {
        if self.web_context.is_none() {
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir()
                .join(format!("kazupc-webview2-{}-{unique}", std::process::id()));
            self.web_data_dir = Some(WebDataDir(dir.clone()));
            self.web_context = Some(wry::WebContext::new(Some(dir)));
        }
        self.web_context.as_mut().unwrap()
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
                            // Write through to the config file (like
                            // Disk menu insert/eject) so the reset
                            // reload keeps the menu-set speed. A
                            // --speed/--max override wins on reload
                            // and is never written; the menu change
                            // then lasts only until the next reset.
                            if !self.speed_from_cli {
                                if let Err(e) = host_config::write_speed(self.speed) {
                                    tinyfiledialogs::message_box_ok(
                                        "CPU speed",
                                        &format!(
                                            "Speed applied, but could not be saved to {}: {e}",
                                            host_config::CONFIG_FILE
                                        ),
                                        MessageBoxIcon::Error,
                                    );
                                }
                            }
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
                    let context = self.web_context();
                    let result = (|| -> Result<_, String> {
                        let window = el
                            .create_window(
                                Window::default_attributes()
                                    .with_title("Third-party Licenses")
                                    .with_inner_size(winit::dpi::LogicalSize::new(800, 600)),
                            )
                            .map_err(|e| e.to_string())?;
                        let view = locked_webview(
                            include_str!("../../../THIRD_PARTY_LICENSES.html"),
                            context,
                        )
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
                    let context = self.web_context();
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
                                context,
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
        let frame_epoch = self.frame_epoch.clone();
        let fps = self.fps.clone();
        let shutdown = self.shutdown.clone();
        std::thread::spawn(move || {
            let mut drawn: Vec<Option<u64>> = vec![None; windows.len()];
            let mut frame_dims: Vec<Option<(u32, u32)>> = vec![None; windows.len()];
            let mut fps_count = 0u64;
            let mut fps_since = Instant::now();
            let mut seen_epoch = frame_epoch.load(Ordering::Acquire);
            while !shutdown.load(Ordering::Acquire) {
                let (lock, wake) = &*frames;
                let guard = lock.lock().unwrap();
                let (guard, _) = wake
                    .wait_timeout(guard, Duration::from_millis(100))
                    .unwrap();
                drop(guard);
                // A rebuilt machine restarts frame generations;
                // forget what was drawn so new frames are not
                // mistaken for already-drawn ones.
                let epoch = frame_epoch.load(Ordering::Acquire);
                if epoch != seen_epoch {
                    seen_epoch = epoch;
                    drawn = vec![None; windows.len()];
                    frame_dims = vec![None; windows.len()];
                }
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
                        if frame_dims[index] != Some((*width, *height)) {
                            // The menu bar eats MENU_BAR_HEIGHT of
                            // the requested inner height on Windows,
                            // so the settled client height is the
                            // frame plus the status bar only. Skip
                            // the request when already settled:
                            // re-requesting the compensated size
                            // grows the window by the menu height.
                            let status = if index == 0 { STATUS_BAR_HEIGHT } else { 0 };
                            let inner = windows[index].inner_size();
                            if inner.width != *width || inner.height != height + status {
                                let bar = if index == 0 {
                                    STATUS_BAR_HEIGHT + MENU_BAR_HEIGHT
                                } else {
                                    0
                                };
                                let _ = windows[index].request_inner_size(
                                    winit::dpi::PhysicalSize::new(*width, height + bar),
                                );
                            }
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

    /// Pin the status bar to the bottom of display 0's client
    /// area. Position comes from the real client rect, not winit's
    /// inner size: the menu bar makes the two disagree by
    /// MENU_BAR_HEIGHT, which pushed the bar partly below the
    /// client area and clipped its text. Only moves the bar when
    /// it is actually out of place.
    #[cfg(windows)]
    fn sync_status_bar(&self) {
        let Some(bar) = self.status_bar else {
            return;
        };
        // SAFETY: bar is the live status bar child window; its
        // parent is the live display 0 window.
        unsafe {
            use windows_sys::Win32::{
                Foundation::{HWND, POINT, RECT},
                Graphics::Gdi::ClientToScreen,
                UI::WindowsAndMessaging::{GetClientRect, GetParent, GetWindowRect, MoveWindow},
            };
            let bar = bar as HWND;
            let parent = GetParent(bar);
            if parent.is_null() {
                return;
            }
            let mut client = RECT::default();
            GetClientRect(parent, &mut client);
            let width = client.right - client.left;
            let top = client.bottom - STATUS_BAR_HEIGHT as i32;
            let mut origin = POINT {
                x: client.left,
                y: top,
            };
            ClientToScreen(parent, &mut origin);
            let mut current = RECT::default();
            GetWindowRect(bar, &mut current);
            if current.left != origin.x
                || current.top != origin.y
                || current.right - current.left != width
                || current.bottom - current.top != STATUS_BAR_HEIGHT as i32
            {
                MoveWindow(bar, 0, top, width, STATUS_BAR_HEIGHT as i32, 1);
            }
        }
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
            for index in 0..MAX_DISPLAYS {
                let display = self.displays.get(index);
                let (width, height) = display.map_or((640, 480), |d| (d.width, d.height));
                let w = Arc::new(
                    el.create_window(
                        Window::default_attributes()
                            .with_title(format!("KazuPC Display {index}"))
                            .with_visible(display.is_some())
                            .with_resizable(false)
                            .with_enabled_buttons(
                                winit::window::WindowButtons::CLOSE
                                    | winit::window::WindowButtons::MINIMIZE,
                            )
                            .with_inner_size(winit::dpi::PhysicalSize::new(
                                width,
                                height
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
                menu.append(&self.disks.menu()?)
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
        let Some(index) = self
            .windows
            .iter()
            .position(|w| w.as_ref().is_some_and(|w| w.id() == id))
        else {
            return;
        };
        self.sync_mouse();
        match event {
            WindowEvent::Resized(_size) => {
                // Only display 0 owns the status bar. The hidden
                // preallocated display windows also report Resized
                // at startup; honoring those moved the bar up by
                // the status height and left a white strip below.
                #[cfg(windows)]
                if index == 0 {
                    self.sync_status_bar();
                }
            }
            WindowEvent::CloseRequested => self.menu_event("machine.exit", el),
            WindowEvent::RedrawRequested => {
                // The render thread owns drawing.
                let _ = index;
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let (Some(w), Some(display)) = (&self.windows[index], self.displays.get(index)) {
                    let bar = if index == 0 { STATUS_BAR_HEIGHT } else { 0 };
                    let s = w.inner_size();
                    // Only the guest frame area drives the guest
                    // mouse. Moves over the status bar or outside
                    // the client area (window border crossing can
                    // report those) keep the last position instead
                    // of clamping to an edge and firing a jump.
                    let guest_height = s.height.saturating_sub(bar);
                    if position.x >= 0.0
                        && position.y >= 0.0
                        && position.x < s.width as f64
                        && position.y < guest_height as f64
                    {
                        self.mouse.position(
                            (position.x * display.width as f64 / s.width as f64)
                                .clamp(0.0, (display.width - 1) as f64)
                                as i32,
                            (position.y * display.height as f64 / guest_height as f64)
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
        // Follow display/speed changes from a config reload on reset.
        let shared_displays = self.displays_shared.lock().unwrap().clone();
        if shared_displays != self.displays {
            self.displays = shared_displays;
            for (index, window) in self.windows.iter().enumerate() {
                if let Some(window) = window {
                    let display = self.displays.get(index);
                    window.set_visible(display.is_some());
                    if let Some(display) = display {
                        let status = if index == 0 { STATUS_BAR_HEIGHT } else { 0 };
                        let inner = window.inner_size();
                        if inner.width != display.width || inner.height != display.height + status {
                            let bar = if index == 0 {
                                STATUS_BAR_HEIGHT + MENU_BAR_HEIGHT
                            } else {
                                0
                            };
                            let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(
                                display.width,
                                display.height + bar,
                            ));
                        }
                    }
                }
            }
        }
        let shared_speed = self.speed_shared.load(Ordering::Acquire);
        if shared_speed != self.synced_speed {
            self.synced_speed = shared_speed;
            self.speed = shared_speed;
        }
        let message = self.worker_error.lock().unwrap().take();
        if let Some(message) = message {
            tinyfiledialogs::message_box_ok("KazuPC", &message, MessageBoxIcon::Error);
        }
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            self.menu_event(&event.id.0, el);
        }
        if let Some(item) = &self.running_item {
            item.set_checked(self.running_state.load(Ordering::Acquire));
        }
        self.disks.sync_labels();
        #[cfg(windows)]
        self.sync_status_bar();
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

/// Command line options that override the config file, re-applied
/// on every config reload so a reset keeps honoring them.
#[derive(Default)]
struct CliOverrides {
    cores: Option<u32>,
    speed: Option<u64>,
    display_count: Option<usize>,
    disks: Vec<PathBuf>,
}

fn effective_config(
    mut config: host_config::HostConfig,
    cli: &CliOverrides,
) -> host_config::HostConfig {
    if let Some(cores) = cli.cores {
        config.cores = cores;
    }
    if let Some(speed) = cli.speed {
        config.speed = speed;
    }
    if let Some(count) = cli.display_count {
        config.display_count = count;
    }
    config
}

/// Resolve [disks] paths plus --disk images into slot assignments.
/// A configured path that does not exist leaves the slot empty with
/// a warning; images are never created automatically. --disk images
/// fill the lowest-numbered empty slots and must exist (validated
/// when staged).
fn resolve_slots(
    config: &host_config::HostConfig,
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
            return Err("No empty disk slot for --disk (all 8 slots are configured)".into());
        };
        slots[slot] = Some(path.clone());
    }
    Ok(slots)
}

fn staged_manager(slots: &[Option<PathBuf>; MAX_DISKS]) -> Result<DiskManager, String> {
    let mut manager = DiskManager::new();
    for (slot, path) in slots.iter().enumerate() {
        if let Some(path) = path {
            manager.stage(slot, Some(path.as_path()))?;
        }
    }
    Ok(manager)
}

/// Host-side devices and channels shared across machine rebuilds, so
/// the UI keeps working with the same mouse/keyboard handles and
/// disk manager when a config reload replaces the machine.
struct SharedDevices {
    mouse: Arc<Mouse>,
    keyboard: Arc<Keyboard>,
    metrics: Arc<kazupc::Metrics>,
    nvram: Arc<kazupc::Nvram>,
    disks: Arc<Mutex<DiskManager>>,
    errors: Arc<Mutex<Option<String>>>,
    frames: SharedFrames,
    frame_epoch: Arc<AtomicU64>,
    displays: Arc<Mutex<Vec<kazupc::DisplayInfo>>>,
    speed: Arc<AtomicU64>,
    reset_flag: Arc<AtomicBool>,
    frame_proxy: EventLoopProxy<()>,
}

fn build_machine(
    config: &host_config::HostConfig,
    shared: &SharedDevices,
    manager: &mut DiskManager,
) -> Result<(KazuPC, Vec<kazupc::DisplayInfo>, Arc<StorageController>), String> {
    let mut cpu = KazuPC::new(KazuPCConfig {
        cores: config.cores,
        ram_size: config.ram_mb * 1024 * 1024,
        ..Default::default()
    })?;
    // Display 0 keeps the legacy addresses firmware and guests
    // expect; extra displays sit in a high MMIO window and are
    // discoverable through the bus device list.
    let mut display_ids = Vec::new();
    for index in 0..config.display_count {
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
    cpu.add_mouse_with(shared.mouse.clone(), 0x3_0000_0000)?;
    cpu.add_keyboard_with(shared.keyboard.clone(), 0x3_0000_1000)?;
    cpu.add_timer(0x3_0000_2000)?;
    cpu.add_interrupt_controller(0x3_0000_3000)?;
    cpu.add_system_controller(0x3_0000_8000)?;
    let controller = cpu.enable_storage(0x3_0000_a000)?;
    manager.apply(&controller)?;
    // Staged disk menu changes apply on every reset, including
    // guest-initiated ones. The flag lets the worker notice guest
    // resets so it can reload the config afterwards.
    let reset_disks = shared.disks.clone();
    let reset_controller = controller.clone();
    let reset_errors = shared.errors.clone();
    let reset_flag = shared.reset_flag.clone();
    cpu.on_reset(move |_| {
        if let Err(e) = reset_disks.lock().unwrap().apply(&reset_controller) {
            *reset_errors.lock().unwrap() = Some(format!("Disk reset failed: {e}"));
        }
        reset_flag.store(true, Ordering::Release);
    });
    cpu.set_speed(config.speed);
    shared
        .metrics
        .ram
        .store(config.ram_mb * 1024 * 1024, Ordering::Relaxed);
    cpu.add_device("metrics", 0x3_0000_6000, 16, shared.metrics.clone())?;
    cpu.add_device(
        "nvram",
        0x3_0000_7000,
        kazupc::NVRAM_SIZE as u64,
        shared.nvram.clone(),
    )?;
    cpu.install_firmware(
        0x1_0000_0000,
        include_bytes!(concat!(env!("OUT_DIR"), "/kccioi.rom")),
    )?;
    let frames = shared.frames.clone();
    let frame_proxy = shared.frame_proxy.clone();
    cpu.on_frame(move |f| {
        let _ = frame_proxy.send_event(());
        if let Ok(mut slots) = frames.0.lock() {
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
        frames.1.notify_all();
    });
    let infos = display_ids
        .iter()
        .map(|id| cpu.get_display(*id).ok_or("Missing display"))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((cpu, infos, controller))
}

fn publish(
    shared: &SharedDevices,
    config: &host_config::HostConfig,
    infos: Vec<kazupc::DisplayInfo>,
) {
    *shared.displays.lock().unwrap() = infos;
    shared.speed.store(config.speed, Ordering::Release);
    // Clear frames and bump the epoch so the render thread redraws
    // from the new machine instead of trusting old generations.
    {
        let mut slots = shared.frames.0.lock().unwrap();
        for slot in slots.iter_mut() {
            *slot = None;
        }
    }
    shared.frame_epoch.fetch_add(1, Ordering::AcqRel);
    shared.frames.1.notify_all();
}

fn structural_change(a: &host_config::HostConfig, b: &host_config::HostConfig) -> bool {
    a.cores != b.cores
        || a.ram_mb != b.ram_mb
        || a.display_count != b.display_count
        || a.display_width != b.display_width
        || a.display_height != b.display_height
        || a.refresh_rate != b.refresh_rate
}

/// Reset with a config reload. `already_reset` is true for
/// guest-initiated resets, where the machine has already reset (and
/// restarted, unless it was a shutdown) inside `tick` before the
/// worker could intervene; no guest code runs between that reset
/// and this call, so applying the new config here is still atomic
/// from the guest's point of view. A missing or invalid config file
/// keeps the running configuration and reports an error. When the
/// config changed, it wins over staged disk menu changes; when it
/// did not, staged changes apply as before.
#[allow(clippy::too_many_arguments)]
fn reset_with_reload(
    cpu: &mut KazuPC,
    controller: &mut Arc<StorageController>,
    current: &mut host_config::HostConfig,
    cli: &CliOverrides,
    shared: &SharedDevices,
    already_reset: bool,
    start_after: bool,
) {
    let report = |message: String| {
        *shared.errors.lock().unwrap() = Some(message);
    };
    let plain_reset = |cpu: &mut KazuPC| {
        if !already_reset {
            cpu.reset();
            if start_after {
                cpu.start();
            }
        }
    };
    let next = match host_config::reload() {
        Ok(file) => effective_config(file, cli),
        Err(e) => {
            report(format!("Config reload failed, keeping current config: {e}"));
            plain_reset(cpu);
            return;
        }
    };
    if next == *current {
        plain_reset(cpu);
        return;
    }
    if structural_change(current, &next) {
        // RAM, cores or displays changed: rebuild the machine,
        // reusing the shared host devices. Build first so a failure
        // leaves the current machine untouched; stop it first so
        // secondary harts do not run against shared devices and
        // disk files while the new machine is built.
        if !already_reset {
            cpu.stop();
        }
        let built = resolve_slots(&next, &cli.disks)
            .and_then(|slots| staged_manager(&slots))
            .and_then(|mut manager| {
                build_machine(&next, shared, &mut manager).map(|built| (built, manager))
            });
        match built {
            Ok(((new_cpu, infos, new_controller), manager)) => {
                *shared.disks.lock().unwrap() = manager;
                *cpu = new_cpu;
                *controller = new_controller;
                publish(shared, &next, infos);
                *current = next;
                if start_after {
                    cpu.start();
                }
            }
            Err(e) => {
                report(format!("Config reload failed, keeping current config: {e}"));
                plain_reset(cpu);
            }
        }
        return;
    }
    // Speed and/or disks only: apply in place, retaining RAM.
    cpu.set_speed(next.speed);
    shared.speed.store(next.speed, Ordering::Release);
    if next.disks != current.disks {
        let staged = resolve_slots(&next, &cli.disks).and_then(|slots| staged_manager(&slots));
        match staged {
            Ok(mut manager) => {
                if already_reset {
                    // The guest reset already applied staged menu
                    // changes; the reloaded config wins over them.
                    match manager.apply(controller) {
                        Ok(()) => {
                            *shared.disks.lock().unwrap() = manager;
                            current.disks = next.disks.clone();
                        }
                        Err(e) => report(format!("Disk config reload failed: {e}")),
                    }
                } else {
                    *shared.disks.lock().unwrap() = manager;
                    current.disks = next.disks.clone();
                    cpu.reset();
                    if start_after {
                        cpu.start();
                    }
                }
            }
            Err(e) => {
                report(format!("Disk config reload failed: {e}"));
                plain_reset(cpu);
            }
        }
    } else {
        plain_reset(cpu);
    }
    current.speed = next.speed;
}

fn main() -> Result<(), String> {
    if std::env::args_os().nth(1) == Some(std::ffi::OsString::from("kvd")) {
        return host_disk::command(&std::env::args_os().skip(2).collect::<Vec<_>>());
    }
    let mut args = std::env::args_os().skip(1);
    // kazupc-machine.toml supplies defaults; CLI options override,
    // including on config reloads at reset.
    let file_config = host_config::load()?;
    let mut cli = CliOverrides::default();
    while let Some(v) = args.next() {
        if v == "--max" {
            cli.speed = Some(0);
        } else if v == "--disk" {
            if cli.disks.len() >= MAX_DISKS {
                return Err(format!("At most {MAX_DISKS} disks"));
            }
            cli.disks
                .push(PathBuf::from(args.next().ok_or("Missing --disk path")?));
        } else if v == "--displays" {
            let count = args
                .next()
                .ok_or("Missing display count")?
                .to_string_lossy()
                .parse::<usize>()
                .map_err(|_| "Invalid display count")?;
            if !(1..=4).contains(&count) {
                return Err("Display count must be 1..=4".into());
            }
            cli.display_count = Some(count);
        } else if v == "--cores" {
            cli.cores = Some(
                args.next()
                    .ok_or("Missing core count")?
                    .to_string_lossy()
                    .parse::<u32>()
                    .map_err(|_| "Invalid core count")?,
            );
        } else if v == "--speed" {
            cli.speed = Some(
                args.next()
                    .ok_or("Missing speed")?
                    .to_string_lossy()
                    .parse::<u64>()
                    .map_err(|_| "Invalid speed")?,
            );
        } else {
            return Err("Usage: kazupc [--disk image.kvd]... [--cores N] [--displays N] [--max | --speed N]".into());
        }
    }
    let speed_from_cli = cli.speed.is_some();
    let config = effective_config(file_config, &cli);
    let speed = config.speed;
    let disks = Arc::new(Mutex::new(DiskManager::new()));
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    let frame_proxy = event_loop.create_proxy();
    let worker_error = Arc::new(Mutex::new(None::<String>));
    let frames: SharedFrames = Arc::new((
        Mutex::new((0..MAX_DISPLAYS).map(|_| None).collect::<Vec<_>>()),
        Condvar::new(),
    ));
    let frame_epoch = Arc::new(AtomicU64::new(0));
    let displays_shared = Arc::new(Mutex::new(Vec::new()));
    let speed_shared = Arc::new(AtomicU64::new(speed));
    let shutdown = Arc::new(AtomicBool::new(false));
    let (command_tx, command_rx) = mpsc::channel::<MachineCommand>();
    let running_state = Arc::new(AtomicBool::new(true));
    let worker_running_state = running_state.clone();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let worker_frames_sample = frames.clone();
    let shared = SharedDevices {
        mouse: Arc::new(Mouse::default()),
        keyboard: Arc::new(Keyboard::default()),
        metrics: Arc::new(kazupc::Metrics::default()),
        nvram: Arc::new(kazupc::Nvram::open("kccioi.nvram").map_err(|e| e.to_string())?),
        disks: disks.clone(),
        errors: worker_error.clone(),
        frames: frames.clone(),
        frame_epoch: frame_epoch.clone(),
        displays: displays_shared.clone(),
        speed: speed_shared.clone(),
        reset_flag: Arc::new(AtomicBool::new(false)),
        frame_proxy,
    };
    let cpu_state = Arc::new(Mutex::new(None));
    let worker_cpu_state = cpu_state.clone();
    let crash_report = Arc::new(Mutex::new(None));
    let worker_crash_report = crash_report.clone();
    let actual_ips = Arc::new(AtomicU64::new(0));
    let worker_ips = actual_ips.clone();
    let present_fps = Arc::new(AtomicU64::new(0));
    let worker_present_fps = present_fps.clone();
    let worker_shutdown = shutdown.clone();
    let worker = std::thread::spawn(move || -> Result<(), String> {
        let mut current = config;
        let slots = resolve_slots(&current, &cli.disks)?;
        let mut manager = staged_manager(&slots)?;
        let (mut cpu, infos, mut controller) = build_machine(&current, &shared, &mut manager)?;
        *shared.disks.lock().unwrap() = manager;
        publish(&shared, &current, infos.clone());
        tx.send((shared.mouse.clone(), shared.keyboard.clone(), infos))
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
                    MachineCommand::Speed(n) => {
                        cpu.set_speed(n);
                        current.speed = n;
                        shared.speed.store(n, Ordering::Release);
                    }
                    MachineCommand::Reset => {
                        shared.reset_flag.store(false, Ordering::Release);
                        reset_with_reload(
                            &mut cpu,
                            &mut controller,
                            &mut current,
                            &cli,
                            &shared,
                            false,
                            true,
                        );
                        shared.reset_flag.store(false, Ordering::Release);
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
                // Guest-initiated reset/shutdown: the machine has
                // already reset inside tick; reload the config now,
                // before any further guest execution.
                if shared.reset_flag.swap(false, Ordering::AcqRel) {
                    let start_after = cpu.state() == kazupc::State::Running;
                    reset_with_reload(
                        &mut cpu,
                        &mut controller,
                        &mut current,
                        &cli,
                        &shared,
                        true,
                        start_after,
                    );
                    shared.reset_flag.store(false, Ordering::Release);
                }
            } else {
                std::thread::sleep(Duration::from_millis(10));
            }
            if sample.elapsed() >= Duration::from_millis(500) {
                shared.metrics.busy.store(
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
        web_context: None,
        #[cfg(windows)]
        web_data_dir: None,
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
        windows: vec![None; MAX_DISPLAYS],
        fps: Arc::new(AtomicU64::new(0)),
        present_fps,
        shutdown: shutdown.clone(),
        displays,
        displays_shared,
        speed_shared,
        synced_speed: speed,
        speed_from_cli,
        frames,
        frame_epoch,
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
    // Drop the WebViews and their temp data directory now, while
    // the process is still alive to clean up after WebView2.
    #[cfg(windows)]
    {
        app.licenses = None;
        app.cpu_window = None;
        app.web_context = None;
        app.web_data_dir = None;
    }
    shutdown.store(true, Ordering::Release);
    worker
        .join()
        .map_err(|_| "CPU worker panicked".to_string())??;
    result?;
    app.error.map_or(Ok(()), Err)
}
