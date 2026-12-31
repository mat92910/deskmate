//! What she's told about the desktop (its screens, windows and the mouse), and what she can be asked to
//! do. The same everywhere; who finds it out differs: `kwin` on Linux, `win_link` on Windows.
#![allow(dead_code)]

use serde::Deserialize;

#[cfg(not(windows))]
pub type Sender<T> = smithay_client_toolkit::reexports::calloop::channel::Sender<T>;
#[cfg(windows)]
pub type Sender<T> = std::sync::mpsc::Sender<T>;

#[derive(Deserialize, Debug, Clone)]
pub struct Win {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub z: i32,
    #[serde(default)]
    pub normal: bool,
    #[serde(default)]
    pub min: bool,
    #[serde(default)]
    pub full: bool,
    #[serde(default)]
    pub desk: bool,
    #[serde(default)]
    pub cls: String,
}

#[derive(Deserialize, Debug, Clone, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Deserialize, Debug, Clone, Default)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}

/// A monitor: full geometry and the usable area (without panels).
#[derive(Deserialize, Debug, Clone, Default)]
pub struct Screen {
    #[serde(default)]
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub ax: f64,
    pub ay: f64,
    pub aw: f64,
    pub ah: f64,
}

#[derive(Deserialize, Debug, Clone, Default)]
pub struct Snapshot {
    #[serde(default)]
    pub windows: Vec<Win>,
    #[serde(default)]
    pub screens: Vec<Screen>,
    #[serde(default)]
    pub area: Option<Rect>,
    #[serde(default)]
    pub cursor: Option<Pt>,
}

impl Snapshot {
    /// Does a window fill a whole screen, as a game or a film does? (Not counting one that's behind
    /// something large. A little window floating over it is no matter.)
    pub fn fullscreen(&self) -> bool {
        let seen = || self.windows.iter().filter(|w| w.normal && !w.min && w.desk && !w.cls.contains("deskmate"));
        let over = |a: &Win, b: &Win| ((a.x + a.w).min(b.x + b.w) - a.x.max(b.x)).max(0.0) * ((a.y + a.h).min(b.y + b.h) - a.y.max(b.y)).max(0.0);
        seen().any(|g| g.full && !seen().any(|w| w.z > g.z && !w.full && over(w, g) > 0.6 * g.w * g.h))
    }
}

pub enum Msg {
    Snapshot(Snapshot),
    Quit,
    /// walk off, and quit once out of sight (opened again from the Steam library, or the controller)
    Leave,
    /// hide her / bring her back (tray icon, --toggle)
    Toggle,
    /// bring her back if she's hidden (opened again while she's running)
    Show,
    /// another copy has taken this one's place: go, and leave what's shared to it
    Replaced,
    /// make her bigger or smaller (tray menu, --size)
    Resize(Resize),
    /// draw her this many times a second (tray menu)
    Fps(u32),
    /// draw her less often while a game or film fills the screen, or not (tray menu)
    Ease(bool),
    /// the graphics card was reset, or went away (which one: see `App::gpu_seq`)
    GpuLost(u32),
    /// whose face is the app's icon (tray menu); none: whoever she is
    Icon(Option<std::path::PathBuf>),
    /// change into another avatar (tray menu, --avatar)
    Avatar(std::path::PathBuf),
}

#[derive(Debug, Clone, Copy)]
pub enum Resize {
    /// height in pixels
    To(f32),
    Bigger,
    Smaller,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_game_when_it_sees_one() {
        let w = |z: i32, x: f64, w: f64, full: bool, cls: &str| Win { id: z.to_string(), x, y: 0.0, w, h: 1000.0, z, normal: true, min: false, full, desk: true, cls: cls.into() };
        let see = |windows: Vec<Win>| Snapshot { windows, ..Default::default() }.fullscreen();
        let her = || w(9, 0.0, 1600.0, false, "deskmate");
        assert!(!see(vec![her()]));
        assert!(!see(vec![w(1, 0.0, 1600.0, false, "browser"), her()]));
        assert!(see(vec![w(1, 0.0, 1600.0, true, "game"), her()]));
        assert!(see(vec![w(1, 0.0, 1600.0, true, "game"), w(2, 100.0, 300.0, false, "chat"), her()]));
        assert!(!see(vec![w(1, 0.0, 1600.0, true, "game"), w(2, 0.0, 1600.0, false, "browser"), her()]));
        assert!(!see(vec![Win { min: true, ..w(1, 0.0, 1600.0, true, "game") }, her()]));
        // on another monitor something large is no matter either
        assert!(see(vec![w(1, 0.0, 1600.0, true, "game"), w(2, 1600.0, 1600.0, false, "browser"), her()]));
    }
}
