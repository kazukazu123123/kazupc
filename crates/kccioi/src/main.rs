#![no_std]
#![no_main]
mod benchmark;
mod disk_boot;
use kccioi_ui::Ui;
// The stack sits at the top of installed RAM so small-memory
// machines boot: the entry code scans the bus for Metrics,
// whose offset 8 reports RAM bytes as a u64. A missing device
// or zero reading falls back to the historical 128 MiB top.
core::arch::global_asm!(
    ".section .text.start",
    " .global _start",
    "_start:",
    // Scan the bus records for Metrics (class 7); its BAR is
    // auto-assigned, only the bus window itself is fixed.
    "li t0, 0x300009000",
    "lw t1, 8(t0)",
    "addi t2, t0, 32",
    "li sp, 0x08000000",
    "1:",
    "beqz t1, 3f",
    "lw t3, 4(t2)",
    "li t4, 7",
    "beq t3, t4, 2f",
    "addi t2, t2, 144",
    "addi t1, t1, -1",
    "j 1b",
    "2:",
    "lw t3, 16(t2)",
    "lw t4, 20(t2)",
    "slli t3, t3, 32",
    "srli t3, t3, 32",
    "slli t4, t4, 32",
    "or t3, t3, t4",
    "ld t5, 8(t3)",
    "beqz t5, 3f",
    "mv sp, t5",
    "3:",
    "andi sp, sp, -16",
    // boot() returns the entry address packed with the boot slot
    // in the top byte; the guest receives the slot in a0.
    "call boot",
    "mv t0, a0",
    "srli a0, t0, 56",
    "slli t1, t0, 8",
    "srli t1, t1, 8",
    "jr t1"
);

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        kazupc_hal::idle()
    }
}

type BootOrder = [u32; 8];

const DEFAULT_BOOT_ORDER: BootOrder = [0, 1, 2, 3, 4, 5, 6, 7];

/// Height of one device-list row block: name and address on
/// the first line, description below.
const DEVICE_ROW_H_PX: u64 = 38;

/// System-page content height with the device list closed,
/// measured from the content viewport top (288 - 42).
const SYSTEM_CONTENT_BASE_H_PX: u64 = 246;

#[derive(Clone, Copy)]
struct Settings {
    delay: u32,
    logo: bool,
    order: BootOrder,
}

/// NVRAM word 0 keeps its original format (magic, delay, logo).
/// Word 1 stores the boot order: eight 3-bit slot numbers in
/// priority order in bits 0-23, with 0x4B in bits 24-31. A missing
/// magic byte or a non-permutation falls back to slot order, so
/// NVRAM written before boot order existed still loads.
fn load_boot_order() -> BootOrder {
    let Some(a) = kazupc_hal::find(8) else {
        return DEFAULT_BOOT_ORDER;
    };
    let word = kazupc_hal::read(a + 4);
    if word >> 24 != 0x4b {
        return DEFAULT_BOOT_ORDER;
    }
    let mut order = [0; 8];
    let mut seen = 0u32;
    for (i, slot) in order.iter_mut().enumerate() {
        *slot = (word >> (i * 3)) & 7;
        seen |= 1 << *slot;
    }
    if seen == 0xff {
        order
    } else {
        DEFAULT_BOOT_ORDER
    }
}

fn load_settings() -> (Settings, bool) {
    let cfg = kazupc_hal::find(8).map_or(0, kazupc_hal::read);
    let valid = cfg & 0xfffffff0 == 0x4b430100 && (2..=5).contains(&(cfg & 7));
    let settings = Settings {
        delay: if valid { cfg & 7 } else { 2 },
        logo: !valid || cfg & 8 != 0,
        order: load_boot_order(),
    };
    (settings, valid || cfg == 0)
}

fn save(d: u32, l: bool, order: BootOrder) {
    if let Some(a) = kazupc_hal::find(8) {
        kazupc_hal::write(a, 0x4b430100 | d | ((l as u32) << 3));
        let mut word = 0x4b00_0000u32;
        for (i, slot) in order.iter().enumerate() {
            word |= (slot & 7) << (i * 3);
        }
        kazupc_hal::write(a + 4, word);
    }
}

fn slot_label(slot: u32) -> &'static str {
    match slot {
        0 => "Disk 0",
        1 => "Disk 1",
        2 => "Disk 2",
        3 => "Disk 3",
        4 => "Disk 4",
        5 => "Disk 5",
        6 => "Disk 6",
        _ => "Disk 7",
    }
}

/// Slots with a disk present (nonzero capacity). Boot Menu and
/// the Setup boot order list only these; unconnected slots are
/// hidden rather than shown as empty rows.
fn present_mask() -> u32 {
    let mut mask = 0;
    for slot in 0..8u32 {
        if kazupc_hal::storage_capacity(slot) > 0 {
            mask |= 1 << slot;
        }
    }
    mask
}

/// Connected slots in saved boot order, plus their count. The
/// returned array is only meaningful up to the count.
fn visible_order(order: BootOrder, present: u32) -> (BootOrder, usize) {
    let mut visible = [0; 8];
    let mut n = 0;
    for slot in order {
        if present & (1 << slot) != 0 {
            visible[n] = slot;
            n += 1;
        }
    }
    (visible, n)
}

/// Fold a reordered visible list back into the full NVRAM order:
/// connected slots first in their new order, then hidden slots in
/// their previous relative order at the end. NVRAM always stores
/// all eight slots, so a disk connected later keeps a defined
/// position (after every currently connected disk) until the user
/// reorders again with it present.
fn rebuild_order(visible: BootOrder, n: usize, old: BootOrder, present: u32) -> BootOrder {
    let mut order = [0; 8];
    order[..n].copy_from_slice(&visible[..n]);
    let mut i = n;
    for slot in old {
        if present & (1 << slot) == 0 {
            order[i] = slot;
            i += 1;
        }
    }
    order
}

fn device_class_name(class: u32) -> &'static str {
    match class {
        1 => "Mouse",
        2 => "Keyboard",
        3 => "Timer",
        4 => "Interrupt",
        5 => "Present",
        6 => "GPU",
        7 => "Metrics",
        8 => "NVRAM",
        9 => "System",
        10 => "SMP",
        11 => "Storage",
        12 => "RTC",
        13 => "Custom",
        14 => "Audio",
        0 => "Other",
        _ => "Unknown",
    }
}

fn hex_text<'a>(value: u64, buffer: &'a mut [u8; 18]) -> &'a str {
    buffer[0] = b'0';
    buffer[1] = b'x';
    let mut end = 2;
    let mut shift = 60;
    loop {
        let digit = ((value >> shift) & 0xf) as u8;
        if digit != 0 || end > 2 || shift == 0 {
            buffer[end] = if digit < 10 {
                b'0' + digit
            } else {
                b'a' + digit - 10
            };
            end += 1;
        }
        if shift == 0 {
            break;
        }
        shift -= 4;
    }
    core::str::from_utf8(&buffer[..end]).unwrap_or("")
}

/// Setup state that survives a live display-mode change: the
/// layout is rebuilt from scratch at the new size (see
/// `setup_once`), but unsaved edits, page, focus and scroll
/// carry over. Transient state (open combo/dialog, an in-flight
/// drag) does not.
struct SetupState {
    current: Settings,
    original: Settings,
    page: usize,
    focus: usize,
    scroll: [u64; 2],
    devices_open: bool,
    boot_sel: usize,
}

/// Setup utility. Every exit reboots, except choosing a disk in
/// the boot menu, which returns its entry for immediate handoff.
/// Esc in that menu returns here with page and settings intact.
/// A live [[display]] mode change restarts the layout at the
/// new size with the state above preserved, instead of drawing
/// the old layout into the cleared, resized scanout.
fn setup(ui: &Ui, settings: Settings) -> (usize, u32) {
    let mut state = SetupState {
        current: settings,
        original: settings,
        page: 0,
        focus: 0,
        scroll: [0; 2],
        devices_open: false,
        boot_sel: 0,
    };
    loop {
        if let Some(entry) = setup_once(ui, &mut state) {
            return entry;
        }
    }
}

