//! What's worn over what: her legs give way to a skirt or coat that hangs over them.
//!
//! Loose cloth is simulated as a coarse grid that keeps off rounded limbs, but it's drawn as a fine mesh over
//! legs of flesh, so that here and there a thigh would stick out through it by a centimetre or two. She's always
//! seen from the front, without perspective: so her legs are drawn as if they were a little further back
//! than they are (`render::SHADER`), and the cloth over them wins.

use crate::cloth::NONE;
use crate::model::{Model, Primitive};
use glam::Vec3;

/// how far back what's under her clothes is drawn, at most (m)
pub const YIELD: f32 = 0.045;

/// How much of `YIELD` for each part of her: about half as deep as it's thick, so that a leg lying on top of
/// a skirt still covers it.
fn share(bone: &str) -> f32 {
    if bone.contains("Foot") || bone.contains("Toe") {
        0.4
    } else if bone.contains("LowerLeg") {
        0.9
    } else {
        1.0
    }
}

/// What a point of her does where loose cloth is in the way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layer {
    /// it's as far forward as it is
    Free,
    /// it's worn beneath: drawn this much further back (0..1 of `YIELD`)
    Under(f32),
    /// it's the loose cloth itself (0..1): its inside stays behind what it's worn over
    Cloth(f32),
}

impl Layer {
    /// As it's told to the graphics card, together with the point's share of sky (0..1).
    pub fn packed(self, ao: f32) -> f32 {
        let k = |x: f32| (x.clamp(0.0, 1.0) * 15.0).round();
        let l = match self {
            Layer::Free => 0.0,
            Layer::Under(x) => k(x),
            Layer::Cloth(x) => 16.0 + k(x),
        };
        l + ao.clamp(0.0, 1.0) * 0.99
    }
}

/// How much of a point goes along with loose cloth.
fn loose(p: &Primitive, v: usize, cloth: &[bool]) -> f32 {
    (0..4).filter(|&k| cloth[p.joints[v][k] as usize]).map(|k| p.weights[v][k]).sum()
}

