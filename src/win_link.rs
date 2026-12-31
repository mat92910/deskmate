//! Windows: which windows and monitors there are, and talking to a copy that's already running (through
//! the hidden window of its tray icon, see `win_tray`).

use crate::link::{Pt, Screen, Snapshot, Win};
use std::mem::size_of;
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT, TRUE};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The hidden window behind the tray icon is of this kind.
pub const CLASS: &str = "DeskmateTray";
pub const ASK_QUIT: usize = 1;
pub const ASK_TOGGLE: usize = 2;
pub const ASK_SIZE: usize = 3;
pub const ASK_AVATAR: usize = 4;
pub const ASK_UPDATE: usize = 5;

/// Text as Windows wants it, with a zero at the end.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn running() -> Option<HWND> {
    // SAFETY: the name outlives the call
    let w = unsafe { FindWindowW(wide(CLASS).as_ptr(), std::ptr::null()) };
    (!w.is_null()).then_some(w)
}

fn ask(what: usize, data: &[u8]) -> bool {
    let Some(w) = running() else { return false };
    let c = COPYDATASTRUCT { dwData: what, cbData: data.len() as u32, lpData: data.as_ptr() as *mut _ };
    let mut answer = 0usize;
    // SAFETY: Windows copies the data across before this returns
    unsafe { SendMessageTimeoutW(w, WM_COPYDATA, 0, &c as *const _ as LPARAM, SMTO_ABORTIFHUNG, 3000, &mut answer) != 0 && answer != 0 }
}

/// Ask a running instance to hide or come back. Returns true if one answered.
pub fn send_toggle() -> bool {
    ask(ASK_TOGGLE, &[])
}
/// Ask a running instance to change her size (height in px; 0 bigger, -1 smaller).
pub fn send_size(px: i32) -> bool {
    ask(ASK_SIZE, &px.to_le_bytes())
}
/// Ask a running instance to change into another avatar (a .vrm file). True if one answered.
pub fn send_avatar(path: &str) -> bool {
    ask(ASK_AVATAR, path.as_bytes())
}
/// Is there a running instance?
pub fn is_running() -> bool {
    running().is_some()
}
/// Ask a running instance to update. True if one answered that it will.
pub fn send_update() -> bool {
    ask(ASK_UPDATE, &[])
}
/// Ask a running instance to quit. Returns true if one answered.
pub fn send_quit() -> bool {
    ask(ASK_QUIT, &[])
}

fn class_of(w: HWND) -> String {
    let mut b = [0u16; 128];
    // SAFETY: it's told how much room there is
    let n = unsafe { GetClassNameW(w, b.as_mut_ptr(), b.len() as i32) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

unsafe extern "system" fn each_monitor(m: HMONITOR, _: HDC, _: *mut RECT, to: LPARAM) -> BOOL {
    let out = &mut *(to as *mut Vec<Screen>);
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if GetMonitorInfoW(m, &mut i) != 0 {
        let (r, a) = (i.rcMonitor, i.rcWork);
        let f = |x: i32| x as f64;
        let s = Screen { name: String::new(), x: f(r.left), y: f(r.top), w: f(r.right - r.left), h: f(r.bottom - r.top), ax: f(a.left), ay: f(a.top), aw: f(a.right - a.left), ah: f(a.bottom - a.top) };
        // (the main one first: that's where she appears)
        if i.dwFlags & MONITORINFOF_PRIMARY != 0 { out.insert(0, s) } else { out.push(s) }
    }
    TRUE
}

struct Seen {
    screens: Vec<Screen>,
    windows: Vec<Win>,
    me: u32,
}

/// Windows shows these all the time; nobody would call them windows.
const FURNITURE: [&str; 6] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "Windows.UI.Core.CoreWindow", "XamlExplorerHostIslandWindow"];

unsafe extern "system" fn each_window(w: HWND, to: LPARAM) -> BOOL {
    let s = &mut *(to as *mut Seen);
    // (from the front to the back)
    let z = -(s.windows.len() as i32);
    if IsWindowVisible(w) == 0 || IsIconic(w) != 0 {
        return TRUE;
    }
    let mut pid = 0;
    GetWindowThreadProcessId(w, &mut pid);
    let ex = GetWindowLongW(w, GWL_EXSTYLE) as u32;
    if pid == s.me || ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT) != 0 {
        return TRUE;
    }
    // on another desktop, or a sleeping app that only says it's there
    let mut cloaked = 0u32;
    DwmGetWindowAttribute(w, DWMWA_CLOAKED as u32, &mut cloaked as *mut _ as *mut _, 4);
    if cloaked != 0 {
        return TRUE;
    }
    let cls = class_of(w);
    if FURNITURE.contains(&cls.as_str()) {
        return TRUE;
    }
    // as it looks, without the invisible border around it
    let mut r = RECT::default();
    if DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS as u32, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32) != 0 || r.right <= r.left {
        GetWindowRect(w, &mut r);
    }
    let (x, y, ww, h) = (r.left as f64, r.top as f64, (r.right - r.left) as f64, (r.bottom - r.top) as f64);
    if ww <= 0.0 || h <= 0.0 {
        return TRUE;
    }
    // over a whole monitor and without a title bar: a game or a film (a maximized window has one, and
    // leaves the taskbar free)
    let covers = s.screens.iter().any(|m| x <= m.x && y <= m.y && x + ww >= m.x + m.w && y + h >= m.y + m.h);
    let full = covers && GetWindowLongW(w, GWL_STYLE) as u32 & WS_CAPTION != WS_CAPTION;
    s.windows.push(Win { id: format!("{:x}", w as usize), x, y, w: ww, h, z, normal: true, min: false, full, desk: true, cls });
    TRUE
}

pub fn mouse() -> Option<(f64, f64)> {
    let mut p = POINT::default();
    // SAFETY: a place to write to
    (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x as f64, p.y as f64))
}

/// Everything as it is right now.
pub fn look() -> Snapshot {
    let mut s = Seen { screens: Vec::new(), windows: Vec::new(), me: 0 };
    // SAFETY: both only call back while they run, with the place they're given
    unsafe {
        s.me = GetCurrentProcessId();
        EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(each_monitor), &mut s.screens as *mut _ as LPARAM);
        EnumWindows(Some(each_window), &mut s as *mut _ as LPARAM);
    }
    Snapshot { windows: s.windows, screens: s.screens, area: None, cursor: mouse().map(|(x, y)| Pt { x, y }) }
}
