//! The hand that pets her head: a soft white glove with a padded cuff that comes down from above,
//! strokes over the top of her head with its fingers following the shape of it, then lifts away.
//! It's an extra primitive appended to the model, whose vertices are written each frame after
//! skinning. The glove itself is `assets/glove.bin`: one smooth mesh, jointed finger by finger.

use crate::anim;
use crate::model::{Blend, Cull, Material, Model, Primitive, Surface};
use crate::rig::{GpuVertex, Rig};
use glam::{Mat3, Quat, Vec3, Vec4};

fn smooth01(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Marks the hand's primitive (it belongs to no mesh of the model).
const HAND_MESH: usize = usize::MAX;

/// True for the primitive that makes up the petting hand.
pub fn is_hand(p: &Primitive) -> bool {
    p.mesh == HAND_MESH
}

/// One finger: its knuckle, two joints and tip, how thick it is at each, and the axes it bends
/// about (towards the palm) and spreads about.
#[derive(Clone, Copy, Default)]
struct Finger {
    joint: [Vec3; 4],
    flex: Vec3,
    spread: Vec3,
    r: [f32; 4],
}

/// The glove in its own frame (metres, for an adult-sized hand): fingers towards -x, palm down
/// (-y), wrist towards +x, thumb towards -z.
struct Glove {
    pos: Vec<Vec3>,
    nrm: Vec<Vec3>,
    ao: Vec<f32>,
    /// which finger each vertex belongs to (0 index .. 3 little, 4 thumb, 5 none)...
    who: Vec<u8>,
    /// ...and how far past each of that finger's three joints it lies, 0..1
    bend: Vec<[f32; 3]>,
    idx: Vec<u32>,
    fingers: [Finger; 5],
}

impl Glove {
    fn load() -> Self {
        Self::parse(include_bytes!("../assets/glove.bin"))
    }

    fn parse(b: &[u8]) -> Self {
        let u = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as usize;
        let f = |o: usize| f32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let i = |o: usize| i16::from_le_bytes([b[o], b[o + 1]]) as f32 / 32767.0;
        assert!(&b[..4] == b"GLV1");
        let (nv, nt) = (u(4), u(8));
        let mut o = 16;
        let mut fingers = [Finger::default(); 5];
        for g in fingers.iter_mut() {
            let v3 = |o: usize| Vec3::new(f(o), f(o + 4), f(o + 8));
            for k in 0..4 {
                g.joint[k] = v3(o + 12 * k);
                g.r[k] = f(o + 72 + 4 * k);
            }
            g.flex = v3(o + 48);
            g.spread = v3(o + 60);
            o += 88;
        }
        let v3 = |o: usize| Vec3::new(i(o), i(o + 2), i(o + 4));
        let pos = (0..nv).map(|k| v3(o + 6 * k) * 0.16).collect();
        o += 6 * nv;
        let nrm = (0..nv).map(|k| v3(o + 6 * k).normalize_or(Vec3::Y)).collect();
        o += 6 * nv;
        let ao = b[o..o + nv].iter().map(|a| *a as f32 / 255.0).collect();
        o += nv;
        let who = b[o..o + nv].to_vec();
        o += nv;
        let bend = b[o..o + 3 * nv].chunks(3).map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0]).collect();
        o += 3 * nv;
        o += o % 2;
        let idx = b[o..o + 6 * nt].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]]) as u32).collect();
        Glove { pos, nrm, ao, who, bend, idx, fingers }
    }
}

/// How the glove's fingers are held (radians): bend at each joint, and spread, finger by finger.
#[derive(Clone, Copy)]
struct Hold {
    bend: [[f32; 3]; 5],
    spread: [f32; 5],
}

/// Hanging loose, the way a relaxed hand does.
const LOOSE: Hold = Hold {
    bend: [[0.30, 0.35, 0.25], [0.34, 0.38, 0.27], [0.36, 0.38, 0.27], [0.36, 0.36, 0.25], [0.05, 0.10, 0.12]],
    spread: [0.07, 0.02, -0.03, -0.09, 0.0],
};

