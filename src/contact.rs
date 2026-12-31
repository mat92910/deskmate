// SPDX-FileCopyrightText: Copyright (c) 2025-2026 The Newton Developers
// SPDX-License-Identifier: Apache-2.0
// Adapted and modified (ported to Rust, for small cages on the CPU) from Newton
// (https://github.com/newton-physics/newton) by way of NeDO (https://github.com/zhojyu/nedo).

//! Cloth that can't go through cloth: "divide and truncate". Before the cloth moves, every two pieces of
//! it that are near each other get a plane between them, and neither may move past it. So it isn't
//! repaired after it has gone through itself; it never does.

use glam::Vec3;

/// Pieces closer than this are watched (m).
const REACH: f32 = 0.036;
/// How much of the way to a plane a point may go at once.
const GAMMA: f32 = 0.85;
const TINY: f32 = 1e-9;

/// Half the thickness of the cloth (m): how near to its side of a plane a point may come.
const THICK: f32 = 0.0006;

pub struct Contacts {
    tris: Vec<[usize; 3]>,
    edges: Vec<[usize; 2]>,
    points: Vec<usize>,
    /// near pairs, (point, triangle, gap) and (edge, edge, gap), and where everything was when they were found
    vt: Vec<(u32, u32, f32)>,
    ee: Vec<(u32, u32, f32)>,
    seen: Vec<Vec3>,
    /// which piece of clothing each point belongs to (empty: watch all of it against all of it)
    piece: Vec<u8>,
    /// points of cloth that's gone through other cloth: they don't hold one another back until it's out again
    pub loose: Vec<bool>,
}

/// A direction in which all of `a` lies beyond all of `b`: (direction, the furthest point of `b`, the gap).
fn certify(axis: Vec3, a: &[Vec3], b: &[Vec3]) -> Option<(Vec3, Vec3, f32)> {
    let l = axis.length();
    if l <= TINY {
        return None;
    }
    let n = axis / l;
    let o = b[0];
    let low = a.iter().map(|p| n.dot(*p - o)).fold(f32::MAX, f32::min);
    let (mut high, mut at) = (0.0, o);
    for p in &b[1..] {
        let d = n.dot(*p - o);
        if d > high {
            (high, at) = (d, *p);
        }
    }
    (low > high).then_some((n, at, low - high))
}

fn best(axes: impl IntoIterator<Item = Vec3>, a: &[Vec3], b: &[Vec3], enough: f32) -> Option<(Vec3, Vec3, f32)> {
    let mut best: Option<(Vec3, Vec3, f32)> = None;
    for (k, x) in axes.into_iter().enumerate() {
        if let Some(s) = certify(x, a, b).or_else(|| certify(-x, a, b)) {
            if best.is_none_or(|q| s.2 > q.2) {
                best = Some(s);
            }
        }
        if k == 0 && best.is_some_and(|q| q.2 >= enough) {
            break;
        }
    }
    best
}

fn cross(u: Vec3, v: Vec3) -> Vec3 {
    let c = u.cross(v);
    if c.length_squared() <= 1e-8 * u.length_squared() * v.length_squared() { Vec3::ZERO } else { c.normalize_or_zero() }
}

fn on_segment(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let d = b - a;
    a + d * ((p - a).dot(d) / d.length_squared().max(1e-18)).clamp(0.0, 1.0)
}

fn on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let (ab, ac) = (b - a, c - a);
    let n = ab.cross(ac);
    let q = n.length_squared();
    if q > 0.0 {
        let v = (p - a).cross(ac).dot(n) / q;
        let w = ab.cross(p - a).dot(n) / q;
        if v >= 0.0 && w >= 0.0 && v + w <= 1.0 {
            return a + ab * v + ac * w;
        }
    }
    [on_segment(p, a, b), on_segment(p, b, c), on_segment(p, c, a)].into_iter().min_by(|x, y| (*x - p).length_squared().total_cmp(&(*y - p).length_squared())).unwrap()
}

/// Nearest points of two segments.
pub fn between(a0: Vec3, a1: Vec3, b0: Vec3, b1: Vec3) -> (Vec3, Vec3) {
    let (d, e, r) = (a1 - a0, b1 - b0, a0 - b0);
    let (dd, ee, de, dr, er) = (d.length_squared(), e.length_squared(), d.dot(e), d.dot(r), e.dot(r));
    let den = dd * ee - de * de;
    let s = if den > 1e-12 * dd * ee { ((de * er - ee * dr) / den).clamp(0.0, 1.0) } else { 0.0 };
    let b = on_segment(a0 + d * s, b0, b1);
    let a = on_segment(b, a0, a1);
    (a, on_segment(a, b0, b1))
}

