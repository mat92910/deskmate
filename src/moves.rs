//! Things she does now and then to pass the time, besides stretching and waving (those are in `anim`).

use crate::anim::{self, env, fk, ik, idle, limb, move_limb, rx, ry, rz, Metrics, Pose, L_UARM, R_UARM};
use crate::gait::{on_her_feet, tiptoe};
use glam::Vec3;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Bow,
    Yawn,
    Cheer,
    Think,
    Crouch,
    Shake,
    // a knight's own (see knight.rs)
    Salute,
    Guard,
    Cuts,
    Vigil,
    Challenge,
    Kneel,
    Paw,
    Pound,
    Inspect,
    Shoulder,
}

pub const MOVES: [Move; 6] = [Move::Bow, Move::Yawn, Move::Cheer, Move::Think, Move::Crouch, Move::Shake];

pub const KNIGHTS: [Move; 10] = [Move::Salute, Move::Guard, Move::Cuts, Move::Vigil, Move::Challenge, Move::Kneel, Move::Paw, Move::Pound, Move::Inspect, Move::Shoulder];

/// What there is to do for this one: a knight in armour doesn't shake himself like a wolf.
pub fn standing(met: &Metrics) -> Vec<Move> {
    match met.armed {
        Some(_) => KNIGHTS.into_iter().chain([Move::Bow, Move::Cheer, Move::Think]).collect(),
        None => MOVES.into_iter().filter(|v| !(met.skirt || met.robe) || *v != Move::Crouch).collect(),
    }
}

pub fn sitting(met: &Metrics) -> Vec<SitMove> {
    SITS.into_iter().filter(|s| met.armed.is_none() || !matches!(s, SitMove::EarScratch | SitMove::HugKnees | SitMove::LegOver)).filter(|s| !met.skirt || !matches!(s, SitMove::HugKnees | SitMove::LeanBack | SitMove::LegOver)).collect()
}

impl Move {
    pub fn name(self) -> &'static str {
        match self {
            Move::Bow => "bow",
            Move::Yawn => "yawn",
            Move::Cheer => "cheer",
            Move::Think => "think",
            Move::Crouch => "crouch",
            Move::Shake => "shake",
            Move::Salute => "salute",
            Move::Guard => "guard",
            Move::Cuts => "cuts",
            Move::Vigil => "vigil",
            Move::Challenge => "challenge",
            Move::Kneel => "kneel",
            Move::Paw => "paw",
            Move::Pound => "pound",
            Move::Inspect => "inspect",
            Move::Shoulder => "shoulder",
        }
    }
    /// How long it takes (s).
    pub fn lasts(self) -> f32 {
        match self {
            Move::Bow => 3.8,
            Move::Yawn => 4.2,
            Move::Cheer => 3.0,
            Move::Think => 5.6,
            Move::Crouch => 5.4,
            Move::Shake => 2.3,
            Move::Salute => 6.4,
            Move::Guard => 8.5,
            Move::Cuts => 8.2,
            Move::Vigil => 12.0,
            Move::Challenge => 7.4,
            Move::Kneel => 11.0,
            Move::Paw => 5.2,
            Move::Pound => 4.4,
            Move::Inspect => 9.0,
            Move::Shoulder => 10.0,
        }
    }
    /// `side` 1: with her right hand, -1: with her left.
    pub fn pose(self, clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics, side: f32) -> Pose {
        if KNIGHTS.contains(&self) {
            // (his sword is always in the same hand)
            return crate::knight::pose(self, clock, at, dur, look, met);
        }
        let look = if side < 0.0 { (-look.0, look.1) } else { look };
        let p = match self {
            Move::Bow => bow(clock, at, dur, look, met),
            Move::Yawn => yawn(clock, at, dur, look, met),
            Move::Cheer => cheer(clock, at, dur, look, met),
            Move::Think => think(clock, at, dur, look, met),
            Move::Crouch => crouch(clock, at, dur, look, met),
            _ => shake(clock, at, dur, look, met),
        };
        if side < 0.0 { p.mirrored() } else { p }
    }
}

pub fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    // (rounding can take it a hair past 1)
    (x * x * x * (x * (x * 6.0 - 15.0) + 10.0)).clamp(0.0, 1.0)
}

/// 0 → 1 between `a` and `b`, and back between `c` and `d`.
pub fn hold(t: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
    smooth((t - a) / (b - a)) * (1.0 - smooth((t - c) / (d - c)))
}

