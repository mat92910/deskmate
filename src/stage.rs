//! From the desktop's pixels to her world and back: which edges she can stand on, and which part of her the
//! mouse is on. The same on every system.

use crate::anim::Part;
use crate::brain::{Region, Surface, SurfaceId};
use crate::link::{Snapshot, Win};
use crate::model::Model;
use crate::rig::Rig;
use glam::Vec2;

/// world y = (Y_REF - global y) / ppm; far below any real monitor layout
pub const Y_REF: f64 = 20000.0;

pub fn debug() -> bool {
    std::env::var_os("MEDEA_DEBUG").is_some()
}

/// Tell the tray who she is now: name, file and portrait.
pub fn set_identity(shared: &crate::status::Shared, path: &std::path::Path, m: &Model) {
    let mut s = shared.lock().unwrap();
    s.avatar = path.to_path_buf();
    s.name = crate::avatars::name(path);
    s.portrait = m.thumbnail.and_then(|t| m.textures.get(t)).map(|t| std::sync::Arc::new((t.width, t.height, t.rgba.clone())));
    s.identity += 1;
}

/// Whose face is the app's icon from now on (none: whoever she is). It's fetched in the background.
pub fn set_icon(shared: &crate::status::Shared, who: Option<std::path::PathBuf>) {
    {
        let mut s = shared.lock().unwrap();
        s.icon = who.clone();
        s.face = None;
        if who.is_none() {
            s.identity += 1;
        }
    }
    let Some(path) = who else { return };
    let shared = shared.clone();
    std::thread::spawn(move || {
        // (an avatar without a portrait gets the app's own picture)
        let face = crate::avatars::portrait(&path).or_else(crate::status::own_picture).map(std::sync::Arc::new);
        let mut s = shared.lock().unwrap();
        // (unless something else has been chosen meanwhile)
        if s.icon.as_ref() == Some(&path) {
            s.face = face;
            s.identity += 1;
        }
    });
}

/// The same, chosen from the menu: it's remembered.
pub fn choose_icon(shared: &crate::status::Shared, who: Option<std::path::PathBuf>) {
    crate::stats::Settings { icon: who.as_ref().map(|p| p.to_string_lossy().into_owned()), ..crate::stats::Settings::load() }.save();
    set_icon(shared, who);
}

/// The one chosen last time.
pub fn restore_icon(shared: &crate::status::Shared) {
    if let Some(p) = crate::stats::Settings::load().icon.and_then(|p| crate::avatars::saved(&p)) {
        set_icon(shared, Some(p));
    }
}

/// Which grab "part" each node belongs to.
pub fn map_parts(m: &Model) -> Vec<Option<Part>> {
    let mut by_node = std::collections::HashMap::new();
    for (name, &n) in &m.humanoid {
        by_node.insert(n, name.as_str());
    }
    (0..m.nodes.len())
        .map(|i| {
            let mut cur = Some(i);
            let first_non_humanoid = !by_node.contains_key(&i);
            while let Some(c) = cur {
                if let Some(name) = by_node.get(&c) {
                    let n = *name;
                    let arm = |p: &str| n.starts_with(p) && (n.contains("Arm") || n.contains("Hand") || n.contains("Shoulder") || is_finger(n));
                    let leg = |p: &str| n.starts_with(p) && (n.contains("Leg") || n.contains("Foot") || n.contains("Toes"));
                    return Some(if n == "head" || n == "neck" || n.contains("Eye") || n == "jaw" {
                        Part::Head
                    } else if arm("left") {
                        Part::LeftArm
                    } else if arm("right") {
                        Part::RightArm
                    } else if n == "leftUpperLeg" {
                        if first_non_humanoid { Part::Body } else { Part::LeftLeg }
                    } else if n == "rightUpperLeg" {
                        if first_non_humanoid { Part::Body } else { Part::RightLeg }
                    } else if leg("left") {
                        Part::LeftLeg
                    } else if leg("right") {
                        Part::RightLeg
                    } else {
                        Part::Body
                    });
                }
                cur = m.nodes[c].parent;
            }
            None
        })
        .collect()
}

fn is_finger(n: &str) -> bool {
    ["Thumb", "Index", "Middle", "Ring", "Little"].iter().any(|f| n.contains(f))
}

