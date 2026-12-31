//! Procedural animation. Poses are written in a "canonical" frame: the character faces +Z (towards
//! the viewer), +Y is up and her left hand is at +X. All rotations are local, relative to the
//! parent bone, in the normalized T-pose that VRM 0.x guarantees.
//!
//! Every idle action is a target pose blended over the live base pose (standing idle or sitting) with a
//! smooth envelope, so actions start and end exactly on the base pose and nothing snaps.

use crate::model::Model;
use crate::rig::Rig;
use glam::{Mat3, Quat, Vec2, Vec3};
use std::f32::consts::PI;

pub const BONES: &[&str] = &[
    "hips", "spine", "chest", "upperChest", "neck", "head",
    "leftShoulder", "leftUpperArm", "leftLowerArm", "leftHand",
    "rightShoulder", "rightUpperArm", "rightLowerArm", "rightHand",
    "leftUpperLeg", "leftLowerLeg", "leftFoot",
    "rightUpperLeg", "rightLowerLeg", "rightFoot",
];
const NB: usize = 20;
/// Parent of each bone in BONES (-1 = root).
const PARENT: [i8; NB] = [-1, 0, 1, 2, 3, 4, 3, 6, 7, 8, 3, 10, 11, 12, 0, 14, 15, 0, 17, 18];
const FINGERS: &[&str] = &["Index", "Middle", "Ring", "Little"];

// bone indices
pub const HIPS: usize = 0;
pub const HEAD: usize = 5;
pub const L_UARM: usize = 7;
#[allow(dead_code)]
pub const L_LARM: usize = 8;
pub const L_HAND: usize = 9;
pub const R_UARM: usize = 11;
pub const R_LARM: usize = 12;
pub const R_HAND: usize = 13;
pub const L_ULEG: usize = 14;
pub const L_LLEG: usize = 15;
pub const R_ULEG: usize = 17;
pub const R_LLEG: usize = 18;

pub fn bi(name: &str) -> usize {
    BONES.iter().position(|b| *b == name).expect("bone")
}

fn mirror_index(i: usize) -> usize {
    match i {
        6..=9 => i + 4,
        10..=13 => i - 4,
        14..=16 => i + 3,
        17..=19 => i - 3,
        _ => i,
    }
}

fn mirror_q(q: Quat) -> Quat {
    Quat::from_xyzw(q.x, -q.y, -q.z, q.w)
}

/// A sword or a shield: on his back, or in his hand.
#[derive(Clone, Copy, Debug)]
pub struct Gear {
    /// 0 on his back, 1 in his hand
    pub w: f32,
    /// where it is in that hand, against the hand
    pub pos: Vec3,
    pub rot: Quat,
}

impl Gear {
    const PUT_AWAY: Gear = Gear { w: 0.0, pos: Vec3::ZERO, rot: Quat::IDENTITY };
    fn blend(&self, o: &Gear, t: f32) -> Gear {
        let w = self.w + (o.w - self.w) * t;
        // (put away, there's no telling how he'd hold it)
        let k = if self.w <= 0.0 { 1.0 } else if o.w <= 0.0 { 0.0 } else { t };
        Gear { w, pos: self.pos.lerp(o.pos, k), rot: self.rot.slerp(o.rot, k) }
    }
}

pub const EXPRS: &[&str] = &["blink", "joy", "angry", "sorrow", "fun", "surprised", "a", "o", "blink_l"];

/// How a crossfade schedules the arms against the legs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Together,
    ArmsFirst,
    LegsFirst,
}

#[derive(Clone)]
pub struct Pose {
    pub rot: Vec<Quat>,
    pub hips: Vec3,
    /// 0 = relaxed, 1 = fist (left, right)
    pub curl: [f32; 2],
    /// 1 = index finger stays straight while the others curl (pointing)
    pub point: [f32; 2],
    /// how far the toes are bent up (degrees; left, right), as in pushing off
    pub toes: [f32; 2],
    pub expr: Vec<f32>,
    /// whole-body rotation about the hips (lying down), canonical frame
    pub body: Quat,
    /// world offset of the whole body (sitting drops the hips onto the edge)
    pub offset: Vec3,
    /// how hard she wags her tail, if she has one (0..1)
    pub wag: f32,
    /// the sword (in his right hand) and the shield (in his left), if he has them
    pub gear: [Gear; 2],
}

impl Pose {
    pub fn identity() -> Self {
        Pose {
            rot: vec![Quat::IDENTITY; NB],
            hips: Vec3::ZERO,
            curl: [0.34, 0.34],
            point: [0.0, 0.0],
            toes: [0.0, 0.0],
            expr: vec![0.0; EXPRS.len()],
            body: Quat::IDENTITY,
            offset: Vec3::ZERO,
            wag: 0.0,
            gear: [Gear::PUT_AWAY; 2],
        }
    }
    pub fn set(&mut self, b: &str, q: Quat) -> &mut Self {
        self.rot[bi(b)] = q;
        self
    }
    pub fn mul(&mut self, b: &str, q: Quat) -> &mut Self {
        let i = bi(b);
        self.rot[i] = q * self.rot[i];
        self
    }
    pub fn e(&mut self, name: &str, w: f32) -> &mut Self {
        if let Some(i) = EXPRS.iter().position(|x| *x == name) {
            self.expr[i] = w;
        }
        self
    }
    pub fn blend(&self, o: &Pose, t: f32) -> Pose {
        let t = t.clamp(0.0, 1.0);
        let l = |a: f32, b: f32| a + (b - a) * t;
        Pose {
            rot: self.rot.iter().zip(&o.rot).map(|(a, b)| a.slerp(*b, t)).collect(),
            hips: self.hips.lerp(o.hips, t),
            curl: [l(self.curl[0], o.curl[0]), l(self.curl[1], o.curl[1])],
            point: [l(self.point[0], o.point[0]), l(self.point[1], o.point[1])],
            toes: [l(self.toes[0], o.toes[0]), l(self.toes[1], o.toes[1])],
            expr: self.expr.iter().zip(&o.expr).map(|(a, b)| l(*a, *b)).collect(),
            body: self.body.slerp(o.body, t),
            offset: self.offset.lerp(o.offset, t),
            wag: l(self.wag, o.wag),
            gear: [self.gear[0].blend(&o.gear[0], t), self.gear[1].blend(&o.gear[1], t)],
        }
    }
    /// Crossfade with the arms and the legs on separate schedules. `k` is linear 0..1.
    pub fn blend_staged(&self, o: &Pose, k: f32, stage: Stage, met: &Metrics) -> Pose {
        let early = smooth(k / 0.55);
        let late = smooth((k - 0.4) / 0.6);
        let even = smooth(k);
        let (arms, legs) = match stage {
            Stage::Together => (even, even),
            Stage::ArmsFirst => (early, late),
            Stage::LegsFirst => (late, early),
        };
        let mut p = self.blend(o, even);
        for i in 0..NB {
            let w = match i {
                6..=13 => arms,
                0 | 14..=19 => legs,
                _ => even,
            };
            p.rot[i] = self.rot[i].slerp(o.rot[i], w);
        }
        if stage != Stage::Together {
            // Arms going to or from sitting/lying move by direction along an arc that swings out
            // and forwards, away from the body, elbow bending on the way, rather than along
            // whatever path blending the rotations takes (which can sweep a hand through a leg or
            // a forearm through the head).
            for (ua, sx) in [(7usize, 1.0f32), (11, -1.0)] {
                let (u0, l0) = limb_dirs(self, met, ua);
                let (u1, l1) = limb_dirs(o, met, ua);
                // up, out and forwards: hands lift off whatever they rest on before travelling
                let out = Vec3::new(sx * 0.55, 0.45, 0.7);
                let um = (u0 + u1 + out * 1.1).normalize_or(out);
                let lm = (um * 0.3 + Vec3::new(sx * 0.1, 0.8, 0.55)).normalize();
                let w = arms;
                limb(&mut p, met, ua, arc(&[u0, um, u1], w), arc(&[l0, lm, l1], w));
                // land exactly on the start and end poses
                for b in [ua, ua + 1] {
                    let w0 = smooth(1.0 - w / 0.1);
                    let w1 = smooth((w - 0.9) / 0.1);
                    p.rot[b] = p.rot[b].slerp(self.rot[b], w0).slerp(o.rot[b], w1);
                }
            }
        }
        // crossed legs come apart (or go together) one at a time, knee lifting on the way
        if legs_crossed(self, met) || legs_crossed(o, met) {
            let (first, second) = if legs_crossed(self, met) {
                let (lo, hi) = legs_in_order(self, met);
                (hi, lo)
            } else {
                legs_in_order(o, met)
            };
            // legs move on the legs' schedule (after the hands when getting up, before them when
            // sitting down)
            let kl = match stage {
                Stage::Together => k,
                Stage::ArmsFirst => ((k - 0.4) / 0.6).clamp(0.0, 1.0),
                Stage::LegsFirst => (k / 0.6).clamp(0.0, 1.0),
            };
            for (leg, w) in [(first, smooth(kl / 0.6)), (second, smooth((kl - 0.4) / 0.6))] {
                let (u0, l0) = limb_dirs(self, met, leg);
                let (u1, l1) = limb_dirs(o, met, leg);
                let (um, lm) = knee_lift(leg)[0];
                limb(&mut p, met, leg, arc(&[u0, um, u1], w), arc(&[l0, lm, l1], w));
                for b in [leg, leg + 1] {
                    let w0 = smooth(1.0 - w / 0.1);
                    let w1 = smooth((w - 0.9) / 0.1);
                    p.rot[b] = p.rot[b].slerp(self.rot[b], w0).slerp(o.rot[b], w1);
                }
            }
        }
        // hands that rest on the knees before and after stay on the knees while the legs move;
        // hands leaving the knees ride on them until the arms' turn to move comes
        let (from_knees, to_knees) = (hands_on_own_knees(self, met), hands_on_own_knees(o, met));
        if from_knees && to_knees {
            hands_on_knees(&mut p, met, 0.0);
        } else if from_knees && arms < 1.0 {
            let mut riding = p.clone();
            hands_on_knees(&mut riding, met, 0.015);
            for i in 6..=13 {
                p.rot[i] = riding.rot[i].slerp(p.rot[i], arms);
            }
        }
        let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
        p.curl = [l(self.curl[0], o.curl[0], arms), l(self.curl[1], o.curl[1], arms)];
        p.point = [l(self.point[0], o.point[0], arms), l(self.point[1], o.point[1], arms)];
        p.toes = [l(self.toes[0], o.toes[0], legs), l(self.toes[1], o.toes[1], legs)];
        p.hips = self.hips.lerp(o.hips, legs);
        p.offset = self.offset.lerp(o.offset, legs);
        p.body = self.body.slerp(o.body, legs);
        p
    }

    /// Left/right mirror image.
    pub fn mirrored(&self) -> Pose {
        let mut p = self.clone();
        for i in 0..NB {
            p.rot[mirror_index(i)] = mirror_q(self.rot[i]);
        }
        p.hips.x = -self.hips.x;
        p.curl = [self.curl[1], self.curl[0]];
        p.point = [self.point[1], self.point[0]];
        p.toes = [self.toes[1], self.toes[0]];
        p.body = mirror_q(self.body);
        p.offset.x = -self.offset.x;
        p
    }
}

pub fn rx(d: f32) -> Quat {
    Quat::from_rotation_x(d.to_radians())
}
pub fn ry(d: f32) -> Quat {
    Quat::from_rotation_y(d.to_radians())
}
pub fn rz(d: f32) -> Quat {
    Quat::from_rotation_z(d.to_radians())
}
fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Body measurements used to place poses.
#[derive(Clone, Copy)]
pub struct Metrics {
    pub hips_h: f32,
    pub height: f32,
    /// rest-pose joint positions of BONES, canonical frame, model origin at the feet
    pub rest: [Vec3; NB],
    /// how thick the body is around each bone near its far joint (knee for a thigh, elbow for an
    /// upper arm…), measured from the mesh: used to place hands *on* things rather than in them
    pub thick: [f32; NB],
    pub shoe: Shoe,
    /// a knight in full armour: where his sword and shield hang (against his upper chest), and how much
    /// room his armour takes up
    pub armed: Option<Armed>,
    /// she wears a big hat: no arms straight up over her head
    pub hat: bool,
    /// she wears a skirt that ends above her knees: she keeps to the moves that suit it
    pub skirt: bool,
    /// or a robe that reaches down to her shins: it would lie in a heap if she crouched
    pub robe: bool,
}

