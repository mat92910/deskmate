//! What a knight does to pass the time: his sword and shield come off his back, and go back there.
//!
//! His sword goes where the move says (where its guard is, and which way the blade points), and his hand
//! goes with it. Directions are as in `anim`: he faces +Z, his left is +X.

use crate::anim::{self, arc, env, fk, idle, ik, limb, limb_dirs, move_limb, rx, ry, rz, Gear, Metrics, Pose, L_UARM, R_UARM};
use crate::gait::{bend_leg, on_her_feet, standing_foot_at};
use crate::moves::{hold, smooth, Move};
use glam::{Mat3, Quat, Vec3};
use std::f32::consts::{PI, TAU};

pub fn pose(what: Move, clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    match what {
        Move::Salute => salute(clock, at, dur, look, met),
        Move::Guard => guard(clock, at, dur, look, met),
        Move::Cuts => cuts(clock, at, dur, look, met),
        Move::Vigil => vigil(clock, at, dur, look, met),
        Move::Challenge => challenge(clock, at, dur, look, met),
        Move::Kneel => kneel(clock, at, dur, look, met),
        Move::Paw => paw(clock, at, dur, look, met),
        Move::Pound => pound(clock, at, dur, look, met),
        Move::Inspect => inspect(clock, at, dur, look, met),
        _ => shoulder(clock, at, dur, look, met),
    }
}

/// How long his hand takes to get to the handle over his shoulder (s), and the sword to come out.
const REACH: f32 = 0.80;
const DRAW: f32 = 1.05;
/// The middle of his closed right hand, from the wrist.
const PALM: Vec3 = Vec3::new(-0.090, -0.036, 0.004);

/// Where the guard of his sword is, and which way the blade points.
type Way = (Vec3, Vec3);

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// Where a sword (0) or shield (1) is while it's on his back.
fn on_back(p: &Pose, met: &Metrics, i: usize) -> (Vec3, Quat) {
    let f = fk(p, met);
    let (t, q) = met.armed.map_or((v(0.0, 0.2, -0.2), Quat::IDENTITY), |a| a.gear[i]);
    (f.pos[3] + f.rot[3] * t, f.rot[3] * q)
}

/// The way through some places at some times, without stopping at each (but at the first and the last).
fn through(keys: &[(f32, Way)], t: f32) -> Way {
    let n = keys.len();
    if t <= keys[0].0 {
        return keys[0].1;
    }
    if t >= keys[n - 1].0 {
        return keys[n - 1].1;
    }
    let i = keys.windows(2).position(|w| t < w[1].0).unwrap_or(n - 2);
    let slope = |i: usize, f: &dyn Fn(Way) -> Vec3| {
        if i == 0 || i == n - 1 {
            return Vec3::ZERO;
        }
        let (a, b, c) = (keys[i - 1], keys[i], keys[i + 1]);
        let (l, r) = ((f(b.1) - f(a.1)) / (b.0 - a.0), (f(c.1) - f(b.1)) / (c.0 - b.0));
        // the gentler of the two sides rules, or it would swing past
        let k = (l.length().min(r.length()) * 2.0).min((l + r).length() * 0.5);
        (l + r).normalize_or_zero() * k
    };
    let (t0, t1) = (keys[i].0, keys[i + 1].0);
    let h = t1 - t0;
    let s = (t - t0) / h;
    let go = |f: &dyn Fn(Way) -> Vec3| {
        let (a, b) = (f(keys[i].1), f(keys[i + 1].1));
        a * (2.0 * s * s * s - 3.0 * s * s + 1.0) + slope(i, f) * h * (s * s * s - 2.0 * s * s + s) + b * (-2.0 * s * s * s + 3.0 * s * s) + slope(i + 1, f) * h * (s * s * s - s * s)
    };
    // (a turn of nearly half a circle goes round, not through the middle)
    let straight = go(&|w: Way| w.1);
    let d = if straight.length() > 0.35 { straight.normalize() } else { arc(&[keys[i].1 .1, keys[i + 1].1 .1], smooth(s)) };
    (go(&|w: Way| w.0), d)
}

/// Close a hand round a handle: `grip` is the middle of the hand, `d` which way the thumb's side of it
/// faces along the handle, `pole` where the elbow goes. Right hand or left.
fn close_on(q: &mut Pose, met: &Metrics, ua: usize, grip: Vec3, d: Vec3, pole: Vec3) {
    let s = if ua == L_UARM { 1.0 } else { -1.0 };
    let palm = Vec3::new(-s * PALM.x, PALM.y, PALM.z);
    let mut along = (grip - fk(q, met).pos[ua]).normalize_or(Vec3::Z);
    for _ in 0..4 {
        // a wrist only gives so much sideways: beyond that the handle lies askew in his hand
        let c = along.dot(d).clamp(-0.45, 0.45);
        // (nearly in line with his arm, the handle lies along his palm, thumb up)
        let over = d - along * along.dot(d);
        let up = Vec3::Y - along * along.y;
        let across = (over + up * (1.0 - smooth(over.length() / 0.75))).normalize_or(along.any_orthonormal_vector());
        let z = across * (1.0 - c * c).sqrt() + along * c;
        let x = (along - z * along.dot(z)).normalize_or(z.any_orthonormal_vector()) * s;
        let hand = Quat::from_mat3(&Mat3::from_cols(x, z.cross(x), z)).normalize();
        ik(q, met, ua, grip - hand * palm, pole);
        along = limb_dirs(q, met, ua).1;
        anim::set_world(q, met, ua + 2, hand);
    }
    q.curl[(ua != L_UARM) as usize] = 0.78;
}

