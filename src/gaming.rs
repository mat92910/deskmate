//! SteamOS's Gaming Mode (gamescope). It lets one more window be drawn over the game, by way of the same
//! wlr-layer-shell she uses on the desktop. What's different: there's no tray and usually no mouse, so she's
//! reached with the controller; and what Steam starts counts as a game for as long as it runs, so she's
//! handed over to systemd and Steam is free to start the game she'll be on top of.

use crate::link::Sender;
use anyhow::{Context, Result};
use std::os::fd::RawFd;
use std::time::{Duration, Instant};

/// Gaming Mode's Wayland display, if this is Gaming Mode.
pub fn display() -> Option<String> {
    let name = std::env::var("GAMESCOPE_WAYLAND_DISPLAY").ok().filter(|n| !n.is_empty())?;
    let dir = std::env::var_os("XDG_RUNTIME_DIR")?;
    std::path::Path::new(&dir).join(&name).exists().then_some(name)
}

const HANDED_OVER: &str = "MEDEA_ON_HER_OWN";

/// Opened from the Steam library: start her on her own, or if she's there already, send her home.
/// True: that's been seen to, and this copy has nothing left to do.
pub fn hand_over(display: &str) -> bool {
    if std::env::var_os(HANDED_OVER).is_some() {
        return false;
    }
    if crate::kwin::is_running() {
        crate::kwin::send_leave();
        return true;
    }
    match start_unit(display) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("systemd: {e:#} — running as Steam started her");
            false
        }
    }
}

