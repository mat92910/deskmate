//! A tail: a chain of bones from her hips that keeps its shape like a living thing, but has weight. It
//! trails behind her, wags, lies along whatever she's sitting on and stays clear of her legs.
//! (Any avatar whose hips carry a chain called `Tail_1`, `Tail_2`.. has one.)

use crate::model::Model;
use glam::{Mat4, Quat, Vec3};

struct Bead {
    node: usize,
    axis: Vec3,
    len: f32,
    /// how thick the fur is here, pressed flat
    thick: f32,
    /// as it was made: which way it points, and how it's turned, seen from her hips
    dir: Vec3,
    made: Quat,
    /// how it's turned about itself from the one before
    twist: Quat,
    p: Vec3,
    prev: Vec3,
}

/// What it's up to while she's calm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Habit {
    /// kept to one side
    Stay,
    /// slowly from side to side
    Sway,
    /// patting whatever she's sitting or lying on with the tip
    Tap,
}

pub struct Tail {
    beads: Vec<Bead>,
    /// her legs: (from, to, how thick)
    legs: Vec<(usize, usize, f32)>,
    /// how happy she is (0 calm .. 1 wagging hard), evened out, and where in the wag it is
    joy: f32,
    beat: f32,
    slow: f32,
    habit: Habit,
    /// how long it's been at it, and how long it will be
    at: f32,
    dur: f32,
    /// the side it keeps to (1: the one it was made on, -1: the other), where it is now, and how fast
    side: f32,
    s: f32,
    ds: f32,
    /// how far it's raised off the ground: all of it, and the tip
    lift: f32,
    tip: f32,
    /// waving to and fro in the air, when she's lying down
    wave: f32,
    /// hanging down off her, when she's lying down
    drape: f32,
    was_down: bool,
    /// (its own dice: what it does is nobody else's business)
    dice: u32,
    /// kept to this habit (for filming and testing)
    pub only: Option<Habit>,
    h: f32,
    fresh: bool,
}

const STEP: f32 = 1.0 / 120.0;
/// how quickly a tail with this many joints is still again
const STILL: (usize, f32) = (8, 0.85);

pub fn is_tail(m: &Model, root: usize) -> bool {
    m.nodes[root].name.starts_with("Tail_")
}

impl Tail {
    pub fn new(m: &Model, world: &[Mat4]) -> Option<Self> {
        let mut n = m.nodes.iter().position(|x| x.name == "Tail_1")?;
        let at = |n: usize| world[n].w_axis.truncate();
        let mut beads: Vec<Bead> = Vec::new();
        while let Some(&c) = m.nodes[n].children.first() {
            let t = m.nodes[c].t;
            beads.push(Bead { node: n, axis: t.normalize_or(Vec3::NEG_Y), len: t.length().max(1e-3), thick: 0.0, dir: Vec3::ZERO, made: Quat::IDENTITY, twist: Quat::IDENTITY, p: at(c), prev: at(c) });
            n = c;
        }
        let turned = |n: usize| world[n].to_scale_rotation_translation().1.normalize();
        let hips = m.nodes[beads.first()?.node].parent.map_or(Quat::IDENTITY, turned).inverse();
        for b in &mut beads {
            b.made = hips * turned(b.node);
            b.dir = b.made * b.axis;
            let (a, e) = (at(b.node), b.p);
            let (mut sum, mut k) = (0.0f32, 0.0f32);
            for p in &m.prims {
                for (v, (j, w)) in p.joints.iter().zip(&p.weights).enumerate() {
                    if (0..4).any(|i| w[i] > 0.5 && j[i] as usize == b.node) {
                        let q = p.positions[v];
                        let t = ((q - a).dot(e - a) / (e - a).length_squared()).clamp(0.0, 1.0);
                        sum += (q - a.lerp(e, t)).length();
                        k += 1.0;
                    }
                }
            }
            b.thick = 0.8 * sum / k.max(1.0);
        }
        for i in 1..beads.len() {
            let (a, b) = (&beads[i - 1], &beads[i]);
            beads[i].twist = ((Quat::from_rotation_arc(a.dir, b.dir) * a.made).inverse() * b.made).normalize();
        }
        let leg = |a: &str, b: &str, r: f32| Some((*m.humanoid.get(a)?, *m.humanoid.get(b)?, r));
        let legs = ["left", "right"].iter().flat_map(|s| [leg(&format!("{s}UpperLeg"), &format!("{s}LowerLeg"), 0.10), leg(&format!("{s}LowerLeg"), &format!("{s}Foot"), 0.075)]).flatten().collect();
        (!beads.is_empty()).then_some(Tail { beads, legs, joy: 0.0, beat: 0.0, slow: 0.0, habit: Habit::Stay, at: 0.0, dur: 9.0, side: 1.0, s: 1.0, ds: 0.0, lift: 0.0, tip: 0.0, wave: 0.0, drape: 0.0, was_down: false, dice: 0x9e37_79b9, only: None, h: STEP, fresh: true })
    }

