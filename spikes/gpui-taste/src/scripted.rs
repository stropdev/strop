//! Controlled Win32 input-message test, not a physical keyboard or a real IME.
//! No SendInput, desktop-wide keystrokes or language installation.
use gpui::{App, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ptr::null_mut;
use windows_sys::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*};

pub fn start(w: &Window) {
    let RawWindowHandle::Win32(h) = HasWindowHandle::window_handle(w).unwrap().as_raw() else {
        return;
    };
    let mut original = [0u8; 256];
    // Buffers are live for the calls. The optional UK test loads the stock UK layout
    // for the probe, restores the previous HKL and unloads any new handle.
    unsafe {
        assert_ne!(GetKeyboardState(original.as_mut_ptr()), 0);
        let initial = GetKeyboardLayout(0);
        let n = GetKeyboardLayoutList(0, null_mut());
        let mut layouts = vec![null_mut(); n as usize];
        GetKeyboardLayoutList(n, layouts.as_mut_ptr());
        println!("script layouts {layouts:x?}");
        let mut unload = 0;
        if std::env::args().any(|a| a == "--uk") {
            let id: Vec<u16> = "00000809\0".encode_utf16().collect();
            let uk = LoadKeyboardLayoutW(id.as_ptr(), 0);
            if uk.is_null() {
                println!("UK layout unavailable")
            } else {
                ActivateKeyboardLayout(uk, 0);
                if !layouts.contains(&uk) {
                    unload = uk as usize;
                }
            }
        }
        println!("script active layout {:p}", GetKeyboardLayout(0));
        w.on_next_frame(move |w, cx| {
            step(w, cx, h.hwnd.get(), 0, original, (initial as usize, unload))
        });
    }
}
fn step(
    w: &Window,
    _: &mut App,
    hwnd: isize,
    i: usize,
    original: [u8; 256],
    layouts: (usize, usize),
) {
    let cases: &[(&str, u16, u32, isize, &[u16])] = &[
        (
            "shift-down",
            VK_SHIFT,
            WM_KEYDOWN,
            0,
            &[VK_SHIFT, VK_LSHIFT],
        ),
        ("shift-up", VK_SHIFT, WM_KEYUP, 0, &[]),
        ("a-down", 0x41, WM_KEYDOWN, 0, &[]),
        ("a-repeat", 0x41, WM_KEYDOWN, 1 << 30, &[]),
        ("a-up", 0x41, WM_KEYUP, 0, &[]),
        (
            "UK AltGr modifier",
            VK_RMENU,
            WM_KEYDOWN,
            1 << 24,
            &[VK_CONTROL, VK_LCONTROL, VK_MENU, VK_RMENU],
        ),
        (
            "UK AltGr+4",
            0x34,
            WM_KEYDOWN,
            0,
            &[VK_CONTROL, VK_LCONTROL, VK_MENU, VK_RMENU],
        ),
        (
            "UK AltGr+4 release",
            0x34,
            WM_KEYUP,
            0,
            &[VK_CONTROL, VK_LCONTROL, VK_MENU, VK_RMENU],
        ),
        ("AltGr release", VK_RMENU, WM_KEYUP, 1 << 24, &[]),
        (
            "synthetic IME cancel, no active composition",
            0,
            WM_IME_COMPOSITION,
            0,
            &[],
        ),
    ];
    // hwnd belongs to this window; never post to the foreground window or another process.
    // SetKeyboardState only sets the calling thread's table. Restore before finishing.
    unsafe {
        if i == cases.len() {
            SetKeyboardState(original.as_ptr());
            ActivateKeyboardLayout(layouts.0 as HKL, 0);
            if layouts.1 != 0 {
                println!(
                    "script unloaded UK={}",
                    UnloadKeyboardLayout(layouts.1 as HKL) != 0
                );
            }
            println!("script done");
            return;
        }
        let (label, vk, msg, flags, held) = cases[i];
        println!("script {label}");
        let mut state = [0u8; 256];
        for &key in held {
            state[key as usize] = 0x80;
        }
        assert_ne!(SetKeyboardState(state.as_ptr()), 0);
        let param = if msg == WM_IME_COMPOSITION {
            0
        } else {
            (MapVirtualKeyW(vk.into(), MAPVK_VK_TO_VSC) as isize) << 16
                | flags
                | 1
                | if msg == WM_KEYUP { 3 << 30 } else { 0 }
        };
        assert_ne!(PostMessageW(hwnd as _, msg, vk as usize, param), 0);
    }
    w.on_next_frame(move |w, cx| step(w, cx, hwnd, i + 1, original, layouts));
}