#[derive(Clone, Copy)]
pub struct Armed {
    pub gear: [(Vec3, Quat); 2],
    pub body: &'static crate::anatomy::Body,
}

/// Her shoe, seen from the side: measured from the ankle, forwards and up from the floor.
#[derive(Clone, Copy, Debug)]
pub struct Shoe {
    /// how high the ankle is
    pub ankle: f32,
    /// the joint the toes bend at
    pub ball: glam::Vec2,
    /// how far the sole reaches forwards, and back (negative)
    pub tip: f32,
    pub heel: f32,
    /// half its width
    pub half: f32,
}

fn measure_shoe(m: &Model, rest: &[Vec3; NB], dy: f32, fi: Quat) -> Shoe {
    let foot = rest[L_ULEG + 2];
    let mut bones: Vec<usize> = ["leftFoot", "leftToes"].iter().filter_map(|b| m.humanoid.get(*b).copied()).collect();
    // (anything hanging off the foot belongs to the shoe too)
    let mut k = 0;
    while k < bones.len() {
        bones.extend(m.nodes[bones[k]].children.iter().copied().filter(|c| !bones.contains(c)).collect::<Vec<_>>());
        k += 1;
    }
    let (mut tip, mut heel, mut half) = (f32::MIN, f32::MAX, 0.0f32);
    for pr in &m.prims {
        for (i, p) in pr.positions.iter().enumerate() {
            let (w, j) = pr.weights[i].iter().zip(pr.joints[i].iter()).fold((0.0f32, 0u32), |acc, (w, j)| if *w > acc.0 { (*w, *j) } else { acc });
            if w < 0.4 || !bones.contains(&(j as usize)) {
                continue;
            }
            let v = fi * *p + Vec3::Y * dy;
            if v.y < 0.07 {
                half = half.max((v.x - foot.x).abs());
            }
            if v.y < 0.025 {
                tip = tip.max(v.z - foot.z);
                heel = heel.min(v.z - foot.z);
            }
        }
    }
    if tip <= heel {
        (tip, heel, half) = (0.17, -0.05, 0.045);
    }
    let rw = m.rest_world();
    let ball = m.humanoid.get("leftToes").map(|&n| fi * rw[n].w_axis.truncate() + Vec3::Y * dy).map(|b| glam::Vec2::new(b.z - foot.z, b.y));
    let ball = ball.filter(|b| b.x > 0.03 && b.x < tip).unwrap_or(glam::Vec2::new(heel + (tip - heel) * 0.72, 0.03));
    Shoe { ankle: foot.y, ball, tip, heel: heel + 0.008, half: half.clamp(0.03, 0.08) }
}

pub fn metrics(m: &Model, rig: &Rig) -> Metrics {
    let hips_h = rig.pos(m.humanoid["hips"]).y - rig.root.w_axis.y;
    let rw = m.rest_world();
    let fi = facing(m).inverse();
    let mut rest = [Vec3::ZERO; NB];
    for i in 0..NB {
        rest[i] = match m.humanoid.get(BONES[i]) {
            Some(&n) => fi * rw[n].w_axis.truncate(),
            None if PARENT[i] >= 0 => rest[PARENT[i] as usize],
            None => Vec3::new(0.0, hips_h, 0.0),
        };
    }
    // shift so the hips sit at hips_h (origin at the feet)
    let dy = hips_h - rest[HIPS].y;
    for r in rest.iter_mut() {
        r.y += dy;
    }
    // the same shift for mesh positions (model space → canonical, feet at the origin)
    let dy = dy;
    let thick = measure_thickness(m, &rest, dy, fi);
    let shoe = measure_shoe(m, &rest, dy, fi);
    let hem = m.cloth.as_ref().and_then(|c| c.hem(&rw));
    let height = |b: &str| m.humanoid.get(b).map_or(0.0, |&n| rw[n].w_axis.y);
    let skirt = hem.is_some_and(|h| h.0 > height("leftLowerLeg") - 0.06);
    let robe = hem.is_some_and(|h| h.1 < (height("leftLowerLeg") + height("leftFoot")) * 0.5);
    let mut met = Metrics { hips_h, height: m.height, rest, thick, shoe, armed: None, hat: m.node("Hat").is_some(), skirt, robe };
    if let (Some(&chest), Some(s), Some(h)) = (m.humanoid.get("upperChest"), m.node("Sword"), m.node("Shield")) {
        let on = |n: usize| {
            let (_, q, t) = (rw[chest].inverse() * rw[n]).to_scale_rotation_translation();
            (fi * t, (fi * q).normalize())
        };
        // (there are only ever a few of these, one for each time such an avatar is put on)
        met.armed = Some(Armed { gear: [on(s), on(h)], body: Box::leak(Box::new(crate::anatomy::Body::new(m, &met))) });
    }
    met
}

/// Median distance of the mesh around each limb bone, near its far end.
fn measure_thickness(m: &Model, rest: &[Vec3; NB], dy: f32, fi: Quat) -> [f32; NB] {
    let mut d: Vec<Vec<f32>> = vec![Vec::new(); NB];
    let bone_of: std::collections::HashMap<usize, usize> =
        BONES.iter().enumerate().filter_map(|(i, b)| m.humanoid.get(*b).map(|&n| (n, i))).collect();
    let mut seen = std::collections::HashSet::new();
    for pr in &m.prims {
        if !seen.insert(pr.mesh) {
            continue;
        }
        for (i, p) in pr.positions.iter().enumerate() {
            let (w, j) = pr.weights[i].iter().zip(pr.joints[i].iter()).fold((0.0f32, 0u32), |acc, (w, j)| if *w > acc.0 { (*w, *j) } else { acc });
            if w < 0.6 {
                continue;
            }
            let Some(&b) = bone_of.get(&(j as usize)) else { continue };
            let child = match b {
                7 | 8 | 11 | 12 | 14 | 15 | 17 | 18 => b + 1,
                _ => continue,
            };
            let mut v = fi * *p;
            v.y += dy;
            let (a, c) = (rest[b], rest[child]);
            let ab = c - a;
            let s = ((v - a).dot(ab) / ab.length_squared().max(1e-8)).clamp(0.0, 1.0);
            if s > 0.6 {
                d[b].push((v - (a + ab * s)).length());
            }
        }
    }
    let mut out = [0.05f32; NB];
    for (b, mut v) in d.into_iter().enumerate() {
        if !v.is_empty() {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            out[b] = v[v.len() / 2].clamp(0.02, 0.15);
        }
    }
    out
}

/// Apply a canonical pose to the rig's local transforms.
pub fn apply(m: &Model, rig: &mut Rig, p: &Pose) {
    rig.wag = p.wag;
    let f = facing(m);
    let fi = f.inverse();
    rig.gear = p.gear.map(|g| (g.w, fi * g.pos, (fi * g.rot).normalize()));
    for (i, b) in BONES.iter().enumerate() {
        if let Some(&n) = m.humanoid.get(*b) {
            rig.local_r[n] = (fi * p.rot[i] * f) * m.nodes[n].r;
        }
    }
    if let Some(&h) = m.humanoid.get("hips") {
        rig.local_t[h] = m.nodes[h].t + fi * p.hips;
    }
    for (si, (side, sign)) in [("left", -1.0f32), ("right", 1.0)].into_iter().enumerate() {
        let c = p.curl[si];
        for fing in FINGERS {
            // a relaxed hand curls more towards the little finger; a fist curls them all alike
            let more = match *fing {
                "Index" => 0.72,
                "Middle" => 0.92,
                "Ring" => 1.10,
                _ => 1.22,
            };
            let c = c * (more + (1.0 - more) * smooth((c - 0.35) / 0.35));
            let c = if *fing == "Index" { c * (1.0 - p.point[si]) } else { c };
            for (seg, k) in [("Proximal", 1.0), ("Intermediate", 1.2), ("Distal", 0.9)] {
                if let Some(&n) = m.humanoid.get(&format!("{side}{fing}{seg}")) {
                    let q = rz(sign * c * 80.0 * k);
                    rig.local_r[n] = (fi * q * f) * m.nodes[n].r;
                }
            }
        }
        if let Some(&n) = m.humanoid.get(&format!("{side}Toes")) {
            rig.local_r[n] = (fi * rx(-p.toes[si].clamp(-20.0, 55.0)) * f) * m.nodes[n].r;
        }
        for (seg, k) in [("Proximal", 0.5), ("Intermediate", 0.6), ("Distal", 0.6)] {
            if let Some(&n) = m.humanoid.get(&format!("{side}Thumb{seg}")) {
                // (the thumb rests against the hand instead of sticking out)
                let q = ry(-sign * (c + 0.45 * smooth(c / 0.30) * (1.0 - c)) * 40.0 * k);
                rig.local_r[n] = (fi * q * f) * m.nodes[n].r;
            }
        }
    }
}

// ---------- joint limits ----------

/// Split a local rotation into the swing of `a` and the twist about it (radians).
fn swing_twist(q: Quat, a: Vec3) -> (Vec3, f32) {
    let v = Vec3::new(q.x, q.y, q.z);
    let p = a * v.dot(a);
    let tw = Quat::from_xyzw(p.x, p.y, p.z, q.w);
    let tw = if tw.length_squared() < 1e-12 { Quat::IDENTITY } else { tw.normalize() };
    let mut ang = 2.0 * tw.w.clamp(-1.0, 1.0).acos();
    if Vec3::new(tw.x, tw.y, tw.z).dot(a) < 0.0 {
        ang = -ang;
    }
    if ang > PI {
        ang -= 2.0 * PI;
    }
    if ang < -PI {
        ang += 2.0 * PI;
    }
    (q * a, ang)
}

/// A hip's anatomical angles in degrees: flexion (thigh forwards), abduction (outwards) and
/// rotation (kneecap turned outwards +), measured against where the kneecap would point after
/// flexing and abducting without turning. `sx` is 1 for the left leg, -1 for the right.
pub fn hip_angles(q: Quat, sx: f32) -> (f32, f32, f32) {
    let d = q * Vec3::NEG_Y;
    let fl = d.z.atan2(-d.y);
    let ab = (d.x * sx).clamp(-1.0, 1.0).asin();
    let neutral = Quat::from_rotation_x(-fl) * Quat::from_rotation_z(sx * ab);
    let n = neutral * Vec3::Z;
    let k = q * Vec3::Z;
    let rot = -(n.cross(k).dot(d).atan2(n.dot(k))) * sx;
    (fl.to_degrees(), ab.to_degrees(), rot.to_degrees())
}

/// The hip rotation with the given anatomical angles (degrees).
pub fn hip_from_angles(fl: f32, ab: f32, rot: f32, sx: f32) -> Quat {
    Quat::from_rotation_x(-fl.to_radians()) * Quat::from_rotation_z(sx * ab.to_radians()) * Quat::from_rotation_y(sx * rot.to_radians())
}

fn compose(a: Vec3, d: Vec3, tw: f32) -> Quat {
    Quat::from_rotation_arc(a, d.normalize()) * Quat::from_axis_angle(a, tw)
}

fn clampd(v: f32, lo: f32, hi: f32) -> (f32, bool) {
    let r = v.clamp(lo.to_radians(), hi.to_radians());
    (r, r != v)
}

fn limit_angle(q: Quat, max_deg: f32) -> Quat {
    let ang = q.angle_between(Quat::IDENTITY);
    if ang > max_deg.to_radians() { Quat::IDENTITY.slerp(q, max_deg.to_radians() / ang) } else { q }
}

