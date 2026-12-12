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

/// Logical height of the custom-drawn status bar on display 0.
/// The bar is painted by the render thread into the rows below
/// the guest frame (see draw_status_bar), so the window inner
/// size is exactly guest height plus this bar: no native status
/// bar child window and no menu-height guessing. The native
/// menu bar may still eat into a requested inner height on
/// Windows; the render thread measures the settled size and
/// feeds the error back into the next request instead of
/// assuming a menu height.
const STATUS_BAR_HEIGHT: u32 = 22;

/// Physical-pixel height of the status bar on `window`. The bar
/// scales with display DPI in whole steps only, so the bitmap
/// font always renders at its native size (or an exact integer
/// multiple) instead of a fractional resample. The guest frame
/// is sized in physical pixels; using the unscaled constant on
/// a scaled display shrank (or grew) the guest area and
/// stretched the frame vertically.
fn status_bar_height(window: &Window) -> u32 {
    STATUS_BAR_HEIGHT * (window.scale_factor().round().max(1.0) as u32)
}
// Windows and frame slots are preallocated for the maximum display
// count so a config reload on reset can add or remove displays
// without recreating the render thread.
const MAX_DISPLAYS: usize = 4;

/// Everything the custom-drawn status bar (and the Resources
/// window) shows, published by the event loop and painted by
/// the render thread. Hart bar percents are rounded to whole
/// percents so equality is a useful change check.
#[derive(Clone, Default, PartialEq)]
struct StatusData {
    running: bool,
    cpu_text: String,
    mouse_text: String,
    hart_bars: Vec<u8>,
}

/// Geometry of the per-hart bars frame at the right end of the
/// status bar, in physical pixels: (x, frame width, bar width,
/// gap). Shared by the painter and the click test so the
/// clickable area is exactly the framed graph. Bars and gaps
/// shrink as the hart count grows (64 harts use 1px bars with
/// 1px gaps at scale 1), and shrink further on a narrow window,
/// so the frame never runs off the right edge or over the CPU
/// text on a 640px-wide guest.
fn hart_bars_frame(window_width: u32, scale: u32, hart_count: usize) -> (u32, u32, u32, u32) {
    let scale = scale.max(1);
    let count = hart_count.max(1) as u32;
    let mut bar_w = if count <= 16 {
        4
    } else if count <= 32 {
        2
    } else {
        1
    } * scale;
    let mut gap = scale;
    let frame_width = |bar_w: u32, gap: u32| count * bar_w + (count - 1) * gap + 4 * scale;
    // Keep the frame inside the window with its right margin;
    // drop the gap first, then the bar width, before clipping.
    let available = window_width.saturating_sub(6 * scale);
    if frame_width(bar_w, gap) > available {
        gap = 0;
    }
    while frame_width(bar_w, gap) > available && bar_w > 1 {
        bar_w -= 1;
    }
    let width = frame_width(bar_w, gap).min(available);
    let x = window_width.saturating_sub(width + 6 * scale);
    (x, width, bar_w, gap)
}

/// Logical size of the Resources window. Hart bars wrap into
/// rows of at most 32, and the window grows by one row block
/// per extra row, so 64 harts get two full rows instead of
/// being squeezed (and clipped) into one.
const RESOURCES_WIDTH: u32 = 400;
const RESOURCES_BASE_HEIGHT: u32 = 270;
const RESOURCES_ROW_EXTRA: u32 = 92;
const RESOURCES_MAX_PER_ROW: usize = 32;

fn resources_rows(hart_count: usize) -> usize {
    hart_count.max(1).div_ceil(RESOURCES_MAX_PER_ROW)
}

fn resources_height(hart_count: usize) -> u32 {
    RESOURCES_BASE_HEIGHT + (resources_rows(hart_count) as u32 - 1) * RESOURCES_ROW_EXTRA
}

/// Integer paint scale for the Resources window: the DPI scale
/// rounded to a whole step, but never so large that the
/// logical layout overflows the physical window. At 150% DPI
/// the window is 600x405 physical for a 400x270 layout, so
/// scale 2 (the rounded DPI) would clip the hart bars; scale
/// 1 fits with margin and stays sharp.
fn resources_scale(
    window_width: u32,
    window_height: u32,
    dpi_scale: usize,
    hart_count: usize,
) -> usize {
    let fit_w = (window_width / RESOURCES_WIDTH).max(1) as usize;
    let fit_h = (window_height / resources_height(hart_count)).max(1) as usize;
    dpi_scale.max(1).min(fit_w).min(fit_h)
}

/// MIPS with a fixed single decimal place, so the status bar
/// and Resources text never changes shape (2.0, not 2.00 or 2)
/// as the value moves.
fn fmt_mips(v: f64) -> String {
    format!("{v:.1}")
}