/// The point between her shoulders, and which way her chest is turned.
fn chest(p: &Pose, met: &Metrics) -> (Vec3, glam::Quat) {
    let f = fk(p, met);
    ((f.pos[L_UARM] + f.pos[R_UARM]) * 0.5, f.rot[3])
}

/// Blend from standing into `q` by `k`, the arms travelling in front of her.
fn into(base: &Pose, q: &Pose, met: &Metrics, k: f32, via: [Option<(Vec3, Vec3)>; 2]) -> Pose {
    let mut out = base.blend(q, k);
    for (ua, v) in [(L_UARM, via[0]), (R_UARM, via[1])] {
        if let Some(v) = v {
            move_limb(&mut out, met, base, q, ua, &[v], k);
        }
    }
    out
}

/// Turn her right hand at the wrist so that its fingers point at `to`.
fn aim_hand(q: &mut Pose, met: &Metrics, to: Vec3) {
    let f = fk(q, met);
    let arm = f.rot[anim::R_LARM];
    let turn = glam::Quat::from_rotation_arc(arm * Vec3::NEG_X, (to - f.pos[anim::R_HAND]).normalize_or(arm * Vec3::NEG_X));
    anim::set_world(q, met, anim::R_HAND, turn * arm);
}

/// A knight's bow: right hand to her heart, the other arm out behind her.
fn bow(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = env(at, dur, 0.75);
    let down = hold(at, 0.45, 1.35, dur - 1.55, dur - 0.55);
    let base = idle(clock, (look.0 * (1.0 - k), look.1 * (1.0 - k)));
    let mut q = idle(clock, (0.0, 0.0));
    q.mul("spine", rx(13.0 * down)).mul("chest", rx(6.0 * down));
    q.mul("neck", rx(2.0 * down)).mul("head", rx(5.0 * down));
    q.rot[0] = rx(17.0 * down);
    let (mid, c) = chest(&q, met);
    ik(&mut q, met, R_UARM, mid + c * Vec3::new(0.005, -0.125, 0.235), c * Vec3::new(-1.0, -0.55, 0.05));
    limb(&mut q, met, L_UARM, Vec3::new(0.62, -0.74, -0.28), Vec3::new(0.50, -0.80, -0.10));
    q.curl = [0.2, 0.12];
    q.e("blink", down).e("fun", 0.4);
    q.wag = 0.3;
    let mut out = into(&base, &q, met, k, [None, Some((Vec3::new(-0.45, -0.70, 0.52), Vec3::new(-0.10, -0.05, 1.0)))]);
    on_her_feet(&mut out, met, 0.0, |p| p.hips += Vec3::new(0.0, -0.016, -0.085) * down * k);
    out
}

/// A big yawn behind her hand, the other arm reaching up.
fn yawn(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = env(at, dur, 0.9);
    let gape = hold(at, 0.55, 1.35, 2.35, 3.0);
    let base = idle(clock, look);
    let mut q = idle(clock, (look.0 * 0.2, -4.0 - 7.0 * gape));
    q.mul("spine", rx(-5.0 * gape) * rz(-3.0 * gape)).mul("chest", rx(-4.0 * gape));
    q.set("leftShoulder", rz(9.0 * gape));
    limb(&mut q, met, L_UARM, Vec3::new(0.62, 0.78 + 0.1 * gape, 0.12), Vec3::new(0.12 + 0.12 * gape, 0.98, -0.05));
    // in front of her mouth, not on it
    let f = fk(&q, met);
    let mouth = f.pos[5] + f.rot[5] * Vec3::new(-0.105, -0.055, 0.150);
    ik(&mut q, met, R_UARM, mouth, Vec3::new(-0.85, -0.7, 0.10));
    aim_hand(&mut q, met, f.pos[5] + f.rot[5] * Vec3::new(0.030, -0.005, 0.165));
    q.curl = [0.65, 0.12];
    q.e("a", 0.95 * gape).e("blink", smooth(gape * 1.6)).e("sorrow", 0.25 * gape);
    into(&base, &q, met, k, [Some((Vec3::new(0.75, 0.15, 0.62), Vec3::new(0.35, 0.65, 0.68))), Some((Vec3::new(-0.45, -0.72, 0.52), Vec3::new(-0.15, 0.30, 0.94)))])
}