/// Add the hand's primitive (and its material) to the model. Call before creating the rig and the
/// renderer.
pub fn add_to_model(m: &mut Model) {
    let g = Glove::load();
    let scale = m.height / 1.35;
    let material = m.materials.len();
    m.materials.push(Material {
        name: "pet hand".into(),
        color: Vec4::ONE,
        shade_color: Vec3::ONE,
        tex: None,
        shade_tex: None,
        cutoff: 0.5,
        blend: Blend::Opaque,
        cull: Cull::Back,
        shade_shift: 0.0,
        shade_toony: 0.0,
        // a thin soft grey line, just enough to stand out against white windows
        outline_width: 0.0012 * scale,
        outline_color: Vec3::new(0.20, 0.22, 0.28),
        outline_lighting_mix: 1.0,
        surface: Surface::Glove,
        normal_tex: None,
        orm_tex: None,
        rim_color: Vec3::ZERO,
        rim_power: 1.0,
        render_queue: 2000,
    });
    let n = g.pos.len();
    m.prims.push(Primitive {
        mesh: HAND_MESH,
        positions: g.pos.iter().map(|p| *p * scale).collect(),
        normals: g.nrm,
        uvs: vec![glam::Vec2::ZERO; n],
        ao: g.ao,
        joints: vec![[0; 4]; n],
        weights: vec![[0.0; 4]; n],
        indices: g.idx,
        material,
        morph_pos: Vec::new(),
        morph_nrm: Vec::new(),
        skin: 0,
    });
}

/// How far her head (hair and ears included) reaches up towards the palm, over the area the glove
/// covers: a small height map in the glove's own frame.
struct Ground {
    h: Vec<f32>,
}

const CELL: f32 = 0.006;
const GX: (f32, usize) = (-0.150, 36);
const GZ: (f32, usize) = (-0.108, 32);
const NOTHING: f32 = -1.0;
/// ears longer than this fold down beside the hand rather than under it (m)
const TALL_EAR: f32 = 0.15;

impl Ground {
    fn new() -> Self {
        Ground { h: vec![NOTHING; GX.1 * GZ.1] }
    }

    fn cell(x: f32, z: f32) -> Option<(usize, usize)> {
        let (i, j) = (((x - GX.0) / CELL).floor(), ((z - GZ.0) / CELL).floor());
        (i >= 1.0 && j >= 1.0 && i < GX.1 as f32 - 1.0 && j < GZ.1 as f32 - 1.0).then_some((i as usize, j as usize))
    }

    fn add(&mut self, v: Vec3) {
        let Some((i, j)) = Self::cell(v.x, v.z) else { return };
        // (a strand has a vertex only every centimetre or so: fill in around each)
        for (di, dj, low) in [(1, 1, 0.0), (0, 1, 0.0015), (2, 1, 0.0015), (1, 0, 0.0015), (1, 2, 0.0015), (0, 0, 0.003), (0, 2, 0.003), (2, 0, 0.003), (2, 2, 0.003)] {
            let c = &mut self.h[(i + di - 1) * GZ.1 + j + dj - 1];
            *c = c.max(v.y - low);
        }
    }

    fn at(&self, x: f32, z: f32) -> f32 {
        Self::cell(x, z).map_or(NOTHING, |(i, j)| self.h[i * GZ.1 + j])
    }

    /// Between spikes the hand doesn't drop: it goes from one to the next.
    fn bridge(&mut self) {
        const R: usize = 5;
        let was = self.h.clone();
        for i in 0..GX.1 {
            for j in 0..GZ.1 {
                for a in i.saturating_sub(R)..(i + R + 1).min(GX.1) {
                    for b in j.saturating_sub(R)..(j + R + 1).min(GZ.1) {
                        let far = (a.abs_diff(i) as f32).hypot(b.abs_diff(j) as f32) * CELL;
                        self.h[i * GZ.1 + j] = self.h[i * GZ.1 + j].max(was[a * GZ.1 + b] - 0.45 * far);
                    }
                }
            }
        }
    }

    /// the highest point in a patch
    fn top(&self, x: (f32, f32), z: (f32, f32)) -> f32 {
        let mut m = NOTHING;
        for i in 0..GX.1 {
            for j in 0..GZ.1 {
                let (cx, cz) = (GX.0 + (i as f32 + 0.5) * CELL, GZ.0 + (j as f32 + 0.5) * CELL);
                if cx > x.0 && cx < x.1 && cz > z.0 && cz < z.1 {
                    m = m.max(self.h[i * GZ.1 + j]);
                }
            }
        }
        m
    }
}

