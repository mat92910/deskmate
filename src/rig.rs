//! Skeleton evaluation, skinning on the processor where that's needed, morph targets and VRM spring-bone physics.

use crate::cloth::Cloth;
use crate::hair::{self, Hair};
use crate::hat::Hat;
use crate::model::Model;
use crate::tail::{self, Tail};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct GpuVertex {
    pub pos: [f32; 3],
    pub nrm: [f32; 3],
    pub uv: [f32; 2],
    /// how much open sky reaches this point (1 = all of it, 0 = deep in a crease)
    pub ao: f32,
}

pub struct Rig {
    pub order: Vec<usize>,
    pub local_r: Vec<Quat>,
    pub local_t: Vec<Vec3>,
    pub world: Vec<Mat4>,
    pub root: Mat4,
    /// per glTF mesh, per morph target weight
    pub morph: HashMap<usize, Vec<f32>>,
    ibm: Vec<Vec<(usize, Mat4)>>,
    /// per skin, per node: from where a point was modelled to where it is now
    pub palette: Vec<Vec<Mat4>>,
    /// points worked out on the processor, for the parts marked in `cpu`; the graphics card does the rest
    pub verts: Vec<Vec<GpuVertex>>,
    pub cpu: Vec<bool>,
    /// goes up with every new pose
    pub stamp: u64,
    /// which parts have something on her head (hair, ears, face), and which is the petting hand
    on_head: Vec<bool>,
    hand: Option<usize>,
    /// a thin, even scattering of her points, and where they are now
    sparse: Vec<Sparse>,
    pub spots: Vec<Vec3>,
    springs: Vec<SpringChain>,
    pub spring_enabled: bool,
    glide: Glide,
    /// time that has passed since the springs' last step (s), when frames are shorter than a step
    spring_t: f32,
    /// how long frames usually are (s; 0: not known yet), and whether that's shorter than those steps
    usual: f32,
    between: bool,
    pub(crate) cloth: Option<Cloth>,
    pub(crate) hair: Option<Hair>,
    pub(crate) tail: Option<Tail>,
    pub(crate) hat: Option<Hat>,
    /// how hard she wags it, and how much she's being petted (which makes her wag it too)
    pub wag: f32,
    petted: f32,
    /// her ears' joints, [left, right][base, tip], and how each is turned from where it was sculpted
    ears: [[Option<usize>; 2]; 2],
    bent: HashMap<usize, Quat>,
    /// how fast she's going, evened out (m/s)
    pace: Vec3,
    lead: Vec3,
    /// she's just been put somewhere new: the way there wasn't a movement
    placed: bool,
    /// height of what she's standing, sitting or lying on, for her clothes to rest on
    pub ground: Option<f32>,
    /// his sword and shield: (bone, the hand that takes it), and how far each is in that hand, and how
    held: [Option<(usize, usize)>; 2],
    pub gear: [(f32, Vec3, Quat); 2],
}

struct Sparse {
    pos: Vec3,
    joints: [u32; 4],
    weights: [f32; 4],
    skin: u32,
}

/// One point for every cube this wide (metres).
const APART: f32 = 0.010;

fn scatter(m: &Model) -> Vec<Sparse> {
    let mut taken = std::collections::HashSet::new();
    let mut out = Vec::new();
    for p in m.prims.iter().filter(|p| !crate::pethand::is_hand(p)) {
        for (v, pos) in p.positions.iter().enumerate() {
            if taken.insert((*pos / APART).round().as_ivec3()) {
                out.push(Sparse { pos: *pos, joints: p.joints[v], weights: p.weights[v], skin: p.skin as u32 });
            }
        }
    }
    out
}

/// Her clothes between two of their steps, for frames shorter than a step.
#[derive(Default)]
struct Glide {
    /// (what it hangs on, bone), and how each lay against that after the last two steps
    nodes: Vec<(usize, usize)>,
    from: Vec<Mat4>,
    to: Vec<Mat4>,
    /// time since the last step (s)
    t: f32,
    ready: bool,
    /// frames are short enough to need this
    on: bool,
}

struct SpringJoint {
    node: usize,
    axis: Vec3,
    length: f32,
    prev: Vec3,
    cur: Vec3,
    /// how it was turned against its parent after the last two steps
    turn: [Quat; 2],
}

struct SpringChain {
    group: usize,
    /// her chest: it swings as this app does it, the same on every avatar (see `BOUNCE`)
    chest: bool,
    joints: Vec<SpringJoint>,
    /// how calm what it hangs from is, 0..1, and where that was (see `SpringGroup::hold`)
    calm: f32,
    was: Option<Vec3>,
}

/// How her chest moves: how quickly it swings (radians a second: a little quicker than her steps, so that they
/// keep it going), how much of that is lost in a 1/60 s, and the furthest it turns (radians).
const BOUNCE: (f32, f32, f32) = (14.0, 0.085, 0.34);