/// Ask systemd to run this same program, with the same options, apart from Steam.
fn start_unit(display: &str) -> Result<()> {
    use zbus::zvariant::Value;
    let exe = std::env::current_exe()?.to_string_lossy().into_owned();
    let argv: Vec<String> = std::iter::once(exe.clone()).chain(std::env::args().skip(1)).collect();
    let mut env = vec![format!("WAYLAND_DISPLAY={display}"), format!("GAMESCOPE_WAYLAND_DISPLAY={display}"), format!("{HANDED_OVER}=1")];
    // (not Steam's own libraries and overlay: those are for games)
    let ours = |k: &str| k.starts_with("MEDEA_") || k.starts_with("WGPU_") || ["HOME", "XDG_RUNTIME_DIR", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "DBUS_SESSION_BUS_ADDRESS", "LANG"].contains(&k);
    env.extend(std::env::vars().filter(|(k, _)| ours(k)).map(|(k, v)| format!("{k}={v}")));
    let conn = zbus::blocking::Connection::session()?;
    let here = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_else(|_| "/".into());
    let props: Vec<(&str, Value)> = vec![
        ("Description", Value::from("Deskmate")),
        ("ExecStart", Value::from(vec![(exe, argv, false)])),
        ("Environment", Value::from(env)),
        ("WorkingDirectory", Value::from(here)),
        ("CollectMode", Value::from("inactive-or-failed")),
    ];
    let aux: Vec<(&str, Vec<(&str, Value)>)> = Vec::new();
    let unit = format!("deskmate-{}.service", std::process::id());
    conn.call_method(Some("org.freedesktop.systemd1"), "/org/freedesktop/systemd1", Some("org.freedesktop.systemd1.Manager"), "StartTransientUnit", &(unit, "fail", props, aux))
        .context("starting her apart from Steam")?;
    // (until she answers, or a second press would start her twice)
    for _ in 0..50 {
        if crate::kwin::is_running() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// What the controller asks for, once it's been turned to her.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pad {
    /// both sticks were held down: the controller is hers now
    Open,
    /// back to the game
    Close,
    /// where the stick points: right and down, -1 to 1
    Stick(f32, f32),
    Grab,
    LetGo,
    Pat,
    Bigger,
    Smaller,
    Next,
    Previous,
    Leave,
}

const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const SOUTH: u16 = 0x130;
const EAST: u16 = 0x131;
const X: u16 = 0x133;
const Y: u16 = 0x134;
const TL: u16 = 0x136;
const TR: u16 = 0x137;
const THUMB_L: u16 = 0x13d;
const THUMB_R: u16 = 0x13e;
const PAD_UP: u16 = 0x220;
const PAD_DOWN: u16 = 0x221;
const KEY_BYTES: usize = 96;
/// left stick, right stick, and the cross
const AXES: [u16; 6] = [0, 1, 3, 4, 0x10, 0x11];
/// how long both sticks are held down to turn the controller to her
const HOLD: Duration = Duration::from_millis(900);
/// left alone this long, the controller goes back to the game by itself
const FORGOTTEN: Duration = Duration::from_secs(45);
/// a stick this near its middle is at rest
const REST: f32 = 0.22;

const fn ioc(dir: u64, nr: u64, size: usize) -> libc::c_ulong {
    (dir << 30 | (size as u64) << 16 | (b'E' as u64) << 8 | nr) as libc::c_ulong
}

#[repr(C)]
struct Mask {
    kind: u32,
    bytes: u32,
    codes: u64,
}

/// One controller, as the kernel has it.
struct Dev {
    fd: RawFd,
    path: std::path::PathBuf,
    /// one that Steam makes up for the game
    steams: bool,
    sony: bool,
    /// lowest and highest value of each of `AXES`
    span: [(i32, i32); 6],
    axis: [f32; 6],
    down: Vec<u16>,
}

impl Drop for Dev {
    fn drop(&mut self) {
        // SAFETY: our own file, closed once (which also gives the controller back to the game)
        unsafe { libc::close(self.fd) };
    }
}

fn bit(b: &[u8], n: u16) -> bool {
    b.get(n as usize / 8).is_some_and(|v| v >> (n % 8) & 1 == 1)
}

impl Dev {
    fn open(path: &std::path::Path) -> Option<Dev> {
        let name = std::ffi::CString::new(path.to_str()?).ok()?;
        // SAFETY: plain system calls; every buffer is as large as the call is told
        unsafe {
            let fd = libc::open(name.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC);
            if fd < 0 {
                return None;
            }
            let mut d = Dev { fd, path: path.to_path_buf(), steams: false, sony: false, span: [(-32768, 32767); 6], axis: [0.0; 6], down: Vec::new() };
            let mut keys = [0u8; KEY_BYTES];
            if libc::ioctl(fd, ioc(2, 0x20 + EV_KEY as u64, KEY_BYTES), keys.as_mut_ptr()) < 0 || !bit(&keys, SOUTH) || !bit(&keys, THUMB_L) || !bit(&keys, THUMB_R) {
                return None;
            }
            let mut id = [0u16; 4];
            libc::ioctl(fd, ioc(2, 0x02, 8), id.as_mut_ptr());
            d.steams = id[1] == 0x28de && id[2] == 0x11ff;
            d.sony = id[1] == 0x054c;
            for (i, a) in AXES.iter().enumerate() {
                let mut info = [0i32; 6];
                if libc::ioctl(fd, ioc(2, 0x40 + *a as u64, 24), info.as_mut_ptr()) >= 0 && info[2] > info[1] {
                    d.span[i] = (info[1], info[2]);
                }
            }
            d.listen(false);
            Some(d)
        }
    }

    /// Hear everything, or only the two stick buttons (so a game's constant stick movements don't wake us).
    fn listen(&mut self, all: bool) {
        let mut keys = [if all { 0xffu8 } else { 0 }; KEY_BYTES];
        for k in [THUMB_L, THUMB_R] {
            keys[k as usize / 8] |= 1 << (k % 8);
        }
        let axes = [if all { 0xffu8 } else { 0 }; 8];
        for (kind, b) in [(EV_KEY, &keys[..]), (EV_ABS, &axes[..])] {
            let m = Mask { kind: kind as u32, bytes: b.len() as u32, codes: b.as_ptr() as u64 };
            // SAFETY: the kernel copies the mask before the call is over
            unsafe { libc::ioctl(self.fd, ioc(1, 0x93, std::mem::size_of::<Mask>()), &m) };
        }
    }

    /// Keep it from everyone else (the game), or give it back.
    fn keep(&mut self, on: bool) -> bool {
        // SAFETY: the argument is a plain number
        unsafe { libc::ioctl(self.fd, ioc(1, 0x90, 4), on as libc::c_int) == 0 }
    }

    /// How it is at this moment, whatever has been heard.
    fn look(&mut self) {
        let mut keys = [0u8; KEY_BYTES];
        // SAFETY: as in `open`
        unsafe {
            libc::ioctl(self.fd, ioc(2, 0x18, KEY_BYTES), keys.as_mut_ptr());
            for i in 0..AXES.len() {
                let mut info = [0i32; 6];
                if libc::ioctl(self.fd, ioc(2, 0x40 + AXES[i] as u64, 24), info.as_mut_ptr()) >= 0 {
                    self.axis[i] = self.scaled(i, info[0]);
                }
            }
        }
        self.down = (SOUTH..=THUMB_R).chain(PAD_UP..=0x223).filter(|k| bit(&keys, *k)).collect();
    }

    fn scaled(&self, i: usize, v: i32) -> f32 {
        let (lo, hi) = self.span[i];
        ((v - lo) as f32 / (hi - lo) as f32 * 2.0 - 1.0).clamp(-1.0, 1.0)
    }

    fn at_rest(&self) -> bool {
        self.down.is_empty() && self.axis.iter().all(|a| a.abs() < REST)
    }

    /// Everything that has happened since last time. None: it's been unplugged.
    fn read(&mut self) -> Option<Vec<(u16, u16, i32)>> {
        let mut out = Vec::new();
        loop {
            let mut b = [0u8; 24 * 32];
            // SAFETY: it's told how large the place to write to is
            let n = unsafe { libc::read(self.fd, b.as_mut_ptr() as *mut _, b.len()) };
            if n <= 0 {
                let e = std::io::Error::last_os_error();
                return if n < 0 && e.kind() == std::io::ErrorKind::WouldBlock { Some(out) } else { None };
            }
            for e in b[..n as usize].chunks_exact(24) {
                let two = |i: usize| u16::from_ne_bytes([e[i], e[i + 1]]);
                out.push((two(16), two(18), i32::from_ne_bytes([e[20], e[21], e[22], e[23]])));
            }
        }
    }
}

/// Which way the hand goes: a stick, with its middle left out and slow near it.
fn steer(x: f32, y: f32) -> (f32, f32) {
    let r = (x * x + y * y).sqrt();
    if r < REST {
        return (0.0, 0.0);
    }
    let k = ((r.min(1.0) - REST) / (1.0 - REST)).powf(1.7) / r;
    (x * k, y * k)
}

/// What a button does while the controller is hers.
fn meaning(code: u16, value: i32, sony: bool) -> Option<Pad> {
    let code = match code {
        // (PlayStation controllers have these two the other way round)
        X if sony => Y,
        Y if sony => X,
        c => c,
    };
    match (code, value) {
        (SOUTH, 1) => Some(Pad::Grab),
        (SOUTH, 0) => Some(Pad::LetGo),
        (EAST, 1) => Some(Pad::Close),
        (X, 1) => Some(Pad::Pat),
        (Y, 1) => Some(Pad::Leave),
        (TL, 1) => Some(Pad::Previous),
        (TR, 1) => Some(Pad::Next),
        (PAD_UP, 1) => Some(Pad::Bigger),
        (PAD_DOWN, 1) => Some(Pad::Smaller),
        _ => None,
    }
}

#[derive(PartialEq, Clone, Copy, Debug)]
enum Turn {
    /// the game has it
    Games,
    /// both sticks went down, then
    Held(Instant),
    /// she's to have it, once everything is let go of (or the game would think it's still held)
    Coming,
    Hers,
    /// the game is to have it back, once everything is let go of
    Going(Instant),
}

/// Listen for the controllers, from a thread of its own.
pub fn listen(tx: Sender<Pad>) {
    std::thread::spawn(move || {
        let mut devs: Vec<Dev> = Vec::new();
        let mut seen: Vec<std::path::PathBuf> = Vec::new();
        let mut turn = Turn::Games;
        let mut whose = std::path::PathBuf::new();
        let (mut looked, mut used) = (None::<Instant>, Instant::now());
        let mut last = (0.0, 0.0);
        loop {
            if looked.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
                looked = Some(Instant::now());
                let mut now: Vec<_> = std::fs::read_dir("/dev/input").into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("event"))).collect();
                now.sort();
                // (a new one may not be ours to open for a moment: it's tried once more)
                let fresh: Vec<_> = now.iter().filter(|p| !seen.contains(p)).cloned().collect();
                for p in fresh {
                    let open = Dev::open(&p);
                    if crate::stage::debug() {
                        if let Some(d) = &open {
                            eprintln!("debug: controller {} {}", p.display(), if d.steams { "(Steam's)" } else { "" });
                        }
                    }
                    devs.extend(open);
                }
                seen = now;
            }
            // Steam makes up a controller for the game and plays the real one onto it: that's the one
            let steams = devs.iter().any(|d| d.steams);
            let mine = |d: &Dev| d.steams || !steams;
            let mut fds: Vec<libc::pollfd> = devs.iter().map(|d| libc::pollfd { fd: d.fd, events: libc::POLLIN, revents: 0 }).collect();
            let wait = match turn {
                Turn::Games => 2000,
                Turn::Hers => 1000,
                _ => 30,
            };
            // SAFETY: as many as there are
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait) };
            let mut gone = Vec::new();
            for i in 0..devs.len() {
                if fds[i].revents == 0 {
                    continue;
                }
                let Some(events) = devs[i].read() else {
                    gone.push(i);
                    continue;
                };
                let d = &mut devs[i];
                for (kind, code, value) in events {
                    match kind {
                        EV_KEY if value == 0 => d.down.retain(|k| *k != code),
                        EV_KEY if value == 1 && !d.down.contains(&code) => d.down.push(code),
                        EV_ABS => {
                            if let Some(a) = AXES.iter().position(|a| *a == code) {
                                let (was, is) = (d.axis[a], d.scaled(a, value));
                                d.axis[a] = is;
                                if turn == Turn::Hers && d.path == whose && code == 0x11 && was.abs() < 0.5 && is.abs() >= 0.5 {
                                    used = Instant::now();
                                    let _ = tx.send(if is < 0.0 { Pad::Bigger } else { Pad::Smaller });
                                }
                            }
                        }
                        _ => {}
                    }
                    if turn == Turn::Hers && d.path == whose && kind == EV_KEY {
                        used = Instant::now();
                        if let Some(p) = meaning(code, value, d.sony) {
                            let _ = tx.send(p);
                            if matches!(p, Pad::Close | Pad::Leave) {
                                turn = Turn::Going(Instant::now());
                            }
                        }
                    }
                }
            }
            for i in gone.into_iter().rev() {
                let d = devs.remove(i);
                seen.retain(|p| *p != d.path);
                if d.path == whose && turn != Turn::Games {
                    turn = Turn::Games;
                    let _ = tx.send(Pad::Close);
                }
            }
            let both = |d: &Dev| d.down.contains(&THUMB_L) && d.down.contains(&THUMB_R);
            match turn {
                Turn::Games => {
                    if let Some(d) = devs.iter().find(|d| mine(d) && both(d)) {
                        whose = d.path.clone();
                        turn = Turn::Held(Instant::now());
                    }
                }
                Turn::Held(since) => {
                    if let Some(d) = devs.iter_mut().find(|d| d.path == whose) {
                        if !both(d) {
                            turn = Turn::Games;
                        } else if since.elapsed() >= HOLD {
                            d.listen(true);
                            turn = Turn::Coming;
                            if tx.send(Pad::Open).is_err() {
                                return;
                            }
                        }
                    }
                }
                Turn::Coming | Turn::Going(_) => {
                    if let Some(d) = devs.iter_mut().find(|d| d.path == whose) {
                        d.look();
                        // (going back it doesn't wait for ever: a stick may be worn and never quite rest)
                        let late = matches!(turn, Turn::Going(t) if t.elapsed() > Duration::from_secs(3));
                        if d.at_rest() || late {
                            let hers = turn == Turn::Coming;
                            if !d.keep(hers) {
                                eprintln!("controller: couldn't {} it: {}", if hers { "take" } else { "give back" }, std::io::Error::last_os_error());
                            }
                            d.listen(hers);
                            (used, last) = (Instant::now(), (0.0, 0.0));
                            turn = if hers { Turn::Hers } else { Turn::Games };
                            if !hers {
                                d.down.clear();
                            }
                        }
                    }
                }
                Turn::Hers => {
                    if let Some(d) = devs.iter().find(|d| d.path == whose) {
                        // either stick will do
                        let (a, b) = (steer(d.axis[0], d.axis[1]), steer(d.axis[2], d.axis[3]));
                        let s = ((a.0 + b.0).clamp(-1.0, 1.0), (a.1 + b.1).clamp(-1.0, 1.0));
                        if s != (0.0, 0.0) || !d.down.is_empty() {
                            used = Instant::now();
                        }
                        if s != last {
                            last = s;
                            let _ = tx.send(Pad::Stick(s.0, s.1));
                        }
                    }
                    if used.elapsed() > FORGOTTEN {
                        let _ = tx.send(Pad::Close);
                        turn = Turn::Going(Instant::now());
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_buttons_mean_what_the_card_says() {
        assert_eq!(meaning(SOUTH, 1, false), Some(Pad::Grab));
        assert_eq!(meaning(SOUTH, 0, false), Some(Pad::LetGo));
        assert_eq!(meaning(EAST, 1, false), Some(Pad::Close));
        assert_eq!(meaning(EAST, 0, false), None);
        assert_eq!((meaning(X, 1, false), meaning(Y, 1, false)), (Some(Pad::Pat), Some(Pad::Leave)));
        assert_eq!((meaning(Y, 1, true), meaning(X, 1, true)), (Some(Pad::Pat), Some(Pad::Leave)));
        // a worn stick doesn't creep, a full push is full speed whichever way
        assert_eq!(steer(0.15, -0.1), (0.0, 0.0));
        for (x, y) in [(1.0, 0.0), (0.0, -1.0), (0.7071, 0.7071)] {
            let (a, b) = steer(x, y);
            assert!(((a * a + b * b).sqrt() - 1.0).abs() < 0.01);
        }
        let (slow, _) = steer(0.4, 0.0);
        assert!(slow > 0.0 && slow < 0.15);
    }
}
