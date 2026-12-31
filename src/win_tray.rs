//! The icon in the notification area of the Windows taskbar, with the same menu as on Linux. It has a
//! thread of its own, because Windows holds up whoever opens a menu until it's closed again.

use crate::link::{Msg, Resize, Sender};
use crate::status::{icon_image, same_file, stats_text, status_line, Stats, RATES, SIZES};
use crate::kwin::{wide, ASK_AVATAR, ASK_QUIT, ASK_SIZE, ASK_TOGGLE, ASK_UPDATE, CLASS};
pub use crate::status::Shared;
use std::cell::RefCell;
use std::mem::size_of;
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_NONE, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const ICON_SAYS: u32 = WM_APP + 1;
const TOGGLE: usize = 1;
const STATS: usize = 2;
const QUIT: usize = 3;
const UPDATE: usize = 4;
const BIGGER: usize = 36;
const SMALLER: usize = 37;
const EASE: usize = 47;
const ICON_SAME: usize = 51;
const AVATARS: usize = 100;
/// the same avatars, to choose the icon from
const ICONS: usize = 10_000;

struct Tray {
    tx: Sender<Msg>,
    shared: Shared,
    icon: HICON,
    identity: Option<u32>,
    /// Windows says this when its taskbar has started again and has forgotten the icon
    taskbar: u32,
    offered: Vec<PathBuf>,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

pub fn start(tx: Sender<Msg>, shared: Shared) {
    std::thread::spawn(move || run(tx, shared));
}

fn copy_to(to: &mut [u16], s: &str) {
    let n = to.len() - 1;
    // (never half a letter)
    let mut b = Vec::new();
    for c in s.chars() {
        let mut two = [0; 2];
        let e = c.encode_utf16(&mut two);
        if b.len() + e.len() > n {
            break;
        }
        b.extend_from_slice(e);
    }
    to[..b.len()].copy_from_slice(&b);
    to[b.len()] = 0;
}

fn icon_for(s: &Stats) -> HICON {
    let Some(img) = icon_image(s) else { return null_mut() };
    // SAFETY: plain questions, and bitmaps made from as many bytes as they hold
    unsafe {
        let n = GetSystemMetrics(SM_CXSMICON).clamp(16, 64) as u32;
        let im = img.resize_exact(n, n, image::imageops::FilterType::Lanczos3).to_rgba8();
        let bgra: Vec<u8> = im.pixels().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        let mask = vec![0u8; (n.div_ceil(16) * 2 * n) as usize];
        let (c, m) = (CreateBitmap(n as i32, n as i32, 1, 32, bgra.as_ptr() as *const _), CreateBitmap(n as i32, n as i32, 1, 1, mask.as_ptr() as *const _));
        let icon = CreateIconIndirect(&ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: m, hbmColor: c });
        DeleteObject(c);
        DeleteObject(m);
        icon
    }
}

fn data(w: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: w, uID: 1, uCallbackMessage: ICON_SAYS, ..Default::default() }
}

/// Bring the icon and what it says up to date. `anew`: put it there first.
fn refresh(w: HWND, t: &mut Tray, anew: bool) {
    let s = {
        let mut g = t.shared.lock().unwrap();
        let s = g.clone();
        g.notice = None;
        s
    };
    let mut d = data(w);
    d.uFlags = NIF_TIP | NIF_MESSAGE | NIF_ICON;
    copy_to(&mut d.szTip, &format!("{}\n{}", s.name, status_line(&s)));
    let old = t.icon;
    let new_face = t.identity != Some(s.identity) || t.icon.is_null();
    if new_face {
        t.icon = icon_for(&s);
        t.identity = Some(s.identity);
    }
    d.hIcon = t.icon;
    if let Some(n) = &s.notice {
        d.uFlags |= NIF_INFO;
        d.dwInfoFlags = NIIF_NONE;
        copy_to(&mut d.szInfoTitle, "Deskmate");
        copy_to(&mut d.szInfo, n);
    }
    // SAFETY: the data is complete, and an icon is only thrown away once it's been replaced
    unsafe {
        if anew || Shell_NotifyIconW(NIM_MODIFY, &d) == 0 {
            Shell_NotifyIconW(NIM_ADD, &d);
        }
        if new_face && !old.is_null() {
            DestroyIcon(old);
        }
    }
}

