//! Newer versions: finding out about them, and, when she's told to, fetching and installing one.
//!
//! They're on the project's public page, under Releases (put there by `share/publish.py`). A small list there, `update.json`,
//! says which version is the newest and which files it's made of, with the SHA-256 of each. Only what
//! isn't here yet is fetched, and nothing is used that isn't exactly what the list says.

use crate::link::{Msg, Sender};
use crate::status::{Shared, Update};
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const PAGE: &str = "https://github.com/mat92910/deskmate/releases";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const FIRST_LOOK: Duration = Duration::from_secs(20);
const LOOK_EVERY: Duration = Duration::from_secs(6 * 3600);

#[derive(Deserialize, Clone, Debug)]
struct List {
    version: String,
    /// the program and what belongs to it, packed, for each system
    app: BTreeMap<String, File>,
    #[serde(default)]
    avatars: Vec<Avatar>,
}

#[derive(Deserialize, Clone, Debug)]
struct File {
    url: String,
    size: u64,
    sha256: String,
}

#[derive(Deserialize, Clone, Debug)]
struct Avatar {
    name: String,
    #[serde(flatten)]
    file: File,
    /// the first version she came with
    since: String,
    /// other files that are just as new, and those that this one takes the place of
    #[serde(default)]
    same: Vec<String>,
    #[serde(default)]
    older: Vec<String>,
}

/// What's asked of the thread that does all this.
enum Ask {
    Look,
    Install,
}

static ASK: OnceLock<Mutex<mpsc::Sender<Ask>>> = OnceLock::new();

fn ask(a: Ask) -> bool {
    ASK.get().is_some_and(|s| s.lock().unwrap().send(a).is_ok())
}

/// The menu's entry was chosen: install what's there, or have a look whether there's anything.
pub fn chosen(shared: &Shared) {
    let ready = matches!(shared.lock().unwrap().update, Update::Ready(_));
    ask(if ready { Ask::Install } else { Ask::Look });
}

/// `--update`: look, and install whatever is newer. False if this copy can't.
pub fn now() -> bool {
    ask(Ask::Install)
}

pub fn start(tx: Sender<Msg>, shared: Shared) {
    say_if_new(&shared);
    if !installed() {
        // (being worked on, or tried out from somewhere: nothing to put a newer one in the place of)
        return;
    }
    let (to, from) = mpsc::channel();
    if ASK.set(Mutex::new(to)).is_err() {
        return;
    }
    shared.lock().unwrap().update = Update::None;
    std::thread::spawn(move || {
        let set = |u: Update| shared.lock().unwrap().update = u;
        let tell = |s: String| shared.lock().unwrap().notice = Some(s);
        let mut wait = FIRST_LOOK;
        loop {
            let asked = match from.recv_timeout(wait) {
                Ok(a) => Some(a),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            wait = LOOK_EVERY;
            let before = shared.lock().unwrap().update.clone();
            if asked.is_none() {
                // (what the last update has left behind; whoever made it is gone by now)
                work_dir().map(std::fs::remove_dir_all);
            }
            if asked.is_some() {
                set(Update::Looking);
            }
            let list = match look() {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("update: {e:#}");
                    // (without internet for a while: no reason to bother anyone who didn't ask)
                    if asked.is_some() {
                        tell("Couldn't look for a new version. Is there an internet connection?".into());
                    }
                    set(before);
                    continue;
                }
            };
            if !newer(&list.version, VERSION) {
                set(Update::None);
                if asked.is_some() {
                    tell(format!("You have the newest version, {VERSION}."));
                }
                continue;
            }
            let v = list.version.clone();
            if !matches!(asked, Some(Ask::Install)) {
                let news = before != Update::Ready(v.clone());
                set(Update::Ready(v.clone()));
                if news || asked.is_some() {
                    tell(format!("Version {v} is out. Right-click my icon and choose \"Update now\"."));
                }
                continue;
            }
            tell(format!("Fetching version {v}. I'll be right back once it's here."));
            set(Update::Busy(0));
            match install(&list, &|percent| set(Update::Busy(percent)), &tx) {
                // (the new version takes over from here)
                Ok(()) => return,
                Err(e) => {
                    eprintln!("update: {e:#}");
                    tell(format!("The update didn't work. {e:#}"));
                    set(Update::Ready(v));
                }
            }
            // (pressed again meanwhile)
            while from.try_recv().is_ok() {}
        }
    });
}

