//! Exercise GPUI's real HWND DPI/resize path without changing workstation settings.
use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};

pub fn change(w: &Window, dpi: u16) {
    let RawWindowHandle::Win32(h) = HasWindowHandle::window_handle(w).unwrap().as_raw() else {
        return;
    };
    let id = h.hwnd.get();
    // Dispatch from outside GPUI's draw, so the window isn't already borrowed. The
    // suggested RECT is in this same process and lives until SendMessageW returns.
    std::thread::spawn(move || unsafe {
        let hwnd = id as _;
        let mut r = RECT::default();
        assert_ne!(GetWindowRect(hwnd, &mut r), 0);
        let xy = usize::from(dpi) * 0x10001;
        SendMessageW(hwnd, WM_DPICHANGED, xy, (&r as *const RECT) as isize);
        // Our suggested rect is unchanged: SetWindowPos need not send WM_SIZE.
        assert_ne!(GetClientRect(hwnd, &mut r), 0);
        SendMessageW(
            hwnd,
            WM_SIZE,
            SIZE_RESTORED as usize,
            (r.right | r.bottom << 16) as isize,
        );
        PostMessageW(hwnd, WM_KEYDOWN, VK_F6_VALUE, 1);
        PostMessageW(hwnd, WM_KEYUP, VK_F6_VALUE, (3 << 30) | 1);
    });
}
const VK_F6_VALUE: usize = 0x75;