/// The hand flat on top of something, its fingers pointing along `to`.
fn lay_on(q: &mut Pose, met: &Metrics, ua: usize, top: Vec3, to: Vec3, pole: Vec3) {
    let s = if ua == L_UARM { 1.0 } else { -1.0 };
    let x = Vec3::new(to.x, 0.0, to.z).normalize() * s;
    let hand = Quat::from_mat3(&Mat3::from_cols(x, Vec3::Y, x.cross(Vec3::Y))).normalize();
    ik(q, met, ua, top - hand * Vec3::new(-s * PALM.x * 0.72, -0.026, 0.0), pole);
    anim::set_world(q, met, ua + 2, hand);
    q.curl[(ua != L_UARM) as usize] = 0.30;
}

/// The sword is in his right hand (by `w`), wherever that hand is, with its guard and blade like this.
fn carry(q: &mut Pose, met: &Metrics, (s, d): Way, w: f32) {
    let f = fk(q, met);
    let (h, r) = (f.pos[anim::R_HAND], f.rot[anim::R_HAND]);
    let x = r * Vec3::X;
    let x = (x - d * x.dot(d)).normalize_or(d.any_orthonormal_vector());
    let y = -d;
    let rot = Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y)));
    q.gear[0] = Gear { w, pos: r.inverse() * (s - h), rot: (r.inverse() * rot).normalize() };
}

/// The shield in his left hand: its middle, and the way it faces.
fn take_shield(q: &mut Pose, met: &Metrics, c: Vec3, n: Vec3, pole: Vec3, w: f32) {
    let n = n.normalize();
    let up = (Vec3::Y - n * n.y).normalize_or(Vec3::Z);
    close_on(q, met, L_UARM, c - n * 0.060, up, pole);
    let f = fk(q, met);
    let (h, r) = (f.pos[anim::L_HAND], f.rot[anim::L_HAND]);
    let rot = Quat::from_mat3(&Mat3::from_cols(up.cross(n), up, n));
    q.gear[1] = Gear { w, pos: r.inverse() * (c - h), rot: (r.inverse() * rot).normalize() };
}

/// Ready in front of him.
const READY: Way = (Vec3::new(-0.27, 1.10, 0.36), Vec3::new(0.16, 0.86, 0.48));
/// From his back over the shoulder.
const OUT: [Way; 2] = [(Vec3::new(-0.33, 1.86, -0.02), Vec3::new(0.16, -0.88, -0.44)), (Vec3::new(-0.40, 1.72, 0.27), Vec3::new(-0.10, 0.25, -0.96))];

/// Everything his sword does: out of its place, through `middle`, and back again.
fn sword_way(q: &Pose, met: &Metrics, at: f32, dur: f32, middle: &[(f32, Way)]) -> (Way, f32) {
    let (s, r) = on_back(q, met, 0);
    let home = (s, r * Vec3::NEG_Y);
    let end = dur - REACH;
    let mut keys = vec![(REACH, home), (REACH + 0.36, OUT[0]), (REACH + 0.70, OUT[1])];
    keys.extend(middle);
    keys.extend([(end - 0.80, OUT[1]), (end - 0.40, OUT[0]), (end, home)]);
    (through(&keys, at.clamp(REACH, end)), smooth((at - REACH) / 0.10) * smooth((end - at) / 0.10))
}

/// How far along the handle he holds it: `up`, from the guard.
const UP: f32 = 0.085;

/// Hand him his sword: his arm reaches for the handle, goes with the sword, and comes back down.
fn with_sword(q: &mut Pose, met: &Metrics, at: f32, dur: f32, middle: &[(f32, Way)], pole: Vec3) -> Way {
    let (way, w) = sword_way(q, met, at, dur, middle);
    // over his shoulder the elbow is up
    let over = 1.0 - hold(at, REACH + 0.25, REACH + DRAW, dur - REACH - DRAW, dur - REACH - 0.25);
    let pole = pole.lerp(v(-0.9, 0.35, 0.55), over);
    close_on(q, met, R_UARM, way.0 - way.1 * UP, way.1, pole);
    carry(q, met, way, w);
    way
}

