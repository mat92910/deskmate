//! Fewer triangles for the size she's drawn at. She's modelled for close-ups; small on the screen, most of
//! her triangles are far smaller than a pixel. A point goes only if what's left passes where it was, with
//! the same colour, shading and movement, to within a part of a pixel.

use crate::model::{Material, Primitive, Surface};
use glam::Vec3;

const NONE: u32 = u32::MAX;

/// How much may change: metres, and how far a normal may turn (cosine).
#[derive(Clone, Copy)]
pub struct Slack {
    pub far: f32,
    pub turn: f32,
    /// only the outline of it counts, as for a shadow
    pub plain: bool,
}

/// The nearest point of a triangle, as parts of its corners.
fn nearest(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> [f32; 3] {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return [0.0, 1.0, 0.0];
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3).max(1e-20);
        return [1.0 - v, v, 0.0];
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return [0.0, 0.0, 1.0];
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6).max(1e-20);
        return [1.0 - w, 0.0, w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 >= d3 && d5 >= d6 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-20);
        return [0.0, 1.0 - w, w];
    }
    let k = 1.0 / (va + vb + vc).max(1e-30);
    [va * k, vb * k, vc * k]
}

/// How different the point `u` is from a mix of three others; None if it's too different to go.
fn unlike(p: &Primitive, u: usize, k: [usize; 3], w: [f32; 3], slack: Slack, grain: f32) -> Option<f32> {
    let mix = |f: &dyn Fn(usize) -> Vec3| f(k[0]) * w[0] + f(k[1]) * w[1] + f(k[2]) * w[2];
    let d = (mix(&|i| p.positions[i]) - p.positions[u]).length();
    if d > slack.far {
        return None;
    }
    if !slack.plain && mix(&|i| p.normals[i]).normalize_or_zero().dot(p.normals[u].normalize_or_zero()) < slack.turn {
        return None;
    }
    // (how far its place on the pictures moves, in metres on her)
    let uv = mix(&|i| p.uvs[i].extend(p.ao.get(i).copied().unwrap_or(1.0)));
    if !slack.plain && ((uv.truncate() - p.uvs[u]).length() > grain * slack.far * 1.5 || (uv.z - p.ao.get(u).copied().unwrap_or(1.0)).abs() > 0.10) {
        return None;
    }
    // bones: the share of each
    let mut off = 0.0;
    let share = |v: usize, j: u32| (0..4).filter(|&i| p.joints[v][i] == j).map(|i| p.weights[v][i]).sum::<f32>();
    for i in 0..4 {
        let j = p.joints[u][i];
        if p.weights[u][i] > 0.0 && !p.joints[u][..i].contains(&j) {
            off += (share(u, j) - (0..3).map(|c| w[c] * share(k[c], j)).sum::<f32>()).abs();
        }
    }
    // (a shadow that doesn't bend with its cloth falls on the cloth itself, in dark flecks)
    (off < if slack.plain { 0.25 } else { 0.12 }).then_some(d)
}

/// How far each point may stray for the sake of what lies right over or under it: a coat and its lining
/// are a millimetre apart, and thinned each in its own way they'd come through one another.
fn between_layers(prims: &[Primitive], mats: &[Material], far: f32) -> Vec<Vec<f32>> {
    const NEAR: f32 = 0.012;
    let layer = |p: &Primitive| mats.get(p.material).is_some_and(|m| matches!(m.surface, Surface::Solid | Surface::Skin | Surface::Cloth) && !m.name.starts_with("Hardware"));
    let cell = |p: Vec3| (p / NEAR).floor().as_ivec3();
    let mut grid: std::collections::HashMap<glam::IVec3, Vec<(u32, u32)>> = Default::default();
    for (pi, p) in prims.iter().enumerate().filter(|(_, p)| layer(p)) {
        for (v, q) in p.positions.iter().enumerate() {
            grid.entry(cell(*q)).or_default().push((pi as u32, v as u32));
        }
    }
    let one = |pi: usize, p: &Primitive| -> Vec<f32> {
        if !layer(p) {
            return Vec::new();
        }
        let room = |q: &Vec3| {
            let mut gap = f32::MAX;
            for d in 0..27 {
                let at = cell(*q) + glam::IVec3::new(d % 3 - 1, d / 3 % 3 - 1, d / 9 - 1);
                for &(o, v) in grid.get(&at).into_iter().flatten().filter(|x| x.0 as usize != pi) {
                    let (w, n) = (prims[o as usize].positions[v as usize], prims[o as usize].normals[v as usize]);
                    if (w - *q).length_squared() < NEAR * NEAR {
                        gap = gap.min((*q - w).dot(n.normalize_or_zero()).abs());
                    }
                }
            }
            (gap * 0.2).min(far)
        };
        p.positions.iter().map(room).collect()
    };
    std::thread::scope(|s| {
        let one = &one;
        let jobs: Vec<_> = prims.iter().enumerate().map(|(pi, p)| s.spawn(move || one(pi, p))).collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect()
    })
}

