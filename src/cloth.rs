//! Loose clothing: panels of cloth that hang from the hips, fall over the legs and rest on whatever
//! she's sitting on, and stiff plates strapped over them that ride along with a limb.
//!
//! An avatar describes its clothes in a `deskMateCloth` object inside its VRM extension: panels are
//! grids of bones (top row fixed to the body), plates single bones, and `capsules` the tapered limbs
//! that they mustn't go through. Avatars without it are untouched.

use crate::contact::Contacts;
use crate::model::Model;
use glam::{Mat3, Mat4, Quat, Vec3};
use serde_json::Value;

/// A grid of bones, stored row by row from the belt down. Crossings with no cloth (`null` in the file)
/// are `NONE`: that's how a coat gets its notches and short front points.
pub struct Panel {
    pub cols: usize,
    pub rows: usize,
    pub nodes: Vec<usize>,
    /// how far the cloth stays off the limbs (layers worn further out keep further away)
    pub margin: f32,
    /// vents: from this row down, the cloth isn't joined between this column and the next
    pub cuts: Vec<(usize, usize)>,
    /// armour instead of cloth: rows of stiff plates, each hinged to the end of the one above it. Every bone
    /// turns the plate that hangs from it
    pub stiff: bool,
    /// how far each plate reaches in towards her from the line it hangs along (by the bone that turns it)
    pub thick: Vec<f32>,
    /// an open robe: all of it is swept back along the seat when she sits, none of it stays on her lap
    pub open: bool,
    /// columns that never stay on her lap, however far round to the front they start: the long tails of a coat
    /// go straight back behind her when she sits
    pub swept: Vec<usize>,
    /// how firmly it goes back to the shape it was made in once she's upright and calm (1/s², 0: it just hangs).
    /// As soon as she moves it lets go, and the cloth flows as ever
    pub hold: f32,
}

pub const NONE: usize = usize::MAX;

/// A stiff plate hinged at the belt and strapped to a limb: it turns with the limb (by `follow`, 0..1),
/// as far as its `points` (relative to the hinge) stay clear of the limbs and the seat.
pub struct Plate {
    pub node: usize,
    pub limb: usize,
    pub follow: f32,
    pub points: Vec<Vec3>,
    pub margin: f32,
}

/// A tapered limb between two points of a bone.
pub struct Capsule {
    pub node: usize,
    pub a: Vec3,
    pub ra: f32,
    pub b: Vec3,
    pub rb: f32,
}

#[derive(Default)]
pub struct ClothDef {
    pub panels: Vec<Panel>,
    pub plates: Vec<Plate>,
    pub capsules: Vec<Capsule>,
    /// the two thighs, among `capsules`: a banner lies across her lap instead of slipping between them
    pub lap: Option<(usize, usize)>,
}

fn v3(v: &Value) -> Vec3 {
    let g = |i: usize| v.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
    Vec3::new(g(0), g(1), g(2))
}
fn num(v: &Value, k: &str) -> f32 {
    v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32
}

impl Panel {
    /// Is there a vent between these two points?
    fn cut(&self, a: usize, b: usize) -> bool {
        let (ca, cb, r) = ((a % self.cols).min(b % self.cols), (a % self.cols).max(b % self.cols), (a / self.cols).max(b / self.cols));
        self.cuts.iter().any(|&(c, r0)| ca <= c && cb > c && r >= r0)
    }
}

/// A place on a panel of plates that keeps off her limbs: up to four of the panel's points and how much of
/// each, and how far off it stays.
struct Feeler {
    at: Vec<(usize, f32)>,
    margin: f32,
}

/// Where to feel for limbs besides a panel's points: along the plates and between them. `pos`: the panel as
/// sewn, with her `limbs` as they are then: what's closer already doesn't have to go further away.
fn feelers(def: &Panel, pos: &[Vec3], limbs: &[Limb]) -> Vec<Feeler> {
    let mut out = Vec::new();
    if !def.stiff {
        return out;
    }
    for i in 0..def.nodes.len() - def.cols {
        let pinned = i < def.cols;
        for s in [0.25f32, 0.5, 0.75] {
            // (right under the belt they can't give way)
            if pinned && s < 0.4 {
                continue;
            }
            // (0: this column, up to the next; the outermost plates reach a little further out)
            for u in [-0.4, 0.0f32, 0.33, 0.67, 1.4] {
                let c = i % def.cols;
                if u != 0.0 && c + 1 == def.cols || u < 0.0 && c > 0 || u > 1.0 && c + 2 != def.cols {
                    continue;
                }
                let mut q = vec![(i, (1.0 - s) * (1.0 - u)), (i + 1, (1.0 - s) * u), (i + def.cols, s * (1.0 - u)), (i + def.cols + 1, s * u)];
                q.retain(|x| x.1 != 0.0);
                if q.iter().all(|x| def.nodes[x.0] != NONE) {
                    let deep = |i: usize| def.thick.get(i).copied().unwrap_or(0.0);
                    let w = u.clamp(0.0, 1.0);
                    let thick = deep(i) * (1.0 - w) + if w > 0.0 { deep(i + 1) * w } else { 0.0 };
                    let p: Vec3 = q.iter().map(|x| pos[x.0] * x.1).sum();
                    let room = limbs.iter().map(|l| l.off(p)).fold(f32::MAX, f32::min) - 0.002;
                    out.push(Feeler { at: q, margin: (def.margin + thick).min(room.max(def.margin)) });
                }
            }
        }
    }
    out
}

/// Move a point of a panel of plates by `by`, by moving the points it hangs between (those of the belt stay).
fn shove(p: &mut [Vec3], at: &[(usize, f32)], cols: usize, by: Vec3) {
    let k: f32 = at.iter().filter(|x| x.0 >= cols).map(|x| x.1 * x.1).sum();
    for &(i, w) in at.iter().filter(|x| x.0 >= cols) {
        p[i] += by * (w / k.max(0.2));
    }
}

impl ClothDef {
    /// `None` when the avatar has none, or describes it in a way that doesn't add up.
    pub fn read(vrm: &Value, n_nodes: usize) -> Option<Self> {
        let c = vrm.get("deskMateCloth")?;
        let list = |k: &str| c.get(k).and_then(|x| x.as_array()).cloned().unwrap_or_default();
        let node = |v: &Value| v.get("node").and_then(|x| x.as_u64()).map(|x| x as usize).filter(|n| *n < n_nodes);
        let mut d = ClothDef::default();
        for p in list("panels") {
            let nodes: Vec<usize> = p.get("nodes")?.as_array()?.iter().map(|x| x.as_u64().map_or(NONE, |x| x as usize)).collect();
            let cols = p.get("cols")?.as_u64()? as usize;
            if cols < 2 || nodes.len() < cols * 2 || nodes.len() % cols != 0 || nodes.iter().any(|n| *n >= n_nodes && *n != NONE) || nodes[..cols].contains(&NONE) {
                return None;
            }
            let cuts = p.get("cuts").and_then(|x| x.as_array()).into_iter().flatten().filter_map(|x| Some((x.get(0)?.as_u64()? as usize, x.get(1)?.as_u64()? as usize))).collect();
            d.panels.push(Panel { cols, rows: nodes.len() / cols, nodes, margin: num(&p, "margin"), hold: num(&p, "hold"), cuts, stiff: p.get("stiff").and_then(|x| x.as_bool()).unwrap_or(false), open: p.get("open").and_then(|x| x.as_bool()).unwrap_or(false), swept: p.get("swept").and_then(|x| x.as_array()).into_iter().flatten().filter_map(|x| x.as_u64().map(|x| x as usize)).collect(), thick: p.get("thick").and_then(|x| x.as_array()).into_iter().flatten().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect() });
        }
        for p in list("plates") {
            let points = p.get("points")?.as_array()?.iter().map(v3).collect();
            let limb = p.get("limb")?.as_u64()? as usize;
            if limb >= n_nodes {
                return None;
            }
            d.plates.push(Plate { node: node(&p)?, limb, follow: num(&p, "follow"), points, margin: num(&p, "margin") });
        }
        for p in list("capsules") {
            d.capsules.push(Capsule { node: node(&p)?, a: v3(p.get("a")?), ra: num(&p, "ra"), b: v3(p.get("b")?), rb: num(&p, "rb") });
        }
        d.lap = c.get("lap").and_then(|l| Some((l.get(0)?.as_u64()? as usize, l.get(1)?.as_u64()? as usize))).filter(|l| l.0.max(l.1) < d.capsules.len());
        Some(d)
    }

    /// Does she wear something loose all the way round her, and how high above the floor are the middle and the
    /// lowest point of its hem?
    pub fn hem(&self, rest: &[Mat4]) -> Option<(f32, f32)> {
        let at = |n: usize| rest[n].w_axis.truncate();
        let shut = |p: &Panel| (at(p.nodes[0]) - at(p.nodes[p.cols - 1])).length() < 1e-3;
        let p = self.panels.iter().find(|p| p.cols > BANNER && !p.stiff && !p.open && shut(p))?;
        // (what trails behind her as tails doesn't make a short skirt a long one; a short column ends before the last row)
        let hem: Vec<f32> = if p.swept.is_empty() {
            p.nodes[p.nodes.len() - p.cols..].iter().filter(|n| **n != NONE).map(|&n| at(n).y).collect()
        } else {
            (0..p.cols).filter(|c| !p.swept.contains(c)).filter_map(|c| (0..p.rows).map(|r| p.nodes[r * p.cols + c]).filter(|n| *n != NONE).next_back()).map(|n| at(n).y).collect()
        };
        Some((hem.iter().sum::<f32>() / hem.len().max(1) as f32, hem.iter().copied().fold(f32::MAX, f32::min)))
    }

    /// Every bone it turns.
    pub fn bones(&self) -> Vec<usize> {
        self.panels.iter().flat_map(|p| p.nodes.iter().copied().filter(|n| *n != NONE)).chain(self.plates.iter().map(|p| p.node)).collect()
    }

    pub fn moves(&self, node: usize) -> bool {
        self.panels.iter().any(|p| p.nodes.contains(&node)) || self.plates.iter().any(|p| p.node == node)
    }
}

#[derive(Clone, Copy)]
struct Limb {
    a: Vec3,
    ra: f32,
    b: Vec3,
    rb: f32,
}