/// From standing into `q`: his body by `k`, each arm by its own share along a way in front of him.
fn into(base: &Pose, q: &Pose, met: &Metrics, k: f32, arms: [f32; 2], up: [bool; 2]) -> Pose {
    let mut out = base.blend(q, k);
    out.gear = q.gear;
    for (i, ua) in [L_UARM, R_UARM].into_iter().enumerate() {
        let s = if i == 0 { 1.0 } else { -1.0 };
        let high = [(v(s * 0.74, -0.10, 0.64), v(s * 0.42, 0.50, 0.75)), (v(s * 0.80, 0.34, 0.48), v(s * 0.05, 0.96, 0.25))];
        let low = [(v(s * 0.55, -0.70, 0.46), v(s * 0.10, -0.12, 0.98))];
        move_limb(&mut out, met, base, q, ua, if up[i] { &high } else { &low }, arms[i]);
        out.rot[ua + 2] = base.rot[ua + 2].slerp(q.rot[ua + 2], arms[i]);
        out.curl[i] = base.curl[i] + (q.curl[i] - base.curl[i]) * arms[i];
    }
    out
}

/// One foot: how far it is from where it stands, how it's turned out (degrees), its heel lifted (degrees).
#[derive(Clone, Copy, Default)]
struct Step {
    x: f32,
    z: f32,
    turn: f32,
    up: f32,
    heel: f32,
}

/// `k` of the way through a step to `to`.
fn step(k: f32, to: Step, high: f32) -> Step {
    let s = smooth(k);
    Step { x: to.x * s, z: to.z * s, turn: to.turn * s, up: to.up * s + high * (PI * k.clamp(0.0, 1.0)).sin(), heel: to.heel * s }
}

/// Stand on both feet, wherever they've stepped to.
fn stand_on(p: &mut Pose, met: &Metrics, left: Step, right: Step) {
    for (i, (t, thigh)) in [(left, anim::L_ULEG), (right, anim::R_ULEG)].into_iter().enumerate() {
        let s = if i == 0 { 1.0 } else { -1.0 };
        let q = ry(s * t.turn);
        let (rel, toes) = crate::gait::rock(met, t.heel);
        let front = q * Vec3::Z;
        let ankle = standing_foot_at(met, i) + v(s * t.x, t.up, t.z) + front * rel.x + Vec3::Y * (rel.y - met.shoe.ankle);
        bend_leg(p, met, thigh, ankle, front);
        anim::set_world(p, met, thigh + 2, q * rx(t.heel));
        p.toes[i] = toes;
    }
}

/// The point between his shoulders, and which way his chest is turned.
fn chest(p: &Pose, met: &Metrics) -> (Vec3, Quat) {
    let f = fk(p, met);
    ((f.pos[L_UARM] + f.pos[R_UARM]) * 0.5, f.rot[3])
}

fn arm_out(q: &mut Pose, met: &Metrics, u: Vec3, l: Vec3) {
    limb(q, met, L_UARM, u, l);
}

/// His sword upright before his visor, then swept down to the side.
fn salute(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = env(at, dur, 0.7);
    let base = idle(clock, look);
    let bow = hold(at, 3.35, 3.9, 4.1, 4.6);
    let mut q = idle(clock, (look.0 * 0.15, 1.0));
    q.mul("spine", rx(5.0 * bow)).mul("chest", rx(3.0 * bow)).mul("head", rx(13.0 * bow));
    let front = (v(-0.055, 1.27, 0.37), v(0.0, 1.0, 0.03));
    let mids = [(2.15, front), (3.15, front), (3.62, (v(-0.44, 1.12, 0.36), v(-0.62, -0.10, 0.78))), (3.95, (v(-0.46, 0.97, 0.20), v(-0.50, -0.80, 0.32))), (4.15, (v(-0.46, 0.97, 0.20), v(-0.50, -0.80, 0.32)))];
    with_sword(&mut q, met, at, dur, &mids, v(-0.8, -0.75, 0.0));
    arm_out(&mut q, met, v(0.30, -0.95, -0.02), v(0.16, -0.97, 0.16));
    q.e("blink", bow);
    let r = hold(at, 0.0, REACH, dur - REACH, dur);
    let mut out = into(&base, &q, met, k, [k, r], [false, true]);
    on_her_feet(&mut out, met, 0.0, |_| {});
    out
}