/// The same surface with as few of its triangles as `slack` allows, and `room` for each point if there's
/// something close by (as corners of the same points).
pub fn simplify(p: &Primitive, idx: &[u32], slack: Slack, room: &[f32]) -> Vec<u32> {
    let n = p.positions.len();
    let mut idx: Vec<u32> = idx.chunks_exact(3).filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]).flatten().copied().collect();
    // points that share a place with others (where a picture has a seam) stay
    let mut fixed = vec![false; n];
    {
        let mut at: std::collections::HashMap<[u32; 3], u32> = std::collections::HashMap::with_capacity(n);
        let mut used = vec![false; n];
        idx.iter().for_each(|&v| used[v as usize] = true);
        for v in (0..n).filter(|&v| used[v]) {
            if let Some(o) = at.insert(p.positions[v].to_array().map(f32::to_bits), v as u32) {
                (fixed[v], fixed[o as usize]) = (true, true);
            }
        }
    }
    let mut spent = vec![0.0f32; n];
    for _ in 0..14 {
        let tris = idx.len() / 3;
        // which triangles each point has
        let mut start = vec![0u32; n + 1];
        idx.iter().for_each(|&v| start[v as usize + 1] += 1);
        for v in 0..n {
            start[v + 1] += start[v];
        }
        let (mut fill, mut of) = (start.clone(), vec![0u32; idx.len()]);
        for (i, &v) in idx.iter().enumerate() {
            of[fill[v as usize] as usize] = i as u32 / 3;
            fill[v as usize] += 1;
        }
        let tri = |t: u32| [idx[t as usize * 3], idx[t as usize * 3 + 1], idx[t as usize * 3 + 2]];
        let fan = |v: u32| &of[start[v as usize] as usize..start[v as usize + 1] as usize];
        let at = |v: u32| p.positions[v as usize];
        let face = |a: Vec3, b: Vec3, c: Vec3| (b - a).cross(c - a);
        // the cheapest way for each point to go
        let mut ways: Vec<(f32, u32, u32)> = Vec::new();
        let mut ring: Vec<(u32, u32)> = Vec::new();
        for u in 0..n as u32 {
            let mine = fan(u);
            if fixed[u as usize] || mine.is_empty() || mine.len() > 16 {
                continue;
            }
            ring.clear();
            for &t in mine {
                for v in tri(t).into_iter().filter(|&v| v != u) {
                    match ring.iter_mut().find(|r| r.0 == v) {
                        Some(r) => r.1 += 1,
                        None => ring.push((v, 1)),
                    }
                }
            }
            if ring.iter().any(|r| r.1 > 2) {
                continue;
            }
            let edges = ring.iter().filter(|r| r.1 == 1).count();
            if edges != 0 && edges != 2 {
                continue;
            }
            // (the least room anywhere round it: it's the triangles there that move)
            let far = ring.iter().map(|r| r.0).chain([u]).filter_map(|v| room.get(v as usize)).fold(slack.far, |a, b| a.min(*b));
            let left = Slack { far: far - spent[u as usize], ..slack };
            if left.far <= 0.0 {
                continue;
            }
            let mut best = (f32::MAX, NONE);
            'to: for &(v, c) in &ring {
                // (on an edge it can only go along the edge)
                if edges == 2 && c != 1 {
                    continue;
                }
                let long = (at(u) - at(v)).length();
                let grain = mine.iter().flat_map(|&t| { let [a, b, c] = tri(t); [(a, b), (b, c), (c, a)] }).map(|(a, b)| (p.uvs[a as usize] - p.uvs[b as usize]).length() / (at(a) - at(b)).length().max(1e-7)).fold(0.0, f32::max);
                let mut found: Option<(f32, [usize; 3], [f32; 3])> = None;
                for &t in mine {
                    let k = tri(t);
                    if k.contains(&v) {
                        continue;
                    }
                    let now = k.map(|x| if x == u { v } else { x });
                    // (nor may it fold over, or join two places that already have a triangle between them)
                    let (was, is) = (face(at(k[0]), at(k[1]), at(k[2])), face(at(now[0]), at(now[1]), at(now[2])));
                    if is.length_squared() < 1e-20 || was.normalize_or_zero().dot(is.normalize_or_zero()) < if slack.plain { 0.2 } else { 0.5 } {
                        continue 'to;
                    }
                    let w = nearest(at(u), at(now[0]), at(now[1]), at(now[2]));
                    let d = (at(now[0]) * w[0] + at(now[1]) * w[1] + at(now[2]) * w[2] - at(u)).length();
                    if found.as_ref().is_none_or(|f| d < f.0) {
                        found = Some((d, now.map(|x| x as usize), w));
                    }
                }
                let Some((_, k, w)) = found else { continue };
                // the ring closes behind it: the two share just the corners of the triangles that go
                let shared = ring.iter().filter(|r| r.0 != v && fan(v).iter().any(|&t| tri(t).contains(&r.0))).count();
                if shared != c as usize {
                    continue;
                }
                if edges == 2 {
                    let o = ring.iter().find(|r| r.1 == 1 && r.0 != v).unwrap().0;
                    let ab = at(o) - at(v);
                    let s = ((at(u) - at(v)).dot(ab) / ab.length_squared().max(1e-20)).clamp(0.0, 1.0);
                    if (at(v) + ab * s - at(u)).length() > left.far {
                        continue;
                    }
                }
                if let Some(d) = unlike(p, u as usize, k, w, left, grain) {
                    let cost = d + long * 0.02;
                    if cost < best.0 {
                        best = (cost, v);
                    }
                }
            }
            if best.1 != NONE {
                ways.push((best.0, u, best.1));
            }
        }
        // cheapest first, leaving alone whatever is next to one that's gone this time round
        ways.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut touched = vec![false; n];
        let mut to: Vec<u32> = (0..n as u32).collect();
        let mut gone = 0;
        for (cost, u, v) in ways {
            let near = |w: u32| fan(w).iter().flat_map(|&t| tri(t)).any(|x| touched[x as usize]);
            if near(u) || near(v) {
                continue;
            }
            let used = spent[u as usize] + (cost - (at(u) - at(v)).length() * 0.02).max(0.0);
            for x in fan(u).iter().flat_map(|&t| tri(t)) {
                touched[x as usize] = true;
                spent[x as usize] = spent[x as usize].max(used);
            }
            to[u as usize] = v;
            gone += 1;
        }
        idx = idx.chunks_exact(3).map(|t| [to[t[0] as usize], to[t[1] as usize], to[t[2] as usize]]).filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]).flatten().collect();
        if gone * 100 < tris {
            break;
        }
    }
    idx
}

