//! Usage numbers: process CPU and memory from /proc, and all-time totals kept in
//! ~/.local/state/deskmate/stats.json.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Default, Serialize, Deserialize, Clone, Copy, Debug)]
pub struct Totals {
    pub seconds: f64,
    pub picked_up: u64,
    pub walked_m: f64,
    pub sat_down: u64,
    pub launches: u64,
}

/// Where Windows wants a program's own files: %APPDATA%\deskmate.
#[cfg(windows)]
pub fn app_data() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("deskmate"))
}

#[cfg(windows)]
fn path() -> Option<PathBuf> {
    app_data().map(|d| d.join("stats.json"))
}

#[cfg(windows)]
fn settings_path() -> Option<PathBuf> {
    app_data().map(|d| d.join("settings.json"))
}

#[cfg(not(windows))]
fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("deskmate/stats.json"))
}

impl Totals {
    pub fn load() -> Totals {
        path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self) {
        if let Some(p) = path() {
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, serde_json::to_string_pretty(self).unwrap_or_default()).is_ok() {
                let _ = std::fs::rename(tmp, p);
            }
        }
    }
}

/// CPU use of this process, sampled between calls.
pub struct Cpu {
    last_ticks: u64,
    last: Instant,
}

impl Cpu {
    pub fn new() -> Cpu {
        Cpu { last_ticks: proc_ticks(), last: Instant::now() }
    }
    /// Percent of one core since the last call.
    pub fn sample(&mut self) -> f32 {
        let t = proc_ticks();
        let now = Instant::now();
        let wall = (now - self.last).as_secs_f64().max(1e-3);
        // Linux reports CPU time in clock ticks of 1/100 s
        let pct = (t.saturating_sub(self.last_ticks)) as f64 / 100.0 / wall * 100.0;
        self.last_ticks = t;
        self.last = now;
        pct as f32
    }
}

/// CPU time so far, in 1/100 s.
#[cfg(windows)]
fn proc_ticks() -> u64 {
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::{GetCurrentProcess, GetProcessTimes}};
    let mut t = [FILETIME::default(); 4];
    let [a, b, kernel, user] = &mut t;
    // SAFETY: four places to write to, for our own process
    if unsafe { GetProcessTimes(GetCurrentProcess(), a, b, kernel, user) } == 0 {
        return 0;
    }
    let n = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    (n(&t[2]) + n(&t[3])) / 100_000
}

#[cfg(not(windows))]
fn proc_ticks() -> u64 {
    let Ok(s) = std::fs::read_to_string("/proc/self/stat") else { return 0 };
    // fields after the ")" that ends the process name; utime and stime are the 12th and 13th
    let Some(rest) = s.rsplit(')').next() else { return 0 };
    let f: Vec<&str> = rest.split_whitespace().collect();
    let n = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    n(11) + n(12)
}

/// Resident memory in MB.
#[cfg(windows)]
pub fn rss_mb() -> f32 {
    use windows_sys::Win32::System::{ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS}, Threading::GetCurrentProcess};
    let mut m = PROCESS_MEMORY_COUNTERS::default();
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: it's told how large the place to write to is
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, size) } == 0 { 0.0 } else { m.WorkingSetSize as f32 / 1_048_576.0 }
}

/// Resident memory in MB.
#[cfg(not(windows))]
pub fn rss_mb() -> f32 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("VmRSS:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<f32>().ok()))
        .map(|kb| kb / 1024.0)
        .unwrap_or(0.0)
}

/// Settings chosen from the tray menu, kept in ~/.config/deskmate/settings.json.
#[derive(Default, Serialize, Deserialize, Clone, Debug)]
pub struct Settings {
    /// her height in pixels
    pub height_px: Option<f32>,
    /// how many frames a second to aim for
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<u32>,
    /// draw her at 30 frames a second at most while a window fills the screen (unless told not to)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease_in_games: Option<bool>,
    /// her height in Gaming Mode, as a part of the screen's (the same on a handheld and on a television)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_in_games: Option<f32>,
    /// whose face is the app's icon (a .vrm file); none = the avatar she is
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// which avatar to load (a .vrm file); none = Medea
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    /// the version that ran last, to say so when it's a new one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[cfg(not(windows))]
fn settings_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("deskmate/settings.json"))
}

impl Settings {
    pub fn load() -> Settings {
        settings_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self) {
        if let Some(p) = settings_path() {
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(p, serde_json::to_string_pretty(self).unwrap_or_default());
        }
    }
}
