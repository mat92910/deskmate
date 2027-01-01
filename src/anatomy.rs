//! Anatomy checks used by the tests that play every animation and transition: joint limits (what a
//! human body can bend to) and body parts passing through each other (limb capsules sized from the
//! actual mesh).

use crate::anim::{self, fk, Metrics, Pose, BONES};
use crate::model::Model;
use glam::{Quat, Vec3};

// ---------- joint limits ----------

/// Split `q` into a swing (moving `axis`) and a twist about `axis`; returns the swung axis and the
/// twist in degrees.
fn swing_twist(q: Quat, axis: Vec3) -> (Vec3, f32) {
    let v = Vec3::new(q.x, q.y, q.z);
    let p = axis * v.dot(axis);
    let tw = Quat::from_xyzw(p.x, p.y, p.z, q.w);
    let tw = if tw.length_squared() < 1e-12 { Quat::IDENTITY } else { tw.normalize() };
    let mut ang = 2.0 * tw.w.clamp(-1.0, 1.0).acos();
    if Vec3::new(tw.x, tw.y, tw.z).dot(axis) < 0.0 {
        ang = -ang;
    }
    if ang > std::f32::consts::PI {
        ang -= std::f32::consts::TAU;
    }
    if ang < -std::f32::consts::PI {
        ang += std::f32::consts::TAU;
    }
    (q * axis, ang.to_degrees())
}

fn over(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo { lo - v } else if v > hi { v - hi } else { 0.0 }
}

