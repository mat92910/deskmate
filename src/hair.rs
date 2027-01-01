//! Hair that hangs: every lock is a strand with weight, stiff where it leaves the scalp and limp at the
//! tip. It swings, trails behind her when she runs, slides over her shoulders and back, and lies on
//! whatever she's lying on. (Ears and other springy bits stay ordinary VRM spring bones, see `rig`.)

use crate::model::Model;
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;

struct Bead {
    /// the bone this piece of hair turns, and which way and how far it reaches from there
    node: usize,
    turn: Quat,
    axis: Vec3,
    len: f32,
    /// the way it hangs when she stands upright
    styled: Vec3,
    /// its own weight, balanced so that the hair hangs as it was styled when her head is upright
    pull: Vec3,
    /// how firmly it keeps its style
    hold: f32,
    p: Vec3,
    prev: Vec3,
    /// how far it was going to move this step, and whether it touched something
    speed: f32,
    hit: bool,
    /// which way what it touched pushes, and how that's moving itself
    off: Vec3,
    with: Vec3,
    /// how far the lock's length pulled it back this step
    tug: Vec3,
    back: Vec3,
}

struct Strand {
    beads: Vec<Bead>,
    /// how quickly the air stops it
    air: f32,
    /// how close it lies to things
    thick: f32,
    /// the spring group it's from, if that's a braid: it keeps off the balls that come with that (the hair it
    /// hangs from), too
    braid: Option<usize>,
    /// how long it's been out of place while she's calm (s), and how much it's being drawn back (0..1)
    astray: f32,
    comb: f32,
    /// how long it's left alone after that (s)
    rest: f32,
}

/// A tapered part of her body, to lie on.
struct Part {
    node: usize,
    a: Vec3,
    ra: f32,
    b: Vec3,
    rb: f32,
    arm: bool,
}

#[derive(Clone, Copy)]
struct Limb {
    a: Vec3,
    ra: f32,
    b: Vec3,
    rb: f32,
}