/// Keep every joint inside what a human body can do (a little inside the ranges the tests check):
/// knees and elbows only bend as hinges, hips/shoulders/wrists/ankles/spine within their ranges.
/// The last step for every pose, so no animation or blend between animations can dislocate a joint.
pub fn limit(p: &mut Pose, met: &Metrics) {
    // a smile already narrows the eyes: together with a blink they close, and no further (or her lashes would
    // sink into her cheeks)
    let at = |n: &str| EXPRS.iter().position(|e| *e == n);
    if let (Some(b), Some(j)) = (at("blink"), at("joy")) {
        p.expr[b] = p.expr[b].min(1.0 - p.expr[j].clamp(0.0, 1.0));
    }
    let dir = |b: usize, c: usize| (met.rest[c] - met.rest[b]).normalize_or(Vec3::NEG_Y);
    for (sx, hip, knee, foot, sh, ua, la, hand) in [(1.0f32, 14, 15, 16, 6, 7, 8, 9), (-1.0, 17, 18, 19, 10, 11, 12, 13)] {
        // hip: flexion, abduction, rotation (anatomical angles)
        let (fl, ab, rot) = hip_angles(p.rot[hip], sx);
        let (fl2, ab2) = (fl.clamp(-30.0, 130.0), ab.clamp(-30.0, 55.0));
        let rot2 = rot.clamp(-35.0, if fl2 > 45.0 { 57.0 } else { 47.0 });
        if fl2 != fl || ab2 != ab || rot2 != rot {
            p.rot[hip] = hip_from_angles(fl2, ab2, rot2, sx);
        }
        // knee: hinge
        let a = dir(knee, foot);
        let (d, tw) = swing_twist(p.rot[knee], a);
        // full kneeling (sitting on the heels) takes the knee to about 155°
        let (fl, c1) = clampd((-d.z).atan2(-d.y), 0.0, 157.0);
        let (sb, c2) = clampd(d.x.clamp(-1.0, 1.0).asin(), -6.0, 6.0);
        let (tw2, c3) = clampd(tw, -15.0, 15.0);
        if c1 || c2 || c3 {
            let d2 = Vec3::new(sb.sin(), -sb.cos() * fl.cos(), -sb.cos() * fl.sin());
            p.rot[knee] = compose(a, if c1 || c2 { d2 } else { d }, tw2);
        }
        // ankle
        let a = Vec3::Z;
        let (d, tw) = swing_twist(p.rot[foot], a);
        let (pt, c1) = clampd((-d.y).atan2(d.z), -25.0, 55.0);
        let (rl, c2) = clampd((d.x * sx).atan2(d.z), -30.0, 30.0);
        let (tw2, c3) = clampd(tw, -25.0, 25.0);
        if c1 || c2 || c3 {
            let d2 = Vec3::new(sx * rl.sin() * pt.cos(), -pt.sin(), rl.cos() * pt.cos());
            p.rot[foot] = compose(a, if c1 || c2 { d2 } else { d }, tw2);
        }
        // collarbone
        p.rot[sh] = limit_angle(p.rot[sh], 25.0);
        // shoulder: not far behind the body; humerus rotation within range
        let a = dir(ua, la);
        let (mut d, tw) = swing_twist(p.rot[ua], a);
        let back = (-d.z).asin();
        let mut changed = false;
        if back > 55f32.to_radians() {
            let s = 55f32.to_radians().sin();
            let r = (1.0 - s * s).sqrt() / Vec2::new(d.x, d.y).length().max(1e-4);
            d = Vec3::new(d.x * r, d.y * r, -s);
            changed = true;
        }
        let (tw2, c3) = clampd(tw, -105.0, 105.0);
        if changed || c3 {
            p.rot[ua] = compose(a, d, tw2);
        }
        // elbow: hinge (forearm may turn)
        let a = dir(la, hand);
        let (d, tw) = swing_twist(p.rot[la], a);
        let (fl, c1) = clampd(d.z.atan2(d.x * sx), 0.0, 150.0);
        let (sb, c2) = clampd(d.y.clamp(-1.0, 1.0).asin(), -10.0, 10.0);
        let (tw2, c3) = clampd(tw, -90.0, 90.0);
        if c1 || c2 || c3 {
            let d2 = Vec3::new(sx * sb.cos() * fl.cos(), sb.sin(), sb.cos() * fl.sin());
            p.rot[la] = compose(a, if c1 || c2 { d2 } else { d }, tw2);
        }
        // wrist
        let a = Vec3::X * sx;
        let (d, tw) = swing_twist(p.rot[hand], a);
        let (bd, c1) = clampd((-d.y).atan2(d.x * sx), -70.0, 80.0);
        let (dv, c2) = clampd(d.z.atan2(d.x * sx), -30.0, 30.0);
        let (tw2, c3) = clampd(tw, -90.0, 90.0);
        if c1 || c2 || c3 {
            let d2 = Vec3::new(sx * bd.cos() * dv.cos(), -bd.sin(), bd.cos() * dv.sin());
            p.rot[hand] = compose(a, if c1 || c2 { d2 } else { d }, tw2);
        }
    }
    for (b, lim) in [(1usize, 33.0f32), (2, 28.0), (3, 23.0), (4, 40.0), (5, 50.0)] {
        let (d, tw) = swing_twist(p.rot[b], Vec3::Y);
        let (tw2, c) = clampd(tw, -lim.min(40.0), lim.min(40.0));
        if c {
            p.rot[b] = compose(Vec3::Y, d, tw2);
        }
        p.rot[b] = limit_angle(p.rot[b], lim);
    }
}

// ---------- kinematics (canonical frame, relative to the feet) ----------

pub struct Fk {
    pub rot: [Quat; NB],
    pub pos: [Vec3; NB],
}

pub fn fk(p: &Pose, met: &Metrics) -> Fk {
    let mut rot = [Quat::IDENTITY; NB];
    let mut pos = [Vec3::ZERO; NB];
    for i in 0..NB {
        if PARENT[i] < 0 {
            rot[i] = p.rot[i];
            pos[i] = met.rest[i] + p.hips;
        } else {
            let pi = PARENT[i] as usize;
            rot[i] = rot[pi] * p.rot[i];
            pos[i] = pos[pi] + rot[pi] * (met.rest[i] - met.rest[pi]);
        }
    }
    Fk { rot, pos }
}

fn parent_rot(p: &Pose, met: &Metrics, bone: usize) -> Quat {
    if PARENT[bone] < 0 { Quat::IDENTITY } else { fk(p, met).rot[PARENT[bone] as usize] }
}

/// Give a bone an absolute (canonical-frame) rotation.
pub fn set_world(p: &mut Pose, met: &Metrics, bone: usize, q: Quat) {
    p.rot[bone] = parent_rot(p, met, bone).inverse() * q;
}

/// Pose a two-bone limb (thigh + shin, or upper arm + forearm) so the upper bone points along `u`
/// and the lower along `l` (canonical frame), bending only at the knee/elbow hinge, the way a real
/// joint bends: the hip or shoulder turns so the hinge faces the right way, and the knee/elbow itself
/// only flexes. (Aiming each bone separately would twist the knee or elbow sideways.)
pub fn limb(p: &mut Pose, met: &Metrics, upper: usize, u: Vec3, l: Vec3) {
    let lower = upper + 1;
    let par = parent_rot(p, met, upper).inverse();
    let u = (par * u).normalize_or(Vec3::NEG_Y);
    let l = (par * l).normalize_or(u);
    let a0 = (met.rest[lower] - met.rest[upper]).normalize_or(Vec3::NEG_Y);
    // the hinge axis at rest, and the way the limb bends when (nearly) straight
    let (h0, bend) = match upper {
        L_ULEG | R_ULEG => (Vec3::X, Vec3::NEG_Z), // knees bend the shin backwards
        L_UARM => (Vec3::NEG_Y, Vec3::Z),          // elbows bring the forearm forwards
        _ => (Vec3::Y, Vec3::Z),
    };
    let h0 = (h0 - a0 * h0.dot(a0)).normalize();
    let theta = u.angle_between(l);
    // hinge axis of the bent limb; near straight, fall back on the natural bend direction
    let hint = u.cross((bend - u * bend.dot(u)).normalize_or(bend));
    let h = (u.cross(l) + hint * 0.04).normalize_or(hint);
    let frame = |a: Vec3, h: Vec3| Mat3::from_cols(a, h, a.cross(h));
    p.rot[upper] = Quat::from_mat3(&(frame(u, h) * frame(a0, h0).transpose())).normalize();
    // flexion about the hinge, measured in the hinge's own plane
    let lp = l - h * l.dot(h);
    let theta = if lp.length() > 1e-4 { u.angle_between(lp) } else { theta };
    p.rot[lower] = Quat::from_axis_angle(h0, theta);
}

/// Where an arm or leg points (upper and lower bone directions, canonical frame).
pub fn limb_dirs(p: &Pose, met: &Metrics, upper: usize) -> (Vec3, Vec3) {
    let f = fk(p, met);
    let a = |b: usize| (met.rest[b + 1] - met.rest[b]).normalize_or(Vec3::NEG_Y);
    (f.rot[upper] * a(upper), f.rot[upper + 1] * a(upper + 1))
}

/// A point `k` (0..1) of the way along a path through directions, turning steadily between them.
pub fn arc(pts: &[Vec3], k: f32) -> Vec3 {
    let n = pts.len() - 1;
    let x = k.clamp(0.0, 1.0) * n as f32;
    let i = (x.floor() as usize).min(n - 1);
    let t = x - i as f32;
    let (a, b) = (pts[i].normalize_or(Vec3::Y), pts[i + 1].normalize_or(Vec3::Y));
    let q = Quat::from_rotation_arc(a, b);
    Quat::IDENTITY.slerp(q, t) * a
}

/// Move a limb from where it is in `base` to its pose in `target` along the given waypoints
/// (upper and lower directions), `k` of the way. Arms travel in natural arcs this way, instead of
/// along whatever path blending their joint rotations would give.
pub fn move_limb(q: &mut Pose, met: &Metrics, base: &Pose, target: &Pose, upper: usize, via: &[(Vec3, Vec3)], k: f32) {
    let (u0, l0) = limb_dirs(base, met, upper);
    let (u1, l1) = limb_dirs(target, met, upper);
    let mut us = vec![u0];
    let mut ls = vec![l0];
    for (u, l) in via {
        us.push(*u);
        ls.push(*l);
    }
    us.push(u1);
    ls.push(l1);
    limb(q, met, upper, arc(&us, k), arc(&ls, k));
    // at the very ends, hand over exactly to the base/target joint rotations
    for b in [upper, upper + 1] {
        let w0 = smooth(1.0 - k / 0.12);
        let w1 = smooth((k - 0.88) / 0.12);
        q.rot[b] = q.rot[b].slerp(base.rot[b], w0).slerp(target.rot[b], w1);
    }
}

/// Two-bone IK: puts the end of the limb starting at `upper` on `target`, bending towards `pole`.
pub fn ik(p: &mut Pose, met: &Metrics, upper: usize, target: Vec3, pole: Vec3) {
    let lower = upper + 1;
    let end = upper + 2;
    let a = (met.rest[lower] - met.rest[upper]).length();
    let b = (met.rest[end] - met.rest[lower]).length();
    let s = fk(p, met).pos[upper];
    let d = target - s;
    let dist = d.length().clamp(0.02, (a + b) * 0.999);
    let u = d.normalize_or(Vec3::NEG_Y);
    let cos_a = ((a * a + dist * dist - b * b) / (2.0 * a * dist)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).sqrt();
    let v = (pole - u * pole.dot(u)).normalize_or(u.any_orthonormal_vector());
    let elbow = s + a * (cos_a * u + sin_a * v);
    let tgt = s + u * dist;
    limb(p, met, upper, elbow - s, tgt - elbow);
}