/// The menu. Returns what was chosen (0: nothing).
fn menu(w: HWND, s: &Stats, avatars: &[PathBuf]) -> usize {
    // "&" would underline the letter after it
    let clean = |s: &str| wide(&s.replace('&', "&&"));
    // SAFETY: every text outlives the call it's given to; the menus are destroyed together at the end
    unsafe {
        let (m, who, face, size, fps) = (CreatePopupMenu(), CreatePopupMenu(), CreatePopupMenu(), CreatePopupMenu(), CreatePopupMenu());
        let add = |m: HMENU, id: usize, on: bool, text: &str| AppendMenuW(m, MF_STRING | if on { MF_CHECKED } else { 0 }, id, clean(text).as_ptr());
        let line = |m: HMENU| AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        for (i, p) in avatars.iter().enumerate() {
            add(who, AVATARS + i, same_file(p, &s.avatar), &crate::avatars::name(p));
        }
        add(face, ICON_SAME, s.icon.is_none(), "Same as avatar");
        line(face);
        for (i, p) in avatars.iter().enumerate() {
            add(face, ICONS + i, s.icon.as_ref().is_some_and(|x| same_file(p, x)), &crate::avatars::name(p));
        }
        for (id, name, px) in SIZES {
            add(size, id as usize, (s.height_px - px).abs() < 2.0, name);
        }
        line(size);
        add(size, BIGGER, false, "Bigger");
        add(size, SMALLER, false, "Smaller");
        for (id, n) in RATES {
            add(fps, id as usize, s.fps_target == n, &format!("{n} fps"));
        }
        line(fps);
        add(fps, EASE, s.ease, "30 fps during full-screen games");
        let update = |line_after: bool| {
            if let Some((text, on)) = s.update.label().filter(|_| s.update.on_top() == line_after) {
                AppendMenuW(m, MF_STRING | if on { 0 } else { MF_GRAYED }, UPDATE, clean(&text).as_ptr());
                if line_after {
                    line(m);
                }
            }
        };
        update(true);
        add(m, TOGGLE, false, &if s.hidden || s.leaving { format!("Bring {} back", s.name) } else { format!("Hide {}", s.name) });
        line(m);
        AppendMenuW(m, MF_POPUP, who as usize, wide("Avatar").as_ptr());
        AppendMenuW(m, MF_POPUP, face as usize, wide("Icon").as_ptr());
        AppendMenuW(m, MF_POPUP, size as usize, wide("Size").as_ptr());
        AppendMenuW(m, MF_POPUP, fps as usize, wide("FPS target").as_ptr());
        add(m, STATS, false, "Usage stats");
        update(false);
        line(m);
        add(m, QUIT, false, "Quit");
        let mut p = POINT::default();
        GetCursorPos(&mut p);
        // (or the menu wouldn't close when something else is clicked)
        SetForegroundWindow(w);
        let n = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, 0, w, std::ptr::null());
        PostMessageW(w, WM_NULL, 0, 0);
        DestroyMenu(m);
        n as usize
    }
}

fn show_stats(s: Stats) {
    std::thread::spawn(move || {
        let (t, c) = (wide(&stats_text(&s)), wide(&format!("{} — usage stats", s.name)));
        // SAFETY: both texts are there until the box is closed
        unsafe { MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), MB_OK | MB_TOPMOST | MB_SETFOREGROUND) };
    });
}

fn chosen(t: &Tray, id: usize) {
    let msg = match id {
        TOGGLE => Msg::Toggle,
        QUIT => Msg::Quit,
        BIGGER => Msg::Resize(Resize::Bigger),
        SMALLER => Msg::Resize(Resize::Smaller),
        EASE => Msg::Ease(!t.shared.lock().unwrap().ease),
        ICON_SAME => Msg::Icon(None),
        _ if id >= ICONS => match t.offered.get(id - ICONS) {
            Some(p) => Msg::Icon(Some(p.clone())),
            None => return,
        },
        UPDATE => return crate::update::chosen(&t.shared),
        STATS => return show_stats(t.shared.lock().unwrap().clone()),
        _ => {
            let a = id.checked_sub(AVATARS).and_then(|i| t.offered.get(i)).map(|p| Msg::Avatar(p.clone()));
            let s = SIZES.iter().find(|x| x.0 as usize == id).map(|x| Msg::Resize(Resize::To(x.2)));
            let f = RATES.iter().find(|x| x.0 as usize == id).map(|x| Msg::Fps(x.1));
            let Some(m) = a.or(s).or(f) else { return };
            m
        }
    };
    let _ = t.tx.send(msg);
}

