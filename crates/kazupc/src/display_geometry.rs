use winit::dpi::{LogicalSize, PhysicalSize};

/// Convert the guest area to backing pixels and add the status bar,
/// whose bitmap font has already been sized at an integer scale.
pub(super) fn display_inner_size(
    (width, height): (u32, u32),
    guest_scale: f64,
    status_height: u32,
) -> PhysicalSize<u32> {
    let mut size = LogicalSize::new(width, height).to_physical(guest_scale);
    size.height += status_height;
    size
}