// ---------- standing ----------

fn arms_down(p: &mut Pose, spread: f32, elbow: f32) {
    p.set("leftUpperArm", rz(-(78.0 - spread)));
    p.set("rightUpperArm", rz(78.0 - spread));
    p.set("leftLowerArm", ry(-elbow));
    p.set("rightLowerArm", ry(elbow));
}

/// How far her hips come down for her knees not to be locked.
pub const STAND_DROP: f32 = -0.0009;

/// Legs of someone just standing: straight, but not locked.
fn stand(p: &mut Pose) {
    p.hips = Vec3::new(0.0, STAND_DROP, 0.0);
    for (side, s) in [("left", 1.0), ("right", -1.0)] {
        p.set(&format!("{side}UpperLeg"), rz(s) * rx(-1.5));
        p.set(&format!("{side}LowerLeg"), rx(2.8));
        p.set(&format!("{side}Foot"), rx(-1.3) * rz(-s));
    }
}

/// Standing still on both feet and breathing (no swaying: her feet would slide); `look` is (yaw, pitch) in degrees.
pub fn idle(t: f32, look: (f32, f32)) -> Pose {
    let mut p = Pose::identity();
    let breath = (t * 2.0 * PI / 3.6).sin();
    arms_down(&mut p, 2.0 + breath * 0.4, 12.0);
    p.mul("leftUpperArm", rx(-4.0)).mul("rightUpperArm", rx(-4.0));
    p.set("spine", rx(breath * 0.8));
    p.set("chest", rx(breath * 1.2));
    // her shoulders lift with every breath
    p.set("leftShoulder", rz(1.4 * breath));
    p.set("rightShoulder", rz(-1.4 * breath));
    stand(&mut p);
    look_at(&mut p, look.0, look.1 + 3.0);
    p
}

/// Standing with her elbows up, about to run.
pub fn ready(t: f32, look: (f32, f32)) -> Pose {
    let mut p = idle(t, look);
    for (side, s) in [("left", 1.0), ("right", -1.0)] {
        p.set(&format!("{side}UpperArm"), rx(14.0) * rz(-s * 62.0) * rx(9.0));
        p.set(&format!("{side}LowerArm"), ry(-s * 88.0));
    }
    p.curl = [0.62, 0.62];
    p
}

/// Where a foot's ankle is when she's just standing (0 left, 1 right), from the point she stands on.
pub fn standing_foot(met: &Metrics, i: usize) -> Vec3 {
    fk(&idle(0.0, (0.0, 0.0)), met).pos[[L_ULEG + 2, R_ULEG + 2][i]]
}

/// One step of something with weight easing towards `to` without overshooting: (where it is, how fast
/// it's moving). `w` is how quick it is.
pub fn spring((x, v): (f32, f32), to: f32, w: f32, dt: f32) -> (f32, f32) {
    let (y, e) = (x - to, (-w * dt).exp());
    let k = (v + w * y) * dt;
    (to + (y + k) * e, (v - w * k) * e)
}

pub fn look_at(p: &mut Pose, yaw: f32, pitch: f32) {
    let yaw = yaw.clamp(-60.0, 60.0);
    let pitch = pitch.clamp(-30.0, 35.0);
    p.mul("neck", ry(yaw * 0.4) * rx(pitch * 0.4));
    p.mul("head", ry(yaw * 0.6) * rx(pitch * 0.6));
}

/// Hanging upside down from the top of the screen, looking around, then gathering herself to drop.
/// The whole body is flipped by the placement, so "up" here is towards the floor.
pub fn peek(clock: f32, t: f32, look: (f32, f32)) -> Pose {
    let mut p = Pose::identity();
    let breath = (clock * 2.0 * PI / 3.6).sin();
    let around = if t < 0.9 { 0.0 } else { ((t - 0.9) * 2.6).sin() * 35.0 * smooth((t - 0.9) / 0.4) };
    let curious = smooth((t - 0.5) / 0.5);
    // arms dangle towards the floor
    // (90° is straight "up" the body, i.e. towards the floor; less is outwards)
    p.set("leftUpperArm", rz(76.0 + 5.0 * (clock * 1.7).sin()) * rx(-10.0));
    p.set("rightUpperArm", rz(-76.0 - 5.0 * (clock * 1.9 + 1.0).sin()) * rx(-10.0));
    p.set("leftLowerArm", ry(-15.0));
    p.set("rightLowerArm", ry(15.0));
    // hooked over the top by the knees
    p.set("leftUpperLeg", rx(-20.0));
    p.set("rightUpperLeg", rx(-20.0));
    p.set("leftLowerLeg", rx(60.0));
    p.set("rightLowerLeg", rx(60.0));
    p.set("chest", rx(breath * 1.0));
    // look at the cursor, mixed with a curious look around
    let yaw = look.0 * (1.0 - curious * 0.6) + around;
    look_at(&mut p, -yaw, -look.1 * 0.5 - 6.0);
    p.mul("head", rz(12.0 * curious * (t * 1.3).sin()));
    p.curl = [0.2, 0.2];
    p.e("fun", 0.6 * curious).e("joy", 0.3).e("o", 0.5 * (1.0 - smooth(t / 0.6)));
    p
}

/// Coming in from the side of the screen: how long she leans in for, and when she's ducked back out
/// and sets off walking.
pub const SIDE_PEEK_OUT: f32 = 2.35;
pub const SIDE_PEEK_END: f32 = 2.85;

/// Leaning in round the side of the screen to have a look, body still out of sight. `dir` is the side
/// she's on (-1 left, 1 right). Returns the pose, her whole body's lean (about the hips) and how far
/// in she is (0..1).
pub fn side_peek(clock: f32, t: f32, dir: f32, look: (f32, f32)) -> (Pose, Quat, f32) {
    let k = (t / 0.72).clamp(0.0, 1.0);
    // in with a little overshoot, out more gently
    let a = (1.0 - (1.0 - k).powi(3)) * (1.0 + 0.04 * (k * PI).sin()) * (1.0 - smooth((t - SIDE_PEEK_OUT) / (SIDE_PEEK_END - SIDE_PEEK_OUT)));
    let curious = smooth((t - 0.35) / 0.4) * (1.0 - smooth((t - SIDE_PEEK_OUT + 0.1) / 0.3));
    // a look across the screen, then at you (or the cursor)
    let across = smooth((t - 0.5) / 0.35) * (1.0 - smooth((t - 1.35) / 0.35));
    let yaw = look.0 * (1.0 - across) - dir * 34.0 * across;
    let pitch = look.1 * (1.0 - across) * 0.7;
    let mut p = idle(clock, (yaw * a, pitch * a));
    // she leans from the hips and the waist, and holds her head up a little against it
    p.mul("spine", rz(dir * 7.0 * a));
    p.mul("chest", rz(dir * 6.0 * a));
    p.mul("neck", rz(-dir * 11.0 * a));
    p.mul("head", rz(-dir * (11.0 + 5.0 * curious * (t * 2.6).sin()) * a));
    // the arm on the side she's bending towards swings clear of her hip
    if dir > 0.0 {
        p.set("rightUpperArm", rz(76.0 - 13.0 * a) * rx(-4.0 - 12.0 * a));
    } else {
        p.set("leftUpperArm", rz(-(76.0 - 13.0 * a)) * rx(-4.0 - 12.0 * a));
    }
    p.e("fun", 0.7 * curious).e("o", 0.35 * across);
    (p, rz(dir * 37.0 * a), a)
}

/// Arms up over the head.
pub fn stretch(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let base = idle(clock, look);
    let mut q = idle(clock, (look.0 * 0.2, -3.0));
    let up = |from: f32, over: f32| smooth((at - from) / over) * (1.0 - smooth((at - dur + 1.15) / 0.75));
    let rise = up(0.45, 1.1);
    // she keeps reaching a little further, first with one side, then with the other
    let lean = (up(0.9, 0.7) - 2.0 * up(1.6, 0.8)) * 0.9;
    for sx in [1.0f32, -1.0] {
        let far = (sx * lean).max(0.0);
        let u = Vec3::new(sx * (0.36 - 0.03 * rise) + 0.10 * lean, 0.94, -0.04 - 0.05 * rise);
        let l = Vec3::new(-sx * (0.27 - 0.05 * rise - 0.06 * far) + 0.12 * lean, 0.95, 0.08 - 0.06 * rise);
        limb(&mut q, met, if sx > 0.0 { L_UARM } else { R_UARM }, u, l);
        q.set(if sx > 0.0 { "leftShoulder" } else { "rightShoulder" }, rz(sx * (7.0 + 5.0 * far) * rise));
    }
    q.mul("spine", rx(-7.0 - 3.5 * rise) * rz(-3.6 * lean));
    q.mul("chest", rx(-3.0 * rise) * rz(-2.8 * lean));
    q.mul("head", rx(-5.0 * rise) * rz(2.0 * lean));
    q.curl = [0.08, 0.08];
    q.e("blink", 0.9).e("joy", 0.4).e("o", 0.3 * rise);
    // up on her toes at the top of it
    let k = env(at, dur, 0.7);
    let heels = 17.0 * rise * k;
    let mut out = base.blend(&q, k);
    for (ua, sx) in [(L_UARM, 1.0f32), (R_UARM, -1.0)] {
        let via = [(Vec3::new(sx * 0.6, 0.35, 0.72), Vec3::new(sx * 0.45, 0.6, 0.66))];
        move_limb(&mut out, met, &base, &q, ua, &via, k);
    }
    crate::gait::on_her_feet(&mut out, met, heels, |p| p.hips += crate::gait::tiptoe(met, heels) * 0.985);
    out
}

/// Overhead triceps stretch: one hand behind the head, the other pulling on that elbow.
/// `side` 1 = right arm up, -1 = left.
pub fn triceps(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics, side: f32) -> Pose {
    // One arm straight up; the other reaches behind the head and holds it at the elbow, easing
    // it over into a side stretch. Built for the right arm up (`side` 1), mirrored for the left.
    // her gaze eases forward as the arm comes up past her head
    let k0 = env(at, dur, 0.9);
    let g = 1.0 - smooth(k0 * 2.2);
    let base = idle(clock, (look.0 * g, look.1 * g));
    let mut q = idle(clock, (look.0 * 0.2 * side, -2.0));
    let pull = (at * 1.4).sin() * 0.5 + 0.5;
    // lean towards the holding arm
    q.mul("spine", rz(-5.0 - 4.0 * pull));
    q.mul("chest", rz(-4.0 - 2.0 * pull));
    let up = Vec3::new(-0.1, 1.0, -0.06).normalize();
    limb(&mut q, met, R_UARM, up, up + Vec3::new(0.0, 0.0, 0.04));
    // left hand on the back of the raised elbow, coming from behind the head
    let f = fk(&q, met);
    let elbow = f.pos[R_LARM];
    let grip = elbow + Vec3::new(0.02, -0.02, -(met.thick[R_UARM] + 0.05));
    ik(&mut q, met, L_UARM, grip, Vec3::new(0.45, 0.45, -0.85));
    // head tips away from the raised arm, with the stretch
    q.mul("head", rx(6.0) * rz(-7.0));
    q.curl = [0.6, 0.15];
    q.e("blink", 0.7).e("fun", 0.3);
    let k = env(at, dur, 0.9);
    let base_m = if side < 0.0 { base.mirrored() } else { base.clone() };
    let mut out = base_m.blend(&q, k);
    // the raised arm goes up the side; the holding arm comes up in front, then over and behind
    move_limb(&mut out, met, &base_m, &q, R_UARM, &[(Vec3::new(-0.9, 0.3, 0.1), Vec3::new(-0.9, 0.35, 0.1))], k);
    // ...and lets go by lifting the hand up and back off the elbow before swinging out
    let (u1, _) = limb_dirs(&q, met, L_UARM);
    let lift_off = (u1, Vec3::new(0.15, 0.85, -0.5));
    move_limb(&mut out, met, &base_m, &q, L_UARM, &[(Vec3::new(0.78, 0.05, 0.62), Vec3::new(0.6, 0.45, 0.66)), (Vec3::new(0.8, 0.58, 0.12), Vec3::new(0.25, 0.9, -0.3)), lift_off], k);
    if side < 0.0 { out.mirrored() } else { out }
}