impl Limb {
    /// (nearest point inside, radius there)
    fn near(&self, p: Vec3) -> (Vec3, f32) {
        let ab = self.b - self.a;
        let t = ((p - self.a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
        (self.a + ab * t, self.ra + (self.rb - self.ra) * t)
    }
}

pub struct Hair {
    strands: Vec<Strand>,
    head: usize,
    parts: Vec<Part>,
    /// per bead (in order), per part: how close it may come (never further off than it was styled)
    room: Vec<Vec<f32>>,
    /// the same for the stretch of hair above each bead
    along: Vec<Vec<f32>>,
    /// beads of neighbouring locks, which keep together: (strand, bead, strand, bead, distance)
    links: Vec<(usize, usize, usize, usize, f32)>,
    limbs: Vec<Limb>,
    head_now: Mat4,
    /// how far she was carried since the last step, and how long that step's parts were (s)
    carried: Vec3,
    h: f32,
    yaw: Quat,
    fresh: bool,
}

const STEP: f32 = 1.0 / 120.0;
const GRAVITY: f32 = 9.8;
/// How soon a swing dies away (1/s), as her head feels it: the strands rub against one another, so hair
/// follows her, swings once and hangs still.
const CALM: f32 = 9.0;
/// The fastest a lock moves against her head (m/s).
const QUICKEST: f32 = 3.0;

/// Chains of hair: spring bones that start on her head, except her ears.
pub fn is_hair(m: &Model, root: usize) -> bool {
    let Some(&head) = m.humanoid.get("head") else { return false };
    // (nor is hair that stands on end: `Spike..`)
    if m.nodes[root].name.starts_with("Ear") || m.nodes[root].name.starts_with("Spike") {
        return false;
    }
    let mut n = m.nodes[root].parent;
    while let Some(i) = n {
        if i == head {
            return true;
        }
        n = m.nodes[i].parent;
    }
    false
}

impl Hair {
    pub fn new(m: &Model, world: &[Mat4]) -> Option<Self> {
        let head = *m.humanoid.get("head")?;
        let at = |n: usize| world[n].w_axis.truncate();
        let mut strands = Vec::new();
        let mut of_hair = vec![false; m.nodes.len()];
        for (gi, g) in m.springs.iter().enumerate() {
            for &root in g.roots.iter().filter(|r| is_hair(m, **r) && m.nodes[**r].parent == Some(head)) {
                let mut beads: Vec<Bead> = Vec::new();
                let mut n = root;
                loop {
                    of_hair[n] = true;
                    let Some(&c) = m.nodes[n].children.first() else { break };
                    let t = m.nodes[c].t;
                    beads.push(Bead { node: n, turn: m.nodes[n].r, axis: t.normalize_or(Vec3::NEG_Y), len: t.length().max(1e-3), styled: Vec3::ZERO, pull: Vec3::ZERO, hold: 0.0, p: at(c), prev: at(c), speed: 0.0, hit: false, off: Vec3::ZERO, with: Vec3::ZERO, tug: Vec3::ZERO, back: Vec3::ZERO });
                    n = c;
                }
                let long: f32 = beads.iter().map(|b| b.len).sum();
                if beads.is_empty() || long < 0.01 {
                    continue;
                }
                let k = beads.len();
                let dirs: Vec<Vec3> = beads.iter().map(|b| (b.p - at(b.node)).normalize_or(Vec3::NEG_Y)).collect();
                // short hair keeps its style; long hair only near the scalp
                let short = if m.nodes[root].name.starts_with("Plume") { 1.0 } else { ((0.30 - long) / 0.20).clamp(0.0, 1.0) };
                let reach = 0.075 + 0.18 * short;
                let mut s = 0.0;
                for (i, b) in beads.iter_mut().enumerate() {
                    let below = |j: usize| if j < k { dirs[j] * (k - j) as f32 } else { Vec3::ZERO };
                    b.styled = dirs[i];
                    b.pull = (below(i) - below(i + 1)) * GRAVITY;
                    b.hold = g.root.unwrap_or(900.0 * g.stiffness.clamp(0.2, 1.2)) * (-s / reach).exp() + if g.root.is_some() { 1.0 } else { 5.0 };
                    s += b.len;
                }
                strands.push(Strand { beads, air: 3.0 + 6.0 * short, thick: g.hit_radius.clamp(0.004, if g.root.is_some() { 0.06 } else { 0.02 }), braid: g.root.map(|_| gi), astray: 0.0, comb: 0.0, rest: 0.0 });
            }
        }
        if strands.is_empty() {
            return None;
        }
        let mut parts = body(m, world, head, &of_hair);
        // (which braid a part is for: the others don't know of it)
        let mut only: Vec<Option<usize>> = vec![None; parts.len()];
        for (gi, g) in m.springs.iter().enumerate().filter(|(_, g)| g.root.is_some()) {
            for &(c, r) in g.collider_groups.iter().filter_map(|&c| m.colliders.get(c)).filter(|c| c.node == head).flat_map(|c| &c.spheres) {
                parts.push(Part { node: head, a: c, ra: r, b: c + Vec3::Y * 1e-4, rb: r, arm: false });
                only.push(Some(gi));
            }
        }
        let limbs: Vec<Limb> = parts.iter().map(|p| Limb { a: world[p.node].transform_point3(p.a), ra: p.ra, b: world[p.node].transform_point3(p.b), rb: p.rb }).collect();
        let room = strands
            .iter()
            .flat_map(|s| s.beads.iter().map(|b| (b.p, s.thick, s.braid)))
            .map(|(p, thick, braid)| {
                limbs
                    .iter()
                    .zip(&only)
                    .map(|(l, of)| {
                        let (c, r) = l.near(p);
                        if of.is_some() && *of != braid { -r } else { thick.min((p - c).length() - r) }
                    })
                    .collect()
            })
            .collect();
        let along = strands
            .iter()
            .flat_map(|s| {
                let mut from = at(s.beads[0].node);
                s.beads.iter().map(|b| (std::mem::replace(&mut from, b.p), b.p, s.thick, s.braid)).collect::<Vec<_>>()
            })
            .map(|(a, b, thick, braid)| {
                limbs
                    .iter()
                    .zip(&only)
                    .map(|(l, of)| {
                        let (x, y) = crate::contact::between(a, b, l.a, l.b);
                        if of.is_some() && *of != braid { -l.near(y).1 } else { thick.min((x - y).length() - l.near(y).1) }
                    })
                    .collect()
            })
            .collect();
        // neighbours: the nearest beads of up to three other locks, about as far down (long hair only: a
        // fringe keeps its style by itself)
        let long = |s: &Strand| s.beads.iter().map(|b| b.len).sum::<f32>() > 0.2;
        let mut links: Vec<(usize, usize, usize, usize, f32)> = Vec::new();
        for (si, s) in strands.iter().enumerate().filter(|(_, s)| long(s)) {
            for (bi, b) in s.beads.iter().enumerate() {
                let mut near: Vec<(f32, usize, usize)> = Vec::new();
                for (sj, o) in strands.iter().enumerate().filter(|(sj, o)| *sj != si && long(o)) {
                    if let Some((d, bj)) = o.beads.iter().enumerate().map(|(bj, q)| ((q.p - b.p).length(), bj)).min_by(|a, b| a.0.total_cmp(&b.0)) {
                        if d < 0.075 {
                            near.push((d, sj, bj));
                        }
                    }
                }
                near.sort_by(|a, b| a.0.total_cmp(&b.0));
                for &(d, sj, bj) in near.iter().take(3) {
                    if !links.iter().any(|l| (l.2, l.3, l.0, l.1) == (si, bi, sj, bj)) {
                        links.push((si, bi, sj, bj, d));
                    }
                }
            }
        }
        Some(Hair { strands, head, parts, room, along, links, limbs, head_now: world[head], carried: Vec3::ZERO, h: STEP, yaw: Quat::IDENTITY, fresh: true })
    }

    pub fn reset(&mut self) {
        self.fresh = true;
    }

    pub fn carry(&mut self, d: Vec3) {
        for b in self.strands.iter_mut().flat_map(|s| &mut s.beads) {
            b.p += d;
            b.prev += d;
        }
        // (and where she was: or her hair would be ahead of her head, and be pulled back, in every frame)
        self.head_now.w_axis += d.extend(0.0);
        for l in &mut self.limbs {
            l.a += d;
            l.b += d;
        }
        self.carried += d;
    }

    /// Which way she's facing: how much of her head's turn is about the vertical.
    fn turned(&self, head: Quat) -> Quat {
        let q = Quat::from_xyzw(0.0, head.y, 0.0, head.w);
        // (upside down there's no telling: she keeps the last one)
        if q.length_squared() < 0.04 {
            return self.yaw;
        }
        q.normalize()
    }

    /// Move the hair on by `dt`, and turn its bones to follow.
    pub fn step(&mut self, m: &Model, world: &mut [Mat4], local_r: &mut [Quat], ground: Option<f32>, dt: f32) {
        let head = world[self.head];
        let limbs: Vec<Limb> = self.parts.iter().map(|p| Limb { a: world[p.node].transform_point3(p.a), ra: p.ra, b: world[p.node].transform_point3(p.b), rb: p.rb }).collect();
        // hair lies over a hanging arm, but an arm lifted past her head doesn't scoop it up
        let limbs: Vec<Limb> = limbs
            .iter()
            .zip(&self.parts)
            .map(|(l, p)| {
                let k = if p.arm { (((l.a.y - l.b.y) / (l.a - l.b).length().max(1e-4) - 0.35) / 0.4).clamp(0.0, 1.0) } else { 1.0 };
                Limb { ra: l.ra * k, rb: l.rb * k, ..*l }
            })
            .collect();
        let rot = |w: &Mat4| w.to_scale_rotation_translation().1.normalize();
        let (r0, r1) = (rot(&self.head_now), rot(&head));
        if self.fresh {
            for b in self.strands.iter_mut().flat_map(|s| &mut s.beads) {
                b.p = world[m.nodes[b.node].children[0]].w_axis.truncate();
                b.prev = b.p;
            }
            self.head_now = head;
            self.limbs = limbs.clone();
            self.yaw = self.turned(r1);
            self.fresh = false;
        }
        let (r0, h0) = if self.head_now == head { (r1, head) } else { (r0, self.head_now) };
        let yaw = self.turned(r1);
        // once she's calm and upright, a lock that's still caught somewhere it shouldn't be (over the wrong
        // shoulder, round her neck) is drawn back to where it belongs
        let pace = (head.w_axis.truncate() - self.head_now.w_axis.truncate() + self.carried).length() / dt.max(1e-3);
        self.carried = Vec3::ZERO;
        let calm = pace < 0.35 && head.y_axis.y > 0.7;
        for s in &mut self.strands {
            // on the wrong side: some part of her is right between a bead and where it belongs
            let mut q = head.transform_point3(m.nodes[s.beads[0].node].t);
            let wrong = s.beads.iter().any(|b| {
                q += yaw * (b.styled * b.len);
                (b.p - q).length_squared() > 0.01
                    && limbs.iter().zip(&self.parts).any(|(l, p)| {
                        let (x, y) = crate::contact::between(b.p, q, l.a, l.b);
                        !p.arm && (x - y).length() < 0.7 * l.near(y).1
                    })
            });
            // (or it's caught on her shoulder, far from where it hangs)
            let mut q = head.transform_point3(m.nodes[s.beads[0].node].t);
            s.beads.iter().for_each(|b| q += yaw * (b.styled * b.len));
            let off = s.beads.last().map_or(0.0, |b| (b.p - q).length());
            let wrong = wrong || off > if s.comb > 0.0 { 0.12 } else { 0.19 };
            s.astray = if calm && wrong { s.astray + dt } else { (s.astray - dt * 3.0).max(0.0).min(0.5) };
            // (only if there's room for it where it belongs: when she leans or sits, that can be inside her,
            // and it would be drawn in and pushed out for ever)
            let mut q = head.transform_point3(m.nodes[s.beads[0].node].t);
            let n = s.beads.len();
            let blocked = s.beads.iter().enumerate().any(|(i, b)| {
                q += yaw * (b.styled * b.len);
                i * 3 >= n && (limbs.iter().any(|l| (l.near(q).0 - q).length() < l.near(q).1 - 0.05) || ground.is_some_and(|g| q.y < g))
            });
            s.rest = (s.rest - dt).max(0.0);
            let to = if s.astray > 0.45 && !blocked && s.rest == 0.0 { 1.0 } else { 0.0 };
            // (it's been tried long enough, or it can't be done)
            if s.comb > 0.0 && s.rest == 0.0 && (s.astray > 2.5 || blocked) {
                s.rest = 12.0;
            }
            s.comb += (to - s.comb).clamp(-dt * 3.0, dt * 2.0);
        }
        let front = crate::brain::TASKBAR_FRONT_Z;
        // (a frame that's a touch late doesn't need a whole step more)
        let steps = ((dt / STEP - 0.25).ceil() as usize).clamp(1, 12);
        let h = (dt / steps as f32).min(STEP * 1.5);
        // frames are never quite as long as one another, and a step's length is what makes a distance a speed
        let mut pace = (h / self.h).clamp(0.2, 5.0);
        self.h = h;
        let along_with = (head.w_axis.truncate() - h0.w_axis.truncate()) / steps as f32;
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            let turn = r0.slerp(r1, t);
            let mv = |n: usize| h0.transform_point3(m.nodes[n].t).lerp(head.transform_point3(m.nodes[n].t), t);
            let facing = self.yaw.slerp(yaw, t);
            let now: Vec<Limb> = self.limbs.iter().zip(&limbs).map(|(a, b)| Limb { a: a.a.lerp(b.a, t), b: a.b.lerp(b.b, t), ..*b }).collect();
            let then: Vec<Limb> = self.limbs.iter().zip(&limbs).map(|(a, b)| Limb { a: a.a.lerp(b.a, t - 1.0 / steps as f32), b: a.b.lerp(b.b, t - 1.0 / steps as f32), ..*b }).collect();
            // (a ball round each part of her: further off than that, a bead has nothing to do with it)
            let balls: Vec<(Vec3, f32, f32)> = now.iter().map(|l| ((l.a + l.b) * 0.5, (l.a - l.b).length() * 0.5 + 0.001, l.ra.max(l.rb))).collect();
            for s in &mut self.strands {
                let keep = (-(s.air + 7.0 * s.comb) * h).exp();
                let calm = (-CALM * (1.0 - s.comb) * h).exp();
                let (mut from, mut r) = (mv(s.beads[0].node), turn);
                let mut home = from;
                // each piece pulls on the one above just as hard as it's pulled itself: without that, a lock
                // would gain speed from nowhere and quiver
                for i in 0..s.beads.len() {
                    s.beads[i].back = s.beads.get(i + 1).map_or(Vec3::ZERO, |b| b.tug * (-0.9 * pace * pace));
                }
                for b in &mut s.beads {
                    let styled = r * b.turn;
                    let way = styled * b.axis;
                    let v = (b.p - b.prev) * (keep * pace);
                    let v = along_with + ((v - along_with) * calm).clamp_length_max(QUICKEST * h);
                    // the last little movement dies away instead of trembling on
                    let v = v * (1.0 - 1.7 * h * h / v.length().max(1e-7)).max(0.0);
                    let v = v + b.back;
                    home += facing * (b.styled * b.len);
                    let force = (from + way * b.len - b.p) * b.hold + facing * b.pull + (home - b.p).clamp_length_max(0.25) * (70.0 * s.comb);
                    b.speed = v.length() + 1e-5;
                    b.prev = b.p;
                    b.p += v + force * (h * h);
                    // the next piece's style starts from where this one points
                    let to = (b.p - from).normalize_or(way);
                    r = Quat::from_rotation_arc(way, to) * styled;
                    from = b.p;
                }
            }
            pace = 1.0;
            for b in self.strands.iter_mut().flat_map(|s| &mut s.beads) {
                b.tug = Vec3::ZERO;
            }
            for round in 0..3 {
                for &(a, i, b, j, d) in &self.links {
                    let e = self.strands[b].beads[j].p - self.strands[a].beads[i].p;
                    let l = e.length().max(1e-5);
                    let want = l.clamp(d * 0.75, d * 1.35 + 0.004);
                    let fix = e * ((l - want) / l * 0.18);
                    self.strands[a].beads[i].p += fix;
                    self.strands[b].beads[j].p -= fix;
                    // (half of it is only a nudge into place, not a push)
                    self.strands[a].beads[i].prev += fix * 0.5;
                    self.strands[b].beads[j].prev -= fix * 0.5;
                }
                let mut bi = 0;
                for s in &mut self.strands {
                    let mut from = mv(s.beads[0].node);
                    for b in &mut s.beads {
                        for ((((l, from_limb), room), along), (mid, half, thick)) in now.iter().zip(&then).zip(&self.room[bi]).zip(&self.along[bi]).zip(&balls) {
                            let reach = half + (2.0 * (thick + room.max(0.0))).max(thick + b.len);
                            if (b.p - *mid).length_squared() > reach * reach {
                                continue;
                            }
                            // between two beads, too, hair keeps off her
                            if round == 0 && l.ra > 0.0 && (b.p - (l.a + l.b) * 0.5).length() < (l.a - l.b).length() * 0.5 + l.ra.max(l.rb) + b.len {
                                let (x, y) = crate::contact::between(from, b.p, l.a, l.b);
                                let t = (x - from).length() / b.len;
                                let (e, r) = (x - y, (l.near(y).1 + along) * (1.0 - s.comb));
                                let deep = r - e.length() - 0.003;
                                if t > 0.2 && t < 0.9 && r > 0.0 && deep > 0.0 {
                                    b.p += e.normalize_or(Vec3::Z) * (deep * 0.5 / t.max(0.4)).min(0.02);
                                    b.hit = true;
                                }
                            }
                            let (c, r) = l.near(b.p);
                            let (mut e, r) = (b.p - c, (r + room) * (1.0 - s.comb));
                            // it stays on the side of her that it was on, however fast it swings
                            let was = b.prev - c;
                            if s.comb == 0.0 && e.dot(was) < 0.0 && e.length_squared() < 4.0 * r * r && was.length_squared() > 0.25 * r * r && crate::contact::between(b.prev, b.p, l.a, l.b).0.distance_squared(c) < 0.25 * r * r {
                                e = was.normalize_or(Vec3::Z) * (r * 0.99);
                            }
                            if e.length_squared() < r * r && r > 0.0 {
                                let n = e.normalize_or(Vec3::Z);
                                b.p = c + n * r;
                                b.hit = true;
                                (b.off, b.with) = (n, (l.a + l.b - from_limb.a - from_limb.b) * 0.5);
                                // it drags a little over her clothes
                                if round == 2 {
                                    b.prev = b.prev.lerp(b.p, 0.12);
                                }
                            }
                        }
                        if let Some(y) = ground {
                            let y = y + s.thick * 0.6;
                            if b.p.y < y && b.p.z < front {
                                b.p.y = b.p.y.max((b.p.y + 0.06).min(y));
                                if round == 2 {
                                    b.prev = b.prev.lerp(b.p, 0.25);
                                }
                            }
                        }
                        // hair doesn't stretch
                        let to = from + (b.p - from).normalize_or(Vec3::NEG_Y) * b.len;
                        b.tug += to - b.p;
                        b.p = to;
                        from = b.p;
                        // pushed aside, not thrown: whatever it touches adds no speed
                        if round == 2 && b.hit {
                            let v = b.p - b.prev;
                            // (it lies against her: it doesn't bounce off)
                            let away = (v - b.with).dot(b.off).max(0.0);
                            b.prev = b.p - (v - b.off * away).clamp_length_max(b.speed.max(b.with.length()));
                            (b.off, b.with) = (Vec3::ZERO, Vec3::ZERO);
                            b.hit = false;
                        }
                        bi += 1;
                    }
                }
            }
        }
        self.head_now = head;
        self.limbs = limbs;
        self.yaw = yaw;
        for s in &self.strands {
            let (mut parent, mut r) = (head, r1);
            for b in &s.beads {
                let w = parent.transform_point3(m.nodes[b.node].t);
                let styled = r * b.turn;
                let now = (Quat::from_rotation_arc((styled * b.axis).normalize(), (b.p - w).normalize_or(styled * b.axis)) * styled).normalize();
                local_r[b.node] = (r.inverse() * now).normalize();
                world[b.node] = Mat4::from_rotation_translation(now, w);
                parent = world[b.node];
                r = now;
            }
            if let Some(b) = s.beads.last() {
                for &c in &m.nodes[b.node].children {
                    world[c] = parent * Mat4::from_rotation_translation(m.nodes[c].r, m.nodes[c].t);
                }
            }
        }
    }

    /// How far each lock's tip is from where it was styled to hang (turning only with the way she faces).
    #[cfg(test)]
    pub fn mess(&self, m: &Model, head: &Mat4) -> Vec<f32> {
        self.strands
            .iter()
            .map(|s| {
                let mut q = head.transform_point3(m.nodes[s.beads[0].node].t);
                for b in &s.beads {
                    q += self.yaw * (b.styled * b.len);
                }
                (s.beads.last().unwrap().p - q).length()
            })
            .collect()
    }

    /// How many locks are being drawn back into place.
    #[cfg(test)]
    pub fn combed(&self) -> Vec<usize> {
        (0..self.strands.len()).filter(|&i| self.strands[i].comb > 0.0).collect()
    }

    #[cfg(test)]
    pub fn worst(&self, m: &Model, head: &Mat4) -> String {
        let (i, d) = self.mess(m, head).into_iter().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        let s = &self.strands[i];
        let b = s.beads.last().unwrap();
        let near = self.limbs.iter().zip(&self.parts).map(|(l, p)| ((l.near(b.p).0 - b.p).length() - l.near(b.p).1, m.nodes[p.node].name.clone())).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        format!("lock {i} off {d:.2} astray {:.2} comb {:.2} tip {:.2?} head {:.2?} near {near:.3?}", s.astray, s.comb, b.p, head.w_axis.truncate())
    }

    /// (fastest bead in m/s over `dt`, deepest inside her body), for the tests
    #[cfg(test)]
    pub fn check(&self, dt: f32) -> (f32, f32) {
        let (mut fast, mut deep, mut i) = (0.0f32, 0.0f32, 0);
        for (b, comb) in self.strands.iter().flat_map(|s| s.beads.iter().map(|b| (b, s.comb))) {
            fast = fast.max((b.p - b.prev).length() / dt.min(STEP));
            for (l, room) in self.limbs.iter().zip(&self.room[i]) {
                let (c, r) = l.near(b.p);
                deep = deep.max((r + room) * (1.0 - comb) - (b.p - c).length());
            }
            i += 1;
        }
        (fast, deep)
    }
}

/// Her body as a few rounded parts, measured from what she's wearing: slices of her trunk, her arms and
/// her head.
fn body(m: &Model, world: &[Mat4], head: usize, of_hair: &[bool]) -> Vec<Part> {
    let bones: HashMap<usize, &str> = m.humanoid.iter().map(|(k, v)| (*v, k.as_str())).collect();
    let mut by: HashMap<&str, Vec<Vec3>> = HashMap::new();
    let inv = |n: usize, p: Vec3| world[n].inverse().transform_point3(p);
    for p in m.prims.iter().filter(|p| p.skin < m.skins.len() && !crate::pethand::is_hand(p)) {
        for v in 0..p.positions.len() {
            let (w, j) = p.weights[v].iter().zip(&p.joints[v]).fold((0.0f32, 0usize), |a, (w, j)| if *w > a.0 { (*w, *j as usize) } else { a });
            let mut n = Some(j);
            while let Some(i) = n {
                if of_hair[i] || w < 0.4 || m.nodes[i].name.starts_with("Ear") || crate::hat::is_hat(&m.nodes[i].name) || m.cloth.as_ref().is_some_and(|c| c.moves(i)) {
                    break;
                }
                if let Some(b) = bones.get(&i) {
                    by.entry(b).or_default().push(p.positions[v]);
                    break;
                }
                n = m.nodes[i].parent;
            }
        }
    }
    let share = |mut v: Vec<f32>, q: f32| {
        v.sort_by(f32::total_cmp);
        v[((v.len() - 1) as f32 * q) as usize]
    };
    let mut parts = Vec::new();
    let trunk: Vec<(usize, Vec3)> = ["hips", "spine", "chest", "upperChest", "leftShoulder", "rightShoulder"].iter().filter_map(|b| Some((*m.humanoid.get(*b)?, by.get(b)?))).flat_map(|(n, v)| v.iter().map(move |p| (n, *p))).collect();
    if let (Some(&hips), Some(&neck)) = (m.humanoid.get("hips"), m.humanoid.get("neck")) {
        let (y0, y1) = (world[hips].w_axis.y - 0.04, world[neck].w_axis.y - 0.01);
        let n = ((y1 - y0) / 0.055).ceil().max(1.0) as usize;
        for k in 0..n {
            let y = y0 + (y1 - y0) * (k as f32 + 0.5) / n as f32;
            let band: Vec<&(usize, Vec3)> = trunk.iter().filter(|(_, p)| (p.y - y).abs() < 0.032).collect();
            if band.len() < 12 {
                continue;
            }
            let wide = share(band.iter().map(|(_, p)| p.x.abs()).collect(), 0.94).min(0.19);
            let core: Vec<f32> = band.iter().filter(|(_, p)| p.x.abs() < wide * 0.8).map(|(_, p)| p.z).collect();
            if core.len() < 6 {
                continue;
            }
            let (z0, z1) = (share(core.clone(), 0.04), share(core, 0.96));
            let r = ((z1 - z0) * 0.5).clamp(0.03, 0.16);
            let x = (wide - r).max(0.01);
            let mut count: HashMap<usize, usize> = HashMap::new();
            band.iter().for_each(|(n, _)| *count.entry(*n).or_default() += 1);
            let node = count.into_iter().filter(|(n, _)| !bones[n].contains("Shoulder")).max_by_key(|(n, c)| (*c, *n)).map_or(neck, |c| c.0);
            let z = (z0 + z1) * 0.5;
            parts.push(Part { node, a: inv(node, Vec3::new(-x, y, z)), ra: r, b: inv(node, Vec3::new(x, y, z)), rb: r, arm: false });
        }
    }
    let mut limb = |bone: &str, end: &str, q: f32| {
        let (Some(&n), Some(&e), Some(v)) = (m.humanoid.get(bone), m.humanoid.get(end), by.get(bone)) else { return };
        let (a, b) = (world[n].w_axis.truncate(), world[e].w_axis.truncate());
        let ab = b - a;
        let off = |lo: f32, hi: f32| {
            let d: Vec<f32> = v.iter().map(|p| ((*p - a).dot(ab) / ab.length_squared(), *p)).filter(|(t, _)| *t > lo && *t < hi).map(|(t, p)| (p - a - ab * t).length()).collect();
            if d.len() < 8 { 0.05 } else { share(d, q) }
        };
        parts.push(Part { node: n, a: inv(n, a), ra: off(-0.1, 0.4), b: inv(n, b), rb: off(0.6, 1.05), arm: bone.contains("Arm") });
    };
    limb("neck", "head", 0.7);
    for s in ["left", "right"] {
        limb(&format!("{s}UpperArm"), &format!("{s}LowerArm"), 0.8);
    }
    if let Some(v) = by.get("head").filter(|v| v.len() > 50) {
        let top = v.iter().map(|p| p.y).fold(f32::MIN, f32::max);
        let up: Vec<&Vec3> = v.iter().filter(|p| p.y > top - 0.13).collect();
        let r = share(up.iter().map(|p| p.x.abs()).collect(), 0.96).clamp(0.05, 0.14);
        let z = |v: Vec<f32>| (share(v.clone(), 0.03) + share(v, 0.97)) * 0.5;
        let zu = z(up.iter().map(|p| p.z).collect());
        let low = world[head].w_axis.y + 0.045;
        parts.push(Part { node: head, a: inv(head, Vec3::new(0.0, top - r, zu)), ra: r, b: inv(head, Vec3::new(0.0, low, zu)), rb: r * 0.78, arm: false });
    }
    parts
}

#[cfg(test)]
mod tests {
    use crate::{anim, rig::Rig};
    use glam::{Mat4, Quat, Vec3};

