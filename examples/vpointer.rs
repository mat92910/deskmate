//! Test helper: a scripted virtual mouse for wlroots compositors (used to test grabbing in a
//! headless Sway). Reads commands from stdin: `move X Y`, `press`, `release`, `click3`, `sleep MS`.

use std::io::BufRead;
use std::time::{Duration, Instant};
use wayland_client::{
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_pointer, wl_registry, wl_seat},
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

struct S;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for S {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_seat::WlSeat, ()> for S {
    fn event(_: &mut Self, _: &wl_seat::WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<ZwlrVirtualPointerManagerV1, ()> for S {
    fn event(_: &mut Self, _: &ZwlrVirtualPointerManagerV1, _: <ZwlrVirtualPointerManagerV1 as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<ZwlrVirtualPointerV1, ()> for S {
    fn event(_: &mut Self, _: &ZwlrVirtualPointerV1, _: <ZwlrVirtualPointerV1 as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

fn main() {
    let w: u32 = std::env::var("VP_W").ok().and_then(|v| v.parse().ok()).unwrap_or(1600);
    let h: u32 = std::env::var("VP_H").ok().and_then(|v| v.parse().ok()).unwrap_or(900);
    let conn = Connection::connect_to_env().unwrap();
    let (globals, mut q) = registry_queue_init::<S>(&conn).unwrap();
    let qh = q.handle();
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=7, ()).unwrap();
    let mgr: ZwlrVirtualPointerManagerV1 = globals.bind(&qh, 1..=2, ()).unwrap();
    let vp = mgr.create_virtual_pointer(Some(&seat), &qh, ());
    let mut s = S;
    q.roundtrip(&mut s).unwrap();
    let t0 = Instant::now();
    let ms = || t0.elapsed().as_millis() as u32;
    let (mut x, mut y) = (0.0f64, 0.0f64);
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let p: Vec<&str> = line.split_whitespace().collect();
        match p.as_slice() {
            ["move", a, b] => {
                x = a.parse().unwrap();
                y = b.parse().unwrap();
                vp.motion_absolute(ms(), x as u32, y as u32, w, h);
                vp.frame();
            }
            ["glide", a, b, n] => {
                let (tx, ty): (f64, f64) = (a.parse().unwrap(), b.parse().unwrap());
                let n: u32 = n.parse().unwrap();
                for i in 1..=n {
                    let k = i as f64 / n as f64;
                    vp.motion_absolute(ms(), (x + (tx - x) * k) as u32, (y + (ty - y) * k) as u32, w, h);
                    vp.frame();
                    conn.flush().unwrap();
                    std::thread::sleep(Duration::from_millis(16));
                }
                x = tx;
                y = ty;
            }
            ["press"] => {
                vp.button(ms(), 0x110, wl_pointer::ButtonState::Pressed);
                vp.frame();
            }
            ["release"] => {
                vp.button(ms(), 0x110, wl_pointer::ButtonState::Released);
                vp.frame();
            }
            ["click3"] => {
                vp.button(ms(), 0x111, wl_pointer::ButtonState::Pressed);
                vp.frame();
                vp.button(ms(), 0x111, wl_pointer::ButtonState::Released);
                vp.frame();
            }
            ["sleep", m] => {
                conn.flush().unwrap();
                std::thread::sleep(Duration::from_millis(m.parse().unwrap()));
            }
            ["shot", f] => {
                conn.flush().unwrap();
                let _ = std::process::Command::new("grim").arg(f).status();
            }
            _ => {}
        }
        conn.flush().unwrap();
        q.roundtrip(&mut s).unwrap();
    }
}