/// Two jumps for joy, arms in the air.
fn cheer(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = env(at, dur, 0.42);
    // each jump: down to gather, up and through the air, down to soften the landing
    let (mut air, mut dip, mut heels) = (0.0f32, 0.0f32, 0.0f32);
    for t0 in [0.38f32, 1.24] {
        let t = at - t0;
        const UP: f32 = 0.42;
        dip = dip.max((PI * ((t + 0.02) / 0.30).clamp(0.0, 1.0)).sin());
        let a = ((t - 0.27) / UP).clamp(0.0, 1.0);
        air = air.max(4.0 * a * (1.0 - a));
        heels = heels.max(hold(t, 0.14, 0.27, 0.27 + UP, 0.27 + UP + 0.12));
        dip = dip.max(0.85 * (PI * ((t - 0.27 - UP) / 0.36).clamp(0.0, 1.0)).sin());
    }
    let base = idle(clock, look);
    let mut q = idle(clock, (look.0 * 0.4, -5.0));
    let pump = 0.5 + 0.5 * air - 0.45 * dip;
    for (ua, s) in [(L_UARM, 1.0f32), (R_UARM, -1.0)] {
        limb(&mut q, met, ua, Vec3::new(s * (0.66 - 0.12 * pump), 0.50 + 0.36 * pump, 0.24), Vec3::new(s * (0.12 + 0.12 * pump), 0.98, 0.16));
    }
    q.mul("spine", rx(9.0 * dip - 5.0 * air));
    q.curl = [0.85, 0.85];
    q.e("joy", 1.0).e("a", 0.35 * air);
    q.wag = 1.0;
    let via = |s: f32| Some((Vec3::new(s * 0.72, -0.05, 0.66), Vec3::new(s * 0.40, 0.55, 0.72)));
    let mut out = into(&base, &q, met, k, [via(1.0), via(-1.0)]);
    let h = 21.0 * heels;
    on_her_feet(&mut out, met, h, |p| {
        p.hips += tiptoe(met, h) * 0.985;
        p.hips += Vec3::new(0.0, -0.095, -0.03) * dip;
    });
    // in the air her feet come along, tucked up a little behind her
    out.hips.y += 0.15 * air;
    for s in ["left", "right"] {
        out.mul(&format!("{s}UpperLeg"), rx(-5.0 * air)).mul(&format!("{s}LowerLeg"), rx(26.0 * air));
    }
    out
}

/// Hand to her chin, working something out; then she has it.
fn think(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    think_with(clock, at, dur, look, met, THINK)
}

/// Where her arms go while she thinks: the thinking hand's height and distance in front of her chin,
/// that elbow's direction (out, forward), how far in front of it the other hand holds on, and the
/// other elbow's direction (out, forward). Chosen with the anatomy tests.
pub const THINK: [f32; 7] = [-0.027, 0.279, 0.023, 0.727, 0.054, 0.825, 0.805];

pub fn think_with(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics, g: [f32; 7]) -> Pose {
    let k = env(at, dur, 0.85);
    let idea = hold(at, dur - 1.75, dur - 1.5, dur - 0.7, dur - 0.2);
    let base = idle(clock, look);
    let gaze = 16.0 * (at * 0.95 - 0.6).sin();
    let mut q = idle(clock, (gaze * (1.0 - idea), -11.0 * (1.0 - idea) - 3.0 * idea));
    q.mul("head", rz(-7.0 * (1.0 - idea)));
    let f = fk(&q, met);
    let (mid, c) = chest(&q, met);
    let chin = mid.lerp(f.pos[5], 0.5) + c * Vec3::new(-0.055, g[0], g[1]);
    ik(&mut q, met, R_UARM, chin, Vec3::new(g[2], -1.0, g[3]));
    // the other hand holds that elbow
    let elbow = fk(&q, met).pos[anim::R_LARM];
    ik(&mut q, met, L_UARM, elbow + Vec3::new(0.050, -(met.thick[R_UARM] + 0.045), g[4]), Vec3::new(g[5], -0.8, g[6]));
    // her chin comes down to meet the hand
    q.mul("neck", rx(9.0 * (1.0 - idea))).mul("head", rx(5.0 * (1.0 - idea)));
    q.curl = [0.3, 0.72];
    q.point = [0.0, 0.55];
    q.e("o", 0.7 * idea * (1.0 - smooth((at - dur + 1.2) / 0.3))).e("joy", 0.8 * smooth((at - dur + 1.25) / 0.3));
    q.wag = 0.1 + 0.8 * idea;
    into(&base, &q, met, k, [Some((Vec3::new(0.35, -0.75, 0.56), Vec3::new(0.02, -0.30, 0.95))), Some((Vec3::new(-0.42, -0.70, 0.58), Vec3::new(-0.10, 0.25, 0.96)))])
}