/// For every point of every part of her: is it under her loose clothes?
pub fn layers(m: &Model) -> Vec<Vec<Layer>> {
    let free = || m.prims.iter().map(|p| vec![Layer::Free; p.positions.len()]).collect::<Vec<_>>();
    let Some(d) = m.cloth.as_ref().filter(|d| !d.panels.is_empty()) else { return free() };
    let mut cloth = vec![false; m.nodes.len()];
    d.bones().into_iter().for_each(|n| cloth[n] = true);
    // where everything is as she was made
    let mut at = vec![Vec3::ZERO; m.nodes.len()];
    let mut todo: Vec<(usize, Vec3)> = m.roots.iter().map(|&r| (r, Vec3::ZERO)).collect();
    while let Some((n, from)) = todo.pop() {
        at[n] = from + m.nodes[n].t;
        todo.extend(m.nodes[n].children.iter().map(|&c| (c, at[n])));
    }
    let mut out = free();
    // the cloth as it's cut, as triangles; is a place on its far side, seen from the middle of a leg (or of her)?
    let mut sheet = Vec::new();
    for w in &d.panels {
        for i in 0..w.nodes.len() - w.cols {
            let q = [i, i + 1, i + w.cols, i + w.cols + 1];
            if (i + 1) % w.cols != 0 && q.iter().all(|&j| w.nodes[j] != NONE) {
                let q = q.map(|j| at[w.nodes[j]]);
                sheet.extend([[q[0], q[1], q[2]], [q[1], q[3], q[2]]]);
            }
        }
    }
    let legs: Vec<(Vec3, Vec3)> = ["left", "right"].iter().filter_map(|s| Some((at[*m.humanoid.get(&format!("{s}UpperLeg"))?], at[*m.humanoid.get(&format!("{s}Foot"))?]))).collect();
    let hips = m.humanoid.get("hips").map_or(Vec3::ZERO, |&n| at[n]);
    let outside = |q: Vec3| {
        let mid = legs.iter().filter(|l| q.y < l.0.y - 0.04).min_by(|a, b| (a.0.x - q.x).abs().total_cmp(&(b.0.x - q.x).abs())).map_or(hips.with_y(q.y), |l| l.0.lerp(l.1, ((l.0.y - q.y) / (l.0.y - l.1.y).max(0.1)).clamp(0.0, 1.0)));
        sheet.iter().any(|t| crate::cloth::crosses(mid, q, t[0], t[1], t[2]))
    };
    let bone = |n: &str| m.humanoid.get(n).copied();
    let below = |root: usize| {
        let (mut all, mut todo) = (vec![false; m.nodes.len()], vec![root]);
        while let Some(n) = todo.pop() {
            all[n] = true;
            todo.extend(&m.nodes[n].children);
        }
        all
    };
    // her arms, head, hair and tail are never under it
    let mut apart = cloth.clone();
    for r in ["neck", "leftShoulder", "rightShoulder", "leftUpperArm", "rightUpperArm"].iter().filter_map(|n| bone(n)).chain((0..m.nodes.len()).filter(|&n| m.nodes[n].name.starts_with("Tail"))) {
        below(r).iter().enumerate().filter(|x| *x.1).for_each(|x| apart[x.0] = true);
    }
    // (each bone gives way as the limb it belongs to)
    let mut gives = vec![1.0f32; m.nodes.len()];
    for part in ["LowerLeg", "Foot"] {
        for n in ["left", "right"].iter().filter_map(|s| bone(&format!("{s}{part}"))) {
            below(n).iter().enumerate().filter(|x| *x.1).for_each(|x| gives[x.0] = share(part));
        }
    }
    for (p, out) in m.prims.iter().zip(&mut out) {
        for v in 0..p.positions.len() {
            let l = loose(p, v, &cloth);
            if l > 0.02 {
                out[v] = Layer::Cloth(l);
                continue;
            }
            let body: f32 = (0..4).filter(|&k| !apart[p.joints[v][k] as usize]).map(|k| p.weights[v][k] * gives[p.joints[v][k] as usize]).sum();
            if body < 0.02 {
                continue;
            }
            // from just below where the cloth is fastened
            let q = p.positions[v];
            let mut k = 0.0f32;
            for w in &d.panels {
                let top: Vec<Vec3> = w.nodes[..w.cols].iter().filter(|n| **n != NONE).map(|&n| at[n]).collect();
                // which way it faces, seen from her middle: a cape leaves her front alone
                let way = |v: Vec3| (v * Vec3::new(1.0, 0.0, 1.0)).normalize_or_zero();
                let face = way(way(p.normals[v]) * 0.12 + q - hips);
                let near = top.iter().max_by(|a, b| way(**a - hips).dot(face).total_cmp(&way(**b - hips).dot(face))).unwrap();
                let x = ((near.y - 0.005 - q.y) / 0.07).clamp(0.0, 1.0);
                let side = ((way(*near - hips).dot(face) - 0.70) / 0.25).clamp(0.0, 1.0);
                k = k.max(x * x * (3.0 - 2.0 * x) * side);
            }
            if k * body > 0.01 {
                out[v] = Layer::Under(k * body);
            }
        }
        // what's worn over the cloth (a pouch, a tag on a belt) stays in front of it, as a whole
        let whole = pieces(p);
        let mut share = vec![(0usize, 0usize); p.positions.len()];
        for v in 0..p.positions.len() {
            if let Layer::Under(_) = out[v] {
                let s = &mut share[whole[v]];
                s.0 += 1;
                s.1 += outside(p.positions[v]) as usize;
            }
        }
        for v in 0..p.positions.len() {
            let (n, o) = share[whole[v]];
            if matches!(out[v], Layer::Under(_)) && o * 2 > n {
                out[v] = Layer::Free;
            }
        }
    }
    out
}

/// Which piece of a part each point belongs to: those joined by triangles, or in the same place.
fn pieces(p: &Primitive) -> Vec<usize> {
    let mut of: Vec<usize> = (0..p.positions.len()).collect();
    fn root(of: &mut [usize], mut i: usize) -> usize {
        while of[i] != i {
            of[i] = of[of[i]];
            i = of[i];
        }
        i
    }
    let mut here = std::collections::HashMap::new();
    for (v, q) in p.positions.iter().enumerate() {
        let k = (*q * 1e4).round().to_array().map(|x| x as i32);
        let (a, b) = (root(&mut of, v), *here.entry(k).or_insert(v));
        let b = root(&mut of, b);
        of[a.max(b)] = a.min(b);
    }
    for t in p.indices.chunks_exact(3) {
        for e in [t[1], t[2]] {
            let (a, b) = (root(&mut of, t[0] as usize), root(&mut of, e as usize));
            of[a.max(b)] = a.min(b);
        }
    }
    (0..of.len()).map(|i| root(&mut of, i)).collect()
}