/// Cross-body shoulder stretch: one straight arm pulled across the chest by the other.
pub fn cross_body(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics, side: f32) -> Pose {
    cross_body_with(clock, at, dur, look, met, side, CROSS_BODY_GRIP)
}

pub fn cross_body_with(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics, side: f32, grip: [f32; 5]) -> Pose {
    let base = idle(clock, look);
    let mut q = idle(clock, (-25.0 * side, look.1 * 0.3));
    let pull = (at * 1.3).sin() * 0.5 + 0.5;
    q.mul("chest", ry(6.0 + 3.0 * pull));
    limb(&mut q, met, R_UARM, Vec3::new(0.62, -0.16, 0.78 - 0.06 * pull), Vec3::new(0.97, -0.05, 0.22));
    let f = fk(&q, met);
    // left hand presses on the upper arm just above the elbow, from the front
    // the holding hand presses the upper arm in towards the chest, its forearm rising from below
    let g = grip;
    let on_arm = f.pos[R_UARM].lerp(f.pos[R_LARM], g[0]) + Vec3::new(0.0, g[1], met.thick[R_UARM] + g[2]);
    ik(&mut q, met, L_UARM, on_arm, Vec3::new(g[3], -1.0, g[4]));
    q.curl = [0.5, 0.15];
    q.e("blink", 0.5).e("fun", 0.2);
    let k = env(at, dur, 0.9);
    let base_m = if side < 0.0 { base.mirrored() } else { base.clone() };
    let mut out = base_m.blend(&q, k);
    move_limb(&mut out, met, &base_m, &q, R_UARM, &[(Vec3::new(-0.25, -0.35, 0.9), Vec3::new(-0.1, -0.2, 0.97))], k);
    move_limb(&mut out, met, &base_m, &q, L_UARM, &[(Vec3::new(0.3, -0.6, 0.74), Vec3::new(0.1, -0.2, 0.97))], k);
    let out = if side < 0.0 { out.mirrored() } else { out };
    out
}

/// Cross-body stretch grip: how far along the upper arm (0 shoulder, 1 elbow), drop below it, how
/// far in front of it, and the holding elbow's direction (out, forward). Chosen with the anatomy tests.
pub const CROSS_BODY_GRIP: [f32; 5] = [0.86, -0.07, 0.055, 0.59, -0.22];

/// Wave with the right hand (`side` 1) or the left (-1).
pub fn wave(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics, side: f32) -> Pose {
    let base = idle(clock, look);
    // the pose is mirrored for the left hand: mirror the look too so her gaze stays put
    let mut q = idle(clock, if side < 0.0 { (-look.0, look.1) } else { look });
    // from the elbow, the hand following a moment later; fullest in the middle
    let full = 0.55 + 0.45 * (PI * (at / dur).clamp(0.0, 1.0)).sin();
    let turn = at * 9.6;
    let (w, late) = (turn.sin() * full, (turn - 0.75).sin() * full);
    // a small nod hello
    let nod = (PI * ((at - 0.25) / 0.6).clamp(0.0, 1.0)).sin();
    q.mul("spine", rz(3.0) * rx(1.5 * nod));
    q.mul("chest", rz(2.0 + 0.8 * w) * ry(-5.0));
    q.set("rightShoulder", rz(-9.0));
    let u = Vec3::new(-0.72 + 0.03 * w, 0.44, 0.42).normalize();
    let l = Vec3::new(-0.16 - 0.34 * w, 0.95, 0.24).normalize();
    limb(&mut q, met, R_UARM, u, l);
    q.mul("rightHand", rz(-15.0 * late));
    q.mul("neck", rx(3.0 * nod));
    q.mul("head", rz(-7.0 - 1.2 * w) * rx(5.0 * nod) * ry(4.0));
    q.e("joy", 0.8);
    q.wag = 0.8;
    q.curl = [0.34, 0.03];
    let k = env(at, dur, 0.45);
    let base_m = if side < 0.0 { base.mirrored() } else { base.clone() };
    let mut out = base_m.blend(&q, k);
    move_limb(&mut out, met, &base_m, &q, R_UARM, &[(Vec3::new(-0.92, -0.1, 0.38), Vec3::new(-0.75, 0.4, 0.5))], k);
    let out = if side < 0.0 { out.mirrored() } else { out };
    out
}

/// Right arm straight out along `d`, index finger extended.
fn point_arm(q: &mut Pose, met: &Metrics, d: Vec3) {
    limb(q, met, R_UARM, d, d + Vec3::new(0.0, 0.04, 0.06));
    let f = fk(q, met);
    let fwd = (f.rot[R_LARM].inverse() * d).normalize_or(Vec3::NEG_X);
    q.rot[R_HAND] = Quat::from_rotation_arc(Vec3::NEG_X, fwd);
}

/// Point at something; `dir` is the direction from her shoulder in the canonical frame.
pub fn point(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics, dir: Vec3) -> Pose {
    let base = idle(clock, look);
    // written for the right arm (screen-left); mirrored for targets on her left
    let flip = dir.x > 0.0;
    let d = if flip { Vec3::new(-dir.x, dir.y, dir.z) } else { dir }.normalize_or(Vec3::NEG_X);
    let lk = if flip { (-look.0, look.1) } else { look };
    let mut q = idle(clock, lk);
    q.mul("chest", ry(-10.0 * (-d.x).max(0.0)));
    point_arm(&mut q, met, d);
    q.curl = [0.3, 0.9];
    q.point = [0.0, 1.0];
    q.e("fun", 0.5);
    let k = env(at, dur, 0.45);
    let base_m = if flip { base.mirrored() } else { base.clone() };
    let mut out = base_m.blend(&q, k);
    move_limb(&mut out, met, &base_m, &q, R_UARM, &[(Vec3::new(-0.35, -0.45, 0.82), Vec3::new(-0.3, -0.25, 0.92))], k);
    let out = if flip { out.mirrored() } else { out };
    out
}

pub fn look_around(clock: f32, at: f32, _dur: f32, look: (f32, f32)) -> Pose {
    // over to one side, a good look; over to the other; back to you. Her head goes first and her
    // shoulders follow, and she blinks as she turns.
    let turn = |t: f32| {
        let go = |from: f32, over: f32| {
            let x = ((t - from) / over).clamp(0.0, 1.0);
            x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
        };
        (44.0 * go(0.08, 0.82) - 84.0 * go(1.45, 1.10) + 40.0 * go(3.02, 0.86), go(0.05, 0.90) * (1.0 - go(3.02, 0.90)))
    };
    let (yaw, on) = turn(at);
    let blink = [0.14f32, 1.52, 3.10].iter().map(|t| (PI * ((at - t) / 0.20).clamp(0.0, 1.0)).sin()).fold(0.0, f32::max);
    // (looking a little further with her eyes on what she found)
    let peer = 3.0 * (PI * ((at - 0.85) / 0.6).clamp(0.0, 1.0)).sin() + 4.0 * (PI * ((at - 2.45) / 0.6).clamp(0.0, 1.0)).sin();
    let mut p = idle(clock, (look.0 * (1.0 - on) + yaw, look.1 * (1.0 - on) - 2.0 * on + peer));
    p.mul("chest", ry(turn(at - 0.12).0 * 0.16));
    p.mul("spine", ry(turn(at - 0.20).0 * 0.10));
    p.mul("head", rz(-0.06 * turn(at - 0.05).0));
    p.e("blink", blink);
    p
}

/// Happy bounce after being petted (right-click).
pub fn pet(clock: f32, t: f32, len: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let base = idle(clock, look);
    let mut q = idle(clock, (0.0, 14.0));
    let s = pet_stroke(t) * pet_hand(t, len).1;
    // hands clasped up by her chest, leaning into the hand
    let dip = pet_dip(t);
    q.mul("neck", rx(-5.0 + 7.0 * dip) * rz(2.5 * s));
    q.mul("head", rx(5.0 * dip) * rz(6.5 * s) * ry(3.0 * s));
    q.mul("spine", rz(-2.5 * s) * rx(1.5 * dip));
    // her loose fists come together under her chin
    let up = fk(&q, met);
    let chest = up.rot[3];
    let mid = (up.pos[L_UARM] + up.pos[R_UARM]) * 0.5;
    for (ua, sx) in [(L_UARM, 1.0f32), (R_UARM, -1.0)] {
        let to = mid + chest * Vec3::new(sx * 0.062, -0.105, 0.225);
        ik(&mut q, met, ua, to, chest * Vec3::new(sx, -0.75, -0.25));
        q.set(if sx > 0.0 { "leftHand" } else { "rightHand" }, rz(sx * 18.0));
    }
    q.curl = [0.72, 0.72];
    q.e("joy", 1.0).e("blink", 0.0);
    let w = pet_weight(t, len);
    let mut out = base.blend(&q, w);
    for (ua, sx) in [(L_UARM, 1.0f32), (R_UARM, -1.0)] {
        move_limb(&mut out, met, &base, &q, ua, &[(Vec3::new(sx * 0.42, -0.85, 0.30), Vec3::new(sx * 0.10, 0.10, 1.0))], w);
    }
    // little bounces up onto her toes, her knees giving as the hand comes down
    let heels = 13.0 * w * (0.5 - 0.5 * (clock * 9.0).cos()) * (1.0 - dip);
    crate::gait::on_her_feet(&mut out, met, heels, |p| {
        p.hips += crate::gait::tiptoe(met, heels) * 0.985;
        p.hips.y -= 0.016 * dip * w;
    });
    out
}

// ---------- being petted ----------

/// How long one pat on the head lasts (a second click keeps it going).
pub const PET_DUR: f32 = 2.9;
/// the hand coming down onto her head, and lifting off again
pub const PET_IN: f32 = 0.50;
pub const PET_OUT: f32 = 0.60;

/// strokes a second, there and back
const PET_RATE: f32 = 1.05;

/// The hand's stroke across her head, -1..1 (she sways along with it).
pub fn pet_stroke(t: f32) -> f32 {
    ((t - PET_IN).max(0.0) * 2.0 * PI * PET_RATE).sin()
}

/// Which way the stroke is going and how fast, -1..1.
pub fn pet_going(t: f32) -> f32 {
    ((t - PET_IN).max(0.0) * 2.0 * PI * PET_RATE).cos()
}

/// How far the hand has come, 0 (not there yet) .. 1 (on her head), whether arriving or leaving.
pub fn pet_near(t: f32, len: f32) -> f32 {
    (t / PET_IN).min((len - t) / PET_OUT).clamp(0.0, 1.0)
}

/// How high it is above her head at that point, 1..0: it hovers a moment, then comes down and slows as
/// it meets her hair.
pub fn pet_lift(near: f32) -> f32 {
    1.0 - smooth((near - 0.18) / 0.82)
}

/// Where the hand is: (lift 1 = above her head .. 0 = on it, touch 0..1 = stroking).
pub fn pet_hand(t: f32, len: f32) -> (f32, f32) {
    let lift = pet_lift(pet_near(t, len));
    let touch = smooth((t - PET_IN * 0.8) / 0.35).min(smooth((len - PET_OUT * 0.7 - t) / 0.35));
    (lift, touch)
}

/// How far her head gives as the hand lands on it, 0..1 (a soft dip, then she pushes back up).
fn pet_dip(t: f32) -> f32 {
    let x = (t - PET_IN * 0.85) / 0.55;
    if (0.0..1.0).contains(&x) { (PI * x.powf(0.7)).sin() } else { 0.0 }
}

/// How much she's reacting to the hand, 0..1.
pub fn pet_weight(t: f32, len: f32) -> f32 {
    // (the same on the way in as on the way out, so catching the hand as it leaves changes nothing)
    smooth((pet_near(t, len) - 0.2) / 0.8)
}