/// Does this bone move her chest?
fn is_chest(name: &str) -> bool {
    name.contains("Bust")
}

impl Rig {
    pub fn new(m: &Model) -> Self {
        let n = m.nodes.len();
        let ibm = m
            .skins
            .iter()
            .map(|s| s.joints.iter().copied().zip(s.inverse_bind.iter().copied()).collect())
            .collect();
        let sparse = scatter(m);
        let mut rig = Rig {
            order: m.order(),
            local_r: m.nodes.iter().map(|n| n.r).collect(),
            local_t: m.nodes.iter().map(|n| n.t).collect(),
            world: vec![Mat4::IDENTITY; n],
            root: Mat4::IDENTITY,
            morph: HashMap::new(),
            ibm,
            palette: vec![vec![Mat4::IDENTITY; n]; m.skins.len()],
            verts: vec![Vec::new(); m.prims.len()],
            cpu: vec![false; m.prims.len()],
            stamp: 0,
            on_head: crate::pethand::on_head(m),
            hand: m.prims.iter().position(crate::pethand::is_hand),
            spots: vec![Vec3::ZERO; sparse.len()],
            sparse,
            springs: Vec::new(),
            spring_enabled: true,
            glide: Glide::default(),
            spring_t: 0.0,
            usual: 0.0,
            between: false,
            cloth: None,
            hair: None,
            tail: None,
            hat: None,
            wag: 0.0,
            petted: 0.0,
            ears: [["EarL_1", "EarL_2"], ["EarR_1", "EarR_2"]].map(|e| e.map(|n| m.nodes.iter().position(|x| x.name == n))),
            bent: HashMap::new(),
            pace: Vec3::ZERO,
            lead: Vec3::ZERO,
            placed: true,
            ground: None,
            held: [("Sword", "rightHand"), ("Shield", "leftHand")].map(|(n, h)| Some((m.node(n)?, *m.humanoid.get(h)?))),
            gear: [(0.0, Vec3::ZERO, Quat::IDENTITY); 2],
        };
        rig.update_world(m);
        rig.cloth = m.cloth.as_ref().map(|d| Cloth::new(m, d, &rig.world));
        rig.hair = Hair::new(m, &rig.world);
        rig.tail = Tail::new(m, &rig.world);
        rig.hat = Hat::new(m, &rig.world);
        rig.build_springs(m);
        let hips = m.humanoid["hips"];
        rig.glide.nodes = m.cloth.iter().flat_map(|c| c.bones()).map(|n| (hips, n)).collect();
        rig
    }

    pub fn reset_pose(&mut self, m: &Model) {
        for (i, n) in m.nodes.iter().enumerate() {
            self.local_r[i] = n.r;
            self.local_t[i] = n.t;
        }
    }

    pub fn update_world(&mut self, m: &Model) {
        for &i in &self.order {
            let local = Mat4::from_scale_rotation_translation(m.nodes[i].s, self.local_r[i], self.local_t[i]);
            self.world[i] = match m.nodes[i].parent {
                Some(p) => self.world[p] * local,
                None => self.root * local,
            };
        }
        for (held, (w, pos, rot)) in self.held.into_iter().zip(self.gear) {
            let (Some((n, hand)), true) = (held, w > 0.0) else { continue };
            let (s, q0, t0) = self.world[n].to_scale_rotation_translation();
            let (_, mut q1, t1) = (self.world[hand] * Mat4::from_rotation_translation(rot, pos)).to_scale_rotation_translation();
            // (it's the same from both sides: whichever way round is nearer)
            let turned = q1 * Quat::from_rotation_y(std::f32::consts::PI);
            if self.held[0] == held && turned.dot(q0).abs() > q1.dot(q0).abs() {
                q1 = turned;
            }
            self.world[n] = Mat4::from_scale_rotation_translation(s, q0.slerp(q1, w), t0.lerp(t1, w));
        }
    }

    fn update_subtree(&mut self, m: &Model, i: usize) {
        let mut stack = vec![i];
        while let Some(j) = stack.pop() {
            let local = Mat4::from_scale_rotation_translation(m.nodes[j].s, self.local_r[j], self.local_t[j]);
            self.world[j] = match m.nodes[j].parent {
                Some(p) => self.world[p] * local,
                None => self.root * local,
            };
            stack.extend(m.nodes[j].children.iter().copied());
        }
    }

    pub fn pos(&self, node: usize) -> Vec3 {
        self.world[node].w_axis.truncate()
    }

