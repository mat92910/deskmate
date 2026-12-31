//! A hat that sits loose on her head: it hops a little and leans when she moves, its brim flaps, and the brim
//! folds up out of the way of her arms and of whatever she's lying on. For avatars with a bone named `Hat` on
//! the head, and any number of `HatBrim_0`, `HatBrim_1`.. round it (each with one child, at the edge of the brim).

use crate::model::Model;
use glam::{Mat4, Quat, Vec3};

/// A weight on a spring, as it's seen in the world.
#[derive(Clone, Copy, Default)]
struct Bob {
    p: Vec3,
    v: Vec3,
    home: Vec3,
}

impl Bob {
    /// Its home has moved to `to`. Returns how far it's off.
    fn step(&mut self, to: Vec3, quick: f32, calm: f32, dt: f32) -> Vec3 {
        let steps = (dt * 240.0 - 0.01).ceil().clamp(1.0, 48.0);
        let h = dt / steps;
        let went = (to - self.home) / steps;
        for _ in 0..steps as usize {
            self.home += went;
            self.v += ((self.home - self.p) * quick * quick + (went / h - self.v) * 2.0 * calm * quick) * h;
            self.p += self.v * h;
        }
        self.home = to;
        self.p - to
    }
}

struct Flap {
    node: usize,
    /// from its hinge to the edge, and the axis it turns about (upwards)
    tip: Vec3,
    axis: Vec3,
    bob: Bob,
    /// how far something holds it up (radians)
    push: f32,
}

pub struct Hat {
    node: usize,
    head: usize,
    /// which way is up for it, and where it is on her head
    up: Vec3,
    at: Vec3,
    bob: Bob,
    brim: Vec<Flap>,
    /// the upper half of its crown: folds over backwards under a hand
    crown: Vec<usize>,
    /// her arms: (from, to, thickness, how far past `to`)
    arms: Vec<(usize, usize, f32, f32)>,
    fresh: bool,
}

/// It hops at most this high (m), and leans at most this far (radians).
const HOP: f32 = 0.034;
const LEAN: f32 = 0.15;
/// The brim flaps at most this far (radians).
const FLAP: f32 = 0.26;

/// How far the crown folds over (radians).
const FOLD: f32 = 0.45;

/// `x`, but never quite `most`.
fn soft(x: f32, most: f32) -> f32 {
    most * (x / most).tanh()
}

/// Is this bone part of a hat? (It isn't her head, for her size, her hair and the like.)
pub fn is_hat(name: &str) -> bool {
    name.starts_with("Hat")
}

impl Hat {
    pub fn new(m: &Model, world: &[Mat4]) -> Option<Self> {
        let (node, head) = (m.node("Hat")?, *m.humanoid.get("head")?);
        if m.nodes[node].parent != Some(head) {
            return None;
        }
        let mut brim: Vec<Flap> = Vec::new();
        while let Some(n) = m.node(&format!("HatBrim_{}", brim.len())) {
            let tip = m.nodes[*m.nodes[n].children.first()?].t;
            brim.push(Flap { node: n, tip, axis: Vec3::X, bob: Bob::default(), push: 0.0 });
        }
        // up: square to the ring its brim hangs from
        let ring: Vec<Vec3> = brim.iter().map(|f| m.nodes[f.node].t).collect();
        let mut up = (0..ring.len()).map(|i| ring[i].cross(ring[(i + 1) % ring.len()])).sum::<Vec3>().normalize_or(Vec3::Y);
        if up.y < 0.0 {
            up = -up;
        }
        for (f, r) in brim.iter_mut().zip(&ring) {
            f.axis = r.cross(up).normalize_or(Vec3::X);
        }
        let mut arms = Vec::new();
        for s in ["left", "right"] {
            let bone = |k: &str| m.humanoid.get(&format!("{s}{k}")).copied();
            if let (Some(a), Some(b), Some(c)) = (bone("UpperArm"), bone("LowerArm"), bone("Hand")) {
                arms.extend([(a, b, 0.055, 0.0), (b, c, 0.065, 0.0)]);
                if let Some(d) = bone("MiddleProximal") {
                    arms.push((c, d, 0.045, 0.08));
                }
            }
        }
        let _ = world;
        let crown = ["HatTip_1", "HatTip_2"].iter().filter_map(|n| m.node(n)).collect();
        Some(Hat { node, head, up, at: m.nodes[node].t, bob: Bob::default(), brim, crown, arms, fresh: true })
    }

