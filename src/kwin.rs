#![allow(dead_code)]
//! KDE Plasma integration. Wayland doesn't let apps see other windows, so we load a tiny KWin
//! script that reports window geometry, the usable screen area and the cursor over D-Bus.

use anyhow::{Context, Result};
use crate::link::Sender;
use crate::link::{Msg, Resize, Snapshot};

pub const SERVICE: &str = "org.deskmate.Deskmate";
const SCRIPT_NAME: &str = "deskmate";

const SCRIPT: &str = r#"
var lastCursor = 0;
var gone = null;
function collect() {
    var out = [];
    var stack = workspace.stackingOrder;
    for (var i = 0; i < stack.length; i++) {
        var w = stack[i];
        // (one that's just closing is still listed)
        if (!w || w.deleted || w === gone) continue;
        var g = w.frameGeometry;
        var onDesk = w.onAllDesktops;
        if (!onDesk && w.desktops) {
            for (var d = 0; d < w.desktops.length; d++) {
                if (w.desktops[d] == workspace.currentDesktop) { onDesk = true; }
            }
        }
        out.push({ id: String(w.internalId), x: g.x, y: g.y, w: g.width, h: g.height, z: i,
                   normal: !!w.normalWindow, min: !!w.minimized, full: !!w.fullScreen,
                   desk: !!onDesk, cls: String(w.resourceClass) });
    }
    var area = workspace.clientArea(KWin.MaximizeArea, workspace.activeScreen, workspace.currentDesktop);
    var screens = [];
    var list = workspace.screens || [];
    for (var s = 0; s < list.length; s++) {
        var o = list[s];
        var g = o.geometry;
        var a = workspace.clientArea(KWin.MaximizeArea, o, workspace.currentDesktop);
        screens.push({ name: String(o.name), x: g.x, y: g.y, w: g.width, h: g.height,
                       ax: a.x, ay: a.y, aw: a.width, ah: a.height });
    }
    var c = workspace.cursorPos;
    return JSON.stringify({ windows: out, screens: screens,
                            area: { x: area.x, y: area.y, w: area.width, h: area.height },
                            cursor: c ? { x: c.x, y: c.y } : null });
}
function send() {
    callDBus("org.deskmate.Deskmate", "/Windows", "org.deskmate.Deskmate", "Update", collect());
}
function hook(w) {
    if (!w) return;
    w.frameGeometryChanged.connect(send);
    if (w.minimizedChanged) w.minimizedChanged.connect(send);
    if (w.fullScreenChanged) w.fullScreenChanged.connect(send);
    if (w.desktopsChanged) w.desktopsChanged.connect(send);
}
var all = workspace.windowList();
for (var i = 0; i < all.length; i++) hook(all[i]);
workspace.windowAdded.connect(function (w) { hook(w); send(); });
workspace.windowRemoved.connect(function (w) { gone = w; send(); gone = null; });
workspace.windowActivated.connect(send);
workspace.currentDesktopChanged.connect(send);
if (workspace.screensChanged) workspace.screensChanged.connect(send);
if (workspace.virtualScreenGeometryChanged) workspace.virtualScreenGeometryChanged.connect(send);
if (workspace.stackingOrderChanged) workspace.stackingOrderChanged.connect(send);
if (workspace.cursorPosChanged) {
    workspace.cursorPosChanged.connect(function () {
        var n = Date.now();
        if (n - lastCursor > 40) { lastCursor = n; send(); }
    });
}
send();
"#;

struct Receiver {
    tx: Sender<Msg>,
}

#[zbus::interface(name = "org.deskmate.Deskmate")]
impl Receiver {
    fn update(&self, json: String) {
        match serde_json::from_str::<Snapshot>(&json) {
            Ok(s) => {
                let _ = self.tx.send(Msg::Snapshot(s));
            }
            Err(e) => eprintln!("kwin: bad update: {e}"),
        }
    }
    /// Fetch and install a newer version, if there is one. False if this copy can't.
    fn upgrade(&self) -> bool {
        crate::update::now()
    }
    fn quit(&self) {
        let _ = self.tx.send(Msg::Quit);
    }
    fn leave(&self) {
        let _ = self.tx.send(Msg::Leave);
    }
    fn toggle(&self) {
        let _ = self.tx.send(Msg::Toggle);
    }
    fn show(&self) {
        let _ = self.tx.send(Msg::Show);
    }
    /// Height in pixels; 0 = a step bigger, -1 = a step smaller.
    fn set_size(&self, px: i32) {
        let r = match px {
            0 => Resize::Bigger,
            -1 => Resize::Smaller,
            n => Resize::To(n as f32),
        };
        let _ = self.tx.send(Msg::Resize(r));
    }
    fn set_avatar(&self, path: String) {
        let _ = self.tx.send(Msg::Avatar(path.into()));
    }
}

/// Ask a running instance to hide or come back. Returns true if one answered.
pub fn send_toggle() -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else { return false };
    conn.call_method(Some(SERVICE), "/Windows", Some(SERVICE), "Toggle", &()).is_ok()
}

/// Is she running already? Then ask her to come back if she's hidden.
pub fn send_show() -> bool {
    if !is_running() {
        return false;
    }
    if let Ok(conn) = zbus::blocking::Connection::session() {
        // (a copy from before 1.10.1 doesn't know this one; it's running all the same)
        let _ = conn.call_method(Some(SERVICE), "/Windows", Some(SERVICE), "Show", &());
    }
    true
}