/// Sword and shield, knees bent, watching for whoever is coming.
fn guard(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = env(at, dur, 0.7);
    let base = idle(clock, look);
    let set = hold(at, 1.35, 2.0, dur - 2.35, dur - 1.6);
    let bob = (at * 2.6).sin() * set;
    // two quick looks round the shield, and one blow caught on it
    let scan = set * 24.0 * ((at - 2.0) * 1.25).sin();
    let hit = hold(at, 5.05, 5.13, 5.18, 5.55);
    let mut q = idle(clock, (scan, 4.0 * set));
    q.rot[0] = ry(-16.0 * set) * rx(5.0 * set);
    q.mul("spine", rx(5.0 * set - 4.0 * hit)).mul("chest", ry(-4.0 * set));
    q.mul("neck", ry(10.0 * set)).mul("head", ry(8.0 * set));
    q.hips += v(0.0, -0.105 * set - 0.010 * bob - 0.02 * hit, -0.05 * set - 0.05 * hit);
    let high = (v(-0.40, 1.42, 0.14), v(0.10, 0.90, -0.38));
    let sway = v(0.008 * bob, 0.010 * bob, 0.0);
    let held = (high.0 + sway, high.1);
    with_sword(&mut q, met, at, dur, &[(REACH + DRAW + 0.3, READY), (2.75, held), (dur - 2.6, held), (dur - 1.95, READY)], v(-1.0, -0.55, -0.1));
    // his shield comes round his left side
    let (home, turn) = on_back(&q, met, 1);
    let end = dur - REACH - 0.1;
    let front = (v(0.17, 1.20, 0.43) + sway * 0.6 - v(0.0, 0.0, 0.06) * hit, v(0.16, 0.06, 1.0).normalize());
    let side = (v(0.50, 1.12, 0.06), v(0.96, 0.05, 0.25).normalize());
    let (c, n) = through(&[(REACH, (home, turn * Vec3::Z)), (REACH + 0.42, side), (REACH + 0.95, front), (end - 0.95, front), (end - 0.42, side), (end, (home, turn * Vec3::Z))], at);
    // (it's let go of behind his back: his arm only goes as far as an arm can)
    let near = smooth((at - REACH + 0.10) / 0.42) * smooth((end + 0.10 - at) / 0.42);
    take_shield(&mut q, met, side.0.lerp(c, near), side.1.lerp(n, near), v(0.9, -0.7, -0.25), near);
    q.e("angry", 0.75 * set);
    let r = hold(at, 0.0, REACH, dur - REACH, dur);
    let l = hold(at, 0.10, REACH, end, dur - 0.05);
    let mut out = into(&base, &q, met, k, [l, r], [false, true]);
    let (on, off) = ((at - 1.25) / 0.55, (at - (dur - 2.15)) / 0.55);
    let go = |lead: f32| if at < dur * 0.5 { on - lead } else { 1.0 - (off - lead) };
    stand_on(&mut out, met, step(go(0.0), Step { x: 0.05, z: 0.17, turn: 6.0, ..Default::default() }, 0.045), step(go(0.45), Step { x: 0.09, z: -0.19, turn: 38.0, ..Default::default() }, 0.045));
    out
}

/// Practice: one cut down across, one back up, and a thrust.
fn cuts(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = env(at, dur, 0.7);
    let base = idle(clock, look);
    let set = hold(at, 1.35, 1.95, dur - 2.35, dur - 1.6);
    let mids: [(f32, Way); 14] = [
        (1.95, READY),
        (2.45, (v(-0.38, 1.66, 0.12), v(-0.18, 0.62, -0.76))),
        (2.70, (v(-0.39, 1.67, 0.08), v(-0.20, 0.52, -0.83))),
        (2.88, (v(-0.10, 1.32, 0.50), v(0.06, 0.45, 0.89))),
        (3.02, (v(0.10, 1.04, 0.44), v(0.66, -0.42, 0.62))),
        (3.30, (v(0.16, 0.98, 0.32), v(0.88, -0.44, 0.10))),
        (3.62, (v(0.14, 1.08, 0.33), v(0.96, 0.05, 0.10))),
        (3.80, (v(-0.10, 1.22, 0.50), v(0.30, 0.12, 0.95))),
        (3.94, (v(-0.38, 1.30, 0.38), v(-0.76, 0.32, 0.56))),
        (4.25, (v(-0.50, 1.34, 0.18), v(-0.90, 0.40, 0.02))),
        (4.80, (v(-0.38, 1.20, 0.12), v(0.72, 0.06, 0.69))),
        (4.98, (v(0.02, 1.26, 0.50), v(0.80, 0.04, 0.60))),
        (5.28, (v(0.02, 1.26, 0.49), v(0.80, 0.04, 0.60))),
        (5.60, READY),
    ];
    let twist = |t: f32| {
        let m = [(1.6f32, 0.0f32), (2.60, -26.0), (3.05, 26.0), (3.40, 30.0), (3.60, 28.0), (4.0, -20.0), (4.30, -26.0), (4.72, -30.0), (4.98, 24.0), (5.30, 23.0), (6.0, 0.0)];
        let i = m.windows(2).position(|w| t < w[1].0).unwrap_or(m.len() - 2);
        m[i].1 + (m[i + 1].1 - m[i].1) * smooth((t - m[i].0) / (m[i + 1].0 - m[i].0))
    };
    let turn = twist(at);
    let lunge = hold(at, 4.78, 4.98, 5.30, 5.85);
    let gather = hold(at, 4.3, 4.65, 4.75, 4.95);
    let mut q = idle(clock, (0.0, 2.0));
    q.rot[0] = ry(turn * 0.40) * rx(4.0 * set + 6.0 * lunge);
    q.mul("spine", ry(turn * 0.30) * rx(4.0 * set)).mul("chest", ry(turn * 0.32));
    q.mul("neck", ry(-turn * 0.42)).mul("head", ry(-turn * 0.42));
    q.hips += v(0.0, -0.085 * set - 0.060 * lunge, -0.02 * set + 0.13 * lunge - 0.05 * gather);
    with_sword(&mut q, met, at, dur, &mids, v(-1.0, -0.65, -0.1));
    // the other arm keeps his balance
    let bal = turn / 30.0;
    arm_out(&mut q, met, v(0.72, -0.62 + 0.12 * bal, -0.12 - 0.12 * bal), v(0.62, -0.25, 0.62 - 0.2 * bal));
    q.e("angry", 0.8 * set);
    let r = hold(at, 0.0, REACH, dur - REACH, dur);
    let mut out = into(&base, &q, met, k, [set, r], [false, true]);
    let (on, off) = ((at - 1.25) / 0.5, (at - (dur - 2.1)) / 0.5);
    let go = |lead: f32| if at < dur * 0.5 { on - lead } else { 1.0 - (off - lead) };
    let mut left = step(go(0.0), Step { x: 0.05, z: 0.15, turn: 6.0, ..Default::default() }, 0.045);
    left.z += 0.20 * lunge;
    left.up += 0.035 * ((PI * ((at - 4.76) / 0.22).clamp(0.0, 1.0)).sin() + (PI * ((at - 5.40) / 0.42).clamp(0.0, 1.0)).sin());
    let mut right = step(go(0.45), Step { x: 0.09, z: -0.18, turn: 38.0, ..Default::default() }, 0.045);
    right.heel = 26.0 * lunge;
    stand_on(&mut out, met, left, right);
    out
}