/// Which sitting pose she's being petted in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Petted {
    Rest,
    Swing,
    Cross,
    LieSide,
    LieBelly,
    /// anything else: only her head moves
    Still,
}

/// Her reaction to being petted, on top of whatever sitting pose she's in (so nothing snaps):
/// sitting, she tips her head up into the hand and gives a happy little kick; swinging her legs,
/// she swings them faster; cross-legged, she rocks along with the strokes; lying on her side, she
/// nuzzles up into the hand and kicks her top leg; on her stomach, her feet go kicking.
pub fn petted(p: &Pose, kind: Petted, clock: f32, t: f32, len: f32, met: &Metrics, side: f32) -> Pose {
    let w = pet_weight(t, len);
    if w <= 0.0 {
        return p.clone();
    }
    let s = pet_stroke(t) * pet_hand(t, len).1;
    let mirror = side < 0.0 && matches!(kind, Petted::LieSide | Petted::LieBelly);
    let base = if mirror { p.mirrored() } else { p.clone() };
    let mut q = base.clone();
    let dip = pet_dip(t);
    q.mul("neck", rx(5.0 * dip));
    q.mul("head", rx(4.0 * dip));
    match kind {
        Petted::Rest => {
            q.mul("spine", rx(-4.0));
            q.mul("neck", rx(-6.0));
            q.mul("head", rx(-6.0) * rz(7.0 * s));
            // both feet bobbing up together
            let kick = (clock * 6.5).sin().abs();
            q.mul("leftLowerLeg", rx(-24.0 * kick));
            q.mul("rightLowerLeg", rx(-24.0 * kick));
            q.mul("leftFoot", rx(-10.0 * kick));
            q.mul("rightFoot", rx(-10.0 * kick));
            hands_on_knees(&mut q, met, 0.0);
            q.curl = [0.6, 0.6];
        }
        Petted::Still => {
            q.mul("neck", rx(-3.0));
            q.mul("head", rx(-3.0) * rz(4.0 * s));
        }
        Petted::Swing => {
            let a = clock * 5.5;
            q.set("leftLowerLeg", rx(68.0 + 30.0 * a.sin()));
            q.set("rightLowerLeg", rx(68.0 + 30.0 * (a + PI).sin()));
            q.set("leftFoot", rx(10.0 - 8.0 * a.sin()));
            q.set("rightFoot", rx(10.0 - 8.0 * (a + PI).sin()));
            q.mul("spine", rz(-3.0 * s) * rx(-3.0));
            q.mul("head", rx(-6.0) * rz(9.0 * s));
            hands_on_knees(&mut q, met, 0.0);
            q.curl = [0.6, 0.6];
        }
        Petted::Cross => {
            // rocking from side to side with the strokes: the whole body together, so her hands
            // stay on her knees (her arms are nearly straight here, so no re-reaching for them)
            q.mul("hips", rz(4.0 * s));
            q.mul("neck", rx(-5.0));
            q.mul("head", rx(-7.0) * rz(-6.0 * s));
            q.curl = [0.6, 0.6];
        }
        Petted::LieSide => {
            // nuzzling up into the hand, top leg kicking
            q.mul("head", rz(-6.0 + 6.0 * s));
            let k = (clock * 6.0).sin().max(0.0);
            q.mul("leftUpperLeg", rx(-12.0 * k));
            q.mul("leftLowerLeg", rx(34.0 * k));
            q.curl = [0.6, 0.6];
        }
        Petted::LieBelly => {
            // feet kicking away, head swaying with the strokes
            let a = clock * 6.5;
            q.set("leftLowerLeg", rx(85.0 + 35.0 * a.sin()));
            q.set("rightLowerLeg", rx(85.0 + 35.0 * (a + PI).sin()));
            q.mul("head", rz(6.0 * s));
            q.curl = [0.6, 0.65];
        }
    }
    q.e("joy", 1.0).e("fun", 0.0).e("blink", 0.0);
    let out = base.blend(&q, w);
    if mirror { out.mirrored() } else { out }
}

// ---------- sitting ----------

/// How far the body drops when she sits on an edge (her hips rest just above it).
pub fn sit_offset(met: &Metrics) -> Vec3 {
    Vec3::new(0.0, -(met.hips_h - 0.075), 0.0)
}

pub fn hands_on_knees(p: &mut Pose, met: &Metrics, lift: f32) {
    let f = fk(p, met);
    for (ua, knee, hand, sx) in [(L_UARM, L_LLEG, L_HAND, 1.0f32), (R_UARM, R_LLEG, R_HAND, -1.0)] {
        let t = f.pos[knee] + Vec3::new(sx * 0.01, met.thick[knee - 1] + 0.050 + lift, -0.04);
        ik(p, met, ua, t, Vec3::new(sx, -0.2, -0.6));
        // palm down, fingers over the kneecap
        set_world(p, met, hand, rx(35.0) * ry(-sx * 90.0));
    }
}

/// Sitting on an edge, legs over the side, hands on her knees. `kick` swings the lower legs.
pub fn sit(clock: f32, met: &Metrics, look: (f32, f32), kick: f32) -> Pose {
    let mut p = Pose::identity();
    let breath = (clock * 2.0 * PI / 3.6).sin();
    // her shins swing like the pendulums they are, the feet trailing a little
    let beat = if kick > 10.0 { 4.4 } else { 1.5 };
    let (kl, kr) = ((clock * beat).sin() * kick, (clock * beat + 2.6).sin() * kick);
    let (fl, fr) = ((clock * beat - 0.7).sin() * kick, (clock * beat + 1.9).sin() * kick);
    p.set("leftUpperLeg", rx(-86.0) * rz(5.0));
    p.set("rightUpperLeg", rx(-86.0) * rz(-5.0));
    p.set("leftLowerLeg", rx(80.0 + kl));
    p.set("rightLowerLeg", rx(80.0 + kr));
    p.set("leftFoot", rx(10.0 - fl * 0.35));
    p.set("rightFoot", rx(10.0 - fr * 0.35));
    p.set("spine", rx(9.0 + breath * 0.6 - 0.02 * (kl + kr)));
    p.set("chest", rx(3.0 + breath * 1.2));
    p.hips = Vec3::new(0.0, 0.0, -0.02);
    p.offset = sit_offset(met);
    hands_on_knees(&mut p, met, breath * 0.004);
    // (her back leans forwards a little; her face doesn't)
    look_at(&mut p, look.0, look.1 - 4.0);
    p.curl = [0.35, 0.35];
    p
}

/// Swinging her legs back and forth, a little bouncy.
pub fn sit_swing(clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32)) -> Pose {
    let base = sit(clock, met, look, 3.0);
    let mut q = sit(clock, met, (look.0, look.1), 22.0);
    q.mul("head", rz(1.6 * (clock * 2.2).sin()));
    q.e("fun", 0.6).e("joy", 0.2);
    base.blend(&q, env(at, dur, 1.0))
}

/// Cross-legged on top of the edge, hands on her knees.
pub fn sit_cross(clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32)) -> Pose {
    sit_cross_with(clock, at, dur, met, look, &CROSS)
}

pub fn sit_cross_with(clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32), c: &[f32; 8]) -> Pose {
    let base = sit(clock, met, look, 3.0);
    let mut q = Pose::identity();
    let breath = (clock * 2.0 * PI / 3.6).sin();
    // hip: abduction · flexion · outward rotation (left leg; the right is its mirror image, a
    // little lower so the shins cross one in front of the other)
    // Each foot tucked under the opposite shin, each knee out to the side: placed by IK, the knee
    // bending out towards `pole`. c: [foot x, foot drop, foot forward, knee spread] for the left
    // leg, then the same for the right (which sits a little lower and further back so the shins
    // cross one over the other).
    let f = fk(&q, met);
    for (i, (ul, sx)) in [(L_ULEG, 1.0f32), (R_ULEG, -1.0)].into_iter().enumerate() {
        let hip = f.pos[ul];
        let k = &c[i * 4..i * 4 + 4];
        let foot = Vec3::new(-sx * k[0], hip.y - k[1], hip.z + k[2]);
        ik(&mut q, met, ul, foot, Vec3::new(sx * k[3], 0.25, 1.0));
    }
    q.set("leftFoot", rx(25.0) * rz(-15.0));
    q.set("rightFoot", rx(25.0) * rz(15.0));
    q.set("spine", rx(6.0 + breath * 0.6));
    q.set("chest", rx(3.0 + breath * 1.2));
    q.hips = Vec3::new(0.0, 0.0, -0.03);
    q.offset = Vec3::new(0.0, -(met.hips_h - 0.08), 0.0);
    hands_on_knees(&mut q, met, breath * 0.004);
    look_at(&mut q, look.0, look.1 + 4.0);
    q.curl = [0.35, 0.35];
    q.e("fun", 0.3);
    let k = env(at, dur, 1.6);
    let mut out = base.blend(&q, k);
    // one leg at a time: the back (lower) leg tucks in first, then the other crosses over it;
    // leaving, the top leg uncrosses first (the windows run backwards as k falls)
    let (first, second) = legs_in_order(&q, met);
    for (leg, w) in [(first, smooth(k / 0.6)), (second, smooth((k - 0.4) / 0.6))] {
        move_limb(&mut out, met, &base, &q, leg, &knee_lift(leg), w);
    }
    // hands stay on the knees wherever the knees are
    hands_on_knees(&mut out, met, breath * 0.004);
    out
}

/// Which leg is lower/further back (goes first into a cross-legged pose), then the other.
fn legs_in_order(p: &Pose, met: &Metrics) -> (usize, usize) {
    let f = fk(p, met);
    if f.pos[16].z < f.pos[19].z { (L_ULEG, R_ULEG) } else { (R_ULEG, L_ULEG) }
}

/// Waypoint for a leg folding in or out: knee lifted up and out, shin hanging.
fn knee_lift(leg: usize) -> [(Vec3, Vec3); 1] {
    let sx = if leg == L_ULEG { 1.0 } else { -1.0 };
    [(Vec3::new(sx * 0.45, 0.3, 0.84), Vec3::new(sx * 0.05, -0.9, 0.4))]
}

/// Both hands resting on their knees.
fn hands_on_own_knees(p: &Pose, met: &Metrics) -> bool {
    let f = fk(p, met);
    // (not while they're drawn up)
    let up = f.pos[15].y - f.pos[14].y > 0.15 && f.pos[18].y - f.pos[17].y > 0.15;
    !up && (f.pos[9] - f.pos[15]).length() < 0.16 && (f.pos[13] - f.pos[18]).length() < 0.16
}

/// Feet crossed past each other (cross-legged).
fn legs_crossed(p: &Pose, met: &Metrics) -> bool {
    let f = fk(p, met);
    f.pos[16].x < f.pos[19].x
}


/// Cross-legged sitting: where each foot goes relative to its hip (across, down, forward, metres)
/// and how far out the knee bends. Chosen with the anatomy tests: within joint ranges, shins
/// crossing cleanly.
pub const CROSS: [f32; 8] = [0.16, 0.22, 0.25, 0.99, 0.06, 0.19, 0.16, 1.42];

