//! System tray icon (the StatusNotifierItem protocol KDE Plasma uses for its system tray) with a menu
//! (com.canonical.dbusmenu): hide/bring back, usage stats, quit. Left-click the icon to hide or bring
//! her back; hover it for the latest numbers (renewed every minute). Runs on its own thread with its own D-Bus connection.

use crate::link::{Msg, Resize, Sender};
pub use crate::status::{Shared, Stats};
use crate::status::{icon_image, same_file, stats_text, status_line, RATES, SIZES};
use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, StructureBuilder, Type, Value};

enum Req {
    Notify,
}

/// how often the numbers in the tray icon's hover text are renewed
const TELL_EVERY: Duration = Duration::from_secs(60);

const ID_TOGGLE: i32 = 1;
const ID_STATS: i32 = 2;
const ID_QUIT: i32 = 3;
const ID_UPDATE: i32 = 4;
const ID_AVATAR: i32 = 20;
/// avatars in the menu get ids from here up
const ID_AVATARS: i32 = 100;
const ID_SIZE: i32 = 30;
const ID_FPS: i32 = 40;
const ID_EASE: i32 = 47;
const ID_ICON: i32 = 50;
const ID_ICON_SAME: i32 = 51;
/// ...and the same avatars, to choose the app's icon from, this much further up
const ICONS: i32 = 100_000;
const ID_BIGGER: i32 = 36;
const ID_SMALLER: i32 = 37;
pub fn start(tx: Sender<Msg>, shared: Shared) {
    std::thread::spawn(move || {
        let mut wait = 1;
        loop {
            match run(tx.clone(), shared.clone()) {
                // (she had one: the message bus cut it off)
                Ok(()) => {
                    eprintln!("tray: cut off; putting the icon back");
                    wait = 1;
                }
                Err(e) => {
                    if wait == 1 {
                        eprintln!("tray: {e:#} — no tray icon for now (use --toggle / --quit instead)");
                    }
                    wait = (wait * 2).min(30);
                }
            }
            std::thread::sleep(Duration::from_secs(wait));
        }
    });
}

fn ov<'a, T: Into<Value<'a>>>(v: T) -> OwnedValue {
    OwnedValue::try_from(v.into()).expect("plain value")
}

/// ARGB32 (network byte order) pixmaps for the tray, a few sizes.
fn pixmaps(s: &Stats) -> Vec<(i32, i32, Vec<u8>)> {
    let Some(img) = icon_image(s) else { return Vec::new() };
    // (sent whole every time the tray looks at anything, so nothing bigger than it can show)
    [22u32, 32, 48, 64]
        .iter()
        .map(|&s| {
            let im = img.resize_exact(s, s, image::imageops::FilterType::Lanczos3).to_rgba8();
            let mut out = Vec::with_capacity((s * s * 4) as usize);
            for p in im.pixels() {
                out.extend_from_slice(&[p[3], p[0], p[1], p[2]]);
            }
            (s as i32, s as i32, out)
        })
        .collect()
}

// ---------- org.kde.StatusNotifierItem ----------

