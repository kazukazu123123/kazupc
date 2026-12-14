#[path = "../crates/kazupc/src/display_geometry.rs"]
mod display_geometry;

use display_geometry::display_inner_size;
use winit::dpi::PhysicalSize;

#[test]
fn retina_primary_window_keeps_the_guest_area_at_its_logical_size() {
    assert_eq!(
        display_inner_size((640, 480), 2.0, 44),
        PhysicalSize::new(1280, 1004)
    );
    assert_eq!(
        display_inner_size((640, 480), 1.0, 22),
        PhysicalSize::new(640, 502)
    );
}

#[test]
fn retina_secondary_window_follows_guest_mode_without_a_status_bar() {
    assert_eq!(
        display_inner_size((800, 600), 2.0, 0),
        PhysicalSize::new(1600, 1200)
    );
}

#[test]
fn physical_pixel_guest_area_can_use_a_scaled_status_bar() {
    assert_eq!(
        display_inner_size((640, 480), 1.0, 44),
        PhysicalSize::new(640, 524)
    );
}
