// Windows notifications while the launcher is open: a tray icon (added on the first message, removed on exit)
// whose balloon Windows 10/11 shows as a normal notification.
#[cfg(windows)]
mod imp {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{LoadIconW, IDI_APPLICATION};

    static ADDED: AtomicBool = AtomicBool::new(false);

    fn put(dst: &mut [u16], s: &str) {
        let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
        dst[..w.len()].copy_from_slice(&w);
        dst[w.len()] = 0;
    }

    fn data(hwnd: isize) -> NOTIFYICONDATAW {
        let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = hwnd as _;
        d.uID = 1;
        d
    }

    pub fn show(hwnd: isize, title: &str, text: &str) {
        let mut d = data(hwnd);
        d.uFlags = NIF_INFO | NIF_ICON | NIF_TIP;
        d.hIcon = unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) };
        put(&mut d.szTip, "MISERY");
        put(&mut d.szInfoTitle, title);
        put(&mut d.szInfo, text);
        d.dwInfoFlags = NIIF_INFO;
        let first = !ADDED.swap(true, Ordering::SeqCst);
        unsafe { Shell_NotifyIconW(if first { NIM_ADD } else { NIM_MODIFY }, &d) };
    }

    pub fn remove(hwnd: isize) {
        if ADDED.swap(false, Ordering::SeqCst) {
            let d = data(hwnd);
            unsafe { Shell_NotifyIconW(NIM_DELETE, &d) };
        }
    }
}

#[cfg(windows)]
pub use imp::{remove, show};
#[cfg(not(windows))]
pub fn show(_: isize, _: &str, _: &str) {}
#[cfg(not(windows))]
pub fn remove(_: isize) {}

/// text on the Windows clipboard, read by the launcher itself: navigator.clipboard.readText() in the page made
/// WebView2 ask "allow pasting?" every time
#[cfg(windows)]
pub fn clipboard_text() -> String {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 { return String::new() }
        let mut out = String::new();
        let h = GetClipboardData(CF_UNICODETEXT);
        if !h.is_null() {
            let p = GlobalLock(h as _) as *const u16;
            if !p.is_null() {
                let mut n = 0;
                while *p.add(n) != 0 && n < 1 << 20 { n += 1 }
                out = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                GlobalUnlock(h as _);
            }
        }
        CloseClipboard();
        out
    }
}
#[cfg(not(windows))]
pub fn clipboard_text() -> String { String::new() }