/// Down on her haunches for a look at whatever is below.
fn crouch(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = hold(at, 0.0, 1.05, dur - 1.1, dur);
    let base = idle(clock, look);
    let peer = hold(at, 1.0, 1.5, dur - 1.6, dur - 1.1);
    let mut q = idle(clock, (14.0 * peer * ((at - 1.0) * 1.7).sin(), 1.0 + 5.0 * peer));
    q.mul("spine", rx(6.0)).mul("chest", rx(3.0));
    q.rot[0] = rx(6.0);
    let down = met.hips_h * 0.56;
    q.hips += Vec3::new(0.0, -down, -0.035);
    q.e("o", 0.3 * peer).e("fun", 0.5);
    q.wag = 0.55;
    let mut out = base.blend(&q, k);
    let heels = 27.0 * smooth(k * 1.3 - 0.3);
    let hips = out.hips;
    out.hips = base.hips;
    let (turn, straight) = (out.rot[0], base.rot[0]);
    out.rot[0] = straight;
    for i in anim::L_ULEG..=anim::R_ULEG + 2 {
        out.rot[i] = base.rot[i];
    }
    on_her_feet(&mut out, met, heels, |p| {
        p.hips = hips + tiptoe(met, heels) * 0.8;
        p.rot[0] = turn;
    });
    // hands on her knees once they come up to meet them
    let f = fk(&out, met);
    let mut held = out.clone();
    for (ua, knee, s) in [(L_UARM, anim::L_LLEG, 1.0f32), (R_UARM, anim::R_LLEG, -1.0)] {
        ik(&mut held, met, ua, f.pos[knee] + Vec3::new(s * 0.01, met.thick[knee - 1] + 0.050, -0.045), Vec3::new(s, -0.3, -0.4));
        anim::set_world(&mut held, met, ua + 2, rx(30.0) * ry(-s * 90.0));
    }
    let hands = smooth((k - 0.25) / 0.75);
    for (ua, s) in [(L_UARM, 1.0f32), (R_UARM, -1.0)] {
        let b = out.clone();
        move_limb(&mut out, met, &b, &held, ua, &[(Vec3::new(s * 0.42, -0.62, 0.66), Vec3::new(s * 0.12, -0.45, 0.88))], hands);
        out.rot[ua + 2] = b.rot[ua + 2].slerp(held.rot[ua + 2], hands);
    }
    out
}

/// Shakes herself from head to tail, the way a wet wolf does.
fn shake(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = env(at, dur, 0.4);
    let base = idle(clock, look);
    let mut q = idle(clock, (0.0, 9.0));
    // starts at her head and runs down her
    let wave = |from: f32, size: f32| size * hold(at, 0.28 + from, 0.50 + from, 1.15 + from, 1.75 + from) * ((at - from) * TAU * 3.6).sin();
    q.mul("head", ry(wave(0.0, 17.0)) * rz(wave(0.02, 6.0))).mul("neck", ry(wave(0.03, 9.0)));
    q.mul("chest", ry(wave(0.09, 9.0))).mul("spine", ry(wave(0.14, 6.0)) * rx(9.0));
    for (ua, s) in [(L_UARM, 1.0f32), (R_UARM, -1.0)] {
        limb(&mut q, met, ua, Vec3::new(s * 0.52, -0.84, 0.10 + 0.01 * wave(0.12, 9.0) * s), Vec3::new(s * 0.40, -0.80, 0.42));
    }
    q.curl = [0.25, 0.25];
    q.e("blink", hold(at, 0.15, 0.35, 1.6, 1.85)).e("joy", 0.5 * smooth((at - 1.7) / 0.3));
    q.wag = hold(at, 0.6, 0.9, 1.9, 2.3);
    let mut out = base.blend(&q, k);
    let yaw = wave(0.18, 3.5) * k;
    on_her_feet(&mut out, met, 0.0, |p| {
        p.hips += Vec3::new(0.0, -0.022, -0.02) * k;
        p.rot[0] = ry(yaw) * p.rot[0];
    });
    out
}

