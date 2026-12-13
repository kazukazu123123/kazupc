#![cfg(windows)]

#[path = "../crates/kazupc/src/menu_capture.rs"]
mod menu_capture;

use std::ptr::null_mut;
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::{
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

// Observe forwarded messages without starting a modal menu loop.
unsafe extern "system" fn observe(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if matches!(msg, WM_SYSCOMMAND | WM_SYSKEYDOWN | WM_SYSKEYUP) {
        return 42;
    }
    // SAFETY: These are the original arguments supplied by Windows.
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

#[test]
fn capture_keeps_the_menu_and_filters_only_keyboard_activation() {
    // SAFETY: The test creates, uses and destroys its own hidden window
    // on this thread. The window owns its attached menu.
    unsafe {
        let menu = CreateMenu();
        assert!(!menu.is_null());
        assert_ne!(AppendMenuW(menu, MF_STRING, 1, w!("&Machine")), 0);
        let hwnd = CreateWindowExW(
            0,
            w!("STATIC"),
            w!("KazuPC test"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            640,
            480,
            null_mut(),
            menu,
            null_mut(),
            null_mut(),
        );
        assert!(!hwnd.is_null());
        assert_ne!(SetWindowSubclass(hwnd, Some(observe), 1, 0), 0);
        let send = |msg, wp: u32, lp| SendMessageW(hwnd, msg, wp as usize, lp);
        let mut before = std::mem::zeroed();
        assert_ne!(GetClientRect(hwnd, &mut before), 0);
        for _ in 0..2 {
            assert_eq!(send(WM_SYSCOMMAND, SC_KEYMENU, 0), 42);
            assert!(menu_capture::set_captured(hwnd, true));
            assert_eq!(GetMenu(hwnd), menu);
            let mut during = std::mem::zeroed();
            assert_ne!(GetClientRect(hwnd, &mut during), 0);
            assert_eq!((during.right, during.bottom), (before.right, before.bottom));
            assert_eq!(send(WM_SYSCOMMAND, SC_KEYMENU, 0), 0);
            assert_eq!(send(WM_SYSCOMMAND, SC_KEYMENU | 3, 'm' as isize), 0);
            assert_eq!(send(WM_SYSCOMMAND, SC_MOUSEMENU, 0), 42);
            assert_eq!(send(WM_SYSCOMMAND, SC_CLOSE, 0), 42);
            assert_eq!(send(WM_SYSKEYDOWN, 0x12, 0), 42);
            assert_eq!(send(WM_SYSKEYUP, 0x12, 0), 42);
            assert!(menu_capture::set_captured(hwnd, false));
            assert_eq!(GetMenu(hwnd), menu);
            assert_eq!(send(WM_SYSCOMMAND, SC_KEYMENU, 0), 42);
        }
        assert_ne!(DestroyWindow(hwnd), 0);
    }
}