/// After an update, say that it's done.
fn say_if_new(shared: &Shared) {
    let s = crate::stats::Settings::load();
    if s.version.as_deref() == Some(VERSION) {
        return;
    }
    if s.version.as_deref().is_some_and(|was| newer(VERSION, was)) {
        shared.lock().unwrap().notice = Some(format!("Updated to version {VERSION}."));
    }
    crate::stats::Settings { version: Some(VERSION.into()), ..crate::stats::Settings::load() }.save();
}

fn numbers(v: &str) -> Option<[u32; 3]> {
    let mut n = v.split('.').map(|x| x.parse().ok());
    let all = [n.next()??, n.next()??, n.next()??];
    n.next().is_none().then_some(all)
}

/// Is version `a` newer than `b`?
fn newer(a: &str, b: &str) -> bool {
    matches!((numbers(a), numbers(b)), (Some(a), Some(b)) if a > b)
}

/// Where new versions come from (test aid: DESKMATE_UPDATES=http://127.0.0.1:8000 looks there instead).
fn page() -> String {
    std::env::var("DESKMATE_UPDATES").unwrap_or_else(|_| PAGE.into())
}

fn look() -> Result<List> {
    let page = page();
    let to = std::env::temp_dir().join(format!("deskmate-update-{}.json", std::process::id()));
    let got = fetch(&format!("{page}/latest/download/update.json"), &to, 1 << 20, &|_| {}).and_then(|_| Ok(std::fs::read(&to)?));
    let _ = std::fs::remove_file(&to);
    let list: List = serde_json::from_slice(&got?).context("the list of files makes no sense")?;
    check(&list, &page)?;
    Ok(list)
}

/// Nothing from anywhere else, and no names that lead out of the folder they belong in.
fn check(l: &List, page: &str) -> Result<()> {
    ensure!(numbers(&l.version).is_some(), "an odd version: {}", l.version);
    let from = format!("{page}/download/");
    for f in l.app.values().chain(l.avatars.iter().map(|a| &a.file)) {
        ensure!(f.url.strip_prefix(&from).is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b)) && !r.contains("..")), "a file from somewhere else: {}", f.url);
        ensure!(f.sha256.len() == 64 && f.size < 1 << 30, "a file that isn't described well: {}", f.url);
    }
    for a in &l.avatars {
        let plain = a.name.strip_suffix(".vrm").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || " -_".contains(c)));
        ensure!(plain, "an odd name: {}", a.name);
    }
    Ok(())
}

/// Does this avatar have to be fetched, given what's here (its SHA-256) and the version that's running?
fn wanted(a: &Avatar, here: Option<&str>, running: &str) -> bool {
    match here {
        // not here: she's new, or else she was thrown out on purpose
        None => newer(&a.since, running),
        // one of ours from before; anything else somebody has made or changed themselves
        Some(h) => h != a.file.sha256 && !a.same.iter().any(|x| x == h) && a.older.iter().any(|x| x == h),
    }
}

fn install(l: &List, percent: &dyn Fn(u8), tx: &Sender<Msg>) -> Result<()> {
    let app = l.app.get(std::env::consts::OS).context("There's no new version for this system.")?;
    let work = work_dir().context("no folder to work in")?;
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).with_context(|| format!("Can't write in {}.", work.display()))?;
    let done = (|| {
        let avatars = avatars_dir().context("no folder for avatars")?;
        let mut get: Vec<(&File, PathBuf)> = vec![(app, work.join("app.tar.gz"))];
        for a in &l.avatars {
            let here = sha256(&avatars.join(&a.name)).ok();
            if wanted(a, here.as_deref(), VERSION) {
                get.push((&a.file, work.join(&a.name)));
            }
        }
        let all: u64 = get.iter().map(|g| g.0.size).sum::<u64>().max(1);
        let mut before = 0;
        for (f, to) in &get {
            // (in steps of five: the menu is told each time)
            fetch(&f.url, to, f.size, &|n| percent((((before + n.min(f.size)) * 100 / all) / 5 * 5).min(99) as u8)).context("The download broke off.")?;
            ensure!(std::fs::metadata(to)?.len() == f.size && sha256(to)? == f.sha256.to_lowercase(), "The download arrived damaged.");
            before += f.size;
        }
        let new = work.join("new");
        unpack(&work.join("app.tar.gz"), &new).context("The download can't be unpacked.")?;
        std::fs::create_dir_all(new.join("avatars"))?;
        for (_, from) in &get[1..] {
            std::fs::rename(from, new.join("avatars").join(from.file_name().context("no name")?))?;
        }
        put_in_place(&new, &work, tx)
    })();
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&work);
    }
    done
}