/// Dozing off where she sits: her head sinks, sinks.. and she's awake again.
pub fn doze(clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32)) -> Pose {
    let k = env(at, dur, 1.2);
    // two nods, the second one deeper; each ends with a start
    let nod = |from: f32, over: f32| ((at - from) / over).clamp(0.0, 1.0).powf(1.6) * (1.0 - smooth((at - from - over - 0.35) / 0.28));
    let wake = dur - 2.3;
    let sink = (0.62 * nod(0.9, 1.9)).max(nod(3.4, wake - 0.35 - 3.4));
    let start = hold(at, wake, wake + 0.2, wake + 0.9, wake + 1.5);
    let glance = start * 24.0 * ((at - wake) * 4.2).sin();
    let mut q = anim::sit(clock * 0.8, met, (look.0 * 0.1 + glance, 4.0 - 6.0 * start), 1.0);
    q.mul("neck", rx(17.0 * sink)).mul("head", rx(17.0 * sink) * rz(9.0 * sink));
    q.mul("chest", rx(3.0 * sink)).mul("spine", rx(4.0 * sink - 3.0 * start));
    q.e("blink", (1.0 - start) * smooth(at / 1.1)).e("surprised", 0.7 * start).e("o", 0.35 * start);
    q.wag = 0.0;
    // the turn of her back doesn't take her hands off her knees
    let base = anim::sit(clock, met, look, 3.0);
    let mut out = base.blend(&q, k);
    anim::hands_on_knees(&mut out, met, 0.0);
    out
}

// ---------- sitting ----------

/// Things she does on the edge she's sitting on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SitMove {
    HugKnees,
    LeanBack,
    Reach,
    LegOver,
    EarScratch,
}

pub const SITS: [SitMove; 5] = [SitMove::HugKnees, SitMove::LeanBack, SitMove::Reach, SitMove::LegOver, SitMove::EarScratch];

impl SitMove {
    pub fn name(self) -> &'static str {
        match self {
            SitMove::HugKnees => "sit-hug",
            SitMove::LeanBack => "sit-lean",
            SitMove::Reach => "sit-reach",
            SitMove::LegOver => "sit-over",
            SitMove::EarScratch => "sit-scratch",
        }
    }
    /// How long it takes (s).
    pub fn lasts(self) -> f32 {
        match self {
            SitMove::HugKnees | SitMove::LeanBack | SitMove::LegOver => 11.0,
            SitMove::Reach => 5.0,
            SitMove::EarScratch => 5.5,
        }
    }
    /// How long she takes to settle into it, and to come out of it again (s), if her legs are up.
    pub fn ease(self) -> f32 {
        if self == SitMove::HugKnees { 2.3 } else { 1.6 }
    }
    /// Are her legs somewhere they have to come back from before she can get up?
    pub fn legs_up(self) -> bool {
        matches!(self, SitMove::HugKnees | SitMove::LegOver)
    }
    pub fn pose(self, clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32)) -> Pose {
        match self {
            SitMove::HugKnees => hug_knees(clock, at, dur, met, look),
            SitMove::LeanBack => lean_back(clock, at, dur, met, look),
            SitMove::Reach => reach(clock, at, dur, met, look),
            SitMove::LegOver => leg_over(clock, at, dur, met, look),
            SitMove::EarScratch => ear_scratch(clock, at, dur, met, look),
        }
    }
}

fn breath(clock: f32) -> f32 {
    (clock * TAU / 3.8).sin()
}

/// One hand resting on its own knee (as `anim::hands_on_knees`, for a single arm).
fn hand_on_knee(p: &mut Pose, met: &Metrics, ua: usize) {
    let mut q = p.clone();
    anim::hands_on_knees(&mut q, met, 0.0);
    for b in ua..ua + 3 {
        p.rot[b] = q.rot[b];
    }
}

/// Knees drawn up, arms round her shins, rocking a little.
fn hug_knees(clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32)) -> Pose {
    hug_with(clock, at, dur, met, look, &HUG)
}

/// How far her pelvis rolls back, how far in front her feet are, how far apart, how far down her shins
/// her hands meet, how far in front of them, how far apart, which way her elbows point (up, forward),
/// how far the arms are lifted out on the way. Chosen with the anatomy tests.
pub const HUG: [f32; 9] = [38.964, 0.613, 0.067, -0.163, 0.123, 0.122, 0.898, 0.224, 0.686];