    // ---------- spring bones ----------
    fn build_springs(&mut self, m: &Model) {
        self.springs.clear();
        for (gi, g) in m.springs.iter().enumerate() {
            for &root in &g.roots {
                // (hung by the cloth solver instead; other programs swing these as ordinary springs)
                if (self.tail.is_some() && tail::is_tail(m, root)) || m.cloth.as_ref().is_some_and(|c| c.moves(root)) || (self.hair.is_some() && hair::is_hair(m, root) && m.nodes[root].parent == m.humanoid.get("head").copied()) {
                    continue;
                }
                // every descendant joint becomes a simulated joint, chains follow first children
                let mut stack = vec![root];
                while let Some(j) = stack.pop() {
                    let mut chain = SpringChain { group: gi, chest: is_chest(&m.nodes[j].name), joints: Vec::new(), calm: 1.0, was: None };
                    let mut cur = j;
                    loop {
                        let kids = &m.nodes[cur].children;
                        let (axis, len) = if let Some(&c) = kids.first() {
                            let t = m.nodes[c].t;
                            (t.normalize_or(Vec3::NEG_Y), t.length())
                        } else {
                            let t = m.nodes[cur].t;
                            (t.normalize_or(Vec3::NEG_Y), 0.07)
                        };
                        let head = self.pos(cur);
                        let tail = self.world[cur].transform_point3(axis * len);
                        chain.joints.push(SpringJoint { node: cur, axis, length: len.max(1e-4), prev: tail, cur: tail, turn: [m.nodes[cur].r; 2] });
                        for &k in kids.iter().skip(1) {
                            stack.push(k);
                        }
                        let _ = head;
                        match kids.first() {
                            Some(&c) => cur = c,
                            None => break,
                        }
                    }
                    self.springs.push(chain);
                }
            }
        }
    }

    pub fn reset_springs(&mut self) {
        self.pace = Vec3::ZERO;
        self.lead = Vec3::ZERO;
        self.placed = true;
        self.glide.ready = false;
        if let Some(c) = &mut self.cloth {
            c.reset();
        }
        if let Some(c) = &mut self.hair {
            c.reset();
        }
        if let Some(c) = &mut self.tail {
            c.reset();
        }
        if let Some(c) = &mut self.hat {
            c.reset();
        }
        for ch in &mut self.springs {
            (ch.calm, ch.was) = (1.0, None);
            for j in &mut ch.joints {
                let t = self.world[j.node].transform_point3(j.axis * j.length);
                j.prev = t;
                j.cur = t;
                j.turn = [self.local_r[j.node]; 2];
            }
        }
    }

    /// Carry the simulated tails along with the body by `follow` (0..1) of `delta`, so large
    /// body movements (sitting down, landing) don't fling the hair, while some swing remains.
    pub fn carry_springs(&mut self, delta: Vec3, follow: f32, dt: f32) {
        // what her hair and clothes feel is her movement without its stutter: a mouse reports now and then,
        // not with every frame, and frames come early and late
        if std::mem::take(&mut self.placed) {
            return;
        }
        let v = delta / dt.max(1e-3);
        let k = 1.0 - (-dt / 0.045).exp();
        self.lead = self.lead.lerp(v, k);
        self.pace = self.pace.lerp(self.lead, k);
        let d = delta - self.pace * dt * (1.0 - follow.clamp(0.0, 1.0));
        if let Some(c) = &mut self.cloth {
            c.carry(d);
        }
        if let Some(c) = &mut self.hair {
            c.carry(d);
        }
        if let Some(c) = &mut self.tail {
            c.carry(d);
        }
        if let Some(c) = &mut self.hat {
            c.carry(d);
        }
        for ch in &mut self.springs {
            for j in &mut ch.joints {
                j.prev += d;
                j.cur += d;
            }
        }
    }