fn separate_vt(v: Vec3, t: [Vec3; 3], eps: f32) -> Option<(Vec3, Vec3, f32)> {
    let [a, b, c] = t;
    let n = cross(b - a, c - a);
    best([v - on_triangle(v, a, b, c), n, n.cross(b - a), n.cross(c - a), n.cross(c - b)], &[v], &t, 2.0 * eps)
}

fn separate_ee(a: [Vec3; 2], b: [Vec3; 2], eps: f32) -> Option<(Vec3, Vec3, f32)> {
    let (p, q) = between(a[0], a[1], b[0], b[1]);
    let (da, db, x) = (a[1] - a[0], b[1] - b[0], p - q);
    let off = |x: Vec3, d: Vec3| x - d * (x.dot(d) / d.length_squared().max(1e-18));
    let axes = [
        x,
        cross(db, da),
        a[0] - on_segment(a[0], b[0], b[1]),
        a[1] - on_segment(a[1], b[0], b[1]),
        on_segment(b[0], a[0], a[1]) - b[0],
        on_segment(b[1], a[0], a[1]) - b[1],
        off(x, da),
        off(x, db),
    ];
    best(axes, &a, &b, 2.0 * eps)
}

impl Contacts {
    pub fn new(tris: Vec<[usize; 3]>, piece: Vec<u8>) -> Self {
        let mut edges: Vec<[usize; 2]> = tris.iter().flat_map(|t| [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]]).map(|[a, b]| [a.min(b), a.max(b)]).collect();
        edges.sort_unstable();
        edges.dedup();
        let mut points: Vec<usize> = tris.iter().flatten().copied().collect();
        points.sort_unstable();
        points.dedup();
        Contacts { tris, edges, points, vt: Vec::new(), ee: Vec::new(), seen: Vec::new(), piece, loose: Vec::new() }
    }

    /// Find what's near what.
    fn look(&mut self, x: &[Vec3]) {
        type Box = (Vec3, Vec3, u32);
        let pad = Vec3::splat(REACH * 0.5);
        let bound = |ix: &[usize], k: usize| -> Box {
            let (mut lo, mut hi) = (x[ix[0]], x[ix[0]]);
            for &i in &ix[1..] {
                lo = lo.min(x[i]);
                hi = hi.max(x[i]);
            }
            (lo - pad, hi + pad, k as u32)
        };
        let sorted = |mut v: Vec<Box>| {
            v.sort_unstable_by(|a, b| a.0.y.total_cmp(&b.0.y));
            v
        };
        let meet = |a: &Box, b: &Box| a.0.cmple(b.1).all() && b.0.cmple(a.1).all();
        let t = sorted(self.tris.iter().enumerate().map(|(k, t)| bound(t, k)).collect());
        let e = sorted(self.edges.iter().enumerate().map(|(k, e)| bound(e, k)).collect());
        let p = sorted(self.points.iter().map(|&i| bound(&[i], i)).collect());
        self.vt.clear();
        self.ee.clear();
        let piece = &self.piece;
        let same = |a: usize, b: usize| !piece.is_empty() && piece[a] == piece[b];
        let mut from = 0;
        let tall = t.iter().map(|b| b.1.y - b.0.y).fold(0.0, f32::max);
        for v in &p {
            while from < t.len() && t[from].0.y < v.0.y - tall {
                from += 1;
            }
            for q in t[from..].iter().take_while(|q| q.0.y <= v.1.y).filter(|q| meet(v, q)) {
                if !self.tris[q.2 as usize].contains(&(v.2 as usize)) && !same(v.2 as usize, self.tris[q.2 as usize][0]) {
                    let gap = separate_vt(x[v.2 as usize], self.tris[q.2 as usize].map(|i| x[i]), THICK).map_or(-1.0, |s| s.2);
                    self.vt.push((v.2, q.2, gap));
                }
            }
        }
        for (k, a) in e.iter().enumerate() {
            let ea = self.edges[a.2 as usize];
            for b in e[k + 1..].iter().take_while(|b| b.0.y <= a.1.y).filter(|b| meet(a, b)) {
                let eb = self.edges[b.2 as usize];
                if ea[0] != eb[0] && ea[0] != eb[1] && ea[1] != eb[0] && ea[1] != eb[1] && !same(ea[0], eb[0]) {
                    let gap = separate_ee(ea.map(|i| x[i]), eb.map(|i| x[i]), THICK).map_or(-1.0, |s| s.2);
                    self.ee.push((a.2, b.2, gap));
                }
            }
        }
        self.seen.clear();
        self.seen.extend_from_slice(x);
    }

    /// Move the cloth from `x` (where it doesn't go through itself) towards `to`, as far as it can go
    /// without going through itself. Pieces that are crossed already are left alone. How many points were
    /// held back?
    pub fn travel(&mut self, x: &mut [Vec3], to: &[Vec3]) -> usize {
        #[cfg(test)]
        let t0 = std::time::Instant::now();
        let far = GAMMA * REACH * 0.5;
        // nothing moves to speak of
        if x.iter().zip(to).all(|(a, b)| (*a - *b).length_squared() < 1e-10) {
            return 0;
        }
        if self.seen.len() != x.len() {
            self.look(x);
        }
        let mut held = 0;
        let mut part = vec![1.0f32; x.len()];
        for _ in 0..8 {
            #[cfg(test)]
            COST.with(|c| c.borrow_mut().1 += 1);
            if self.points.iter().any(|&i| (x[i] - self.seen[i]).length_squared() > (far * 0.8) * (far * 0.8)) {
                self.look(x);
                #[cfg(test)]
                COST.with(|c| c.borrow_mut().2 += 1);
            }
            // (no point gets further than what's been looked at)
            let mut again = false;
            let mut d: Vec<Vec3> = x.iter().zip(to).map(|(a, b)| *b - *a).collect();
            for &i in &self.points {
                let most = far - (x[i] - self.seen[i]).length();
                let l = d[i].length();
                if l > most {
                    d[i] *= (most / l).max(0.0);
                    again = true;
                }
            }
            part.fill(1.0);
            let clip = |i: usize, n: Vec3, plane: Vec3, e: f32, part: &mut [f32]| {
                let s0 = n.dot(x[i] - plane) - e;
                let s1 = s0 + n.dot(d[i]);
                let t = if s0 < 0.0 {
                    if s1 >= s0 { 1.0 } else { 0.0 }
                } else if s1 >= 0.0 {
                    1.0
                } else {
                    (s0 / (s0 - s1) * GAMMA).clamp(0.0, 1.0)
                };
                part[i] = part[i].min(t);
            };
            // where the plane goes: nearer to whichever comes on slower
            let divide = |(n, at, gap): (Vec3, Vec3, f32), a: f32, b: f32, e: f32| {
                let mut k = 0.5;
                if gap >= 2.0 * e {
                    if a + b > 0.0 {
                        k = b / (a + b);
                    }
                    let lo = (e / gap).max(0.05);
                    k = k.clamp(lo, 1.0 - lo);
                }
                at + n * (k * gap)
            };
            // how far each piece can have gone since the gaps were measured, after this move
            let loose = |i: usize| self.loose.get(i).is_some_and(|l| *l);
            let gone: Vec<f32> = (0..x.len()).map(|i| (x[i] - self.seen[i]).length() + d[i].length()).collect();
            let tri: Vec<f32> = self.tris.iter().map(|t| gone[t[0]].max(gone[t[1]]).max(gone[t[2]])).collect();
            let edge: Vec<f32> = self.edges.iter().map(|e| gone[e[0]].max(gone[e[1]])).collect();
            for &(v, t, gap) in &self.vt {
                // (too far apart to meet)
                if gap > gone[v as usize] + tri[t as usize] + 2.0 * THICK {
                    continue;
                }
                let (v, t) = (v as usize, self.tris[t as usize]);
                if loose(v) && t.iter().any(|&i| loose(i)) {
                    continue;
                }
                let p = t.map(|i| x[i]);
                let e = THICK;
                let Some(s) = separate_vt(x[v], p, e) else { continue };
                let a = (-s.0.dot(d[v])).max(0.0);
                let b = t.iter().map(|&i| s.0.dot(d[i])).fold(0.0, f32::max);
                let plane = divide(s, a, b, e);
                clip(v, s.0, plane, e, &mut part);
                t.iter().for_each(|&i| clip(i, -s.0, plane, e, &mut part));
            }
            for &(a, b, gap) in &self.ee {
                if gap > edge[a as usize] + edge[b as usize] + 2.0 * THICK {
                    continue;
                }
                let (a, b) = (self.edges[a as usize], self.edges[b as usize]);
                if (loose(a[0]) || loose(a[1])) && (loose(b[0]) || loose(b[1])) {
                    continue;
                }
                let (p, q) = (a.map(|i| x[i]), b.map(|i| x[i]));
                let e = THICK;
                let Some(s) = separate_ee(p, q, e) else { continue };
                let pa = a.iter().map(|&i| -s.0.dot(d[i])).fold(0.0, f32::max);
                let pb = b.iter().map(|&i| s.0.dot(d[i])).fold(0.0, f32::max);
                let plane = divide(s, pa, pb, e);
                a.iter().for_each(|&i| clip(i, s.0, plane, e, &mut part));
                b.iter().for_each(|&i| clip(i, -s.0, plane, e, &mut part));
            }
            let (mut stopped, mut got) = (0, 0.0f32);
            for i in 0..x.len() {
                if part[i] < 1.0 {
                    stopped += 1;
                }
                got = got.max(d[i].length_squared() * part[i] * part[i]);
                x[i] += d[i] * part[i];
            }
            held = held.max(stopped);
            if (stopped == 0 && !again) || got < 1e-7 {
                break;
            }
        }
        #[cfg(test)]
        COST.with(|c| {
            let mut c = c.borrow_mut();
            c.0 += 1;
            c.3 += t0.elapsed().as_secs_f32() * 1000.0;
            c.4 += self.vt.len() + self.ee.len();
        });
        held
    }

    pub fn corners(&self, tri: usize) -> [usize; 3] {
        self.tris[tri]
    }

    /// Triangles that go through one another, but share no corner.
    pub fn crossings(&self, p: &[Vec3]) -> Vec<(usize, usize)> {
        let mid: Vec<(Vec3, f32)> = self
            .tris
            .iter()
            .map(|t| {
                let c = (p[t[0]] + p[t[1]] + p[t[2]]) / 3.0;
                (c, t.iter().map(|i| (p[*i] - c).length_squared()).fold(0.0, f32::max).sqrt())
            })
            .collect();
        let mut out = Vec::new();
        for (k, t) in self.tris.iter().enumerate() {
            for j in k + 1..self.tris.len() {
                let reach = mid[k].1 + mid[j].1;
                if (mid[k].0 - mid[j].0).length_squared() > reach * reach {
                    continue;
                }
                let u = &self.tris[j];
                let hit = |a: &[usize; 3], b: &[usize; 3]| (0..3).any(|e| crate::cloth::crosses(p[a[e]], p[a[(e + 1) % 3]], p[b[0]], p[b[1]], p[b[2]]));
                if !t.iter().any(|i| u.contains(i)) && (hit(t, u) || hit(u, t)) {
                    out.push((k, j));
                }
            }
        }
        out
    }

}

