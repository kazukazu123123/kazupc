use kccioi_ui::{Event, Rect, widgets::*};

fn event(key: usize, click: bool, wheel: i32) -> Event {
    Event {
        key,
        click,
        wheel,
        down: click,
        shift: false,
        ctrl: false,
        display_changed: false,
    }
}

#[test]
fn button_and_checkbox() {
    let r = Rect::new(0, 0, 100, 28);
    let b = Button {
        bounds: r,
        label: "OK",
    };
    assert!(b.activated(&event(0, true, 0), 99, 27, false));
    assert!(!b.activated(&event(0, true, 0), 100, 27, false));
    assert!(b.activated(&event(40, false, 0), 0, 0, true));
    let mut c = CheckBox {
        bounds: r,
        checked: false,
    };
    assert!(c.update(&event(44, false, 0), 0, 0, true));
    assert!(c.checked);
}

#[test]
fn combo_selection_and_cancel() {
    let mut c = ComboBox {
        bounds: Rect::new(0, 0, 100, 28),
        options: &["A", "B", "C"],
        selected: 0,
        open: false,
        highlight: 0,
        viewport: Rect::new(0, 0, 640, 480),
    };
    c.update(&event(40, false, 0), 0, 0, true);
    assert!(c.open);
    c.update(&event(82, false, 0), 0, 0, true);
    assert_eq!(c.highlight, 2);
    c.update(&event(41, false, 0), 0, 0, true);
    assert_eq!(c.selected, 0);
    assert!(!c.open);
    c.update(&event(0, true, 0), 1, 1, false);
    c.update(&event(0, true, 0), 1, 55, false);
    assert_eq!(c.selected, 1);
    assert!(!c.open);
}

#[test]
fn list_scroll_and_sidebar() {
    let mut l = ListBox {
        bounds: Rect::new(0, 0, 100, 52),
        items: &["A", "B", "C"],
        selected: 0,
        offset: 0,
    };
    for _ in 0..3 {
        l.update(&event(81, false, 0), 0, 0, true);
    }
    assert_eq!((l.selected, l.offset), (2, 1));
    assert_eq!(l.hit(1, 1), Some(1));
    let s = Sidebar {
        bounds: Rect::new(0, 42, 100, 200),
        labels: &["A", "B"],
    };
    assert_eq!(s.hit(8, 49), None);
    assert_eq!(s.hit(8, 50), Some(0));
}

#[test]
fn scroll_and_progress_limits() {
    let mut s = ScrollBar {
        bounds: Rect::new(0, 0, 12, 100),
        total: 100,
        visible: 20,
        offset: 80,
        drag: None,
    };
    assert_eq!(s.thumb().y, 80);
    s.update(&event(0, false, -120), 1, 1);
    assert_eq!(s.offset, 80);
    s.update(&event(0, true, 0), 1, 1);
    assert_eq!(s.offset, 60);
    let p = ProgressBar {
        bounds: Rect::new(0, 0, 100, 10),
        value: u64::MAX,
        max: 10,
    };
    assert_eq!(p.filled_width(), 100);
}

#[test]
fn text_edit_capacity() {
    let mut t = TextBox::<3>::new(Rect::new(0, 0, 100, 28));
    assert!(t.insert(b'A'));
    t.update(&event(5, false, 0), true);
    t.update(&event(80, false, 0), true);
    assert!(t.insert(b'X'));
    assert_eq!(t.text(), "AXb");
    assert!(!t.insert(b'Z'));
    t.update(&event(42, false, 0), true);
    assert_eq!(t.text(), "Ab");
    t.update(&event(76, false, 0), true);
    assert_eq!(t.text(), "A");
    assert!(!t.insert(0));
}

#[test]
fn drag_scrollbar_outside() {
    let mut s = ScrollBar {
        bounds: Rect::new(0, 0, 12, 100),
        total: 100,
        visible: 20,
        offset: 0,
        drag: None,
    };
    s.update(&event(0, true, 0), 5, 5);
    let mut e = event(0, false, 0);
    e.down = true;
    assert!(s.update(&e, 200, 200));
    assert_eq!(s.offset, 80);
    e.down = false;
    s.update(&e, 200, 200);
    assert_eq!(s.drag, None);
}