/// Both hands on the pommel, the point of the sword on the ground: he could stand like this all night.
fn vigil(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = env(at, dur, 0.7);
    let base = idle(clock, look);
    let set = hold(at, 2.75, 3.35, dur - 3.2, dur - 2.6);
    let watch = 20.0 * hold(at, 4.0, 4.9, 6.0, 6.9) - 22.0 * hold(at, 6.2, 7.2, dur - 4.4, dur - 3.4);
    let mut q = idle(clock, (look.0 * 0.5 * (1.0 - set) + watch, 3.0 * set));
    q.mul("spine", rx(1.5 * set));
    let down = (v(0.0, 1.018, 0.36), v(0.0, -1.0, 0.0));
    let lift = (v(-0.10, 1.12, 0.40), v(-0.06, -0.92, 0.38));
    let turning = (v(-0.24, 1.22, 0.42), v(-0.50, 0.05, 0.86));
    let way = with_sword(&mut q, met, at, dur, &[(REACH + DRAW - 0.05, READY), (2.15, turning), (2.45, lift), (2.75, down), (dur - 2.75, down), (dur - 2.45, lift), (dur - 2.2, turning), (dur - 1.9, READY)], v(-0.9, -0.55, 0.1));
    // his hands move up onto the pommel once it stands
    let top = way.0 - way.1 * 0.352;
    let mut on = q.clone();
    lay_on(&mut on, met, R_UARM, top, v(0.80, 0.0, 0.60), v(-1.0, -0.75, 0.05));
    lay_on(&mut on, met, L_UARM, top + Vec3::Y * 0.040, v(-0.80, 0.0, 0.60), v(1.0, -0.75, 0.05));
    let grip = q.clone();
    for (ua, by) in [(L_UARM, 1.0), (R_UARM, set)] {
        for b in ua..ua + 3 {
            q.rot[b] = grip.rot[b].slerp(on.rot[b], by);
        }
    }
    q.curl = [on.curl[0], grip.curl[1] + (on.curl[1] - grip.curl[1]) * set];
    let w = q.gear[0].w;
    carry(&mut q, met, way, w);
    let r = hold(at, 0.0, REACH, dur - REACH, dur);
    let mut out = into(&base, &q, met, k, [set, r], [false, true]);
    // feet a little apart
    let (a, b) = ((at - 2.0) / 0.45, (at - (dur - 2.4)) / 0.45);
    let go = |lead: f32| if at < dur * 0.5 { a - lead } else { 1.0 - (b - lead) };
    out.hips.y -= 0.012 * set;
    stand_on(&mut out, met, step(go(0.0), Step { x: 0.055, turn: 12.0, ..Default::default() }, 0.03), step(go(0.6), Step { x: 0.055, turn: 12.0, ..Default::default() }, 0.03));
    out
}