    pub fn simulate_springs(&mut self, m: &Model, dt: f32) {
        if !self.spring_enabled {
            return;
        }
        // (first, so that the tip of her hat feels it hop)
        if let Some(c) = &mut self.hat {
            let n = c.step(m, &self.world, &mut self.local_r, &mut self.local_t, self.ground, self.petted, dt);
            self.update_subtree(m, n);
        }
        // collider spheres in world space
        let sphere_sets: Vec<Vec<(Vec3, f32)>> = m
            .colliders
            .iter()
            .map(|cg| cg.spheres.iter().map(|&(o, r)| (self.world[cg.node].transform_point3(o), r)).collect())
            .collect();
        let steps = ((dt / (1.0 / 60.0) - 0.125).ceil() as usize).clamp(1, 4);
        let h = dt / steps as f32;
        // a model's springs are made for 60 steps a second, so they keep to that however often she's drawn;
        // the frames between show them on their way from one step to the next
        // (which it is goes by how long frames usually are, not by one that's early or late)
        if dt >= 1.0 / 1000.0 {
            self.usual = if self.usual == 0.0 { dt } else { self.usual + (dt - self.usual) * 0.05 };
        }
        let often = |was: bool, rate: f32| self.usual > 0.0 && self.usual < if was { 1.04 } else { 0.96 } / rate;
        self.between = often(self.between, 80.0);
        self.glide.on = often(self.glide.on, 200.0);
        let between = self.between;
        let (steps, h) = if !between {
            self.spring_t = 0.0;
            (steps, h)
        } else {
            self.spring_t += dt;
            let due = (self.spring_t * 60.0 + 0.006).floor();
            self.spring_t = (self.spring_t - due / 60.0).max(0.0);
            ((due as usize).min(4), 1.0 / 60.0)
        };
        // (cloth that hangs in a shape of its own hangs in it as she stands, whichever way she faces)
        let upright = m.humanoid.get("hips").map_or(Quat::IDENTITY, |&n| self.world[n].to_scale_rotation_translation().1.normalize());
        let up = (((upright * Vec3::Y).y - 0.80) / 0.15).clamp(0.0, 1.0);
        for step in 0..steps {
            for ci in 0..self.springs.len() {
                let g = &m.springs[self.springs[ci].group];
                let chest = self.springs[ci].chest;
                let firm = if g.hold > 0.0 {
                    let top = self.pos(self.springs[ci].joints[0].node);
                    let ch = &mut self.springs[ci];
                    // (she's moved once for all of these steps)
                    if step == 0 {
                        let pace = ch.was.replace(top).map_or(0.0, |w| (top - w).length() / (steps as f32 * h));
                        ch.calm = crate::cloth::calmer(ch.calm, pace, steps as f32 * h);
                    }
                    ch.calm * ch.calm * (3.0 - 2.0 * ch.calm) * up
                } else {
                    0.0
                };
                // (a hand on her hat holds the top of it still)
                let held = if crate::hat::is_hat(&m.nodes[self.springs[ci].joints[0].node].name) { self.petted } else { 0.0 };
                for ji in 0..self.springs[ci].joints.len() {
                    let (node, axis, length, prev, cur) = {
                        let j = &self.springs[ci].joints[ji];
                        (j.node, j.axis, j.length, j.prev, j.cur)
                    };
                    let parent_rot = match m.nodes[node].parent {
                        Some(p) => self.world[p].to_scale_rotation_translation().1.normalize(),
                        None => Quat::IDENTITY,
                    };
                    let rest = self.bent.get(&node).map_or(m.nodes[node].r, |b| *b * m.nodes[node].r);
                    let head = self.pos(node);
                    let (stiffness, drag, gravity) = if chest { (BOUNCE.0 * BOUNCE.0 * length / 60.0, BOUNCE.1, 0.0) } else { (g.stiffness * (1.0 + 9.0 * held), g.drag + (0.75 - g.drag).max(0.0) * held, g.gravity_power) };
                    let drag = drag + (0.80 - drag).max(0.0) * firm;
                    let inertia = (cur - prev) * (1.0 - drag);
                    let stiff = parent_rot * rest * axis * (stiffness * h);
                    let stiff = match g.hang.get(&node) {
                        Some(d) if firm > 0.0 => stiff.lerp(upright * *d * (g.hold * h), firm),
                        _ => stiff,
                    };
                    let ext = g.gravity_dir * (gravity * h);
                    let mut next = cur + inertia + stiff + ext;
                    next = head + (next - head).normalize_or(axis) * length;
                    for &cgi in &g.collider_groups {
                        if let Some(set) = sphere_sets.get(cgi) {
                            for &(c, r) in set {
                                let rr = r + g.hit_radius;
                                let d = next - c;
                                if d.length_squared() < rr * rr {
                                    next = c + d.normalize_or(Vec3::Y) * rr;
                                    next = head + (next - head).normalize_or(axis) * length;
                                }
                            }
                        }
                    }
                    let from = (parent_rot * rest * axis).normalize_or(Vec3::NEG_Y);
                    let mut to = (next - head).normalize_or(from);
                    if chest {
                        // (it never swings far, however she's thrown about)
                        let far = from.angle_between(to);
                        to = Quat::IDENTITY.slerp(Quat::from_rotation_arc(from, to), BOUNCE.2 * (far / BOUNCE.2).tanh() / far.max(1e-6)) * from;
                        next = head + to * length;
                    }
                    let rot = Quat::from_rotation_arc(from, to);
                    let new_world = rot * parent_rot * rest;
                    self.local_r[node] = (parent_rot.inverse() * new_world).normalize();
                    self.update_subtree(m, node);
                    let j = &mut self.springs[ci].joints[ji];
                    j.prev = cur;
                    j.cur = next;
                    j.turn = [j.turn[1], self.local_r[node]];
                }
            }
        }
        if between {
            let k = (self.spring_t * 60.0).min(1.0);
            for ci in 0..self.springs.len() {
                for ji in 0..self.springs[ci].joints.len() {
                    let j = &self.springs[ci].joints[ji];
                    let node = j.node;
                    self.local_r[node] = j.turn[0].slerp(j.turn[1], k);
                    self.update_subtree(m, node);
                }
            }
        }
        if let Some(c) = &mut self.tail {
            c.step(m, &mut self.world, &mut self.local_r, self.ground, self.wag.max(self.petted), dt);
        }
        if let Some(c) = &mut self.hair {
            c.step(m, &mut self.world, &mut self.local_r, self.ground, dt);
        }
        // clothes lie best with steps not much shorter than 1/120 s, or they sink into what she sits on:
        // drawn more often, the frames between are on their way from one step to the next, too
        if !self.glide.on {
            self.glide.ready = false;
            self.step_cloth(m, dt);
            return;
        }
        const STEP: f32 = 1.0 / 120.0;
        self.glide.t += dt;
        let due = if self.glide.ready { (self.glide.t / STEP + 0.012).floor() } else { 1.0 };
        if due > 0.0 {
            self.glide.t = if self.glide.ready { (self.glide.t - due * STEP).max(0.0) } else { 0.0 };
            self.step_cloth(m, due * STEP);
            let world = &self.world;
            let now: Vec<Mat4> = self.glide.nodes.iter().map(|&(on, n)| world[on].inverse() * world[n]).collect();
            self.glide.from = if self.glide.ready { std::mem::take(&mut self.glide.to) } else { now.clone() };
            self.glide.to = now;
            self.glide.ready = true;
        }
        let k = (self.glide.t / STEP).min(1.0);
        for ((&(on, n), a), b) in self.glide.nodes.iter().zip(&self.glide.from).zip(&self.glide.to) {
            let ((s, qa, ta), (_, qb, tb)) = (a.to_scale_rotation_translation(), b.to_scale_rotation_translation());
            self.world[n] = self.world[on] * Mat4::from_scale_rotation_translation(s, qa.slerp(qb, k), ta.lerp(tb, k));
        }
    }