#[cfg(test)]
thread_local! {
    /// (moves, rounds, searches, ms, pairs)
    pub static COST: std::cell::RefCell<(usize, usize, usize, f32, usize)> = Default::default();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two sheets thrown at each other, and a sheet crumpled at random, over and over: never a crossing.
    #[test]
    fn cloth_cannot_cross() {
        fastrand::seed(5);
        let n = 8;
        let grid = |o: usize| (0..n - 1).flat_map(move |r| (0..n - 1).flat_map(move |c| {
            let i = o + r * n + c;
            [[i, i + 1, i + n], [i + 1, i + n + 1, i + n]]
        }));
        let mut c = Contacts::new(grid(0).chain(grid(n * n)).collect(), Vec::new());
        let mut x: Vec<Vec3> = (0..2).flat_map(|s| (0..n * n).map(move |i| Vec3::new((i % n) as f32 * 0.04, s as f32 * 0.03, (i / n) as f32 * 0.04 + s as f32 * 0.013))).collect();
        let (mut held, r) = (0, |s: f32| Vec3::new(fastrand::f32() - 0.5, fastrand::f32() - 0.5, fastrand::f32() - 0.5) * s);
        for k in 0..400 {
            let push = if (k / 20) % 2 == 0 { 0.03 } else { -0.03 };
            let to: Vec<Vec3> = x.iter().enumerate().map(|(i, p)| *p + r(0.05) + Vec3::Y * if i < n * n { push } else { -push } - *p * 0.1).collect();
            held += c.travel(&mut x, &to);
            assert!(c.crossings(&x).is_empty(), "crossed at step {k}");
        }
        assert!(held > 1000, "they never met ({held})");
    }
}