/// Sword on shield, three times: come on, then! And the sword held high.
fn challenge(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = env(at, dur, 0.7);
    let base = idle(clock, look);
    let set = hold(at, 1.35, 1.9, dur - 2.2, dur - 1.5);
    const BEATS: [f32; 3] = [2.55, 3.10, 3.65];
    let knock: f32 = BEATS.iter().map(|b| if at < *b { 0.0 } else { (-(at - b) / 0.07).exp() }).sum();
    let roar = hold(at, 4.15, 4.5, 5.2, 5.6);
    let mut q = idle(clock, (look.0 * 0.2, 3.0 * set - 14.0 * roar));
    q.rot[0] = ry(-8.0 * set * (1.0 - roar)) * rx(3.0 * set);
    q.mul("spine", rx(4.0 * set - 9.0 * roar + 1.5 * knock)).mul("chest", rx(-5.0 * roar));
    q.hips += v(0.0, -0.055 * set * (1.0 - 0.6 * roar) - 0.008 * knock, -0.02 * set);
    let (open, shut) = ((v(-0.36, 1.16, 0.46), v(0.10, 0.90, 0.42)), (v(-0.30, 1.13, 0.55), v(0.83, 0.42, 0.37)));
    let mut mids = vec![(REACH + DRAW, READY)];
    for b in BEATS {
        mids.extend([(b - 0.24, open), (b, shut)]);
    }
    let high = (v(-0.33, 1.84, 0.16), v(-0.06, 0.99, 0.06));
    mids.extend([(3.90, open), (4.50, high), (5.15, high)]);
    with_sword(&mut q, met, at, dur, &mids, v(-1.0, -0.5, 0.1));
    let (home, turn) = on_back(&q, met, 1);
    let end = dur - REACH - 0.1;
    let front = (v(0.15, 1.18, 0.42) - v(0.02, 0.0, 0.025) * knock + v(0.14, -0.05, -0.10) * roar, v(0.10, 0.10, 1.0).lerp(v(0.55, 0.1, 0.8), roar).normalize());
    let side = (v(0.50, 1.12, 0.06), v(0.96, 0.05, 0.25).normalize());
    let (c, n) = through(&[(REACH, (home, turn * Vec3::Z)), (REACH + 0.42, side), (REACH + 0.95, front), (end - 0.95, front), (end - 0.42, side), (end, (home, turn * Vec3::Z))], at);
    let near = smooth((at - REACH + 0.10) / 0.42) * smooth((end + 0.10 - at) / 0.42);
    take_shield(&mut q, met, side.0.lerp(c, near), side.1.lerp(n, near), v(0.9, -0.7, -0.25), near);
    q.e("angry", 0.8 * set * (1.0 - roar)).e("surprised", roar);
    let r = hold(at, 0.0, REACH, dur - REACH, dur);
    let l = hold(at, 0.10, REACH, end, dur - 0.05);
    let mut out = into(&base, &q, met, k, [l, r], [false, true]);
    let (a, b) = ((at - 1.3) / 0.5, (at - (dur - 2.1)) / 0.5);
    let go = |lead: f32| if at < dur * 0.5 { a - lead } else { 1.0 - (b - lead) };
    stand_on(&mut out, met, step(go(0.0), Step { x: 0.07, z: 0.07, turn: 12.0, ..Default::default() }, 0.04), step(go(0.5), Step { x: 0.08, z: -0.06, turn: 26.0, ..Default::default() }, 0.04));
    out
}

/// On one knee, his hands round the handle, his head bowed over it.
fn kneel(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = env(at, dur, 0.7);
    let base = idle(clock, look);
    let down = hold(at, 2.95, 4.15, dur - 4.3, dur - 3.0);
    let bow = hold(at, 4.0, 4.8, dur - 5.0, dur - 4.3);
    let mut q = idle(clock, (0.0, 2.0));
    q.mul("spine", rx(4.0 * down + 3.0 * bow)).mul("chest", rx(3.0 * bow)).mul("neck", rx(9.0 * bow)).mul("head", rx(15.0 * bow));
    let thigh = (met.rest[anim::R_LLEG] - met.rest[anim::R_ULEG]).length();
    // (his knee comes down on its guard)
    let low = met.hips_h - (met.rest[anim::HIPS].y - met.rest[anim::R_ULEG].y) - (0.105 + thigh * 0.985);
    q.hips += v(0.0, -low, 0.0) * down;
    let z = 0.40;
    let stood = (v(0.0, 1.018, z), v(0.0, -1.0, 0.0));
    let lift = (v(-0.10, 1.12, 0.43), v(-0.06, -0.92, 0.38));
    let turning = (v(-0.24, 1.22, 0.42), v(-0.50, 0.05, 0.86));
    let way = with_sword(&mut q, met, at, dur, &[(REACH + DRAW - 0.05, READY), (2.15, turning), (2.45, lift), (2.72, stood), (dur - 2.75, stood), (dur - 2.45, lift), (dur - 2.2, turning), (dur - 1.9, READY)], v(-0.9, -0.55, 0.1));
    // he takes the handle the other way up, in both hands, on his way down
    let swap = hold(at, 2.72, 3.25, dur - 3.3, dur - 2.78);
    let mut both = q.clone();
    close_on(&mut both, met, R_UARM, way.0 - way.1 * 0.075, -way.1, v(-0.8, -1.0, 0.1));
    close_on(&mut both, met, L_UARM, way.0 - way.1 * 0.180, -way.1, v(0.8, -1.0, 0.1));
    let grip = q.clone();
    for (ua, by) in [(L_UARM, 1.0), (R_UARM, swap)] {
        for b in ua..ua + 3 {
            q.rot[b] = grip.rot[b].slerp(both.rot[b], by);
        }
    }
    q.curl = [0.78, 0.78];
    let w = q.gear[0].w;
    carry(&mut q, met, way, w);
    q.e("blink", bow);
    let r = hold(at, 0.0, REACH, dur - REACH, dur);
    let mut out = into(&base, &q, met, k, [swap, r], [false, true]);
    // left foot forward, the right one back on its toes
    let left = step(if at < dur * 0.5 { (at - 2.55) / 0.55 } else { (dur - 2.45 - at) / 0.55 }, Step { x: 0.03, z: 0.20, turn: 6.0, ..Default::default() }, 0.05);
    let s = smooth(down);
    // the knee straight under his hip, the shin along the ground behind it
    let right = Step { x: 0.0, z: -0.36 * s, turn: 3.0 * s, up: 0.0, heel: 54.0 * s };
    stand_on(&mut out, met, left, right);
    out
}