/// Unpack a .tar.gz of plain files, without the folder everything in it is in.
fn unpack(from: &Path, to: &Path) -> Result<()> {
    let mut r = flate2::read::GzDecoder::new(std::io::BufReader::new(std::fs::File::open(from)?));
    let mut h = [0u8; 512];
    let mut n = 0;
    loop {
        r.read_exact(&mut h)?;
        if h.iter().all(|b| *b == 0) {
            break;
        }
        let text = |a: usize, b: usize| std::str::from_utf8(&h[a..b]).map(|s| s.trim_end_matches('\0').trim());
        let size = u64::from_str_radix(text(124, 136)?, 8)?;
        let mode = u32::from_str_radix(text(100, 108)?, 8)?;
        let name = match text(345, 500)? {
            "" => text(0, 100)?.to_string(),
            p => format!("{p}/{}", text(0, 100)?),
        };
        ensure!(&h[257..262] == b"ustar" && size < 1 << 30, "not the kind of archive that was expected");
        match h[156] {
            b'0' | 0 => {
                let p: PathBuf = Path::new(&name).components().skip(1).collect();
                ensure!(p.components().next().is_some() && Path::new(&name).components().all(|c| matches!(c, Component::Normal(_))) && !name.contains(['\\', ':']), "an odd name: {name}");
                let p = to.join(p);
                std::fs::create_dir_all(p.parent().context("no folder")?)?;
                let mut f = std::fs::File::create(&p)?;
                ensure!(std::io::copy(&mut (&mut r).take(size), &mut f)? == size, "the end is missing");
                std::io::copy(&mut (&mut r).take(size.next_multiple_of(512) - size), &mut std::io::sink())?;
                #[cfg(unix)]
                if mode & 0o100 != 0 {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755))?;
                }
                let _ = mode;
                n += 1;
            }
            b'5' => {}
            t => bail!("{name} is of an odd kind ({t})"),
        }
    }
    ensure!(n > 0, "it's empty");
    Ok(())
}

// ---------- Linux ----------

/// Is this the copy that `install.sh` has put in its place?
#[cfg(not(windows))]
fn installed() -> bool {
    let Some(home) = std::env::var_os("HOME") else { return false };
    let own = Path::new(&home).join(".local/bin/deskmate");
    matches!((std::env::current_exe().and_then(|e| e.canonicalize()), own.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

#[cfg(not(windows))]
fn work_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("deskmate/update"))
}

#[cfg(not(windows))]
fn avatars_dir() -> Option<PathBuf> {
    crate::avatars::dir()
}

/// The new version brings its own installer. That asks this copy to quit once everything is in its
/// place, and starts the new one.
#[cfg(not(windows))]
fn put_in_place(new: &Path, work: &Path, _tx: &Sender<Msg>) -> Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let runs = Command::new(new.join("deskmate")).arg("--version").output().is_ok_and(|o| o.status.success());
    ensure!(runs, "The new version doesn't run on this computer.");
    let mut c = Command::new("bash");
    c.arg("install.sh").arg("--update").current_dir(new).stdin(Stdio::null()).process_group(0);
    // (into a file: this copy goes away while the installer is still at it)
    let said = work.join("install.log");
    let log = std::fs::File::create(&said)?;
    c.stdout(log.try_clone()?).stderr(log);
    let done = c.status().context("The installer didn't start.")?;
    ensure!(done.success(), "The installer said: {}", std::fs::read_to_string(&said).unwrap_or_default().lines().last().unwrap_or("nothing"));
    // (this copy should be gone by now)
    std::thread::sleep(Duration::from_secs(10));
    bail!("The new version is installed, but this copy is still running: choose Quit, then start her again.")
}