/// One Setup layout lifetime. Returns the boot entry, or None
/// when the display mode changed and the caller must rebuild
/// the layout at the new size.
fn setup_once(ui: &Ui, state: &mut SetupState) -> Option<(usize, u32)> {
    ui.refresh_display();
    let (mut d, mut l, mut order) = (state.current.delay, state.current.logo, state.current.order);
    use kccioi_ui::{
        Focus, Input, Rect,
        widgets::{Button, CheckBox, ComboBox, ConfirmDialog, DialogResult, ScrollBar, Sidebar},
    };
    kazupc_hal::deadline(u64::MAX);
    let mut input = Input::new();
    let mut cursor = kccioi_ui::Cursor::new();
    let w = ui.width();
    let hh = ui.height();
    let nav = w * 26 / 100;

    let left = nav + 24;
    let right = w - 20;
    let vx = left + (right - left) * 55 / 100;
    let by = hh - 70;
    let bw = ((right - left - 12) / 2).min(180);
    // The right-hand content area scrolls as a whole when it
    // outgrows the screen; the header, sidebar, button row and
    // footer stay fixed. Content coordinates are the unscrolled
    // layout coordinates used below, and each page keeps its own
    // scroll offset in pixels.
    let content_top = 42;
    let content_bottom = (by - 8).max(content_top + 1);
    let content_viewport = Rect::new(nav, content_top, w - nav, content_bottom - content_top);
    let mut scroll = state.scroll;
    // Keep the track inside the content viewport with a small
    // inset, so the thumb at either end does not visually merge
    // into the fixed header above or the button row below. The
    // widget maps total/visible/offset onto this shorter track.
    let scrollbar_inset = 6.min(((content_bottom - content_top) / 2).max(0));
    let scrollbar_bounds = Rect::new(
        w - 16,
        content_top + scrollbar_inset,
        12,
        (content_bottom - content_top - scrollbar_inset * 2).max(1),
    );
    let mut scrollbar = ScrollBar {
        bounds: scrollbar_bounds,
        total: 0,
        visible: (content_bottom - content_top).max(1) as usize,
        offset: 0,
        drag: None,
    };
    let mut page = state.page;
    // Focus: 0 sidebar, 1/2 settings, 3 save, 4 discard,
    // 5 boot menu, 6 boot order, 7 detected devices, 8 test bench.
    const BENCH_FOCUS: usize = 8;
    const BENCH_HOVER: usize = 19;
    let mut focus = Focus::new(state.focus);
    let sidebar = Sidebar {
        bounds: Rect::new(0, 42, nav, hh - 70),
        labels: &["Main", "System"],
    };
    let mut combo = ComboBox {
        bounds: Rect::new(vx, 106, right - vx, 28),
        options: &["2 sec", "3 sec", "4 sec", "5 sec"],
        selected: (d - 2) as usize,
        open: false,
        highlight: 0,
        viewport: Rect::new(0, 42, w, hh - 70),
    };
    let mut check = CheckBox {
        bounds: Rect::new(vx, 148, right - vx, 28),
        checked: l,
    };
    // Only connected disks are listed; boot_sel and drag rows
    // index this visible list, not the full NVRAM order.
    let present = present_mask();
    let boot_n = present.count_ones() as usize;
    let boot_list = Rect::new(left, 214, right - left, boot_n.max(1) as i32 * 23);
    let boot_row = |i: usize| Rect::new(boot_list.x, boot_list.y + i as i32 * 23, boot_list.w, 23);
    let mut boot_sel = state.boot_sel.min(boot_n.saturating_sub(1));
    // Boot order drag: (from row, insertion row, grab offset
    // within the row, current pointer y). The list previews the
    // insertion while dragging; the order itself only changes
    // on release.
    let mut boot_drag: Option<(usize, usize, i32, i32)> = None;
    // Animated boot row positions, indexed by slot, in 1/256
    // pixels. Rows ease exponentially toward their preview row
    // while dragging (others shift aside) and settle into place
    // on drop or cancel; the dragged row itself follows the
    // pointer until released. row_x is the dragged row's
    // rightward offset, easing in on press and back out on
    // drop or cancel.
    let mut row_y = [0i32; 8];
    let mut row_x = [0i32; 8];
    for (i, slot) in visible_order(order, present)
        .0
        .iter()
        .take(boot_n)
        .enumerate()
    {
        row_y[*slot as usize] = boot_row(i).y << 8;
    }
    let mut row_time = kazupc_hal::timer();
    let mut rows_moving = false;
    // Detected devices accordion on the System page. The list
    // height eases exponentially (1/256 pixels, same 35 ms time
    // constant as the boot rows) and the Mounted disks row below
    // shifts with it in content coordinates. The list is always
    // two columns of 20 px rows added downward, and the page
    // scrolls to reach them when they outgrow the screen.
    let device_count = kazupc_hal::device_count();
    let device_row = Rect::new(left, 208, right - left, 32);
    let device_list_top = 242;
    let mut devices_open = state.devices_open;
    // Animated accordion height in 1/256 pixels.
    // Restored open (after a mode change) starts expanded
    // instead of replaying the accordion animation.
    let mut devices_h = if devices_open {
        (device_count.max(1) as i64).saturating_mul(DEVICE_ROW_H_PX as i64 * 256)
    } else {
        0
    };
    let mut devices_moving = false;
    let buttons = [
        Button {
            bounds: Rect::new(left, by, bw, 30),
            label: "Save and exit",
        },
        Button {
            bounds: Rect::new(left + bw + 12, by, bw, 30),
            label: "Discard",
        },
    ];
    // Keep the benchmark clear of the page rows on short displays.
    let boot_menu_button = Button {
        bounds: Rect::new(8, hh - 28 - 38, nav - 16, 30),
        label: "Boot Menu",
    };
    let has_bench = w >= benchmark::MIN_WIDTH && hh >= benchmark::MIN_HEIGHT;
    let bench_sidebar_y = boot_menu_button.bounds.y - 36;
    let system_row = sidebar.row(1);
    let bench_in_sidebar =
        has_bench && nav - 16 >= 112 && bench_sidebar_y - 8 >= system_row.y + system_row.h;
    let test_bench_button = Button {
        bounds: if bench_in_sidebar {
            Rect::new(8, bench_sidebar_y, nav - 16, 30)
        } else {
            Rect::new(w - 120, 6, 112, 30)
        },
        label: "Test bench",
    };
    let bench_in_header = has_bench && !bench_in_sidebar;
    let advance_focus = |focus: &mut Focus, page, reverse| {
        let page_controls: &[usize] = match (page, boot_n) {
            (0, 0) => &[0, 1, 2],
            (0, _) => &[0, 1, 2, 6],
            _ => &[0, 7],
        };
        let actions: &[usize] = if has_bench {
            &[3, 4, BENCH_FOCUS, 5]
        } else {
            &[3, 4, 5]
        };
        let mut order = [0; 8];
        let count = page_controls.len() + actions.len();
        order[..page_controls.len()].copy_from_slice(page_controls);
        order[page_controls.len()..count].copy_from_slice(actions);
        focus.advance(&order[..count], reverse);
    };
    // Pointer hit testing: Setup actions and the button
    // row are fixed in screen coordinates; content controls are
    // in content coordinates, so the pointer is translated by
    // the page scroll offset and must be inside the viewport.
    let hit =
        |x, y, page, combo: &ComboBox, check: &CheckBox, progress, scroll: u64, max_scroll: u64| {
            if has_bench && test_bench_button.bounds.contains(x, y) {
                return Some(BENCH_HOVER);
            }
            if boot_menu_button.bounds.contains(x, y) {
                return Some(8);
            }
            if let Some(i) = sidebar.hit(x, y) {
                return Some(i);
            }
            if let Some(i) = buttons.iter().position(|b| b.bounds.contains(x, y)) {
                return Some(i + 4);
            }
            if !content_viewport.contains(x, y) {
                return None;
            }
            if max_scroll > 0 && scrollbar_bounds.contains(x, y) {
                return Some(18);
            }
            // Content y of the pointer.
            let cy = scroll
                .checked_add(y.max(0) as u64)
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(i32::MAX);
            if combo.open {
                return if combo.visible_bounds(progress).contains(x, cy) {
                    combo.hit(x, cy).map(|i| i + 20)
                } else {
                    None
                };
            }
            if page == 1 && device_row.contains(x, cy) {
                return Some(9);
            }
            if page == 0 && combo.bounds.contains(x, cy) {
                return Some(2);
            }
            if page == 0 && check.bounds.contains(x, cy) {
                return Some(3);
            }
            if page == 0 {
                if let Some(i) = (0..boot_n).find(|&i| boot_row(i).contains(x, cy)) {
                    return Some(i + 10);
                }
            }
            None
        };
    let intersect = |a: Rect, b: Rect| {
        let x = a.x.max(b.x);
        let y = a.y.max(b.y);
        Rect::new(
            x,
            y,
            (a.x + a.w).min(b.x + b.w) - x,
            (a.y + a.h).min(b.y + b.h) - y,
        )
    };
    let mut hover = hit(input.x, input.y, page, &combo, &check, 0, scroll[page], 0);
    let original = (
        state.original.delay,
        state.original.logo,
        state.original.order,
    );
    let mut dialog: Option<ConfirmDialog> = None;
    let mut backdrop_ready = false;
    let mut dirty = true;
    let mut animation = kccioi_ui::Animation::new();
    let mut progress = 0;
    let mut damage = None;
    let mut old_cursor = Rect::new(0, 0, 0, 0);
    loop {
        // Mode changed while a submenu/benchmark owned the
        // screen (or between frames): this layout is stale.
        if ui.refresh_display() {
            state.current = Settings {
                delay: d,
                logo: l,
                order,
            };
            state.page = page;
            state.focus = focus.current();
            state.scroll = scroll;
            state.devices_open = devices_open;
            state.boot_sel = boot_sel;
            cursor.hide(ui);
            return None;
        }
        // Ease boot rows toward their preview positions. The
        // decay factor dt / (dt + tau) is the exponential
        // approach with a 140 ms time constant, frame-rate
        // independent; rows snap the last half pixel.
        let frame_now = kazupc_hal::timer();
        let dt = frame_now.saturating_sub(row_time).min(50_000);
        row_time = frame_now;
        if page == 0 && dialog.is_none() {
            let (visible, _) = visible_order(order, present);
            let mut preview = visible;
            if let Some((from, insert, _, _)) = boot_drag {
                let slot = preview[from];
                if from < insert {
                    preview.copy_within(from + 1..=insert, from);
                } else if insert < from {
                    preview.copy_within(insert..from, insert + 1);
                }
                preview[insert] = slot;
            }
            rows_moving = false;
            for (i, slot) in preview.iter().take(boot_n).enumerate() {
                let dragged = boot_drag.is_some_and(|(from, _, _, _)| visible[from] == *slot);
                // The dragged row slides right on press and back
                // left on drop or cancel, same easing as row_y.
                let x_target = if dragged { 8 << 8 } else { 0 };
                let x_diff = x_target - row_x[*slot as usize];
                if x_diff.abs() <= 128 {
                    row_x[*slot as usize] = x_target;
                } else {
                    let step = (i64::from(x_diff) * dt as i64 / (dt as i64 + 35_000)) as i32;
                    row_x[*slot as usize] += if step == 0 { x_diff.signum() } else { step };
                    rows_moving = true;
                }
                if dragged {
                    continue;
                }
                let target = boot_row(i).y << 8;
                let diff = target - row_y[*slot as usize];
                if diff.abs() <= 128 {
                    row_y[*slot as usize] = target;
                } else {
                    let step = (i64::from(diff) * dt as i64 / (dt as i64 + 35_000)) as i32;
                    row_y[*slot as usize] += if step == 0 { diff.signum() } else { step };
                    rows_moving = true;
                }
            }
        } else {
            rows_moving = false;
        }
        // One device per row block; rows grow downward in
        // content coordinates, pushing the Mounted disks row
        // down; the page scroll reaches it.
        let device_rows = device_count.max(1);
        // Full height of the open list, before animation. The
        // layout below reserves this much room even while the
        // accordion is still expanding toward it, so the
        // Mounted disks row never sits inside the list area
        // with a half-revealed row clipped against it.
        let device_full_h_px = if devices_open {
            (device_rows as u64).saturating_mul(DEVICE_ROW_H_PX)
        } else {
            0
        };
        if page == 1 && dialog.is_none() {
            let target = device_full_h_px.saturating_mul(256).min(i64::MAX as u64) as i64;
            let diff = target - devices_h;
            if diff.abs() <= 128 {
                devices_h = target;
                devices_moving = false;
            } else {
                let step = diff.saturating_mul(dt as i64) / (dt as i64 + 35_000);
                devices_h += if step == 0 { diff.signum() } else { step };
                devices_moving = true;
            }
        } else {
            devices_moving = false;
        }
        let devices_h_px = (devices_h >> 8).max(0) as u64;
        // Room reserved for the list in the page layout: the
        // full open height while expanding or growing, and the
        // still-shrinking animated height while closing (when
        // the full height is already zero). Rows themselves
        // are drawn only inside the animated accordion area.
        let device_layout_h_px = devices_h_px.max(device_full_h_px);
        // Content height of each page in pixels, measured from
        // the viewport top. The System page grows with the
        // reserved accordion height.
        let content_h = [
            (boot_list.y + boot_list.h + 16 - content_top).max(0) as u64,
            SYSTEM_CONTENT_BASE_H_PX.saturating_add(device_layout_h_px),
        ];
        let viewport_h = (content_bottom - content_top).max(1) as u64;
        let max_scroll = [
            content_h[0].saturating_sub(viewport_h),
            content_h[1].saturating_sub(viewport_h),
        ];
        for p in 0..2 {
            scroll[p] = scroll[p].min(max_scroll[p]);
        }
        scrollbar.total = content_h[page].min(usize::MAX as u64) as usize;
        scrollbar.visible = viewport_h.min(usize::MAX as u64) as usize;
        scrollbar.offset = scroll[page].min(usize::MAX as u64) as usize;
        ui.set_clip(damage);
        ui.set_offset_y(0);
        if dirty && !backdrop_ready {
            ui.rect(0, 0, w, hh, 0xffeeeeea);
            ui.rect(0, 0, w, 42, 0xff333333);
            if bench_in_header {
                ui.text_fit(
                    20,
                    13,
                    "KCCIOI Setup Utility",
                    0xffffffff,
                    test_bench_button.bounds.x - 32,
                );
            } else {
                ui.text(20, 13, "KCCIOI Setup Utility", 0xffffffff);
            }
            sidebar.draw(ui, page, focus.current() == 0, hover.filter(|i| *i < 2));
            let first_action_y = if bench_in_sidebar {
                bench_sidebar_y
            } else {
                boot_menu_button.bounds.y
            };
            if first_action_y - 8 >= system_row.y + system_row.h {
                ui.rect(8, first_action_y - 8, nav - 16, 1, 0xffaaaaaa);
            }
            if has_bench {
                test_bench_button.draw(
                    ui,
                    hover == Some(BENCH_HOVER),
                    focus.current() == BENCH_FOCUS,
                );
            }
            if hover == Some(8) || focus.current() == 5 {
                boot_menu_button.bounds.fill(
                    ui,
                    if hover == Some(8) {
                        0xff555555
                    } else {
                        0xff454545
                    },
                );
            }
            ui.text_fit(
                boot_menu_button.bounds.x + 10,
                boot_menu_button.bounds.y + 7,
                boot_menu_button.label,
                if hover == Some(8) || focus.current() == 5 {
                    0xffffffff
                } else {
                    0xff242424
                },
                boot_menu_button.bounds.w - 20,
            );
            // Scrollable content area: clip to the viewport and
            // translate content coordinates by the scroll offset.
            ui.set_clip(Some(match damage {
                Some(r) => intersect(r, content_viewport),
                None => content_viewport,
            }));
            ui.set_offset_y(-(scroll[page].min(i64::MAX as u64) as i64));
            ui.text(
                left,
                65,
                if page == 0 {
                    "Boot settings"
                } else {
                    "System information"
                },
                0xff242424,
            );
            ui.rect(left, 90, right - left, 1, 0xffaaaaaa);
            if page == 0 {
                for (i, label) in ["Boot delay", "Boot logo"].iter().enumerate() {
                    let y = 106 + i as i32 * 42;
                    ui.text_fit(left, y + 5, label, 0xff242424, vx - left - 8);
                    if i == 0 {
                        combo.draw(ui, hover == Some(2), focus.current() == 1);
                    } else {
                        check.draw(ui, hover == Some(3), focus.current() == 2);
                    }
                }
                ui.text(left, 190, "Boot order", 0xff242424);
                ui.text_fit(
                    left + 110,
                    190,
                    "Arrows: select  Left/Right or drag: move",
                    0xff666666,
                    right - left - 110,
                );
                boot_list.fill(ui, 0xffdddddd);
                // While dragging, preview the order as it would
                // land: other rows shift to make room at the
                // insertion row, and the dragged row floats at
                // the pointer, offset and darkened.
                let (visible, _) = visible_order(order, present);
                let mut preview = visible;
                if let Some((from, insert, _, _)) = boot_drag {
                    let slot = preview[from];
                    if from < insert {
                        preview.copy_within(from + 1..=insert, from);
                    } else if insert < from {
                        preview.copy_within(insert..from, insert + 1);
                    }
                    preview[insert] = slot;
                }
                if boot_n == 0 {
                    ui.text_fit(
                        boot_list.x + 8,
                        boot_list.y + 2,
                        "No disks connected",
                        0xff666666,
                        boot_list.w - 16,
                    );
                }
                if let Some((_, insert, _, _)) = boot_drag {
                    // Gap where the dragged row will land.
                    boot_row(insert).fill(ui, 0xffc8c8c8);
                }
                for (i, slot) in preview.iter().take(boot_n).enumerate() {
                    if boot_drag.is_some_and(|(from, _, _, _)| visible[from] == *slot) {
                        continue;
                    }
                    // row_x is nonzero only while this row is
                    // settling back left after a drop or cancel.
                    let x_off = row_x[*slot as usize] >> 8;
                    let r = Rect::new(
                        boot_list.x + x_off,
                        row_y[*slot as usize] >> 8,
                        boot_list.w - x_off,
                        23,
                    );
                    let selected = boot_drag.is_none() && i == boot_sel;
                    if selected || (boot_drag.is_none() && hover == Some(i + 10)) {
                        r.fill(
                            ui,
                            if selected && focus.current() == 6 {
                                0xff454545
                            } else if selected {
                                0xffbebeb9
                            } else {
                                0xffcccccc
                            },
                        );
                    }
                    let color = if selected && focus.current() == 6 {
                        0xffffffff
                    } else {
                        0xff242424
                    };
                    ui.number(r.x + 8, r.y + 2, i as u64 + 1, color);
                    ui.text_fit(r.x + 36, r.y + 2, slot_label(*slot), color, r.w - 44);
                }
                if let Some((from, insert, grab_dy, drag_y)) = boot_drag {
                    let base = boot_row(insert);
                    let x_off = row_x[visible[from] as usize] >> 8;
                    let r = Rect::new(
                        base.x + x_off,
                        (drag_y - grab_dy)
                            .clamp(boot_list.y, boot_list.y + (boot_n - 1) as i32 * 23),
                        base.w - x_off,
                        base.h,
                    );
                    r.fill(ui, 0xff454545);
                    ui.number(r.x + 8, r.y + 2, insert as u64 + 1, 0xffffffff);
                    ui.text_fit(
                        r.x + 36,
                        r.y + 2,
                        slot_label(visible[from]),
                        0xffffffff,
                        r.w - 44,
                    );
                }
            } else {
                for (i, label) in [
                    "Processor",
                    "CPU cores",
                    "Memory (MiB)",
                    "Detected devices",
                    "Mounted disks",
                ]
                .iter()
                .enumerate()
                {
                    // Rows above the accordion are in content
                    // coordinates (drawn with the scroll offset);
                    // the Mounted disks row sits below the
                    // accordion, so its screen position is
                    // computed directly.
                    let y = if i > 3 {
                        ui.set_offset_y(0);
                        let screen_y = 252i128 + device_layout_h_px as i128 - scroll[1] as i128;
                        screen_y.clamp(-100, i128::from(hh) + 100) as i32
                    } else {
                        108 + i as i32 * 36
                    };
                    let active = i == 3 && (hover == Some(9) || focus.current() == 7);
                    if active {
                        device_row.fill(
                            ui,
                            if focus.current() == 7 {
                                0xff454545
                            } else {
                                0xffdddddd
                            },
                        );
                    }
                    let label_color = if i == 3 && focus.current() == 7 {
                        0xffffffff
                    } else {
                        0xff242424
                    };
                    let value_color = if i == 3 && focus.current() == 7 {
                        0xffffffff
                    } else {
                        0xff444444
                    };
                    ui.text_fit(left + 8, y, label, label_color, vx - left - 16);
                    match i {
                        0 => ui.text_fit(vx, y, "RISC-V RV64GC", value_color, right - vx),
                        1 => ui.number(
                            vx,
                            y,
                            kazupc_hal::find(10).map_or(1, |a| kazupc_hal::read(a + 4)) as u64,
                            value_color,
                        ),
                        2 => ui.number(vx, y, kazupc_hal::metric(1) / 1048576, value_color),
                        3 => {
                            ui.number(vx, y, device_count as u64, value_color);
                            ui.text(
                                right - 16,
                                y,
                                if devices_open { "v" } else { ">" },
                                value_color,
                            );
                        }
                        _ => ui.number(vx, y, kazupc_hal::storage_count() as u64, value_color),
                    }
                    ui.rect(left, y + 24, right - left, 1, 0xffd5d5d0);
                    if i == 3 && (devices_open || devices_h_px > 0) {
                        // Device list, drawn in screen
                        // coordinates: only the rows intersecting
                        // the viewport are drawn.
                        ui.set_offset_y(0);
                        let list_top = device_list_top as i128 - scroll[1] as i128;
                        let list_bottom = list_top + devices_h_px as i128;
                        let view_top = list_top.max(i128::from(content_top));
                        let view_bottom = list_bottom.min(i128::from(content_bottom));
                        // Paint the whole reserved layout area
                        // with the list background, not just the
                        // animated height: the layout reserves
                        // the full open height while the
                        // accordion is still expanding (so the
                        // Mounted disks row never overlaps the
                        // list), and painting only the animated
                        // part left the rest of the reserved
                        // area in the near-white page background,
                        // which read as white rows under the
                        // gray ones. Text below is still clipped
                        // to the animated height, so rows reveal
                        // with the accordion over a consistent
                        // background.
                        let reserved_bottom = list_top + device_layout_h_px as i128;
                        let fill_top = list_top.max(i128::from(content_top));
                        let fill_bottom = reserved_bottom.min(i128::from(content_bottom));
                        if fill_bottom > fill_top {
                            let fill_rect = Rect::new(
                                left,
                                fill_top as i32,
                                right - left,
                                (fill_bottom - fill_top) as i32,
                            );
                            ui.set_clip(Some(match damage {
                                Some(r) => intersect(r, fill_rect),
                                None => fill_rect,
                            }));
                            fill_rect.fill(ui, 0xffdddddd);
                        }
                        if view_bottom > view_top {
                            // The list lives entirely inside the
                            // content area (right of the sidebar):
                            // clip to it explicitly so rows can
                            // never paint over the sidebar, whatever
                            // the damage region was.
                            let list_rect = Rect::new(
                                left,
                                view_top as i32,
                                right - left,
                                (view_bottom - view_top) as i32,
                            );
                            ui.set_clip(Some(match damage {
                                Some(r) => intersect(r, list_rect),
                                None => list_rect,
                            }));
                            list_rect.fill(ui, 0xffdddddd);
                            if device_count == 0 {
                                ui.text_fit_clipped(
                                    left + 8,
                                    list_top.clamp(-100, i128::from(hh) + 100) as i32,
                                    "No devices",
                                    0xff666666,
                                    right - left - 16,
                                    view_top as i32,
                                    view_bottom as i32,
                                );
                            }
                            // First row intersecting the viewport.
                            let first_row = if scroll[1].saturating_add(content_top as u64)
                                > device_list_top as u64
                            {
                                ((scroll[1].saturating_add(content_top as u64)
                                    - device_list_top as u64)
                                    / DEVICE_ROW_H_PX) as usize
                            } else {
                                0
                            };
                            let visible_rows = ((content_bottom - content_top)
                                / DEVICE_ROW_H_PX as i32
                                + 2)
                            .max(0) as usize;
                            for row in first_row..first_row.saturating_add(visible_rows) {
                                if row >= device_rows {
                                    break;
                                }
                                let entry_y = device_list_top as i128
                                    + row as i128 * DEVICE_ROW_H_PX as i128
                                    - scroll[1] as i128;
                                if entry_y >= list_bottom || entry_y >= i128::from(content_bottom) {
                                    break;
                                }
                                if entry_y + DEVICE_ROW_H_PX as i128 <= i128::from(content_top) {
                                    continue;
                                }
                                let entry_y = entry_y as i32;
                                // Repaint this row's background
                                // explicitly before its text, so a
                                // row can never sit on stale
                                // page-background pixels left in
                                // VRAM or the scanned-out frame by
                                // an earlier partial redraw.
                                Rect::new(left, entry_y, right - left, DEVICE_ROW_H_PX as i32)
                                    .fill(ui, 0xffdddddd);
                                if row < device_count {
                                    if let Some(device) = kazupc_hal::device(row) {
                                        // Prefer the name from the bus
                                        // record; fall back to the class
                                        // name for unnamed devices.
                                        let name = match device.name_str() {
                                            "" => device_class_name(device.class),
                                            name => name,
                                        };
                                        // Name left, base address
                                        // right-aligned on the same
                                        // line, description muted and
                                        // indented below.
                                        let mut buffer = [0u8; 18];
                                        let address = hex_text(device.base, &mut buffer);
                                        let address_w = Ui::text_width(address, false);
                                        let address_x = right - 8 - address_w;
                                        ui.text_fit_clipped(
                                            left + 8,
                                            entry_y,
                                            name,
                                            0xff242424,
                                            (address_x - left - 16).max(0),
                                            view_top as i32,
                                            view_bottom as i32,
                                        );
                                        ui.text_fit_clipped(
                                            address_x,
                                            entry_y,
                                            address,
                                            0xff666666,
                                            address_w,
                                            view_top as i32,
                                            view_bottom as i32,
                                        );
                                        ui.text_fit_clipped(
                                            left + 16,
                                            entry_y + 18,
                                            device.description_str(),
                                            0xff777777,
                                            (right - left - 24).max(0),
                                            view_top as i32,
                                            view_bottom as i32,
                                        );
                                    }
                                }
                            }
                        }
                        ui.set_clip(Some(match damage {
                            Some(r) => intersect(r, content_viewport),
                            None => content_viewport,
                        }));
                        ui.set_offset_y(-(scroll[1].min(i64::MAX as u64) as i64));
                    }
                }
            }
            if page == 0 {
                combo.popup_animated(ui, hover.and_then(|i| i.checked_sub(20)), progress);
            }
            // Fixed area again: scrollbar, buttons, footer.
            ui.set_offset_y(0);
            ui.set_clip(damage);
            if max_scroll[page] > 0 {
                scrollbar.draw(ui);
            }
            for (i, b) in buttons.iter().enumerate() {
                b.draw(ui, hover == Some(i + 4), focus.current() == i + 3);
            }
            ui.rect(0, hh - 28, w, 28, 0xffe2e2e2);
            ui.text_fit(
                12,
                hh - 21,
                "Tab: Focus  Arrows: Change  Enter: Select  Esc: Exit",
                0xff404040,
                w - 24,
            );
        }
        ui.set_clip(None);
        ui.set_offset_y(0);
        if let Some(ref modal) = dialog {
            if !backdrop_ready {
                kccioi_ui::effects::backdrop(ui);
                backdrop_ready = true;
            }
            if dirty {
                modal.draw(ui, input.x, input.y);
            }
        }
        let hand = dialog
            .as_ref()
            .map_or(hover.is_some(), |m| m.hover(input.x, input.y));
        cursor.show(ui, input.x, input.y, hand);
        // The cursor is a hardware plane composited at capture, so
        // pointer motion alone needs no present; only UI damage does.
        if dirty && damage.is_none() {
            kazupc_hal::present();
        } else if dirty {
            let r = old_cursor.union(cursor.bounds()).union(damage.unwrap());
            kazupc_hal::present_rect(r.x, r.y, r.w, r.h);
        }
        old_cursor = cursor.bounds();
        let e = if animation.active(kazupc_hal::timer())
            || progress != animation.value(kazupc_hal::timer())
            || rows_moving
            || devices_moving
        {
            input.wait_frame()
        } else {
            input.wait()
        };
        if e.display_changed {
            state.current = Settings {
                delay: d,
                logo: l,
                order,
            };
            state.page = page;
            state.focus = focus.current();
            state.scroll = scroll;
            state.devices_open = devices_open;
            state.boot_sel = boot_sel;
            cursor.hide(ui);
            return None;
        }
        // Hardware cursor is a separate plane: redraw underneath it without hiding.
        if let Some(ref mut modal) = dialog {
            match modal.update(&e, input.x, input.y) {
                DialogResult::Confirm => kazupc_hal::reboot(),
                DialogResult::Cancel => {
                    dialog = None;
                    backdrop_ready = false;
                }
                DialogResult::Pending => {}
            }
            dirty = true;
            damage = None;
            continue;
        }
        let old = (
            page,
            focus,
            d,
            l,
            combo.open,
            combo.highlight,
            order,
            boot_sel,
            boot_drag,
            devices_open,
            scroll,
        );
        let (x, y) = (input.x, input.y);
        // Pointer position in content coordinates, or -1 when
        // the pointer is over fixed chrome instead of the
        // scrollable viewport.
        let cy = if content_viewport.contains(x, y) {
            scroll[page]
                .checked_add(y.max(0) as u64)
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(i32::MAX)
        } else {
            -1
        };
        let was_dragging = boot_drag.is_some();
        if was_dragging {
            // Other controls must not fire from the drag
            // release or a stray click while dragging.
            if let Some((from, _, grab_dy, drag_y)) = boot_drag {
                if e.key == 41 {
                    // Esc cancels the drag instead of leaving Setup;
                    // the row eases back to its original place.
                    let slot = visible_order(order, present).0[from];
                    row_y[slot as usize] = (drag_y - grab_dy)
                        .clamp(boot_list.y, boot_list.y + (boot_n - 1) as i32 * 23)
                        << 8;
                    rows_moving = true;
                    boot_drag = None;
                } else {
                    let insert =
                        ((cy - boot_list.y).div_euclid(23)).clamp(0, boot_n as i32 - 1) as usize;
                    if e.down {
                        boot_drag = Some((from, insert, grab_dy, cy));
                    } else {
                        // Release: insert the dragged slot at the
                        // previewed row, shifting the others, then
                        // fold back into the full NVRAM order.
                        let (mut visible, _) = visible_order(order, present);
                        let slot = visible[from];
                        if from < insert {
                            visible.copy_within(from + 1..=insert, from);
                        } else if insert < from {
                            visible.copy_within(insert..from, insert + 1);
                        }
                        visible[insert] = slot;
                        order = rebuild_order(visible, boot_n, order, present);
                        boot_sel = insert;
                        // Settle from the release position into
                        // the insertion row.
                        row_y[slot as usize] = (cy - grab_dy)
                            .clamp(boot_list.y, boot_list.y + (boot_n - 1) as i32 * 23)
                            << 8;
                        rows_moving = true;
                        boot_drag = None;
                    }
                }
            }
        } else if max_scroll[page] > 0
            && (scrollbar.drag.is_some() || (e.click && scrollbar.bounds.contains(x, y)))
        {
            // Scrollbar thumb drag / track paging. The widget
            // works in pixels, matching the scroll offset.
            scrollbar.total = content_h[page].min(usize::MAX as u64) as usize;
            scrollbar.visible = viewport_h.min(usize::MAX as u64) as usize;
            scrollbar.offset = scroll[page].min(usize::MAX as u64) as usize;
            scrollbar.update(&e, x, y);
            scroll[page] = (scrollbar.offset as u64).min(max_scroll[page]);
        } else if e.wheel != 0
            && !combo.open
            && max_scroll[page] > 0
            && content_viewport.contains(x, y)
        {
            // Mouse wheel over the content area scrolls the
            // page. Host deltas are 120 per notch (line) or
            // raw pixels; either way one notch moves 60 px.
            let notches = (e.wheel.unsigned_abs() / 120).max(1) as u64;
            let step = (60 * notches).min(600);
            scroll[page] = if e.wheel > 0 {
                scroll[page].saturating_sub(step)
            } else {
                scroll[page].saturating_add(step).min(max_scroll[page])
            };
        } else if page == 0 && (combo.open || focus.current() == 1 || e.click) && {
            let (cx, cy) =
                if combo.open && e.click && !combo.visible_bounds(progress).contains(x, cy) {
                    (-1, -1)
                } else {
                    (x, cy)
                };
            combo.update(&e, cx, cy, focus.current() == 1)
        } {
            focus.set(1);
            d = combo.selected as u32 + 2;
        } else if page == 0 && check.update(&e, x, cy, focus.current() == 2) {
            focus.set(2);
            l = check.checked;
        } else if page == 1
            && ((e.click && device_row.contains(x, cy))
                || (focus.current() == 7 && (e.key == 40 || e.key == 44)))
        {
            devices_open = !devices_open;
            if !devices_open {
                scroll[1] = 0;
            }
            focus.set(7);
        } else if buttons[0].activated(&e, x, y, focus.current() == 3) {
            save(d, l, order);
            kazupc_hal::reboot();
        } else if buttons[1].activated(&e, x, y, focus.current() == 4) {
            if (d, l, order) == original {
                kazupc_hal::reboot();
            } else {
                dialog = Some(ConfirmDialog::new(Rect::new(0, 0, w, hh)));
            }
        } else if has_bench && test_bench_button.activated(&e, x, y, focus.current() == BENCH_FOCUS)
        {
            cursor.hide(ui);
            benchmark::show(ui);
            focus.set(BENCH_FOCUS);
            combo.open = false;
            animation.reset();
            progress = 0;
            input = Input::new();
            hover = hit(
                input.x,
                input.y,
                page,
                &combo,
                &check,
                progress,
                scroll[page],
                max_scroll[page],
            );
            dirty = true;
            damage = None;
            continue;
        } else if boot_menu_button.activated(&e, x, y, focus.current() == 5) {
            // No discard confirm here: Esc in the menu returns
            // with edits intact, and picking a disk boots at
            // once, dropping unsaved edits like a real BIOS.
            cursor.hide(ui);
            match boot_menu(ui, true) {
                BootMenuResult::Boot(entry) => return Some(entry),
                BootMenuResult::Exit => {
                    combo.open = false;
                    animation.reset();
                    progress = 0;
                    // Input::new snapshots held keys, so the Esc
                    // that left the menu is not seen again here.
                    backdrop_ready = false;
                    input = Input::new();
                    hover = hit(
                        input.x,
                        input.y,
                        page,
                        &combo,
                        &check,
                        progress,
                        scroll[page],
                        max_scroll[page],
                    );
                    dirty = true;
                    damage = None;
                    continue;
                }
            }
        } else {
            if e.click {
                if let Some(i) = sidebar.hit(x, y) {
                    page = i;
                    focus.set(0);
                } else if page == 0 {
                    if let Some(i) = (0..boot_n).find(|&i| boot_row(i).contains(x, cy)) {
                        boot_sel = i;
                        focus.set(6);
                        boot_drag = Some((i, i, cy - boot_row(i).y, cy));
                    }
                }
            }
            match e.key {
                _ if was_dragging => {}
                41 => {
                    if (d, l, order) == original {
                        kazupc_hal::reboot();
                    } else {
                        dialog = Some(ConfirmDialog::new(Rect::new(0, 0, w, hh)));
                    }
                }
                43 => advance_focus(&mut focus, page, e.shift),
                82 if page == 0 && focus.current() == 6 && boot_n > 0 => {
                    boot_sel = (boot_sel + boot_n - 1) % boot_n
                }
                81 if page == 0 && focus.current() == 6 && boot_n > 0 => {
                    boot_sel = (boot_sel + 1) % boot_n
                }
                80 if page == 0 && focus.current() == 6 && boot_sel > 0 => {
                    let (mut visible, _) = visible_order(order, present);
                    visible.swap(boot_sel, boot_sel - 1);
                    order = rebuild_order(visible, boot_n, order, present);
                    boot_sel -= 1;
                    rows_moving = true;
                }
                79 if page == 0 && focus.current() == 6 && boot_sel + 1 < boot_n => {
                    let (mut visible, _) = visible_order(order, present);
                    visible.swap(boot_sel, boot_sel + 1);
                    order = rebuild_order(visible, boot_n, order, present);
                    boot_sel += 1;
                    rows_moving = true;
                }
                // Up/Down traverses the sidebar pages and actions.
                81 if focus.current() == 0 && page == 0 => page = 1,
                81 if focus.current() == 0 => focus.set(if has_bench { BENCH_FOCUS } else { 5 }),
                82 if focus.current() == 0 && page == 1 => page = 0,
                82 if focus.current() == 0 => focus.set(5),
                81 if focus.current() == BENCH_FOCUS => focus.set(5),
                82 if focus.current() == BENCH_FOCUS => {
                    page = 1;
                    focus.set(0);
                }
                81 if focus.current() == 5 => {
                    page = 0;
                    focus.set(0);
                }
                82 if focus.current() == 5 && has_bench => focus.set(BENCH_FOCUS),
                82 if focus.current() == 5 => {
                    page = 1;
                    focus.set(0);
                }
                82 | 81 => advance_focus(&mut focus, page, e.key == 82),
                79 if page == 1 && focus.current() == 7 => {
                    devices_open = true;
                }
                80 if page == 1 && focus.current() == 7 => {
                    devices_open = false;
                    scroll[1] = 0;
                }
                40 if focus.current() == 0 => focus.set(if page == 0 { 1 } else { 7 }),
                _ => {}
            }
        }
        // Keyboard focus stays visible: scroll the page just
        // enough to reveal the newly focused content control.
        if e.key != 0 && dialog.is_none() {
            let target = match focus.current() {
                1 if page == 0 => Some(combo.bounds),
                2 if page == 0 => Some(check.bounds),
                6 if page == 0 && boot_n > 0 => Some(boot_row(boot_sel)),
                7 if page == 1 => Some(device_row),
                _ => None,
            };
            if let Some(r) = target {
                if (r.y as u64) < scroll[page].saturating_add(content_top as u64) {
                    scroll[page] = (r.y - content_top).max(0) as u64;
                } else if (r.y + r.h) as u64 > scroll[page].saturating_add(content_bottom as u64) {
                    scroll[page] = (r.y + r.h - content_bottom).max(0) as u64;
                }
                scroll[page] = scroll[page].min(max_scroll[page]);
            }
        }
        let now = kazupc_hal::timer();
        if page != 0 || dialog.is_some() {
            combo.open = false;
            animation.reset();
        } else {
            animation.set(combo.open, now);
        }
        let next_progress = animation.value(now);
        let next_hover = if boot_drag.is_some() {
            None
        } else {
            hit(
                x,
                y,
                page,
                &combo,
                &check,
                next_progress,
                scroll[page],
                max_scroll[page],
            )
        };
        dirty = dialog.is_some()
            || old
                != (
                    page,
                    focus,
                    d,
                    l,
                    combo.open,
                    combo.highlight,
                    order,
                    boot_sel,
                    boot_drag,
                    devices_open,
                    scroll,
                )
            || hover != next_hover
            || progress != next_progress
            || rows_moving
            || devices_moving;
        damage = None;
        // Damage regions are in content coordinates; when the
        // page can scroll, redraw fully instead of translating
        // every region. The device list also forces a full
        // redraw while it is open or animating: a
        // damage-clipped redraw plus a rectangle
        // present can otherwise leave rows from an earlier
        // frame (page background, dimmed backdrop) in the
        // scanned-out frame next to freshly drawn rows, which
        // showed up as alternating white and gray rows.
        if dirty
            && dialog.is_none()
            && old.0 == page
            && max_scroll[page] == 0
            && scroll[page] == 0
            && !(page == 1 && (devices_open || old.9 || devices_moving))
        {
            let mut region = Rect::new(0, 0, 0, 0);
            if page == 0
                && (progress != next_progress
                    || old.4 != combo.open
                    || old.5 != combo.highlight
                    || hover != next_hover)
            {
                region = region
                    .union(combo.visible_bounds(progress))
                    .union(combo.visible_bounds(next_progress));
            }
            if page == 1 && (old.9 != devices_open || devices_moving) {
                region = region.union(Rect::new(left, 200, right - left, hh - 200));
            }
            if old.2 != d || old.4 != combo.open {
                region = region.union(combo.bounds);
            }
            if old.3 != l {
                region = region.union(check.bounds);
            }
            if page == 0
                && (old.6 != order || old.7 != boot_sel || old.8 != boot_drag || rows_moving)
            {
                region = region.union(boot_list);
            }
            if old.1 != focus {
                for f in [old.1.current(), focus.current()] {
                    let r = match f {
                        0 => sidebar.bounds,
                        1 => combo.bounds,
                        2 => check.bounds,
                        3..=4 => buttons[f - 3].bounds,
                        5 => boot_menu_button.bounds,
                        6 => boot_list,
                        7 => Rect::new(left, 200, right - left, hh - 200),
                        BENCH_FOCUS => test_bench_button.bounds,
                        _ => Rect::new(0, 0, 0, 0),
                    };
                    region = region.union(r);
                }
            }
            if hover != next_hover {
                for item in [hover, next_hover].into_iter().flatten() {
                    let r = match item {
                        0 | 1 => sidebar.bounds,
                        2 => combo.bounds,
                        3 => check.bounds,
                        4..=5 => buttons[item - 4].bounds,
                        8 => boot_menu_button.bounds,
                        9 => device_row,
                        10..=17 => boot_row(item - 10),
                        BENCH_HOVER => test_bench_button.bounds,
                        _ => Rect::new(0, 0, 0, 0),
                    };
                    region = region.union(r);
                }
            }
            if region.w > 0 && region.h > 0 {
                damage = Some(region);
            } else {
                dirty = false;
            }
        }
        progress = next_progress;
        hover = next_hover;
    }
}