    fn step_cloth(&mut self, m: &Model, dt: f32) {
        if let (Some(c), Some(d)) = (&mut self.cloth, &m.cloth) {
            c.step(m, d, &mut self.world, self.ground, dt);
        }
    }

    /// Turn her ears, if she has any: (folded down 0..1, left flick, right flick), from `Ears::update`.
    pub fn set_ears(&mut self, (fold, left, right): (f32, f32, f32)) {
        self.petted = fold;
        if let Some(h) = &self.hat {
            self.bent.extend(h.fold(fold));
        }
        for (side, flick) in [left, right].into_iter().enumerate() {
            for j in 0..2 {
                if let Some(n) = self.ears[side][j] {
                    self.bent.insert(n, crate::ears::turn(side == 0, j, fold, flick));
                }
            }
        }
    }

    // ---------- skinning ----------
    /// Work out every point of her on the processor (for the tests, and to see what was clicked).
    pub fn skin(&mut self, m: &Model) {
        self.pose_palette();
        for pi in 0..m.prims.len() {
            self.skin_prim(m, pi);
        }
    }

    /// Get her ready to be drawn. The graphics card moves her points itself (see render.rs); here only
    /// a thin scattering of them is worked out, enough to know where on the screen she is. While she's
    /// being petted (`hand`) what's on her head is worked out here as well, for the glove to lie on and
    /// press down.
    pub fn prepare(&mut self, m: &Model, hand: bool) {
        self.pose_palette();
        self.cpu.fill(false);
        if hand {
            for pi in 0..m.prims.len() {
                if self.on_head[pi] {
                    self.skin_prim(m, pi);
                }
            }
        }
        let palette = &self.palette;
        for (s, at) in self.sparse.iter().zip(self.spots.iter_mut()) {
            let mut p = Vec3::ZERO;
            for k in 0..4 {
                if s.weights[k] > 0.0 {
                    p += palette[s.skin as usize][s.joints[k] as usize].transform_point3(s.pos) * s.weights[k];
                }
            }
            *at = p;
        }
    }

    /// The box round her, with the petting hand if it's there.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
        for &p in &self.spots {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        if let Some(h) = self.hand.filter(|&h| self.cpu[h]) {
            for v in self.verts[h].iter().step_by(4) {
                lo = lo.min(v.pos.into());
                hi = hi.max(v.pos.into());
            }
        }
        (lo, hi)
    }

    /// Let go of the points worked out here, once nothing needs them.
    pub fn forget(&mut self) {
        self.cpu.fill(false);
        self.verts.iter_mut().for_each(|v| *v = Vec::new());
    }

    fn pose_palette(&mut self) {
        self.stamp += 1;
        for (si, map) in self.ibm.iter().enumerate() {
            for &(node, ref ibm) in map {
                self.palette[si][node] = self.world[node] * *ibm;
            }
        }
    }

    /// Which shapes of a mesh's face are on, and how much.
    pub fn shapes(&self, mesh: usize) -> Vec<(usize, f32)> {
        self.morph.get(&mesh).map(|w| w.iter().enumerate().filter(|(_, &x)| x > 1e-3).map(|(i, &x)| (i, x)).collect()).unwrap_or_default()
    }

