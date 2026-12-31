//! What the tray icon says about her, on every system: her numbers, her portrait, the menu's choices.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const ICON_PNG: &[u8] = include_bytes!("../assets/medea.png");

/// Live numbers shown in the tooltip and the usage notification. The main loop fills this in.
#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub fps: f32,
    /// how many frames a second she's drawn at if all goes well
    pub fps_target: u32,
    /// drawn less often while a game fills the screen
    pub ease: bool,
    pub frame_ms: f32,
    pub cpu: f32,
    pub rss_mb: f32,
    pub gpu: String,
    pub uptime: f64,
    pub hidden: bool,
    pub leaving: bool,
    pub monitors: usize,
    pub windows: usize,
    /// her current height in pixels
    pub height_px: f32,
    /// the avatar she is (or is changing into), what she's called, and her portrait
    pub avatar: PathBuf,
    pub name: String,
    pub portrait: Option<Portrait>,
    /// whose face is the app's icon, if it's not simply hers, and that face
    pub icon: Option<PathBuf>,
    pub face: Option<Portrait>,
    /// goes up whenever any of these change
    pub identity: u32,
    /// is there a newer version?
    pub update: Update,
    /// something to tell the user, once
    pub notice: Option<String>,
    // this session
    pub picked_up: u32,
    pub walked: f32,
    pub sat_down: u32,
    // all time (including this session)
    pub total_time: f64,
    pub total_picked_up: u64,
    pub total_walked: f64,
    pub total_sat_down: u64,
    pub launches: u64,
}

/// What's known about newer versions (see `update`).
#[derive(Default, Clone, Debug, PartialEq)]
pub enum Update {
    /// this copy doesn't look for any
    #[default]
    Off,
    None,
    Looking,
    /// this one is out
    Ready(String),
    /// being fetched: so much of it is here (%)
    Busy(u8),
}

impl Update {
    /// The menu's entry, and whether it can be chosen.
    pub fn label(&self) -> Option<(String, bool)> {
        match self {
            Update::Off => None,
            Update::None => Some(("Check for updates".into(), true)),
            Update::Looking => Some(("Checking for updates…".into(), false)),
            Update::Ready(v) => Some((format!("Update now (version {v})"), true)),
            Update::Busy(n) => Some((format!("Updating… {n} %"), false)),
        }
    }
    /// It goes to the top of the menu when there's something new, and is with the rest otherwise.
    pub fn on_top(&self) -> bool {
        matches!(self, Update::Ready(_) | Update::Busy(_))
    }
}

/// width, height, four bytes a pixel
pub type Portrait = Arc<(u32, u32, Vec<u8>)>;
pub type Shared = Arc<Mutex<Stats>>;

/// frame rates in the menu: (id, frames a second)
pub const RATES: [(i32, u32); 5] = [(41, 30), (42, 60), (43, 120), (45, 165), (44, 240)];
/// size presets in the menu: (id, name, height in pixels)
pub const SIZES: [(i32, &str, f32); 4] = [(31, "Small", 240.0), (32, "Medium", 320.0), (33, "Large", 440.0), (34, "Huge", 600.0)];

/// The app's icon: the avatar chosen for it, or else whoever she is.
pub fn icon_image(s: &Stats) -> Option<image::DynamicImage> {
    match &s.icon {
        // (until its face is there, hers)
        Some(p) if s.face.is_some() => face(&crate::avatars::name(p), s.face.as_deref()),
        _ => face(&s.name, s.portrait.as_deref()),
    }
}

/// The app's own picture, as a portrait.
pub fn own_picture() -> Option<(u32, u32, Vec<u8>)> {
    let i = image::load_from_memory(ICON_PNG).ok()?.to_rgba8();
    Some((i.width(), i.height(), i.into_raw()))
}

fn is_medea(name: &str) -> bool {
    name.eq_ignore_ascii_case("medea")
}

/// An avatar as an icon: Medea's own, or another avatar's portrait in a round frame.
pub fn face(name: &str, portrait: Option<&(u32, u32, Vec<u8>)>) -> Option<image::DynamicImage> {
    let portrait = portrait.filter(|_| !is_medea(name));
    let Some(p) = portrait else { return image::load_from_memory(ICON_PNG).ok() };
    let img = image::RgbaImage::from_raw(p.0, p.1, p.2.clone())?;
    let side = p.0.min(p.1);
    let img = image::imageops::crop_imm(&img, (p.0 - side) / 2, 0, side, side).to_image();
    let n = 256u32;
    let mut img = image::imageops::resize(&img, n, n, image::imageops::FilterType::Lanczos3);
    let c = (n as f32 - 1.0) / 2.0;
    let r = n as f32 / 2.0 - 1.0;
    let ring = 13.0;
    for (x, y, px) in img.enumerate_pixels_mut() {
        let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
        let k = (d - (r - ring)).clamp(0.0, 1.0);
        for (v, f) in px.0.iter_mut().zip([62.0f32, 74.0, 96.0]) {
            *v = (*v as f32 * (1.0 - k) + f * k) as u8;
        }
        px.0[3] = (px.0[3] as f32 * (r - d + 0.5).clamp(0.0, 1.0)) as u8;
    }
    Some(image::DynamicImage::ImageRgba8(img))
}

pub fn fmt_duration(secs: f64) -> String {
    let m = (secs / 60.0) as u64;
    if m < 1 {
        format!("{} s", secs as u64)
    } else if m < 60 {
        format!("{m} min")
    } else {
        format!("{} h {} min", m / 60, m % 60)
    }
}

fn fmt_dist(m: f64) -> String {
    if m < 1000.0 { format!("{m:.0} m") } else { format!("{:.2} km", m / 1000.0) }
}

pub fn status_line(s: &Stats) -> String {
    if let Update::Busy(n) = s.update {
        format!("Updating… {n} %")
    } else if s.hidden {
        "Hidden — click to bring her back".into()
    } else if s.leaving {
        "Heading off…".into()
    } else {
        format!("{:.0} px tall · {:.0} fps · CPU {:.1} % · {:.0} MB", s.height_px, s.fps, s.cpu, s.rss_mb)
    }
}

pub fn stats_text(s: &Stats) -> String {
    let drawing = if s.hidden {
        "Hidden (not drawing)".to_string()
    } else {
        format!("{:.0} fps, {:.1} ms of work per frame", s.fps, s.frame_ms)
    };
    format!(
        "Running for {}\n{}\nCPU {:.1} % · Memory {:.0} MB\nGPU: {}\nMonitors: {} · Windows tracked: {}\n\nThis session: picked up {} {}, walked {}, sat down {} {}\nAll time ({} {}, {}): picked up {} times, walked {}",
        fmt_duration(s.uptime),
        drawing,
        s.cpu,
        s.rss_mb,
        if s.gpu.is_empty() { "starting…" } else { &s.gpu },
        s.monitors,
        s.windows,
        s.picked_up,
        if s.picked_up == 1 { "time" } else { "times" },
        fmt_dist(s.walked as f64),
        s.sat_down,
        if s.sat_down == 1 { "time" } else { "times" },
        s.launches,
        if s.launches == 1 { "launch" } else { "launches" },
        fmt_duration(s.total_time),
        s.total_picked_up,
        fmt_dist(s.total_walked),
    )
}

pub fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

