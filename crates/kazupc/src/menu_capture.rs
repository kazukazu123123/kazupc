//! Keep the native menu attached, but prevent keyboard activation while
//! the guest owns the mouse. Key messages still reach winit and the guest.
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{SC_KEYMENU, WM_SYSCOMMAND},
    },
};

unsafe extern "system" fn filter(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // Windows reserves the low four bits of a system command.
    if message == WM_SYSCOMMAND && wparam & 0xfff0 == SC_KEYMENU as usize {
        return 0;
    }
    // SAFETY: Forward the original callback arguments to the next handler.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

/// # Safety
/// The caller must own the live window on the current UI thread.
pub unsafe fn set_captured(hwnd: HWND, captured: bool) -> bool {
    // SAFETY: The callback holds no app pointers. Its address and the
    // subclass ID together identify this filter for the given window.
    unsafe {
        if captured {
            SetWindowSubclass(hwnd, Some(filter), 1, 0) != 0
        } else {
            RemoveWindowSubclass(hwnd, Some(filter), 1) != 0
        }
    }
}