struct Item {
    tx: Sender<Msg>,
    shared: Shared,
    icon: Mutex<Vec<(i32, i32, Vec<u8>)>>,
    req: Mutex<mpsc::Sender<Req>>,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }
    #[zbus(property)]
    fn id(&self) -> &str {
        "deskmate"
    }
    #[zbus(property)]
    fn title(&self) -> String {
        self.shared.lock().unwrap().name.clone()
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }
    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }
    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        self.icon.lock().unwrap().clone()
    }
    #[zbus(property)]
    fn overlay_icon_name(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn overlay_icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        Vec::new()
    }
    #[zbus(property)]
    fn attention_icon_name(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        Vec::new()
    }
    #[zbus(property)]
    fn attention_movie_name(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from("/MenuBar").unwrap()
    }
    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<(i32, i32, Vec<u8>)>, String, String) {
        let s = self.shared.lock().unwrap().clone();
        (String::new(), Vec::new(), s.name.clone(), status_line(&s))
    }

    /// Left click: hide / bring her back.
    fn activate(&self, _x: i32, _y: i32) {
        let _ = self.tx.send(Msg::Toggle);
    }
    /// Middle click: usage stats.
    fn secondary_activate(&self, _x: i32, _y: i32) {
        let _ = self.req.lock().unwrap().send(Req::Notify);
    }
    fn context_menu(&self, _x: i32, _y: i32) {}
    fn scroll(&self, _delta: i32, _orientation: String) {}

    #[zbus(signal)]
    async fn new_tool_tip(e: &SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn new_title(e: &SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn new_icon(e: &SignalEmitter<'_>) -> zbus::Result<()>;
}

// ---------- com.canonical.dbusmenu ----------

#[derive(Serialize, Type)]
struct Layout {
    id: i32,
    props: HashMap<String, OwnedValue>,
    children: Vec<OwnedValue>,
}

struct Menu {
    tx: Sender<Msg>,
    shared: Shared,
    rev: Arc<AtomicU32>,
    req: Mutex<mpsc::Sender<Req>>,
    /// every avatar the menu has listed; an avatar's position here fixes its menu id
    known: Mutex<Vec<PathBuf>>,
    /// their faces, as small PNGs
    faces: Mutex<HashMap<PathBuf, Vec<u8>>>,
}

impl Menu {
    /// The avatars to choose from right now, with their menu ids: those installed, plus the one in use.
    fn avatars(&self) -> Vec<(i32, PathBuf)> {
        let mut list = crate::avatars::list();
        let cur = self.shared.lock().unwrap().avatar.clone();
        if !cur.as_os_str().is_empty() && !list.iter().any(|p| same_file(p, &cur)) {
            list.push(cur);
        }
        let mut known = self.known.lock().unwrap();
        list.into_iter()
            .map(|p| {
                let i = known.iter().position(|k| *k == p).unwrap_or_else(|| {
                    known.push(p.clone());
                    known.len() - 1
                });
                (ID_AVATARS + i as i32, p)
            })
            .collect()
    }
    fn avatar_of(&self, id: i32) -> Option<PathBuf> {
        self.known.lock().unwrap().get(usize::try_from(id - ID_AVATARS).ok()?).cloned()
    }

    /// Have a small picture ready of everyone who can be chosen.
    fn draw_faces(&self) {
        for (_, p) in self.avatars() {
            if self.faces.lock().unwrap().contains_key(&p) {
                continue;
            }
            let mut png = Vec::new();
            if let Some(img) = crate::status::face(&crate::avatars::name(&p), crate::avatars::portrait(&p).as_ref()) {
                let _ = img.resize_exact(44, 44, image::imageops::FilterType::Lanczos3).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png);
            }
            self.faces.lock().unwrap().insert(p, png);
        }
    }

    /// Every menu item's properties.
    fn props_of(&self, id: i32) -> HashMap<String, OwnedValue> {
        let (away, height, fps, ease, avatar, who, icon, update) = {
            let s = self.shared.lock().unwrap();
            (s.hidden || s.leaving, s.height_px, s.fps_target, s.ease, s.avatar.clone(), s.name.clone(), s.icon.clone(), s.update.clone())
        };
        let mut m = HashMap::new();
        let mut put = |k: &str, v: OwnedValue| {
            m.insert(k.to_string(), v);
        };
        match id {
            0 => put("children-display", ov("submenu")),
            ID_TOGGLE if away => {
                put("label", ov(format!("Bring {} back", label(&who))));
                put("icon-name", ov("view-visible"));
            }
            ID_TOGGLE => {
                put("label", ov(format!("Hide {}", label(&who))));
                put("icon-name", ov("view-hidden"));
            }
            ID_AVATAR => {
                put("label", ov("Avatar"));
                put("icon-name", ov("user-identity"));
                put("children-display", ov("submenu"));
            }
            ID_ICON => {
                put("label", ov("App icon"));
                put("icon-name", ov("preferences-desktop-icons"));
                put("children-display", ov("submenu"));
            }
            ID_ICON_SAME => {
                put("label", ov("Same as avatar"));
                put("toggle-type", ov("radio"));
                put("toggle-state", ov(if icon.is_none() { 1i32 } else { 0i32 }));
            }
            _ if id >= ICONS => {
                if let Some(p) = self.avatar_of(id - ICONS) {
                    put("label", ov(label(&crate::avatars::name(&p))));
                    put("toggle-type", ov("radio"));
                    put("toggle-state", ov(if icon.is_some_and(|i| same_file(&p, &i)) { 1i32 } else { 0i32 }));
                    if let Some(png) = self.faces.lock().unwrap().get(&p).filter(|b| !b.is_empty()) {
                        put("icon-data", ov(png.clone()));
                    }
                }
            }
            _ if id >= ID_AVATARS => {
                if let Some(p) = self.avatar_of(id) {
                    put("label", ov(label(&crate::avatars::name(&p))));
                    put("toggle-type", ov("radio"));
                    put("toggle-state", ov(if same_file(&p, &avatar) { 1i32 } else { 0i32 }));
                }
            }
            ID_SIZE => {
                put("label", ov("Size"));
                put("icon-name", ov("zoom-fit-best"));
                put("children-display", ov("submenu"));
            }
            ID_FPS => {
                put("label", ov("FPS target"));
                put("icon-name", ov("chronometer"));
                put("children-display", ov("submenu"));
            }
            ID_BIGGER => {
                put("label", ov("Bigger"));
                put("icon-name", ov("zoom-in"));
            }
            ID_SMALLER => {
                put("label", ov("Smaller"));
                put("icon-name", ov("zoom-out"));
            }
            ID_STATS => {
                put("label", ov("Usage stats"));
                put("icon-name", ov("utilities-system-monitor"));
            }
            ID_UPDATE => {
                if let Some((text, on)) = update.label() {
                    put("label", ov(label(&text)));
                    put("icon-name", ov("system-software-update"));
                    put("enabled", ov(on));
                }
            }
            ID_QUIT => {
                put("label", ov("Quit"));
                put("icon-name", ov("application-exit"));
            }
            ID_EASE => {
                put("label", ov("30 fps during full-screen games"));
                put("toggle-type", ov("checkmark"));
                put("toggle-state", ov(if ease { 1i32 } else { 0i32 }));
            }
            10 | 11 | 12 | 35 | 46 | 52 => put("type", ov("separator")),
            _ => {
                if let Some((_, name, px)) = SIZES.iter().find(|(i, _, _)| *i == id) {
                    put("label", ov(*name));
                    put("toggle-type", ov("radio"));
                    put("toggle-state", ov(if (height - px).abs() < 2.0 { 1i32 } else { 0i32 }));
                }
                if let Some((_, n)) = RATES.iter().find(|(i, _)| *i == id) {
                    put("label", ov(format!("{n} fps")));
                    put("toggle-type", ov("radio"));
                    put("toggle-state", ov(if fps == *n { 1i32 } else { 0i32 }));
                }
            }
        }
        m
    }

    fn children(&self, id: i32) -> Vec<i32> {
        match id {
            0 => {
                let u = self.shared.lock().unwrap().update.clone();
                let mut v = vec![ID_TOGGLE, 10, ID_AVATAR, ID_ICON, ID_SIZE, ID_FPS, ID_STATS, 11, ID_QUIT];
                if u.on_top() {
                    v.splice(0..0, [ID_UPDATE, 12]);
                } else if u.label().is_some() {
                    v.insert(7, ID_UPDATE);
                }
                v
            }
            ID_AVATAR => self.avatars().into_iter().map(|a| a.0).collect(),
            ID_ICON => [ID_ICON_SAME, 52].into_iter().chain(self.avatars().into_iter().map(|a| ICONS + a.0)).collect(),
            ID_FPS => RATES.iter().map(|r| r.0).chain([46, ID_EASE]).collect(),
            ID_SIZE => {
                let mut v: Vec<i32> = SIZES.iter().map(|s| s.0).collect();
                v.extend([35, ID_BIGGER, ID_SMALLER]);
                v
            }
            _ => Vec::new(),
        }
    }

    fn all_ids(&self) -> Vec<i32> {
        let mut out = Vec::new();
        let mut stack = vec![0];
        while let Some(i) = stack.pop() {
            out.push(i);
            stack.extend(self.children(i));
        }
        out
    }

    /// A menu item and (down to `depth` levels, -1 = all) its children, as dbusmenu lays them out.
    fn node(&self, id: i32, depth: i32, names: &[String]) -> zbus::fdo::Result<OwnedValue> {
        let kids: Vec<OwnedValue> = if depth == 0 {
            Vec::new()
        } else {
            self.children(id).into_iter().map(|c| self.node(c, depth - 1, names)).collect::<zbus::fdo::Result<_>>()?
        };
        let s = StructureBuilder::new()
            .add_field(id)
            .add_field(filter(self.props_of(id), names))
            .add_field(kids)
            .build()
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        OwnedValue::try_from(Value::from(s)).map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }

    fn clicked(&self, id: i32) {
        let msg = match id {
            ID_TOGGLE => Some(Msg::Toggle),
            ID_QUIT => Some(Msg::Quit),
            ID_EASE => Some(Msg::Ease(!self.shared.lock().unwrap().ease)),
            ID_BIGGER => Some(Msg::Resize(Resize::Bigger)),
            ID_SMALLER => Some(Msg::Resize(Resize::Smaller)),
            ID_STATS => {
                let _ = self.req.lock().unwrap().send(Req::Notify);
                None
            }
            ID_UPDATE => {
                crate::update::chosen(&self.shared);
                None
            }
            ID_ICON_SAME => Some(Msg::Icon(None)),
            _ if id >= ICONS => self.avatar_of(id - ICONS).map(|p| Msg::Icon(Some(p))),
            _ if id >= ID_AVATARS => self.avatar_of(id).map(Msg::Avatar),
            _ => SIZES.iter().find(|(i, _, _)| *i == id).map(|(_, _, px)| Msg::Resize(Resize::To(*px))).or_else(|| RATES.iter().find(|(i, _)| *i == id).map(|(_, n)| Msg::Fps(*n))),
        };
        if let Some(m) = msg {
            let _ = self.tx.send(m);
        }
    }
}

/// Menu labels use "_" for keyboard shortcuts; double it to show one.
fn label(s: &str) -> String {
    s.replace('_', "__")
}

fn filter(mut p: HashMap<String, OwnedValue>, names: &[String]) -> HashMap<String, OwnedValue> {
    if !names.is_empty() {
        p.retain(|k, _| names.iter().any(|n| n == k));
    }
    p
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }
    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    fn get_layout(&self, parent_id: i32, recursion_depth: i32, property_names: Vec<String>) -> zbus::fdo::Result<(u32, Layout)> {
        let rev = self.rev.load(Ordering::SeqCst);
        let children = if recursion_depth == 0 {
            Vec::new()
        } else {
            self.children(parent_id)
                .into_iter()
                .map(|c| self.node(c, recursion_depth - 1, &property_names))
                .collect::<zbus::fdo::Result<_>>()?
        };
        Ok((rev, Layout { id: parent_id, props: filter(self.props_of(parent_id), &property_names), children }))
    }

    fn get_group_properties(&self, ids: Vec<i32>, property_names: Vec<String>) -> Vec<(i32, HashMap<String, OwnedValue>)> {
        let all: Vec<i32> = if ids.is_empty() { self.all_ids() } else { ids };
        all.into_iter().map(|id| (id, filter(self.props_of(id), &property_names))).collect()
    }

    fn get_property(&self, id: i32, name: String) -> zbus::fdo::Result<OwnedValue> {
        self.props_of(id).remove(&name).ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("no property {name}")))
    }

    fn event(&self, id: i32, event_id: String, _data: OwnedValue, _timestamp: u32) {
        if event_id == "clicked" {
            self.clicked(id);
        }
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
        for (id, ev, _, _) in &events {
            if ev == "clicked" {
                self.clicked(*id);
            }
        }
        Vec::new()
    }

    /// A (sub)menu is about to open: always ask for a fresh layout, so the size checkmarks and
    /// the hide/show label are current even if a change signal went missing.
    fn about_to_show(&self, _id: i32) -> bool {
        true
    }

    fn about_to_show_group(&self, ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (ids, Vec::new())
    }

    #[zbus(signal)]
    async fn layout_updated(e: &SignalEmitter<'_>, revision: u32, parent: i32) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn items_properties_updated(e: &SignalEmitter<'_>, updated: Vec<(i32, HashMap<String, OwnedValue>)>, removed: Vec<(i32, Vec<String>)>) -> zbus::Result<()>;
}