/// Every joint-limit excess in a pose, in degrees: (joint, excess, detail).
pub fn joints(p: &Pose, met: &Metrics) -> Vec<(String, f32, String)> {
    let mut out = Vec::new();
    let mut push = |name: &str, what: &str, v: f32, lo: f32, hi: f32| {
        let e = over(v, lo, hi);
        if e > 0.5 {
            out.push((format!("{name} {what}"), e, format!("{v:.0}° (range {lo:.0}..{hi:.0})")));
        }
    };
    let rest_dir = |b: usize, c: usize| (met.rest[c] - met.rest[b]).normalize_or(Vec3::NEG_Y);
    let deg = |x: f32| x.to_degrees();
    for (side, sx, hip, knee, foot, sh, ua, la, hand) in [("left", 1.0f32, 14, 15, 16, 6, 7, 8, 9), ("right", -1.0, 17, 18, 19, 10, 11, 12, 13)] {
        // hip: flexion (thigh forwards), abduction (outwards), rotation about the thigh
        let (fl, ab, rot) = anim::hip_angles(p.rot[hip], sx);
        push(&format!("{side} hip"), "flexion", fl, -35.0, 135.0);
        push(&format!("{side} hip"), "abduction", ab, -35.0, 60.0);
        // + = outwards; a flexed hip turns out further than a straight one
        push(&format!("{side} hip"), "rotation", rot, -40.0, if fl > 45.0 { 60.0 } else { 50.0 });
        // knee: a hinge — flexion only, barely any sideways bend or twist
        let a = rest_dir(knee, foot);
        let (d, tw) = swing_twist(p.rot[knee], a);
        push(&format!("{side} knee"), "flexion", deg((-d.z).atan2(-d.y)), -3.0, 160.0);
        push(&format!("{side} knee"), "sideways bend", deg(d.x.clamp(-1.0, 1.0).asin()), -8.0, 8.0);
        push(&format!("{side} knee"), "twist", tw, -20.0, 20.0);
        // ankle
        let (d, tw) = swing_twist(p.rot[foot], Vec3::Z);
        push(&format!("{side} ankle"), "pointing", deg((-d.y).atan2(d.z)), -30.0, 60.0);
        push(&format!("{side} ankle"), "roll", deg((d.x * sx).atan2(d.z)), -35.0, 35.0);
        push(&format!("{side} ankle"), "twist", tw, -30.0, 30.0);
        // collarbone
        let ang = deg(p.rot[sh].angle_between(Quat::IDENTITY));
        push(&format!("{side} collarbone"), "movement", ang, 0.0, 30.0);
        // shoulder: arm can't go far behind the body; twist within the humerus' range
        let a = rest_dir(ua, la);
        let (d, tw) = swing_twist(p.rot[ua], a);
        push(&format!("{side} shoulder"), "behind the body", deg((-d.z).clamp(-1.0, 1.0).asin()), -90.0, 60.0);
        push(&format!("{side} shoulder"), "rotation", tw, -110.0, 110.0);
        // across the body only in front of it
        let across = -(d.x * sx);
        if across > 0.25 && d.y < 0.5 {
            push(&format!("{side} shoulder"), "across the body without coming forward", deg(d.z.clamp(-1.0, 1.0).asin()), 10.0, 90.0);
        }
        // elbow: a hinge — flexion forwards (palms-down T-pose), forearm can turn (pronation)
        let a = rest_dir(la, hand);
        let (d, tw) = swing_twist(p.rot[la], a);
        let flex = deg(d.z.atan2(d.x * sx));
        push(&format!("{side} elbow"), "flexion", flex, -5.0, 155.0);
        push(&format!("{side} elbow"), "sideways bend", deg(d.y.clamp(-1.0, 1.0).asin()), -12.0, 12.0);
        push(&format!("{side} elbow"), "forearm turn", tw, -95.0, 95.0);
        // wrist: forearm rotation may be expressed here too
        let (d, tw) = swing_twist(p.rot[hand], Vec3::X * sx);
        push(&format!("{side} wrist"), "bend", deg((-d.y).atan2(d.x * sx)), -75.0, 85.0);
        push(&format!("{side} wrist"), "sideways", deg(d.z.atan2(d.x * sx)), -35.0, 35.0);
        push(&format!("{side} wrist"), "turn", tw, -95.0, 95.0);
    }
    // spine segments, neck and head
    for (name, b, lim, twl) in [("spine", 1usize, 35.0f32, 30.0f32), ("chest", 2, 30.0, 30.0), ("upper chest", 3, 25.0, 25.0)] {
        let (_, tw) = swing_twist(p.rot[b], Vec3::Y);
        push(name, "bend", deg(p.rot[b].angle_between(Quat::IDENTITY)), 0.0, lim.max(twl));
        push(name, "twist", tw, -twl, twl);
    }
    let nh = p.rot[4] * p.rot[5];
    let (d, tw) = swing_twist(nh, Vec3::Y);
    push("neck+head", "turn", tw, -85.0, 85.0);
    push("neck+head", "nod", deg(d.z.atan2(d.y)), -60.0, 70.0);
    push("neck+head", "tilt", deg(d.x.atan2(d.y)), -45.0, 45.0);
    out
}

// ---------- body parts passing through each other ----------

#[derive(Clone, Copy, Debug)]
struct Seg {
    name: &'static str,
    /// joints that define the segment; a single joint plus an offset for head/hands/feet
    a: usize,
    b: Option<usize>,
    off: Vec3,
}

const SEGS: &[Seg] = &[
    // across the hips, between the hip joints
    Seg { name: "pelvis", a: 14, b: Some(17), off: Vec3::ZERO },
    Seg { name: "belly", a: 1, b: Some(2), off: Vec3::ZERO },
    Seg { name: "chest", a: 2, b: Some(4), off: Vec3::ZERO },
    Seg { name: "head", a: 5, b: None, off: Vec3::new(0.0, 0.09, 0.0) },
    Seg { name: "left upper arm", a: 7, b: Some(8), off: Vec3::ZERO },
    Seg { name: "left forearm", a: 8, b: Some(9), off: Vec3::ZERO },
    Seg { name: "left hand", a: 9, b: None, off: Vec3::new(0.08, 0.0, 0.0) },
    Seg { name: "right upper arm", a: 11, b: Some(12), off: Vec3::ZERO },
    Seg { name: "right forearm", a: 12, b: Some(13), off: Vec3::ZERO },
    Seg { name: "right hand", a: 13, b: None, off: Vec3::new(-0.08, 0.0, 0.0) },
    Seg { name: "left thigh", a: 14, b: Some(15), off: Vec3::ZERO },
    Seg { name: "left shin", a: 15, b: Some(16), off: Vec3::ZERO },
    Seg { name: "left foot", a: 16, b: None, off: Vec3::new(0.0, -0.05, 0.13) },
    Seg { name: "right thigh", a: 17, b: Some(18), off: Vec3::ZERO },
    Seg { name: "right shin", a: 18, b: Some(19), off: Vec3::ZERO },
    Seg { name: "right foot", a: 19, b: None, off: Vec3::new(0.0, -0.05, 0.13) },
];