fn splash(ui: &Ui, l: bool) {
    ui.refresh_display();
    let x = ui.width() / 2;
    let y = ui.height() / 2 - 58;
    ui.rect(0, 0, ui.width(), ui.height(), 0xff000000);
    if l {
        ui.heading(
            x - Ui::text_width("KazuPC", true) / 2,
            y,
            "KazuPC",
            0xffffffff,
        );
    }
    ui.text(
        20,
        ui.height() - 30,
        "F2: Setup  F12: Boot Menu",
        0xffaaaaaa,
    );
    kazupc_hal::present()
}

enum SplashAction {
    Normal,
    Setup,
    Menu,
}

fn wait(ui: &Ui, duration: u64, logo: bool) -> SplashAction {
    let end = kazupc_hal::timer() + duration;
    kazupc_hal::deadline(end);
    let action = loop {
        kazupc_hal::ack();
        // Live mode change cleared scanout; repaint the splash
        // at the new size instead of leaving a black/garbled
        // screen for the rest of the boot delay.
        if ui.refresh_display() {
            splash(ui, logo);
        }
        if kazupc_hal::find(9).is_some() && kazupc_hal::find(4).is_some() {
            if kazupc_hal::key(59) {
                break SplashAction::Setup;
            }
            if kazupc_hal::key(69) {
                break SplashAction::Menu;
            }
        }
        if kazupc_hal::timer() >= end {
            break SplashAction::Normal;
        }
        kazupc_hal::idle()
    };
    kazupc_hal::deadline(u64::MAX);
    action
}