impl Finger {
    /// where its joints are when it's bent and spread like this
    fn chain(&self, bend: [f32; 3], spread: f32) -> [Vec3; 4] {
        let mut out = self.joint;
        let mut q = Quat::from_axis_angle(self.spread, spread);
        for k in 0..3 {
            q *= Quat::from_axis_angle(self.flex, bend[k]);
            out[k + 1] = out[k] + q * (self.joint[k + 1] - self.joint[k]);
        }
        out
    }

    /// The most it can bend before it touches: joint by joint from the knuckle, so it lies along
    /// whatever is under it. `y` is how far the palm is held above the map's zero.
    fn rest_on(&self, g: &Ground, y: f32, spread: f32, least: [f32; 3], most: [f32; 3]) -> [f32; 3] {
        let mut bend = least;
        for k in 0..3 {
            for later in k + 1..3 {
                bend[later] = 0.0;
            }
            let clear = |b: f32| {
                let mut t = bend;
                t[k] = b;
                let c = self.chain(t, spread);
                [0.35, 0.7, 1.0].iter().all(|&f| {
                    let p = c[k].lerp(c[k + 1], f);
                    let r = self.r[k] + (self.r[k + 1] - self.r[k]) * f;
                    p.y + y - r * 0.86 >= g.at(p.x, p.z)
                })
            };
            let steps = 24;
            bend[k] = (0..=steps).map(|i| most[k] + (least[k] - most[k]) * i as f32 / steps as f32).find(|&b| clear(b)).unwrap_or(least[k]);
        }
        bend
    }
}

/// Her head and everything growing from it.
fn head_nodes(m: &Model) -> Vec<bool> {
    let mut in_head = vec![false; m.nodes.len()];
    let mut stack: Vec<usize> = m.humanoid.get("head").copied().into_iter().collect();
    while let Some(n) = stack.pop() {
        in_head[n] = true;
        stack.extend(m.nodes[n].children.iter().copied());
    }
    in_head
}

/// The node of her head that a point mostly goes with, if it does.
fn held_by(p: &Primitive, v: usize, in_head: &[bool]) -> Option<usize> {
    let (w, j) = p.weights[v].iter().zip(p.joints[v].iter()).fold((0.0f32, 0u32), |acc, (w, j)| if *w > acc.0 { (*w, *j) } else { acc });
    (w >= 0.5 && in_head.get(j as usize) == Some(&true)).then_some(j as usize)
}

/// Which parts of the model have something on her head.
pub fn on_head(m: &Model) -> Vec<bool> {
    let in_head = head_nodes(m);
    m.prims.iter().map(|p| !is_hand(p) && (0..p.positions.len()).any(|v| held_by(p, v, &in_head).is_some())).collect()
}

/// Places the hand each frame.
pub struct PetHand {
    /// her hair stands on end
    spiky: bool,
    glove: Glove,
    /// (primitive, vertex) of everything on her head (hair and ears included)
    head: Vec<(usize, usize)>,
    /// where all of that is this frame
    at: Vec<Vec3>,
    /// ...and of the head itself, for finding its middle
    skull: Vec<(usize, usize)>,
    scale: f32,
    /// her neck and head bones, for which way the top of her head faces
    neck: Option<usize>,
    head_node: Option<usize>,
    /// the top of her hat, if she wears one: that's where the hand goes
    hat: Option<usize>,
    /// what the glove is doing now (it eases towards what it should be doing)
    now: Option<Now>,
    /// how near it is (0 away .. 1 on her head), and how fast that's changing
    near: (f32, f32),
    ground: Ground,
    /// how far anything of her head stuck into the palm in the last frame, after it was pressed flat
    #[cfg(test)]
    pokes: f32,
}

#[derive(Clone, Copy)]
struct Now {
    /// distance the palm sits out from her head
    d: f32,
    /// ...and how fast that's changing
    dv: f32,
    /// how far below level the hand slopes (radians)
    down: f32,
    /// ...and how much further it's tipped while it's in the air
    lean: f32,
    /// 0 while it's coming or stroking, 1 once it's on its way out
    leaving: f32,
    /// how the wrist is turned (about each of the glove's axes, radians)
    wrist: Vec3,
    /// where the fingers are heading, and where they are
    aim: Hold,
    hold: Hold,
}