#[cfg(test)]
pub mod check {
    //! She's drawn the way the graphics card does it, but told apart by layers: a spot where her body is in
    //! front of cloth that's inside her is a spot where she comes through her clothes.
    use super::*;
    use crate::rig::Rig;

    const PX: f32 = 200.0;
    const W: usize = 440;
    const H: usize = 480;

    pub struct Eye {
        layers: Vec<Vec<Layer>>,
        /// (parts of her that needn't be looked at)
        body: Vec<f32>,
        back: Vec<f32>,
        cloth: Vec<f32>,
        other: Vec<f32>,
        who: Vec<u32>,
        /// triangles worn right under others (at most 3 cm), and what covers them: (part, triangle, part, triangle)
        tight: Vec<[u32; 4]>,
    }

    /// Pieces that hang by each other without being sewn together: a braid and the hair it comes out of, the
    /// frills of a sleeve and the long cloth that falls from it.
    pub struct Apart {
        /// (name, its triangles: part and corners)
        pieces: Vec<(&'static str, Vec<(usize, [usize; 3])>)>,
        /// which of them go through each other as she's made, by triangle
        made: Vec<std::collections::HashSet<(usize, usize)>>,
    }

    impl Apart {
        const PAIRS: [(usize, usize); 4] = [(0, 1), (2, 3), (4, 2), (4, 3)];

        pub fn new(m: &Model, rig: &mut Rig) -> Option<Apart> {
            let mut of: Vec<Option<usize>> = vec![None; m.nodes.len()];
            for g in m.springs.iter().filter(|g| g.root.is_some()) {
                let mut todo = g.roots.clone();
                while let Some(n) = todo.pop() {
                    of[n] = Some(0);
                    todo.extend(&m.nodes[n].children);
                }
            }
            of[*m.humanoid.get("head")?] = Some(1);
            for (i, n) in m.nodes.iter().enumerate() {
                if n.name.starts_with("Bit") || n.name.starts_with("Drop") {
                    of[i] = Some(4);
                } else if n.name.starts_with("Coat_") && n.name.ends_with("Arm") {
                    of[i] = Some(2);
                }
            }
            let mut pieces = vec![("braid", vec![]), ("hair", vec![]), ("frills", vec![]), ("blue frill", vec![]), ("long cloth", vec![])];
            for (pi, p) in m.prims.iter().enumerate() {
                let hair = m.materials[p.material].name.starts_with("Hair");
                // (a frill is known by its colour on the palette)
                for t in p.indices.chunks_exact(3) {
                    let t = [t[0] as usize, t[1] as usize, t[2] as usize];
                    let all = |k: usize| t.iter().all(|&v| (0..4).filter(|&i| of[p.joints[v][i] as usize] == Some(k)).map(|i| p.weights[v][i]).sum::<f32>() > 0.95);
                    if hair {
                        (0..2).filter(|&k| all(k)).for_each(|k| pieces[k].1.push((pi, t)));
                    } else if all(4) {
                        pieces[4].1.push((pi, t));
                    } else if all(2) {
                        pieces[if Self::blue(m, p, t[0]) { 3 } else { 2 }].1.push((pi, t));
                    }
                }
            }
            if pieces[0].1.is_empty() {
                return None;
            }
            let mut a = Apart { pieces, made: vec![] };
            rig.skin(m);
            a.made = (0..4).map(|k| a.through(rig, k).into_iter().collect()).collect();
            Some(a)
        }

        fn blue(m: &Model, p: &Primitive, v: usize) -> bool {
            let Some(t) = m.materials[p.material].tex.and_then(|t| m.textures.get(t)) else { return false };
            let (x, y) = ((p.uvs[v].x * t.width as f32) as u32 % t.width, (p.uvs[v].y * t.height as f32) as u32 % t.height);
            let i = ((y * t.width + x) * 4) as usize;
            t.rgba[i + 2] as f32 > t.rgba[i] as f32 * 1.25
        }