/// Head down, scraping the ground like a boar that has seen something it doesn't like.
fn paw(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = env(at, dur, 0.75);
    let base = idle(clock, look);
    let stamp = hold(at, 3.55, 3.75, 3.80, 3.92);
    let thud = if at < 3.92 { 0.0 } else { (-(at - 3.92) / 0.12).exp() };
    let toss = hold(at, 0.7, 1.10, 1.15, 1.6) + hold(at, 3.90, 4.20, 4.25, 4.75);
    // three scrapes: the foot goes forward in the air, and back along the ground
    let t = ((at - 1.15) / 0.72).clamp(0.0, 3.0);
    let on = hold(at, 1.0, 1.2, 3.25, 3.5);
    let part = t.fract();
    let (fwd, high) = if part < 0.42 { (smooth(part / 0.42), (PI * part / 0.42).sin()) } else { (1.0 - smooth((part - 0.42) / 0.58), 0.0) };
    let drag = on * if part >= 0.42 { (PI * (part - 0.42) / 0.58).sin() } else { 0.0 };
    let mut q = idle(clock, (look.0 * 0.25, 0.0));
    q.rot[0] = rx(15.0) * rz(-3.0 * on);
    q.mul("spine", rx(12.0 + 2.0 * drag)).mul("chest", rx(9.0) * ry(5.0 * drag));
    q.mul("neck", rx(-10.0 - 5.0 * toss)).mul("head", rx(-6.0 - 13.0 * toss) * rz(5.0 * toss));
    q.hips += v(0.030 * on.max(stamp), -0.070 - 0.012 * drag - 0.022 * thud, -0.075);
    for (ua, s) in [(L_UARM, 1.0f32), (R_UARM, -1.0)] {
        limb(&mut q, met, ua, v(s * 0.70, -0.66, -0.18 - 0.06 * drag), v(s * 0.34, -0.72, 0.60));
    }
    q.curl = [0.9, 0.9];
    q.e("angry", 1.0);
    let mut out = into(&base, &q, met, k, [k, k], [false, false]);
    let right = Step { z: on * (0.17 * fwd - 0.15), up: on * 0.115 * high + 0.20 * stamp, turn: 4.0 * k, heel: 14.0 * drag, ..Default::default() };
    stand_on(&mut out, met, Step { x: 0.02 * k, turn: 8.0 * k, ..Default::default() }, right);
    out
}

/// Fist on his breastplate, twice, and a roar with his arms wide.
fn pound(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = env(at, dur, 0.55);
    let base = idle(clock, look);
    const HITS: [f32; 2] = [0.92, 1.42];
    let off = HITS.iter().map(|h| (((at - h).abs() - 0.02) / 0.22).clamp(0.0, 1.0)).fold(1.0, f32::min);
    let knock: f32 = HITS.iter().map(|h| if at < *h { 0.0 } else { (-(at - h) / 0.08).exp() }).sum();
    let roar = hold(at, 1.62, 2.12, 3.05, 3.75);
    // (and from there his arms come down, not back to his chest)
    let open = smooth((at - 1.62) / 0.50);
    let shake = roar * (at * TAU * 7.0).sin();
    let mut q = idle(clock, (look.0 * 0.2, -15.0 * roar + 3.0));
    q.mul("spine", rx(-10.0 * roar - 1.5 * knock)).mul("chest", rx(-8.0 * roar - 1.5 * knock));
    q.mul("head", ry(1.6 * shake));
    q.hips += v(0.0, -0.035 * (1.0 - roar) - 0.02 * roar, 0.03 * roar);
    let mut hit = q.clone();
    let (mid, c) = chest(&hit, met);
    ik(&mut hit, met, R_UARM, mid + c * v(0.03 - 0.05 * off, -0.045, 0.275 + 0.13 * smooth(off)), c * v(-1.0, -0.35, 0.25));
    limb(&mut hit, met, L_UARM, v(0.36, -0.93, 0.0), v(0.20, -0.95, 0.22));
    for (ua, s) in [(L_UARM, 1.0f32), (R_UARM, -1.0)] {
        limb(&mut q, met, ua, v(s * 0.86, -0.42 + 0.01 * shake, 0.20), v(s * 0.62, 0.42 + 0.02 * shake, 0.62));
    }
    let wide = q.clone();
    q = hit.blend(&wide, 0.0);
    for (ua, s) in [(L_UARM, 1.0f32), (R_UARM, -1.0)] {
        move_limb(&mut q, met, &hit, &wide, ua, &[(v(s * 0.70, -0.55, 0.45), v(s * 0.25, 0.05, 0.96))], open);
        q.rot[ua + 2] = hit.rot[ua + 2].slerp(wide.rot[ua + 2], open);
    }
    q.curl = [0.95, 0.95];
    q.e("angry", 0.8 * (1.0 - roar)).e("surprised", roar);
    let mut out = into(&base, &q, met, k, [k, k], [false, false]);
    let (hips, turned) = (out.hips, out.rot[0]);
    out.hips = base.hips;
    on_her_feet(&mut out, met, 0.0, |p| {
        p.hips = hips;
        p.rot[0] = turned;
    });
    out
}