/// Another copy asks for something (see `win_link::ask`).
fn asked(t: &Tray, what: usize, d: &[u8]) -> bool {
    let msg = match what {
        ASK_QUIT => Msg::Quit,
        ASK_TOGGLE => Msg::Toggle,
        ASK_UPDATE => return crate::update::now(),
        ASK_SIZE => {
            let Ok(b) = d.try_into() else { return false };
            Msg::Resize(match i32::from_le_bytes(b) {
                0 => Resize::Bigger,
                -1 => Resize::Smaller,
                n => Resize::To(n as f32),
            })
        }
        ASK_AVATAR => match std::str::from_utf8(d) {
            Ok(p) => Msg::Avatar(p.into()),
            Err(_) => return false,
        },
        _ => return false,
    };
    t.tx.send(msg).is_ok()
}

unsafe extern "system" fn on_message(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // (nothing here is held on to while the menu is open: messages keep coming in meanwhile)
    let with = |f: &mut dyn FnMut(&mut Tray)| TRAY.with(|t| t.try_borrow_mut().ok().and_then(|mut t| t.as_mut().map(f)).is_some());
    match m {
        ICON_SAYS => match lp as u32 & 0xffff {
            WM_LBUTTONUP => {
                with(&mut |t| chosen(t, TOGGLE));
            }
            WM_MBUTTONUP => {
                with(&mut |t| chosen(t, STATS));
            }
            WM_RBUTTONUP | WM_CONTEXTMENU => {
                let mut now = None;
                with(&mut |t| {
                    let s = t.shared.lock().unwrap().clone();
                    let mut list = crate::avatars::list();
                    if !s.avatar.as_os_str().is_empty() && !list.iter().any(|p| same_file(p, &s.avatar)) {
                        list.push(s.avatar.clone());
                    }
                    t.offered = list.clone();
                    now = Some((s, list));
                });
                if let Some((s, list)) = now {
                    let id = menu(w, &s, &list);
                    with(&mut |t| chosen(t, id));
                }
            }
            _ => {}
        },
        WM_TIMER => {
            with(&mut |t| refresh(w, t, false));
        }
        WM_COPYDATA => {
            let c = &*(lp as *const COPYDATASTRUCT);
            let d = if c.lpData.is_null() { &[][..] } else { std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize) };
            let mut ok = false;
            with(&mut |t| ok = asked(t, c.dwData, d));
            return ok as LRESULT;
        }
        // the computer is being switched off
        WM_ENDSESSION if wp != 0 => {
            with(&mut |t| chosen(t, QUIT));
        }
        _ => {
            with(&mut |t| {
                if m == t.taskbar {
                    refresh(w, t, true);
                }
            });
            return DefWindowProcW(w, m, wp, lp);
        }
    }
    0
}

/// Take the icon away again (Windows would only notice once the mouse is on it).
pub fn stop() {
    // SAFETY: only the icon's number and window are looked at
    unsafe {
        let w = FindWindowW(wide(CLASS).as_ptr(), std::ptr::null());
        Shell_NotifyIconW(NIM_DELETE, &data(w));
    }
}

fn run(tx: Sender<Msg>, shared: Shared) {
    // SAFETY: an ordinary hidden window and its messages; the names outlive the calls
    unsafe {
        let name = wide(CLASS);
        let me = GetModuleHandleW(std::ptr::null());
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me, lpszClassName: name.as_ptr(), ..Default::default() });
        // (not a "message-only" one: those aren't told when the taskbar comes back)
        let w = CreateWindowExW(WS_EX_TOOLWINDOW, name.as_ptr(), name.as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), me, std::ptr::null());
        let taskbar = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        let mut t = Tray { tx, shared, icon: null_mut(), identity: None, taskbar, offered: Vec::new() };
        refresh(w, &mut t, true);
        TRAY.with(|x| *x.borrow_mut() = Some(t));
        SetTimer(w, 1, 700, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

/// She couldn't start: say why, where it can be seen.
pub fn complain(why: &str) {
    let (t, c) = (wide(why), wide("Deskmate"));
    // SAFETY: both texts are there until the box is closed
    unsafe { MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND) };
}