    fn worn() -> Option<crate::model::Model> {
        crate::model::load(&std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into())).ok()
    }

    /// Standing still, hair hangs as it was styled, and comes to rest. After a sudden sideways jolt it
    /// swings, stays out of her body, and settles again. At any frame rate.
    /// A heavy braid hangs down from the nape when she's upside down: none of it stands up along her back.
    #[test]
    fn braid_falls_when_she_is_upside_down() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or_default();
        let Ok(m) = crate::model::load(&path) else { return };
        let roots: Vec<usize> = m.springs.iter().filter(|g| g.root.is_some()).flat_map(|g| g.roots.iter().copied()).collect();
        if roots.is_empty() {
            return;
        }
        let mut rig = crate::rig::Rig::new(&m);
        let met = crate::anim::metrics(&m, &rig);
        let fps = 60.0;
        for k in 0..(6.0 * fps) as usize {
            let t = k as f32 / fps;
            let p = crate::anim::idle(t, (0.0, 0.0));
            rig.reset_pose(&m);
            crate::anim::apply(&m, &mut rig, &p);
            // (turned over sideways within a second)
            let over = Quat::from_rotation_z(std::f32::consts::PI * (t - 1.0).clamp(0.0, 1.0));
            rig.root = Mat4::from_translation(Vec3::Y * 3.0) * Mat4::from_quat(over) * crate::anim::place_standing(&m, p.offset, 10.0, Quat::IDENTITY, p.body, met.hips_h);
            rig.update_world(&m);
            if k == 0 {
                rig.reset_springs();
            }
            rig.simulate_springs(&m, 1.0 / fps);
        }
        for &root in &roots {
            let mut n = root;
            let mut leans = Vec::new();
            while let Some(&c) = m.nodes[n].children.first() {
                leans.push((rig.pos(c) - rig.pos(n)).angle_between(Vec3::NEG_Y).to_degrees());
                n = c;
            }
            println!("upside down, {} leans from straight down by {leans:.0?} degrees", m.nodes[root].name);
            assert!(leans.iter().all(|a| *a < 45.0), "her braid stands up: {leans:.0?}");
        }
    }

    #[test]
    fn hair_hangs_swings_and_settles() {
        let Some(m) = worn() else { return };
        if Rig::new(&m).hair.is_none() {
            return; // (nothing on this one's head hangs)
        }
        for fps in [240.0f32, 165.0, 144.0, 60.0, 20.0] {
            let mut rig = Rig::new(&m);
            let met = anim::metrics(&m, &rig);
            let tips = |r: &Rig| -> Vec<Vec3> { r.hair.as_ref().unwrap().strands.iter().map(|s| s.beads.last().unwrap().p).collect() };
            let (mut start, mut swing, mut deep) = (Vec::new(), 0.0f32, 0.0f32);
            let mut x = 0.0;
            let mut fast = 0.0;
            for k in 0..(9.0 * fps) as usize {
                let t = k as f32 / fps;
                if (3.0..3.4).contains(&t) {
                    x += 2.5 / fps;
                }
                rig.reset_pose(&m);
                anim::apply(&m, &mut rig, &anim::idle(0.0, (0.0, 0.0)));
                rig.root = anim::place_standing(&m, Vec3::new(x, 0.0, 0.0), 0.0, Quat::IDENTITY, Quat::IDENTITY, met.hips_h);
                rig.update_world(&m);
                if k == 0 {
                    rig.reset_springs();
                    start = tips(&rig);
                    rig.simulate_springs(&m, 1e-4);
                    start = if start.is_empty() { start } else { tips(&rig) };
                    continue;
                }
                rig.simulate_springs(&m, 1.0 / fps);
                let (f, d) = rig.hair.as_ref().unwrap().check(1.0 / fps);
                fast = f;
                let off = tips(&rig).iter().zip(&start).map(|(a, b)| (*a - *b - Vec3::X * x).length()).fold(0.0, f32::max);
                if t > 2.0 && t < 3.0 {
                    let w = tips(&rig).iter().zip(&start).map(|(a, b)| (*a - *b)).enumerate().max_by(|a, b| a.1.length().total_cmp(&b.1.length())).unwrap();
                    assert!(off < 0.12, "hair sagged {off:.3} m out of its style: {w:?} at {t}");
                }
                if t >= 3.0 {
                    swing = swing.max(off);
                    deep = deep.max(d);
                }
            }
            // short hair hardly bends at rest: its curls are as they were drawn
            let kink = rig.hair.as_ref().unwrap().strands.iter().filter(|s| s.beads.iter().map(|b| b.len).sum::<f32>() < 0.2).flat_map(|s| s.beads.iter().map(|b| rig.local_r[b.node].angle_between(b.turn).to_degrees())).fold(0.0, f32::max);
            if std::env::var_os("MEDEA_TEST_VERBOSE").is_some() {
                let h = rig.hair.as_ref().unwrap();
                let mut i = 0;
                for (si, s) in h.strands.iter().enumerate() {
                    let l: f32 = s.beads.iter().map(|b| b.len).sum();
                    for (bi, b) in s.beads.iter().enumerate() {
                        let a = rig.local_r[b.node].angle_between(b.turn).to_degrees();
                        if l < 0.2 {
                            println!("strand {si} ({l:.3} m) bead {bi} len {:.3} bent {a:.0} hold {:.0} pull {:.1?} at {:.3?} room {:.3?}", b.len, b.hold, b.pull, b.p, h.room[i]);
                        }
                        i += 1;
                    }
                }
            }
            println!("fringe bent by at most {kink:.1} degrees");
            println!("at {fps} fps: swung {swing:.2} m, at most {:.1} mm into her, still moving {:.1} mm/s", deep * 1000.0, fast * 1000.0);
            assert!(swing > 0.08 && deep < 0.02 && fast < 0.055, "swing {swing} deep {deep} speed {fast}");
        }
    }

    /// Leaning in from the side of the screen is the quickest her head moves: long hair trails behind and
    /// swings, but it never flies up over her head.
    #[test]
    fn hair_stays_down_when_she_leans_in() {
        let Some(m) = worn() else { return };
        if Rig::new(&m).hair.is_none() {
            return; // (nothing on this one's head hangs)
        }
        for fps in [240.0f32, 165.0, 144.0, 60.0, 30.0, 12.0, 6.0] {
            for dir in [-1.0f32, 1.0] {
                let mut rig = Rig::new(&m);
                let met = anim::metrics(&m, &rig);
                let (head, hips) = (m.humanoid["head"], m.humanoid["hips"]);
                let (mut high, mut when) = (f32::MIN, 0.0);
                let mut prev = Vec3::ZERO;
                for k in 0..(3.6 * fps) as usize {
                    let t = k as f32 / fps;
                    let (pose, lean, _) = anim::side_peek(t, t, dir, (0.0, 0.0));
                    rig.reset_pose(&m);
                    anim::apply(&m, &mut rig, &pose);
                    rig.root = anim::place_standing(&m, Vec3::new(4.0, 0.0, 0.0), 0.0, lean, Quat::IDENTITY, met.hips_h);
                    rig.update_world(&m);
                    if k == 0 {
                        // (she's just been put there, metres from where she was: as the app does it)
                        prev = rig.pos(hips) + Vec3::new(3.0 * dir, -1.0, 0.0);
                        rig.reset_springs();
                    }
                    let now = rig.pos(hips);
                    rig.carry_springs(now - prev, 0.6, 1.0 / fps);
                    prev = now;
                    rig.simulate_springs(&m, 1.0 / fps);
                    let up = rig.hair.as_ref().unwrap().strands.iter().filter(|s| s.beads.iter().map(|b| b.len).sum::<f32>() > 0.3).map(|s| s.beads.last().unwrap().p.y).fold(f32::MIN, f32::max) - rig.pos(head).y;
                    if up > high {
                        (high, when) = (up, t);
                    }
                }
                println!("{fps} fps, side {dir}: ends of her long hair at most {high:.2} m above her neck, at {when:.2} s");
                assert!(high < 0.16, "her hair flew up: {high:.2} m above her neck at {when:.2} s, {fps} fps");
            }
        }
    }
}