pub fn hug_with(clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32), g: &[f32; 9]) -> Pose {
    let base = anim::sit(clock, met, look, 3.0);
    let k = env(at, dur, 2.3);
    let rock = (clock * 1.5).sin();
    let b = breath(clock);
    let mut q = Pose::identity();
    q.offset = Vec3::new(0.0, -(met.hips_h - 0.08), 0.0);
    // (rolled back, she sits a little higher, off the tails of her coat)
    q.hips = Vec3::new(0.0, 0.02, -0.10);
    q.rot[0] = rx(-g[0]);
    q.set("spine", rx(9.0 + g[0] * 0.5 + b * 0.6)).set("chest", rx(10.0 + g[0] * 0.3 + b));
    let hip = fk(&q, met).pos;
    for (ul, s) in [(anim::L_ULEG, 1.0f32), (anim::R_ULEG, -1.0)] {
        let foot = Vec3::new(s * g[2], -q.offset.y + met.shoe.ankle, hip[ul].z + g[1]);
        ik(&mut q, met, ul, foot, Vec3::new(s * 0.12, 1.0, 0.5));
        anim::set_world(&mut q, met, ul + 2, rx(0.0));
    }
    let f = fk(&q, met);
    for (ua, s, up) in [(L_UARM, 1.0f32, 0.0), (R_UARM, -1.0, 0.045)] {
        let shin = (f.pos[anim::L_LLEG].lerp(f.pos[anim::L_ULEG + 2], g[3]) + f.pos[anim::R_LLEG].lerp(f.pos[anim::R_ULEG + 2], g[3])) * 0.5;
        ik(&mut q, met, ua, shin + Vec3::new(s * g[5], up, met.thick[anim::L_LLEG] + g[4]), Vec3::new(s, g[6], g[7]));
        let fk1 = fk(&q, met);
        let arm = fk1.rot[ua + 1];
        let along = Vec3::new(-s, 0.0, 0.10).normalize();
        anim::set_world(&mut q, met, ua + 2, glam::Quat::from_rotation_arc(arm * Vec3::new(s, 0.0, 0.0), arm * Vec3::new(s, 0.0, 0.0).lerp(arm.inverse() * along, 0.7).normalize()) * arm);
    }
    q.curl = [0.45, 0.45];
    anim::look_at(&mut q, look.0 * 0.6, look.1 * 0.5 - 8.0);
    q.mul("head", rz(6.0 * (clock * 0.55).sin()));
    q.e("fun", 0.6);
    q.wag = 0.12;
    let mut out = base.blend(&q, k);
    // she rolls back first, coming up a little off the seat (and the tails of her coat) on the way
    out.rot[0] = base.rot[0].slerp(q.rot[0], smooth(k / 0.7));
    out.hips.y += 0.12 * k * (1.0 - k);
    // her arms lift out of the way, her legs come up one after the other, then her arms go round them
    for (leg, w) in [(anim::L_ULEG, ((k - 0.16) / 0.46).clamp(0.0, 1.0)), (anim::R_ULEG, ((k - 0.26) / 0.46).clamp(0.0, 1.0))] {
        let s = if leg == anim::L_ULEG { 1.0 } else { -1.0 };
        move_limb(&mut out, met, &base, &q, leg, &[(Vec3::new(s * 0.18, 0.32, 0.93), Vec3::new(s * 0.05, -0.92, 0.38))], smooth(w));
        let (a, b) = (fk(&base, met).rot[leg + 2], fk(&q, met).rot[leg + 2]);
        anim::set_world(&mut out, met, leg + 2, a.slerp(b, smooth(w)));
    }
    for (ua, s) in [(L_UARM, 1.0f32), (R_UARM, -1.0)] {
        move_limb(&mut out, met, &base, &q, ua, &[(Vec3::new(s * 0.78, 0.0, g[8]), Vec3::new(s * 0.35, 0.10, 0.93)), (Vec3::new(s * 0.72, -0.10, 0.70), Vec3::new(s * 0.05, -0.02, 1.0))], k);
    }
    out.body = rx(1.6 * rock * k);
    out
}