/// Which segment a bone's skin belongs to.
fn seg_of_bone(name: &str) -> Option<usize> {
    let s = |n: &str| SEGS.iter().position(|g| g.name == n);
    let side = if name.starts_with("left") { "left" } else if name.starts_with("right") { "right" } else { "" };
    match name {
        "hips" => s("pelvis"),
        "spine" => s("belly"),
        "chest" | "upperChest" => s("chest"),
        "neck" | "head" => s("head"),
        _ if name.ends_with("UpperArm") => s(&format!("{side} upper arm")),
        _ if name.ends_with("LowerArm") => s(&format!("{side} forearm")),
        _ if name.ends_with("Hand") || name.contains("Thumb") || name.contains("Index") || name.contains("Middle") || name.contains("Ring") || name.contains("Little") => s(&format!("{side} hand")),
        _ if name.ends_with("UpperLeg") => s(&format!("{side} thigh")),
        _ if name.ends_with("LowerLeg") => s(&format!("{side} shin")),
        _ if name.ends_with("Foot") || name.ends_with("Toes") => s(&format!("{side} foot")),
        _ => None,
    }
}

fn seg_points(g: &Seg, rot: &[Quat], pos: &[Vec3]) -> (Vec3, Vec3) {
    let a = pos[g.a];
    match g.b {
        Some(b) => (a, pos[b]),
        None => (a, a + rot[g.a] * g.off),
    }
}

