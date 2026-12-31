//! Walking the way people do it. Her feet are planted in the world and stay exactly where they
//! landed until they push off again; her hips travel over them; the legs are worked out from that
//! (instead of swinging the legs and hoping the feet match the ground). The timing and the curves
//! follow recorded gait of young women (stance and swing shares, how far the knee bends in swing,
//! pelvis and trunk turning against each other, arms swinging against the legs). It also covers
//! what a plain walk cycle leaves out: setting off, slowing down, gathering her feet, and turning
//! on the spot by taking steps.

use crate::anim::{self, Metrics, Pose};
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// The part of a cycle a foot spends on the ground.
const STANCE: f32 = 0.615;
/// How far ahead of her hips a foot lands, as a part of the step.
const LEAD: f32 = 0.468;
/// Half the distance between her two lines of footprints (metres): as close as her shoes let them be.
fn half_width(met: &Metrics) -> f32 {
    met.shoe.half - 0.0105
}
const TOE_OUT: f32 = 5.0;

/// How fast she walks when she's going somewhere: an easy pace for her length of leg.
pub fn pace(met: &Metrics) -> f32 {
    1.28 * leg(met)
}

/// How fast she goes: she picks up speed over her first two steps, and slows down for the last two.
/// `t`: since she set off, `rem`: how far there is to go.
pub fn speed(t: f32, rem: f32, full: f32) -> f32 {
    let off = full * smooth((t - 0.10) / 1.15);
    let stop = if rem < 1e3 { (2.0 * 1.05 * rem).sqrt().min(rem * 5.0) } else { full };
    off.min(stop)
}

/// The same when she runs off: `t` since she started.
pub fn sprint(t: f32, met: &Metrics) -> f32 {
    dash(met) * smooth((t - 0.02) / 0.9)
}

/// How fast she runs.
pub fn dash(met: &Metrics) -> f32 {
    3.3 * leg(met)
}

/// The timing of her steps at a given speed: walking, running, or in between as she speeds up.
#[derive(Clone, Copy)]
struct Timing {
    /// cycles a second
    rate: f32,
    /// the part of a cycle a foot is on the ground
    stance: f32,
    /// how far ahead of her hips it lands (metres)
    lead: f32,
    /// 0 walking .. 1 running
    run: f32,
}

fn timing(met: &Metrics, v: f32) -> Timing {
    let (v, full) = (v.abs(), pace(met));
    let walk = (0.74 + 0.26 * (v / full).min(1.2)) / CYCLE;
    let run = smooth((v - full * 1.12) / (full * 0.9));
    let l = |a: f32, b: f32| a + (b - a) * run;
    Timing { rate: l(walk, 1.38), stance: l(STANCE, 0.355), lead: l(LEAD * v * 0.5 / walk, 0.305 * leg(met)), run }
}

/// One full cycle at that pace, in seconds.
const CYCLE: f32 = 1.21;