/// Lying on her side along the edge, head propped on one hand. Head towards screen-left for
/// `side` 1, screen-right for -1.
pub fn lie_side(clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32), side: f32) -> Pose {
    let base = sit(clock, met, look, 3.0);
    let mut q = Pose::identity();
    let breath = (clock * 2.0 * PI / 4.2).sin();
    q.body = rz(90.0);
    q.offset = Vec3::new(0.0, -met.hips_h + 0.13, 0.0);
    // legs loosely bent, top leg forward, one foot idly bobbing
    q.set("rightUpperLeg", rx(-14.0));
    q.set("rightLowerLeg", rx(22.0));
    q.set("leftUpperLeg", rx(-38.0) * rz(-6.0));
    q.set("leftLowerLeg", rx(48.0 + 10.0 * (clock * 1.4).sin().max(0.0)));
    q.set("leftFoot", rx(15.0));
    q.set("rightFoot", rx(15.0));
    // Upper body raised on the bottom elbow, which rests on the window edge. Positions below are
    // relative to the placed feet origin; the edge is at y = -offset.y.
    let up = Vec3::new(0.0, met.hips_h, 0.0);
    let body = q.body;
    let to_w = |p: Vec3| up + body * (p - up);
    let surf = -q.offset.y;
    let a = (met.rest[R_LARM] - met.rest[R_UARM]).length();
    let elbow_r = 0.045;
    let mut raise = 22.0;
    loop {
        q.set("spine", rz(-raise) * rx(breath * 0.6));
        q.set("chest", rz(-raise * 0.8) * rx(breath * 1.0));
        q.set("upperChest", rz(-raise * 0.2));
        let s_w = to_w(fk(&q, met).pos[R_UARM]);
        if s_w.y - surf - elbow_r <= a * 0.92 || raise <= 4.0 {
            break;
        }
        raise -= 2.0;
    }
    q.set("neck", rz(-2.0));
    let f = fk(&q, met);
    let s_w = to_w(f.pos[R_UARM]);
    let h = (s_w.y - surf - elbow_r).clamp(0.0, a * 0.98);
    let horiz = (a * a - h * h).sqrt();
    // elbow under the chest, a little towards her head and in front of her
    let e_w = s_w + Vec3::new(-0.45 * horiz, -h, 0.89 * horiz);
    // hand cupping her cheek
    let head_w = to_w(f.pos[HEAD]);
    let hand_w = head_w + Vec3::new(-0.02, -0.07, 0.07);
    let inv = body.inverse();
    limb(&mut q, met, R_UARM, inv * (e_w - s_w), inv * (hand_w - e_w));
    // top arm rests along her side onto the hip
    limb(&mut q, met, L_UARM, Vec3::new(-0.3, -1.0, 0.3), Vec3::new(-0.15, -1.0, 0.55));
    q.set("head", rz(18.0) * ry(look.0.clamp(-20.0, 20.0) * 0.3));
    q.curl = [0.4, 0.5];
    q.e("fun", 0.35).e("blink", 0.25);
    let q = if side < 0.0 { q.mirrored() } else { q };
    base.blend(&q, env(at, dur, 1.3))
}

/// Lying on her stomach along the edge, chin on one arm, the other hanging over the edge,
/// feet kicking in the air.
pub fn lie_belly(clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32), side: f32) -> Pose {
    let base = sit(clock, met, look, 3.0);
    let mut q = Pose::identity();
    // head towards -X, back up, her left side towards the viewer
    q.body = Quat::from_mat3(&Mat3::from_cols(Vec3::Z, Vec3::NEG_X, Vec3::NEG_Y));
    // (a breastplate is thicker, and all of his clothes should lie on top of the edge)
    let (thick, back) = if met.armed.is_some() { (0.165, -0.055) } else { (0.11, 0.0) };
    q.offset = Vec3::new(0.0, -met.hips_h + thick, back);
    q.set("spine", rx(-8.0));
    q.set("chest", rx(-10.0));
    q.set("neck", rx(-14.0) * ry(30.0));
    q.set("head", ry(45.0) * rx(-6.0) * rz(-8.0));
    // far arm folded under the chin
    limb(&mut q, met, R_UARM, Vec3::new(0.25, 0.4, 0.88), Vec3::new(1.0, 0.15, 0.2));
    // near arm dangling over the edge, swaying a little
    let sw = (clock * 1.1).sin();
    limb(&mut q, met, L_UARM, Vec3::new(0.15, 0.12 + 0.1 * sw, 1.0), Vec3::new(0.05, 0.05 + 0.22 * sw, 1.0));
    // lower legs up, kicking slowly
    let k = clock * 3.1;
    q.set("leftUpperLeg", rx(-4.0) * rz(-1.2));
    q.set("rightUpperLeg", rx(-4.0) * rz(1.2));
    q.set("leftLowerLeg", rx(80.0 + 26.0 * k.sin()));
    q.set("rightLowerLeg", rx(80.0 + 26.0 * (k + PI).sin()));
    q.set("leftFoot", rx(30.0 - 9.0 * (k - 0.8).sin()));
    q.set("rightFoot", rx(30.0 - 9.0 * (k + PI - 0.8).sin()));
    q.curl = [0.45, 0.55];
    q.e("fun", 0.5).e("joy", 0.2);
    let q = if side < 0.0 { q.mirrored() } else { q };
    base.blend(&q, env(at, dur, 1.3))
}

/// Pointing from where she sits (one hand stays on her knee).
pub fn sit_point(clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32), dir: Vec3) -> Pose {
    let base = sit(clock, met, look, 3.0);
    let flip = dir.x > 0.0;
    let d = if flip { Vec3::new(-dir.x, dir.y, dir.z) } else { dir }.normalize_or(Vec3::NEG_X);
    let lk = if flip { (-look.0, look.1) } else { look };
    let mut q = sit(clock, met, lk, 3.0);
    q.mul("spine", ry(-8.0 * (-d.x).max(0.0)));
    point_arm(&mut q, met, d);
    q.curl = [0.35, 0.9];
    q.point = [0.0, 1.0];
    q.e("fun", 0.5).e("surprised", 0.2);
    let q = if flip { q.mirrored() } else { q };
    base.blend(&q, env(at, dur, 0.4))
}

// ---------- climbing ----------

/// Hanging from an edge by her hands and climbing up onto it. `hands_y` is the edge height relative
/// to her feet origin; `pull` 0→1 bends the arms as she pulls up; `fold` 0→1 brings her knees up as
/// she gets her legs over; `lean` tips her forward over the edge.
pub fn climb(clock: f32, since: f32, met: &Metrics, hands_y: f32, pull: f32, fold: f32, lean: f32, look: (f32, f32)) -> Pose {
    let mut p = Pose::identity();
    let sw = (clock * 2.2).sin();
    // catching the edge leaves her swinging: hips first, shins a moment later, dying away
    let s = since.max(0.0);
    let swing = |t: f32| 17.0 * (-1.7 * t).exp() * (5.4 * t).sin() * (1.0 - pull);
    let (sway, late) = (swing(s), swing((s - 0.16).max(0.0)));
    // she draws her knees up a little to heave herself up
    let heave = (PI * ((s - 0.55) / 0.55).clamp(0.0, 1.0)).sin() * (1.0 - fold);
    // legs: dangling and swinging a little, then scrabbling, then tucked under her as she kneels up
    // on the edge (sitting back on her heels, knees slightly raised) so they never poke out below it
    let kick = (clock * 7.0).sin() * 12.0 * pull * (1.0 - fold);
    let lerp = |a: f32, b: f32| a + (b - a) * fold;
    let hang_l = -8.0 + 4.0 * sw - 22.0 * pull - kick - sway - 16.0 * heave;
    let hang_r = -8.0 - 4.0 * sw - 22.0 * pull + kick - sway - 9.0 * heave;
    p.set("leftUpperLeg", rx(lerp(hang_l, -102.0)) * rz(lerp(4.0, 12.0)));
    p.set("rightUpperLeg", rx(lerp(hang_r, -102.0)) * rz(lerp(-4.0, -12.0)));
    p.set("leftLowerLeg", rx(lerp(16.0 + 30.0 * pull + 28.0 * heave - 0.9 * late + kick, 156.0)));
    p.set("rightLowerLeg", rx(lerp(16.0 + 30.0 * pull + 18.0 * heave - 0.9 * late - kick, 156.0)));
    p.set("leftFoot", rx(lerp(25.0, 45.0)));
    p.set("rightFoot", rx(lerp(25.0, 45.0)));
    let roll = (clock * 7.0 - 0.6).sin() * 3.0 * pull * (1.0 - fold);
    p.set("spine", rx(4.0 + 14.0 * lean + 0.25 * sway - 3.0 * heave) * rz(roll));
    p.set("chest", rx(3.0 + 10.0 * lean) * rz(roll * 0.6));
    // hands on the edge: up above her while hanging, beside her hips once she's up
    let mut out = 0.19 + 0.06 * fold;
    if met.armed.is_some() {
        // armour takes more room: his hands go further out, and he kneels a little higher and further back,
        // not sitting right down on his heels. Chosen with the anatomy tests
        out += 0.10 * smooth(pull) + 0.15 * fold;
        p.hips += Vec3::new(0.0, 0.04, -0.08) * fold;
        for (side, sx) in [("left", 1.0f32), ("right", -1.0)] {
            p.mul(&format!("{side}UpperLeg"), rz(sx * 5.0 * fold));
            p.mul(&format!("{side}LowerLeg"), rx(-6.0 * fold));
        }
    }
    // hands end up on top of the edge, just behind its front face
    let z = 0.07 - 0.09 * fold;
    for (ua, hand, sx) in [(L_UARM, L_HAND, 1.0f32), (R_UARM, R_HAND, -1.0)] {
        let pole = Vec3::new(sx, -0.3 - 0.4 * fold, -0.4 - 0.6 * fold);
        ik(&mut p, met, ua, Vec3::new(sx * out, hands_y, z), pole);
        // palm down, fingers curled over the edge
        set_world(&mut p, met, hand, rx(60.0 - 30.0 * fold) * ry(-sx * 90.0));
    }
    let up_look = -24.0 * (1.0 - pull);
    look_at(&mut p, look.0 * pull * 0.6, up_look + look.1 * pull * 0.5);
    p.curl = [0.7 - 0.3 * fold, 0.7 - 0.3 * fold];
    p.e("surprised", 0.5 * (1.0 - pull)).e("angry", 0.35 * pull * (1.0 - fold)).e("joy", 0.5 * fold);
    p
}

// ---------- falling ----------

/// Falling through the air: arms up, legs bent, surprised.
pub fn fall(t: f32) -> Pose {
    let mut p = Pose::identity();
    let f = (t * 14.0).sin();
    let g = (t * 11.0 + 1.0).sin();
    p.set("leftUpperArm", rz(40.0 + f * 12.0) * rx(-10.0));
    p.set("rightUpperArm", rz(-40.0 - g * 12.0) * rx(-10.0));
    p.set("leftLowerArm", ry(-30.0 - g * 15.0));
    p.set("rightLowerArm", ry(30.0 + f * 15.0));
    p.set("leftUpperLeg", rx(-25.0 + g * 15.0));
    p.set("rightUpperLeg", rx(-5.0 - f * 15.0));
    p.set("leftLowerLeg", rx(45.0 + f * 10.0));
    p.set("rightLowerLeg", rx(30.0 - g * 10.0));
    p.set("spine", rx(-6.0));
    p.set("head", rx(-8.0));
    p.curl = [0.0, 0.0];
    p.e("surprised", 1.0).e("o", 0.6);
    p
}

/// Landing squash; `k` goes 1 → 0 as she recovers.
pub fn land(clock: f32, t: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let mut p = idle(clock, look);
    // she gives with her knees and hips, then straightens up, a touch too far, and settles
    let down = |t: f32| {
        let go = |from: f32, over: f32| smooth((t - from) / over);
        (0.55 + 0.45 * go(0.0, 0.11)) * (1.0 - go(0.17, 0.36)) - 0.07 * (PI * ((t - 0.50) / 0.34).clamp(0.0, 1.0)).sin()
    };
    let (k, late) = (down(t), down(t - 0.07));
    let size = met.hips_h / 1.0;
    crate::gait::on_her_feet(&mut p, met, 0.0, |p| {
        p.hips += Vec3::new(0.0, if k > 0.0 { -0.17 * k } else { 0.004 * k }, -0.055 * k.max(0.0)) * size;
        p.mul("hips", rx(17.0 * k));
        p.mul("spine", rx(11.0 * k));
        p.mul("chest", rx(6.0 * late));
        p.mul("neck", rx(-9.0 * k));
        p.mul("head", rx(-10.0 * late));
    });
    // her arms go out for balance and come down after the rest of her
    let arms = late.max(0.0);
    p.mul("leftUpperArm", rx(14.0 * arms) * rz(30.0 * arms));
    p.mul("rightUpperArm", rx(8.0 * arms) * rz(-34.0 * arms));
    p.mul("leftLowerArm", ry(-26.0 * arms));
    p.mul("rightLowerArm", ry(30.0 * arms));
    p.curl = [0.34 - 0.2 * arms, 0.34 - 0.2 * arms];
    p.e("surprised", 0.4 * k.max(0.0));
    p
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Head,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
    Body,
}