    pub fn reset(&mut self) {
        self.fresh = true;
    }

    pub fn carry(&mut self, d: Vec3) {
        for b in &mut self.beads {
            b.p += d;
            b.prev += d;
        }
    }

    /// A number from 0 to 1.
    fn roll(&mut self) -> f32 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 17;
        self.dice ^= self.dice << 5;
        (self.dice >> 8) as f32 / (1u32 << 24) as f32
    }

    /// Decide what to do next. `down`: she's sitting or lying.
    fn next_habit(&mut self, down: bool) {
        let (r, long, other) = (self.roll(), self.roll(), self.roll() < 0.5);
        let was = self.habit;
        self.habit = match (down, was) {
            (false, Habit::Stay) => if r < 0.65 { Habit::Sway } else { Habit::Stay },
            (false, _) => Habit::Stay,
            (true, Habit::Stay) => if r < 0.5 { Habit::Sway } else { Habit::Tap },
            (true, Habit::Sway) => if r < 0.55 { Habit::Tap } else { Habit::Stay },
            (true, Habit::Tap) => if r < 0.55 { Habit::Sway } else { Habit::Stay },
        };
        self.at = 0.0;
        self.dur = match self.habit {
            Habit::Stay => if down { 3.0 + 4.0 * long } else { 9.0 + 11.0 * long },
            Habit::Sway => 9.0 + 9.0 * long,
            Habit::Tap => 5.0 + 5.0 * long,
        };
        // it stays wherever the sway left it, or goes over to the other side
        self.side = if self.s < 0.0 { -1.0 } else { 1.0 };
        if self.habit == Habit::Stay && was == Habit::Stay || self.habit != Habit::Sway && other {
            self.side = -self.side;
        }
    }

    pub fn step(&mut self, m: &Model, world: &mut [Mat4], local_r: &mut [Quat], ground: Option<f32>, joy: f32, dt: f32) {
        let root = self.beads[0].node;
        let Some(up) = m.nodes[root].parent else { return };
        let base = world[root].w_axis.truncate();
        let body = world[up].to_scale_rotation_translation().1.normalize();
        self.joy += (joy.clamp(0.0, 1.0) - self.joy) * (1.0 - (-4.0 * dt).exp());
        // sitting or lying on something?
        let lying = (body * Vec3::Y).y < 0.6;
        let down = ground.is_some_and(|g| base.y - g < 0.36);
        if down != self.was_down {
            self.was_down = down;
            self.dur = self.dur.min(self.at + 1.2);
            if !down && self.habit == Habit::Tap {
                self.dur = 0.0;
            }
        }
        self.at += dt;
        self.slow += dt;
        if self.at > self.dur {
            self.next_habit(down);
        }
        if let Some(h) = self.only.filter(|h| down || *h != Habit::Tap) {
            self.habit = h;
            self.dur = f32::MAX;
        }
        let calm = 1.0 - self.joy;
        let (at, turn) = (self.at, std::f32::consts::TAU);
        let smooth = |x: f32| { let x = x.clamp(0.0, 1.0); x * x * (3.0 - 2.0 * x) };
        // where it's going: over to which side, how high, and the tip
        let (mut to, mut lift, mut tip, mut wave) = (self.side, 0.0, 0.0, 0.0);
        let come = smooth(at / 1.5) * smooth((self.dur - at) / 1.5);
        match self.habit {
            Habit::Stay => {}
            Habit::Sway => {
                // (starting towards the far side from where it was)
                let swing = (at * turn / if lying { 4.2 } else { 6.4 } + 0.25 * turn).sin();
                if lying {
                    lift = 1.25 * come;
                    wave = 0.95 * swing * come;
                } else {
                    to = self.side * swing;
                }
            }
            Habit::Tap => {
                // up, and down with a pat; a pause after every third
                let every = if lying { 1.35 } else { 0.78 };
                let (n, x) = ((at / every) as u32, (at / every).fract());
                if at > 0.8 && n % 4 != 0 {
                    let pat = smooth(x / 0.50) * (1.0 - smooth((x - 0.50) / if lying { 0.44 } else { 0.32 }));
                    tip = pat;
                    lift = if lying { 1.0 * pat } else { 0.0 };
                }
            }
        }
        // on her side, it rests on the ground, not up in the air
        let tilt = (body * Vec3::X).y;
        let made = self.beads[self.beads.len() - 1].dir.x;
        if lying && tilt.abs() > 0.6 {
            // (patting, it stays more in line with her, so it goes straight up and down)
            to = -(tilt * made).signum() * if self.habit == Habit::Tap { 0.45 } else { 1.0 };
        } else if lying && self.habit == Habit::Tap {
            // (on her stomach, beside her on the near side, where it can reach)
            to = ((body * Vec3::X).z * made).signum();
        }
        // happy, it wags behind her, nearer the middle
        to *= 1.0 - 0.45 * self.joy;
        let ease = |x: &mut f32, to: f32, rate: f32| *x += (to - *x) * (1.0 - (-rate * dt).exp());
        ease(&mut self.lift, lift * calm, if self.habit == Habit::Tap { 22.0 } else { 3.0 });
        ease(&mut self.tip, tip * calm, 22.0);
        ease(&mut self.wave, wave * calm, 3.0);
        ease(&mut self.drape, if lying && tilt.abs() < 0.6 && self.habit != Habit::Sway { calm } else { 0.0 }, 2.0);
        {
            // (a soft spring, so it sets off and arrives gently)
            let w = 2.4f32;
            let e = (-w * dt).exp();
            let x = self.s - to;
            let c = self.ds + w * x;
            self.s = to + (x + c * dt) * e;
            self.ds = (self.ds - w * c * dt) * e;
        }
        self.beat += dt * (1.6 + 9.9 * self.joy);
        let n = self.beads.len();
        // the shape it's going for, seen from her hips: the made one swung over to its side
        let (above, across) = (body.inverse() * Vec3::Y, body.inverse() * Vec3::X);
        let mut bent: Vec<Quat> = Vec::with_capacity(n);
        let mut before = Vec3::ZERO;
        for (i, b) in self.beads.iter().enumerate() {
            let f = i as f32 / n as f32;
            // the tip follows a little later
            let s = (self.s - self.ds * 0.40 * f).clamp(-1.15, 1.15);
// (swung round behind her, as it hangs)
            let (round, out) = (b.dir.x.atan2(b.dir.z) * s, b.dir.x.hypot(b.dir.z));
            let mut d = Vec3::new(out * round.sin(), b.dir.y, out * round.cos());
            // lying down, it drapes over her and onto the ground beside her
            d += (Vec3::X * s * b.dir.x.signum() * 0.6 - above * 0.8) * self.drape * smooth((f + 0.1) / 0.35);
            d += above * (self.lift * (0.35 + 0.9 * f) + 0.85 * self.tip * smooth((f - 0.30) / 0.35)) + across * self.wave * (0.2 + 1.1 * f);
            let d = d.normalize_or(b.dir);
            // each joint bends from the one before without twisting (more than it was made with)
            bent.push(match i {
                0 => Quat::from_rotation_arc(b.dir, d) * b.made,
                _ => Quat::from_rotation_arc(before, d) * bent[i - 1] * b.twist,
            }.normalize());
            before = d;
        }
        let turns: Vec<Quat> = (0..n).map(|i| if i == 0 { bent[0] } else { bent[i - 1].inverse() * bent[i] }).collect();
        let (joy, beat, lively) = (self.joy, self.beat, 0.7 + 0.3 * (self.slow * 0.31).sin());
        let wag = |i: usize| {
            let f = i as f32 / n as f32;
            let size = 0.8 * lively * (1.0 - joy) + 5.6 * joy * (1.0 - 0.55 * f);
            (size * (beat - f * 2.4).sin()).to_radians()
        };
        let shape = |i: usize, parent: Quat, from: Vec3, b: &Bead| -> (Quat, Vec3) {
            let rest = parent * turns[i];
            let d = rest * b.axis;
            let side = body * Vec3::new(1.0, 0.35, 0.0);
            let e = (side - d * d.dot(side)).normalize_or(Vec3::X);
            let mut d = Quat::from_axis_angle(d.cross(e).normalize_or(Vec3::Y), wag(i)) * d;
            // along the ground rather than into it
            if let Some(g) = ground {
                let low = ((g + b.thick - from.y) / b.len).clamp(-1.0, 0.9);
                if d.y < low && from.y > g - 0.25 {
                    let flat = Vec3::new(d.x, 0.0, d.z) + body * Vec3::Z * (0.6 * (low - d.y)).min(0.15);
                    let flat = Vec3::new(flat.x, 0.0, flat.z).normalize_or(Vec3::NEG_Z);
                    d = flat * (1.0 - low * low).sqrt() + Vec3::Y * low;
                }
            }
            (Quat::from_rotation_arc(rest * b.axis, d) * rest, d)
        };
        if self.fresh {
            let (mut from, mut parent) = (base, body);
            for i in 0..n {
                let (q, d) = shape(i, parent, from, &self.beads[i]);
                let b = &mut self.beads[i];
                b.p = from + d * b.len;
                b.prev = b.p;
                from = b.p;
                parent = q;
            }
            self.fresh = false;
        }
        // (patting, the tip is held more firmly)
        let quick = if self.habit == Habit::Tap { 190.0 * calm } else { 0.0 };
        let legs: Vec<(Vec3, Vec3, f32)> = self.legs.iter().map(|&(a, b, r)| (world[a].w_axis.truncate(), world[b].w_axis.truncate(), r)).collect();
        // (a wobble grows from joint to joint: the more there are, the sooner it has to stop)
        let still = STILL.1 * (n as f32 / STILL.0 as f32).max(1.0).powi(2);
        // (a frame that's a touch late doesn't need a whole step more)
        let steps = ((dt / STEP - 0.25).ceil() as usize).clamp(1, 12);
        let h = (dt / steps as f32).min(STEP * 1.5);
        let mut pace = (h / self.h).clamp(0.2, 5.0);
        self.h = h;
        for _ in 0..steps {
            let (mut from, mut parent) = (base, body);
            for i in 0..n {
                let f = i as f32 / n as f32;
                let (q, d) = shape(i, parent, from, &self.beads[i]);
                let b = &mut self.beads[i];
                let firm = 420.0 * (1.0 - f).powi(2) + 95.0 + quick;
                let v = ((b.p - b.prev) * ((-(firm.sqrt() * still) * h).exp() * pace)).clamp_length_max(9.0 * h);
                b.prev = b.p;
                b.p += v + ((from + d * b.len - b.p) * firm + Vec3::NEG_Y * 0.9) * (h * h);
                if i > 1 {
                    for &(a, c, r) in &legs {
                        let t = ((b.p - a).dot(c - a) / (c - a).length_squared().max(1e-6)).clamp(0.0, 1.0);
                        let off = b.p - a.lerp(c, t);
                        let room = r + b.thick * 0.7;
                        if off.length() < room {
                            b.p += off.normalize_or(Vec3::Z) * (room - off.length());
                        }
                    }
                }
                if let Some(g) = ground.filter(|g| from.y > g - 0.25) {
                    b.p.y = b.p.y.max(g + b.thick);
                }
                b.p = from + (b.p - from).normalize_or(d) * b.len;
                // (it's laid down gently, it doesn't knock; a pat may)
                if let (Some(g), true) = (ground, quick == 0.0) {
                    let (was, floor) = (b.prev.y, g + b.thick);
                    if was > floor && was < floor + 0.03 {
                        b.p.y = b.p.y.max(floor + (was - floor) * (-22.0 * h).exp());
                    }
                }
                parent = Quat::from_rotation_arc(d, (b.p - from) / b.len) * q;
                from = b.p;
            }
            pace = 1.0;
        }
        // turn the bones to follow
        let (mut parent, mut at) = (body, world[up]);
        let mut from = base;
        for (b, turn) in self.beads.iter().zip(&turns) {
            let rest = parent * *turn;
            let q = (Quat::from_rotation_arc(rest * b.axis, (b.p - from).normalize_or(rest * b.axis)) * rest).normalize();
            local_r[b.node] = (parent.inverse() * q).normalize();
            at *= Mat4::from_scale_rotation_translation(m.nodes[b.node].s, local_r[b.node], m.nodes[b.node].t);
            world[b.node] = at;
            parent = q;
            from = b.p;
        }
        let end = m.nodes[self.beads[n - 1].node].children[0];
        world[end] = at * Mat4::from_translation(m.nodes[end].t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever it's up to, it moves smoothly at any frame rate, and lies on the ground instead of in it.
    #[test]
    fn tail_settles_and_stays_above_ground() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or_default();
        let Ok(m) = crate::model::load(&path) else { return };
        for fps in [30.0f32, 60.0, 144.0, 165.0, 240.0] {
            let mut rig = crate::rig::Rig::new(&m);
            if rig.tail.is_none() {
                return;
            }
            (rig.hair, rig.cloth) = (None, None);
            let hips = rig.pos(m.humanoid["hips"]).y;
            // (the fastest it may go, and change its speed)
            for (habit, quickest, hardest) in [(Habit::Stay, 0.4, 6.0), (Habit::Sway, 1.2, 6.0), (Habit::Tap, 5.0, 300.0)] {
                for (drop, lie, body) in [(0.0, "standing", Quat::IDENTITY), (hips - 0.075, "sitting", Quat::IDENTITY), (hips - 0.13, "on one side", Quat::from_rotation_z(1.57)), (hips - 0.13, "on the other", Quat::from_rotation_z(-1.57)), (hips - 0.11, "on her stomach", Quat::from_rotation_x(-1.57))] {
                    if habit == Habit::Tap && drop == 0.0 {
                        continue;
                    }
                    rig.root = Mat4::from_translation(Vec3::new(0.0, hips - drop, 0.0)) * Mat4::from_quat(body) * Mat4::from_translation(Vec3::new(0.0, -hips, 0.0));
                    rig.ground = Some(0.0);
                    rig.tail.as_mut().unwrap().only = Some(habit);
                    rig.reset_pose(&m);
                    rig.update_world(&m);
                    rig.reset_springs();
                    let mut last: Vec<Vec3> = Vec::new();
                    let mut pace: Vec<Vec3> = Vec::new();
                    let (mut fast, mut jolt, mut low) = (0.0f32, 0.0f32, f32::MAX);
                    // (over the same stretch of time, however often she's drawn)
                    let (every, fps) = (if fps > 180.0 { 2 } else { 1 }, if fps > 180.0 { fps / 2.0 } else { fps });
                    for f in 0..(16.0 * fps) as usize * every {
                        let k = f / every;
                        rig.reset_pose(&m);
                        rig.update_world(&m);
                        rig.simulate_springs(&m, 1.0 / (fps * every as f32));
                        if f % every != every - 1 {
                            continue;
                        }
                        let t = rig.tail.as_ref().unwrap();
                        let now: Vec<Vec3> = t.beads.iter().map(|b| rig.world[b.node].transform_point3(b.axis * b.len)).collect();
                        assert!(now.iter().all(|p| p.is_finite()));
                        if k as f32 > 3.0 * fps {
                            let v: Vec<Vec3> = now.iter().zip(&last).map(|(a, b)| (*a - *b) * fps).collect();
                            fast = v.iter().map(|v| v.length()).fold(fast, f32::max);
                            jolt = v.iter().zip(&pace).map(|(a, b)| (*a - *b).length() * fps).fold(jolt, f32::max);
                            pace = v;
                            low = t.beads.iter().skip(2).map(|b| b.p.y - b.thick * 0.5).fold(low, f32::min);
                        }
                        last = now;
                    }
                    let what = format!("{habit:?} ({fps} fps, {lie})");
                    eprintln!("{what}: {fast:.2} m/s, {jolt:.1} m/s2, {:.1} cm up", low * 100.0);
                    if std::env::var_os("TRACE").is_some() {
                        continue;
                    }
                    assert!(fast < quickest, "tail moves {fast} m/s: {what}");
                    // (a tenth of a millimetre from frame to frame can't be seen, but counts for more the more frames there are)
                    let hardest = hardest + 0.0001 * fps * fps;
                    assert!(jolt < hardest, "tail shakes, {jolt} m/s2: {what}");
                    assert!(low > -0.01, "tail {low} m under the ground: {what}");
                }
            }
        }
    }

    /// Left to itself it does a bit of everything, on both sides of her.
    #[test]
    fn tail_does_a_bit_of_everything() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or_default();
        let Ok(m) = crate::model::load(&path) else { return };
        let mut rig = crate::rig::Rig::new(&m);
        if rig.tail.is_none() {
            return;
        }
        (rig.hair, rig.cloth) = (None, None);
        let hips = rig.pos(m.humanoid["hips"]).y;
        for drop in [0.0, hips - 0.075] {
            rig.root = Mat4::from_translation(Vec3::new(0.0, -drop, 0.0));
            rig.ground = Some(0.0);
            // seconds spent: staying left, staying right, swaying, patting
            let mut spent = [0.0f32; 4];
            for _ in 0..(240 * 60) {
                rig.reset_pose(&m);
                rig.update_world(&m);
                rig.simulate_springs(&m, 1.0 / 60.0);
                let t = rig.tail.as_ref().unwrap();
                let i = match t.habit {
                    Habit::Stay if t.s > 0.8 => 0,
                    Habit::Stay if t.s < -0.8 => 1,
                    Habit::Sway => 2,
                    Habit::Tap => 3,
                    _ => continue,
                };
                spent[i] += 1.0 / 60.0;
            }
            eprintln!("down {drop:.2}: one side {:.0} s, other side {:.0} s, swaying {:.0} s, patting {:.0} s", spent[0], spent[1], spent[2], spent[3]);
            assert!(spent[..3].iter().all(|s| *s > 5.0), "{spent:?}");
            assert!((spent[3] > 5.0) == (drop > 0.0), "{spent:?}");
        }
    }
}