    pub fn reset(&mut self) {
        self.fresh = true;
    }

    /// How its crown is folded while she's petted (`much`: 0..1): the hand lies on the fold.
    pub fn fold(&self, much: f32) -> Vec<(usize, Quat)> {
        self.crown.iter().zip([FOLD, 0.5 * FOLD]).map(|(&n, a)| (n, Quat::from_axis_angle(Vec3::new(1.0, 0.0, -0.45).normalize(), a * much))).collect()
    }

    pub fn carry(&mut self, d: Vec3) {
        for b in std::iter::once(&mut self.bob).chain(self.brim.iter_mut().map(|f| &mut f.bob)) {
            b.p += d;
            b.home += d;
        }
    }

    /// Move it on by `dt`; its bones follow. `petted`: how much a hand is on it, 0..1. The caller updates
    /// what hangs from it.
    pub fn step(&mut self, m: &Model, world: &[Mat4], local_r: &mut [Quat], local_t: &mut [Vec3], ground: Option<f32>, petted: f32, dt: f32) -> usize {
        let head = world[self.head];
        // (its weight is a bit above where it rests, so it leans as well as hops)
        let home = head.transform_point3(self.at + self.up * 0.10);
        if self.fresh || !self.bob.p.is_finite() {
            self.bob = Bob { p: home, v: Vec3::ZERO, home };
        }
        let off = self.bob.step(home, 19.0, 0.20, dt);
        let off = head.inverse().transform_vector3(off) * (1.0 - petted);
        let hop = off.dot(self.up);
        let side = off - self.up * hop;
        // (it rests on her hair: it goes up more easily than down)
        let hop = if hop > 0.0 { soft(hop, HOP) } else { soft(hop, 0.005) } - 0.006 * petted;
        let lean = soft(side.length() / 0.16, LEAN);
        let turn = Quat::from_axis_angle(self.up.cross(side).normalize_or(Vec3::X), lean);
        local_t[self.node] = self.at + self.up * hop;
        local_r[self.node] = turn * m.nodes[self.node].r;
        let hat = head * Mat4::from_rotation_translation(local_r[self.node], local_t[self.node]);
        let arms: Vec<(Vec3, Vec3, f32)> = self
            .arms
            .iter()
            .map(|&(a, b, r, past)| {
                let (a, b) = (world[a].w_axis.truncate(), world[b].w_axis.truncate());
                (a, b + (b - a).normalize_or_zero() * past, r)
            })
            .collect();
        let inside = |p: Vec3| {
            let deep = arms.iter().map(|&(a, b, r)| {
                let ab = b - a;
                r - (a + ab * ((p - a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0) - p).length()
            });
            deep.fold(ground.map_or(f32::MIN, |g| g + 0.004 - p.y), f32::max)
        };
        let mut need = vec![0.0f32; self.brim.len()];
        for (f, need) in self.brim.iter().zip(&mut need) {
            let hinge = m.nodes[f.node].t;
            // (along it, and a little to either side)
            let deep = |a: f32| {
                let turn = Quat::from_axis_angle(f.axis, a);
                let mut most = f32::MIN;
                for k in [0.2f32, 0.4, 0.6, 0.8, 1.0] {
                    for side in [-0.4f32, 0.0, 0.4] {
                        most = most.max(inside(hat.transform_point3(Quat::from_axis_angle(self.up, side) * (hinge + turn * (f.tip * k)))));
                    }
                }
                most
            };
            if deep(0.0) > 0.0 {
                // up out of the way, as little as will do; if that's no way out, as good as it gets
                let mut best = (f32::MAX, 0.0);
                for i in 1..=17 {
                    let a = i as f32 * 0.085;
                    let d = deep(a);
                    if d < best.0 - 0.002 {
                        best = (d, a);
                    }
                    if d <= 0.0 {
                        break;
                    }
                }
                *need = best.1;
            }
        }
        let n = need.len();
        for (i, f) in self.brim.iter_mut().enumerate() {
            // (it's one piece: what's next to it comes along)
            let to = need[i].max(0.55 * need[(i + 1) % n].max(need[(i + n - 1) % n]));
            f.push = if self.fresh { to } else { f.push + (to - f.push) * (1.0 - (-dt * if to > f.push { 16.0 } else { 7.0 }).exp()) };
            let home = hat.transform_point3(m.nodes[f.node].t + f.tip);
            if self.fresh || !f.bob.p.is_finite() {
                f.bob = Bob { p: home, v: Vec3::ZERO, home };
            }
            let off = f.bob.step(home, 24.0, 0.17, dt).dot(hat.transform_vector3(self.up));
            let flap = soft(off / f.tip.length().max(0.05), FLAP) * (1.0 - (f.push / 0.5).min(0.8));
            local_r[f.node] = Quat::from_axis_angle(f.axis, f.push + flap) * m.nodes[f.node].r;
        }
        self.fresh = false;
        self.node
    }
}

#[cfg(test)]
mod tests {
    use crate::{anim, rig::Rig};
    use glam::{Quat, Vec3};