        /// The triangles of one piece that cross one of the other's.
        fn through(&self, rig: &Rig, k: usize) -> Vec<(usize, usize)> {
            const BOX: f32 = 0.02;
            let (a, b) = Self::PAIRS[k];
            let at = |&(p, t): &(usize, [usize; 3])| t.map(|v| Vec3::from(rig.verts[p][v].pos));
            let key = |v: Vec3| (v / BOX).floor().as_ivec3();
            let other: Vec<[Vec3; 3]> = self.pieces[b].1.iter().map(at).collect();
            let mut boxes = std::collections::HashMap::<glam::IVec3, Vec<u32>>::new();
            let each = |t: &[Vec3; 3], f: &mut dyn FnMut(glam::IVec3)| {
                let (lo, hi) = (key(t[0].min(t[1]).min(t[2])), key(t[0].max(t[1]).max(t[2])));
                for x in lo.x..=hi.x {
                    for y in lo.y..=hi.y {
                        for z in lo.z..=hi.z {
                            f(glam::IVec3::new(x, y, z));
                        }
                    }
                }
            };
            other.iter().enumerate().for_each(|(i, t)| each(t, &mut |c| boxes.entry(c).or_default().push(i as u32)));
            let mut out = Vec::new();
            for (i, t) in self.pieces[a].1.iter().map(at).enumerate() {
                let mut near: Vec<u32> = Vec::new();
                each(&t, &mut |c| near.extend(boxes.get(&c).into_iter().flatten()));
                near.sort_unstable();
                near.dedup();
                let hit = |u: &[Vec3; 3]| (0..3).any(|e| crate::cloth::crosses(t[e], t[(e + 1) % 3], u[0], u[1], u[2]) || crate::cloth::crosses(u[e], u[(e + 1) % 3], t[0], t[1], t[2]));
                if let Some(j) = near.into_iter().find(|&j| hit(&other[j as usize])) {
                    out.push((i, j as usize));
                }
            }
            out
        }

        /// After `Rig::skin`: how much goes through the other that doesn't as she's made (cm2 of the first), for each pair.
        pub fn look(&self, rig: &Rig) -> [f32; 4] {
            std::array::from_fn(|k| {
                let made: std::collections::HashSet<usize> = self.made[k].iter().map(|x| x.0).collect();
                let a = Self::PAIRS[k].0;
                self.through(rig, k).iter().filter(|x| !made.contains(&x.0)).map(|x| {
                    let (p, t) = self.pieces[a].1[x.0];
                    let q = t.map(|v| Vec3::from(rig.verts[p][v].pos));
                    (q[1] - q[0]).cross(q[2] - q[0]).length() * 0.5e4
                }).sum()
            })
        }
    }

    impl Eye {
        pub fn new(m: &Model) -> Eye {
            Eye { tight: Self::under(m), layers: layers(m), body: vec![], back: vec![], cloth: vec![], other: vec![], who: vec![] }
        }

        /// Everything but her face, hair and loose cloth that has another layer right over it.
        fn under(m: &Model) -> Vec<[u32; 4]> {
            let apart: Vec<bool> = (0..m.nodes.len()).map(|n| m.cloth.as_ref().is_some_and(|c| c.moves(n)) || ["Hair", "Bit", "Tail", "Spike", "Ear", "Hat", "Pet"].iter().any(|w| m.nodes[n].name.starts_with(w))).collect();
            let mut all = Vec::new();
            for (pi, p) in m.prims.iter().enumerate() {
                let mat = &m.materials[p.material];
                if crate::pethand::is_hand(p) || !p.morph_pos.is_empty() || mat.blend != crate::model::Blend::Opaque || mat.name.starts_with("Hair") {
                    continue;
                }
                for (ti, t) in p.indices.chunks_exact(3).enumerate() {
                    let t = [t[0] as usize, t[1] as usize, t[2] as usize];
                    if t.iter().any(|&v| loose(p, v, &apart) > 0.05) {
                        continue;
                    }
                    let q = t.map(|v| p.positions[v]);
                    let n = (q[1] - q[0]).cross(q[2] - q[0]);
                    let sm: Vec3 = t.iter().map(|&v| p.normals[v]).sum();
                    let n = n.normalize_or_zero();
                    all.push((pi as u32, ti as u32, q, if n.dot(sm) < 0.0 { -n } else { n }));
                }
            }
            const BOX: f32 = 0.02;
            let key = |v: Vec3| (v / BOX).floor().to_array().map(|x| x as i32);
            let mut boxes = std::collections::HashMap::<[i32; 3], Vec<u32>>::new();
            for (i, t) in all.iter().enumerate() {
                let (a, b) = (key(t.2[0].min(t.2[1]).min(t.2[2])), key(t.2[0].max(t.2[1]).max(t.2[2])));
                for x in a[0]..=b[0] {
                    for y in a[1]..=b[1] {
                        for z in a[2]..=b[2] {
                            boxes.entry([x, y, z]).or_default().push(i as u32);
                        }
                    }
                }
            }
            let mut out = Vec::new();
            for t in &all {
                let c = (t.2[0] + t.2[1] + t.2[2]) / 3.0;
                let (a, b) = (c + t.3 * 0.0003, c + t.3 * 0.03);
                let mut best: Option<(f32, u32)> = None;
                let mut seen: Vec<u32> = (0..=6).filter_map(|k| boxes.get(&key(a.lerp(b, k as f32 / 6.0)))).flatten().copied().collect();
                seen.sort_unstable();
                seen.dedup();
                for i in seen {
                    let u = &all[i as usize];
                    if u.3.dot(t.3) > 0.5 && crate::cloth::crosses(a, b, u.2[0], u.2[1], u.2[2]) {
                        let d = (u.2[0] - a).dot(u.3) / t.3.dot(u.3);
                        if best.is_none_or(|x| d < x.0) {
                            best = Some((d, i));
                        }
                    }
                }
                if let Some((_, i)) = best {
                    out.push([t.0, t.1, all[i as usize].0, all[i as usize].1]);
                }
            }
            out
        }