impl Limb {
    fn mix(&self, o: &Limb, t: f32) -> Limb {
        Limb { a: self.a.lerp(o.a, t), b: self.b.lerp(o.b, t), ..*o }
    }
    /// the nearest point of its axis
    fn near(&self, p: Vec3) -> Vec3 {
        let ab = self.b - self.a;
        self.a + ab * ((p - self.a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0)
    }
    /// how far `p` is from its surface
    fn off(&self, p: Vec3) -> f32 {
        let ab = self.b - self.a;
        let t = ((p - self.a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
        (p - self.a - ab * t).length() - self.ra - (self.rb - self.ra) * t
    }
    /// where `p` has to go to be `m` clear of the limb, if it isn't already
    fn push(&self, p: Vec3, m: f32) -> Option<Vec3> {
        let ab = self.b - self.a;
        let t = ((p - self.a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
        let c = self.a + ab * t;
        let r = self.ra + (self.rb - self.ra) * t + m;
        let d = p - c;
        (d.length_squared() < r * r).then(|| c + d.normalize_or(Vec3::Z) * r)
    }
}

/// What she's standing or sitting on: a level top with its front edge at `front`.
#[derive(Clone, Copy)]
struct Seat {
    y: f32,
    front: f32,
}

impl Seat {
    fn push(&self, p: Vec3, m: f32) -> Option<Vec3> {
        let up = self.y + m - p.y;
        let out = self.front + m - p.z;
        if up <= 0.0 || out <= 0.0 {
            return None;
        }
        // up through the top, except right at the front, where it slips over the edge
        Some(if up <= out || out > 0.08 { Vec3::new(p.x, self.y + m, p.z) } else { Vec3::new(p.x, p.y, self.front + m) })
    }
}

/// One of a panel's threads: two points and the distance between them.
struct Thread {
    a: usize,
    b: usize,
    len: f32,
    /// how firmly it resists being stretched beyond `hi` and squeezed below `lo` (parts of `len`)
    pull: f32,
    push: f32,
    lo: f32,
    hi: f32,
    /// runs across: laid along a seat, the cloth may be gathered a little
    across: bool,
}

struct PanelSim {
    /// rest positions, relative to the bone the panel hangs from
    rest: Vec<Vec3>,
    /// straight-down path length from the belt
    drop: Vec<f32>,
    p: Vec<Vec3>,
    prev: Vec<Vec3>,
    /// the cloth as drawn
    shown: Vec<Vec3>,
    pins: Vec<Vec3>,
    threads: Vec<Thread>,
    /// points that aren't neighbours, and how close they may come: cloth is never in two layers at once
    apart: Vec<(usize, usize, f32)>,
    /// where each column goes when she sits: (which way it lies along the seat, whether it's there
    /// rather than on her lap, and which way it lies on her lap)
    lay: Vec<(f32, f32, f32)>,
    /// neighbours across, vents included: (left, right, the way from one to the other, how far at least)
    order: Vec<(usize, usize, Vec3, f32)>,
    /// two columns that are one until the vent between them starts
    seams: Vec<(usize, usize)>,
    /// how far each point stays off each limb: what was sewn close to it stays close
    near: Vec<f32>,
    /// (plates only, see `feelers`)
    feel: Vec<Feeler>,
    /// how much of what they say is followed as it's drawn, 0..1
    off: f32,
    /// the cloth as triangles
    tris: Vec<[usize; 3]>,
    /// how far it's being smoothed back into shape, 0..1 (only when it would go through itself)
    iron: f32,
    wait: f32,
    drawn: Option<Vec<Vec3>>,
    /// what was drawn last (seen from her hips), how fast that moved, and whether it's still catching up
    /// after a sudden correction
    eased: Vec<Vec3>,
    speed: f32,
    late: bool,
    held: f32,
    /// how much longer it spreads out instead (see `SPREAD`), and whether it has done so this time
    spread: f32,
    tried: bool,
    /// (what was drawn last, for the tests)
    #[cfg(test)]
    last: Vec<Vec3>,
}

pub struct Cloth {
    panels: Vec<PanelSim>,
    /// how each plate is turned now (None: not settled yet)
    plates: Vec<Option<Quat>>,
    /// how far each is lifted off by the skirt under it
    lift: Vec<f32>,
    limbs: Vec<Limb>,
    body: Mat4,
    fresh: bool,
    /// how long she's hardly moved (s)
    still: f32,
    /// how calm she is, 0..1, for clothes that hold their shape then (see `Panel::hold`)
    calm: f32,
    /// how far her clothes have turned over since she's upside down, 0..1, and how fast that goes: it takes cloth a
    /// moment to fall (see `overturned`)
    over: (f32, f32),
    /// how much longer that may have left her clothes in a tangle (s)
    turning: f32,
    /// how far she was carried since the last step, and how long that step's parts were (s)
    carried: Vec3,
    h: f32,
    /// all her cloth together, as it's drawn, seen from her hips: it never goes through itself (see `contact`)
    solid: Solid,
    seen: Solid,
    /// how far it was stopped short
    #[cfg(test)]
    pub short: f32,
    #[cfg(test)]
    pub plain: bool,
}

/// Cloth that only moves where it can go.
struct Solid {
    contacts: Contacts,
    at: Vec<Vec3>,
    sewn: Vec<Vec3>,
    start: bool,
    /// per piece: how long it's been trapped (s), and how much longer it's let through
    trapped: Vec<(f32, f32)>,
    /// some of it may be on the wrong side of other cloth
    mixed: bool,
    /// which piece each point belongs to, and which of two pieces is worn over the other (1: the first)
    piece: Vec<usize>,
    over: Vec<Vec<f32>>,
    /// which way is out, for each point (seen from her hips; kept up to date by `step`)
    out: Vec<Vec3>,
}

impl Solid {
    /// Take the panels from where they were to `to` (in the world; `body`: her hips), short of going
    /// through one another. Changes `to` to where they got.
    fn travel(&mut self, body: &Mat4, to: &mut [&mut Vec<Vec3>], seams: &[(usize, usize)], dt: f32) -> usize {
        let inv = body.inverse();
        if !inv.is_finite() {
            return 0;
        }
        let want: Vec<Vec3> = to.iter().flat_map(|p| p.iter()).map(|q| inv.transform_point3(*q)).collect();
        // it starts as it was sewn, which is the one shape that's sure to be free of itself
        let tries = if self.start { 24 } else { 1 };
        if self.start {
            self.at.clone_from(&self.sewn);
        }
        self.start = false;
        // what has slipped to the wrong side of other clothes is worked back out: the piece worn on top
        // outwards, the one beneath it inwards
        self.contacts.loose.clear();
        if self.mixed {
            let through = self.contacts.crossings(&self.at);
            self.mixed = !through.is_empty();
            if self.mixed {
                self.contacts.loose.resize(self.at.len(), false);
                let mut push = vec![Vec3::ZERO; self.at.len()];
                for &(a, b) in &through {
                    let (a, b) = (self.contacts.corners(a), self.contacts.corners(b));
                    let k = self.over[self.piece[a[0]]][self.piece[b[0]]];
                    for (ix, k) in [(a, k), (b, -k)] {
                        for i in ix {
                            self.contacts.loose[i] = true;
                            push[i] = self.out[i] * k;
                        }
                    }
                }
                for (q, p) in self.at.iter_mut().zip(&push) {
                    *q += *p * (0.35 * dt).min(0.008);
                }
            }
        }
        let mut held = 0;
        for _ in 0..tries {
            held = self.contacts.travel(&mut self.at, &want);
        }
        // a piece that's caught behind another (a sudden swing, rolling over) would stay there in a bunch:
        // after a moment it's eased through to where it belongs
        self.trapped.resize(to.len(), (0.0, 0.0));
        let mut i = 0;
        for (p, (long, free)) in to.iter().zip(&mut self.trapped) {
            let ix = i..i + p.len();
            i += p.len();
            let short = self.at[ix.clone()].iter().zip(&want[ix.clone()]).map(|(a, b)| (*a - *b).length_squared()).fold(0.0, f32::max).sqrt();
            *long = if short > 0.03 { *long + dt } else { (*long - dt).max(0.0) };
            if *long > 0.2 {
                (*long, *free) = (0.0, 0.3);
                self.mixed = true;
            }
            if *free > 0.0 {
                *free = if short < 0.004 { 0.0 } else { *free - dt };
                let k = if *free <= 0.0 { 1.0 } else { 1.0 - (-14.0 * dt).exp() };
                for j in ix {
                    self.at[j] = self.at[j].lerp(want[j], k);
                }
            }
        }
        for &(a, b) in seams {
            self.at[b] = self.at[a];
        }
        for (q, a) in to.iter_mut().flat_map(|p| p.iter_mut()).zip(&self.at) {
            *q = body.transform_point3(*a);
        }
        held
    }
}

/// layers of cloth stay this far apart (m)
const SPACE: f32 = 0.030;
/// panels this narrow are stiff across, like a lined banner
const BANNER: usize = 4;
const GRAVITY: f32 = 9.8;
const STEP: f32 = 1.0 / 120.0;

/// How calm she is (0..1) after another `dt`, moving at `pace` (m/s): it's gone at once when she sets off, and
/// comes back gently when she stops.
pub fn calmer(calm: f32, pace: f32, dt: f32) -> f32 {
    let x = ((pace - 0.10) / 0.40).clamp(0.0, 1.0);
    let to = 1.0 - x * x * (3.0 - 2.0 * x);
    calm + (to - calm) * (1.0 - (-dt * if to < calm { 9.0 } else { 2.2 }).exp())
}

/// Which way a column lies along the seat (`way`: degrees round from straight ahead), and sideways to that.
fn ways(body: &Mat4, way: f32) -> (Vec3, Vec3) {
    let flat = Vec3::new(1.0, 0.0, 1.0);
    let (ahead, side) = ((-body.z_axis.truncate() * flat).normalize_or(Vec3::Z), (body.x_axis.truncate() * flat).normalize_or(Vec3::X));
    let (s, c) = way.to_radians().sin_cos();
    (ahead * c + side * s, side * c - ahead * s)
}

/// How far out to the side a column that's swept back starts off (part of the way from straight back to where it hangs).
const SWEEP: f32 = 0.36;

/// Where the point `l` down a column belongs when she sits: down past her hip, round onto the seat
/// (`floor`), and out along it.
fn laid_at(body: &Mat4, pin: Vec3, way: f32, l: f32, floor: f32, swept: bool) -> Vec3 {
    let fall = (pin.y - floor).max(0.0);
    let bend = fall.min(0.07);
    let (straight, turn) = (fall - bend, bend * std::f32::consts::FRAC_PI_2);
    let (x, y) = if l < straight {
        (0.0, l)
    } else if l < straight + turn {
        let a = (l - straight) / bend.max(1e-4);
        (bend * (1.0 - a.cos()), straight + bend * a.sin())
    } else {
        (bend + l - straight - turn, fall)
    };
    // (long tails: round her hip first, then straight back, so that they don't lie out to either side of her)
    let near = if swept { x.min(0.22) } else { x };
    Vec3::new(pin.x, pin.y - y, pin.z) + ways(body, way).0 * near + ways(body, 180.0 - (180.0 - way.abs()) * way.signum() * 0.25).0 * (x - near)
}

/// Turn from the frame made by (down, side) at rest to the one now.
fn frame(down: Vec3, side: Vec3) -> Mat3 {
    let y = down.normalize_or(Vec3::NEG_Y);
    let n = side.cross(y).normalize_or(Vec3::Z);
    Mat3::from_cols(y.cross(n), y, n)
}

/// A plate as a flat board: where it starts, across, down, and which way is off her.
#[derive(Clone, Copy)]
struct Board {
    o: Vec3,
    across: Vec3,
    down: Vec3,
    out: Vec3,
}

impl Board {
    /// (its points come in rows of three)
    fn new(def: &Plate, hinge: Vec3, q: Quat, limb: Option<&Limb>) -> Option<Board> {
        let n = def.points.len();
        if n < 6 || n % 3 != 0 {
            return None;
        }
        let at = |i: usize| hinge + q * def.points[i];
        let (across, down) = (at(2) - at(0), (at(n - 3) + at(n - 1)) * 0.5 - hinge);
        let o = hinge - across * 0.5;
        let out = across.cross(down).normalize_or(Vec3::Z);
        let mid = o + across * 0.5 + down * 0.5;
        let off = limb.map_or(Vec3::Z, |l| mid - l.a.lerp(l.b, ((mid - l.a).dot(l.b - l.a) / (l.b - l.a).length_squared().max(1e-6)).clamp(0.0, 1.0)));
        Some(Board { o, across, down, out: if out.dot(off) < 0.0 { -out } else { out } })
    }
    /// How far a point is off its face, if it's over (or under) the plate.
    fn over(&self, p: Vec3, edge: f32) -> Option<f32> {
        let e = p - self.o;
        let (u, v) = (e.dot(self.across) / self.across.length_squared(), e.dot(self.down) / self.down.length_squared());
        ((-edge..1.0 + edge).contains(&u) && (-0.05..1.0 + edge).contains(&v)).then(|| e.dot(self.out))
    }
}

/// What the front of her clothes lies on when she sits: her thighs, and for a banner down the middle also
/// the line between them.
fn thighs(d: &ClothDef, limbs: &[Limb], middle: bool) -> Vec<Limb> {
    let Some((l, r)) = d.lap else { return limbs.to_vec() };
    let (a, b) = (limbs[l], limbs[r]);
    let mut o = vec![a, b];
    if middle {
        o.push(Limb { a: (a.a + b.a) * 0.5, b: (a.b + b.b) * 0.5, ..a });
    }
    o
}

/// The next point of a column that lies on her lap, `l` further on from `q`: ahead, on top of whatever's
/// there, or down where there's nothing.
fn lap_next(q: Vec3, ahead: Vec3, l: f32, limbs: &[Limb], margin: f32) -> Vec3 {
    let flat = Vec3::new(1.0, 0.0, 1.0);
    let top = |q: Vec3| {
        let mut y = f32::NEG_INFINITY;
        for m in limbs {
            let (d, e) = ((m.b - m.a) * flat, (q - m.a) * flat);
            let t = (e.dot(d) / d.length_squared().max(1e-6)).clamp(0.0, 1.0);
            let (r, h) = (m.ra + (m.rb - m.ra) * t + margin, (e - d * t).length());
            // (her lap, not her chest)
            if h < r && m.a.y.min(m.b.y) < q.y + 0.10 {
                y = y.max(m.a.y + (m.b.y - m.a.y) * t + (r * r - h * h).sqrt());
            }
        }
        y
    };
    let mut last = q - Vec3::Y * l;
    for k in (0..=8).rev() {
        let p = q + ahead * (l * k as f32 / 8.0);
        let y = top(p);
        last = Vec3::new(p.x, y.max(q.y - l), p.z);
        if (last - q).length() <= l * 1.05 {
            break;
        }
    }
    q + (last - q).normalize_or(Vec3::NEG_Y) * l
}

/// From one shape of a panel to another: every piece turns, none shrinks.
fn turned(a: &[Vec3], b: &[Vec3], cols: usize, k: f32) -> Vec<Vec3> {
    let mut o = a.to_vec();
    for i in cols..a.len() {
        let (u, w) = (a[i] - a[i - cols], b[i] - b[i - cols]);
        let (lu, lw) = (u.length(), w.length());
        let arc = Quat::from_rotation_arc(u.normalize_or(Vec3::NEG_Y), w.normalize_or(Vec3::NEG_Y));
        o[i] = o[i - cols] + Quat::IDENTITY.slerp(arc, k) * u.normalize_or(Vec3::NEG_Y) * (lu + (lw - lu) * k);
    }
    o
}

/// Cloth that's caught on its way over spreads out all round her first, for so long (s): from there nothing's in the way.
const SPREAD: f32 = 0.5;

/// How far she's upside down, held or falling (0..1): then her clothes fall the other way.
fn overturned(body: &Mat4, ground: Option<f32>) -> f32 {
    let x = if ground.is_some() { 0.0 } else { ((-0.05 - body.y_axis.y) / 0.50).clamp(0.0, 1.0) };
    x * x * (3.0 - 2.0 * x)
}

impl PanelSim {
    /// Where everything belongs when she sits: the front on her lap, the rest swept back along the seat.
    fn seated(&self, def: &Panel, body: &Mat4, pins: &[Vec3], floor: f32, limbs: &[Limb]) -> Vec<Vec3> {
        let mut lap = pins.to_vec();
        (0..self.rest.len())
            .map(|i| {
                let c = i % def.cols;
                if i < def.cols {
                    return pins[c];
                }
                let (way, k, over) = self.lay[c];
                if k < 1.0 {
                    lap[c] = lap_next(lap[c], ways(body, over).0, self.drop[i] - self.drop[i - def.cols], limbs, def.margin);
                }
                lap[c].lerp(laid_at(body, pins[c], way, self.drop[i], floor, def.swept.contains(&c)), k)
            })
            .collect()
    }

    /// Where everything hangs as she's turned upside down (`over`, 0..1): from how it's sewn it swings outwards over
    /// her hips, and down the other way.
    fn fallen(&self, def: &Panel, body: &Mat4, pins: &[Vec3], over: f32) -> Vec<Vec3> {
        let mut o = pins.to_vec();
        for i in def.cols..self.rest.len() {
            let q = self.rest[i % def.cols];
            let out = body.transform_vector3(Vec3::new(q.x, 0.0, q.z)).normalize_or_zero();
            let l = self.drop[i] - self.drop[i - def.cols];
            let sewn = body.transform_vector3(self.rest[i] - self.rest[i - def.cols]).normalize_or(Vec3::NEG_Y);
            // (clear of her chest and shoulders)
            let k = (1.0 - self.drop[i - def.cols] / 0.22).max(0.0);
            let down = (Vec3::NEG_Y + out * (0.9 * k)).normalize();
            let way = sewn * (1.0 - over) + down * over + out * (3.0 * over * (1.0 - over));
            o.push(o[i - def.cols] + way.normalize_or(down) * l);
        }
        o
    }

    /// The panel with every fold smoothed out: hanging as sewn, swept back along the seat if she's
    /// sitting (`sit`), on top of whatever she's lying on.
    fn pressed(&self, def: &Panel, body: &Mat4, ground: Option<f32>, sit: f32, over: f32, limbs: &[Limb]) -> Vec<Vec3> {
        let y = ground.unwrap_or(f32::NEG_INFINITY) + def.margin * 0.5;
        let pins: Vec<Vec3> = self.rest[..def.cols].iter().map(|q| body.transform_point3(*q)).collect();
        let mut o: Vec<Vec3> = self
            .rest
            .iter()
            .enumerate()
            .map(|(i, q)| {
                let q = body.transform_point3(*q);
                if i >= def.cols && q.z < crate::brain::TASKBAR_FRONT_Z { q.with_y(q.y.max(y)) } else { q }
            })
            .collect();
        if sit > 0.0 {
            o = turned(&o, &self.seated(def, body, &pins, y, limbs), def.cols, sit);
        }
        if over > 0.0 && !def.stiff {
            o = self.fallen(def, body, &pins, over);
        }
        o
    }

    /// Where this shape of it is doubled over or squashed together.
    fn creases(&self, def: &Panel, p: &[Vec3]) -> Vec<usize> {
        let doubled = |i: usize| {
            let (a, b) = (p[i - def.cols] - p[i - 2 * def.cols], p[i] - p[i - def.cols]);
            a.normalize_or_zero().dot(b.normalize_or_zero()) < -0.2 || b.length() < 0.55 * (self.drop[i] - self.drop[i - def.cols])
        };
        (2 * def.cols..p.len()).filter(|&i| def.nodes[i] != NONE && doubled(i)).collect()
    }

    /// Does this shape of it go through itself? Which triangles?
    fn tangle(&self, p: &[Vec3]) -> Option<(usize, usize)> {
        self.tangle_of(p, None)
    }

    /// The same, looking only at the triangles round one point.
    fn tangle_of(&self, p: &[Vec3], at: Option<usize>) -> Option<(usize, usize)> {
        let mid: Vec<(Vec3, f32)> = self
            .tris
            .iter()
            .map(|t| {
                let c = (p[t[0]] + p[t[1]] + p[t[2]]) / 3.0;
                (c, t.iter().map(|i| (p[*i] - c).length_squared()).fold(0.0, f32::max).sqrt())
            })
            .collect();
        for (k, t) in self.tris.iter().enumerate().filter(|(_, t)| at.is_none_or(|i| t.contains(&i))) {
            for j in if at.is_some() { 0 } else { k + 1 }..self.tris.len() {
                let reach = mid[k].1 + mid[j].1;
                if (mid[k].0 - mid[j].0).length_squared() > reach * reach {
                    continue;
                }
                let u = &self.tris[j];
                if t.iter().any(|i| u.contains(i)) {
                    continue;
                }
                let hit = |a: &[usize; 3], b: &[usize; 3]| (0..3).any(|e| crosses(p[a[e]], p[a[(e + 1) % 3]], p[b[0]], p[b[1]], p[b[2]]));
                if hit(t, u) || hit(u, t) {
                    return Some((k, j));
                }
            }
        }
        None
    }
}

/// Does the line from `a` to `b` pass through the triangle?
pub fn crosses(a: Vec3, b: Vec3, t0: Vec3, t1: Vec3, t2: Vec3) -> bool {
    let (d, e1, e2) = (b - a, t1 - t0, t2 - t0);
    let h = d.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-12 {
        return false;
    }
    let v = a - t0;
    let u = v.dot(h) / det;
    let q = v.cross(e1);
    let w = d.dot(q) / det;
    let t = e2.dot(q) / det;
    u > 0.0 && w > 0.0 && u + w < 1.0 && t > 0.0 && t < 1.0
}

impl Cloth {
    pub fn new(m: &Model, d: &ClothDef, world: &[Mat4]) -> Self {
        let at = |n: usize| world[n].w_axis.truncate();
        // (her legs: her hips are always close by)
        let hips = d.panels.first().and_then(|p| m.nodes[p.nodes[0]].parent);
        let limb = |c: &Capsule| Limb { a: world[c.node].transform_point3(c.a), ra: c.ra, b: world[c.node].transform_point3(c.b), rb: c.rb };
        let limbs: Vec<Limb> = d.capsules.iter().filter(|c| Some(c.node) != hips).map(limb).collect();
        let all: Vec<Limb> = d.capsules.iter().map(limb).collect();
        let panels: Vec<PanelSim> = d
            .panels
            .iter()
            .map(|p| {
                let inv = m.nodes[p.nodes[0]].parent.map(|b| world[b].inverse()).unwrap_or(Mat4::IDENTITY);
                // (where there's no cloth, a point that nothing holds on to and nobody sees)
                let mut pos: Vec<Vec3> = Vec::new();
                for (i, &n) in p.nodes.iter().enumerate() {
                    pos.push(if n == NONE { pos[i - p.cols] - Vec3::Y * 0.05 } else { at(n) });
                }
                let mut threads = Vec::new();
                let banner = p.cols <= BANNER;
                let mut add = |a: usize, b: usize, pull: f32, push: f32, lo: f32, hi: f32| {
                    if p.nodes[a] != NONE && p.nodes[b] != NONE && !p.cut(a, b) {
                        threads.push(Thread { a, b, len: (pos[a] - pos[b]).length(), pull, push, lo, hi, across: !banner && a / p.cols == b / p.cols });
                    }
                };
                for r in 0..p.rows {
                    for c in 0..p.cols {
                        let i = r * p.cols + c;
                        // (loose cloth is a lined wool: it drapes and folds softly, but it neither crumples
                        // nor creases; across, it gives a little so that it can fan out along a seat)
                        if r + 1 < p.rows {
                            let (push, lo) = if banner { (0.7, 1.0) } else { (0.6, 0.93) };
                            add(i, i + p.cols, 1.0, push, lo, 1.0);
                        }
                        if c + 1 < p.cols && r > 0 {
                            let (pull, push, lo, hi) = if banner { (0.9, 0.8, 1.0, 1.0) } else { (0.8, 0.5, 0.85, 1.12) };
                            add(i, i + 1, pull, push, lo, hi);
                        }
                        if r + 1 < p.rows && c + 1 < p.cols {
                            add(i, i + p.cols + 1, 0.35, if banner { 0.01 } else { 0.2 }, if banner { 1.0 } else { 0.75 }, 1.08);
                            add(i + 1, i + p.cols, 0.35, if banner { 0.01 } else { 0.2 }, if banner { 1.0 } else { 0.75 }, 1.08);
                        }
                        // resistance to sharp folds
                        if r + 2 < p.rows {
                            add(i, i + 2 * p.cols, 0.0, if banner { 0.30 } else { 0.4 }, if banner { 1.0 } else { 0.80 }, 9.0);
                        }
                        if c + 2 < p.cols && r > 0 {
                            add(i, i + 2, 0.0, if banner { 0.5 } else { 0.4 }, if banner { 1.0 } else { 0.72 }, 9.0);
                        }
                    }
                }
                let mut apart = Vec::new();
                for i in p.cols..pos.len() {
                    for j in i + 1..pos.len() {
                        let (dr, dc) = ((j / p.cols).abs_diff(i / p.cols), (j % p.cols).abs_diff(i % p.cols));
                        let d = (pos[i] - pos[j]).length();
                        if p.nodes[i] != NONE && p.nodes[j] != NONE && (dr + dc > 2 || p.cut(i, j) && dr + dc > 1) && d > SPACE * 1.3 {
                            apart.push((i, j, SPACE));
                        }
                    }
                }
                let mut drop = vec![0.0; pos.len()];
                for i in p.cols..pos.len() {
                    drop[i] = drop[i - p.cols] + (pos[i] - pos[i - p.cols]).length();
                }
                let rest: Vec<Vec3> = pos.iter().map(|q| inv.transform_point3(*q)).collect();
                // the part of a skirt or coat beside and behind her is swept back as she sits down: each
                // column has a direction of its own to lie in, fanned out so that none lies on another
                let round: Vec<f32> = rest[..p.cols].iter().map(|q| q.x.atan2(-q.z).to_degrees()).collect();
                // (a panel over the front of a thigh stays on it as a whole)
                let lap = !p.open && round.iter().any(|a| a.abs() < 35.0) && round.iter().all(|a| a.abs() < 120.0);
                let lay = round
                    .iter()
                    .enumerate()
                    .map(|(c, a)| {
                        if p.open {
                            return ((180.0 - (180.0 - a.abs()) * 0.48).copysign(*a), 1.0, 0.0);
                        }
                        if p.swept.contains(&c) {
                            return ((180.0 - (180.0 - a.abs()) * SWEEP).copysign(*a), 1.0, 0.0);
                        }
                        let k = if banner || lap { 0.0 } else { ((a.abs() - 57.0) / 8.0).clamp(0.0, 1.0) };
                        ((180.0 - (180.0 - a.abs()).min(120.0) * 0.36).copysign(*a), k, a * 0.12)
                    })
                    .collect();
                // columns never swap places or slide over one another
                let mut order = Vec::new();
                for i in p.cols..pos.len() {
                    if !banner && (i + 1) % p.cols != 0 && p.nodes[i] != NONE && p.nodes[i + 1] != NONE {
                        let e = rest[i + 1] - rest[i];
                        // round her at this height, whatever the gap between the two
                        let m = (rest[i] + rest[i + 1]) * Vec3::new(0.5, 0.0, 0.5);
                        let round = Vec3::Y.cross(m).normalize_or(Vec3::X);
                        let round = if e.length() > 1e-3 { round * e.dot(round).signum() } else { round };
                        order.push((i, i + 1, round, e.dot(round).abs() * if p.cut(i, i + 1) { 0.6 } else { 0.4 }));
                    }
                }
                let mut seams = Vec::new();
                for i in p.cols..pos.len() {
                    if (i + 1) % p.cols != 0 && p.nodes[i] != NONE && p.nodes[i + 1] != NONE && !p.cut(i, i + 1) && (pos[i] - pos[i + 1]).length() < 1e-3 {
                        seams.push((i, i + 1));
                    }
                }
                // a skirt that goes all the way round is sewn shut where its two ends meet
                let ends = |i: usize| p.cols > 2 && i % p.cols == 0 && p.nodes[i] != NONE && p.nodes[i + p.cols - 1] != NONE && (pos[i] - pos[i + p.cols - 1]).length() < 1e-3;
                seams.extend((p.cols..pos.len()).filter(|&i| ends(i)).map(|i| (i, i + p.cols - 1)));
                let one = |i: usize| match seams.iter().find(|s| s.1 == i) {
                    Some(s) => s.0,
                    None if (i + 1) % p.cols == 0 && ends(i + 1 - p.cols) => i + 1 - p.cols,
                    None if i < p.cols && i > 0 && (pos[i] - pos[i - 1]).length() < 1e-3 => i - 1,
                    None => i,
                };
                let mut tris = Vec::new();
                for i in 0..pos.len() - p.cols {
                    if (i + 1) % p.cols == 0 {
                        continue;
                    }
                    let q = [i, i + 1, i + p.cols, i + p.cols + 1];
                    if q.iter().all(|j| p.nodes[*j] != NONE) && !p.cut(q[2], q[3]) {
                        let q = q.map(one);
                        tris.extend([[q[0], q[1], q[2]], [q[1], q[3], q[2]]].into_iter().filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]));
                    }
                }
                PanelSim { near: if p.stiff || banner { Vec::new() } else { pos.iter().flat_map(|q| all.iter().map(|l| (l.off(*q) - 0.002).clamp(-0.03, p.margin)).collect::<Vec<_>>()).collect() }, rest, lay, order, seams, feel: feelers(p, &pos, &limbs), off: 1.0, tris, iron: 0.0, wait: 0.0, drawn: None, eased: Vec::new(), speed: 0.0, late: false, held: 0.0, spread: 0.0, tried: false, #[cfg(test)] last: pos.clone(), apart, drop, p: pos.clone(), shown: pos.clone(), prev: pos, pins: vec![Vec3::ZERO; p.cols], threads }
            })
            .collect();
        let plates = d.plates.iter().map(|_| None).collect();
        // where two pieces overlap, the one further from her middle is worn over the other
        let of: Vec<usize> = panels.iter().enumerate().flat_map(|(k, s)| vec![k; s.p.len()]).collect();
        let round = |q: &Vec3| Vec3::new(q.x, 0.0, q.z).length();
        let over: Vec<Vec<f32>> = panels
            .iter()
            .enumerate()
            .map(|(i, a)| {
                panels
                    .iter()
                    .enumerate()
                    .map(|(j, b)| {
                        let near = |p: &Vec3| b.rest.iter().filter(|q| (**q - *p).length() < 0.05).map(|q| round(p) - round(q)).collect::<Vec<_>>();
                        let d: f32 = if i == j { 0.0 } else { a.rest.iter().flat_map(near).sum() };
                        if i == j { 0.0 } else if d.abs() > 1e-4 { d.signum() } else { (i as f32 - j as f32).signum() }
                    })
                    .collect()
            })
            .collect();
        let whole = |apart: bool| {
            let (mut o, mut tris) = (0, Vec::new());
            for s in &panels {
                tris.extend(s.tris.iter().map(|t| t.map(|i| i + o)));
                o += s.p.len();
            }
            let out: Vec<Vec3> = panels.iter().flat_map(|s| s.rest.iter().map(|q| Vec3::new(q.x, 0.0, q.z).normalize_or_zero())).collect();
            let sewn: Vec<Vec3> = panels.iter().flat_map(|s| s.rest.iter().copied()).collect();
            // (as it's simulated, each piece keeps out of itself in its own way: see `order` and `apart`)
            let piece = if apart { Vec::new() } else { panels.iter().enumerate().flat_map(|(k, s)| vec![k as u8; s.p.len()]).collect() };
            Solid { contacts: Contacts::new(tris, piece), at: sewn.clone(), sewn, start: true, trapped: Vec::new(), mixed: true, piece: of.clone(), over: over.clone(), out }
        };
        let (solid, seen) = (whole(false), whole(true));
        Cloth { solid, seen, #[cfg(test)] short: 0.0, #[cfg(test)] plain: std::env::var_os("MEDEA_TEST_PLAIN").is_some(), panels, plates, lift: vec![0.0; d.plates.len()], limbs: Vec::new(), body: Mat4::IDENTITY, fresh: true, still: 0.0, calm: 1.0, over: (0.0, 0.0), turning: 0.0, carried: Vec3::ZERO, h: STEP }
    }

    /// Start again from how the clothes were cut (after a jump, or a change of size).
    pub fn reset(&mut self) {
        self.fresh = true;
    }

    pub fn carry(&mut self, d: Vec3) {
        for s in &mut self.panels {
            s.p.iter_mut().chain(&mut s.prev).chain(&mut s.shown).for_each(|q| *q += d);
        }
        // (and where she was, so that it isn't pulled to and fro in every frame)
        self.body.w_axis += d.extend(0.0);
        for l in &mut self.limbs {
            l.a += d;
            l.b += d;
        }
        self.carried += d;
    }

    /// Move the clothes on by `dt` and put their bones where the cloth is. `ground`: the height of what
    /// she's standing, sitting or lying on.
    pub fn step(&mut self, m: &Model, d: &ClothDef, world: &mut [Mat4], ground: Option<f32>, dt: f32) {
        let Some(root) = d.panels.first().map(|p| p.nodes[0]).or(d.plates.first().map(|p| p.node)).and_then(|n| m.nodes[n].parent) else { return };
        let body = world[root];
        // the drawn cloth moves with her body; only its own swing is smoothed
        if !self.fresh {
            let d = body.w_axis.truncate() - self.body.w_axis.truncate();
            self.panels.iter_mut().flat_map(|s| &mut s.shown).for_each(|q| *q += d);
        }
        let limbs: Vec<Limb> = d
            .capsules
            .iter()
            .map(|c| Limb { a: world[c.node].transform_point3(c.a), ra: c.ra, b: world[c.node].transform_point3(c.b), rb: c.rb })
            .collect();
        // how far she is into sitting: upright, with her hips coming down to the seat
        let smooth = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let sit = ground.map_or(0.0, |y| smooth((0.55 - (body.w_axis.y - y)) / 0.2) * smooth((body.y_axis.y - 0.6) / 0.25));

        if self.fresh || self.limbs.len() != limbs.len() {
            // hanging as sewn; swept back along the seat if she's sitting; on top of whatever she's lying on
            for (s, def) in self.panels.iter_mut().zip(&d.panels) {
                s.p = s.pressed(def, &body, ground, sit, overturned(&body, ground), &thighs(d, &limbs, def.cols <= BANNER));
                s.iron = 0.0;
                // a banner starts in front of her legs, however they're bent: bring it back from well in
                // front of her until it touches them
                if def.cols <= BANNER {
                    let ahead = (body.transform_vector3(s.rest.iter().sum::<Vec3>() * Vec3::Z)).normalize_or(Vec3::Z);
                    for q in &mut s.p[def.cols..] {
                        let free = |t: f32| !limbs.iter().any(|l| l.push(*q + ahead * t, def.margin).is_some());
                        let t = (0..=30).rev().map(|k| k as f32 * 0.015).take_while(|t| free(*t)).last().unwrap_or(0.45);
                        *q += ahead * t;
                    }
                }
                s.prev = s.p.clone();
                s.shown = s.p.clone();
                s.eased.clear();
                (s.speed, s.late, s.held, s.spread, s.tried) = (0.0, false, 0.0, 0.0, false);
            }
            self.plates.iter_mut().for_each(|p| *p = None);
            self.solid.start = true;
            self.seen.start = true;
            self.limbs = limbs.clone();
            self.body = body;
            self.fresh = false;
            self.still = 0.0;
            self.over = (overturned(&body, ground), 0.0);
        }
        // (when she lies down her clothes keep more of their shape, or they'd fall in a heap beside her)
        let lying = if ground.is_some() { smooth((0.75 - body.y_axis.y) / 0.35) } else { 0.0 };
        // (a limb that's as straight as when her clothes were cut has them as close to it as they were cut)
        let bent: Vec<f32> = d
            .capsules
            .iter()
            .map(|c| {
                let turn = |m: &Mat4| m.to_scale_rotation_translation().1;
                smooth((turn(&world[c.node]).angle_between(turn(&body)).to_degrees() - 28.0) / 25.0).max(sit).max(lying)
            })
            .collect();
        let seat = ground.map(|y| Seat { y, front: crate::brain::TASKBAR_FRONT_Z });
        // standing on it (or crouching), there's floor in front of her, too: plates lie down on that
        let on_feet = ground.is_some_and(|y| body.w_axis.y - y > 0.3 && limbs.iter().all(|l| l.b.y > y - 0.02));
        let ahead = if on_feet { 0.5 } else { 0.0 };
        // plates strapped over the skirt: a banner lies on top of them, too
        let limb_of = |limbs: &[Limb], n: usize| d.capsules.iter().position(|c| c.node == n).map(|k| limbs[k]);
        let boards: Vec<Board> = (self.plates.iter().zip(&d.plates).zip(&self.lift))
            .filter_map(|((q, def), lift)| {
                let b = Board::new(def, body.transform_point3(m.nodes[def.node].t), (*q)?, limb_of(&limbs, def.limb).as_ref())?;
                Some(Board { o: b.o + b.out * *lift, ..b })
            })
            .collect();
        // (a frame that's a touch late doesn't need a whole step more)
        let steps = ((dt / STEP - 0.25).ceil() as usize).clamp(1, 8);
        let h = (dt / steps as f32).min(STEP * 2.0);
        let mut pace_h = (h / self.h).clamp(0.2, 5.0);
        self.h = h;
        let keep = (-4.0 * h).exp();
        let seams: Vec<(usize, usize)> = {
            let mut o = 0;
            let mut all = Vec::new();
            for s in &self.panels {
                all.extend(s.seams.iter().map(|&(a, b)| (a + o, b + o)));
                o += s.p.len();
            }
            all
        };
        #[cfg(test)]
        let plain = self.plain;
        #[cfg(not(test))]
        let plain = false;
        let plain = plain || self.panels.len() < 2;
        // clothes that keep their shape do so while she's upright, and as long as it has room above the floor: not
        // once she's on her way down to sit
        let firm = {
            let c = self.calm * self.calm * (3.0 - 2.0 * self.calm);
            let low = self.panels.iter().zip(&d.panels).filter(|(_, p)| p.hold > 0.0).flat_map(|(s, _)| &s.rest).map(|q| q.y).fold(0.0, f32::min);
            let c = c * ground.map_or(1.0, |y| smooth((body.w_axis.y + low - y) / 0.06));
            c * (1.0 - sit) * (1.0 - lying) * smooth((body.y_axis.y - 0.80) / 0.15)
        };
        {
            let (at, v) = &mut self.over;
            // (drawn there like a weight on a soft spring that doesn't swing past)
            const SOON: f32 = 9.0;
            let n = (dt / 0.01).ceil().max(1.0);
            for _ in 0..n as usize {
                *v += ((overturned(&body, ground) - *at) * SOON * SOON - 2.0 * SOON * *v) * (dt / n);
                *at = (*at + *v * (dt / n)).clamp(0.0, 1.0);
            }
            // (on her feet again there's no more of it)
            if ground.is_some() {
                (*at, *v) = (0.0, 0.0);
            }
        }
        let over = self.over.0;
        self.turning = if over > 0.01 && over < 0.99 { 1.5 } else { (self.turning - dt).max(0.0) };
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            let now: Vec<Limb> = self.limbs.iter().zip(&limbs).map(|(a, b)| a.mix(b, t)).collect();
            let at = |q: Vec3| self.body.transform_point3(q).lerp(body.transform_point3(q), t);
            for (s, def) in self.panels.iter_mut().zip(&d.panels) {
                let cols = def.cols;
                let lap = d.lap.filter(|_| def.cols <= BANNER).map(|(l, r)| {
                    let (l, r) = (&now[l], &now[r]);
                    Limb { a: (l.a + r.a) * 0.5, b: (l.b + r.b) * 0.5, ..*l }
                });
                let on_lap = thighs(d, &now, def.cols <= BANNER);
                for c in 0..cols {
                    s.pins[c] = at(s.rest[c]);
                }
                let fall = (over > 0.0 && !def.stiff).then(|| s.fallen(def, &body, &s.pins, over));
                let goal = (sit > 0.0).then(|| s.seated(def, &body, &s.pins, ground.unwrap_or(0.0) + def.margin * 0.5, &on_lap));
                for i in 0..s.p.len() {
                    if i < cols || def.nodes[i] == NONE {
                        let i0 = i % cols;
                        s.p[i] = s.pins[i0];
                        s.prev[i] = s.pins[i0];
                        continue;
                    }
                    let v = ((s.p[i] - s.prev[i]) * (keep * pace_h)).clamp_length_max(7.0 * h);
                    // cut to flare a little: a weak pull towards the way it was sewn
                    let sewn = s.p[i - cols] + body.transform_vector3(s.rest[i] - s.rest[i - cols]);
                    let keep_shape = lying * if s.lay[i % cols].1 < 0.5 { 1.6 } else { 1.0 };
                    let mut shape = (sewn - s.p[i]).clamp_length_max(0.012 + 0.028 * keep_shape) * (210.0 + 60.0 * keep_shape);
                    if let Some(g) = &goal {
                        shape = shape.lerp((g[i] - s.p[i]).clamp_length_max(0.06) * 420.0, sit);
                    }
                    // (upside down nothing holds it up: it's only kept tidy as it falls)
                    if let Some(f) = &fall {
                        shape = shape.lerp((f[i] - s.p[i]).clamp_length_max(0.05) * 90.0, over);
                    }
                    // the further it's thrown from how it hangs, the slower it goes on, and the more it's drawn back: it
                    // comes to rest softly instead of being stopped
                    let mut v = v;
                    let e = sewn - s.p[i];
                    let far = if def.stiff || ground.is_some() { 0.0 } else { (1.0 - over) * (e.length() / (s.drop[i] - s.drop[i - cols]).max(0.01) - 0.7).clamp(0.0, 1.0) };
                    if far > 0.0 {
                        let back = e.normalize_or_zero();
                        let away = (v - (s.p[i - cols] - s.prev[i - cols])).dot(back).min(0.0);
                        v -= back * (away * (1.0 - (-12.0 * far * h).exp()));
                        shape += back * (3.0 * far);
                    }
                    if def.hold > 0.0 && firm > 0.0 {
                        let whole = body.transform_point3(s.rest[i]);
                        let hold = def.hold * firm;
                        shape += (sewn.lerp(whole, 0.7) - s.p[i]).clamp_length_max(0.10) * hold;
                        // (against her, not against the room: it goes along when she does)
                        let with = (whole - self.body.transform_point3(s.rest[i])) / steps as f32;
                        v = with + (v - with) * (-1.5 * hold.sqrt() * h).exp();
                    }
                    s.prev[i] = s.p[i];
                    s.p[i] += v + (Vec3::NEG_Y * GRAVITY + shape) * (h * h);
                }
                for round in 0..8 {
                    for th in &s.threads {
                        let (a, b) = (s.p[th.a], s.p[th.b]);
                        let e = b - a;
                        let l = e.length().max(1e-6);
                        let lo = if th.across { th.lo * (1.0 - 0.3 * sit) } else { th.lo };
                        let (want, k) = if l > th.len * th.hi {
                            (th.len * th.hi, th.pull)
                        } else if l < th.len * lo {
                            (th.len * lo, th.push)
                        } else {
                            continue;
                        };
                        let fix = e * ((l - want) / l * k);
                        match (th.a < cols, th.b < cols) {
                            (false, false) => {
                                s.p[th.a] += fix * 0.5;
                                s.p[th.b] -= fix * 0.5;
                            }
                            (true, false) => s.p[th.b] -= fix,
                            (false, true) => s.p[th.a] += fix,
                            _ => {}
                        }
                    }
                    for &(a, b, way, min) in &s.order {
                        let c = a % cols;
                        let k = sit * s.lay[c].1.min(s.lay[c + 1].1);
                        let hang = body.transform_vector3(way);
                        let across = if k > 0.0 {
                            let w = ways(&body, (s.lay[c].0 + s.lay[c + 1].0 + if (s.lay[c].0 - s.lay[c + 1].0).abs() > 180.0 { 360.0 } else { 0.0 }) * 0.5).1;
                            hang.lerp(w * w.dot(hang).signum(), k).normalize_or(hang)
                        } else {
                            hang
                        };
                        let short = min - (s.p[b] - s.p[a]).dot(across);
                        if short > 0.0 {
                            s.p[a] -= across * (short * 0.5);
                            s.p[b] += across * (short * 0.5);
                        }
                    }
                    if round == 2 || round == 6 {
                        for &(a, b, d) in &s.apart {
                            let e = s.p[b] - s.p[a];
                            let l2 = e.length_squared();
                            if l2 < d * d {
                                let l = l2.sqrt().max(1e-5);
                                let fix = e * ((l - d) / l * 0.5);
                                s.p[a] += fix;
                                s.p[b] -= fix;
                            }
                        }
                    }
                    // a banner is weighted along its middle: it keeps to her centre line instead of sliding
                    // off sideways (unless she's hanging or falling askew)
                    if let Some(l) = &lap {
                        let side = body.x_axis.truncate().normalize_or(Vec3::X);
                        let k = 0.10 * (1.0 - 2.5 * side.y.abs()).max(lying);
                        for i in cols..s.p.len() {
                            // centred on the belt at the top, on her knees further down
                            let mid = body.w_axis.truncate().lerp(l.b, (0.6 + 0.4 * lying) * (i / cols) as f32 / (def.rows - 1) as f32);
                            let off = (s.p[i] - mid).dot(side) - s.rest[i].x;
                            s.p[i] -= side * (off * k);
                        }
                    }
                    for &(a, b) in &s.seams {
                        s.p[a] = (s.p[a] + s.p[b]) * 0.5;
                        s.p[b] = s.p[a];
                    }
                    for i in cols..s.p.len() {
                        if def.nodes[i] == NONE {
                            continue;
                        }
                        // never further from the belt than the cloth is long
                        let e = s.p[i] - s.pins[i % cols];
                        let max = s.drop[i] * 1.01;
                        if e.length_squared() > max * max {
                            s.p[i] = s.pins[i % cols] + e.normalize() * max;
                        }
                        let mut hit = false;
                        // (what lies on her thighs lies flat there, whatever her hips do)
                        let flat = sit > 0.5 && s.lay[i % cols].1 < 0.5 && cols > BANNER;
                        for (k, l) in now.iter().chain(&lap).enumerate().filter(|(k, _)| !flat || d.capsules.get(*k).is_none_or(|c| c.node != root)) {
                            if let Some(q) = l.push(s.p[i], s.near.get(i * now.len() + k).filter(|_| k < now.len()).map_or(def.margin, |n| n + (def.margin - n) * bent[k])) {
                                s.p[i] = q;
                                hit = true;
                            }
                        }
                        if cols <= BANNER {
                            for b in &boards {
                                if let Some(h) = b.over(s.p[i], 0.22).filter(|h| *h < def.margin && *h > -0.07) {
                                    s.p[i] += b.out * ((def.margin - h) * 0.5);
                                    hit = true;
                                }
                            }
                        }
                        // (a little at a time: a seat that comes up under the cloth lifts it, it doesn't throw it)
                        if let Some(mut q) = seat.map(|z| if def.stiff { Seat { front: z.front + ahead, ..z } } else { z }).and_then(|z| z.push(s.p[i], def.margin * 0.5)) {
                            q = s.p[i] + (q - s.p[i]).clamp_length_max(0.080);
                            s.prev[i] += q - s.p[i];
                            s.p[i] = q;
                            hit = true;
                        }
                        // cloth grips what it lies on
                        if hit && round == 7 {
                            s.prev[i] = s.prev[i].lerp(s.p[i], if cols <= BANNER { 0.08 } else { 0.6 });
                        }
                    }
                    for f in &s.feel {
                        for (k, l) in now.iter().enumerate() {
                            if f.at[0].0 < cols && d.capsules[k].node == root {
                                continue;
                            }
                            let q: Vec3 = f.at.iter().map(|x| s.p[x.0] * x.1).sum();
                            if let Some(to) = l.push(q, f.margin) {
                                shove(&mut s.p, &f.at, cols, to - q);
                                if round == 7 {
                                    for x in f.at.iter().filter(|x| x.0 >= cols) {
                                        s.prev[x.0] = s.prev[x.0].lerp(s.p[x.0], 0.3 * lying);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            pace_h = 1.0;
        }
        if !plain {
            // which way is out: away from the nearest part of her
            let inv = body.inverse();
            let mut i = 0;
            for q in self.panels.iter().flat_map(|s| &s.p) {
                if self.solid.mixed || self.seen.mixed {
                    let near = limbs.iter().map(|l| *q - l.near(*q)).min_by(|a, b| a.length_squared().total_cmp(&b.length_squared())).unwrap_or(Vec3::Z);
                    let o = inv.transform_vector3(near).normalize_or_zero();
                    self.solid.out[i] = o;
                    self.seen.out[i] = o;
                }
                i += 1;
            }
            self.solid.travel(&body, &mut self.panels.iter_mut().map(|s| &mut s.p).collect::<Vec<_>>(), &seams, dt);
        }
        // folds never quite stop shuffling: once she's been still for a moment the drawn cloth goes to
        // sleep, keeping only up with real changes, and wakes when she moves
        let went = std::mem::take(&mut self.carried);
        let far = |a: Vec3, b: Vec3| (a - went - b).length() / dt.max(1e-3);
        let pace = self.limbs.iter().zip(&limbs).map(|(a, b)| far(a.a, b.a).max(far(a.b, b.b))).fold(0.0, f32::max);
        self.calm = calmer(self.calm, pace, dt);
        self.still = if pace > 0.05 { (self.still - dt * 6.0).max(0.0) } else { (self.still + dt).min(2.0) };
        let awake = 1.0 - ((self.still - 1.0) / 0.8).clamp(0.0, 1.0);
        let (slack, rate) = (0.0006 + 0.02 * (1.0 - awake), 0.6 + 59.4 * awake);
        for (s, def) in self.panels.iter_mut().zip(&d.panels) {
            // (heavy plates may still be sliding when she's already still: not before they lie, too)
            let late = def.stiff && s.shown.iter().zip(&s.p).any(|(a, b)| (*a - *b).length_squared() > 0.02 * 0.02);
            let (slack, rate) = if late { (0.0006, 60.0) } else { (slack, rate) };
            for (q, p) in s.shown.iter_mut().zip(&s.p) {
                let d = *p - *q;
                let l = d.length();
                *q += d * (1.0 - (-rate * dt).exp()) * ((l - slack) / 0.003).clamp(0.0, 1.0);
            }
        }
        // a crease that a sudden move leaves is smoothed out just as far as it takes, and let go again over
        // the next moments (and so is cloth that starts out going through itself)
        let mut first = 0;
        for (s, def) in self.panels.iter_mut().zip(&d.panels) {
            let was = first..first + s.p.len();
            first = was.end;
            let limbs = &thighs(d, &limbs, def.cols <= BANNER);
            for c in 0..def.cols {
                s.shown[c] = s.p[c];
            }
            s.wait -= dt;
            let eased = if s.wait > 0.0 { s.iron } else { (s.iron - dt * 2.5).max(0.0) };
            let fine = |s: &PanelSim, q: &[Vec3]| s.creases(def, q).is_empty() && s.tangle(q).is_none();
            if eased == 0.0 && fine(s, &s.shown) {
                s.iron = 0.0;
                continue;
            }
            let flat = s.pressed(def, &body, ground, sit, over, limbs);
            // as little as will do; it isn't let go again while that would only bring the fault back
            let tries = [eased, s.iron].into_iter().chain((1..=32).map(|k| s.iron + k as f32 * 0.03125).take_while(|k| *k < 1.0)).chain([1.0]);
            let mut best: Option<(f32, Vec<Vec3>)> = None;
            for k in tries {
                let now = turned(&s.shown, &flat, def.cols, k);
                if fine(s, &now) {
                    best = Some((k, now));
                    break;
                }
                if best.is_none() && s.tangle(&now).is_none() {
                    best = Some((k, now));
                }
            }
            // (it can't be pressed flat just now: for the moment it stays as it was a frame ago)
            if best.as_ref().is_none_or(|b| !fine(s, &b.1)) {
                let old: Vec<Vec3> = self.seen.at[was].iter().map(|q| body.transform_point3(*q)).collect();
                if self.still < 2.0 && fine(s, &old) {
                    best = Some((1.0, old));
                }
            }
            // (even pressed flat it's in the way of itself: as sewn, then; but sitting, that would be right through the
            // seat, and upside down it would stand up: spread out round her, or hanging)
            let (k, now) = best.unwrap_or_else(|| {
                let sewn = || s.rest.iter().map(|q| body.transform_point3(*q)).collect::<Vec<Vec3>>();
                if sit > 0.5 {
                    return (1.0, flat.clone());
                }
                if over > 0.0 && !def.stiff {
                    let pins: Vec<Vec3> = s.rest[..def.cols].iter().map(|q| body.transform_point3(*q)).collect();
                    let ways = [over, 0.5, if over > 0.5 { 1.0 } else { 0.0 }, 0.35, 0.65];
                    if let Some(q) = ways.iter().map(|o| s.fallen(def, &body, &pins, *o)).find(|q| fine(s, q)) {
                        return (1.0, q);
                    }
                }
                (1.0, sewn())
            });
            if k > eased {
                s.wait = 0.6;
            }
            s.iron = k;
            // (the cloth itself follows, so that it comes out untangled)
            let pull = 1.0 - (-14.0 * k * dt).exp();
            let to = turned(&s.p, &flat, def.cols, pull);
            for i in def.cols..s.p.len() {
                let q = to[i];
                s.prev[i] = s.prev[i].lerp(q, pull) + (q - s.p[i]) * (1.0 - pull);
                s.p[i] = q;
            }
            s.drawn = Some(now);
        }
        // what's smoothed out all at once would be seen to jump: it gets there over the next few frames
        // (by way of shapes that have no crease and don't go through themselves, either). That's while she's held or
        // falls, when her clothes are thrown about; on the ground it only finishes
        for (s, def) in self.panels.iter_mut().zip(&d.panels).filter(|(_, p)| !p.stiff) {
            if s.eased.len() != s.p.len() || ground.is_some() && !s.late {
                continue;
            }
            let was: Vec<Vec3> = s.eased.iter().map(|q| body.transform_point3(*q)).collect();
            // (as often as it likes while she's going over; once she hangs or stands, only one more time)
            s.tried &= over <= 0.01 || over >= 0.99;
            if s.held > 0.25 && !s.tried && self.turning > 0.0 {
                (s.spread, s.held, s.tried) = (SPREAD, 0.0, true);
            }
            s.spread -= dt;
            let aside = (s.spread > 0.0).then(|| {
                let pins: Vec<Vec3> = s.rest[..def.cols].iter().map(|q| body.transform_point3(*q)).collect();
                s.fallen(def, &body, &pins, 0.5)
            });
            let want = aside.as_ref().or(s.drawn.as_ref()).unwrap_or(&s.shown);
            let far = (def.cols..want.len()).filter(|i| def.nodes[*i] != NONE).map(|i| (want[i] - was[i]).length()).fold(0.0, f32::max);
            let most = (s.speed + 90.0 * dt) * dt;
            s.late = far > if ground.is_some() { 0.04 } else if s.late { 0.015 } else { most.max(0.02) };
            if !s.late {
                s.tried = false;
                continue;
            }
            let k = (most / far).min(1.0 - (-if ground.is_some() { 20.0 } else { 10.0 } * dt).exp());
            let fine = |q: &[Vec3]| s.creases(def, q).is_empty() && s.tangle(q).is_none();
            let try_all = |to: &[Vec3], straight: bool, ks: &[f32]| {
                ks.iter().filter(|k| **k < 0.9).find_map(|&k| {
                    let mut now = if straight { was.iter().zip(to).map(|(a, b)| a.lerp(*b, k)).collect() } else { turned(&was, to, def.cols, k) };
                    now[..def.cols].copy_from_slice(&want[..def.cols]);
                    let step = now.iter().zip(&was).map(|(a, b)| (*a - *b).length()).fold(0.0, f32::max);
                    (step < 1.4 * most.max(k * far) && fine(&now)).then_some(now)
                })
            };
            let ks = [k, 0.6 * k];
            // (straight there; or else by way of how it hangs when nothing's the matter)
            let to = try_all(want, false, &ks).or_else(|| try_all(want, true, &ks)).or_else(|| {
                let flat = s.pressed(def, &body, ground, sit, over, &thighs(d, &limbs, def.cols <= BANNER));
                try_all(&flat, false, &[k, 0.6 * k, 0.3 * k])
            });
            // (or point by point, each only as far as it can go: but not for ever, if it's caught)
            let held = if to.is_some() { (s.held - dt).max(0.0) } else { s.held + dt };
            let to = to.or_else(|| {
                // (after that, it has all the time it needs)
                (held < if s.tried { 1.5 } else { 0.35 }).then(|| {
                    let mut now = was.clone();
                    now[..def.cols].copy_from_slice(&want[..def.cols]);
                    for i in def.cols..now.len() {
                        if def.nodes[i] == NONE {
                            continue;
                        }
                        let old = now[i];
                        for k in [1.5 * k, 0.6 * k] {
                            now[i] = old.lerp(want[i], k);
                            if s.creases(def, &now).is_empty() && s.tangle_of(&now, Some(i)).is_none() {
                                break;
                            }
                            now[i] = old;
                        }
                    }
                    now
                })
            }).filter(|q| fine(q)).or_else(|| try_all(want, false, &[2.0 * k, 3.0 * k]));
            let stay = (to.is_none() && self.turning > 0.0 && held < 1.5).then(|| {
                let mut now = was.clone();
                now[..def.cols].copy_from_slice(&want[..def.cols]);
                now
            });
            // (or what's pushed it out of her has left it in a tangle: as little as will do to be free of that again)
            let stay = stay.and_then(|q| {
                let goals: Vec<Vec<Vec3>> = [0.5, over, 0.0, 1.0].iter().map(|o| s.fallen(def, &body, &want[..def.cols], *o)).collect();
                let tries = [0.01, 0.03, 0.06, 0.1, 0.15, 0.2, 0.3, 0.4, 0.55, 0.7, 0.85].into_iter().flat_map(|k| goals.iter().map(move |g| (g, k)).collect::<Vec<_>>());
                let moved = tries.flat_map(|(g, k)| {
                    let mut a = turned(&q, g, def.cols, k);
                    let mut b: Vec<Vec3> = q.iter().zip(g).map(|(a, b)| a.lerp(*b, k)).collect();
                    a[..def.cols].copy_from_slice(&want[..def.cols]);
                    b[..def.cols].copy_from_slice(&want[..def.cols]);
                    [a, b]
                });
                std::iter::once(q.clone()).chain(moved).find(|q| fine(q))
            });
            s.held = held;
            if to.is_some() {
                s.drawn = to;
            } else if let Some(now) = stay {
                // (no way on just now: it waits, and then tries the other way)
                s.drawn = Some(now);
                // (not done yet)
                self.turning = self.turning.max(0.3);
            }
        }
        if !plain {
            let mut drawn: Vec<Vec<Vec3>> = self.panels.iter_mut().map(|s| s.drawn.take().unwrap_or_else(|| s.shown.clone())).collect();
            let want = drawn.clone();
            self.seen.travel(&body, &mut drawn.iter_mut().collect::<Vec<_>>(), &seams, dt);
            // a piece that was stopped so awkwardly that it's folded up is better off where it wanted to be
            let mut first = 0;
            for ((s, def), (w, q)) in self.panels.iter().zip(&d.panels).zip(want.iter().zip(&mut drawn)) {
                if w != q && (!s.creases(def, q).is_empty() || s.tangle(q).is_some()) {
                    q.clone_from(w);
                    let inv = body.inverse();
                    for (a, w) in self.seen.at[first..].iter_mut().zip(w) {
                        *a = inv.transform_point3(*w);
                    }
                    self.seen.mixed = true;
                }
                first += w.len();
            }
            // the cloth feels what stopped it
            for (s, (w, q)) in self.panels.iter_mut().zip(want.iter().zip(&drawn)) {
                for i in 0..s.p.len() {
                    let e = (q[i] - w[i]) * (1.0 - (-20.0 * dt).exp());
                    s.p[i] += e;
                    s.prev[i] += e;
                }
            }
            #[cfg(test)]
            {
                self.short = want.iter().flatten().zip(drawn.iter().flatten()).map(|(a, b)| (*a - *b).length()).fold(0.0, f32::max);
            }
            self.panels.iter_mut().zip(drawn).for_each(|(s, q)| s.drawn = Some(q));
        }
        self.limbs = limbs;
        self.body = body;

        // bones: at the cloth's points, turned with its surface
        let heavy = m.node("Sword").is_some();
        let turn0 = Mat3::from_mat4(body);
        let alone = self.panels.len() == 1;
        for (s, def) in self.panels.iter_mut().zip(&d.panels) {
            let drawn = s.drawn.take();
            let mut shown = drawn.unwrap_or_else(|| s.shown.clone());
            // squeezed between a leg and what's under it, it's drawn lying on top, never sunk in
            // (only under leg armour, and once he lies still: anyone else's comes out by itself)
            if let (Some(z), true) = (&seat, lying >= 1.0 && heavy) {
                for q in shown.iter_mut().skip(def.cols).filter(|q| q.z < z.front - 0.02 && q.y < z.y) {
                    q.y = z.y;
                }
            }
            let (cols, rows) = (def.cols, def.rows);
            // (metal shows it more than cloth does when it's drawn a little late)
            let before = if def.stiff { shown.clone() } else { Vec::new() };
            for _ in 0..if def.stiff { 6 } else { 0 } {
                for f in &s.feel {
                    for (k, l) in self.limbs.iter().enumerate() {
                        if f.at[0].0 < cols && d.capsules[k].node == root {
                            continue;
                        }
                        let q: Vec3 = f.at.iter().map(|x| shown[x.0] * x.1).sum();
                        if let Some(to) = l.push(q, f.margin) {
                            shove(&mut shown, &f.at, cols, to - q);
                        }
                    }
                }
                for i in cols..shown.len() {
                    let (up, l) = (shown[i - cols], s.drop[i] - s.drop[i - cols]);
                    shown[i] = up + (shown[i] - up).normalize_or(Vec3::NEG_Y) * l;
                    if let Some(z) = seat.filter(|z| shown[i].z < z.front + ahead && shown[i].y > z.y - 0.15) {
                        shown[i].y = shown[i].y.max(z.y + def.margin * 0.5);
                    }
                }
            }
            // (as far as it can go without the plates getting in each other's way)
            if def.stiff && shown != before {
                let fine = |q: &[Vec3]| s.creases(def, q).is_empty() && s.tangle(q).is_none();
                // (once she's still, it stays the way it is)
                let most = (s.off + dt * 4.0 * awake).min(1.0);
                let to = std::mem::take(&mut shown);
                s.off = [1.0, 0.8, 0.6, 0.4, 0.2].iter().map(|k| k * most).find(|k| fine(&turned(&before, &to, cols, *k))).unwrap_or(0.0);
                shown = turned(&before, &to, cols, s.off);
            }
            // (a robe or skirt over a raised leg is drawn round it, not in it, and on the seat, not in that, unless
            // that would crease it)
            if def.open || alone && !def.stiff && cols > BANNER {
                let legs: Vec<Limb> = self.limbs.iter().enumerate().filter(|(k, _)| d.capsules[*k].node != root).map(|(_, l)| *l).collect();
                // (point by point, each only as far as it can go without a crease)
                let on = seat.filter(|_| !def.open);
                let deep: Vec<usize> = (cols * 2..shown.len()).filter(|&i| legs.iter().any(|l| l.push(shown[i], 0.0).is_some()) || on.is_some_and(|z| z.push(shown[i], 0.0).is_some())).collect();
                let whole = |q: &[Vec3]| s.creases(def, q).is_empty() && s.tangle(q).is_none();
                if !deep.is_empty() {
                    let mut all = shown.clone();
                    let out = |q: Vec3| {
                        let q = legs.iter().fold(q, |q, l| l.push(q, def.margin.min(0.01) * 0.5).unwrap_or(q));
                        on.and_then(|z| z.push(q, 0.002)).unwrap_or(q)
                    };
                    deep.iter().for_each(|&i| all[i] = out(all[i]));
                    if whole(&all) {
                        shown = all;
                    } else {
                        for &i in deep.iter().chain(&deep) {
                            let (was, to) = (shown[i], out(shown[i]));
                            for k in [1.0, 0.75, 0.5, 0.25, 0.0] {
                                shown[i] = was.lerp(to, k);
                                if k == 0.0 || s.creases(def, &shown).is_empty() && s.tangle_of(&shown, Some(i)).is_none() {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            let inv = body.inverse();
            let now: Vec<Vec3> = shown.iter().map(|q| inv.transform_point3(*q)).collect();
            if s.eased.len() == now.len() {
                let went = now.iter().zip(&s.eased).enumerate().filter(|(i, _)| *i >= cols && def.nodes[*i] != NONE).map(|(_, (a, b))| (*a - *b).length()).fold(0.0, f32::max);
                s.speed = went / dt.max(1e-3);
            }
            s.eased = now;
            #[cfg(test)]
            {
                s.last = shown.clone();
            }
            for r in 0..rows {
                for c in 0..cols {
                    let i = r * cols + c;
                    if def.nodes[i] == NONE {
                        continue;
                    }
                    // the neighbour that way, or the point itself where the cloth ends
                    let or = |j: usize| if def.nodes[j] == NONE || def.cut(i, j) { i } else { j };
                    let turn = if def.stiff {
                        // the plate from here to the next row (the last bone: like the plate it ends)
                        let k = r.min(rows - 2) * cols;
                        let (a, b) = (k + c.saturating_sub(1), k + (c + 1).min(cols - 1));
                        let side = |q: &[Vec3]| q[b + cols] - q[a + cols];
                        frame(shown[k + cols + c] - shown[k + c], side(&shown)) * frame(s.rest[k + cols + c] - s.rest[k + c], side(&s.rest)).transpose()
                    } else if r == 0 {
                        turn0
                    } else {
                        let (u, w) = ((r - 1) * cols + c, or((r + 1).min(rows - 1) * cols + c));
                        let (x, y) = (or(r * cols + c.saturating_sub(1)), or(r * cols + (c + 1).min(cols - 1)));
                        frame(shown[w] - shown[u], shown[y] - shown[x]) * frame(s.rest[w] - s.rest[u], s.rest[y] - s.rest[x]).transpose()
                    };
                    let n = def.nodes[i];
                    world[n] = Mat4::from_mat3(turn) * Mat4::IDENTITY;
                    world[n].w_axis = if r == 0 { s.p[i] } else { shown[i] }.extend(1.0);
                }
            }
        }
        for ((now, def), lift) in self.plates.iter_mut().zip(&d.plates).zip(&mut self.lift) {
            let hinge = body.transform_point3(m.nodes[def.node].t);
            // swing with the limb, but don't twist with it
            let along = d.capsules.iter().find(|c| c.node == def.limb).map_or(Vec3::NEG_Y, |c| (c.b - c.a).normalize_or(Vec3::NEG_Y));
            let upright = Quat::from_mat3(&turn0);
            let swing = Quat::from_rotation_arc((upright * along).normalize(), world[def.limb].transform_vector3(along).normalize_or(Vec3::NEG_Y));
            let mut q = Quat::IDENTITY.slerp(swing, def.follow) * upright;
            for _ in 0..12 {
                // the point that's deepest in something turns the plate about its hinge until it's out
                let worst = def
                    .points
                    .iter()
                    .flat_map(|p| {
                        let w = hinge + q * *p;
                        let a = self.limbs.iter().filter_map(move |l| l.push(w, def.margin)).map(move |x| (w, x));
                        a.chain(seat.filter(|z| w.y < z.y + 0.004 && w.z < z.front + 0.05).map(|z| (w, w.with_y(z.y + 0.004))))
                    })
                    .max_by(|a, b| (a.1 - a.0).length().total_cmp(&(b.1 - b.0).length()));
                let Some((w, x)) = worst.filter(|(w, x)| (*x - *w).length() > 5e-4) else { break };
                let turn = Quat::from_rotation_arc((w - hinge).normalize_or(Vec3::NEG_Y), (x - hinge).normalize_or(Vec3::NEG_Y));
                q = (Quat::IDENTITY.slerp(turn, 0.8) * q).normalize();
            }
            // ease into it, so that plates settle rather than snap
            let q = match now {
                Some(old) => old.slerp(q, 1.0 - (-18.0 * dt).exp()),
                None => q,
            };
            *now = Some(q);
            // its straps give: it rides on top of the skirt, however that lies
            let mut need = 0.0f32;
            if let Some(b) = Board::new(def, hinge, q, limb_of(&self.limbs, def.limb).as_ref()) {
                for (s, panel) in self.panels.iter().zip(&d.panels).filter(|(_, p)| p.cols > BANNER) {
                    for i in (panel.cols..s.shown.len()).filter(|i| panel.nodes[*i] != NONE) {
                        let p = world[panel.nodes[i]].w_axis.truncate();
                        need = need.max(b.over(p, 0.12).filter(|h| h.abs() < 0.07).map_or(0.0, |h| h + 0.006));
                    }
                }
                *lift += (need.min(0.05) - *lift) * (1.0 - (-18.0 * dt).exp());
                world[def.node] = Mat4::from_rotation_translation(q, hinge + b.out * *lift);
            } else {
                world[def.node] = Mat4::from_rotation_translation(q, hinge);
            }
        }
    }
}

#[cfg(test)]
impl Cloth {
    /// (pieces of cloth going through any other, in all her clothes; panels being smoothed out)
    pub fn sewn_crossings(&self) -> Vec<(usize, usize)> {
        let of = |mut i: usize| {
            for (k, s) in self.panels.iter().enumerate() {
                if i < s.p.len() {
                    return k;
                }
                i -= s.p.len();
            }
            99
        };
        self.seen.contacts.crossings(&self.seen.sewn).iter().map(|&(a, b)| (of(self.seen.contacts.corners(a)[0]), of(self.seen.contacts.corners(b)[0]))).collect()
    }
    pub fn stats(&self) -> (Vec<(usize, usize)>, usize) {
        let all: Vec<Vec3> = self.panels.iter().flat_map(|s| s.last.iter().copied()).collect();
        let mut v: Vec<(usize, usize)> = self.seen.contacts.crossings(&all).iter().map(|&(a, b)| (self.piece(self.seen.contacts.corners(a)[0]), self.piece(self.seen.contacts.corners(b)[0]))).collect();
        v.sort_unstable();
        v.dedup();
        (v, self.panels.iter().filter(|s| s.iron > 0.0).count())
    }
    fn piece(&self, mut i: usize) -> usize {
        self.panels.iter().position(|s| {
            let here = i < s.p.len();
            i = i.wrapping_sub(s.p.len());
            here
        }).unwrap_or(99)
    }

    /// Where the cloth goes through itself, and where it's creased or crumpled: (places, places, which).
    pub fn faults(&self, d: &ClothDef) -> (usize, usize, String) {
        let (mut through, mut creased, mut what) = (0, 0, String::new());
        for (pi, (s, def)) in self.panels.iter().zip(&d.panels).enumerate() {
            let p = &s.last;
            if let Some((a, b)) = s.tangle(p) {
                through += 1;
                let n = |i: usize| (s.tris[i][0] / def.cols, s.tris[i][0] % def.cols);
                what = format!("panel {pi}: (row, col) {:?} with {:?}, ironed {:.2}", n(a), n(b), s.iron);
            }
            let c = s.creases(def, p);
            creased += c.len();
            if let (0, Some(i)) = (through, c.first()) {
                what = format!("panel {pi}: row {} col {}, ironed {:.2}", i / def.cols, i % def.cols, s.iron);
            }
        }
        (through, creased, what)
    }
}

#[cfg(test)]
mod tests {
    use crate::anim;
    use crate::rig::Rig;
    use glam::{Quat, Vec3};

    /// She stands on a ledge, sits down on it and stays there: the cloth must end up on top of the seat
    /// or in front of it, outside her legs, and still. At any frame rate.
    #[test]
    fn skirt_rests_on_the_seat() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or_else(|_| "Medea.vrm".into());
        let m = crate::model::load(&path).expect("model");
        let Some(def) = &m.cloth else { return };
        let mut rig = Rig::new(&m);
        let met = anim::metrics(&m, &rig);
        let look = (0.0, 0.0);
        let seat = 1.0;
        let mut worst = (0.0f32, 0.0f32, 0.0f32);
        for (name, end) in [("sitting", anim::sit(0.3, &met, look, 3.0)), ("cross-legged", anim::sit_cross(0.3, 5.0, 12.0, &met, look)), ("on her stomach", anim::lie_belly(0.3, 5.0, 12.0, &met, look, 1.0))] {
            for fps in [240.0f32, 165.0, 144.0, 60.0, 20.0] {
                rig.ground = Some(seat);
                let mut before = Vec::new();
                let frames = (4.0 * fps) as usize;
                for k in 0..=frames {
                    let p = anim::idle(0.6, look).blend(&end, (k as f32 / fps).min(1.0));
                    rig.reset_pose(&m);
                    anim::apply(&m, &mut rig, &p);
                    rig.root = anim::place_standing(&m, Vec3::new(0.0, seat, 0.0) + p.offset, 10.0, Quat::IDENTITY, p.body, met.hips_h);
                    rig.update_world(&m);
                    if k == 0 {
                        rig.reset_springs();
                    }
                    rig.simulate_springs(&m, 1.0 / fps);
                    if k + 1 == frames {
                        before = def.panels.iter().flat_map(|p| p.nodes.iter().filter(|n| **n != super::NONE).map(|&n| rig.pos(n))).collect();
                    }
                }
                let mut i = 0;
                let (mut fast, mut low, mut deep) = (0.0f32, 0.0f32, (0.0f32, ""));
                for p in &def.panels {
                    for (j, &n) in p.nodes.iter().enumerate().filter(|(_, n)| **n != super::NONE) {
                        let q = rig.pos(n);
                        assert!(q.is_finite());
                        let moved = (q - before[i]).length() * fps;
                        fast = fast.max(moved);
                        i += 1;
                        if j < 2 * p.cols {
                            continue; // sewn to the belt
                        }
                        if name != "on her stomach" {
                            assert!(q.y < rig.pos(p.nodes[j % p.cols]).y + 0.12, "{name} at {fps}: cloth stands up from her belt: panel of {} columns, point {j}, {:.3} above", p.cols, q.y - rig.pos(p.nodes[j % p.cols]).y);
                        }
                        if q.z < crate::brain::TASKBAR_FRONT_Z - 0.02 {
                            low = low.max(seat - q.y);
                            if seat - q.y > 0.01 && std::env::var_os("MEDEA_TEST_VERBOSE").is_some() {
                                println!("  {name} at {fps}: row {} column {} is {:.3} below the seat, at {q:.2}", j / p.cols, j % p.cols, seat - q.y);
                            }
                        }
                        if q.y < seat + 0.05 {
                            continue; // she's lying on it
                        }
                        for c in &def.capsules {
                            let (a, b) = (rig.world[c.node].transform_point3(c.a), rig.world[c.node].transform_point3(c.b));
                            let t = ((q - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
                            let inside = c.ra + (c.rb - c.ra) * t - (q - a.lerp(b, t)).length();
                            if inside > 0.02 && std::env::var_os("MEDEA_TEST_VERBOSE").is_some() {
                                println!("  {name} at {fps}: row {} column {} is {inside:.3} in {} ({t:.2} along), at {q:.2}", j / p.cols, j % p.cols, m.nodes[c.node].name);
                            }
                            if inside > deep.0 {
                                deep = (inside, &m.nodes[c.node].name);
                            }
                        }
                    }
                }
                println!("{name} at {fps} fps: moving {fast:.3} m/s, {low:.3} m below the seat, {:.3} m into {}", deep.0, deep.1);
                worst = (worst.0.max(fast), worst.1.max(low), worst.2.max(deep.0));
            }
        }
        assert!(worst.0 < 0.1 && worst.1 < 0.01 && worst.2 < 0.02, "see above: {worst:?}");
    }

    /// How long her clothes take to work out, at worst: there's a frame to draw as well.
    #[test]
    fn clothes_are_quick() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or_else(|_| "Medea.vrm".into());
        let m = crate::model::load(&path).expect("model");
        if m.cloth.is_none() {
            return;
        }
        let mut rig = Rig::new(&m);
        let met = anim::metrics(&m, &rig);
        let look = (0.0, 0.0);
        for (name, ground) in [("sitting", Some(1.0)), ("cross-legged", Some(1.0)), ("on her stomach", Some(1.0)), ("standing", None)] {
            let mut times = Vec::new();
            for k in 0..360 {
                let t = k as f32 / 120.0;
                let end = match name {
                    "sitting" => anim::sit(t, &met, look, 3.0),
                    "cross-legged" => anim::sit_cross(t, 5.0, 12.0, &met, look),
                    "standing" => anim::idle(t, look),
                    _ => anim::lie_belly(t, 5.0, 12.0, &met, look, 1.0),
                };
                let p = anim::idle(0.6, look).blend(&end, t.min(1.0));
                rig.ground = ground;
                rig.reset_pose(&m);
                anim::apply(&m, &mut rig, &p);
                rig.root = anim::place_standing(&m, Vec3::new(0.0, 1.0, 0.0) + p.offset, 10.0, Quat::IDENTITY, p.body, met.hips_h);
                rig.update_world(&m);
                if k == 0 {
                    rig.reset_springs();
                }
                let from = std::time::Instant::now();
                rig.simulate_springs(&m, 1.0 / 120.0);
                times.push(from.elapsed().as_secs_f32() * 1000.0);
            }
            times.sort_by(f32::total_cmp);
            println!("{name}: {:.2} ms a frame, one in ten over {:.2} ms, at most {:.2} ms", times.iter().sum::<f32>() / 360.0, times[324], times[359]);
        }
    }

    /// Dragged about by any part of her, plates of armour stay out of her legs (as they're really shaped).
    #[test]
    fn plates_stay_out_of_her_legs() {
        use crate::anim::Part;
        use crate::brain::{Brain, Placement, Region, Surface, SurfaceId};
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or_else(|_| "Medea.vrm".into());
        let m = crate::model::load(&path).expect("model");
        let Some(def) = m.cloth.as_ref().filter(|d| d.panels.iter().any(|p| p.stiff)) else { return };
        let mut rig = Rig::new(&m);
        let met = anim::metrics(&m, &rig);
        rig.reset_pose(&m);
        rig.root = glam::Mat4::IDENTITY;
        rig.update_world(&m);
        rig.skin(&m);
        // her legs: how far out they reach, by height and direction
        const N: usize = 24;
        let legs: Vec<(usize, Quat, f32)> = [("leftUpperLeg", "leftLowerLeg"), ("leftLowerLeg", "leftFoot"), ("rightUpperLeg", "rightLowerLeg"), ("rightLowerLeg", "rightFoot")]
            .iter()
            .map(|(a, b)| {
                let (n, d) = (m.humanoid[*a], rig.pos(m.humanoid[*b]) - rig.pos(m.humanoid[*a]));
                (n, Quat::from_rotation_arc(rig.world[n].inverse().transform_vector3(d).normalize(), Vec3::NEG_Y), d.length())
            })
            .collect();
        let place = |v: Vec3, l: f32| {
            let t = -v.y / l;
            let a = (v.x.atan2(v.z) / std::f32::consts::TAU + 0.5) * N as f32;
            (0.12..0.97).contains(&t).then_some(((t * N as f32) as usize, a as usize % N, v.x.hypot(v.z)))
        };
        let of = |p: &crate::model::Primitive, v: usize| p.joints[v][(0..4).max_by(|a, b| p.weights[v][*a].total_cmp(&p.weights[v][*b])).unwrap()] as usize;
        let mut shape = [[[0f32; N]; N]; 4];
        let mut metal = Vec::new();
        for (pi, p) in m.prims.iter().enumerate() {
            for v in 0..p.positions.len() {
                let n = of(p, v);
                if let Some(k) = legs.iter().position(|l| l.0 == n) {
                    let q = legs[k].1 * rig.world[n].inverse().transform_point3(rig.verts[pi][v].pos.into());
                    if let Some((t, a, r)) = place(q, legs[k].2).filter(|x| x.2 < 0.12) {
                        shape[k][t][a] = shape[k][t][a].max(r);
                    }
                } else if v % 3 == 0 && def.moves(n) {
                    metal.push((pi, v));
                }
            }
        }
        let regions = vec![Region { x0: 0.0, x1: 40.0, y0: 0.0, y1: 9.5 }];
        let surfaces = vec![Surface { id: SurfaceId::Floor(0), y: 1.0, x0: 0.0, x1: 40.0, win_x: 0.0 }];
        let (dt, at) = (1.0 / 60.0, glam::Vec2::new(20.0, 5.0));
        let (mut worst, mut sum) = (0f32, 0f32);
        let parts = [Part::Head, Part::LeftArm, Part::RightArm, Part::LeftLeg, Part::RightLeg, Part::Body];
        for part in parts {
            fastrand::seed(5);
            let mut b = Brain::new(regions.clone(), glam::Vec2::new(20.0, 1.2));
            let (mut most, mut all, mut n) = (0f32, 0f32, 0);
            for f in 0..510 {
                let t = f as f32 * dt - 2.5;
                if f == 150 {
                    b.grab(part, at, 20.0, 0.0);
                } else if t > 0.0 {
                    let k = if t < 3.0 { 1.0 } else { 0.35 };
                    b.cursor_moved(at + k * glam::Vec2::new(1.5 * (t * 3.0).sin(), 0.8 * (t * 2.1).sin()), None);
                }
                let (pose, placement) = b.update(dt, &surfaces, &met);
                let prev = rig.pos(m.humanoid["hips"]);
                rig.reset_pose(&m);
                anim::apply(&m, &mut rig, &pose);
                rig.root = match placement {
                    Placement::Standing { pos, yaw, tilt, body } => anim::place_standing(&m, pos, yaw, tilt, body, met.hips_h),
                    Placement::Hanging { part, cursor, swing, flip, side, start } => anim::place_hanging(&m, &mut rig, part, cursor, swing, flip, side, start).0,
                };
                rig.update_world(&m);
                let went = rig.pos(m.humanoid["hips"]) - prev;
                if f == 0 || went.length() > 1.5 {
                    rig.reset_springs();
                } else {
                    rig.carry_springs(went, 0.3, dt);
                }
                rig.ground = b.ground();
                rig.simulate_springs(&m, dt);
                if t < 0.0 || f % 4 != 0 {
                    continue;
                }
                rig.skin(&m);
                let mut deep = 0f32;
                for (k, l) in legs.iter().enumerate() {
                    let inv = rig.world[l.0].inverse();
                    for &(pi, v) in &metal {
                        if let Some((t, a, r)) = place(l.1 * inv.transform_point3(rig.verts[pi][v].pos.into()), l.2) {
                            deep = deep.max(shape[k][t][a] - r);
                        }
                    }
                }
                (most, all, n) = (most.max(deep), all + deep, n + 1);
            }
            println!("held by {part:?}: {:.1} cm into a leg at most, {:.1} cm on average", most * 100.0, all / n as f32 * 100.0);
            (worst, sum) = (worst.max(most), sum + all / n as f32);
        }
        let mean = sum / parts.len() as f32;
        assert!(worst < 0.09 && mean < 0.014, "plates in her legs: {:.1} cm at most, {:.1} cm on average", worst * 100.0, mean * 100.0);
    }
}