fn leg(met: &Metrics) -> f32 {
    let r = &met.rest;
    r[anim::L_ULEG].distance(r[anim::L_ULEG + 1]) + r[anim::L_ULEG + 1].distance(r[anim::L_ULEG + 2])
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn smoother(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

/// The larger of the two, easing from one to the other within `k`.
fn soft_max(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.max(b) + h * h * k * 0.25
}

/// A smooth curve through the given (time, value) points.
fn curve(t: f32, k: &[(f32, f32)]) -> f32 {
    let n = k.len();
    if t <= k[0].0 {
        return k[0].1;
    }
    if t >= k[n - 1].0 {
        return k[n - 1].1;
    }
    let i = (0..n - 1).find(|&i| t < k[i + 1].0).unwrap_or(n - 2);
    let slope = |i: usize| {
        let (a, b) = (i.saturating_sub(1), (i + 1).min(n - 1));
        (k[b].1 - k[a].1) / (k[b].0 - k[a].0)
    };
    let h = k[i + 1].0 - k[i].0;
    let x = (t - k[i].0) / h;
    let (a, b, ma, mb) = (k[i].1, k[i + 1].1, slope(i) * h, slope(i + 1) * h);
    let (x2, x3) = (x * x, x * x * x);
    a * (2.0 * x3 - 3.0 * x2 + 1.0) + ma * (x3 - 2.0 * x2 + x) + b * (3.0 * x2 - 2.0 * x3) + mb * (x3 - x2)
}

/// The free leg from push-off to landing (0..1): thigh from the vertical (+ forwards) and knee bend.
fn free_leg(w: f32) -> (f32, f32) {
    let th = curve(w, &[(0.0, -9.0), (0.10, 0.5), (0.20, 10.0), (0.30, 17.5), (0.41, 23.0), (0.52, 26.0), (0.64, 27.0), (0.76, 26.2), (0.87, 24.5), (1.0, 22.5)]);
    let kn = curve(w, &[(0.0, 38.0), (0.10, 54.0), (0.20, 63.0), (0.29, 65.0), (0.40, 59.0), (0.52, 45.5), (0.64, 30.0), (0.76, 16.0), (0.88, 7.0), (1.0, 5.0)]);
    (th, kn)
}

/// The same for running: the heel comes up behind her, then the knee drives through.
fn free_leg_running(w: f32) -> (f32, f32) {
    let th = curve(w, &[(0.0, -18.0), (0.10, -17.0), (0.20, -8.0), (0.32, 7.0), (0.43, 21.0), (0.55, 33.0), (0.68, 39.5), (0.80, 37.5), (0.90, 29.5), (1.0, 21.0)]);
    let kn = curve(w, &[(0.0, 21.0), (0.10, 42.0), (0.20, 68.0), (0.32, 91.0), (0.42, 98.0), (0.55, 90.0), (0.68, 67.0), (0.80, 41.0), (0.90, 23.0), (1.0, 16.0)]);
    (th, kn)
}

/// How the foot is pitched against the ground while it's down (+ = heel up). `down`: how long it has been
/// down (seconds), `u`: where in the cycle it is, `strike`: how far the toes were up as it landed,
/// `push`: how fully it pushes off.
fn planted_pitch(down: f32, u: f32, strike: f32, push: f32, on: &Timing) -> f32 {
    let land = -strike * (1.0 - smooth(down / 0.105));
    let up = on.stance * 0.54 - 0.04 * on.run;
    let x = ((u - up) / (on.stance - up)).max(0.0);
    land + 58.0 * push * x.powf(2.35 - 0.85 * on.run)
}

/// Where the ankle is over the spot the foot stands on, for a foot pitched like that (forwards, up),
/// and how far the toes bend: it rocks over the heel, stands flat, then rolls over the ball of the
/// foot while the toes stay down, and leaves from the tip.
pub fn rock(met: &Metrics, pitch: f32) -> (Vec2, f32) {
    let s = &met.shoe;
    let turn = |v: Vec2, a: f32| {
        // heel up: what's behind the pivot rises and comes forwards
        let (sn, cs) = a.to_radians().sin_cos();
        Vec2::new(v.x * cs + v.y * sn, -v.x * sn + v.y * cs)
    };
    let ankle = Vec2::new(0.0, s.ankle);
    if pitch < 0.0 {
        let heel = Vec2::new(s.heel, 0.0);
        return (heel + turn(ankle - heel, pitch), 0.0);
    }
    let tip_up = (pitch - 36.0).max(0.0) * 0.85;
    let tip = Vec2::new(s.tip, 0.0);
    let ball = tip + turn(s.ball - tip, tip_up);
    (ball + turn(ankle - s.ball, pitch), pitch - tip_up)
}

/// The lowest point of a foot in the air, relative to its ankle.
fn lowest(met: &Metrics, pitch: f32, toes: f32) -> f32 {
    let s = &met.shoe;
    let drop = |v: Vec2, a: f32| {
        let (sn, cs) = a.to_radians().sin_cos();
        -v.x * sn + v.y * cs
    };
    let ankle = Vec2::new(0.0, s.ankle);
    let heel = drop(Vec2::new(s.heel, 0.0) - ankle, pitch);
    let ball = drop(Vec2::new(s.ball.x, 0.0) - ankle, pitch);
    let tip = drop(s.ball - ankle, pitch) + drop(Vec2::new(s.tip, 0.0) - s.ball, pitch - toes);
    heel.min(ball).min(tip)
}

fn about_y(deg: f32) -> Quat {
    Quat::from_rotation_y(deg.to_radians())
}

fn turned(to: f32, from: f32) -> f32 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum How {
    /// a proper stride: the leg swings through
    Stride,
    /// a small step to gather her feet or turn on the spot
    Shuffle,
}

#[derive(Clone, Copy, Debug)]
struct Swing {
    how: How,
    t: f32,
    dur: f32,
    /// the ankle as it left the ground (world), how it was moving, and where it was from its hip joint
    from: Vec3,
    from_v: Vec3,
    from_hip: Vec3,
    from_yaw: f32,
    from_pitch: f32,
    from_toes: f32,
    /// where it's heading (x, z) and which way it will point, once that's been decided
    aim: Option<(Vec2, f32)>,
}

#[derive(Clone, Copy, Debug)]
struct Foot {
    /// the spot on the floor under the ankle when it stands flat (world x, z), and which way it points
    at: Vec2,
    yaw: f32,
    pitch: f32,
    toes: f32,
    /// how far the toes were up when it landed
    strike: f32,
    /// time since it landed
    down: f32,
    swing: Option<Swing>,
    /// where the ankle was in the last frame (world), and how it was moving
    ankle: Vec3,
    v: Vec3,
}

/// What her feet should be doing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Going {
    /// walking along (+1 right, -1 left)
    Along(f32),
    /// stopping, standing, turning to face this way (degrees)
    Stand(f32),
}

#[derive(Clone, Debug)]
pub struct Gait {
    /// where she is in the cycle: 0 = left heel lands, 0.5 = right
    u: f32,
    feet: [Foot; 2],
    /// how much of a full stride she's taking, 0..1 (eased), and how fast that's changing
    k: (f32, f32),
    /// how fast she's going (m/s, along x)
    v: f32,
    acc: f32,
    /// how far the hips have to come down for both feet to reach the ground (eased)
    sink: f32,
    /// weight over the foot she's standing on while the other one shuffles (-1..1)
    lean: (f32, f32),
    /// she's off at a run
    pub hurry: bool,
}

/// Where the hip joints and hips are, from a pose standing at `root` facing `yaw`.
fn hip_joint(pose: &Pose, met: &Metrics, root: Vec3, yaw: f32, i: usize) -> Vec3 {
    root + about_y(yaw) * anim::fk(pose, met).pos[[anim::L_ULEG, anim::R_ULEG][i]]
}

/// How much sooner than fully stretched her leg starts to bend, in the air (m).
const GIVE: f32 = 0.010;

/// Thigh and shin so the ankle is exactly at `target` (relative to where she stands), the knee pointing
/// along `pole`. The hinge always lies square to `pole`, so the leg doesn't twist when it's nearly straight.
pub fn bend_leg(p: &mut Pose, met: &Metrics, thigh: usize, target: Vec3, pole: Vec3) {
    let r = &met.rest;
    let (t0, s0) = (r[thigh + 1] - r[thigh], r[thigh + 2] - r[thigh + 1]);
    let (a, b) = (t0.length(), s0.length());
    let f = anim::fk(p, met);
    let d = target - f.pos[thigh];
    let len = d.length().clamp(0.2, (a + b) * 0.99995);
    let dir = d.normalize_or(Vec3::NEG_Y);
    let front = (pole - dir * pole.dot(dir)).normalize_or(Vec3::Z);
    let cos = ((a * a + len * len - b * b) / (2.0 * a * len)).clamp(-1.0, 1.0);
    let up = dir * cos + front * (1.0 - cos * cos).sqrt();
    let shin = dir * len - up * a;
    let hinge = front.cross(dir).normalize();
    // the same three directions in the pose she was built in
    let hinge0 = (Vec3::X - t0 * (Vec3::X.dot(t0) / (a * a))).normalize();
    let frame = |v: Vec3, h: Vec3| glam::Mat3::from_cols(v, h, v.cross(h));
    let q = Quat::from_mat3(&(frame(up.normalize(), hinge) * frame(t0 / a, hinge0).transpose())).normalize();
    anim::set_world(p, met, thigh, q);
    let about = |from: Vec3, to: Vec3, h: Vec3| from.cross(to).dot(h).atan2(from.dot(to) - from.dot(h) * to.dot(h));
    // (her shins lean back a little to begin with)
    p.rot[thigh + 1] = Quat::from_axis_angle(hinge0, about(up, shin, hinge) - about(t0, s0, hinge0));
}

/// Weight on one leg, the other knee giving a little: `st` -1 (her right) .. 1 (her left). Her hips move
/// over and tip, her back curves the other way, and her head stays where it was. `room`: her arms hang free
/// (0 while they hold each other).
pub fn settle_hips(p: &mut Pose, met: &Metrics, st: f32, room: f32) {
    let size = leg(met) / 0.845;
    p.hips += Vec3::new(0.021 * st, -0.0045 * st.abs(), 0.0) * size;
    p.rot[0] = rz(2.3 * st) * p.rot[0];
    p.mul("spine", rz(-2.7 * st));
    p.mul("chest", rz(-1.7 * st));
    p.mul("neck", rz(1.2 * st));
    p.mul("head", rz(0.9 * st));
    // the arm on that side makes room for her hip
    p.mul("leftUpperArm", rz(3.0 * st.max(0.0) * room));
    p.mul("rightUpperArm", rz(-3.0 * (-st).max(0.0) * room));
}

/// Something done standing up (`change`: moving her hips, bending over...) with her feet staying flat on
/// the spot they stood on, heels up by `heels` degrees.
pub fn on_her_feet(p: &mut Pose, met: &Metrics, heels: f32, change: impl FnOnce(&mut Pose)) {
    let before = anim::fk(p, met);
    let at: Vec<(Vec3, Quat)> = [anim::L_ULEG, anim::R_ULEG].iter().map(|&u| (before.pos[u + 2], before.rot[u + 2])).collect();
    change(p);
    let (rel, toes) = rock(met, heels);
    for (i, thigh) in [anim::L_ULEG, anim::R_ULEG].into_iter().enumerate() {
        let (ankle, q) = at[i];
        let front = q * Vec3::Z;
        let front = Vec3::new(front.x, 0.0, front.z).normalize_or(Vec3::Z);
        let ankle = ankle + front * rel.x + Vec3::Y * (rel.y - met.shoe.ankle);
        bend_leg(p, met, thigh, ankle, front);
        anim::set_world(p, met, thigh + 2, q * rx(heels));
        if heels != 0.0 {
            p.toes[i] = toes;
        }
    }
}

/// How high her ankles rise when she goes up on her toes by that much (metres).
pub fn tiptoe(met: &Metrics, heels: f32) -> Vec3 {
    let (rel, _) = rock(met, heels);
    Vec3::new(0.0, rel.y - met.shoe.ankle, rel.x)
}

/// How far a shoe with its ankle at `q` (x, z), pointing along `yaw`, has to move out to its own side of
/// her to pass the other one, and which way that is. `facing`: which way she faces;
/// `apart`: how far apart their middles have to be.
fn pass(met: &Metrics, other: &Foot, q: Vec2, yaw: f32, facing: f32, i: usize, apart: f32) -> (f32, Vec2) {
    let along = |yaw: f32, d: f32| {
        let v = about_y(yaw) * Vec3::Z * d;
        Vec2::new(v.x, v.z)
    };
    let there = Vec2::new(other.ankle.x, other.ankle.z);
    let (a, b) = (there + along(other.yaw, met.shoe.heel), there + along(other.yaw, met.shoe.tip * 0.88));
    let v = about_y(facing) * Vec3::X * side(i);
    let out = Vec2::new(v.x, v.z);
    let mut push = 0.0f32;
    for d in [met.shoe.heel, 0.0, met.shoe.tip * 0.45, met.shoe.tip * 0.88] {
        let q = q + along(yaw, d);
        // the part of the other shoe it comes closest to on its way out
        for k in 0..=6 {
            let gap = q - a.lerp(b, k as f32 / 6.0);
            let across = gap.dot(out);
            let beside = (gap - out * across).length();
            // (it starts moving out well before it gets there)
            let near = 1.0 - smooth((beside - apart * 0.5) / 0.15);
            push = push.max((apart - across) * near);
        }
    }
    (push.clamp(0.0, 0.24), out)
}

/// her left is +1
fn side(i: usize) -> f32 {
    [1.0, -1.0][i]
}

impl Gait {
    /// Standing still at `root`, facing `yaw`.
    pub fn standing(met: &Metrics, root: Vec3, yaw: f32) -> Self {
        let foot = |i: usize| {
            let at = Self::neutral(met, root, yaw, i);
            let ankle = Vec3::new(at.x, root.y + met.shoe.ankle, at.y);
            Foot { at, yaw, pitch: 0.0, toes: 0.0, strike: 0.0, down: 1.0, swing: None, ankle, v: Vec3::ZERO }
        };
        Gait { u: 0.5, feet: [foot(0), foot(1)], k: (0.0, 0.0), v: 0.0, acc: 0.0, sink: 0.0, lean: (0.0, 0.0), hurry: false }
    }

    /// Where a foot stands when she's just standing.
    fn neutral(met: &Metrics, root: Vec3, yaw: f32, i: usize) -> Vec2 {
        let f = anim::standing_foot(met, i);
        let p = root + about_y(yaw) * Vec3::new(f.x, 0.0, f.z);
        Vec2::new(p.x, p.z)
    }

    /// The surface she's on moved, and she went with it.
    pub fn carry(&mut self, dx: f32) {
        for f in &mut self.feet {
            f.at.x += dx;
            f.ankle.x += dx;
            if let Some(s) = &mut f.swing {
                s.from.x += dx;
            }
        }
    }

    /// Both feet down and where they belong, nothing left to do.
    pub fn settled(&self, met: &Metrics, root: Vec3, yaw: f32) -> bool {
        self.k.0 < 0.01
            && self.v.abs() < 0.01
            && (0..2).all(|i| {
                let f = &self.feet[i];
                f.swing.is_none() && f.pitch.abs() < 0.5 && f.down > 0.12 && turned(f.yaw, yaw).abs() < 1.0 && f.at.distance(Self::neutral(met, root, yaw, i)) < 0.004
            })
            && self.lean.0.abs() < 0.03
            && self.sink < 0.002
    }

    /// Which feet are standing still (not stepping, nor pivoting as she turns).
    #[cfg(test)]
    pub fn planted(&self) -> [bool; 2] {
        [0, 1].map(|i| self.feet[i].swing.is_none() && self.feet[i].down > 0.0)
    }

    /// Her feet are side by side again (seen the way she faces).
    pub fn gathered(&self, yaw: f32) -> bool {
        let d = self.feet[0].ankle - self.feet[1].ankle;
        (about_y(-yaw) * d).z.abs() < 0.085 && self.feet.iter().all(|f| f.swing.is_none())
    }

    /// Setting off: the foot on the side she's going to steps out first.
    pub fn set_off(&mut self, dir: f32) {
        if self.v.abs() < 0.05 && self.feet.iter().all(|f| f.swing.is_none()) {
            // just before that foot leaves the ground
            self.u = if dir > 0.0 { STANCE - 0.12 } else { STANCE - 0.12 + 0.5 };
        }
    }

    /// One frame on. `v`: how fast she's moving along x (m/s); `yaw`: which way her body faces now,
    /// `yaw_soon`: which way it will in a third of a second; `ahead`: how far she'll have moved in a
    /// given time and how fast she'll be going then.
    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, dt: f32, met: &Metrics, going: Going, root: Vec3, v: f32, yaw: f32, yaw_soon: f32, ahead: &dyn Fn(f32) -> (f32, f32)) {
        let full = pace(met);
        let a = (v - self.v) / dt.max(1e-3);
        self.acc += (a.clamp(-4.0, 4.0) - self.acc) * (dt * 10.0).min(1.0);
        self.v = v;
        self.k = anim::spring(self.k, (v.abs() / full).min(1.15), 11.0, dt);
        let k = self.k.0.clamp(0.0, 1.1);
        // slower steps are shorter and also a little longer in time
        let on = timing(met, v);
        let rate = on.rate;
        if let Going::Along(_) = going {
            self.u += dt * rate;
        } else if self.k.0 > 0.02 {
            self.u += dt * rate * 0.8 * smooth(self.k.0 / 0.4);
        }
        let mut pose = self.body(0.0, (0.0, 0.0), met);
        pose.hips.y -= self.give();
        for i in 0..2 {
            let hip = hip_joint(&pose, met, root, yaw, i);
            let off = 0.5 * i as f32;
            let phase = (self.u - off).rem_euclid(1.0);
            // --- leaving the ground ---
            let mut f = self.feet[i];
            f.down += dt;
            let other_up = self.feet[1 - i].swing.is_some();
            if f.swing.is_none() {
                let lift = match going {
                    // (running, both feet can be off the ground)
                    Going::Along(_) => (phase >= on.stance && phase < 0.97 && (!other_up || on.run > 0.3)).then_some((How::Stride, (1.0 - phase) / rate)),
                    Going::Stand(face) => {
                        // the foot that's furthest from where it belongs goes first
                        let off_by = |f: &Foot, i: usize| f.at.distance(Self::neutral(met, root, face, i)) + turned(f.yaw, face).abs() * 0.004;
                        let (mine, theirs) = (off_by(&f, i), off_by(&self.feet[1 - i], 1 - i));
                        let turn = turned(f.yaw, yaw_soon).abs();
                        // turning, the foot on the side she's turning to opens the way, then the other follows
                        let round = turned(face, yaw);
                        let first = if round.abs() > 14.0 {
                            let opens = (round > 0.0) == (i == 0);
                            if opens { theirs < 0.012 || mine > 0.09 } else { theirs < 0.09 }
                        } else {
                            mine >= theirs || self.feet[1 - i].down < 0.3
                        };
                        // (bringing her feet together, near enough is good enough)
                        let due = mine > if round.abs() < 14.0 && turned(face, 0.0).abs() > 45.0 { 0.055 } else { 0.012 } && first && !other_up && f.down > 0.10 && (mine > 0.03 || turn < 20.0);
                        due.then_some((How::Shuffle, 0.36 + 0.10 * (mine / 0.3).min(1.0)))
                    }
                };
                if let Some((how, dur)) = lift {
                    f.swing = Some(Swing { how, t: 0.0, dur, from: f.ankle, from_v: f.v, from_hip: f.ankle - (hip - Vec3::new(v * dt, 0.0, 0.0)), from_yaw: f.yaw, from_pitch: f.pitch, from_toes: f.toes, aim: None });
                }
            }
            if let (Some(s), Going::Stand(_)) = (&mut f.swing, going) {
                if s.how == How::Stride {
                    // stopped with a foot in the air: it carries on from there to where it will stand
                    *s = Swing { how: How::Shuffle, t: 0.0, dur: (s.dur - s.t).max(0.26), from: f.ankle, from_v: f.v, from_hip: Vec3::ZERO, from_yaw: f.yaw, from_pitch: f.pitch, from_toes: f.toes, aim: None };
                }
            }
            if let Some(s) = &mut f.swing {
                // --- in the air ---
                s.t += dt;
                let left = (s.dur - s.t).max(0.0);
                let w = (s.t / s.dur).min(1.0);
                // where it will land
                let (dx, vl) = ahead(left);
                let (at, land_yaw, strike) = match going {
                    Going::Along(dir) => {
                        let then = timing(met, vl);
                        let kl = (vl.abs() / full).min(1.0);
                        let x = root.x + dx + dir * then.lead;
                        // (walking to the right her left side is the far one)
                        let line = half_width(met) + (0.075 - half_width(met)) * (1.0 - kl);
                        (Vec2::new(x, -dir * side(i) * line), 90.0 * dir + side(i) * TOE_OUT, 17.0 * smooth(kl * 1.2) * (1.0 - 0.45 * then.run))
                    }
                    Going::Stand(face) => {
                        // as far round as she can turn it for now
                        let y = yaw_soon + turned(face, yaw_soon).clamp(-42.0, 42.0);
                        let r = Vec3::new(root.x + dx, root.y, root.z);
                        (Self::neutral(met, r, y, i), y, 0.0)
                    }
                };
                // (not on top of the other foot)
                let other = self.feet[1 - i];
                let at = if matches!(going, Going::Stand(_)) {
                    let (push, out) = pass(met, &other, at, land_yaw, land_yaw, i, met.shoe.half * 2.0 + 0.012);
                    // (and not further out than she can comfortably put it)
                    let from = Vec2::new(root.x + dx, root.z);
                    from + (at + out * push - from).clamp_length_max(0.185)
                } else {
                    at
                };
                // (if she changes her mind the foot swings round to the new spot, it doesn't jump there)
                let (at, land_yaw) = match (s.aim, going) {
                    (Some((a, ay)), Going::Stand(_)) => {
                        let e = (dt * 9.0).min(1.0);
                        (a.lerp(at, e), ay + turned(land_yaw, ay) * e)
                    }
                    _ => (at, land_yaw),
                };
                s.aim = Some((at, land_yaw));
                let (rel, _) = rock(met, -strike);
                let ground = about_y(land_yaw) * Vec3::new(0.0, 0.0, rel.x);
                // no further ahead than her leg reaches without her hips dropping
                let mut at = at;
                if let Going::Along(dir) = going {
                    let high = hip.y - (root.y + rel.y);
                    let flat = ((leg(met) * 0.9975).powi(2) - high * high).max(0.0).sqrt();
                    let over = (at.x + ground.x - (hip.x + dx)) * dir - flat;
                    at.x -= dir * over.max(0.0);
                }
                let to = Vec3::new(at.x + ground.x, root.y + rel.y, at.y + ground.z);
                let y = s.from_yaw + turned(land_yaw, s.from_yaw) * smoother(w * 1.08);
                let (ankle, pitch, toes) = if s.how == How::Stride && matches!(going, Going::Along(_)) {
                    let kk = (k * 1.15).min(1.0);
                    let hang = |w: f32| {
                        let (th, kn) = free_leg(w);
                        let (th, kn) = (th * kk, kn * (0.42 + 0.58 * kk));
                        let (tr, kr) = free_leg_running(w);
                        let (th, kn) = (th + (tr - th) * on.run, kn + (kr - kn) * on.run);
                        let r = &met.rest;
                        let (a, b) = (r[anim::L_ULEG].distance(r[anim::L_ULEG + 1]), r[anim::L_ULEG + 1].distance(r[anim::L_ULEG + 2]));
                        let (t, c) = (th.to_radians(), (th - kn).to_radians());
                        Vec3::new(0.0, -a * t.cos() - b * c.cos(), a * t.sin() + b * c.sin())
                    };
                    let e0 = s.from_hip - about_y(s.from_yaw) * hang(0.0);
                    let hip_then = hip + Vec3::new(dx, 0.0, 0.0);
                    let e1 = to - (hip_then + about_y(land_yaw) * hang(1.0));
                    let m = smoother(w);
                    // it leaves the ground moving as it was, and meets it again moving as the ground will have it
                    let hips = Vec3::new(self.v, 0.0, 0.0);
                    let v0 = hips + about_y(s.from_yaw) * (hang(0.02) - hang(0.0)) / (0.02 * s.dur);
                    let v1 = hips + about_y(land_yaw) * (hang(1.0) - hang(0.98)) / (0.02 * s.dur);
                    let touch = Vec3::new(0.25 * vl, -0.06, 0.0);
                    let p = hip + about_y(y) * hang(w) + e0 * (1.0 - m) + e1 * m + (s.from_v - v0) * (s.dur * w * (1.0 - w).powi(5)) - (touch - v1) * (s.dur * w.powi(3) * (1.0 - w));
                    let pitch = curve(w, &[(0.0, s.from_pitch), (0.09, s.from_pitch * 1.02), (0.30, s.from_pitch * 0.60), (0.54, 5.0 * kk), (0.72, -11.0 * kk), (0.88, -strike * 1.05), (1.0, -strike)]);
                    // (running, the foot just follows the shin)
                    let (tr, kr) = free_leg_running(w);
                    let hung = kr - tr + (s.from_pitch - (kr - tr)) * (1.0 - smooth(w / 0.18));
                    let hung = hung + (-strike - hung) * smooth((w - 0.72) / 0.28);
                    let pitch = pitch + (hung - pitch) * on.run;
                    (p, pitch, s.from_toes * (1.0 - smooth(w / 0.22)))
                } else {
                    // carried over in an arc, carrying on from however it was moving
                    let m = smooth(w);
                    let carry = s.from_v * (s.dur * w * (1.0 - w) * (1.0 - w));
                    let far = s.from.distance(to);
                    let lift = (0.030 + 0.10 * far.min(0.4)) * (PI * ((w - 0.05) / 0.95).max(0.0)).sin().powi(2);
                    let p = s.from + (to - s.from) * m + Vec3::new(carry.x, carry.y.max(0.0), carry.z) + Vec3::Y * lift;
                    let pitch = s.from_pitch * (1.0 - smooth(w / 0.6)) + 14.0 * (PI * w.powf(0.8)).sin().max(0.0).powi(2) * (far / 0.25).min(1.0) - strike * smooth((w - 0.6) / 0.4);
                    (p, pitch, s.from_toes * (1.0 - smooth(w / 0.3)))
                };
                // and goes round the other foot, not through it
                let ankle = {
                    let (push, out) = {
                        // (in a steady walk they brush past each other)
                        let brisk = if matches!(going, Going::Along(_)) { smooth(vl.abs() / full / 0.85) * (1.0 + 0.6 * on.run) } else { 0.0 };
                        let apart = (met.shoe.half * 2.0 + 0.014) + (half_width(met) * 2.0 + 0.006 - met.shoe.half * 2.0 - 0.014) * brisk;
                        pass(met, &other, Vec2::new(ankle.x, ankle.z), y, yaw, i, apart)
                    };
                    ankle + Vec3::new(out.x, 0.0, out.y) * push * smooth(w / 0.16)
                };
                // the shoe always clears the floor
                let clear = root.y + 0.012 * (PI * w).sin() - lowest(met, pitch, toes);
                // (eased, or the foot would skim along at one height)
                let ankle = Vec3::new(ankle.x, soft_max(ankle.y, clear, 0.001 + 0.018 * (PI * w).sin().max(0.0)), ankle.z);
                f.v = (ankle - f.ankle) / dt.max(1e-3);
                f.ankle = ankle;
                (f.pitch, f.toes, f.yaw) = (pitch, toes, y);
                if s.t >= s.dur {
                    // --- landing ---
                    f.swing = None;
                    // (where it is, if it had to go round the other foot: not where it was going)
                    f.at = Vec2::new(ankle.x - ground.x, ankle.z - ground.z);
                    f.yaw = land_yaw;
                    f.strike = strike;
                    f.down = 0.0;
                }
            }
            if f.swing.is_none() {
                // --- on the ground ---
                match going {
                    Going::Along(_) => {
                        // (timed by the cycle, but a foot that only just landed has only just landed)
                        let u = if phase > on.stance + 0.03 { 0.0 } else { phase };
                        f.pitch = planted_pitch(f.down, u, f.strike, k.min(1.0), &on);
                    }
                    Going::Stand(_) if f.strike > 0.0 && f.down < 0.12 => f.pitch = planted_pitch(f.down, 0.0, f.strike, 0.0, &on),
                    Going::Stand(_) => f.pitch -= f.pitch * (dt * 11.0).min(1.0),
                }
                // she can't turn her hip further than so much: beyond that the foot pivots on its ball
                let over = {
                    let d = turned(f.yaw, yaw + side(i) * TOE_OUT * 0.5);
                    d - d.clamp(-42.0, 42.0)
                };
                if over != 0.0 {
                    let ball = Vec3::new(0.0, 0.0, met.shoe.ball.x);
                    let d = about_y(f.yaw) * ball - about_y(f.yaw - over) * ball;
                    f.at += Vec2::new(d.x, d.z);
                    f.yaw -= over;
                }
                // a leg that's being left behind lets its heel come up rather than pulling her down
                let reach = leg(met) * 0.9985;
                let far = |pitch: f32| {
                    let (rel, _) = rock(met, pitch);
                    let g = about_y(f.yaw) * Vec3::new(0.0, 0.0, rel.x);
                    hip.distance(Vec3::new(f.at.x + g.x, root.y + rel.y, f.at.y + g.z))
                };
                let behind = (about_y(-f.yaw) * (hip - Vec3::new(f.at.x, hip.y, f.at.y))).z > 0.0;
                if behind && far(f.pitch) > reach {
                    let (mut lo, mut hi) = (f.pitch, 60.0f32.max(f.pitch));
                    for _ in 0..12 {
                        let mid = (lo + hi) * 0.5;
                        if far(mid) > reach { lo = mid } else { hi = mid }
                    }
                    f.pitch = hi;
                }
                // nor can her shin lean over a flat foot further than her ankle bends: the heel comes up
                // (a little further just as it lands, or the heel would pop up)
                let most = 23.5 + 5.0 * (1.0 - smooth(f.down / 0.18));
                for _ in 0..3 {
                    let (rel, _) = rock(met, f.pitch);
                    let to_hip = about_y(-f.yaw) * (hip - Vec3::new(f.at.x, root.y, f.at.y)) - Vec3::new(0.0, rel.y, rel.x);
                    let r = &met.rest;
                    let (a, b) = (r[anim::L_ULEG].distance(r[anim::L_ULEG + 1]), r[anim::L_ULEG + 1].distance(r[anim::L_ULEG + 2]));
                    let d = to_hip.length().clamp(0.2, a + b);
                    let knee = ((b * b + d * d - a * a) / (2.0 * b * d)).clamp(-1.0, 1.0).acos();
                    let shin = (to_hip.z.atan2(to_hip.y) + knee).to_degrees();
                    f.pitch = f.pitch.max(shin - most);
                }
                let (rel, toes) = rock(met, f.pitch);
                let g = about_y(f.yaw) * Vec3::new(0.0, 0.0, rel.x);
                let ankle = Vec3::new(f.at.x + g.x, root.y + rel.y, f.at.y + g.z);
                f.v = (ankle - f.ankle) / dt.max(1e-3);
                f.ankle = ankle;
                f.toes = toes;
            }
            self.feet[i] = f;
        }
        // shuffling, her weight goes over the foot that stays
        let up = |i: usize| self.feet[i].swing.is_some_and(|s| s.how == How::Shuffle) as i32 as f32;
        let to = up(1) - up(0);
        self.lean = anim::spring(self.lean, to, 11.0, dt);
    }

    /// Everything above the legs, for where she is in the cycle: the hips riding up and down and
    /// turning with the stride, the chest turning against them, the arms swinging against the legs.
    pub fn body(&self, t: f32, look: (f32, f32), met: &Metrics) -> Pose {
        let k = self.k.0.clamp(0.0, 1.1);
        let u = self.u;
        let c = |shift: f32| (TAU * (u - shift)).cos();
        let c2 = |shift: f32| (2.0 * TAU * (u - shift)).cos();
        let mut p = anim::idle(t, (0.0, 0.0));
        let still = 1.0 - k.min(1.0);
        // up over the standing leg, down as the weight changes feet; a touch quicker in between
        let size = leg(met) / 0.845;
        let ride = -0.0240 + 0.0155 * c2(0.285);
        p.hips = Vec3::new(0.013 * c(0.31) * k + 0.022 * self.lean.0, anim::STAND_DROP * still + ride * k * size, 0.006 * c2(0.02) * k + 0.0);
        // hips: the side of the landing leg forwards; the side of the free leg drops
        let turn = -6.5 * c(0.0) * k;
        let drop = 4.6 * c(0.13) * k + 1.2 * self.lean.0;
        let tilt = 3.0 * k + 0.8 * c2(0.05) * k;
        p.set("hips", ry(turn) * rz(drop) * rx(tilt));
        // chest: turned the other way, level, leaning a little into the walk (and into speeding up)
        let chest = 4.5 * c(0.03) * k;
        let bend = (1.2 + 1.0 * c2(0.10)) * k + 1.6 * self.acc.clamp(-2.0, 2.0) * self.v.signum() * (k * 3.0).min(1.0);
        let level = -drop + 0.8 * c(0.20) * k;
        let b = (t * TAU / 3.6).sin() * still;
        let twist = chest - turn;
        p.set("spine", ry(twist * 0.40) * rz(level * 0.55) * rx(bend * 0.6 - tilt * 0.7 + b * 0.8));
        p.set("chest", ry(twist * 0.35) * rz(level * 0.30) * rx(bend * 0.4 - tilt * 0.2 + b * 1.2));
        p.set("upperChest", ry(twist * 0.25) * rz(level * 0.15));
        // head: steady, looking where it looks, whatever the chest does
        anim::look_at(&mut p, look.0 - chest, look.1 + 3.0 * still + (1.5 - bend * 0.7 + 0.5 * c2(0.16)) * k);
        // arms: each goes forwards with the opposite leg, further back than forwards, the elbow
        // following a moment later
        for (i, (ua, la, hand, sh)) in [("leftUpperArm", "leftLowerArm", "leftHand", "leftShoulder"), ("rightUpperArm", "rightLowerArm", "rightHand", "rightShoulder")].into_iter().enumerate() {
            let s = side(i);
            let off = 0.5 * i as f32;
            let swing = -c(off + 0.02);
            let late = -c(off + 0.09);
            let later = -c(off + 0.15);
            let breath = (t * TAU / 3.6).sin() * still;
            let out = 78.0 - (2.0 + breath + 4.5 * k);
            p.set(ua, rx(-(4.0 * still + (-3.5 + 17.0 * swing) * k)) * rz(-s * out) * rx(8.0 * k));
            p.set(la, ry(-s * (12.0 + (7.0 + 9.0 * late + 2.5 * late * late) * k)));
            p.set(hand, rz(s * (3.0 * later) * k) * ry(-s * (3.0 + 5.0 * later) * k));
            p.set(sh, ry(-s * 2.5 * swing * k));
        }
        p.curl = [0.34 + 0.05 * k * c(0.60), 0.34 + 0.05 * k * c(0.10)];
        let run = timing(met, self.v).run;
        if self.hurry {
            // off at a run: her elbows come up straight away
            let r = self.running(look, met);
            p = p.blend(&r, run);
            p.rot[6..=13].copy_from_slice(&r.rot[6..=13]);
            p.curl = r.curl;
        } else if run > 0.0 {
            p = p.blend(&self.running(look, met), run);
        }
        p
    }

    /// The same for running: leaning into it, sinking onto the landing leg and springing off it, elbows
    /// bent and pumping.
    fn running(&self, look: (f32, f32), met: &Metrics) -> Pose {
        let u = self.u;
        let c = |shift: f32| (TAU * (u - shift)).cos();
        let c2 = |shift: f32| (2.0 * TAU * (u - shift)).cos();
        let mut p = Pose::identity();
        let size = leg(met) / 0.845;
        p.hips = Vec3::new(0.010 * c(0.18), (-0.0435 + 0.0345 * c2(0.435)) * size, 0.0);
        let (turn, drop) = (-7.5 * c(0.03), 4.5 * c(0.16));
        p.set("hips", ry(turn) * rz(drop) * rx(7.0));
        let chest = 8.0 * c(0.05);
        let twist = chest - turn;
        let bend = 2.5 + 1.5 * c2(0.16);
        p.set("spine", ry(twist * 0.40) * rz(-drop * 0.6) * rx(bend * 0.6));
        p.set("chest", ry(twist * 0.35) * rz(-drop * 0.4) * rx(bend * 0.4));
        p.set("upperChest", ry(twist * 0.25));
        anim::look_at(&mut p, look.0 - chest, look.1 - 6.0 - bend * 0.5 + 0.8 * c2(0.24));
        for (i, (ua, la, hand, sh)) in [("leftUpperArm", "leftLowerArm", "leftHand", "leftShoulder"), ("rightUpperArm", "rightLowerArm", "rightHand", "rightShoulder")].into_iter().enumerate() {
            let s = side(i);
            let off = 0.5 * i as f32;
            let (swing, late) = (-c(off + 0.01), -c(off + 0.07));
            p.set(ua, rx(-(-14.0 + 30.0 * swing * self.k.0.clamp(0.0, 1.0))) * rz(-s * (62.0 + 4.0 * swing)) * rx(9.0 + 13.0 * swing));
            p.set(la, ry(-s * (88.0 + 14.0 * late)));
            p.set(hand, ry(-s * 6.0 * late));
            p.set(sh, ry(-s * 5.0 * swing));
        }
        p.curl = [0.62, 0.62];
        p.e("fun", 0.4);
        p
    }

    /// How far her knees give as she shuffles.
    fn give(&self) -> f32 {
        0.011 * self.lean.0.abs()
    }

    /// `base` (standing, waving, being petted...) taking on the walk as far as she's walking.
    pub fn wear(&self, base: Pose, t: f32, look: (f32, f32), met: &Metrics) -> Pose {
        let k = smooth(self.k.0 / 0.55);
        let mut p = base.blend(&self.body(t, look, met), k);
        if self.k.0 < 1.05 {
            p.expr = base.expr;
        }
        p.hips.x += 0.022 * self.lean.0 * (1.0 - k);
        // (her knees give before a foot comes up)
        p.hips.y -= self.give();
        p.mul("hips", rz(1.2 * self.lean.0 * (1.0 - k)));
        p.mul("spine", rz(-1.2 * self.lean.0 * (1.0 - k)));
        p
    }

    /// Put her legs on her feet: `pose` is everything else, standing at `root` facing `yaw`.
    pub fn legs(&mut self, pose: &mut Pose, met: &Metrics, root: Vec3, yaw: f32, dt: f32) {
        let r = &met.rest;
        let reach = (r[anim::L_ULEG].distance(r[anim::L_ULEG + 1]) + r[anim::L_ULEG + 1].distance(r[anim::L_ULEG + 2])) * 0.999;
        // come down as far as it takes for both legs to reach
        let f = anim::fk(pose, met);
        let mut need = 0.0f32;
        for i in 0..2 {
            let hip = root + about_y(yaw) * f.pos[[anim::L_ULEG, anim::R_ULEG][i]];
            let d = hip - self.feet[i].ankle;
            let flat = Vec2::new(d.x, d.z).length();
            let high = (reach * reach - flat * flat).max(0.05).sqrt();
            // (a foot about to land counts more and more, so she doesn't drop onto it)
            let counts = self.feet[i].swing.map_or(1.0, |s| if s.how == How::Shuffle { smooth((s.t / s.dur - 0.15) / 0.75) } else { 0.0 });
            need = need.max((d.y - high) * counts);
        }
        self.sink = if need > self.sink { need } else { self.sink + (need - self.sink) * (dt * 9.0).min(1.0) };
        pose.hips.y -= self.sink;
        for i in 0..2 {
            let foot = self.feet[i];
            let (ul, fb) = ([anim::L_ULEG, anim::R_ULEG][i], [anim::L_ULEG + 2, anim::R_ULEG + 2][i]);
            let back = about_y(-yaw);
            let target = back * (foot.ankle - root);
            // (a leg just off the ground doesn't stay stretched out and then snap at the knee: it gives sooner)
            let target = match foot.swing {
                Some(s) => {
                    let hip = anim::fk(pose, met).pos[ul];
                    let k = GIVE * smooth(s.t / 0.04) * smooth((s.dur - s.t) / 0.08);
                    let (d, full) = ((target - hip).length(), reach);
                    let short = if k > 1e-5 && d > 0.8 * full { -soft_max(-d, 0.5 * k - full, k) } else { d };
                    hip + (target - hip) * (short / d.max(1e-4))
                }
                None => target,
            };
            let face = turned(foot.yaw, yaw);
            // the knee points between where the foot and the hips point
            let pole = about_y(face * 0.65) * Vec3::Z;
            bend_leg(pose, met, ul, target, pole);
            anim::set_world(pose, met, fb, about_y(face) * rx(foot.pitch));
            pose.toes[i] = foot.toes;
        }
    }
}