/// Render a CPU snapshot as fixed-width text for the CPU State window.
#[cfg(windows)]
fn format_cpu_state(
    snapshot: &CpuSnapshot,
    steps: usize,
    state: State,
    metrics: &kazupc::MachineMetrics,
) -> String {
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
    out += &format!(
        "total   {:.2} MIPS  usage(avg) {:.1}%  busy(max) {:.1}%  running {} waiting {} stopped {}\n",
        metrics.total_mips(),
        metrics.average_usage_percent,
        metrics.max_busy_percent,
        metrics.running_harts,
        metrics.waiting_harts,
        metrics.stopped_harts,
    );
    out += "hart state    MIPS   usage%   busy%   wfi%  throttle%  limit MIPS  instructions\n";
    for hart in &metrics.harts {
        out += &format!(
            "{:<4} {:<8?} {:>7.2} {:>7.1} {:>6.1} {:>6.1} {:>9.1} {:>11} {:>13}\n",
            hart.hart_id,
            hart.state,
            hart.mips(),
            hart.usage_percent,
            hart.busy_percent,
            hart.wfi_percent,
            hart.throttle_percent,
            if hart.limit_ips == 0 {
                "unlimited".to_string()
            } else {
                format!("{:.2}", hart.limit_ips as f64 / 1_000_000.0)
            },
            hart.instructions,
        );
    }
    out += "\n";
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

/// Map a cursor position in a display window's client area to
/// guest pixels. The guest frame is scaled to fill the client
/// area above the status bar (see draw_one), so the inverse
/// scale uses the current guest mode, not the configured one:
/// after a guest resolution change the window may still be
/// settling, and a 3840x2160 guest in a smaller window (or a
/// 640x480 guest in a larger one) must still track the pointer.
/// Returns None over the status bar or outside the client area,
/// so the last guest position is kept instead of clamping to an
/// edge and firing a jump.
fn map_cursor(
    x: f64,
    y: f64,
    client_width: u32,
    client_height: u32,
    status_bar: u32,
    guest_width: u32,
    guest_height: u32,
) -> Option<(i32, i32)> {
    let guest_area_height = client_height.saturating_sub(status_bar);
    if client_width == 0
        || guest_area_height == 0
        || guest_width == 0
        || guest_height == 0
        || x < 0.0
        || y < 0.0
        || x >= client_width as f64
        || y >= guest_area_height as f64
    {
        return None;
    }
    Some((
        (x * guest_width as f64 / client_width as f64).clamp(0.0, (guest_width - 1) as f64) as i32,
        (y * guest_height as f64 / guest_area_height as f64).clamp(0.0, (guest_height - 1) as f64)
            as i32,
    ))
}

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
    cpu_state: Arc<Mutex<Option<(CpuSnapshot, usize, State, kazupc::MachineMetrics)>>>,
    // Latest crash report (step count, text) from the worker; the CPU
    // State window opens automatically when a new one appears.
    #[allow(dead_code)]
    crash_report: Arc<Mutex<Option<(usize, String)>>>,
    #[cfg(windows)]
    crash_shown: Option<usize>,
    // Status bar text shared with the render thread, which
    // paints it below the guest frame on display 0.
    status_text: Arc<Mutex<StatusData>>,
    // Compact custom-drawn Resources window (winit + softbuffer,
    // not a WebView), opened by clicking the status bar hart
    // bars. Single instance: clicking again focuses it.
    // The surface lives on a painter thread (see open_resources)
    // so the window keeps updating while the Windows modal
    // move/resize/menu loop blocks the event loop; this side
    // only keeps the window handle and the painter stop flag.
    resources: Option<(Arc<Window>, Arc<AtomicBool>)>,
    // Guest RAM capacity published by the worker (config reloads
    // on reset can change it), shown by the Resources window.
    ram_mb: Arc<AtomicU64>,
    // Read by the status bar.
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
    // Cursor is over display 0's status bar: presses there do
    // not reach the guest (releases always do, so a drag ending
    // on the bar cannot leave a button stuck).
    over_status_bar: bool,
    // Cursor is over the hart bars graph in the status bar.
    over_hart_bars: bool,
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

/// IBM Plex Sans JP bitmap font shared with the firmware UI:
/// per glyph a 1/64-pixel advance, an x offset, then an 18x20
/// alpha mask. See crates/kccioi-ui for the generator format.
const STATUS_FONT: &[u8] = include_bytes!("../../kccioi-ui/src/font14.bin");
const STATUS_FONT_W: usize = 18;
const STATUS_FONT_H: usize = 20;

/// Fill a rectangle in a softbuffer pixel buffer, clipped.
fn fill_rect(buffer: &mut [u32], width: usize, x: i64, y: i64, w: i64, h: i64, color: u32) {
    if width == 0 {
        return;
    }
    let height = (buffer.len() / width) as i64;
    for yy in y.max(0)..(y + h).min(height) {
        for xx in x.max(0)..(x + w).min(width as i64) {
            buffer[yy as usize * width + xx as usize] = color;
        }
    }
}

/// Draw bitmap-font text at integer `scale`, clipped to
/// x in [clip_x0, clip_x1). Glyphs render at native size (or an
/// exact integer multiple) with alpha blending, no resampling.
#[allow(clippy::too_many_arguments)]
fn draw_text(
    buffer: &mut [u32],
    width: usize,
    x: i64,
    y: i64,
    scale: usize,
    text: &str,
    color: u32,
    clip_x0: i64,
    clip_x1: i64,
) {
    if width == 0 {
        return;
    }
    let height = (buffer.len() / width) as i64;
    // Pen position in 1/64 logical pixels, rounded to whole
    // pixels per glyph like the firmware UI.
    let mut pen: i64 = 0;
    for byte in text.bytes() {
        let index = if (32..=126).contains(&byte) {
            byte - 32
        } else {
            31
        } as usize;
        let start = index * (3 + STATUS_FONT_W * STATUS_FONT_H);
        let advance = i64::from(u16::from_le_bytes([
            STATUS_FONT[start],
            STATUS_FONT[start + 1],
        ]));
        let offset = i64::from(STATUS_FONT[start + 2] as i8);
        let mask = &STATUS_FONT[start + 3..start + 3 + STATUS_FONT_W * STATUS_FONT_H];
        let gx = x + ((pen + 32).div_euclid(64) + offset) * scale as i64;
        for sy in 0..STATUS_FONT_H {
            let dy0 = y + (sy * scale) as i64;
            for sx in 0..STATUS_FONT_W {
                let alpha = u32::from(mask[sy * STATUS_FONT_W + sx]);
                if alpha == 0 {
                    continue;
                }
                let dx0 = gx + (sx * scale) as i64;
                for dy in dy0.max(0)..(dy0 + scale as i64).min(height) {
                    for dx in dx0.max(clip_x0)..(dx0 + scale as i64).min(clip_x1) {
                        if dx < 0 || dx >= width as i64 {
                            continue;
                        }
                        let cell = &mut buffer[dy as usize * width + dx as usize];
                        let bg = *cell;
                        let blend = |shift: u32| {
                            let fg = (color >> shift) & 0xff;
                            let bgc = (bg >> shift) & 0xff;
                            (fg * alpha + bgc * (255 - alpha) + 127) / 255
                        };
                        *cell = blend(0) | (blend(8) << 8) | (blend(16) << 16);
                    }
                }
            }
        }
        pen += advance;
        if x + pen.div_euclid(64) * scale as i64 >= clip_x1 {
            break;
        }
    }
}

/// Width of bitmap-font text in logical pixels.
fn text_width(text: &str) -> i64 {
    let mut pen: i64 = 0;
    for byte in text.bytes() {
        let index = if (32..=126).contains(&byte) {
            byte - 32
        } else {
            31
        } as usize;
        let start = index * (3 + STATUS_FONT_W * STATUS_FONT_H);
        pen += i64::from(u16::from_le_bytes([
            STATUS_FONT[start],
            STATUS_FONT[start + 1],
        ]));
    }
    (pen + 32).div_euclid(64)
}

/// Play triangle (running) or pause bars, drawn as shapes in a
/// 12x12 logical box at (x, y).
fn draw_run_icon(buffer: &mut [u32], width: usize, x: i64, y: i64, scale: i64, running: bool) {
    let color = 0x207040;
    if running {
        for row in 0..12 {
            let half = if row < 6 { row } else { 11 - row };
            fill_rect(
                buffer,
                width,
                x + 2 * scale,
                y + row * scale,
                (2 + half * 2) * scale,
                scale,
                color,
            );
        }
    } else {
        fill_rect(
            buffer,
            width,
            x + 2 * scale,
            y,
            3 * scale,
            12 * scale,
            0x806020,
        );
        fill_rect(
            buffer,
            width,
            x + 7 * scale,
            y,
            3 * scale,
            12 * scale,
            0x806020,
        );
    }
}

/// Gear shape in a 12x12 logical box: toothed ring with a hole.
fn draw_gear_icon(buffer: &mut [u32], width: usize, x: i64, y: i64, scale: i64) {
    let color = 0x404040;
    for row in 0..12 {
        for col in 0..12 {
            let dx: i64 = col - 5;
            let dy: i64 = row - 5;
            let dist2 = dx * dx + dy * dy;
            // Ring plus four teeth (top/bottom/left/right).
            let tooth = (dx.abs() <= 1 && dy.abs() >= 5) || (dy.abs() <= 1 && dx.abs() >= 5);
            if (6..=20).contains(&dist2) || tooth {
                fill_rect(
                    buffer,
                    width,
                    x + col * scale,
                    y + row * scale,
                    scale,
                    scale,
                    color,
                );
            }
        }
    }
}

/// Mouse shape in a 12x12 logical box: rounded body outline
/// with a wheel line.
fn draw_mouse_icon(buffer: &mut [u32], width: usize, x: i64, y: i64, scale: i64) {
    let color = 0x404040;
    for row in 0..12 {
        for col in 3..9 {
            let edge = row == 0 || row == 11 || col == 3 || col == 8;
            let corner = (row == 0 || row == 11) && (col == 3 || col == 8);
            if edge && !corner {
                fill_rect(
                    buffer,
                    width,
                    x + col * scale,
                    y + row * scale,
                    scale,
                    scale,
                    color,
                );
            }
        }
    }
    fill_rect(
        buffer,
        width,
        x + 5 * scale,
        y + scale,
        scale,
        3 * scale,
        color,
    );
}

/// Paint the custom status bar into `buffer` rows
/// `top..top + bar_height`: light background, top border, icon
/// plus text parts (running state, CPU MIPS/busy/fps, mouse
/// mode), and the per-hart usage bars in a framed box with a
/// distinct dark background at the right end. Clicking the
/// bars opens the Resources window. `bar_height` is a whole
/// multiple of the logical bar height (see status_bar_height),
/// so glyphs and icons render at that integer scale with no
/// resampling.
fn draw_status_bar(buffer: &mut [u32], width: u32, top: u32, bar_height: u32, data: &StatusData) {
    let width = width as usize;
    let top = top as usize;
    let bar_height = bar_height as usize;
    if width == 0 || bar_height == 0 || top >= buffer.len() / width.max(1) {
        return;
    }
    let rows = bar_height.min(buffer.len() / width - top);
    let scale = (bar_height / STATUS_BAR_HEIGHT as usize).max(1);
    let s = scale as i64;
    for row in 0..rows {
        let color = if row == 0 { 0xa0a0a0 } else { 0xf0f0f0 };
        buffer[(top + row) * width..(top + row + 1) * width].fill(color);
    }
    let glyph_top = top as i64 + (bar_height as i64 - (STATUS_FONT_H * scale) as i64) / 2;
    let icon_top = top as i64 + (bar_height as i64 - 12 * s) / 2;
    let (bars_x, bars_w, bar_w, bar_gap) =
        hart_bars_frame(width as u32, scale as u32, data.hart_bars.len());
    let bars_x = bars_x as i64;
    // Part separators; the mouse part ends where the bars begin.
    // The CPU part grows past its usual width when a speed
    // limit adds the "/ limit" figure, so size it to the text.
    let cpu_end = (110 + 22 + text_width(&data.cpu_text) + 6).max(430) * s;
    let bounds = [0i64, 110 * s, cpu_end, bars_x - 6 * s];
    for bound in &bounds[1..3] {
        if *bound > 0 && (*bound as usize) < width {
            for row in 1..rows {
                buffer[(top + row) * width + *bound as usize - 1] = 0xc8c8c8;
            }
        }
    }
    let state_text = if data.running { "Running" } else { "Paused" };
    draw_run_icon(buffer, width, 6 * s, icon_top, s, data.running);
    draw_text(
        buffer,
        width,
        22 * s,
        glyph_top,
        scale,
        state_text,
        0x202020,
        0,
        bounds[1],
    );
    draw_gear_icon(buffer, width, bounds[1] + 6 * s, icon_top, s);
    draw_text(
        buffer,
        width,
        bounds[1] + 22 * s,
        glyph_top,
        scale,
        &data.cpu_text,
        0x202020,
        bounds[1],
        bounds[2],
    );
    if bounds[3] > bounds[2] + 22 * s {
        draw_mouse_icon(buffer, width, bounds[2] + 6 * s, icon_top, s);
        draw_text(
            buffer,
            width,
            bounds[2] + 22 * s,
            glyph_top,
            scale,
            &data.mouse_text,
            0x202020,
            bounds[2],
            bounds[3],
        );
    }
    // Per-hart bars: clear frame, distinct dark background,
    // blue bars (dim minimum stub when idle).
    let frame_y = top as i64 + 2 * s;
    let frame_h = bar_height as i64 - 4 * s;
    fill_rect(
        buffer,
        width,
        bars_x,
        frame_y,
        bars_w as i64,
        frame_h,
        0x333333,
    );
    fill_rect(buffer, width, bars_x, frame_y, bars_w as i64, s, 0x888888);
    fill_rect(
        buffer,
        width,
        bars_x,
        frame_y + frame_h - s,
        bars_w as i64,
        s,
        0x888888,
    );
    fill_rect(buffer, width, bars_x, frame_y, s, frame_h, 0x888888);
    fill_rect(
        buffer,
        width,
        bars_x + bars_w as i64 - s,
        frame_y,
        s,
        frame_h,
        0x888888,
    );
    let bar_w = i64::from(bar_w);
    let bar_gap = i64::from(bar_gap);
    let inner_h = frame_h - 2 * s;
    for (i, usage) in data.hart_bars.iter().enumerate() {
        let h = (inner_h * i64::from(*usage) / 100).max(s);
        let color = if *usage == 0 { 0x666666 } else { 0x66ccff };
        fill_rect(
            buffer,
            width,
            bars_x + 2 * s + i as i64 * (bar_w + bar_gap),
            frame_y + s + inner_h - h,
            bar_w,
            h,
            color,
        );
    }
}

/// Paint the compact Resources window: CPU, RAM, video and
/// audio summary lines plus per-hart bars with labels in a
/// framed box. Dark theme, bitmap font at integer scale.
fn draw_resources(
    buffer: &mut [u32],
    width: u32,
    height: u32,
    scale: usize,
    lines: &[String],
    hart_bars: &[u8],
) {
    let width = width as usize;
    let height = height as usize;
    if width == 0 || height == 0 {
        return;
    }
    buffer.fill(0x181818);
    let s = scale as i64;
    let text = 0xeeeeee;
    let muted = 0xaaaaaa;
    draw_text(
        buffer,
        width,
        10 * s,
        6 * s,
        scale,
        "Resources",
        text,
        0,
        width as i64,
    );
    let mut y = 32 * s;
    for line in lines {
        draw_text(
            buffer,
            width,
            10 * s,
            y,
            scale,
            line,
            text,
            0,
            width as i64 - 6 * s,
        );
        y += 22 * s;
    }
    y += 4 * s;
    draw_text(
        buffer,
        width,
        10 * s,
        y,
        scale,
        "Hart",
        muted,
        0,
        width as i64,
    );
    y += 22 * s;
    // Framed bars boxes spanning the window width, wrapping
    // into rows of at most RESOURCES_MAX_PER_ROW harts so 64
    // harts stay readable instead of clipping. The window
    // height grows per row (see resources_height).
    let frame_x = 10 * s;
    let frame_w = (width as i64 - 20 * s).max(1);
    let frame_h = 64 * s;
    let rows = resources_rows(hart_bars.len());
    let per_row = hart_bars.len().max(1).div_ceil(rows);
    for row in 0..rows {
        let row_bars = &hart_bars[row * per_row..((row + 1) * per_row).min(hart_bars.len())];
        fill_rect(buffer, width, frame_x, y, frame_w, frame_h, 0x222222);
        fill_rect(buffer, width, frame_x, y, frame_w, s, 0x666666);
        fill_rect(
            buffer,
            width,
            frame_x,
            y + frame_h - s,
            frame_w,
            s,
            0x666666,
        );
        fill_rect(buffer, width, frame_x, y, s, frame_h, 0x666666);
        fill_rect(
            buffer,
            width,
            frame_x + frame_w - s,
            y,
            s,
            frame_h,
            0x666666,
        );
        // Slot width is a plain division with no minimum, so
        // the last bar always ends inside the frame.
        let slot = ((frame_w - 12 * s) / per_row.max(1) as i64).max(1);
        let bar_w = (slot - (3 * s).min(slot / 3)).clamp(1, 18 * s).min(slot);
        let inner_h = frame_h - 12 * s;
        for (j, usage) in row_bars.iter().enumerate() {
            let i = row * per_row + j;
            let h = (inner_h * i64::from(*usage) / 100).max(2 * s);
            let color = if *usage == 0 { 0x666666 } else { 0x66ccff };
            let x = frame_x + 6 * s + j as i64 * slot + (slot - bar_w) / 2;
            fill_rect(buffer, width, x, y + 6 * s + inner_h - h, bar_w, h, color);
            // Hart index label centered under its bar; skip
            // labels that would collide when there are many
            // harts, and clamp the sparse ones inside the
            // window so edge labels do not clip.
            let label = i.to_string();
            let label_w = text_width(&label) * s;
            if slot >= label_w + 2 * s || i % 8 == 0 {
                let label_x = (frame_x + 6 * s + j as i64 * slot + (slot - label_w) / 2)
                    .clamp(0, (width as i64 - label_w).max(0));
                draw_text(
                    buffer,
                    width,
                    label_x,
                    y + frame_h + 2 * s,
                    scale,
                    &label,
                    muted,
                    0,
                    width as i64,
                );
            }
        }
        y += frame_h + 28 * s;
    }
    let _ = height;
}

fn draw_one(
    window: &Window,
    surface: &mut softbuffer::Surface<Arc<Window>, Arc<Window>>,
    frame: Option<&(u64, u32, u32, Vec<u8>)>,
    index: usize,
    status: Option<&StatusData>,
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
        if let Some(parts) = status {
            let bar = status_bar_height(window);
            draw_status_bar(
                &mut b,
                size.width,
                size.height.saturating_sub(bar),
                bar,
                parts,
            );
        }
        return b.present().map_err(|e| e.to_string());
    };
    let display_height = size.height.saturating_sub(if index == 0 {
        status_bar_height(window)
    } else {
        0
    });
    if display_height == 0 {
        return Ok(());
    }
    // Rows below the guest frame are the custom-drawn status
    // bar on display 0.
    if let Some(parts) = status {
        draw_status_bar(
            &mut b,
            size.width,
            display_height,
            size.height - display_height,
            parts,
        );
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

/// WebView for static local pages (licenses, CPU state): incognito,
/// navigation and new windows denied, context menu and
/// drag-and-drop suppressed.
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

/// Height of one hart bar, as a whole percent. Under a speed
/// limit the bar shows how much of the limit the hart is using
/// (its MIPS over the per-hart limit), so a hart spinning at
/// the limit fills the bar even though its execution-time share
/// is small; unlimited, it shows the busy percent (runnable
/// share: executing plus speed-limit wait, excluding WFI).
fn hart_bar_percent(ips: f64, limit_ips: u64, busy_percent: f64) -> u8 {
    let percent = if limit_ips > 0 {
        ips / limit_ips as f64 * 100.0
    } else {
        busy_percent
    };
    percent.clamp(0.0, 100.0).round() as u8
}

/// Build the status bar data from the shared worker snapshot.
/// Called by the event loop and by a publisher thread: on
/// Windows, dragging or resizing a window (or opening a menu)
/// enters a modal loop that blocks the winit event loop, so
/// status publishing must not depend on about_to_wait or the
/// MIPS/bars would freeze for the whole drag even though the
/// machine and render threads keep running.
fn build_status(
    cpu_state: &Mutex<Option<(CpuSnapshot, usize, State, kazupc::MachineMetrics)>>,
    actual_ips: &AtomicU64,
    running_state: &AtomicBool,
    fps: &AtomicU64,
    mouse: &Mouse,
) -> StatusData {
    // MIPS, busy percent and per-hart bars come from the
    // worker's machine metrics snapshot so they describe the
    // same sample interval.
    let (mips, limit_mips, busy, hart_bars) = match &*cpu_state.lock().unwrap() {
        Some((_, _, _, metrics)) => (
            metrics.total_mips(),
            // The speed limit is per hart, so the machine-wide
            // ceiling shown next to total MIPS is the per-hart
            // limit times the hart count (the sum of the
            // per-hart limits). Zero on any hart means unlimited.
            if !metrics.harts.is_empty() && metrics.harts.iter().all(|h| h.limit_ips > 0) {
                Some(metrics.harts.iter().map(|h| h.limit_ips).sum::<u64>() as f64 / 1_000_000.0)
            } else {
                None
            },
            metrics.max_busy_percent,
            metrics
                .harts
                .iter()
                .map(|h| hart_bar_percent(h.ips, h.limit_ips, h.busy_percent))
                .collect(),
        ),
        None => (
            actual_ips.load(Ordering::Relaxed) as f64 / 1_000_000.0,
            None,
            0.0,
            Vec::new(),
        ),
    };
    StatusData {
        running: running_state.load(Ordering::Acquire),
        cpu_text: match limit_mips {
            Some(limit) => format!(
                "{} / {} MIPS  busy {:.1}%  {} fps",
                fmt_mips(mips),
                fmt_mips(limit),
                busy,
                fps.load(Ordering::Relaxed)
            ),
            None => format!(
                "{} MIPS  busy {:.1}%  {} fps",
                fmt_mips(mips),
                busy,
                fps.load(Ordering::Relaxed)
            ),
        },
        mouse_text: if mouse.captured() {
            "Captured".to_string()
        } else if mouse.relative_mode() {
            "Click to capture".to_string()
        } else {
            "Absolute".to_string()
        },
        hart_bars,
    }
}

/// Publish status data for the render thread; wake it on change.
fn publish_status(shared: &Mutex<StatusData>, frames: &SharedFrames, data: StatusData) {
    let mut guard = shared.lock().unwrap();
    if *guard != data {
        *guard = data;
        drop(guard);
        frames.1.notify_all();
    }
}

/// Summary lines for the Resources window.
fn resources_lines(
    data: &StatusData,
    displays: &[kazupc::DisplayInfo],
    ram_mb: u64,
    fps: u64,
) -> Vec<String> {
    let (video_w, video_h) = displays.first().map_or((0, 0), |d| (d.width, d.height));
    vec![
        format!("CPU    {}", data.cpu_text),
        format!("RAM    {} MiB", ram_mb),
        format!("Video  {}x{}  {} fps", video_w, video_h, fps),
        format!(
            "Audio  s{} stereo {} kHz  {} frames",
            kazupc::AUDIO_BITS_PER_SAMPLE,
            kazupc::AUDIO_SAMPLE_RATE / 1000,
            kazupc::AUDIO_BUFFER_FRAMES
        ),
    ]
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
                    "CPU Speed per Hart",
                    "MIPS per hart (0 = Unlimited):",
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
                                        "CPU Speed per Hart",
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
        let status_text = self.status_text.clone();
        let frame_epoch = self.frame_epoch.clone();
        let fps = self.fps.clone();
        let shutdown = self.shutdown.clone();
        std::thread::spawn(move || {
            let mut drawn: Vec<Option<u64>> = vec![None; windows.len()];
            let mut drawn_status: Option<StatusData> = None;
            let mut drawn_size: Vec<Option<(u32, u32)>> = vec![None; windows.len()];
            // Whether the last successful draw happened while the
            // window was visible. Extra display windows are
            // preallocated hidden and shown by the event loop when
            // a display connects; a frame drawn (or attempted)
            // before that can leave the newly shown window white
            // on Windows, and its generation is static (the guest
            // may never present to that display), so becoming
            // visible must force a redraw of the retained frame.
            let mut drawn_visible: Vec<bool> = vec![false; windows.len()];
            // Last resize request per display: (frame dims it was
            // for, requested size, inner size when requested, when
            // requested). The native menu bar can eat part of a
            // requested inner height on Windows, so the settled
            // size is measured and the error fed back into the
            // next request instead of assuming a menu height.
            let mut resize_request: Vec<Option<((u32, u32), (u32, u32), (u32, u32), Instant)>> =
                vec![None; windows.len()];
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
                    drawn_status = None;
                    drawn_size = vec![None; windows.len()];
                    drawn_visible = vec![false; windows.len()];
                    resize_request = vec![None; windows.len()];
                }
                let status = status_text.lock().unwrap().clone();
                let status_changed = drawn_status.as_ref() != Some(&status);
                let guard = lock.lock().unwrap();
                let snapshot: Vec<Option<(u64, u32, u32, Vec<u8>)>> = guard
                    .iter()
                    .enumerate()
                    .map(|(index, f)| {
                        // Redraw the same generation when the window
                        // size changed since it was drawn (mode-set
                        // resize settling, DPI change, config
                        // reload): otherwise a static guest screen
                        // stays scaled to the old window size.
                        let inner = windows[index].inner_size();
                        f.as_ref()
                            .filter(|f| {
                                if windows[index].is_visible() != Some(true) {
                                    return false;
                                }
                                let status = if index == 0 {
                                    status_bar_height(&windows[index])
                                } else {
                                    0
                                };
                                drawn[index] != Some(f.generation)
                                    || drawn_size[index] != Some((inner.width, inner.height))
                                    || (index == 0 && status_changed)
                                    // Inner size still off the exact
                                    // guest-plus-status size: keep
                                    // passing so the resize feedback
                                    // below can correct it even on a
                                    // static frame.
                                    || inner.width != f.width
                                    || inner.height != f.height + status
                                    || !drawn_visible[index]
                            })
                            .map(|f| (f.generation, f.width, f.height, f.pixels.clone()))
                    })
                    .collect();
                drop(guard);
                for (index, frame) in snapshot.iter().enumerate() {
                    if windows[index].is_visible() != Some(true) {
                        // Do not draw into a hidden preallocated
                        // window and then trust that draw once the
                        // event loop shows it: the shown window can
                        // come up white, and a static initial frame
                        // would never be redrawn. The 100ms pass
                        // (or the wake on visibility change) draws
                        // it once it is actually visible.
                        drawn_visible[index] = false;
                        continue;
                    }
                    if frame.is_none() && drawn[index].is_some() && drawn_visible[index] {
                        // Unchanged frame already on screen; drawing
                        // the None case would fill it black.
                        continue;
                    }
                    // A frame in the snapshot is either a new
                    // generation or the drawn generation at a new
                    // window size (the snapshot filter decided);
                    // both must draw. Skipping the latter left a
                    // static screen (firmware after reset, an idle
                    // guest) scaled to the pre-resize window size
                    // forever, because no new frame ever arrives
                    // to replace it.
                    let is_new_generation = frame
                        .as_ref()
                        .is_some_and(|(generation, _, _, _)| drawn[index] != Some(*generation));
                    // Size the frame is about to be drawn at; if
                    // the resize requested below lands during the
                    // draw, the next pass sees a different size
                    // and redraws instead of trusting this one.
                    let inner_before = windows[index].inner_size();
                    // Guest mode set: follow the frame size with
                    // the host window (display 0 keeps room for
                    // the status bar, as at creation).
                    if let Some((_, width, height, _)) = frame {
                        // Desired inner size is exactly the
                        // frame plus the custom status bar. The
                        // native menu bar may eat part of a
                        // requested inner height on Windows, so
                        // request the exact size first, measure
                        // where it settles, and feed the error
                        // back into the next request; no menu
                        // height is assumed anywhere.
                        let status = if index == 0 {
                            status_bar_height(&windows[index])
                        } else {
                            0
                        };
                        let desired = (*width, height + status);
                        let inner = windows[index].inner_size();
                        let inner = (inner.width, inner.height);
                        if inner != desired {
                            let request = match resize_request[index] {
                                Some((dims, arg, inner_at_request, requested_at))
                                    if dims == (*width, *height) =>
                                {
                                    // Already requested for this
                                    // mode: correct once the request
                                    // has settled, either because
                                    // the window moved or because
                                    // enough time passed with no
                                    // movement (the request landed
                                    // exactly where the window
                                    // already was, e.g. the menu
                                    // ate the difference). Cap the
                                    // correction so a window that
                                    // cannot reach the desired size
                                    // is not chased forever.
                                    (inner != inner_at_request
                                        || requested_at.elapsed() >= Duration::from_millis(50))
                                    .then(|| {
                                        (
                                            (i64::from(arg.0)
                                                - (i64::from(inner.0) - i64::from(desired.0)))
                                            .clamp(1, i64::from(desired.0) + 128)
                                                as u32,
                                            (i64::from(arg.1)
                                                - (i64::from(inner.1) - i64::from(desired.1)))
                                            .clamp(1, i64::from(desired.1) + 128)
                                                as u32,
                                        )
                                    })
                                }
                                _ => Some(desired),
                            };
                            if let Some(request) = request {
                                let already = matches!(
                                    resize_request[index],
                                    Some((dims, arg, _, _))
                                        if dims == (*width, *height) && arg == request
                                );
                                if !already {
                                    let _ = windows[index].request_inner_size(
                                        winit::dpi::PhysicalSize::new(request.0, request.1),
                                    );
                                    resize_request[index] =
                                        Some(((*width, *height), request, inner, Instant::now()));
                                }
                            }
                        }
                    }
                    let drawn_ok = draw_one(
                        &windows[index],
                        &mut surfaces[index],
                        frame.as_ref(),
                        index,
                        (index == 0).then_some(&status),
                    )
                    .is_ok();
                    if drawn_ok && index == 0 && is_new_generation {
                        fps_count += 1;
                        if fps_since.elapsed() >= Duration::from_secs(1) {
                            fps.store(fps_count, Ordering::Relaxed);
                            fps_count = 0;
                            fps_since = Instant::now();
                        }
                    }
                    // Only a successful present counts as drawn.
                    // Marking a failed one (a surface that was not
                    // ready yet when several displays connected at
                    // once) left that window white forever, since
                    // a static frame produces no new generation to
                    // retry on; the next pass retries instead.
                    drawn_visible[index] = drawn_ok;
                    if drawn_ok {
                        if let Some(frame) = frame {
                            drawn[index] = Some(frame.0);
                            drawn_size[index] = Some((inner_before.width, inner_before.height));
                        }
                        if index == 0 {
                            drawn_status = Some(status.clone());
                        }
                    }
                }
            }
        });
    }

    fn fail(&mut self, e: String, el: &ActiveEventLoop) {
        self.error = Some(e);
        el.exit();
    }

    /// Publish the status bar data for the render thread to
    /// paint below the guest frame; wake it only on change.
    /// A publisher thread does the same on a timer so the bar
    /// stays live while the Windows modal move/resize/menu
    /// loop blocks this event loop.
    fn update_status(&mut self) {
        let data = build_status(
            &self.cpu_state,
            &self.actual_ips,
            &self.running_state,
            &self.fps,
            &self.mouse,
        );
        publish_status(&self.status_text, &self.frames, data);
    }

    /// Open the compact Resources window, or focus it if it is
    /// already open (single instance; never a second window).
    /// Custom-drawn with winit and softbuffer, separate from
    /// the CPU State WebView. Painting runs on its own thread
    /// so it keeps updating during the Windows modal
    /// move/resize/menu loop, which blocks the event loop.
    fn open_resources(&mut self, el: &ActiveEventLoop) {
        if let Some((window, _)) = &self.resources {
            window.focus_window();
            return;
        }
        self.uncapture();
        let hart_count = self.status_text.lock().unwrap().hart_bars.len();
        let result = (|| -> Result<_, String> {
            let window = Arc::new(
                el.create_window(
                    Window::default_attributes()
                        .with_title("Resources")
                        .with_resizable(false)
                        .with_enabled_buttons(
                            winit::window::WindowButtons::CLOSE
                                | winit::window::WindowButtons::MINIMIZE,
                        )
                        .with_inner_size(winit::dpi::LogicalSize::new(
                            RESOURCES_WIDTH,
                            resources_height(hart_count),
                        )),
                )
                .map_err(|e| e.to_string())?,
            );
            let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
            let surface =
                softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
            Ok((window, surface))
        })();
        match result {
            Ok((window, mut surface)) => {
                let stop = Arc::new(AtomicBool::new(false));
                let painter_stop = stop.clone();
                let painter_window = window.clone();
                let status_text = self.status_text.clone();
                let displays = self.displays_shared.clone();
                let ram_mb = self.ram_mb.clone();
                let fps = self.fps.clone();
                std::thread::spawn(move || {
                    while !painter_stop.load(Ordering::Acquire) {
                        let data = status_text.lock().unwrap().clone();
                        let lines = resources_lines(
                            &data,
                            &displays.lock().unwrap(),
                            ram_mb.load(Ordering::Relaxed),
                            fps.load(Ordering::Relaxed),
                        );
                        // Grow or shrink with the hart count (a
                        // reset can change it while open) so the
                        // wrapped bar rows always fit.
                        let want_height = resources_height(data.hart_bars.len());
                        let logical = painter_window
                            .inner_size()
                            .to_logical::<f64>(painter_window.scale_factor());
                        if (logical.height - f64::from(want_height)).abs() > 1.0 {
                            let _ = painter_window.request_inner_size(
                                winit::dpi::LogicalSize::new(RESOURCES_WIDTH, want_height),
                            );
                        }
                        let size = painter_window.inner_size();
                        if let (Some(x), Some(y)) =
                            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
                        {
                            if surface.resize(x, y).is_ok() {
                                let dpi_scale =
                                    (painter_window.scale_factor().round().max(1.0)) as usize;
                                let scale = resources_scale(
                                    size.width,
                                    size.height,
                                    dpi_scale,
                                    data.hart_bars.len(),
                                );
                                if let Ok(mut buffer) = surface.buffer_mut() {
                                    draw_resources(
                                        &mut buffer,
                                        size.width,
                                        size.height,
                                        scale,
                                        &lines,
                                        &data.hart_bars,
                                    );
                                    let _ = buffer.present();
                                }
                            }
                        }
                        std::thread::sleep(Duration::from_millis(200));
                    }
                });
                self.resources = Some((window, stop));
            }
            Err(e) => tinyfiledialogs::message_box_ok("Resources", &e, MessageBoxIcon::Error),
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
                                height + if index == 0 { STATUS_BAR_HEIGHT } else { 0 },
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
                // The creation size used the unscaled status
                // height; request the exact guest-plus-status
                // inner size now that the window's DPI is known.
                // Attaching the menu below may shrink the client
                // area; the render thread measures the settled
                // size and corrects the request, so no menu
                // height is assumed here either.
                if let Some(display) = self.displays.first() {
                    let _ = w.request_inner_size(winit::dpi::PhysicalSize::new(
                        display.width,
                        display.height + status_bar_height(&w),
                    ));
                }
                let handle = w.window_handle().map_err(|e| e.to_string())?;
                let RawWindowHandle::Win32(h) = handle.as_raw() else {
                    return Err("Win32 window handle required".into());
                };
                let menu = Menu::new();
                let running =
                    CheckMenuItem::with_id("machine.running", "Running", true, true, None);
                let reset = MenuItem::with_id("machine.reset", "Reset...", true, None);
                let exit = MenuItem::with_id("machine.exit", "Exit...", true, None);
                let speed = MenuItem::with_id("machine.speed", "CPU Speed per Hart...", true, None);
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
        if self.resources.as_ref().is_some_and(|(w, _)| w.id() == id) {
            if matches!(event, WindowEvent::CloseRequested) {
                if let Some((_, stop)) = self.resources.take() {
                    stop.store(true, Ordering::Release);
                }
            } else if matches!(event, WindowEvent::Resized(_)) {
                // Fixed-size window: the maximize button is
                // disabled, but undo a maximize arriving through
                // a keyboard shortcut or title-bar double click.
                if let Some((window, _)) = &self.resources {
                    if window.is_maximized() {
                        window.set_maximized(false);
                    }
                }
            }
            // Resize/redraw/scale changes are picked up by the
            // painter thread on its next pass.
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
                // The render thread notices the new inner size
                // and redraws the frame and status bar at it.
            }
            WindowEvent::CloseRequested => self.menu_event("machine.exit", el),
            WindowEvent::RedrawRequested => {
                // The render thread owns drawing.
                let _ = index;
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let (Some(w), Some(display)) = (&self.windows[index], self.displays.get(index)) {
                    let bar = if index == 0 { status_bar_height(w) } else { 0 };
                    let s = w.inner_size();
                    // Scale by the current guest mode (the latest
                    // scanned-out frame), not the configured
                    // display size: self.displays only follows
                    // config reloads, so using it after a guest
                    // resolution change scaled the pointer by
                    // configured/guest and it drifted from the
                    // host cursor. Before the first frame the
                    // configured size is the mode.
                    let (guest_width, guest_height) = self
                        .frames
                        .0
                        .lock()
                        .unwrap()
                        .get(index)
                        .and_then(|f| f.as_ref())
                        .map_or((display.width, display.height), |f| (f.width, f.height));
                    self.over_status_bar =
                        index == 0 && position.y >= f64::from(s.height.saturating_sub(bar));
                    self.over_hart_bars = false;
                    if self.over_status_bar {
                        let scale = (bar / STATUS_BAR_HEIGHT).max(1);
                        let hart_count = self.status_text.lock().unwrap().hart_bars.len();
                        let (bars_x, bars_w, _, _) = hart_bars_frame(s.width, scale, hart_count);
                        self.over_hart_bars = position.x >= f64::from(bars_x)
                            && position.x < f64::from(bars_x + bars_w);
                    }
                    if let Some((x, y)) = map_cursor(
                        position.x,
                        position.y,
                        s.width,
                        s.height,
                        bar,
                        guest_width,
                        guest_height,
                    ) {
                        self.mouse.position(x, y, index as i32);
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if state == ElementState::Pressed
                    && button == MouseButton::Left
                    && self.over_hart_bars
                    && !self.grabbed
                {
                    self.open_resources(el);
                    return;
                }
                if state == ElementState::Pressed && self.over_status_bar && !self.grabbed {
                    return;
                }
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
                        let status = if index == 0 {
                            status_bar_height(window)
                        } else {
                            0
                        };
                        let inner = window.inner_size();
                        if inner.width != display.width || inner.height != display.height + status {
                            // Exact guest-plus-status size; the
                            // render thread feeds back any menu
                            // shrinkage it measures.
                            let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(
                                display.width,
                                display.height + status,
                            ));
                        }
                    }
                }
            }
            // Wake the render thread so a newly shown display
            // window is painted now, not on its next 100ms pass.
            self.frames.1.notify_all();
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
                if let Some((snapshot, steps, state, metrics)) = &*self.cpu_state.lock().unwrap() {
                    let mut text = String::new();
                    if let Some((_, report)) = &*self.crash_report.lock().unwrap() {
                        text += report;
                        text += "\n";
                    }
                    text += &format_cpu_state(snapshot, *steps, *state, metrics);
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
        // --displays pins the count: live [[display]] edits then
        // only change the modes of the first `count` entries.
        config.set_display_count(count);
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
    ram_mb: Arc<AtomicU64>,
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
    // Device BARs (VRAM, present, GPU, ...) are auto-assigned
    // by the host allocator; firmware and guests discover them
    // through the bus device list.
    let mut display_ids = Vec::new();
    for entry in &config.displays {
        let display = cpu.add_display(DisplayConfig {
            width: entry.width,
            height: entry.height,
            refresh_rate: entry.refresh,
        })?;
        cpu.enable_present(display)?;
        cpu.enable_gpu(display)?;
        display_ids.push(display);
    }
    cpu.add_mouse_with(shared.mouse.clone())?;
    cpu.add_keyboard_with(shared.keyboard.clone())?;
    cpu.add_timer()?;
    cpu.add_interrupt_controller()?;
    cpu.add_system_controller()?;
    cpu.add_rtc()?;
    cpu.add_audio()?;
    let controller = cpu.enable_storage()?;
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
    shared.ram_mb.store(config.ram_mb, Ordering::Relaxed);
    shared
        .metrics
        .ram
        .store(config.ram_mb * 1024 * 1024, Ordering::Relaxed);
    cpu.add_device("metrics", 16, shared.metrics.clone())?;
    cpu.add_device("nvram", kazupc::NVRAM_SIZE as u64, shared.nvram.clone())?;
    cpu.install_firmware(
        0x1_0000_0000,
        include_bytes!(concat!(env!("OUT_DIR"), "/kccioi.rom")),
    )?;
    let frames = shared.frames.clone();
    let frame_proxy = shared.frame_proxy.clone();
    let displays = shared.displays.clone();
    cpu.on_frame(move |f| {
        let _ = frame_proxy.send_event(());
        // Keep the published display list at the current guest
        // mode so the UI follows resolution changes (and the
        // return to the configured mode on reset) instead of
        // only config reloads.
        if let Ok(mut infos) = displays.lock() {
            if let Some(info) = infos.get_mut(f.display_id as usize) {
                info.width = f.width;
                info.height = f.height;
            }
        }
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
    // Display differences normally never reach a reset: the
    // config watcher applies them live. If one does (the file
    // changed in the same instant), rebuilding is the fallback.
    a.cores != b.cores || a.ram_mb != b.ram_mb || a.displays != b.displays
}

/// Apply a `[[display]]` list change to the running machine
/// without a reset: entries are positional, so common entries
/// get their new mode/refresh, extra entries connect (new
/// present/GPU devices on the bus), and missing entries
/// disconnect. The machine is paused for the duration so no
/// hart executes against changing mappings, then resumed if it
/// was running. Display IDs stay positional (0..n-1): adds take
/// the lowest free ID and removals take the highest.
fn apply_display_diff(
    cpu: &mut KazuPC,
    current: &[host_config::DisplaySettings],
    next: &[host_config::DisplaySettings],
) -> Result<Vec<kazupc::DisplayInfo>, String> {
    let was_running = cpu.state() == State::Running;
    if was_running {
        cpu.pause();
    }
    let result = (|| {
        for (index, entry) in next.iter().enumerate() {
            let config = DisplayConfig {
                width: entry.width,
                height: entry.height,
                refresh_rate: entry.refresh,
            };
            if index < current.len() {
                if current[index] != *entry {
                    cpu.set_display_config(index as u32, config)?;
                }
            } else {
                let id = cpu.add_display(config)?;
                cpu.enable_present(id)?;
                cpu.enable_gpu(id)?;
            }
        }
        for index in (next.len()..current.len()).rev() {
            cpu.remove_display(index as u32)?;
        }
        Ok(cpu.list_displays())
    })();
    if was_running {
        cpu.resume();
    }
    result
}

/// Publish a live display change: the UI follows the shared list
/// (window visibility and size), frame slots of disconnected
/// displays are dropped, and the epoch bump makes the render
/// thread redraw retained frames at the new window sizes.
fn publish_live_displays(shared: &SharedDevices, infos: Vec<kazupc::DisplayInfo>) {
    let count = infos.len();
    *shared.displays.lock().unwrap() = infos;
    {
        let mut slots = shared.frames.0.lock().unwrap();
        for slot in slots.iter_mut().skip(count) {
            *slot = None;
        }
    }
    shared.frame_epoch.fetch_add(1, Ordering::AcqRel);
    shared.frames.1.notify_all();
    let _ = shared.frame_proxy.send_event(());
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
    let initial_file_speed = file_config.speed;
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
        ram_mb: Arc::new(AtomicU64::new(config.ram_mb)),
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
    let app_ram_mb = shared.ram_mb.clone();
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
        // Config file watcher: [[display]] edits and [machine]
        // speed edits apply live (connect/disconnect/mode/
        // refresh and the per-hart limit, no reset). Other
        // sections keep their reset-reload semantics. Polling
        // the content avoids a filesystem-watch dependency;
        // a change must settle for one interval before it is
        // applied, so a half-written file is never parsed as
        // the new configuration (and a parse error is reported
        // once per distinct content, not per poll).
        let mut watch_seen: Option<String> = std::fs::read_to_string(host_config::CONFIG_FILE).ok();
        // Last [machine] speed seen in the file, so an unrelated
        // edit does not revert a menu-set speed (with a CLI
        // override the menu value is session-only until reset,
        // and only an actual file speed edit re-applies the
        // override live).
        let mut watch_file_speed = initial_file_speed;
        let mut watch_pending: Option<(String, Instant)> = None;
        let mut watch_check = Instant::now();
        let mut sample = Instant::now();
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
                cpu.tick(10000);
                let _ = cpu.take_exec_time();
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
            if watch_check.elapsed() >= Duration::from_millis(250) {
                watch_check = Instant::now();
                match std::fs::read_to_string(host_config::CONFIG_FILE) {
                    Ok(content) if watch_seen.as_deref() == Some(&content) => {
                        watch_pending = None;
                    }
                    Ok(content) => {
                        let settled = watch_pending.as_ref().is_some_and(|(pending, since)| {
                            *pending == content && since.elapsed() >= Duration::from_millis(250)
                        });
                        if settled {
                            watch_seen = Some(content.clone());
                            watch_pending = None;
                            match host_config::parse(&content) {
                                Ok(file) => {
                                    let file_speed = file.speed;
                                    let next = effective_config(file, &cli);
                                    if file_speed != watch_file_speed {
                                        watch_file_speed = file_speed;
                                        // effective_config already
                                        // applied any --speed/--max
                                        // override, so a file edit
                                        // never beats the CLI.
                                        if next.speed != current.speed {
                                            cpu.set_speed(next.speed);
                                            current.speed = next.speed;
                                            shared.speed.store(next.speed, Ordering::Release);
                                        }
                                    }
                                    if next.displays != current.displays {
                                        match apply_display_diff(
                                            &mut cpu,
                                            &current.displays,
                                            &next.displays,
                                        ) {
                                            Ok(infos) => {
                                                current.displays = next.displays;
                                                publish_live_displays(&shared, infos);
                                            }
                                            Err(e) => {
                                                *shared.errors.lock().unwrap() = Some(format!(
                                                    "Display config apply failed, keeping current displays: {e}"
                                                ));
                                            }
                                        }
                                    }
                                }
                                Err(e) => {
                                    *shared.errors.lock().unwrap() = Some(format!(
                                        "Config reload failed, keeping current config: {e}"
                                    ));
                                }
                            }
                        } else if watch_pending
                            .as_ref()
                            .is_none_or(|(pending, _)| *pending != content)
                        {
                            watch_pending = Some((content, Instant::now()));
                        }
                    }
                    // Deleted file: keep the running config; a
                    // reset reload reports the missing file.
                    Err(_) => watch_pending = None,
                }
            }
            if sample.elapsed() >= Duration::from_millis(500) {
                let metrics = cpu.machine_metrics();
                shared.metrics.busy.store(
                    (metrics.max_busy_percent * 100.0).min(10000.0) as u64,
                    Ordering::Relaxed,
                );
                let steps = cpu.total_steps();
                worker_ips.store(metrics.total_ips as u64, Ordering::Relaxed);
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
                *worker_cpu_state.lock().unwrap() =
                    Some((cpu.cpu_snapshot(), steps, cpu.state(), metrics));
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
    // Status publisher thread: keeps the status bar (and the
    // Resources window, which reads the same data) live while
    // the Windows modal move/resize/menu loop blocks the winit
    // event loop. The machine worker and render thread already
    // run independently of the event loop for the same reason.
    let status_text = Arc::new(Mutex::new(StatusData::default()));
    let app_fps = Arc::new(AtomicU64::new(0));
    {
        let status_text = status_text.clone();
        let frames = frames.clone();
        let cpu_state = cpu_state.clone();
        let actual_ips = actual_ips.clone();
        let running_state = running_state.clone();
        let fps = app_fps.clone();
        let mouse = mouse.clone();
        let shutdown = shutdown.clone();
        std::thread::spawn(move || {
            while !shutdown.load(Ordering::Acquire) {
                let data = build_status(&cpu_state, &actual_ips, &running_state, &fps, &mouse);
                publish_status(&status_text, &frames, data);
                std::thread::sleep(Duration::from_millis(200));
            }
        });
    }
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
        status_text,
        resources: None,
        ram_mb: app_ram_mb,
        actual_ips,
        running_item: None,
        running_state,
        commands: command_tx,
        disks: HostDiskUi::new(disks),
        worker_error,
        windows: vec![None; MAX_DISPLAYS],
        fps: app_fps,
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
        over_status_bar: false,
        over_hart_bars: false,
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