enum BootMenuResult {
    Boot((usize, u32)),
    Exit,
}

/// Boot menu: pick one slot to boot once, ignoring the saved
/// boot order. Esc returns Exit; the caller decides whether that
/// resets the machine (F12, no-bootable screen) or goes back to
/// the setup utility. With `from_setup`, the backdrop is a
/// dimmed view of the setup utility instead of opaque black
/// (the panel stays opaque), an X button in the panel's
/// top-right corner returns Exit, like Esc, and clicking
/// outside the panel does the same. The F12 and
/// no-bootable-device menus pass false and get neither.
fn boot_menu(ui: &Ui, from_setup: bool) -> BootMenuResult {
    // Selection and the failure note survive a live mode
    // change; the panel layout is rebuilt at the new size.
    let mut state = (None, false);
    loop {
        if let Some(result) = boot_menu_once(ui, from_setup, &mut state) {
            return result;
        }
    }
}

/// One Boot Menu layout lifetime; None means the display mode
/// changed and the caller must rebuild at the new size.
fn boot_menu_once(
    ui: &Ui,
    from_setup: bool,
    state: &mut (Option<usize>, bool),
) -> Option<BootMenuResult> {
    use kccioi_ui::{Input, Rect};
    ui.refresh_display();
    kazupc_hal::deadline(u64::MAX);
    // The menu draws full screen; never inherit a damage clip
    // from the setup utility.
    ui.set_clip(None);
    // Input::new snapshots held keys, so the Enter that opened
    // the menu from Setup is not re-detected as a boot press.
    let mut input = Input::new();
    let mut cursor = kccioi_ui::Cursor::new();
    let w = ui.width();
    let hh = ui.height();
    let panel_w = (w - 48).min(560);
    let probe_all = || {
        let mut entries: [Option<disk_boot::BootEntry>; 8] =
            [None, None, None, None, None, None, None, None];
        let mut capacities = [0u64; 8];
        for slot in 0..8u32 {
            capacities[slot as usize] = kazupc_hal::storage_capacity(slot);
            entries[slot as usize] =
                disk_boot::probe(slot).map(|bytes| disk_boot::BootEntry { slot, bytes });
        }
        (entries, capacities)
    };
    let (mut entries, mut capacities) = probe_all();
    // Only connected disks are listed, in slot order; selected
    // and hover index this visible list. Panel height follows
    // the shown count (one row of height when none are present,
    // for the empty message).
    let shown = |capacities: &[u64; 8]| {
        let mut slots = [0usize; 8];
        let mut n = 0;
        for (slot, capacity) in capacities.iter().enumerate() {
            if *capacity > 0 {
                slots[n] = slot;
                n += 1;
            }
        }
        (slots, n)
    };
    let (mut slots, mut n) = shown(&capacities);
    let panel = |n: usize| {
        let panel_h = 62 + n.max(1) as i32 * 36 + 26;
        Rect::new(
            (w - panel_w) / 2,
            ((hh - panel_h) / 2).max(12),
            panel_w,
            panel_h,
        )
    };
    let row = |panel: Rect, i: usize| {
        Rect::new(panel.x + 16, panel.y + 62 + i as i32 * 36, panel.w - 32, 32)
    };
    // X button in the header bar's top-right corner; only
    // shown (and only clickable) when opened from Setup.
    let close_button = |panel: Rect| Rect::new(panel.x + panel.w - 36, panel.y + 6, 30, 30);
    let mut selected = state
        .0
        .unwrap_or_else(|| {
            slots[..n]
                .iter()
                .position(|&slot| entries[slot].is_some())
                .unwrap_or(0)
        })
        .min(n.saturating_sub(1));
    let mut hover = (0..n).find(|&i| row(panel(n), i).contains(input.x, input.y));
    let mut close_hover = from_setup && close_button(panel(n)).contains(input.x, input.y);
    let mut failed = state.1;
    let mut dirty = true;
    // The translucent dim must be applied exactly once: the GPU
    // rect command alpha-blends, so repainting it on every dirty
    // frame would darken the backdrop further each time. Later
    // redraws only repaint the opaque panel.
    let mut backdrop_done = false;
    loop {
        if dirty {
            if !backdrop_done {
                if from_setup {
                    ui.rect(0, 0, w, hh, 0x66000000);
                } else {
                    ui.rect(0, 0, w, hh, 0xff000000);
                }
                backdrop_done = true;
            }
            let panel = panel(n);
            panel.fill(ui, 0xffeeeeea);
            ui.rect(panel.x, panel.y, panel.w, 42, 0xff333333);
            ui.text(panel.x + 16, panel.y + 13, "Boot Menu", 0xffffffff);
            if from_setup {
                let close = close_button(panel);
                if close_hover {
                    close.fill(ui, 0xff555555);
                }
                ui.text(
                    close.x + (close.w - Ui::text_width("X", false)) / 2,
                    close.y + 8,
                    "X",
                    0xffffffff,
                );
            }
            if n == 0 {
                ui.text_fit(
                    panel.x + 16,
                    panel.y + 70,
                    "No disks connected",
                    0xff666666,
                    panel.w - 32,
                );
            }
            for i in 0..n {
                let slot = slots[i];
                let r = row(panel, i);
                let active = i == selected;
                r.fill(
                    ui,
                    if active {
                        0xff454545
                    } else if hover == Some(i) {
                        0xffbebeb9
                    } else {
                        0xffdddddd
                    },
                );
                let color = if active { 0xffffffff } else { 0xff242424 };
                ui.text_fit(r.x + 12, r.y + 8, slot_label(slot as u32), color, 220);
                let status_x = r.x + 240;
                match &entries[slot] {
                    Some(entry) => {
                        ui.text(status_x, r.y + 8, "bootable,", color);
                        let bytes_x = status_x + Ui::text_width("bootable, ", false);
                        ui.number(bytes_x, r.y + 8, entry.bytes, color);
                        let digits = match entry.bytes {
                            0..=9 => "0",
                            10..=99 => "00",
                            100..=999 => "000",
                            1_000..=9_999 => "0000",
                            10_000..=99_999 => "00000",
                            100_000..=999_999 => "000000",
                            1_000_000..=9_999_999 => "0000000",
                            _ => "00000000",
                        };
                        ui.text(
                            bytes_x + Ui::text_width(digits, false) + 4,
                            r.y + 8,
                            "bytes",
                            color,
                        );
                    }
                    None => {
                        ui.text(
                            status_x,
                            r.y + 8,
                            "not bootable",
                            if active { 0xffcccccc } else { 0xff555555 },
                        );
                    }
                }
            }
            if failed {
                ui.text_fit(
                    panel.x + 16,
                    panel.y + panel.h - 26,
                    "Boot failed. Choose another disk.",
                    0xff9b2020,
                    panel.w - 32,
                );
            } else {
                ui.text_fit(
                    panel.x + 16,
                    panel.y + panel.h - 26,
                    "Up/Down: Select  Enter: Boot  Esc: Exit",
                    0xff666666,
                    panel.w - 32,
                );
            }
            kazupc_hal::present();
            dirty = false;
        }
        cursor.show(
            ui,
            input.x,
            input.y,
            close_hover || hover.is_some_and(|i| entries[slots[i]].is_some()),
        );
        let e = input.wait_frame();
        if e.display_changed {
            *state = (Some(selected), failed);
            cursor.hide(ui);
            return None;
        }
        let next_hover = (0..n).find(|&i| row(panel(n), i).contains(input.x, input.y));
        if next_hover != hover {
            hover = next_hover;
            dirty = true;
        }
        let next_close_hover = from_setup && close_button(panel(n)).contains(input.x, input.y);
        if next_close_hover != close_hover {
            close_hover = next_close_hover;
            dirty = true;
        }
        let mut attempt = false;
        match e.key {
            41 => {
                cursor.hide(ui);
                return Some(BootMenuResult::Exit);
            }
            82 if n > 0 => {
                selected = (selected + n - 1) % n;
                dirty = true;
            }
            81 if n > 0 => {
                selected = (selected + 1) % n;
                dirty = true;
            }
            40 => attempt = true,
            _ => {}
        }
        if e.click && from_setup && (close_hover || !panel(n).contains(input.x, input.y)) {
            // X button or a click on the dimmed backdrop outside
            // the panel. Same as Esc: back to Setup with edits
            // intact. The F12 menu has no backdrop to dismiss.
            cursor.hide(ui);
            return Some(BootMenuResult::Exit);
        }
        if e.click {
            if let Some(i) = hover {
                selected = i;
                dirty = true;
                attempt = true;
            }
        }
        if attempt && n > 0 {
            if let Some(entry) = &entries[slots[selected]] {
                let slot = entry.slot;
                if let Some(booted) = disk_boot::boot_slot(slot) {
                    return Some(BootMenuResult::Boot(booted));
                }
                // The disk changed or failed to load; refresh the
                // list and let the user pick again.
                (entries, capacities) = probe_all();
                (slots, n) = shown(&capacities);
                selected = selected.min(n.saturating_sub(1));
                hover = None;
                failed = true;
                dirty = true;
            }
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn boot() -> usize {
    if kazupc_hal::find(6).is_none() || kazupc_hal::find(3).is_none() {
        return 0;
    }
    kazupc_hal::interrupts(true);
    kazupc_hal::write(kazupc_hal::gpu() + 24, 1);
    kazupc_hal::write(kazupc_hal::gpu() + 24, 2);
    kazupc_hal::write(kazupc_hal::gpu() + 24, 3);
    let ui = Ui::new();
    let (settings, valid) = load_settings();
    if !valid {
        ui.alert(
            "NVRAM ERROR",
            "NVRAM DATA IS CORRUPTED.",
            "DEFAULT SETTINGS WILL BE USED.",
        );
        save(settings.delay, settings.logo, settings.order)
    }
    splash(&ui, settings.logo);
    let entry = match wait(&ui, settings.delay as u64 * 1000000, settings.logo) {
        SplashAction::Setup => Some(setup(&ui, settings)),
        SplashAction::Menu => match boot_menu(&ui, false) {
            BootMenuResult::Boot(entry) => Some(entry),
            BootMenuResult::Exit => kazupc_hal::reboot(),
        },
        SplashAction::Normal => disk_boot::boot_in_order(&settings.order),
    };
    kazupc_hal::ack();
    kazupc_hal::interrupts(false);
    if let Some((entry, slot)) = entry {
        clear_screen(&ui);
        return entry | (slot as usize) << 56;
    }
    no_boot(&ui, settings)
}

/// Hand the guest a black screen: firmware splash and setup pixels
/// must not leak into the booted program's framebuffer. Present
/// only queues a flip, so wait for the vsync that scans the black
/// frame (and the hidden cursor) out before handing off. Held
/// input is suppressed first for the same reason: the Enter or
/// click that selected the boot entry reads as released to the
/// guest until it is physically released and pressed again, so
/// it cannot reach the guest as a fresh press even when held
/// down. Boot does not wait for the release. Pending input
/// interrupts are acknowledged too. This covers every boot path
/// (normal order, Setup, F12 and Setup Boot Menus, and the
/// no-bootable screen), since they all funnel through here.
fn clear_screen(ui: &Ui) {
    ui.refresh_display();
    kazupc_hal::suppress_held_input();
    kazupc_hal::ack();
    ui.rect(0, 0, ui.width(), ui.height(), 0xff000000);
    if let Some(a) = kazupc_hal::find(5) {
        kazupc_hal::write(a + 28, 0);
    }
    kazupc_hal::interrupts(true);
    kazupc_hal::ack_mask(8);
    kazupc_hal::present();
    while kazupc_hal::pending() & 8 == 0 {
        kazupc_hal::idle();
    }
    kazupc_hal::ack_mask(8);
    kazupc_hal::interrupts(false);
}

fn no_boot(ui: &Ui, settings: Settings) -> usize {
    loop {
        ui.refresh_display();
        ui.rect(0, 0, ui.width(), ui.height(), 0xff000000);
        ui.text(24, 24, "No bootable device", 0xffffffff);
        ui.text(
            24,
            52,
            "Attach a boot image and restart KazuPC.",
            0xffcccccc,
        );
        ui.text(24, 80, "F2: Setup  F12: Boot Menu", 0xffaaaaaa);
        ui.text(24, 108, "Mounted disks:", 0xffaaaaaa);
        ui.number(210, 108, kazupc_hal::storage_count() as u64, 0xffffffff);
        kazupc_hal::present();
        kazupc_hal::interrupts(true);
        loop {
            kazupc_hal::ack();
            if ui.refresh_display() {
                break;
            }
            if kazupc_hal::find(9).is_some() && kazupc_hal::find(4).is_some() {
                if kazupc_hal::key(59) {
                    let (entry, slot) = setup(ui, settings);
                    clear_screen(ui);
                    return entry | (slot as usize) << 56;
                }
                if kazupc_hal::key(69) {
                    let (entry, slot) = match boot_menu(ui, false) {
                        BootMenuResult::Boot(entry) => entry,
                        BootMenuResult::Exit => kazupc_hal::reboot(),
                    };
                    clear_screen(ui);
                    return entry | (slot as usize) << 56;
                }
            }
            kazupc_hal::idle()
        }
    }
}