fn seg_dist(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> f32 {
    seg_closest(p1, q1, p2, q2).0
}

/// Distance between two segments and where along each the closest points are (0..1).
fn seg_closest(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (f32, f32, f32) {
    // closest points between two segments
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    let (s, t);
    if a <= 1e-9 && e <= 1e-9 {
        return (r.length(), 0.0, 0.0);
    }
    if a <= 1e-9 {
        s = 0.0;
        t = (f / e).clamp(0.0, 1.0);
    } else {
        let c = d1.dot(r);
        if e <= 1e-9 {
            t = 0.0;
            s = (-c / a).clamp(0.0, 1.0);
        } else {
            let b = d1.dot(d2);
            let den = a * e - b * b;
            let mut s0 = if den > 1e-9 { ((b * f - c * e) / den).clamp(0.0, 1.0) } else { 0.0 };
            let mut t0 = (b * s0 + f) / e;
            if t0 < 0.0 {
                t0 = 0.0;
                s0 = (-c / a).clamp(0.0, 1.0);
            } else if t0 > 1.0 {
                t0 = 1.0;
                s0 = ((b - c) / a).clamp(0.0, 1.0);
            }
            s = s0;
            t = t0;
        }
    }
    (((p1 + d1 * s) - (p2 + d2 * t)).length(), s, t)
}

/// The body as capsules, with radii measured from the mesh around each bone.
pub struct Body {
    /// radius at each end of each segment (limbs taper)
    radius: Vec<(f32, f32)>,
    /// overlap each pair already has standing at rest (thighs touching, arms against the chest…)
    baseline: Vec<Vec<f32>>,
}

const SKIP: &[(&str, &str)] = &[
    ("pelvis", "belly"), ("belly", "chest"), ("chest", "head"),
    ("chest", "left upper arm"), ("chest", "right upper arm"), ("head", "left upper arm"), ("head", "right upper arm"),
    ("left upper arm", "left forearm"), ("left forearm", "left hand"),
    ("right upper arm", "right forearm"), ("right forearm", "right hand"),
    ("pelvis", "left thigh"), ("pelvis", "right thigh"),
    ("left thigh", "left shin"), ("left shin", "left foot"),
    ("right thigh", "right shin"), ("right shin", "right foot"),
];

impl Body {
    pub fn new(m: &Model, met: &Metrics) -> Body {
        let fi = anim::facing(m).inverse();
        let dy = met.hips_h - (fi * m.rest_world()[m.humanoid["hips"]].w_axis.truncate()).y;
        let names: std::collections::HashMap<usize, &str> = m.humanoid.iter().map(|(k, v)| (*v, k.as_str())).collect();
        let rest_pose = Pose::identity();
        let f = fk(&rest_pose, met);
        let mut dists: Vec<[Vec<f32>; 2]> = vec![[Vec::new(), Vec::new()]; SEGS.len()];
        // vertices are shared between a mesh's primitives: count each mesh once
        let mut seen_mesh = std::collections::HashSet::new();
        for pr in &m.prims {
            if !seen_mesh.insert(pr.mesh) {
                continue;
            }
            for (i, p) in pr.positions.iter().enumerate() {
                let (w, j) = pr.weights[i].iter().zip(pr.joints[i].iter()).fold((0.0f32, 0u32), |acc, (w, j)| if *w > acc.0 { (*w, *j) } else { acc });
                if w < 0.6 {
                    continue;
                }
                let Some(name) = names.get(&(j as usize)) else { continue };
                let Some(si) = seg_of_bone(name) else { continue };
                let mut v = fi * *p;
                v.y += dy;
                let (a, b) = seg_points(&SEGS[si], &f.rot, &f.pos);
                let (d, _, t) = seg_closest(v, v, a, b);
                dists[si][(t > 0.5) as usize].push(d);
            }
        }
        let med = |mut d: Vec<f32>| -> Option<f32> {
            if d.is_empty() {
                return None;
            }
            d.sort_by(|a, b| a.partial_cmp(b).unwrap());
            Some(d[d.len() / 2])
        };
        let radius: Vec<(f32, f32)> = dists
            .into_iter()
            .zip(SEGS)
            .map(|([d0, d1], g)| {
                // a hand is flat: its thickness, not the spread of its fingers
                if g.name.ends_with("hand") {
                    return (0.028, 0.025);
                }
                let r0 = med(d0);
                let r1 = med(d1).or(r0).unwrap_or(0.04);
                let r0 = r0.unwrap_or(r1);
                // a shoe: how wide it is, not how high its heel (they pass each other side by side)
                let (r0, r1) = if g.name.ends_with("foot") { (r0.min(met.shoe.half + 0.010), r1.min(met.shoe.half + 0.010)) } else { (r0, r1) };
                (r0.clamp(0.02, 0.16), r1.clamp(0.02, 0.16))
            })
            .collect();
        let mut body = Body { radius, baseline: vec![vec![0.0; SEGS.len()]; SEGS.len()] };
        let standing = anim::idle(0.0, (0.0, 0.0));
        for (i, j, pen) in body.overlaps(&standing, met) {
            body.baseline[i][j] = pen;
        }
        body
    }

    /// How much two parts may press into each other: flesh and cloth give a little, and a hand may rest on
    /// things.
    fn give(&self, i: usize, j: usize) -> f32 {
        let hand = SEGS[i].name.ends_with("hand") || SEGS[j].name.ends_with("hand");
        let rmin = self.radius[i].0.min(self.radius[i].1).min(self.radius[j].0).min(self.radius[j].1);
        let head = SEGS[i].name == "head" || SEGS[j].name == "head";
        let soft = if hand { 0.6 * rmin } else if head { 0.45 * rmin } else { 0.3 * rmin };
        self.baseline[i][j] + soft.max(0.015)
    }

    /// Move his arms out of his own armour: each is turned at the shoulder until nothing of it is inside his
    /// trunk, his helmet, his legs or the other arm.
    pub fn clear(&self, p: &mut Pose, met: &Metrics) {
        // (segments: 4 5 6 left upper arm, forearm, hand; 7 8 9 the right ones)
        const ARMS: [(usize, [usize; 3]); 2] = [(anim::L_UARM, [6, 5, 4]), (anim::R_UARM, [9, 8, 7])];
        for _ in 0..10 {
            let mut moved = 0.0f32;
            for (ua, own) in ARMS {
                let f = fk(p, met);
                let pts: Vec<(Vec3, Vec3)> = SEGS.iter().map(|g| seg_points(g, &f.rot, &f.pos)).collect();
                let shoulder = f.pos[ua];
                // everything that's in the way at once, each part having its say
                let mut turn = Vec3::ZERO;
                for i in own {
                    for j in 0..SEGS.len() {
                        if own.contains(&j) || SKIP.iter().any(|(a, b)| (SEGS[i].name == *a && SEGS[j].name == *b) || (SEGS[i].name == *b && SEGS[j].name == *a)) {
                            continue;
                        }
                        let (d, si, sj) = seg_closest(pts[i].0, pts[i].1, pts[j].0, pts[j].1);
                        let r = |k: usize, s: f32| self.radius[k].0 + (self.radius[k].1 - self.radius[k].0) * s;
                        let deep = r(i, si) + r(j, sj) - d - self.give(i, j) - 0.002;
                        if deep <= 0.0 {
                            continue;
                        }
                        let (c, o) = (pts[i].0.lerp(pts[i].1, si), pts[j].0.lerp(pts[j].1, sj));
                        // straight away from it, and rather forwards than back when there's nothing to choose
                        let away = ((c - o).normalize_or(Vec3::Z) + Vec3::Z * if j <= 2 { 0.5 } else { 0.1 }).normalize_or(Vec3::Z);
                        let arm = c - shoulder;
                        // (two arms share it)
                        let share = if (4..=9).contains(&j) { 0.55 } else { 1.0 };
                        turn += arm.cross(away) / arm.length_squared().max(0.02) * deep * share;
                    }
                }
                let a = turn.length();
                if a > 1e-5 {
                    let q = Quat::from_axis_angle(turn / a, a.min(0.35));
                    anim::set_world(p, met, ua, (q * f.rot[ua]).normalize());
                    moved = moved.max(a);
                }
            }
            if moved < 1e-4 {
                break;
            }
        }
    }

    fn overlaps(&self, p: &Pose, met: &Metrics) -> Vec<(usize, usize, f32)> {
        let f = fk(p, met);
        let pts: Vec<(Vec3, Vec3)> = SEGS.iter().map(|g| seg_points(g, &f.rot, &f.pos)).collect();
        let mut out = Vec::new();
        for i in 0..SEGS.len() {
            for j in (i + 1)..SEGS.len() {
                if SKIP.iter().any(|(a, b)| (SEGS[i].name == *a && SEGS[j].name == *b) || (SEGS[i].name == *b && SEGS[j].name == *a)) {
                    continue;
                }
                let (d, si, sj) = seg_closest(pts[i].0, pts[i].1, pts[j].0, pts[j].1);
                let ri = self.radius[i].0 + (self.radius[i].1 - self.radius[i].0) * si;
                let rj = self.radius[j].0 + (self.radius[j].1 - self.radius[j].0) * sj;
                let pen = ri + rj - d;
                if pen > 0.0 {
                    out.push((i, j, pen));
                }
            }
        }
        out
    }

    /// Body parts passing into each other beyond a soft touch: (pair, depth in cm).
    pub fn collisions(&self, p: &Pose, met: &Metrics) -> Vec<(String, f32)> {
        self.overlaps(p, met)
            .into_iter()
            .filter_map(|(i, j, pen)| {
                let excess = pen - self.give(i, j);
                (excess > 0.0).then(|| (format!("{} into {}", SEGS[i].name, SEGS[j].name), excess * 100.0))
            })
            .collect()
    }

    pub fn describe(&self) -> String {
        SEGS.iter().zip(&self.radius).map(|(g, r)| format!("{} {:.1}–{:.1} cm", g.name, r.0 * 100.0, r.1 * 100.0)).collect::<Vec<_>>().join(", ")
    }
}

#[allow(dead_code)]
pub fn bone_name(i: usize) -> &'static str {
    BONES[i]
}




#[cfg(test)]
mod search {
    use super::*;

    /// Search cross-legged hip/knee angles: within joint ranges, legs not passing through each
    /// other, feet tucked under the opposite knees. Prints the best few.
    #[test]
    #[ignore]
    fn search_cross_legged() {
        let Ok(m) = crate::model::load("/home/claude/work/Medea.vrm") else { return };
        let rig = crate::rig::Rig::new(&m);
        let met = anim::metrics(&m, &rig);
        let body = Body::new(&m, &met);
        fastrand::seed(9);
        let r = |lo: f32, hi: f32| lo + (hi - lo) * fastrand::f32();
        let mut best: Vec<(f32, [f32; 8])> = Vec::new();
        for _ in 0..6000 {
            let c = [r(0.02, 0.2), r(0.08, 0.22), r(0.12, 0.34), r(0.6, 1.6), r(0.02, 0.2), r(0.08, 0.22), r(0.08, 0.3), r(0.6, 1.6)];
            let raw = anim::sit_cross_with(0.0, 6.0, 12.0, &met, (0.0, 0.0), &c);
            let mut p = raw.clone();
            anim::limit(&mut p, &met);
            // the limits must not have had to change the legs
            let moved: f32 = (14..20).map(|i| raw.rot[i].angle_between(p.rot[i]).to_degrees()).sum();
            let coll: f32 = body.collisions(&p, &met).iter().map(|(_, cm)| cm).sum();
            let joints: f32 = joints(&p, &met).iter().map(|(_, e, _)| e).sum();
            // prefer feet well across, knees wide
            let f = fk(&p, &met);
            let wide = (0.42 - (f.pos[15].x - f.pos[18].x)).max(0.0);
            let score = coll * 5.0 + joints * 2.0 + moved + wide * 50.0 - (c[0] + c[4]) * 10.0;
            best.push((score, c));
            best.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            best.truncate(4);
        }
        for (s, c) in &best {
            let p = anim::sit_cross_with(0.0, 6.0, 12.0, &met, (0.0, 0.0), c);
            let f = fk(&p, &met);
            eprintln!("score {s:.2}: {:?}  collisions {:?} joints {:?}", c.map(|v| (v * 100.0).round() / 100.0), body.collisions(&p, &met), joints(&p, &met).iter().map(|j| j.0.clone()).collect::<Vec<_>>());
            eprintln!("   knees {:.2?} {:.2?}", f.pos[15], f.pos[18]);
        }
    }
}

#[cfg(test)]
mod hip_roundtrip {
    /// The anatomical hip angles read back what they were built from, both legs.
    #[test]
    fn hip_angles_round_trip() {
        for sx in [1.0f32, -1.0] {
            for (fl, ab, rot) in [(0.0, 0.0, 30.0), (90.0, 40.0, 45.0), (60.0, -10.0, -20.0), (110.0, 30.0, 10.0)] {
                let q = crate::anim::hip_from_angles(fl, ab, rot, sx);
                let (f2, a2, r2) = crate::anim::hip_angles(q, sx);
                assert!((f2 - fl).abs() < 0.5 && (a2 - ab).abs() < 0.5 && (r2 - rot).abs() < 0.5, "{sx}: {:?} -> {:?}", (fl, ab, rot), (f2, a2, r2));
            }
        }
        // left leg turned out = kneecap towards +X
        let q = crate::anim::hip_from_angles(0.0, 0.0, 30.0, 1.0);
        assert!((q * glam::Vec3::Z).x > 0.3);
    }
}

#[cfg(test)]
mod search_cb {
    use super::*;
    #[test]
    #[ignore]
    fn search_cross_body() {
        let Ok(m) = crate::model::load("/home/claude/work/Medea.vrm") else { return };
        let rig = crate::rig::Rig::new(&m);
        let met = anim::metrics(&m, &rig);
        let body = Body::new(&m, &met);
        fastrand::seed(4);
        let r = |lo: f32, hi: f32| lo + (hi - lo) * fastrand::f32();
        let mut best: Vec<(f32, [f32; 5])> = Vec::new();
        for _ in 0..4000 {
            let g = [r(0.3, 0.95), r(-0.07, 0.03), r(0.0, 0.09), r(-0.3, 1.2), r(-0.8, 1.0)];
            let mut worst = 0.0f32;
            // the whole stretch, in and out
            for i in 0..60 {
                let at = i as f32 * 0.1;
                let mut p = anim::cross_body_with(0.3, at, 6.0, (0.0, 0.0), &met, 1.0, g);
                anim::limit(&mut p, &met);
                let c: f32 = body.collisions(&p, &met).iter().map(|(_, cm)| cm).sum::<f32>() + joints(&p, &met).iter().map(|(_, e, _)| e).sum::<f32>();
                worst = worst.max(c);
            }
            // the hand must actually reach the arm
            let p = anim::cross_body_with(0.3, 3.0, 6.0, (0.0, 0.0), &met, 1.0, g);
            let f = fk(&p, &met);
            let reach = (f.pos[9] - f.pos[11].lerp(f.pos[12], g[0])).length();
            best.push((worst + (reach - 0.12).max(0.0) * 100.0, g));
            best.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            best.truncate(4);
        }
        for (s, g) in &best {
            eprintln!("score {s:.2}: {:?}", g.map(|v| (v * 100.0).round() / 100.0));
        }
    }
}

#[cfg(test)]
mod scan_tri {
    use super::*;
    #[test]
    #[ignore]
    fn scan_triceps() {
        let Ok(m) = crate::model::load("/home/claude/work/Medea.vrm") else { return };
        let rig = crate::rig::Rig::new(&m);
        let met = anim::metrics(&m, &rig);
        let body = Body::new(&m, &met);
        let mut worst = (0.0f32, String::new());
        for dur in [5.0f32, 5.75, 6.5] {
            for side in [1.0f32, -1.0] {
                for yaw in [-60.0f32, -30.0, 0.0, 30.0, 60.0] {
                    for pitch in [-30.0f32, 0.0, 30.0] {
                        for i in 0..=130 {
                            let at = dur * i as f32 / 130.0;
                            let mut p = anim::triceps(1.7, at, dur, (yaw, pitch), &met, side);
                            anim::limit(&mut p, &met);
                            for (w, cm) in body.collisions(&p, &met) {
                                if cm > worst.0 {
                                    worst = (cm, format!("{w} {cm:.1}cm dur {dur} side {side} look ({yaw},{pitch}) at {at:.2} (k {:.2})", (at / dur)));
                                }
                            }
                        }
                    }
                }
            }
        }
        eprintln!("worst: {}", worst.1);
    }

    /// Look for numbers for the poses in `moves` that touch nothing, on every avatar in MODELS (run by hand).
    #[test]
    #[ignore]
    fn search_moves() {
        use crate::moves::*;
        let ms: Vec<_> = std::env::var("MODELS").unwrap().split(',').map(|p| crate::model::load(p).unwrap()).collect();
        let bodies: Vec<_> = ms.iter().map(|m| { let met = anim::metrics(m, &crate::rig::Rig::new(m)); let b = Body::new(m, &met); (met, b) }).collect();
        // how bad a pose is through its whole length: (overlap, m; joints out of range, degrees)
        let score = |f: &dyn Fn(f32, &Metrics) -> Pose, times: &[f32], show: bool| {
            let mut sum = 0.0f32;
            for (met, b) in &bodies {
                let mut worst = std::collections::BTreeMap::new();
                for &at in times {
                    let p = f(at, met);
                    for (i, j, pen) in b.overlaps(&p, met) {
                        let e = worst.entry(format!("{} / {}", SEGS[i].name, SEGS[j].name)).or_insert((0.0f32, 0.0));
                        if pen - b.baseline[i][j] > e.0 { *e = (pen - b.baseline[i][j], at); }
                    }
                    for (n, ex, _) in joints(&p, met) {
                        let e = worst.entry(n).or_insert((0.0f32, 0.0));
                        if ex * 0.004 > e.0 { *e = (ex * 0.004, at); }
                    }
                }
                for (n, (w, at)) in worst {
                    if show && w > 0.005 { println!("  {n}: {:.1} at {at:.2}", w * 100.0); }
                    sum += (w - 0.005).max(0.0);
                }
            }
            sum
        };
        let times: Vec<f32> = (0..24).map(|i| i as f32 * 0.1).chain([4.0, 5.0]).collect();
        fn hunt<const N: usize>(start: [f32; N], reach: [f32; N], n: usize, cost: &dyn Fn(&[f32; N]) -> f32) -> [f32; N] {
            let far = |g: &[f32; N]| (0..N).map(|i| ((g[i] - start[i]) / reach[i].max(1e-6)).powi(2)).sum::<f32>();
            let mut best = start;
            let mut bs = cost(&best);
            for k in 0..n {
                let w = if k < n / 2 { 0.7 } else { 0.2 };
                let mut g = best;
                for i in 0..N { if fastrand::u8(0..3) == 0 { g[i] = (g[i] + (fastrand::f32() - 0.5) * 2.0 * reach[i] * w).clamp(start[i] - 2.0 * reach[i], start[i] + 2.0 * reach[i]); } }
                let c = cost(&g) + 0.0012 * far(&g);
                if c < bs { bs = c; best = g; }
            }
            best
        }
        fastrand::seed(2);
        let n = std::env::var("N").ok().and_then(|n| n.parse().ok()).unwrap_or(4000);
        match std::env::var("WHAT").unwrap().as_str() {
            "hug" => {
                let f = |g: &[f32; 9], show| { let g = *g; score(&move |at, met: &Metrics| hug_with(1.0 + at, at, 11.0, met, (0.0, 0.0), &g), &times, show) };
                println!("now {:.3}", f(&HUG, true));
                let b = hunt(HUG, [8.0, 0.05, 0.02, 0.2, 0.03, 0.03, 0.5, 0.5, 0.25], n, &|g| f(g, false));
                println!("best {b:.3?} {:.3}", f(&b, true));
            }
            "over" => {
                let f = |g: &[f32; 10], show| { let g = *g; score(&move |at, met: &Metrics| over_with(1.0 + at, at, 11.0, met, (0.0, 0.0), &g), &times, show) };
                println!("now {:.3}", f(&OVER, true));
                let b = hunt(OVER, [0.12, 0.05, 0.05, 0.05, 0.25, 0.3, 5.0, 10.0, 0.03, 0.05], n, &|g| f(g, false));
                println!("best {b:.3?} {:.3}", f(&b, true));
            }
            _ => {
                let f = |g: &[f32; 7], show| { let g = *g; score(&move |at, met: &Metrics| think_with(1.0, at, 5.6, (0.0, 0.0), met, g), &times, show) };
                println!("now {:.3}", f(&THINK, true));
            }
        }
    }
}