    fn skin_prim(&mut self, m: &Model, pi: usize) {
        let p = &m.prims[pi];
        let active = self.shapes(p.mesh);
        let pal = &self.palette[p.skin];
        let out = &mut self.verts[pi];
        out.resize(p.positions.len(), GpuVertex::default());
        self.cpu[pi] = true;
        let one = &|v: usize| {
            let (pos, nrm) = p.shaped(v, &active);
            let j = p.joints[v];
            let w = p.weights[v];
            let mut sp = Vec3::ZERO;
            let mut sn = Vec3::ZERO;
            for k in 0..4 {
                if w[k] > 0.0 {
                    let mm = &pal[j[k] as usize];
                    sp += mm.transform_point3(pos) * w[k];
                    sn += mm.transform_vector3(nrm) * w[k];
                }
            }
            GpuVertex { pos: sp.to_array(), nrm: sn.normalize_or(Vec3::Y).to_array(), uv: p.uvs[v].to_array(), ao: p.ao.get(v).copied().unwrap_or(1.0) }
        };
        // (a big part is shared out between a few cores)
        const SHARE: usize = 20_000;
        std::thread::scope(|s| {
            for (c, part) in out.chunks_mut(SHARE).enumerate() {
                let fill = move |part: &mut [GpuVertex]| part.iter_mut().enumerate().for_each(|(i, o)| *o = one(c * SHARE + i));
                if (c + 1) * SHARE < p.positions.len() {
                    s.spawn(move || fill(part));
                } else {
                    fill(part);
                }
            }
        });
    }