#[test]
fn popup_flips_and_clamps() {
    let c = ComboBox {
        bounds: Rect::new(90, 80, 40, 20),
        options: &["A", "B"],
        selected: 0,
        open: true,
        highlight: 0,
        viewport: Rect::new(0, 0, 100, 100),
    };
    let r = c.popup_bounds();
    assert_eq!((r.x, r.y, r.w, r.h), (60, 28, 40, 52));
    assert_eq!(c.hit(65, 55), Some(1));
}

#[test]
fn text_shift_selection_replacement() {
    let mut t = TextBox::<3>::new(Rect::new(0, 0, 100, 28));
    let mut e = event(4, false, 0);
    e.shift = true;
    t.update(&e, true);
    t.insert(b'b');
    t.insert(b'c');
    e.key = 80;
    t.update(&e, true);
    t.update(&e, true);
    assert_eq!(t.selection(), 1..3);
    e.key = 29;
    t.update(&e, true);
    assert_eq!(t.text(), "AZ");
    e.ctrl = true;
    e.shift = false;
    e.key = 4;
    t.update(&e, true);
    assert_eq!(t.selection(), 0..2);
    e.ctrl = false;
    e.key = 42;
    t.update(&e, true);
    assert_eq!(t.text(), "");
}

#[test]
fn focus_skips_unavailable_controls() {
    let mut f = kccioi_ui::Focus::new(0);
    f.advance(&[0, 3, 4], false);
    assert_eq!(f.current(), 3);
    f.advance(&[0, 3, 4], true);
    f.advance(&[0, 3, 4], true);
    assert_eq!(f.current(), 4);
    f.set(2);
    f.advance(&[0, 3, 4], false);
    assert_eq!(f.current(), 0);
}

#[test]
fn confirmation_defaults_to_cancel() {
    let mut d = ConfirmDialog::new(Rect::new(0, 0, 640, 480));
    assert_eq!(d.update(&event(40, false, 0), 0, 0), DialogResult::Cancel);
    assert_eq!(d.update(&event(0, true, 0), 0, 0), DialogResult::Pending);
    d.update(&event(43, false, 0), 0, 0);
    assert_eq!(d.update(&event(40, false, 0), 0, 0), DialogResult::Confirm);
    assert_eq!(d.update(&event(41, false, 0), 0, 0), DialogResult::Cancel);
}

#[test]
fn animation_eases_and_reverses() {
    use kccioi_ui::Animation;

    let mut a = Animation::new();
    let start = 100;
    let end = start + Animation::DURATION;
    let quarter = Animation::DURATION / 4;
    a.set(true, start);
    assert_eq!(a.value(start), 0);
    assert!(a.active(start));
    let early = a.value(start + quarter);
    let halfway = a.value(start + 2 * quarter);
    let late = a.value(start + 3 * quarter);
    // Ease-out advances faster than linear at first, then slows down.
    assert!(early > 256 && early < halfway && halfway < late && late < 1024);
    assert!(halfway - early < early);
    assert!(late - halfway < halfway - early);
    assert_eq!(a.value(end), 1024);
    assert!(a.active(end - 1));
    assert!(!a.active(end));

    a.set(false, end);
    let reverse_at = end + 2 * quarter;
    let mid = a.value(reverse_at);
    assert!(mid > 0 && mid < 512);
    a.set(true, reverse_at);
    assert_eq!(a.value(reverse_at), mid);
    assert_eq!(a.value(reverse_at + Animation::DURATION), 1024);
}

#[test]
fn popup_animation_anchors_to_field() {
    let mut c = ComboBox {
        bounds: Rect::new(10, 10, 40, 20),
        options: &["A", "B"],
        selected: 0,
        open: true,
        highlight: 0,
        viewport: Rect::new(0, 0, 100, 100),
    };
    let r = c.visible_bounds(512);
    assert_eq!((r.y, r.h), (30, 26));
    c.bounds.y = 80;
    let r = c.visible_bounds(512);
    assert_eq!((r.y, r.h), (54, 26));
    assert_eq!(c.visible_bounds(0).h, 0);
}

#[test]
fn damage_union_covers_old_and_new_popup() {
    let old = Rect::new(426, 134, 194, 104);
    let new = Rect::new(426, 134, 194, 26);
    let r = old.union(new);
    assert_eq!((r.x, r.y, r.w, r.h), (426, 134, 194, 104));
    let r = Rect::new(0, 0, 0, 0).union(new);
    assert_eq!((r.x, r.y, r.w, r.h), (426, 134, 194, 26));
}