fn rx(d: f32) -> Quat {
    Quat::from_rotation_x(d.to_radians())
}
fn ry(d: f32) -> Quat {
    Quat::from_rotation_y(d.to_radians())
}
fn rz(d: f32) -> Quat {
    Quat::from_rotation_z(d.to_radians())
}

/// A steady walk (or run) at the point `u` of the cycle (0 = left heel lands), facing straight ahead.
pub fn steady(u: f32, t: f32, look: (f32, f32), met: &Metrics, running: bool) -> Pose {
    let v = if running { dash(met) } else { pace(met) };
    let dt = 1.0 / 120.0;
    let mut g = Gait::standing(met, Vec3::ZERO, 90.0);
    g.hurry = running;
    g.k = (1.0, 0.0);
    g.v = v;
    // walk up to it: three whole cycles
    let start = u - 3.0;
    let n = (3.0 / timing(met, v).rate / dt).round() as i32;
    g.u = start;
    let mut root = Vec3::ZERO;
    for _ in 0..n {
        root.x += v * dt;
        g.step(dt, met, Going::Along(1.0), root, v, 90.0, 90.0, &|t| (v * t, v));
    }
    let mut p = g.body(t, look, met);
    g.legs(&mut p, met, root, 90.0, dt);
    p
}

#[cfg(test)]
mod tests {
    #[test]
    fn shoe() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(m) = crate::model::load(&path) else { return };
        let met = crate::anim::metrics(&m, &crate::rig::Rig::new(&m));
        eprintln!("shoe {:?}, leg {:.3}, pace {:.2} m/s", met.shoe, super::leg(&met), super::pace(&met));
        assert!(met.shoe.tip > 0.1 && met.shoe.heel < -0.02 && met.shoe.half < 0.08);
    }
}

/// Where a foot stands when nothing else is asked of it (0 left, 1 right), from the point between them.
pub fn standing_foot_at(met: &Metrics, i: usize) -> Vec3 {
    anim::standing_foot(met, i)
}