        /// After `look`: how many spots of what's worn under tight clothes are out in front of them, and where.
        pub fn squeezed(&self, m: &Model, rig: &Rig) -> (usize, String) {
            let c = rig.pos(m.humanoid["hips"]);
            let (x0, y0) = (c.x - W as f32 / PX * 0.5, c.y - H as f32 / PX * 0.5);
            let tri = |p: u32, t: u32| {
                let i = &m.prims[p as usize].indices[t as usize * 3..t as usize * 3 + 3];
                [i[0] as usize, i[1] as usize, i[2] as usize].map(|v| rig.verts[p as usize][v])
            };
            let (mut sum, mut of) = (0.0, std::collections::HashMap::<String, f32>::new());
            for u in &self.tight {
                let (a, b) = (tri(u[0], u[1]), tri(u[2], u[3]));
                let (qa, qb) = (a.map(|v| Vec3::from(v.pos)), b.map(|v| Vec3::from(v.pos)));
                let c = (qa[0] + qa[1] + qa[2]) / 3.0;
                let nb = (qb[1] - qb[0]).cross(qb[2] - qb[0]).normalize_or_zero();
                let nb = if nb.dot(b.iter().map(|v| Vec3::from(v.nrm)).sum()) < 0.0 { -nb } else { nb };
                let na = (qa[1] - qa[0]).cross(qa[2] - qa[0]) * 0.5;
                let front = a.iter().map(|v| v.nrm[2]).sum::<f32>() > 0.6;
                let mid = (qb[0] + qb[1] + qb[2]) / 3.0;
                let size = (qb[0] - mid).length().max((qb[1] - mid).length()).max((qb[2] - mid).length());
                // (still over it, and it has come out through it)
                if !front || (c - qb[0]).dot(nb) < 0.0008 || (c - mid).length() > size + 0.01 {
                    continue;
                }
                let (x, y) = (((c.x - x0) * PX) as usize, ((c.y - y0) * PX) as usize);
                if x >= W || y >= H {
                    continue;
                }
                let i = y * W + x;
                if self.other[i].max(self.body[i]).max(self.cloth[i]) > c.z + 0.004 {
                    continue;
                }
                let n = na.z.abs() * PX * PX;
                sum += n;
                let p = &m.prims[u[0] as usize];
                let v = p.indices[u[1] as usize * 3] as usize;
                let j = (0..4).max_by(|a, b| p.weights[v][*a].total_cmp(&p.weights[v][*b])).unwrap();
                *of.entry(format!("{} ({} under {})", m.nodes[p.joints[v][j] as usize].name, m.materials[p.material].name, m.materials[m.prims[u[2] as usize].material].name)).or_default() += n;
            }
            let mut of: Vec<_> = of.into_iter().collect();
            of.sort_by(|a, b| b.1.total_cmp(&a.1));
            (sum as usize, of.iter().take(3).map(|(k, n)| format!("{k} {n:.0}")).collect::<Vec<_>>().join(", "))
        }