/// Ask a running instance to walk off and quit. Returns true if one answered.
pub fn send_leave() -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else { return false };
    conn.call_method(Some(SERVICE), "/Windows", Some(SERVICE), "Leave", &()).is_ok()
}

/// Ask a running instance to change her size (height in px; 0 bigger, -1 smaller).
pub fn send_size(px: i32) -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else { return false };
    conn.call_method(Some(SERVICE), "/Windows", Some(SERVICE), "SetSize", &(px,)).is_ok()
}

/// Ask a running instance to change into another avatar (a .vrm file). True if one answered.
pub fn send_avatar(path: &str) -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else { return false };
    conn.call_method(Some(SERVICE), "/Windows", Some(SERVICE), "SetAvatar", &(path,)).is_ok()
}

/// Is there a running instance?
pub fn is_running() -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else { return false };
    let Ok(bus) = zbus::blocking::fdo::DBusProxy::new(&conn) else { return false };
    SERVICE.try_into().is_ok_and(|n| bus.name_has_owner(n).unwrap_or(false))
}

/// Ask a running instance to update. True if one answered that it will.
pub fn send_update() -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else { return false };
    conn.call_method(Some(SERVICE), "/Windows", Some(SERVICE), "Upgrade", &()).is_ok_and(|r| r.body().deserialize().unwrap_or(false))
}

/// Ask a running instance to quit. Returns true if one answered.
pub fn send_quit() -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else { return false };
    conn.call_method(Some(SERVICE), "/Windows", Some(SERVICE), "Quit", &()).is_ok()
}

/// The connection others reach her by. Only one copy can have it at a time.
fn serve(tx: &Sender<Msg>) -> zbus::Result<zbus::blocking::Connection> {
    let conn = zbus::blocking::connection::Builder::session()?
        .allow_name_replacements(false)
        .replace_existing_names(false)
        .name(SERVICE)?
        .serve_at("/Windows", Receiver { tx: tx.clone() })?
        .build()?;
    if let Err(e) = load_script(&conn) {
        eprintln!("kwin: {e:#} — window tracking is off; she will use the bottom of the screen");
    }
    Ok(conn)
}

/// Another copy has the name already.
pub fn taken(e: &anyhow::Error) -> bool {
    matches!(e.downcast_ref::<zbus::Error>(), Some(zbus::Error::NameTaken))
}

/// Start the D-Bus service and load the KWin script. Runs on its own thread, which connects again
/// if the message bus cuts her off (it does that when its queues are full).
pub fn start(tx: Sender<Msg>) -> Result<()> {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<()>>();
    std::thread::spawn(move || {
        let mut conn = match serve(&tx) {
            Ok(conn) => {
                let _ = ready_tx.send(Ok(()));
                conn
            }
            Err(e) => {
                let _ = ready_tx.send(Err(e.into()));
                return;
            }
        };
        loop {
            conn.closed();
            eprintln!("d-bus: cut off; connecting again");
            let mut wait = 1;
            conn = loop {
                std::thread::sleep(std::time::Duration::from_secs(wait));
                match serve(&tx) {
                    Ok(c) => break c,
                    Err(zbus::Error::NameTaken) => {
                        eprintln!("d-bus: another copy has started meanwhile; leaving it to that one");
                        let _ = tx.send(Msg::Replaced);
                        return;
                    }
                    Err(e) => {
                        if wait == 1 {
                            eprintln!("d-bus: {e}; will keep trying");
                        }
                        wait = (wait * 2).min(30);
                    }
                }
            };
            eprintln!("d-bus: connected again");
        }
    });
    ready_rx.recv().context("kwin thread died")?
}

fn load_script(conn: &zbus::blocking::Connection) -> Result<()> {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    let path = format!("{dir}/deskmate-kwin.js");
    std::fs::write(&path, SCRIPT)?;
    // unload any copy left behind by a previous run
    let _ = conn.call_method(Some("org.kde.KWin"), "/Scripting", Some("org.kde.kwin.Scripting"), "unloadScript", &(SCRIPT_NAME,));
    let reply = conn
        .call_method(Some("org.kde.KWin"), "/Scripting", Some("org.kde.kwin.Scripting"), "loadScript", &(path.as_str(), SCRIPT_NAME))
        .context("loading the KWin script (is this KDE Plasma?)")?;
    let id: i32 = reply.body().deserialize()?;
    // Plasma 6 exposes the script at /Scripting/Script<N>; Plasma 5 used /<N>
    let run6 = conn.call_method(Some("org.kde.KWin"), format!("/Scripting/Script{id}").as_str(), Some("org.kde.kwin.Script"), "run", &());
    if run6.is_err() {
        conn.call_method(Some("org.kde.KWin"), format!("/{id}").as_str(), Some("org.kde.kwin.Script"), "run", &())
            .context("starting the KWin script")?;
    }
    Ok(())
}

pub fn unload() {
    if let Ok(conn) = zbus::blocking::Connection::session() {
        let _ = conn.call_method(Some("org.kde.KWin"), "/Scripting", Some("org.kde.kwin.Scripting"), "unloadScript", &(SCRIPT_NAME,));
    }
}
