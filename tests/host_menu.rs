#[path = "../crates/kazupc/src/host_menu.rs"]
mod host_menu;

use host_menu::{Action, BAR_HEIGHT, Layout, Menu, Page, ROW_HEIGHT, rows};

#[test]
fn retina_hit_testing_uses_the_painted_bounds() {
    let layout = Layout {
        width: 640,
        scale: 2,
    };
    assert_eq!(layout.tab_at(151.9, 47.9), Some(Page::Machine));
    assert_eq!(layout.tab_at(152.0, 47.9), Some(Page::Disk));
    assert_eq!(layout.tab_at(152.0, 48.0), None);
    assert_eq!(layout.panel(Page::Disk), (120, 520));
    assert_eq!(layout.row_at(Page::Disk, 2, 119.9, 48.0), None);
    assert_eq!(layout.row_at(Page::Disk, 2, 120.0, 48.0), Some(0));
    assert_eq!(layout.row_at(Page::Disk, 2, 639.9, 92.0), Some(1));
    assert_eq!(layout.row_at(Page::Disk, 2, 640.0, 92.0), None);
}

#[test]
fn keyboard_selection_skips_status_and_unavailable_eject() {
    let page = Page::Drive(3);
    let entries = rows(page, true, |_| ("Not Connected".into(), false));
    let mut menu = Menu::default();
    menu.open(page, entries, true);
    assert_eq!(menu.action(), Some(Action::Open(Page::Disks)));
    menu.move_selection(1);
    assert_eq!(menu.action(), Some(Action::InsertDisk(3)));
    menu.move_selection(1);
    assert_eq!(menu.action(), Some(Action::Open(Page::Disks)));
    menu.select(Some(3));
    assert_eq!(menu.action(), None);
    assert_eq!(page.parent(), Some(Page::Disks));
}

#[test]
fn disk_panel_can_select_the_last_slot() {
    let entries = rows(Page::Disks, true, |_| unreachable!());
    let count = entries.len();
    let layout = Layout {
        width: 320,
        scale: 1,
    };
    assert_eq!(count as u32 * ROW_HEIGHT, host_menu::PANEL_HEIGHT);
    let last_row_y = BAR_HEIGHT + host_menu::PANEL_HEIGHT - ROW_HEIGHT;
    let (left, _) = layout.panel(Page::Disks);
    let mut menu = Menu::default();
    menu.open(Page::Disks, entries, false);
    menu.select(layout.row_at(Page::Disks, count, left.into(), last_row_y.into()));
    assert_eq!(
        menu.action(),
        Some(Action::Open(Page::Drive(kazupc::MAX_DISKS - 1)))
    );
}