/// Fetch a file with curl, which every one of these systems comes with. `seen` is told how much is here.
#[cfg(not(windows))]
fn fetch(url: &str, to: &Path, most: u64, seen: &dyn Fn(u64)) -> Result<()> {
    use std::process::{Command, Stdio};
    let kinds = if url.starts_with("https:") { "=https" } else { "=http" };
    let mut c = Command::new("curl")
        .args(["-q", "-fsSL", "--proto", kinds, "--proto-redir", kinds, "--max-redirs", "5", "--connect-timeout", "20", "--speed-limit", "500", "--speed-time", "60", "--retry", "2", "-A", "Deskmate"])
        .args(["--max-filesize", &most.to_string(), "-o"])
        .arg(to)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("curl isn't installed")?;
    loop {
        let size = std::fs::metadata(to).map_or(0, |m| m.len());
        seen(size);
        if let Some(s) = c.try_wait()? {
            ensure!(s.success(), "curl: {s}");
            return Ok(());
        }
        if size > most {
            let _ = c.kill();
            let _ = c.wait();
            bail!("more than was announced");
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

// ---------- Windows ----------

#[cfg(windows)]
fn beside() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|d| d.to_path_buf())
}

/// As it was unpacked: with the avatars beside it.
#[cfg(windows)]
fn installed() -> bool {
    beside().is_some_and(|d| d.join("avatars").is_dir())
}

/// (in the same folder, so that files can simply change places)
#[cfg(windows)]
fn work_dir() -> Option<PathBuf> {
    beside().map(|d| d.join("update"))
}

#[cfg(windows)]
fn avatars_dir() -> Option<PathBuf> {
    beside().map(|d| d.join("avatars"))
}

/// A program that's running can't be written over on Windows, but it can be moved out of the way.
#[cfg(windows)]
fn put_in_place(new: &Path, work: &Path, tx: &Sender<Msg>) -> Result<()> {
    let to = beside().context("no folder")?;
    let me = std::env::current_exe()?;
    let mut files = Vec::new();
    every_file(new, new, &mut files)?;
    ensure!(files.iter().any(|f| f == Path::new("Deskmate.exe")), "The new version isn't complete.");
    let old = work.join("old");
    let mut moved: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let swap = (|| -> Result<()> {
        for f in &files {
            // (she may have been given another name)
            let at = if f == Path::new("Deskmate.exe") { me.clone() } else { to.join(f) };
            std::fs::create_dir_all(at.parent().context("no folder")?)?;
            let kept = if at.exists() {
                let k = old.join(f);
                std::fs::create_dir_all(k.parent().context("no folder")?)?;
                std::fs::rename(&at, &k).with_context(|| format!("{} is in use.", at.display()))?;
                Some(k)
            } else {
                None
            };
            moved.push((at.clone(), kept));
            std::fs::rename(new.join(f), &at).with_context(|| format!("Can't write {}.", at.display()))?;
        }
        std::process::Command::new(&me).arg("--updated").current_dir(&to).spawn().context("The new version doesn't start.")?;
        Ok(())
    })();
    if let Err(e) = swap {
        for (at, kept) in moved.iter().rev() {
            let _ = std::fs::remove_file(at);
            if let Some(k) = kept {
                let _ = std::fs::rename(k, at);
            }
        }
        return Err(e);
    }
    let _ = tx.send(Msg::Quit);
    Ok(())
}

#[cfg(windows)]
fn every_file(d: &Path, root: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for e in std::fs::read_dir(d)? {
        let p = e?.path();
        if p.is_dir() {
            every_file(&p, root, out)?;
        } else {
            out.push(p.strip_prefix(root)?.to_path_buf());
        }
    }
    Ok(())
}

/// Fetch a file the way Windows itself does it, with the user's own proxy settings.
#[cfg(windows)]
fn fetch(url: &str, to: &Path, most: u64, seen: &dyn Fn(u64)) -> Result<()> {
    use crate::kwin::wide;
    use std::io::Write;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Networking::WinInet::*;
    struct Handle(*mut core::ffi::c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: it's closed once, here
            unsafe { InternetCloseHandle(self.0) };
        }
    }
    let secure = if url.starts_with("https:") { INTERNET_FLAG_SECURE } else { 0 };
    let how = INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_CACHE_WRITE | INTERNET_FLAG_NO_UI | INTERNET_FLAG_NO_COOKIES | secure;
    // SAFETY: every text and buffer outlives the call it's given to, and buffers come with their size
    unsafe {
        let net = Handle(InternetOpenW(wide("Deskmate").as_ptr(), INTERNET_OPEN_TYPE_PRECONFIG, null(), null(), 0));
        ensure!(!net.0.is_null(), "no internet");
        let ms = 30_000u32;
        for o in [INTERNET_OPTION_CONNECT_TIMEOUT, INTERNET_OPTION_RECEIVE_TIMEOUT] {
            InternetSetOptionW(net.0, o, &ms as *const _ as *const _, 4);
        }
        let page = Handle(InternetOpenUrlW(net.0, wide(url).as_ptr(), null(), 0, how, 0));
        ensure!(!page.0.is_null(), "can't reach {url}: {}", std::io::Error::last_os_error());
        let (mut code, mut len) = (0u32, 4u32);
        let ok = HttpQueryInfoW(page.0, HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER, &mut code as *mut _ as *mut _, &mut len, null_mut());
        ensure!(ok != 0 && code == 200, "{url} answered {code}");
        let mut f = std::fs::File::create(to)?;
        let mut b = vec![0u8; 1 << 16];
        let mut all = 0u64;
        loop {
            let mut n = 0u32;
            ensure!(InternetReadFile(page.0, b.as_mut_ptr() as *mut _, b.len() as u32, &mut n) != 0, "broken off: {}", std::io::Error::last_os_error());
            if n == 0 {
                break;
            }
            all += n as u64;
            ensure!(all <= most, "more than was announced");
            f.write_all(&b[..n as usize])?;
            seen(all);
        }
        f.sync_all()?;
    }
    Ok(())
}