/// Monitors (as `rects`: x, y, width, height), floors and window edges in world coordinates. `ppm`: how
/// many of the desktop's pixels make a metre; `height`: how tall she is.
pub fn lay_out(snapshot: &Snapshot, rects: &[(f64, f64, f64, f64)], ppm: f32, height: f32) -> (Vec<Region>, Vec<Surface>) {
    let ppm = ppm as f64;
    let char_h_px = height as f64 * ppm;
    let gx_to_world = |gx: f64| (gx / ppm) as f32;
    let gy_to_world = |gy: f64| ((Y_REF - gy) / ppm) as f32;
    let mut regions = Vec::new();
    let mut out = Vec::new();
    for (i, &(x, y, w, h)) in rects.iter().enumerate() {
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        regions.push(Region { x0: gx_to_world(x), x1: gx_to_world(x + w), y0: gy_to_world(y + h), y1: gy_to_world(y) });
        // floor = bottom of the usable area of this screen (top of its panel), else the screen bottom
        let screen = snapshot.screens.iter().find(|s| (s.x - x).abs() < 2.0 && (s.y - y).abs() < 2.0);
        let mut floor = y + h;
        if let Some(s) = screen {
            let b = s.ay + s.ah;
            if b > y + h * 0.5 && b <= y + h {
                floor = b;
            }
        } else if snapshot.screens.is_empty() {
            if let Some(a) = &snapshot.area {
                let b = a.y + a.h;
                if a.x >= x - 1.0 && a.x < x + w && b > y + h * 0.5 && b <= y + h {
                    floor = b;
                }
            }
        }
        out.push(Surface { id: SurfaceId::Floor(i), y: gy_to_world(floor), x0: gx_to_world(x), x1: gx_to_world(x + w), win_x: gx_to_world(x) });
    }
    // window top edges, clipped to each monitor, minus parts covered by windows above them
    let wins: Vec<&Win> = snapshot
        .windows
        .iter()
        .filter(|w| w.normal && !w.min && !w.full && w.desk && w.w > 150.0 && w.h > 80.0 && !w.cls.contains("deskmate"))
        .collect();
    for win in &wins {
        let top = win.y;
        for &(ox, oy, ow, oh) in rects {
            let floor = out
                .iter()
                .find(|s| matches!(s.id, SurfaceId::Floor(_)) && (s.x0 - gx_to_world(ox)).abs() < 1e-3)
                .map(|s| Y_REF - s.y as f64 * ppm)
                .unwrap_or(oy + oh);
            if top < oy + char_h_px * 0.55 || top >= floor - 10.0 {
                continue;
            }
            let (s0, e0) = (win.x.max(ox), (win.x + win.w).min(ox + ow));
            if e0 - s0 < 60.0 {
                continue;
            }
            let mut spans = vec![(s0, e0)];
            for o2 in &wins {
                if o2.z <= win.z || !(o2.y < top + 4.0 && o2.y + o2.h > top - 4.0) {
                    continue;
                }
                let (a, b) = (o2.x, o2.x + o2.w);
                spans = spans
                    .into_iter()
                    .flat_map(|(s, e)| {
                        if a >= e || b <= s {
                            return vec![(s, e)];
                        }
                        let mut v = Vec::new();
                        if a > s {
                            v.push((s, a));
                        }
                        if b < e {
                            v.push((b, e));
                        }
                        v
                    })
                    .collect();
            }
            for (s, e) in spans {
                if e - s > 60.0 {
                    out.push(Surface {
                        id: SurfaceId::Window(win.id.clone()),
                        y: gy_to_world(top),
                        x0: gx_to_world(s) + 0.12,
                        x1: gx_to_world(e) - 0.12,
                        win_x: gx_to_world(win.x),
                    });
                }
            }
        }
    }
    (regions, out)
}

/// Which body part is under a world point (front-most skinned vertex within a few pixels).
pub fn pick(rig: &mut Rig, model: &Model, part_of_node: &[Option<Part>], ppm: f32, p: Vec2) -> Option<Part> {
    rig.skin(model);
    let r = 10.0 / ppm;
    let mut best: Option<(f32, Part)> = None;
    for (pi, prim) in model.prims.iter().enumerate() {
        if crate::pethand::is_hand(prim) {
            continue;
        }
        for (vi, v) in rig.verts[pi].iter().enumerate() {
            let d = Vec2::new(v.pos[0] - p.x, v.pos[1] - p.y).length();
            if d > r {
                continue;
            }
            let j = prim.joints[vi];
            let w = prim.weights[vi];
            let mut k = 0;
            for i in 1..4 {
                if w[i] > w[k] {
                    k = i;
                }
            }
            if let Some(part) = part_of_node[j[k] as usize] {
                let score = v.pos[2] - d * 2.0;
                if best.map(|b| score > b.0).unwrap_or(true) {
                    best = Some((score, part));
                }
            }
        }
    }
    rig.forget();
    best.map(|b| b.1)
}