// ---------- thread ----------

/// The current icon as a file, for notifications.
fn icon_file(s: &Stats) -> String {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    let path = format!("{dir}/deskmate-icon.png");
    if let Some(img) = icon_image(s) {
        let _ = img.save_with_format(&path, image::ImageFormat::Png);
    }
    path
}

/// Give the app menu (and the taskbar, if she's pinned to it) the same icon. The desktop remembers pictures
/// by their file names, so everyone has a file of their own.
fn launcher_icon(s: &Stats) -> Result<()> {
    let home = PathBuf::from(std::env::var_os("HOME").context("no home folder")?);
    let entries = [".local/share/applications/deskmate.desktop", ".config/autostart/deskmate.desktop"].map(|p| home.join(p));
    // (the chosen face is still being fetched: this comes round again once it's there)
    if !entries[0].exists() || s.icon.is_some() && s.face.is_none() {
        return Ok(());
    }
    let who = crate::avatars::name(s.icon.as_ref().unwrap_or(&s.avatar));
    let plain: String = who.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let file = crate::avatars::dir().context("no home folder")?.join(format!("deskmate-{plain}.png"));
    let img = icon_image(s).context("no picture")?;
    img.save_with_format(&file, image::ImageFormat::Png)?;
    let line = format!("Icon={}", file.to_string_lossy().replace('\\', "\\\\"));
    let mut changed = false;
    for e in &entries {
        let Ok(text) = std::fs::read_to_string(e) else { continue };
        let mut done = false;
        let new: Vec<&str> = text.lines().map(|l| if !done && l.starts_with("Icon=") { done = true; line.as_str() } else { l }).collect();
        let new = new.join("\n") + "\n";
        if done && new != text {
            let tmp = e.with_extension("tmp");
            std::fs::write(&tmp, new)?;
            std::fs::rename(tmp, e)?;
            changed = true;
        }
    }
    if changed {
        let _ = std::process::Command::new("kbuildsycoca6").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    }
    Ok(())
}