    /// Standing still her hat is still. Walking and hopping it bounces a little, and it's never off her head
    /// or shaking. The same at any frame rate.
    #[test]
    fn hat_bounces_a_little_and_settles() {
        let Ok(m) = crate::model::load(&std::env::var("MEDEA_TEST_MODEL").unwrap_or_default()) else { return };
        let Some(hat) = m.node("Hat") else { return };
        let mut hops = Vec::new();
        for fps in [240.0f32, 165.0, 60.0, 30.0] {
            let mut rig = Rig::new(&m);
            let met = anim::metrics(&m, &rig);
            let edge = m.node("HatBrim_0").map(|b| m.nodes[b].children[0]);
            let (mut most, mut flap, mut still) = (0.0f32, 0.0f32, 0.0f32);
            for k in 0..(9.0 * fps) as usize {
                let t = k as f32 / fps;
                // three small hops, then she stands still
                let y = if (2.0..3.8).contains(&t) { ((t - 2.0) / 0.6 * std::f32::consts::PI).sin().abs() * 0.05 } else { 0.0 };
                rig.reset_pose(&m);
                anim::apply(&m, &mut rig, &anim::idle(0.0, (0.0, 0.0)));
                rig.root = anim::place_standing(&m, Vec3::new(0.0, y, 0.0), 0.0, Quat::IDENTITY, Quat::IDENTITY, met.hips_h);
                rig.update_world(&m);
                if k == 0 {
                    rig.reset_springs();
                }
                rig.simulate_springs(&m, 1.0 / fps);
                let hop = (rig.local_t[hat] - m.nodes[hat].t).length();
                let bend = edge.map_or(0.0, |e| rig.local_r[m.nodes[e].parent.unwrap()].angle_between(m.nodes[m.nodes[e].parent.unwrap()].r));
                if (2.0..4.2).contains(&t) {
                    (most, flap) = (most.max(hop), flap.max(bend));
                }
                if t < 1.9 || t > 7.0 {
                    still = still.max(hop).max(bend * 0.1);
                }
            }
            println!("{fps} fps: hops {:.1} mm, brim flaps {:.1} degrees, standing still {:.2} mm", most * 1000.0, flap.to_degrees(), still * 1000.0);
            assert!((0.004..0.04).contains(&most) && flap > 0.02 && still < 0.001, "hat: hop {most}, flap {flap}, still {still}");
            hops.push(most);
        }
        let (lo, hi) = (hops.iter().copied().fold(f32::MAX, f32::min), hops.iter().copied().fold(0.0, f32::max));
        assert!(hi < lo * 1.25, "it bounces differently at other frame rates: {hops:?}");
    }
}