impl PetHand {
    pub fn new(m: &Model) -> Self {
        let head_node = m.humanoid.get("head").copied();
        let in_head = head_nodes(m);
        let (mut head, mut skull) = (Vec::new(), Vec::new());
        let long = |n: &str| m.node(n).map_or(0.0, |i| m.nodes[i].t.length());
        let tall = long("EarL_2") + long("EarL_end") > TALL_EAR;
        for (pi, p) in m.prims.iter().enumerate() {
            if is_hand(p) {
                continue;
            }
            for v in 0..p.positions.len() {
                // (a hat's brim and its hanging tip flap about: it's the top of it that the hand lies on)
                // (and ears as tall as a fox's fold down on either side of it)
                let loose = |n: &str| crate::hat::is_hat(n) && !["Hat", "HatTip_1", "HatTip_2"].contains(&n) || tall && n.starts_with("Ear");
                if let Some(j) = held_by(p, v, &in_head).filter(|&j| !loose(&m.nodes[j].name)) {
                    head.push((pi, v));
                    if Some(j) == head_node {
                        skull.push((pi, v));
                    }
                }
            }
        }
        // one point for every 8 mm of her face: its middle is the same however finely it's modelled
        let mut taken = std::collections::HashSet::new();
        skull.retain(|&(p, v): &(usize, usize)| taken.insert((m.prims[p].positions[v] / 0.008).round().as_ivec3()));
        PetHand { spiky: m.nodes.iter().any(|n| n.name.starts_with("Spike")), hat: m.node("Hat").and(m.node("HatTip_2")), glove: Glove::load(), at: Vec::with_capacity(head.len()), head, skull, scale: m.height / 1.35, now: None, near: (0.0, 0.0), ground: Ground::new(), #[cfg(test)] pokes: 0.0, neck: m.humanoid.get("neck").copied(), head_node }
    }

    /// Write the hand's vertices for this frame. `pet` is (time, length) of the petting, or None
    /// when nobody is petting her (the hand is then folded away to nothing).
    pub fn update(&mut self, m: &Model, rig: &mut Rig, pet: Option<(f32, f32)>, dt: f32) {
        let Some(hand) = m.prims.iter().position(is_hand) else { return };
        if pet.is_none() && !rig.cpu[hand] {
            // nobody's petting her, and it isn't being drawn
            self.now = None;
            self.near = (0.0, 0.0);
            return;
        }
        rig.verts[hand].resize(m.prims[hand].positions.len(), GpuVertex::default());
        rig.cpu[hand] = true;
        // middle of her head
        let (mut c, mut n) = (Vec3::ZERO, 0.0f32);
        for &(p, v) in self.skull.iter() {
            c += Vec3::from(rig.verts[p][v].pos);
            n += 1.0;
        }
        c /= n.max(1.0);
        let Some((t, len)) = pet else {
            self.now = None;
            self.near = (0.0, 0.0);
            for v in rig.verts[hand].iter_mut() {
                *v = GpuVertex { pos: c.to_array(), nrm: [0.0, 0.0, 1.0], uv: [0.0, 0.0], ao: 1.0 };
            }
            return;
        };
        // everything on her head, where it is now
        self.at.clear();
        self.at.extend(self.head.iter().map(|&(p, v)| Vec3::from(rig.verts[p][v].pos)));
        let s = self.scale;
        let (_, touch) = anim::pet_hand(t, len);
        // how far it has come: it has some weight, so when a second pat catches it on its way up it
        // slows and turns round
        let near = {
            let to = (t / anim::PET_IN).min((len - 0.12 - t) / (anim::PET_OUT - 0.12)).clamp(0.0, 1.0);
            self.near = anim::spring(self.near, to, 24.0, dt);
            self.near.0.clamp(0.0, 1.0)
        };
        let lift = anim::pet_lift(near);
        // it strokes from side to side in a long, flat figure of eight: the wrist leads and the
        // fingers trail
        let (stroke, going) = (anim::pet_stroke(t) * touch, anim::pet_going(t) * touch);
        let leaving = {
            let to = if len - t < anim::PET_OUT { 1.0 } else { 0.0 };
            let was = self.now.map_or(to, |n| n.leaving);
            was + (to - was) * (dt * 12.0).min(1.0)
        };
        let mix = |here: f32, off: f32| here + (off - here) * leaving;
        // coming down flat-handed with the fingers raised; leaving wrist first with the fingers
        // hanging
        let lean = mix(-0.16, 0.38) * lift;
        // it pops into being, a touch too big, and settles
        let grown = (near / 0.40).min(1.0);
        let size = smooth01(grown) + 0.10 * (grown * std::f32::consts::PI).sin().powi(2);
        // over the crown of her head: straight above the middle when she's upright, towards the
        // top of her head when she's lying down (so it doesn't land on her face)
        let up = match (self.neck, self.head_node) {
            (Some(nk), Some(hd)) => (rig.world[hd].w_axis.truncate() - rig.world[nk].w_axis.truncate()).normalize_or_zero(),
            _ => Vec3::Y,
        };
        // (measured from the joint her head turns on, a little to the front of it)
        let pivot = self.head_node.map_or(c, |h| rig.world[h].w_axis.truncate());
        // when she's lying down the hand turns with her head, most of the way
        let mut roll = Quat::from_rotation_z(((-up.x).atan2(up.y.max(0.0)) * 0.75).clamp(-0.95, 0.95));
        // (on a pointed hat it lies square to the point, or it would slide down its side)
        if let Some(h) = self.hat {
            let up = rig.pos(h) - pivot;
            roll = Quat::from_rotation_z((-up.x).atan2(up.y.max(0.0)).clamp(-1.25, 1.25));
        }
        let mut goal = Vec3::new(c.x + up.x * 0.1 * s, c.y, pivot.z + (0.030 + 0.007 * 2.0 * stroke * going) * s) + roll * Vec3::X * (stroke * 0.030 * s);
        if let Some(h) = self.hat {
            // (a pointed hat: it stays on the top of it)
            let top = rig.pos(h);
            goal = top - Vec3::Y * (0.05 * s) + roll * Vec3::X * (stroke * 0.008 * s);
        }
        // resting on top of her head with the fingers draping down towards the front, so you see
        // the back of the glove: fingers point forward and down, the wrist goes up and back
        let mut down = self.now.map_or(0.55, |n| n.down);
        let mut rot = Quat::IDENTITY;
        let mut q0 = goal;
        let mut out = self.now.map_or(0.10, |n| n.d - 0.0165);
        for pass in 0..if self.now.is_some() { 1 } else { 12 } {
            let f = Vec3::new(0.0, -down.sin(), down.cos());
            let p = Vec3::new(0.0, -down.cos(), -down.sin());
            rot = roll * Quat::from_rotation_z(-0.17 * stroke) * Quat::from_mat3(&Mat3::from_cols(-f, -p, f.cross(p))) * Quat::from_rotation_y(-0.15 * going);
            // (it sits out along its own back, which would carry it forwards: start from further back)
            q0 = goal - Vec3::Z * (down.sin() * out * s);
            self.survey(q0, rot);
            // the palm lies along her head: it tips until its heel and its knuckles touch alike
            let (front, back) = (self.ground.top((-0.045, -0.015), (-0.03, 0.03)), self.ground.top((0.005, 0.035), (-0.03, 0.03)));
            if front.max(back) > NOTHING {
                out = front.max(back);
            }
            if self.hat.is_some() || self.now.is_none() {
                // (just as high as it will be held, or it starts with a jump)
                out = out.max(self.ground.top((-0.045, 0.030), (-0.038, 0.038)) - if self.hat.is_some() { 0.0 } else { 0.004 });
            }
            if front > NOTHING && back > NOTHING {
                let tip = ((back - front) / 0.05).atan().clamp(-0.5, 0.5);
                let turn = if self.now.is_some() { (tip * dt * 4.0).clamp(-0.9 * dt, 0.9 * dt) } else if pass < 11 { tip * 0.6 } else { 0.0 };
                down = (down + turn).clamp(0.48, 0.80);
            }
        }
        let top = self.ground.top((-0.045, 0.030), (-0.038, 0.038));
        // it sinks into her hair as it lands, and a little with every stroke
        let landed = (t - anim::PET_IN) / 0.32;
        let press = 0.004 + 0.0015 * going.abs() + if (0.0..1.0).contains(&landed) { 0.005 * (landed * std::f32::consts::PI).sin() } else { 0.0 };
        let d = if top > NOTHING { top } else { 0.08 } + 0.0165 - press;
        // the fingers follow the shape of her head
        let mut hold = LOOSE;
        let mut lie = LOOSE.bend;
        for (i, f) in self.glove.fingers.iter().enumerate() {
            let (least, most) = if i < 4 { ([-0.20, 0.08, 0.06], [0.60, 0.72, 0.45]) } else { ([-0.30, 0.0, 0.0], [0.12, 0.30, 0.35]) };
            let on = f.rest_on(&self.ground, d, hold.spread[i], least, most);
            lie[i] = on;
        }
        for i in 0..5usize {
            // neighbouring fingers never go quite their own way
            let (a, b) = if i < 4 { (i.saturating_sub(1), (i + 1).min(3)) } else { (4, 4) };
            // they land one after the other, first finger first
            let on = smooth01((t - anim::PET_IN * 0.72 - 0.035 * i as f32) / 0.22).min(smooth01((len - anim::PET_OUT * 0.72 - t) / 0.30));
            for k in 0..3 {
                let shared = 0.5 * lie[i][k] + 0.25 * (lie[a][k] + lie[b][k]);
                let away = LOOSE.bend[i][k] * mix(0.35, 1.25);
                // each presses a little as the stroke passes under it
                let ripple = if k == 0 && i < 4 { 0.045 * (going * (1.0 - 0.25 * i as f32) - stroke * 0.25 * i as f32) } else { 0.0 };
                hold.bend[i][k] = away + (shared + ripple - away) * on;
            }
            hold.spread[i] += -0.055 * going * if i < 4 { 1.0 } else { 0.5 } + if i > 3 { 0.0 } else { (i as f32 - 1.5) * 0.05 * (1.0 - on) * (1.0 - leaving) };
        }
        // her head turns the wrist: the cuff stands up behind the hand, and trails the strokes
        let wrist = Vec3::new(0.0, 0.10 * going, 0.20 + mix(0.10, 0.35) * lift);
        let now = match self.now {
            None => Now { d, dv: 0.0, down, lean, leaving, wrist, aim: hold, hold },
            Some(o) => {
                let e = |a: f32, b: f32, r: f32| a + (b - a) * (dt * r).min(1.0);
                let ease = |a: Hold, b: Hold, r: f32| {
                    let mut h = a;
                    for i in 0..5 {
                        h.spread[i] = e(a.spread[i], b.spread[i], r);
                        for k in 0..3 {
                            h.bend[i][k] = e(a.bend[i][k], b.bend[i][k], r);
                        }
                    }
                    h
                };
                // (twice over, so a finger slipping off an ear eases into moving as well as out of it)
                let aim = ease(o.aim, hold, 22.0);
                // (an ear sliding under the palm lifts it, but not all at once)
                let (d, dv) = anim::spring((o.d, o.dv), d, 56.0, dt);
                Now { d, dv, down, lean: e(o.lean, lean, 10.0), leaving, wrist: o.wrist + (wrist - o.wrist) * (dt * 10.0).min(1.0), aim, hold: ease(o.hold, aim, 22.0) }
            }
        };
        self.now = Some(now);
        let origin = q0 + rot * Vec3::Y * (now.d * s) + (Vec3::new(0.045, 0.10, -0.02) + roll * Vec3::Y * 0.10) * (lift * s);
        let rot = rot * Quat::from_rotation_z(now.lean);
        self.write(&mut rig.verts[hand], &now, origin, rot, size);
        self.touch(rig, &now, origin, rot);
    }

    /// Map what's under the glove when it's at `q0`, turned by `rot`.
    fn survey(&mut self, q0: Vec3, rot: Quat) {
        self.ground.h.fill(NOTHING);
        let k = 1.0 / self.scale;
        let (u, n, w) = (rot * Vec3::X * k, rot * Vec3::Y * k, rot * Vec3::Z * k);
        for &v in &self.at {
            let v = v - q0;
            let (x, z) = (v.dot(u), v.dot(w));
            if x > GX.0 && x < 0.07 && z.abs() < 0.11 {
                self.ground.add(Vec3::new(x, v.dot(n), z));
            }
        }
        if self.spiky {
            self.ground.bridge();
        }
    }

    /// What the glove does to her hair: it lies flat under the palm, and it's shaded where the
    /// hand comes close.
    fn touch(&mut self, rig: &mut Rig, now: &Now, origin: Vec3, rot: Quat) {
        let k = 1.0 / self.scale;
        let (ux, uy, uz) = (rot * Vec3::X * k, rot * Vec3::Y * k, rot * Vec3::Z * k);
        let chains: Vec<[Vec3; 4]> = (0..5).map(|i| self.glove.fingers[i].chain(now.hold.bend[i], now.hold.spread[i])).collect();
        // (too far from a finger to be shaded by it: no need to work out how far)
        let round: Vec<(Vec3, f32)> = chains.iter().map(|c| { let m = (c[0] + c[3]) * 0.5; (m, (c.iter().map(|p| p.distance(m)).fold(0.0, f32::max) + 0.044).powi(2)) }).collect();
        #[cfg(test)]
        {
            self.pokes = 0.0;
        }
        for (&(pi, vi), &at) in self.head.iter().zip(&self.at) {
            let at = at - origin;
            let mut v = Vec3::new(at.dot(ux), at.dot(uy), at.dot(uz));
            if v.x < -0.16 || v.x > 0.08 || v.z.abs() > 0.12 || v.y.abs() > 0.09 {
                continue;
            }
            let vert = &mut rig.verts[pi][vi];
            // the palm, a flat rounded slab
            let q = Vec3::new((v.x - 0.004).abs() - 0.034, v.y.abs() - 0.004, v.z.abs() - 0.028).max(Vec3::ZERO);
            let mut near = q.length() - 0.0135;
            if near < 0.0 && v.y > -0.0165 {
                v.y = -0.0165;
                vert.pos = (origin + rot * v * self.scale).to_array();
            }
            #[cfg(test)]
            if near < 0.0 {
                self.pokes = self.pokes.max(v.y + 0.0165);
            }
            for ((c, f), (mid, far)) in chains.iter().zip(&self.glove.fingers).zip(&round) {
                if v.distance_squared(*mid) > *far {
                    continue;
                }
                for j in 0..3 {
                    let (a, b) = (c[j], c[j + 1]);
                    let t = ((v - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
                    near = near.min(v.distance(a.lerp(b, t)) - f.r[j] - (f.r[j + 1] - f.r[j]) * t);
                }
            }
            if near > 0.030 {
                continue;
            }
            vert.ao *= 0.38 + 0.62 * smooth01(near / 0.030 + 0.05);
        }
    }

    /// The glove's vertices held like `now`, placed at `origin`, turned by `rot` and `size` times
    /// as large as life.
    fn write(&self, out: &mut [GpuVertex], now: &Now, origin: Vec3, rot: Quat, size: f32) {
        let (g, h) = (&self.glove, &now.hold);
        let hinge = Vec3::new(0.040, 0.0, 0.0);
        let k = self.scale * size;
        // (part of the way through a bend: near enough the same turn, and much quicker than working it out)
        let part = |q: Quat, w: f32| Quat::from_xyzw(q.x * w, q.y * w, q.z * w, 1.0 + (q.w - 1.0) * w).normalize();
        let bends: Vec<([Quat; 3], Quat)> = g.fingers.iter().enumerate().map(|(i, f)| (h.bend[i].map(|b| Quat::from_axis_angle(f.flex, b)), Quat::from_axis_angle(f.spread, h.spread[i]))).collect();
        for (v, out) in out.iter_mut().enumerate() {
            let (mut p, mut n) = (g.pos[v], g.nrm[v]);
            let i = g.who[v] as usize;
            if i < 5 {
                let (f, w) = (&g.fingers[i], g.bend[v]);
                // from the tip back to the knuckle, each joint bending what lies past it
                for k in [2, 1, 0] {
                    if w[k] > 0.0 {
                        let q = part(bends[i].0[k], w[k]);
                        p = f.joint[k] + q * (p - f.joint[k]);
                        n = q * n;
                    }
                }
                if w[0] > 0.0 {
                    let q = part(bends[i].1, w[0]);
                    p = f.joint[0] + q * (p - f.joint[0]);
                    n = q * n;
                }
            }
            let w = smooth01((p.x - 0.022) / 0.036);
            if w > 0.0 {
                let q = Quat::from_scaled_axis(now.wrist * w);
                p = hinge + q * (p - hinge);
                n = q * n;
            }
            *out = GpuVertex { pos: (origin + rot * (p * k)).to_array(), nrm: (rot * n).to_array(), uv: [0.0, 0.0], ao: g.ao[v] };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::{Brain, Placement, Region, Surface, SurfaceId};
    use glam::Vec2;

    /// Standing, sitting and lying, through a whole pat and a second one as the hand is leaving:
    /// the glove never jumps, rests on her hair without a gap, and nothing pokes through it.
    #[test]
    fn hand_moves_smoothly_and_rests_on_her() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or("/home/claude/work/Medea.vrm".into());
        let Ok(mut m) = crate::model::load(&path) else { return };
        add_to_model(&mut m);
        let prim = m.prims.iter().position(is_hand).unwrap();
        let mut rig = Rig::new(&m);
        let met = anim::metrics(&m, &rig);
        let surfaces = vec![Surface { id: SurfaceId::Floor(0), y: 1.0, x0: 0.0, x1: 40.0, win_x: 0.0 }];
        let dt = 1.0 / 60.0;
        let ears = crate::ears::Ears::new;
        let mut bad = false;
        let mut cost = (0.0f32, 0.0f32);
        for what in ["idle", "sit", "sit-swing", "sit-cross", "lie-side", "lie-belly"] {
            fastrand::seed(3);
            let mut hand = PetHand::new(&m);
            let mut ears = ears();
            let mut b = Brain::new(vec![Region { x0: 0.0, x1: 40.0, y0: 0.0, y1: 4.5 }], Vec2::new(20.0, 1.2));
            let mut last: Option<(Vec<Vec3>, Vec<Vec3>, Vec3)> = None;
            let (mut fastest, mut jerk, mut gap, mut poke) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32), (0.0f32, 0.0f32), 0.0f32);
            let most = |m: (f32, f32), v: f32, t: f32| if v > m.0 { (v, t) } else { m };
            for f in 0..600 {
                if f == 60 {
                    b.stage(what, 20.0, &surfaces);
                }
                // (the second one catches the hand on its way up)
                if f == 180 || f == 180 + ((anim::PET_DUR - anim::PET_OUT * 0.5) * 60.0) as usize {
                    b.pet();
                }
                let (pose, placement) = b.update(dt, &surfaces, &met);
                rig.reset_pose(&m);
                anim::apply(&m, &mut rig, &pose);
                let Placement::Standing { pos, yaw, tilt, body } = placement else { panic!() };
                rig.root = anim::place_standing(&m, pos, yaw, tilt, body, met.hips_h);
                rig.update_world(&m);
                let head = rig.pos(m.humanoid["head"]);
                if f == 0 {
                    rig.reset_springs();
                }
                let touch = b.pet_hand().map_or(0.0, |(t, len)| anim::pet_hand(t, len).1);
                rig.set_ears(ears.update(dt, touch));
                rig.simulate_springs(&m, dt);
                let Some((t, len)) = b.pet_hand() else {
                    last = None;
                    continue;
                };
                rig.skin(&m);
                let start = std::time::Instant::now();
                hand.update(&m, &mut rig, b.pet_hand(), dt);
                cost = (cost.0 + start.elapsed().as_secs_f32() * 1000.0, cost.1 + 1.0);
                let at: Vec<Vec3> = rig.verts[prim].iter().step_by(23).map(|v| Vec3::from(v.pos)).collect();
                if let Some((p, v0, _)) = &last {
                    let v: Vec<Vec3> = at.iter().zip(p).map(|(a, b)| (*a - *b) / dt).collect();
                    fastest = v.iter().fold(fastest, |m, v| most(m, v.length(), t));
                    if !v0.is_empty() {
                        jerk = v.iter().zip(v0).fold(jerk, |m, (a, b)| most(m, (*a - *b).length(), t));
                    }
                    last = Some((at, v, head));
                } else {
                    last = Some((at, Vec::new(), head));
                }
                if t > anim::PET_IN + 0.3 && t < len - anim::PET_OUT - 0.1 {
                    let now = hand.now.unwrap();
                    gap = most(gap, now.d - 0.0165 - hand.ground.top((-0.045, 0.030), (-0.038, 0.038)), t);
                    // how deep her hair is in the back of the hand
                    poke = poke.max(hand.pokes);
                }
            }
            eprintln!("  {what}: fastest {:.2} m/s (at {:.2} s), biggest change in speed {:.2} m/s in a frame (at {:.2} s), gap {:.1} mm (at {:.2} s), through the glove {:.1} mm", fastest.0, fastest.1, jerk.0, jerk.1, gap.0 * 1000.0, gap.1, poke * 1000.0);
            bad |= fastest.0 > 2.6 || jerk.0 > 1.0 || gap.0 > 0.016 || poke > 0.004;
        }
        eprintln!("  the hand takes {:.2} ms a frame ({} points on her head)", cost.0 / cost.1, PetHand::new(&m).head.len());
        assert!(!bad, "the glove jumps, hovers or is poked through (see above)");
    }
}