        /// How many spots (5 mm each) show her through her clothes: (as they are, as they're drawn, how many
        /// show cloth through her instead, and which bone is worst).
        pub fn look(&mut self, m: &Model, rig: &mut Rig, clip: Option<crate::render::Clip>) -> (usize, usize, usize, String) {
            rig.skin(m);
            let c = rig.pos(m.humanoid["hips"]);
            let (x0, y0) = (c.x - W as f32 / PX * 0.5, c.y - H as f32 / PX * 0.5);
            for b in [&mut self.body, &mut self.back, &mut self.cloth, &mut self.other] {
                b.clear();
                b.resize(W * H, f32::MIN);
            }
            self.who.clear();
            self.who.resize(W * H, 0);
            // (the second time round: where the leg that's in front ends)
            for again in [false, true] {
                let ahead = if again { self.body.clone() } else { Vec::new() };
                for (pi, p) in m.prims.iter().enumerate() {
                    if crate::pethand::is_hand(p) {
                        continue;
                    }
                    let (vs, ls) = (&rig.verts[pi], &self.layers[pi]);
                    for t in p.indices.chunks_exact(3) {
                        let t = [t[0] as usize, t[1] as usize, t[2] as usize];
                        let q = t.map(|i| Vec3::from(vs[i].pos));
                        let front = t.iter().map(|&i| vs[i].nrm[2]).sum::<f32>() > 0.0;
                        let is = |f: fn(&Layer) -> bool| t.iter().filter(|&&i| f(&ls[i])).count() >= 2;
                        let cloth = is(|l| matches!(l, Layer::Cloth(x) if *x > 0.5));
                        let under = !cloth && is(|l| matches!(l, Layer::Under(x) if *x > 0.1));
                        if if again { !under || front } else { (cloth || under) && !front } {
                            continue;
                        }
                        let to = |v: Vec3| ((v.x - x0) * PX, (v.y - y0) * PX);
                        let (a, b, c) = (to(q[0]), to(q[1]), to(q[2]));
                        let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
                        if area.abs() < 1e-6 {
                            continue;
                        }
                        let lo = |f: fn(&(f32, f32)) -> f32, n: usize| f(&a).min(f(&b)).min(f(&c)).ceil().clamp(0.0, n as f32) as usize;
                        let hi = |f: fn(&(f32, f32)) -> f32, n: usize| (f(&a).max(f(&b)).max(f(&c)).floor() + 1.0).clamp(0.0, n as f32) as usize;
                                                let buf = if again { &mut self.back } else if cloth { &mut self.cloth } else if under { &mut self.body } else { &mut self.other };
                        for y in lo(|p| p.1, H)..hi(|p| p.1, H) {
                            for x in lo(|p| p.0, W)..hi(|p| p.0, W) {
                                let (px, py) = (x as f32, y as f32);
                                let u = ((b.0 - px) * (c.1 - py) - (b.1 - py) * (c.0 - px)) / area;
                                let v = ((c.0 - px) * (a.1 - py) - (c.1 - py) * (a.0 - px)) / area;
                                let w = 1.0 - u - v;
                                if u < 0.0 || v < 0.0 || w < 0.0 {
                                    continue;
                                }
                                let z = u * q[0].z + v * q[1].z + w * q[2].z;
                                let i = y * W + x;
                                if z > buf[i] && (!again || z < ahead[i]) {
                                    buf[i] = z;
                                    if under && !again {
                                        self.who[i] = (pi as u32) << 24 | t[0] as u32;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            let (mut raw, mut seen, mut eaten) = (0, 0, 0);
            let mut of = std::collections::HashMap::<String, usize>::new();
            for i in 0..W * H {
                let (b, l) = (self.body[i], self.cloth[i]);
                if b == f32::MIN || l == f32::MIN || b <= l || b - l > 0.09 || self.other[i] > b {
                    continue;
                }
                let (x, y) = ((i % W) as f32 / PX + x0, (i / W) as f32 / PX + y0);
                if clip.is_some_and(|c| c.hides([x, y, b])) {
                    continue;
                }
                let (pi, v) = ((self.who[i] >> 24) as usize, (self.who[i] & 0xffffff) as usize);
                let Layer::Under(k) = self.layers[pi][v] else { continue };
                // the cloth is behind the whole leg: that's as it should be, so long as the leg still covers it
                if self.back[i] > l {
                    eaten += (b - k * YIELD < l) as usize;
                    continue;
                }
                raw += 1;
                if b - k * YIELD > l {
                    seen += 1;
                    let p = &m.prims[pi];
                    let j = (0..4).max_by(|a, b| p.weights[v][*a].total_cmp(&p.weights[v][*b])).unwrap();
                    *of.entry(format!("{} ({})", m.nodes[p.joints[v][j] as usize].name, m.materials[p.material].name)).or_default() += 1;
                }
            }
            let mut of: Vec<_> = of.into_iter().collect();
            of.sort_by(|a, b| b.1.cmp(&a.1));
            (raw, seen, eaten, of.iter().take(2).map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", "))
        }
    }
}