fn notify(conn: &zbus::blocking::Connection, title: &str, text: &str, replace: u32, icon: &str) -> Result<u32> {
    let mut hints: HashMap<&str, Value> = HashMap::new();
    hints.insert("desktop-entry", Value::from("deskmate"));
    let reply = conn.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &("Deskmate", replace, icon, title, text, Vec::<&str>::new(), hints, 20000i32),
    )?;
    Ok(reply.body().deserialize::<u32>()?)
}

/// The tray icon, for as long as the connection lasts.
fn run(tx: Sender<Msg>, shared: Shared) -> Result<()> {
    let (req_tx, req_rx) = mpsc::channel::<Req>();
    let rev = Arc::new(AtomicU32::new(1));
    let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    let conn = zbus::blocking::connection::Builder::session()?
        .name(name.as_str())?
        .serve_at("/StatusNotifierItem", Item { tx: tx.clone(), shared: shared.clone(), icon: Mutex::new(pixmaps(&shared.lock().unwrap().clone())), req: Mutex::new(req_tx.clone()) })?
        .serve_at("/MenuBar", Menu { tx, shared: shared.clone(), rev: rev.clone(), req: Mutex::new(req_tx), known: Default::default(), faces: Default::default() })?
        .build()
        .context("d-bus session")?;
    let dbus = zbus::blocking::fdo::DBusProxy::new(&conn)?;
    let mut icon = icon_file(&shared.lock().unwrap().clone());
    // (nothing yet: the app menu's icon is seen to as soon as she's there)
    let mut last_identity = u32::MAX;
    let mut last_avatars: Option<(PathBuf, Vec<i32>)> = None;
    let mut watcher: Option<String> = None;
    let mut last_away: Option<bool> = None;
    let mut last_height: Option<i32> = None;
    let mut last_fps: Option<(u32, bool)> = None;
    let mut last_update = Default::default();
    let mut notif_id = 0u32;
    let mut told: Option<(String, std::time::Instant)> = None;
    loop {
        if conn.is_closed() {
            return Ok(());
        }
        // (re)register whenever the tray host (plasmashell) starts or restarts
        let owner = dbus
            .get_name_owner(zbus::names::BusName::try_from("org.kde.StatusNotifierWatcher")?)
            .ok()
            .map(|o| o.to_string());
        if owner != watcher {
            if owner.is_some() {
                match conn.call_method(
                    Some("org.kde.StatusNotifierWatcher"),
                    "/StatusNotifierWatcher",
                    Some("org.kde.StatusNotifierWatcher"),
                    "RegisterStatusNotifierItem",
                    &(name.as_str(),),
                ) {
                    Ok(_) => eprintln!("tray: icon added to the system tray"),
                    Err(e) => eprintln!("tray: couldn't register with the system tray: {e}"),
                }
            } else if watcher.is_some() {
                eprintln!("tray: system tray went away; will re-register when it's back");
            }
            watcher = owner;
        }

        if let Ok(Req::Notify) = req_rx.recv_timeout(Duration::from_millis(500)) {
            let s = shared.lock().unwrap().clone();
            match notify(&conn, &format!("{} — usage stats", s.name), &stats_text(&s), notif_id, &icon) {
                Ok(id) => notif_id = id,
                Err(e) => eprintln!("tray: no notification service: {e}\n{}", stats_text(&s)),
            }
        }

        let notice = shared.lock().unwrap().notice.take();
        if let Some(t) = notice {
            let _ = notify(&conn, "Deskmate", &t, 0, &icon);
        }
        // a different avatar: her name and portrait in the tray
        let s = shared.lock().unwrap().clone();
        let new_identity = s.identity != last_identity;
        if new_identity {
            last_identity = s.identity;
            icon = icon_file(&s);
            if let Err(e) = launcher_icon(&s) {
                eprintln!("icon: the app menu keeps the one it has: {e:#}");
            }
            if let Ok(item) = conn.object_server().interface::<_, Item>("/StatusNotifierItem") {
                *item.get().icon.lock().unwrap() = pixmaps(&s);
                let _ = zbus::block_on(Item::new_icon(item.signal_emitter()));
                let _ = zbus::block_on(Item::new_title(item.signal_emitter()));
            }
        }
        let (away, height, fps) = {
            let s = shared.lock().unwrap();
            (s.hidden || s.leaving, s.height_px.round() as i32, (s.fps_target, s.ease))
        };
        // another avatar chosen, or .vrm files added to or removed from the folder
        let avatars = conn.object_server().interface::<_, Menu>("/MenuBar").ok().map(|m| (s.avatar.clone(), m.get().avatars().into_iter().map(|a| a.0).collect::<Vec<i32>>()));
        let avatars_changed = avatars != last_avatars;
        if avatars_changed {
            if let Ok(m) = conn.object_server().interface::<_, Menu>("/MenuBar") {
                m.get().draw_faces();
            }
        }
        let changed = last_away != Some(away) || last_height != Some(height) || last_fps != Some(fps) || last_update != s.update || avatars_changed || new_identity;
        last_update = s.update.clone();
        last_height = Some(height);
        last_fps = Some(fps);
        if changed {
            last_away = Some(away);
            let r = rev.fetch_add(1, Ordering::SeqCst) + 1;
            if let Ok(menu) = conn.object_server().interface::<_, Menu>("/MenuBar") {
                let em = menu.signal_emitter();
                // the changed items' new properties (size checkmarks, hide/show label), then the
                // layouts, so a menu that's cached or even open updates
                let updated: Vec<(i32, HashMap<String, OwnedValue>)> = {
                    let m = menu.get();
                    let shown = avatars.iter().flat_map(|a| a.1.iter().copied());
                    [ID_TOGGLE, ID_UPDATE].into_iter().chain(SIZES.iter().map(|s| s.0)).chain(RATES.iter().map(|r| r.0)).chain([ID_EASE, ID_ICON_SAME]).chain(shown.clone().map(|i| ICONS + i)).chain(shown).map(|id| (id, m.props_of(id))).collect()
                };
                let _ = zbus::block_on(Menu::items_properties_updated(em, updated, Vec::new()));
                let _ = zbus::block_on(Menu::layout_updated(em, r, 0));
                let _ = zbus::block_on(Menu::layout_updated(em, r, ID_SIZE));
                let _ = zbus::block_on(Menu::layout_updated(em, r, ID_FPS));
                let _ = zbus::block_on(Menu::layout_updated(em, r, ID_AVATAR));
                let _ = zbus::block_on(Menu::layout_updated(em, r, ID_ICON));
            }
            last_avatars = avatars;
        }
        // the line shown on hover. The tray answers this by fetching everything again, pictures and
        // all, so the numbers in it are only brought up to date once a minute.
        let line = status_line(&s);
        if changed || told.as_ref().is_none_or(|(l, t)| *l != line && t.elapsed() >= TELL_EVERY) {
            told = Some((line, std::time::Instant::now()));
            if let Ok(item) = conn.object_server().interface::<_, Item>("/StatusNotifierItem") {
                let _ = zbus::block_on(Item::new_tool_tip(item.signal_emitter()));
            }
        }
    }
}

/// She couldn't start: say why, where it can be seen even without a terminal.
pub fn complain(why: &str) {
    if std::io::IsTerminal::is_terminal(&std::io::stderr()) {
        return;
    }
    if let Ok(conn) = zbus::blocking::Connection::session() {
        let _ = notify(&conn, "Deskmate couldn't start", why, 0, "dialog-information");
    }
}