// ---------- SHA-256 (FIPS 180-4) ----------

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa,
    0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3,
    0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn block(h: &mut [u32; 8], b: &[u8]) {
    let mut w = [0u32; 64];
    for (w, c) in w.iter_mut().zip(b.chunks_exact(4)) {
        *w = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
    }
    for i in 16..64 {
        let (x, y) = (w[i - 15], w[i - 2]);
        let s0 = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
        let s1 = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
    }
    let mut v = *h;
    for i in 0..64 {
        let [a, b, c, d, e, f, g, hh] = v;
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let t1 = hh.wrapping_add(s1).wrapping_add((e & f) ^ (!e & g)).wrapping_add(K[i]).wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let t2 = s0.wrapping_add((a & b) ^ (a & c) ^ (b & c));
        v = [t1.wrapping_add(t2), a, b, c, d.wrapping_add(t1), e, f, g];
    }
    for (h, v) in h.iter_mut().zip(v) {
        *h = h.wrapping_add(v);
    }
}

fn sha256_of(mut r: impl Read) -> std::io::Result<String> {
    let mut h = [0x6a09e667u32, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut buf = vec![0u8; 1 << 16];
    let (mut have, mut all) = (0, 0u64);
    loop {
        let n = r.read(&mut buf[have..])?;
        all += n as u64;
        have += n;
        if n == 0 {
            break;
        }
        let whole = have / 64 * 64;
        buf[..whole].chunks_exact(64).for_each(|b| block(&mut h, b));
        buf.copy_within(whole..have, 0);
        have -= whole;
    }
    let mut end = buf[..have].to_vec();
    end.push(0x80);
    while end.len() % 64 != 56 {
        end.push(0);
    }
    end.extend_from_slice(&(all * 8).to_be_bytes());
    end.chunks_exact(64).for_each(|b| block(&mut h, b));
    Ok(h.iter().map(|x| format!("{x:08x}")).collect())
}

fn sha256(p: &Path) -> std::io::Result<String> {
    sha256_of(std::fs::File::open(p)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_fingerprints_are_right() {
        assert_eq!(sha256_of(&b""[..]).unwrap(), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_of(&b"abc"[..]).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(sha256_of(&b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"[..]).unwrap(), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
        assert_eq!(sha256_of(std::io::repeat(b'a').take(1_000_000)).unwrap(), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }

    #[test]
    fn update_only_to_newer_versions() {
        assert!(newer("1.12.0", "1.11.9") && newer("2.0.0", "1.99.99") && newer("1.10.0", "1.9.0"));
        assert!(!newer("1.12.0", "1.12.0") && !newer("1.9.0", "1.10.0") && !newer("1.13", "1.12.0") && !newer("x.1.2", "1.0.0") && !newer("1.13.0.1", "1.12.0"));
    }

    fn list(url: &str, name: &str) -> List {
        serde_json::from_value(serde_json::json!({"version": "1.2.3", "app": {"linux": {"url": url, "size": 5, "sha256": "a".repeat(64)}},
            "avatars": [{"name": name, "url": url, "size": 5, "sha256": "a".repeat(64), "since": "1.2.0", "same": ["b"], "older": ["c", "d"]}]})).unwrap()
    }

    #[test]
    fn update_takes_nothing_from_elsewhere() {
        let ok = format!("{PAGE}/download/v1.2.3/app.tar.gz");
        assert!(check(&list(&ok, "Medea.vrm"), PAGE).is_ok());
        for bad in ["https://example.com/app.tar.gz".to_string(), format!("{PAGE}/download/../x"), format!("{PAGE}x/download/a"), format!("{PAGE}/download/"), format!("{PAGE}/download/a b"), ok.replace("https", "http")] {
            assert!(check(&list(&bad, "Medea.vrm"), PAGE).is_err(), "{bad}");
        }
        for bad in ["../Medea.vrm", "/etc/x.vrm", "C:\\x.vrm", ".vrm", "Medea.exe", "a/b.vrm", "a.b.vrm"] {
            assert!(check(&list(&ok, bad), PAGE).is_err(), "{bad}");
        }
    }

    /// Avatars that somebody has changed, or thrown out, stay as they are.
    #[test]
    fn update_leaves_your_own_avatars_alone() {
        let a = &list("", "Medea.vrm").avatars[0];
        assert!(wanted(a, Some("c"), "1.2.2") && wanted(a, Some("d"), "1.2.2"));
        assert!(!wanted(a, Some("b"), "1.2.2") && !wanted(a, Some(&"a".repeat(64)), "1.2.2"));
        assert!(!wanted(a, Some("somebody's own"), "1.2.2"));
        assert!(wanted(a, None, "1.1.0") && !wanted(a, None, "1.2.0"));
    }

    fn tar(name: &str, kind: u8, body: &[u8], cut: usize) -> Vec<u8> {
        use std::io::Write;
        let mut h = [0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[100..107].copy_from_slice(b"0000755");
        h[124..135].copy_from_slice(format!("{:011o}", body.len()).as_bytes());
        h[156] = kind;
        h[257..262].copy_from_slice(b"ustar");
        let mut t = [&h[..], body, &vec![0; body.len().next_multiple_of(512) - body.len()], &[0; 1024]].concat();
        t.truncate(t.len() - cut);
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(&t).unwrap();
        z.finish().unwrap()
    }

    #[test]
    fn update_unpacks_only_into_its_folder() {
        let d = std::env::temp_dir().join(format!("deskmate-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let go = |z: Vec<u8>| {
            std::fs::write(d.join("a.gz"), z).unwrap();
            unpack(&d.join("a.gz"), &d.join("in"))
        };
        go(tar("top/some/file", b'0', b"hello", 0)).unwrap();
        assert_eq!(std::fs::read(d.join("in/some/file")).unwrap(), b"hello");
        for bad in ["top/../../x", "/x", "x", "top/..\\x", "top/c:x"] {
            assert!(go(tar(bad, b'0', b"hello", 0)).is_err(), "{bad}");
        }
        assert!(go(tar("top/link", b'2', b"", 0)).is_err());
        assert!(go(tar("top/file", b'0', &[7; 3000], 2000)).is_err());
        assert!(go(b"not an archive".to_vec()).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