/// Leaning back on her hands, feet dangling, watching the clouds.
fn lean_back(clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32)) -> Pose {
    let base = anim::sit(clock, met, look, 3.0);
    let k = env(at, dur, 1.4);
    let b = breath(clock);
    let mut q = anim::sit(clock, met, (0.0, 0.0), 11.0);
    q.rot[0] = rx(-10.0);
    for (ul, s) in [("left", 1.0f32), ("right", -1.0)] {
        q.set(&format!("{ul}UpperLeg"), rx(-74.0) * rz(5.0 * s));
    }
    q.set("spine", rx(-7.0 + b * 0.5)).set("chest", rx(-5.0 + b));
    let drift = 13.0 * (clock * 0.42).sin();
    q.set("neck", ry(drift * 0.4) * rx(-3.0)).set("head", ry(drift * 0.6) * rx(-7.0) * rz(5.0 * (clock * 0.42 - 0.6).sin()));
    q.mul("neck", ry(look.0 * 0.12));
    let surf = -q.offset.y;
    for (ua, s) in [(L_UARM, 1.0f32), (R_UARM, -1.0)] {
        let sh = fk(&q, met).pos[ua];
        ik(&mut q, met, ua, Vec3::new(sh.x + s * 0.12, surf + 0.055, sh.z - 0.17), Vec3::new(s * 0.5, 0.0, -1.0));
        // palm flat on the edge, fingers out and a little back
        anim::set_world(&mut q, met, ua + 2, ry(s * 12.0) * rz(-s * 14.0));
    }
    q.curl = [0.06, 0.06];
    q.e("fun", 0.7).e("blink", 0.12);
    q.wag = 0.1;
    into(&base, &q, met, k, [Some((Vec3::new(0.62, -0.74, 0.22), Vec3::new(0.40, -0.80, 0.42))), Some((Vec3::new(-0.62, -0.74, 0.22), Vec3::new(-0.40, -0.80, 0.42)))])
}

/// A long stretch where she sits: arms up, back arched, legs out, toes pointed.
fn reach(clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32)) -> Pose {
    let k = env(at, dur, 1.15);
    let far = hold(at, 0.9, 1.9, dur - 1.9, dur - 1.1);
    let base = anim::sit(clock, met, look, 3.0);
    let mut q = anim::sit(clock, met, (0.0, -4.0 - 9.0 * far), 0.0);
    let tremble = far * 0.5 * (clock * 38.0).sin();
    q.set("spine", rx(3.0 - 11.0 * far) * rz(2.0 * (at * 1.4).sin() * far)).set("chest", rx(1.0 - 10.0 * far));
    for (s, sx) in [("left", 1.0f32), ("right", -1.0)] {
        q.set(&format!("{s}UpperLeg"), rx(-86.0 - 2.0 * far) * rz(4.0 * sx));
        q.set(&format!("{s}LowerLeg"), rx(80.0 - 56.0 * far + tremble));
        q.set(&format!("{s}Foot"), rx(10.0 + 30.0 * far));
        q.mul(&format!("{s}Shoulder"), rz(sx * 9.0 * far));
    }
    for (ua, s) in [(L_UARM, 1.0f32), (R_UARM, -1.0)] {
        limb(&mut q, met, ua, Vec3::new(s * (0.50 - 0.14 * far), 0.86, 0.20 - 0.10 * far), Vec3::new(-s * (0.30 - 0.22 * far), 0.95, 0.10));
    }
    q.curl = [0.55 - 0.45 * far, 0.55 - 0.45 * far];
    q.e("blink", smooth(far * 1.5)).e("o", 0.35 * far).e("joy", 0.7 * smooth((at - dur + 1.6) / 0.4));
    q.wag = 0.5 * smooth((at - dur + 1.9) / 0.5);
    let via = |s: f32| Some((Vec3::new(s * 0.80, 0.0, 0.60), Vec3::new(s * 0.30, 0.62, 0.72)));
    into(&base, &q, met, k, [via(1.0), via(-1.0)])
}

/// One leg over the other, hands folded on top, the foot bobbing.
fn leg_over(clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32)) -> Pose {
    over_with(clock, at, dur, met, look, &OVER)
}

/// Where the top knee goes: how far along the other thigh, across, above and in front; which way that
/// shin hangs (across, forward); how the lower leg stands (turned in, bent); where the hands are on the
/// knee (above, behind). Chosen with the anatomy tests.
pub const OVER: [f32; 10] = [0.946, -0.081, 0.060, 0.035, 0.205, 0.676, -5.1, 74.0, 0.043, -0.066];