impl Part {
    /// Humanoid bone the cursor holds on to.
    pub fn anchor_bone(self) -> &'static str {
        match self {
            Part::Head => "head",
            Part::LeftArm => "leftHand",
            Part::RightArm => "rightHand",
            Part::LeftLeg => "leftFoot",
            Part::RightLeg => "rightFoot",
            Part::Body => "hips",
        }
    }
}

/// As far as `x`, but slower and slower towards `lo` and `hi` (either side of 0): a joint that's stretched
/// comes to rest against its muscles, not against a wall.
pub fn soft(x: f32, lo: f32, hi: f32) -> f32 {
    let most = if x < 0.0 { lo } else { hi };
    most * (x / most).tanh()
}

/// Her limbs while she's held: they have a weight of their own, so they trail behind when she's swung, go on a little
/// when she stops, and come back to how they hang when they're relaxed. (angle, speed) in degrees and seconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Limp {
    pub legs: (f32, f32),
    pub arms: (f32, f32),
    pub knees: (f32, f32),
}

impl Limp {
    /// `swing`: how far she's swung out (rad), `turn`: how that's speeding up (rad/s²), `lift`: how the hand
    /// that holds her is speeding up upwards (m/s²).
    pub fn step(&mut self, swing: f32, turn: f32, lift: f32, h: f32) {
        // (pull towards rest, how soon it settles, how much of a jerk it takes)
        for (x, rest, w, damp, push) in [
            (&mut self.legs, swing.to_degrees() * 0.12, 6.5, 0.45, -0.20 * turn.to_degrees()),
            (&mut self.arms, swing.to_degrees() * 0.18, 7.5, 0.45, -0.32 * turn.to_degrees()),
            (&mut self.knees, 0.0, 8.0, 0.42, -40.0 * lift),
        ] {
            x.1 += (w * w * (rest - x.0) - 2.0 * damp * w * x.1 + push) * h;
            x.0 += x.1 * h;
        }
    }
}

/// Hanging pose for each grabbed part. `kick` animates struggling; how her limbs trail is in `limp`, and `flip`
/// (0..1) how much of that there is yet.
pub fn hang(part: Part, t: f32, limp: &Limp, flip: f32) -> Pose {
    let mut p = Pose::identity();
    let k1 = (t * 7.0).sin();
    let k2 = (t * 7.0 + 2.2).sin();
    let legs = soft(limp.legs.0, 12.0, 12.0) * flip;
    let arms = |lo: f32, hi: f32| soft(limp.arms.0, lo, hi) * flip;
    // (dropped down, her legs are left behind and fold; pulled up, they're drawn straight)
    let fold = soft(limp.knees.0, 7.0, 18.0) * flip;
    let dangle_legs = |p: &mut Pose| {
        p.set("leftUpperLeg", rx(-10.0 + k1 * 16.0 - fold * 0.7) * rz(legs));
        p.set("rightUpperLeg", rx(-6.0 + k2 * 16.0 - fold * 0.7) * rz(legs));
        p.set("leftLowerLeg", rx(25.0 + k2 * 18.0 + fold));
        p.set("rightLowerLeg", rx(30.0 + k1 * 18.0 + fold));
        p.set("leftFoot", rx(25.0));
        p.set("rightFoot", rx(25.0));
    };
    match part {
        Part::Head => {
            arms_down(&mut p, 10.0, 14.0 + k1 * 6.0);
            p.mul("leftUpperArm", rx(-28.0 + k2 * 12.0) * rz(arms(17.5, 17.5)));
            p.mul("rightUpperArm", rx(-28.0 + k1 * 12.0) * rz(arms(17.5, 17.5)));
            dangle_legs(&mut p);
            p.set("neck", rx(-10.0));
            p.e("angry", 0.7).e("o", 0.3).e("blink_l", 0.0);
            p.curl = [0.7, 0.7];
        }
        Part::LeftArm | Part::RightArm => {
            let (held, free, sh) = if part == Part::LeftArm { ("left", "right", 1.0) } else { ("right", "left", -1.0) };
            p.set(&format!("{held}UpperArm"), rz(sh * 75.0));
            p.set(&format!("{held}LowerArm"), Quat::IDENTITY);
            p.set(&format!("{held}Shoulder"), rz(sh * 14.0));
            p.set(&format!("{free}UpperArm"), rx(-16.0 + k1 * 8.0) * rz(sh * 65.0 + if sh > 0.0 { arms(17.5, 8.0) } else { arms(8.0, 17.5) }));
            p.set(&format!("{free}LowerArm"), ry(sh * (20.0 + k2 * 10.0)));
            p.set("spine", rz(sh * 6.0));
            p.set("chest", rz(sh * 5.0));
            p.set("head", rz(sh * 10.0) * rx(-8.0));
            dangle_legs(&mut p);
            p.e("sorrow", 0.5).e("surprised", 0.4);
            if part == Part::LeftArm { p.curl = [1.0, 0.3] } else { p.curl = [0.3, 1.0] }
        }
        Part::LeftLeg | Part::RightLeg => {
            let (held, free) = if part == Part::LeftLeg { ("left", "right") } else { ("right", "left") };
            p.set(&format!("{held}UpperLeg"), Quat::IDENTITY);
            p.set(&format!("{held}LowerLeg"), rx(3.0));
            p.set(&format!("{free}UpperLeg"), rx(-35.0 + k1 * 20.0));
            p.set(&format!("{free}LowerLeg"), rx(75.0 + k2 * 20.0));
            // arms reach "up" in the body frame, which is down once she hangs upside-down
            p.set("leftUpperArm", rz(58.0 + k1 * 8.0 + arms(10.0, 10.0)));
            p.set("rightUpperArm", rz(-58.0 - k2 * 8.0 + arms(10.0, 10.0)));
            p.set("leftLowerArm", ry(-15.0));
            p.set("rightLowerArm", ry(15.0));
            p.set("spine", rx(-4.0));
            p.set("head", rx(-15.0));
            p.e("surprised", 0.9).e("o", 0.4);
            p.curl = [0.0, 0.0];
        }
        Part::Body => {
            // folded over the cursor like a ragdoll
            p.set("spine", rx(30.0));
            p.set("chest", rx(25.0));
            p.set("upperChest", rx(18.0));
            p.set("neck", rx(10.0));
            p.set("head", rx(5.0 + k1 * 4.0));
            arms_down(&mut p, 0.0, 15.0);
            // (face down and half turned away: what's sideways on the screen is forwards and backwards for her)
            p.mul("leftUpperArm", rx(-80.0 + k1 * 10.0 - arms(14.0, 14.0)));
            p.mul("rightUpperArm", rx(-80.0 + k2 * 10.0 - arms(14.0, 14.0)));
            p.set("leftUpperLeg", rx(-80.0 + k2 * 8.0 - legs));
            p.set("rightUpperLeg", rx(-80.0 + k1 * 8.0 - legs));
            p.set("leftLowerLeg", rx(15.0 + k1 * 15.0));
            p.set("rightLowerLeg", rx(15.0 + k2 * 15.0));
            p.e("sorrow", 0.8).e("blink", 0.4);
            p.curl = [0.1, 0.1];
        }
    }
    p
}

/// Orientation that makes each grabbed pose hang naturally below the anchor (canonical frame).
pub fn hang_orientation(part: Part) -> Quat {
    match part {
        Part::Head | Part::LeftArm | Part::RightArm => Quat::IDENTITY,
        Part::LeftLeg | Part::RightLeg => rz(180.0),
        Part::Body => ry(70.0) * rx(90.0),
    }
}

/// 0→1→0 envelope with `ease` seconds of fade at each end.
pub fn env(t: f32, dur: f32, ease: f32) -> f32 {
    let a = (t / ease).clamp(0.0, 1.0);
    let b = ((dur - t) / ease).clamp(0.0, 1.0);
    let x = a.min(b);
    x * x * (3.0 - 2.0 * x)
}

// ---------- placement ----------

pub fn facing(m: &Model) -> Quat {
    if m.faces_neg_z { Quat::from_rotation_y(PI) } else { Quat::IDENTITY }
}

/// Root transform for a standing/sitting character whose feet (root origin) are at `pos`.
/// `tilt` rotates the whole body about her hips in world space (tumbling upright after a drop);
/// `body` is the pose's own whole-body rotation about the hips (lying down), applied before the yaw.
pub fn place_standing(m: &Model, pos: Vec3, yaw_deg: f32, tilt: Quat, body: Quat, hips_h: f32) -> glam::Mat4 {
    let up = Vec3::new(0.0, hips_h, 0.0);
    glam::Mat4::from_translation(pos + up)
        * glam::Mat4::from_quat(tilt * Quat::from_rotation_y(yaw_deg.to_radians()) * body)
        * glam::Mat4::from_translation(-up)
        * glam::Mat4::from_quat(facing(m))
}

/// Body orientation while held, eased in by `k` (0 = how she was when grabbed, 1 = hanging).
/// `side` picks which way she flips over when held by a leg; `start` is her orientation at the grab.
pub fn hang_orientation_blend(part: Part, k: f32, side: f32, start: Quat) -> Quat {
    let k = smooth(k);
    let target = match part {
        Part::LeftLeg | Part::RightLeg => rz(side * 180.0 * k),
        Part::Body => Quat::IDENTITY.slerp(hang_orientation(part), k),
        _ => Quat::IDENTITY,
    };
    start.slerp(Quat::IDENTITY, k) * target
}

/// Root transform for a hanging character: the grabbed point sits at `cursor`, swung by `swing` rad.
/// Returns the root and the body's world rotation (for a smooth hand-off when she's let go).
/// The rig must already hold the hanging pose.
#[allow(clippy::too_many_arguments)]
pub fn place_hanging(m: &Model, rig: &mut Rig, part: Part, cursor: Vec3, swing: f32, flip: f32, side: f32, start: Quat) -> (glam::Mat4, Quat) {
    let body = hang_orientation_blend(part, flip, side, start);
    let orient = body * facing(m);
    rig.root = glam::Mat4::from_quat(orient);
    rig.update_world(m);
    let mut a = rig.pos(m.humanoid[part.anchor_bone()]);
    if part == Part::Head {
        // hold the top of the head rather than its centre
        a += body * Vec3::new(0.0, 0.13, 0.0);
    }
    let sw = Quat::from_rotation_z(swing);
    (
        glam::Mat4::from_translation(cursor) * glam::Mat4::from_quat(sw) * glam::Mat4::from_translation(-a) * glam::Mat4::from_quat(orient),
        sw * body,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lying on her side, the bottom elbow rests on the edge she's lying on.
    #[test]
    fn side_lying_elbow_on_edge() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let rig = Rig::new(&m);
        let met = metrics(&m, &rig);
        for side in [1.0, -1.0] {
            let p = lie_side(0.3, 5.0, 20.0, &met, (0.0, 0.0), side);
            let up = Vec3::new(0.0, met.hips_h, 0.0);
            let f = fk(&p, &met);
            let elbow = if side > 0.0 { R_LARM } else { L_LARM };
            let e = up + p.body * (f.pos[elbow] - up);
            let above = e.y + p.offset.y;
            eprintln!("side {side}: elbow joint {:.3} m above the edge", above);
            assert!((0.02..0.08).contains(&above), "elbow {above:.3} m above the edge");
        }
    }
}
