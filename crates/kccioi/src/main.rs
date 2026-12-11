#![no_std]
#![no_main]
mod disk_boot;
use kccioi_ui::{Ui, release};
core::arch::global_asm!(
    ".section .text.start",
    " .global _start",
    "_start:",
    "li sp, 0x08000000",
    "call boot",
    "jr a0"
);
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        kazupc_hal::idle()
    }
}
fn save(d: u32, l: bool) {
    if let Some(a) = kazupc_hal::find(8) {
        kazupc_hal::write(a, 0x4b430100 | d | ((l as u32) << 3))
    }
}
fn setup(ui: &Ui, mut d: u32, mut l: bool) -> ! {
    use kccioi_ui::{
        Focus, Input, Rect,
        widgets::{Button, CheckBox, ComboBox, ConfirmDialog, DialogResult, Sidebar},
    };
    kazupc_hal::deadline(u64::MAX);
    release(59);
    let mut input = Input::new();
    let mut cursor = kccioi_ui::Cursor::new();
    let w = ui.display.width;
    let hh = ui.display.height;
    let nav = w * 26 / 100;

    let left = nav + 24;
    let right = w - 20;
    let vx = left + (right - left) * 55 / 100;
    let by = hh - 70;
    let bw = ((right - left - 12) / 2).min(180);
    let mut page = 0usize;
    // Focus: 0 sidebar, 1/2 settings, 3 save, 4 discard.
    let mut focus = Focus::new(0);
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
    let hit = |x, y, page, combo: &ComboBox, check: &CheckBox, progress| {
        if combo.open {
            return if combo.visible_bounds(progress).contains(x, y) {
                combo.hit(x, y).map(|i| i + 6)
            } else {
                None
            };
        }
        if let Some(i) = sidebar.hit(x, y) {
            return Some(i);
        }
        if page == 0 && combo.bounds.contains(x, y) {
            return Some(2);
        }
        if page == 0 && check.bounds.contains(x, y) {
            return Some(3);
        }
        buttons
            .iter()
            .position(|b| b.bounds.contains(x, y))
            .map(|i| i + 4)
    };
    let mut hover = hit(input.x, input.y, page, &combo, &check, 0);
    let original = (d, l);
    let mut dialog: Option<ConfirmDialog> = None;
    let mut backdrop_ready = false;
    let mut dirty = true;
    let mut animation = kccioi_ui::Animation::new();
    let mut progress = 0;
    let mut damage = None;
    let mut old_cursor = Rect::new(0, 0, 0, 0);
    loop {
        ui.set_clip(damage);
        if dirty && !backdrop_ready {
            ui.rect(0, 0, w, hh, 0xffeeeeea);
            ui.rect(0, 0, w, 42, 0xff333333);
            ui.text(20, 13, "KCCIOI Setup Utility", 0xffffffff);
            sidebar.draw(ui, page, focus.current() == 0, hover.filter(|i| *i < 2));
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
                        combo.draw(ui, hover == Some(2));
                    } else {
                        check.draw(ui, hover == Some(3), focus.current() == 2);
                    }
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
                    let y = 108 + i as i32 * 36;
                    ui.text_fit(left, y, label, 0xff242424, vx - left - 8);
                    match i {
                        0 => ui.text_fit(vx, y, "RISC-V RV64GC", 0xff444444, right - vx),
                        1 => ui.number(
                            vx,
                            y,
                            kazupc_hal::find(10).map_or(1, |a| kazupc_hal::read(a + 4)) as u64,
                            0xff444444,
                        ),
                        2 => ui.number(vx, y, kazupc_hal::metric(1) / 1048576, 0xff444444),
                        3 => ui.number(vx, y, kazupc_hal::device_count() as u64, 0xff444444),
                        _ => ui.number(vx, y, kazupc_hal::storage_count() as u64, 0xff444444),
                    }
                    ui.rect(left, y + 24, right - left, 1, 0xffd5d5d0);
                }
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
        if dirty && page == 0 && !backdrop_ready {
            combo.popup_animated(ui, hover.and_then(|i| i.checked_sub(6)), progress);
        }
        ui.set_clip(None);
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
        {
            input.wait_frame()
        } else {
            input.wait()
        };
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
        let old = (page, focus, d, l, combo.open, combo.highlight);
        let (x, y) = (input.x, input.y);
        if page == 0 && (combo.open || focus.current() == 1 || e.click) && {
            let (cx, cy) =
                if combo.open && e.click && !combo.visible_bounds(progress).contains(x, y) {
                    (-1, -1)
                } else {
                    (x, y)
                };
            combo.update(&e, cx, cy, focus.current() == 1)
        } {
            focus.set(1);
            d = combo.selected as u32 + 2;
        } else if page == 0 && check.update(&e, x, y, focus.current() == 2) {
            focus.set(2);
            l = check.checked;
        } else if buttons[0].activated(&e, x, y, focus.current() == 3) {
            save(d, l);
            kazupc_hal::reboot();
        } else if buttons[1].activated(&e, x, y, focus.current() == 4) {
            if (d, l) == original {
                kazupc_hal::reboot();
            } else {
                dialog = Some(ConfirmDialog::new(Rect::new(0, 0, w, hh)));
            }
        } else {
            if e.click {
                if let Some(i) = sidebar.hit(x, y) {
                    page = i;
                    focus.set(0);
                }
            }
            match e.key {
                41 => {
                    if (d, l) == original {
                        kazupc_hal::reboot();
                    } else {
                        dialog = Some(ConfirmDialog::new(Rect::new(0, 0, w, hh)));
                    }
                }
                43 => focus.advance(
                    if page == 0 {
                        &[0, 1, 2, 3, 4]
                    } else {
                        &[0, 3, 4]
                    },
                    false,
                ),
                82 | 81 if focus.current() == 0 => page = 1 - page,
                82 | 81 => focus.advance(
                    if page == 0 {
                        &[0, 1, 2, 3, 4]
                    } else {
                        &[0, 3, 4]
                    },
                    e.key == 82,
                ),
                40 if focus.current() == 0 => focus.set(if page == 0 { 1 } else { 3 }),
                _ => {}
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
        let next_hover = hit(x, y, page, &combo, &check, next_progress);
        dirty = dialog.is_some()
            || old != (page, focus, d, l, combo.open, combo.highlight)
            || hover != next_hover
            || progress != next_progress;
        damage = None;
        if dirty && dialog.is_none() && old.0 == page {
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
            if old.2 != d {
                region = region.union(combo.bounds);
            }
            if old.3 != l {
                region = region.union(check.bounds);
            }
            if old.1 != focus {
                for f in [old.1.current(), focus.current()] {
                    let r = match f {
                        0 => sidebar.bounds,
                        1 => combo.bounds,
                        2 => check.bounds,
                        3 | 4 => buttons[f - 3].bounds,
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
                        4 | 5 => buttons[item - 4].bounds,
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
    let x = ui.display.width / 2;
    let y = ui.display.height / 2 - 58;
    ui.rect(0, 0, ui.display.width, ui.display.height, 0xff101820);
    if l {
        ui.heading(
            x - Ui::text_width("KazuPC", true) / 2,
            y,
            "KazuPC",
            0xffffffff,
        );
    }
    ui.text(20, ui.display.height - 30, "F2: Setup", 0xffaaaaaa);
    kazupc_hal::present()
}
fn wait(ui: &Ui, d: u32, l: bool, duration: u64) {
    let end = kazupc_hal::timer() + duration;
    kazupc_hal::deadline(end);
    loop {
        kazupc_hal::ack();
        if kazupc_hal::find(9).is_some() && kazupc_hal::find(4).is_some() && kazupc_hal::key(59) {
            setup(ui, d, l)
        }
        if kazupc_hal::timer() >= end {
            break;
        }
        kazupc_hal::idle()
    }
    kazupc_hal::deadline(u64::MAX)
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
    let cfg = kazupc_hal::find(8).map_or(0, kazupc_hal::read);
    let (mut d, mut l) = (2, true);
    if cfg & 0xfffffff0 == 0x4b430100 && (2..=5).contains(&(cfg & 7)) {
        d = cfg & 7;
        l = cfg & 8 != 0
    } else if cfg != 0 {
        ui.alert(
            "NVRAM ERROR",
            "NVRAM DATA IS CORRUPTED.",
            "DEFAULT SETTINGS WILL BE USED.",
        );
        save(d, l)
    }
    splash(&ui, l);
    wait(&ui, d, l, d as u64 * 1000000);
    kazupc_hal::ack();
    kazupc_hal::interrupts(false);
    // Boot order: internal disk (slot 0), then removable media
    // (slots 1-7). find_boot_entry scans slots in order.
    if let Some(entry) = disk_boot::find_boot_entry() {
        clear_screen(&ui);
        return entry;
    }
    no_boot(&ui);
}

/// Hand the guest a black screen: firmware splash and setup pixels
/// must not leak into the booted program's framebuffer. Present
/// only queues a flip, so wait for the vsync that scans the black
/// frame (and the hidden cursor) out before handing off.
fn clear_screen(ui: &Ui) {
    ui.rect(0, 0, ui.display.width, ui.display.height, 0xff000000);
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
fn no_boot(ui: &Ui) -> ! {
    ui.rect(0, 0, ui.display.width, ui.display.height, 0xff101820);
    ui.text(24, 24, "No bootable device", 0xffffffff);
    ui.text(
        24,
        52,
        "Attach a boot image and restart KazuPC.",
        0xffcccccc,
    );
    ui.text(24, 80, "F2: Setup", 0xffaaaaaa);
    ui.text(24, 108, "Mounted disks:", 0xffaaaaaa);
    ui.number(210, 108, kazupc_hal::storage_count() as u64, 0xffffffff);
    kazupc_hal::present();
    kazupc_hal::interrupts(true);
    loop {
        kazupc_hal::ack();
        if kazupc_hal::find(9).is_some() && kazupc_hal::find(4).is_some() && kazupc_hal::key(59) {
            let cfg = kazupc_hal::find(8).map_or(0, kazupc_hal::read);
            let valid = cfg & 0xfffffff0 == 0x4b430100 && (2..=5).contains(&(cfg & 7));
            setup(
                ui,
                if valid { cfg & 7 } else { 2 },
                if valid { cfg & 8 != 0 } else { true },
            )
        }
        kazupc_hal::idle()
    }
}