pub fn over_with(clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32), g: &[f32; 10]) -> Pose {
    let base = anim::sit(clock, met, look, 3.0);
    let k = env(at, dur, 1.6);
    let bob = (clock * 2.3).sin();
    let b = breath(clock);
    let mut q = anim::sit(clock, met, (0.0, 0.0), 0.0);
    q.set("neck", rx(0.0)).set("head", rx(0.0));
    q.set("spine", rx(4.0 + b * 0.6)).set("chest", rx(1.0 + b));
    let thick = met.thick[anim::L_ULEG];
    q.set("leftUpperLeg", rx(-80.0) * rz(g[6])).set("leftLowerLeg", rx(g[7])).set("leftFoot", rx(8.0));
    let f = fk(&q, met);
    // over the other thigh, just behind its knee
    let over = f.pos[anim::L_ULEG].lerp(f.pos[anim::L_LLEG], g[0]) + Vec3::new(g[1], 2.0 * thick + g[2], g[3]);
    limb(&mut q, met, anim::R_ULEG, over - f.pos[anim::R_ULEG], Vec3::new(g[4], -0.90, g[5] + 0.07 * bob));
    q.set("rightFoot", rx(8.0 + 9.0 * bob));
    let f = fk(&q, met);
    let knee = f.pos[anim::R_LLEG];
    for (ua, s, up) in [(R_UARM, -1.0f32, g[8]), (L_UARM, 1.0, g[8] + 0.04)] {
        ik(&mut q, met, ua, knee + Vec3::new(s * 0.055, thick + up, g[9]), Vec3::new(s, -0.45, -0.35));
        anim::set_world(&mut q, met, ua + 2, rx(18.0) * ry(-s * 128.0));
    }
    q.curl = [0.28, 0.3];
    anim::look_at(&mut q, look.0, look.1 - 2.0);
    q.mul("head", rz(3.5));
    q.e("fun", 0.65);
    q.wag = 0.1;
    let mut out = base.blend(&q, k);
    move_limb(&mut out, met, &base, &q, anim::R_ULEG, &[(Vec3::new(-0.16, 0.24, 0.95), Vec3::new(0.02, -0.55, 0.84)), (Vec3::new(0.20, 0.32, 0.92), Vec3::new(0.22, -0.55, 0.80))], smooth((k - 0.12) / 0.88));
    for (ua, s) in [(L_UARM, 1.0f32), (R_UARM, -1.0)] {
        move_limb(&mut out, met, &base, &q, ua, &[(Vec3::new(s * 0.60, -0.45, 0.66), Vec3::new(s * 0.12, 0.12, 0.98))], k);
    }
    out
}

/// A good scratch behind the ear, the way a wolf does it: her foot can't help joining in.
fn ear_scratch(clock: f32, at: f32, dur: f32, met: &Metrics, look: (f32, f32)) -> Pose {
    let base = anim::sit(clock, met, look, 3.0);
    let k = env(at, dur, 0.9);
    let go = hold(at, 0.85, 1.1, 2.5, 2.7) + hold(at, 3.05, 3.25, dur - 1.15, dur - 0.95);
    let quick = (at * TAU * 4.6).sin() * go;
    let mut q = anim::sit(clock, met, (0.0, 0.0), 2.0);
    q.set("neck", rx(3.0) * rz(-5.0)).set("head", rx(6.0) * rz(-12.0 - 1.2 * quick) * ry(8.0));
    q.mul("chest", rz(-4.0));
    let f = fk(&q, met);
    let ear = f.pos[5] + f.rot[5] * Vec3::new(-0.200, 0.115 + 0.013 * quick, -0.045);
    ik(&mut q, met, R_UARM, ear, Vec3::new(-1.0, -0.35, 0.45));
    aim_hand(&mut q, met, f.pos[5] + f.rot[5] * Vec3::new(-0.060, 0.200 + 0.013 * quick, -0.075));
    q.mul("leftLowerLeg", rx(-9.0 * go * (1.0 + (at * TAU * 4.6).sin())));
    hand_on_knee(&mut q, met, L_UARM);
    q.curl = [0.35, 0.42 + 0.12 * quick];
    q.e("blink", go.min(1.0)).e("joy", 0.55 * (1.0 - go.min(1.0))).e("fun", 0.5);
    q.wag = 0.2 + 0.5 * go;
    let mut out = into(&base, &q, met, k, [None, Some((Vec3::new(-0.80, -0.15, 0.58), Vec3::new(-0.35, 0.60, 0.72)))]);
    hand_on_knee(&mut out, met, L_UARM);
    out
}