    /// Set expression weights by VRM blend-shape group index.
    pub fn set_expressions(&mut self, m: &Model, weights: &[(usize, f32)]) {
        for w in self.morph.values_mut() {
            w.iter_mut().for_each(|x| *x = 0.0);
        }
        for &(gi, wt) in weights {
            if wt <= 0.0 {
                continue;
            }
            if let Some(g) = m.blendshapes.get(gi) {
                for &(mesh, idx, bw) in &g.binds {
                    let n = m.prims.iter().filter(|p| p.mesh == mesh).map(|p| p.morph_pos.len()).max().unwrap_or(0);
                    let e = self.morph.entry(mesh).or_insert_with(|| vec![0.0; n]);
                    if idx < e.len() {
                        e[idx] = (e[idx] + bw * wt).min(1.0);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Her chest moves when she does: a little when she walks, more when she hops, and it's soon at rest.
    /// Only avatars with bones for it (named `..Bust..`); at any frame rate.
    #[test]
    fn chest_moves_a_little_and_settles() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or_default();
        let Ok(m) = crate::model::load(&path) else { return };
        let bones: Vec<usize> = (0..m.nodes.len()).filter(|&n| m.nodes[n].name.contains("Bust") && !m.nodes[n].children.is_empty()).collect();
        if bones.is_empty() {
            return;
        }
        for fps in [240.0f32, 60.0, 30.0] {
            let mut rig = Rig::new(&m);
            let met = crate::anim::metrics(&m, &rig);
            // (how far its end is from where it rests, as she stands, hops, stands and walks)
            let mut most = [0.0f32; 4];
            let mut rest: Vec<Vec3> = Vec::new();
            for k in 0..(9.0 * fps) as usize {
                let t = k as f32 / fps;
                let y = if (2.0..3.2).contains(&t) { ((t - 2.0) / 0.6 * std::f32::consts::PI).sin().abs() * 0.05 } else { 0.0 };
                rig.reset_pose(&m);
                let pose = if t < 6.0 { crate::anim::idle(0.0, (0.0, 0.0)) } else { crate::gait::steady(t - 6.0, 0.0, (0.0, 0.0), &met, false) };
                crate::anim::apply(&m, &mut rig, &pose);
                rig.root = crate::anim::place_standing(&m, Vec3::Y * y + pose.offset, 0.0, Quat::IDENTITY, pose.body, met.hips_h);
                rig.update_world(&m);
                if k == 0 {
                    rig.reset_springs();
                }
                rig.simulate_springs(&m, 1.0 / fps);
                let now: Vec<Vec3> = bones.iter().map(|&n| rig.world[m.nodes[n].parent.unwrap()].inverse().transform_point3(rig.pos(m.nodes[n].children[0]))).collect();
                if t < 1.9 {
                    rest = now;
                    continue;
                }
                let off = now.iter().zip(&rest).map(|(a, b)| (*a - *b).length()).fold(0.0, f32::max);
                let i = if t < 3.4 { 1 } else if t < 4.7 { continue } else if t < 6.0 { 0 } else if t > 6.5 { 3 } else { 2 };
                most[i] = most[i].max(off);
            }
            println!("{fps} fps: hopping {:.1} mm, walking {:.1} mm, standing still {:.2} mm", most[1] * 1000.0, most[3] * 1000.0, most[0] * 1000.0);
            assert!((0.006..0.035).contains(&most[1]) && (0.006..0.025).contains(&most[3]) && most[0] < 0.001, "her chest: {most:?}");
        }
    }

    /// Held upside down, her skirt or coat falls the other way; the right way up again, it's back as it was.
    #[test]
    fn clothes_fall_when_she_is_upside_down() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or_default();
        let Ok(m) = crate::model::load(&path) else { return };
        let Some(c) = &m.cloth else { return };
        let mut rig = Rig::new(&m);
        let met = crate::anim::metrics(&m, &rig);
        // (how far the lowest row of each loose piece hangs below where it's sewn on, as part of its length)
        let hangs = |rig: &Rig| -> Vec<f32> {
            c.panels.iter().filter(|p| !p.stiff).map(|p| {
                let of: Vec<f32> = (0..p.cols).filter_map(|k| {
                    let col: Vec<usize> = (0..p.rows).map(|r| p.nodes[r * p.cols + k]).filter(|n| *n != crate::cloth::NONE).collect();
                    let long: f32 = col.windows(2).map(|w| (rig.pos(w[0]) - rig.pos(w[1])).length()).sum();
                    (long > 0.12).then(|| (rig.pos(col[0]).y - rig.pos(*col.last().unwrap()).y) / long)
                }).collect();
                of.iter().sum::<f32>() / of.len().max(1) as f32
            }).collect()
        };
        let fps = 60.0;
        let mut seen = Vec::new();
        for k in 0..(11.0 * fps) as usize {
            let t = k as f32 / fps;
            let p = crate::anim::idle(t, (0.0, 0.0));
            rig.reset_pose(&m);
            crate::anim::apply(&m, &mut rig, &p);
            let over = Quat::from_rotation_z(std::f32::consts::PI * ((t - 1.0).clamp(0.0, 1.0) - (t - 6.0).clamp(0.0, 1.0)));
            rig.root = Mat4::from_translation(Vec3::Y * 3.0) * Mat4::from_quat(over) * crate::anim::place_standing(&m, p.offset, 10.0, Quat::IDENTITY, p.body, met.hips_h);
            rig.update_world(&m);
            if k == 0 {
                rig.reset_springs();
            }
            rig.simulate_springs(&m, 1.0 / fps);
            if k == (5.9 * fps) as usize || k == (10.9 * fps) as usize {
                seen.push(hangs(&rig));
            }
        }
        println!("how far down it hangs, 1 is straight: upside down {:.2?}, upright again {:.2?}", seen[0], seen[1]);
        assert!(seen.iter().flatten().all(|h| *h > 0.75), "it doesn't fall: {seen:.2?}");
    }

    /// Long clothes that hold their shape have it while she stands, flow when she's off, and go back to it
    /// without a jerk once she's stopped.
    #[test]
    fn long_clothes_hold_their_shape_and_flow() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or_default();
        let Ok(m) = crate::model::load(&path) else { return };
        let Some(p) = m.cloth.as_ref().and_then(|c| c.panels.iter().find(|p| p.hold > 0.0)) else { return };
        let hips = m.humanoid["hips"];
        let rest = m.rest_world();
        // the lower half of her skirt's tails, and the ends of what hangs from her sleeve
        let tails: Vec<usize> = (p.cols * p.rows / 2..p.nodes.len()).filter(|i| p.swept.contains(&(i % p.cols))).map(|i| p.nodes[i]).filter(|n| *n != crate::cloth::NONE).collect();
        let sleeve: Vec<usize> = m.springs.iter().filter(|g| g.hold > 0.0).flat_map(|g| g.hang.keys().copied()).collect();
        for fps in [30.0f32, 60.0, 144.0] {
            let mut rig = Rig::new(&m);
            let met = crate::anim::metrics(&m, &rig);
            let (mut x, mut pace) = (0.0f32, 0.0f32);
            let mut was: Vec<Vec3> = Vec::new();
            let mut v_was: Vec<Vec3> = Vec::new();
            // how far off its shape (on average, m) as she stands, goes and stands again, and the worst jerk on the way back
            let (mut off, mut n, mut jerk, mut back) = ([[0.0f32; 2]; 3], [0.0f32; 3], 0.0f32, None);
            for k in 0..(9.0 * fps) as usize {
                let t = k as f32 / fps;
                let to = if (3.0..5.0).contains(&t) { 1.1 } else { 0.0 };
                pace += (to - pace) * (1.0 - (-9.0 / fps).exp());
                let d = Vec3::X * pace / fps;
                x += d.x;
                let pose = crate::anim::idle(t, (0.0, 0.0));
                rig.reset_pose(&m);
                crate::anim::apply(&m, &mut rig, &pose);
                rig.ground = Some(0.0);
                rig.root = crate::anim::place_standing(&m, Vec3::X * x + pose.offset, 80.0, Quat::IDENTITY, pose.body, met.hips_h);
                rig.update_world(&m);
                if k == 0 {
                    rig.reset_springs();
                } else {
                    rig.carry_springs(d, 0.5, 1.0 / fps);
                }
                rig.simulate_springs(&m, 1.0 / fps);
                let (now, home) = (rig.world[hips].inverse(), rest[hips].inverse());
                let miss = |v: &[usize]| v.iter().map(|&i| (now.transform_point3(rig.pos(i)) - home.transform_point3(rest[i].w_axis.truncate())).length()).sum::<f32>() / v.len().max(1) as f32;
                // (the sleeve hangs from an arm that isn't where it was: by the way it points)
                let turn = now.to_scale_rotation_translation().1;
                let bend = m.springs.iter().flat_map(|g| &g.hang).map(|(&i, d)| turn.mul_vec3(rig.pos(m.nodes[i].children[0]) - rig.pos(i)).normalize_or_zero().angle_between(*d)).sum::<f32>() / sleeve.len().max(1) as f32;
                let phase = if (2.0..3.0).contains(&t) { 0 } else if (4.0..5.0).contains(&t) { 1 } else if t > 8.0 { 2 } else { 9 };
                if phase < 3 {
                    off[phase][0] += miss(&tails);
                    off[phase][1] += bend;
                    n[phase] += 1.0;
                }
                let at: Vec<Vec3> = tails.iter().chain(&sleeve).map(|&i| now.transform_point3(rig.pos(i))).collect();
                if !was.is_empty() {
                    let v: Vec<Vec3> = at.iter().zip(&was).map(|(a, b)| (*a - *b) * fps).collect();
                    if t > 5.6 && !v_was.is_empty() {
                        jerk = v.iter().map(|v| v.length()).fold(jerk, f32::max);
                        if back.is_none() && miss(&tails) < 0.04 {
                            back = Some(t - 5.0);
                        }
                    }
                    v_was = v;
                }
                was = at;
            }
            let a = |i: usize, j: usize| off[i][j] / n[i];
            println!("{fps} fps: skirt tails off their shape by {:.1} cm standing, {:.1} going, {:.1} standing again (back after {:.1} s, at most {jerk:.2} m/s); sleeve turned {:.0}, {:.0}, {:.0} degrees", a(0, 0) * 100.0, a(1, 0) * 100.0, a(2, 0) * 100.0, back.unwrap_or(9.0), a(0, 1).to_degrees(), a(1, 1).to_degrees(), a(2, 1).to_degrees());
            assert!(a(0, 0) < 0.035 && a(2, 0) < 0.035, "her skirt doesn't keep its shape");
            assert!(a(1, 0) > a(0, 0) * 1.8 && a(1, 0) > 0.04, "her skirt doesn't flow");
            assert!(a(0, 1) < 0.16 && a(2, 1) < 0.16 && a(1, 1) > 0.30, "her sleeve: {off:?}");
            assert!(jerk < 1.0, "it snaps back: {jerk:.2} m/s");
        }
    }

    /// Ears and other small springs swing as far, and settle as fast, at any frame rate.
    #[test]
    fn springs_swing_alike_at_any_frame_rate() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or_default();
        let Ok(m) = crate::model::load(&path) else { return };
        // where each spring's end is against where it rests, every 1/30 s after she's moved 8 cm
        let swing = |fps: usize| -> Vec<Vec<Vec3>> {
            let mut rig = Rig::new(&m);
            (rig.hair, rig.cloth, rig.tail) = (None, None, None);
            let mut rest = Vec::new();
            let mut out = Vec::new();
            for k in 0..fps * 4 {
                rig.reset_pose(&m);
                let x = (((k + 1) as f32 / fps as f32 - 2.0) / 0.1).clamp(0.0, 1.0) * 0.08;
                rig.root = Mat4::from_translation(Vec3::X * x);
                rig.update_world(&m);
                rig.simulate_springs(&m, 1.0 / fps as f32);
                let now: Vec<Vec3> = rig.springs.iter().flat_map(|c| &c.joints).map(|j| j.cur - Vec3::X * x).collect();
                if k + 1 == fps * 2 {
                    rest = now;
                } else if k + 1 > fps * 2 && (k + 1) % (fps / 30) == 0 {
                    out.push(now.iter().zip(&rest).map(|(a, b)| *a - *b).collect());
                }
            }
            out
        };
        let usual = swing(60);
        let most = usual.iter().flatten().map(|v| v.length()).fold(0.0, f32::max);
        for fps in [120, 240, 480] {
            let off = swing(fps).iter().flatten().zip(usual.iter().flatten()).map(|(a, b)| (*a - *b).length()).fold(0.0, f32::max);
            eprintln!("{} springs at {fps} fps: swing {:.1} mm, at most {:.1} mm unlike at 60", usual[0].len(), most * 1000.0, off * 1000.0);
            assert!(off < 0.003 + most * 0.05, "springs swing differently at {fps} fps: {off}");
        }
    }
}
