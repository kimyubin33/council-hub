//! Read only the foreground window geometry. No titles, images, or
//! handles cross this small platform boundary.
#[cfg(windows)]
pub fn full_screen() -> bool {
    use windows_sys::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        },
        UI::{
            Shell::{
                QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
            },
            WindowsAndMessaging::{GetClientRect, GetForegroundWindow, GetShellWindow, IsIconic},
        },
    };
    let mut state = 0;
    let mut client = RECT::default();
    let mut screen = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: user32 owns the borrowed handles. All out-parameters refer
    // to initialized, writable stack values and failures are checked.
    unsafe {
        if SHQueryUserNotificationState(&mut state) >= 0
            && matches!(state, QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
        {
            return true;
        }
        let hwnd = GetForegroundWindow();
        if hwnd.is_null()
            || hwnd == GetShellWindow()
            || IsIconic(hwnd) != 0
            || GetClientRect(hwnd, &mut client) == 0
        {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if monitor.is_null() || GetMonitorInfoW(monitor, &mut screen) == 0 {
            return false;
        }
    }
    let r = screen.rcMonitor;
    client.right - client.left >= r.right - r.left && client.bottom - client.top >= r.bottom - r.top
}

#[cfg(target_os = "macos")]
pub fn full_screen() -> bool {
    use std::ffi::c_void;
    type Ref = *const c_void;
    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGWindowListCopyWindowInfo(options: u32, relative: u32) -> Ref;
        fn CGMainDisplayID() -> u32;
        fn CGDisplayBounds(display: u32) -> Rect;
        fn CGRectMakeWithDictionaryRepresentation(value: Ref, rect: *mut Rect) -> bool;
        static kCGWindowBounds: Ref;
        static kCGWindowLayer: Ref;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFArrayGetCount(a: Ref) -> isize;
        fn CFArrayGetValueAtIndex(a: Ref, index: isize) -> Ref;
        fn CFDictionaryGetValue(d: Ref, key: Ref) -> Ref;
        fn CFNumberGetValue(n: Ref, kind: isize, value: *mut i32) -> bool;
        fn CFRelease(r: Ref);
    }
    // SAFETY: the copied array owns the dictionaries and their values.
    // None of the borrowed references escape the scope before CFRelease.
    unsafe {
        let all = CGWindowListCopyWindowInfo(1 | 16, 0); // on-screen, exclude desktop elements
        if all.is_null() {
            return false;
        }
        let display = CGDisplayBounds(CGMainDisplayID());
        let mut result = false;
        for i in 0..CFArrayGetCount(all) {
            let d = CFArrayGetValueAtIndex(all, i);
            let layer = CFDictionaryGetValue(d, kCGWindowLayer);
            let mut number = 0;
            if layer.is_null() || !CFNumberGetValue(layer, 3, &mut number) || number != 0 {
                continue;
            }
            let bounds = CFDictionaryGetValue(d, kCGWindowBounds);
            let mut r = Rect::default();
            if bounds.is_null() || !CGRectMakeWithDictionaryRepresentation(bounds, &mut r) {
                continue;
            }
            if r.x >= display.width
                || r.y >= display.height
                || r.x + r.width <= 0.
                || r.y + r.height <= 0.
            {
                continue;
            }
            result = r.x <= 0.
                && r.y <= 0.
                && r.x + r.width >= display.width
                && r.y + r.height >= display.height;
            break;
        }
        CFRelease(all);
        result
    }
}
#[cfg(not(any(windows, target_os = "macos")))]
pub fn full_screen() -> bool {
    false
}