/// A part as it's drawn: which of its points are left, and the triangles between those (as places in `keep`).
pub struct Lod {
    pub keep: Vec<u32>,
    pub idx: Vec<u32>,
    pub shadow: Vec<u32>,
}

/// Every part of her for this many pixels a metre.
pub fn all(prims: &[Primitive], mats: &[Material], px_per_m: f32) -> Vec<Lod> {
    let px = 1.0 / px_per_m.max(1.0);
    let rooms = between_layers(prims, mats, 0.33 * px);
    let one = |p: &Primitive, room: &[f32]| {
        let holes = mats.get(p.material).is_some_and(|m| m.blend != crate::model::Blend::Opaque);
        // (a face changes shape: what's flat now needn't be when she smiles. And the hand is moved elsewhere)
        let whole = !p.morph_pos.is_empty() || crate::pethand::is_hand(p);
        let idx = if whole { p.indices.clone() } else { simplify(p, &p.indices, Slack { far: 0.33 * px, turn: 0.955, plain: false }, room) };
        // shadows are blurred: they can do with less
        let shadow = if whole { idx.clone() } else { simplify(p, &idx, Slack { far: (0.6 * px).clamp(0.0012, 0.0025), turn: 0.7, plain: !holes }, &[]) };
        let mut place = vec![NONE; p.positions.len()];
        let mut keep = Vec::new();
        for &v in &idx {
            if place[v as usize] == NONE {
                place[v as usize] = keep.len() as u32;
                keep.push(v);
            }
        }
        if whole {
            keep = (0..p.positions.len() as u32).collect();
            place = keep.clone();
        }
        let mapped = |i: Vec<u32>| i.into_iter().map(|v| place[v as usize]).collect();
        Lod { keep, idx: mapped(idx), shadow: mapped(shadow) }
    };
    std::thread::scope(|s| {
        let jobs: Vec<_> = prims.iter().zip(&rooms).map(|(p, r)| s.spawn(|| one(p, r))).collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect()
    })
}

#[cfg(test)]
mod tests {
    /// How much is left at a few sizes, and how long it takes.
    #[test]
    fn fewer_triangles_at_her_size() {
        let path = std::env::var("MEDEA_TEST_MODEL").unwrap_or_default();
        let Ok(m) = crate::model::load(&path) else { return };
        let all = |f: &dyn Fn(&super::Lod) -> usize, l: &[super::Lod]| l.iter().map(f).sum::<usize>();
        let full = m.prims.iter().map(|p| p.indices.len() / 3).sum::<usize>();
        for ppm in [150.0, 235.0, 294.0, 470.0, 900.0] {
            let t = std::time::Instant::now();
            let l = super::all(&m.prims, &m.materials, ppm);
            let (n, sh, v) = (all(&|l| l.idx.len() / 3, &l), all(&|l| l.shadow.len() / 3, &l), all(&|l| l.keep.len(), &l));
            eprintln!("{ppm} px/m: {n} of {full} triangles, {sh} for shadows, {v} points, {:.2} s", t.elapsed().as_secs_f32());
            for (p, l) in m.prims.iter().zip(&l) {
                assert!(l.idx.iter().chain(&l.shadow).all(|&i| (i as usize) < l.keep.len()));
                if std::env::var_os("MEDEA_TEST_VERBOSE").is_some() && p.indices.len() > 20000 {
                    eprintln!("   {:24} {} -> {} / {}", m.materials[p.material].name, p.indices.len() / 3, l.idx.len() / 3, l.shadow.len() / 3);
                }
            }
            assert!(n <= full && sh <= n);
        }
    }
}