/// A look along the blade, and a wipe down its length.
fn inspect(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = env(at, dur, 0.7);
    let base = idle(clock, look);
    let set = hold(at, 2.2, 2.9, dur - 2.9, dur - 2.25);
    // from the guard out to the point, and back
    let slide = smooth((at - 3.1) / 1.5) * (1.0 - smooth((at - 5.0) / 0.9));
    let nod = hold(at, 5.75, 5.95, 6.0, 6.25);
    let mut q = idle(clock, (set * (-14.0 + 34.0 * slide), 5.0 + 11.0 * set + 7.0 * nod));
    q.mul("head", rz(-5.0 * set * (1.0 - slide)));
    q.mul("spine", rx(3.0 * set));
    let flat = (v(-0.27, 1.17, 0.40), v(0.985, 0.13, 0.05).normalize());
    let way = with_sword(&mut q, met, at, dur, &[(REACH + DRAW, READY), (2.75, flat), (dur - 2.75, flat), (dur - REACH - DRAW, READY)], v(-0.9, -0.8, 0.0));
    // the other hand under it, palm up
    let p = way.0 + way.1 * (0.36 + 0.24 * slide);
    let s = v(0.15, 0.0, 1.0).normalize();
    ik(&mut q, met, L_UARM, p - s * 0.085 - Vec3::Y * 0.050, v(0.9, -0.9, -0.1));
    let x = s;
    let y = -(Vec3::Y - x * x.y).normalize();
    anim::set_world(&mut q, met, anim::L_HAND, Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y))).normalize());
    q.curl[0] = 0.42;
    q.e("fun", 0.5 * nod);
    let r = hold(at, 0.0, REACH, dur - REACH, dur);
    let mut out = into(&base, &q, met, k, [set, r], [false, true]);
    on_her_feet(&mut out, met, 0.0, |_| {});
    out
}

/// The sword over his shoulder, a hand on his hip, his weight on one leg: at ease.
fn shoulder(clock: f32, at: f32, dur: f32, look: (f32, f32), met: &Metrics) -> Pose {
    let k = env(at, dur, 0.7);
    let base = idle(clock, look);
    let set = hold(at, 2.0, 2.8, dur - 2.6, dur - 1.9);
    let tap = set * 0.5 * (1.0 - (at * 3.4).cos()) * hold(at, 4.4, 4.8, 6.4, 6.9);
    let mut q = idle(clock, (look.0 * 0.6 + 12.0 * set * ((at - 2.5) * 0.8).sin(), look.1 * 0.5));
    let rest = (v(-0.205, 1.20, 0.29) + v(0.0, 0.012, 0.0) * tap, v(-0.32 - 0.02 * tap, 0.79, -0.53 + 0.10 * tap).normalize());
    with_sword(&mut q, met, at, dur, &[(REACH + DRAW, READY), (2.7, rest), (dur - 2.6, rest), (dur - REACH - DRAW, READY)], v(-0.7, -1.0, 0.05));
    let f = fk(&q, met);
    ik(&mut q, met, L_UARM, f.pos[0] + v(0.235, 0.085, 0.075), v(1.0, 0.05, -0.35));
    let x = v(-0.45, -0.70, 0.35).normalize();
    let y = (v(1.0, 0.0, 0.1) - x * v(1.0, 0.0, 0.1).dot(x)).normalize();
    anim::set_world(&mut q, met, anim::L_HAND, Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y))).normalize());
    q.curl[0] = 0.55;
    q.e("fun", 0.6 * set);
    let r = hold(at, 0.0, REACH, dur - REACH, dur);
    let mut out = into(&base, &q, met, k, [set, r], [false, true]);
    on_her_feet(&mut out, met, 0.0, |p| crate::gait::settle_hips(p, met, 0.9 * set, 1.0));
    out
}
