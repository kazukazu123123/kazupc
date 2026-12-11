use kccioi_ui::effects::{box_blur, darken_pixel};

#[test]
fn constant_image_is_unchanged_by_blur() {
    let src = [0x336699u32; 64];
    let mut dst = [0u32; 64];
    box_blur(&src, &mut dst, 8, 8, 3);
    assert_eq!(dst, src);
}

#[test]
fn impulse_spreads_and_conserves_roughly() {
    let mut src = [0u32; 81];
    src[40] = 0xffffff;
    let mut dst = [0u32; 81];
    box_blur(&src, &mut dst, 9, 9, 1);
    // Center and its neighbours get a share; far corners stay 0.
    assert!(dst[40] > 0 && dst[40] < 0xffffff);
    assert!(dst[39] > 0 && dst[31] > 0);
    assert_eq!(dst[0], 0);
    let total: u32 = dst.iter().map(|c| c & 0xff).sum();
    assert!((200..=255).contains(&total), "total {total}");
}

#[test]
fn edges_do_not_darken() {
    // A white top row over black: the top edge must stay
    // brighter than the row below it (clamped sampling).
    let mut src = [0u32; 16];
    src[..4].fill(0xffffff);
    let mut dst = [0u32; 16];
    box_blur(&src, &mut dst, 4, 4, 1);
    assert!(dst[0] & 0xff > dst[4] & 0xff);
    assert!(dst[0] & 0xff >= 128);
}

#[test]
fn darken_scales_channels() {
    assert_eq!(darken_pixel(0xffffff), 0xbfbfbf);
    assert_eq!(darken_pixel(0x000000), 0);
    assert_eq!(darken_pixel(0x804020), 0x603018);
}
