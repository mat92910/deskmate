//! wgpu renderer: MToon-style toon shading with outlines, premultiplied-alpha output. Avatars whose
//! materials ask for it (`Surface`) are lit as real materials instead: a studio light rig with metal
//! reflections, cloth sheen, hair gloss, soft toon skin and shadows cast by one part on another.
//!
//! Her points are moved by the graphics card, once a frame (`SKIN`), and every pass draws the result.
//! Her pictures are kept only as sharp as they can be seen at her size (`sharp_to`).

use crate::model::{Blend, Cull, Model, Surface};
use crate::rig::Rig;
use anyhow::{anyhow, Result};
use glam::{Mat4, Vec3};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

/// A point comes in two pieces: where it is and its normal, which change all the time, and what never
/// does (its place on the pictures, and how much open sky reaches it).
const PLACE: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x3];
const BOTH: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm16x4];
const REST: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![2 => Float32x2, 3 => Float32];

/// bytes of a point's first piece
const MOVES: u64 = 20;

fn piece(attributes: &[wgpu::VertexAttribute], bytes: u64) -> Option<wgpu::VertexBufferLayout<'_>> {
    Some(wgpu::VertexBufferLayout { array_stride: bytes, step_mode: wgpu::VertexStepMode::Vertex, attributes })
}

/// A place and a normal as the graphics card has them: the normal in 16 bits a direction.
fn laid_out(p: [f32; 3], n: [f32; 3]) -> [u32; 5] {
    let q = |x: f32| (x.clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16 as u32;
    [p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), q(n[0]) | q(n[1]) << 16, q(n[2])]
}

/// Moves a part's points to where her bones are now: the same sums as `Rig::skin`.
const SKIN: &str = r#"
struct Info { first: u32, count: u32, pad0: u32, pad1: u32 };
@group(0) @binding(0) var<uniform> info: Info;
@group(0) @binding(1) var<storage, read> base: array<u32>;    // 5 a point: place, normal (packed)
@group(0) @binding(2) var<storage, read> fixed: array<vec4<u32>>;   // joints and weights, two to a word
@group(0) @binding(3) var<storage, read> bones: array<vec4<f32>>;   // 3 rows each
@group(0) @binding(4) var<storage, read_write> out: array<u32>;   // laid out like `base`

@compute @workgroup_size(64)
fn skin(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= info.count) { return; }
    let i = info.first + id.x;
    let b = i * 5u;
    let p = vec4<f32>(bitcast<f32>(base[b]), bitcast<f32>(base[b + 1u]), bitcast<f32>(base[b + 2u]), 1.0);
    let n = vec4<f32>(unpack2x16snorm(base[b + 3u]), unpack2x16snorm(base[b + 4u]).x, 0.0);
    let f = fixed[i];
    let joint = vec4<u32>(f.x & 0xffffu, f.x >> 16u, f.y & 0xffffu, f.y >> 16u);
    var w = vec4<f32>(unpack2x16unorm(f.z), unpack2x16unorm(f.w));
    w = w / (w.x + w.y + w.z + w.w);
    var sp = vec3<f32>(0.0);
    var sn = vec3<f32>(0.0);
    for (var k = 0u; k < 4u; k++) {
        if (w[k] > 0.0) {
            let m = joint[k] * 3u;
            sp += vec3<f32>(dot(bones[m], p), dot(bones[m + 1u], p), dot(bones[m + 2u], p)) * w[k];
            sn += vec3<f32>(dot(bones[m], n), dot(bones[m + 1u], n), dot(bones[m + 2u], n)) * w[k];
        }
    }
    let l = length(sn);
    if (l > 1e-12) { sn = sn / l; } else { sn = vec3<f32>(0.0, 1.0, 0.0); }
    out[b] = bitcast<u32>(sp.x);
    out[b + 1u] = bitcast<u32>(sp.y);
    out[b + 2u] = bitcast<u32>(sp.z);
    out[b + 3u] = pack2x16snorm(sn.xy);
    out[b + 4u] = pack2x16snorm(vec2<f32>(sn.z, 0.0));
}
"#;

const SHADER: &str = r#"
struct Globals {
    view_proj: mat4x4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ambient: vec4<f32>,
    misc: vec4<f32>,
    clip: vec4<f32>,     // enabled, edge y, plane z: hide what's below the edge and behind the plane
    clip_x: vec4<f32>,   // ...and between these x (the edge's left and right ends)
    shadow_vp: mat4x4<f32>,
    shadow: vec4<f32>,   // on, size of a texel, depth offset
};
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var t_shadow: texture_depth_2d;
@group(0) @binding(2) var s_shadow: sampler_comparison;

struct Mat {
    color: vec4<f32>,
    shade: vec4<f32>,
    params: vec4<f32>,   // cutoff, shade_shift, shade_toony, blend (0 opaque, 1 cutout, 2 transparent)
    outline: vec4<f32>,  // rgb, width (m)
    rim: vec4<f32>,      // rgb, fresnel power
    extra: vec4<f32>,    // outline lighting mix, surface kind, has a normal map, has an orm map
};
// parts of it may be missing: cut out of a picture, or hidden behind a taskbar. What's whole is drawn
// without looking, so the card can skip what's hidden before colouring it
override HOLES: bool = true;

@group(1) @binding(0) var<uniform> m: Mat;
@group(1) @binding(1) var t_main: texture_2d<f32>;
@group(1) @binding(2) var t_shade: texture_2d<f32>;
@group(1) @binding(3) var samp: sampler;
@group(1) @binding(4) var t_normal: texture_2d<f32>;
@group(1) @binding(5) var t_orm: texture_2d<f32>;

struct VIn {
    @location(0) pos: vec3<f32>,
    @location(1) nrm: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) ao: f32,
};
struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) nrm: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) wpos: vec3<f32>,
    @location(3) ao: f32,
};

fn clipped(p: vec3<f32>) -> bool {
    return g.clip.x > 0.5 && p.y < g.clip.y && p.z < g.clip.z && p.x > g.clip_x.x && p.x < g.clip_x.y;
}

// `Layer::packed`: a point's share of sky, and what it's worn over
fn sky(ao: f32) -> f32 { return fract(ao) / 0.99; }

// how much further back a point is drawn than it is: her legs under a skirt, and the inside of the skirt with
// them, so that it stays behind the legs
fn behind(v: VIn) -> f32 {
    let layer = floor(v.ao);
    if (layer < 0.5 || layer == 16.0) { return 0.0; }
    let deep = vec3<f32>(g.view_proj[0].z, g.view_proj[1].z, g.view_proj[2].z);
    let metre = length(deep);
    var by = layer;
    if (layer > 15.5) { by = (layer - 16.0) * smoothstep(0.35, 0.80, dot(v.nrm, deep) / metre); }
    return by / 15.0 * YIELD * metre;
}

@vertex
fn vs(v: VIn) -> VOut {
    var o: VOut;
    o.clip = g.view_proj * vec4<f32>(v.pos, 1.0);
    o.clip.z += behind(v);
    o.wpos = v.pos;
    o.nrm = v.nrm;
    o.uv = v.uv;
    o.ao = sky(v.ao);
    return o;
}

@vertex
fn vs_outline(v: VIn) -> VOut {
    var o: VOut;
    // world-space width, with a floor in pixels so thin outlines stay visible when small on screen
    // (real materials get a finer line; the white glove a whole pixel, to show on a white window)
    let w = max(m.outline.w, g.misc.y * select(select(1.0, 0.62, m.extra.y > 0.5), 1.45, m.extra.y > 5.5));
    o.clip = g.view_proj * vec4<f32>(v.pos + normalize(v.nrm) * w, 1.0);
    o.wpos = v.pos;
    o.clip.z = o.clip.z + 0.0004 * o.clip.w + behind(v);
    o.nrm = v.nrm;
    o.uv = v.uv;
    o.ao = sky(v.ao);
    return o;
}

fn light_amount(n: vec3<f32>) -> f32 {
    let ndl = dot(n, g.light_dir.xyz);
    let min_t = m.params.y;
    let max_t = mix(1.0, m.params.y, m.params.z);
    return clamp((ndl - min_t) / max(0.0001, max_t - min_t), 0.0, 1.0);
}

// ---- real materials ------------------------------------------------------------------------

// how much of the key light reaches a point: 1 = all, 0 = in the shadow of another part of her
fn key_light(p: vec3<f32>, n: vec3<f32>, soft: f32) -> f32 {
    if (g.shadow.x < 0.5) { return 1.0; }
    // where a few large triangles stand for something round, one that's tilted the wrong way would be dark all
    // over: the more it leans away from the round shape, the further out the light is asked for
    let flat = cross(dpdx(p), dpdy(p));
    let lean = 1.0 - abs(dot(flat, n)) / max(length(flat), 1e-12);
    let q = (g.shadow_vp * vec4<f32>(p + n * (g.shadow.z + 0.05 * smoothstep(0.02, 0.25, lean)), 1.0)).xyz;
    let uv = vec2<f32>(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5);
    let r = g.shadow.y * soft;
    var s = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            s += textureSampleCompareLevel(t_shadow, s_shadow, uv + vec2<f32>(f32(x), f32(y)) * r, q.z);
        }
    }
    return mix(s / 9.0, 1.0, smoothstep(0.08, 0.32, lean));
}

// the same through a wide, even blur: for skin and hair, where a few samples far apart would print
// every strand's shadow several times over
fn soft_light(p: vec3<f32>, n: vec3<f32>, wide: f32) -> f32 {
    if (g.shadow.x < 0.5) { return 1.0; }
    let q = (g.shadow_vp * vec4<f32>(p + n * g.shadow.z, 1.0)).xyz;
    let uv = vec2<f32>(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5);
    let r = g.shadow.y * wide;
    var s = 0.0;
    SPIRAL
    return s;
}

// the studio she stands in, as seen in a mirror (rough 0) or a dull sheen (rough 1)
fn studio(r: vec3<f32>, rough: f32) -> vec3<f32> {
    let b = 0.10 + 0.75 * rough;
    let floor_c = vec3<f32>(0.235, 0.22, 0.215);
    let wall_c = vec3<f32>(0.43, 0.465, 0.53);
    let sky_c = vec3<f32>(0.80, 0.88, 1.00);
    var c = mix(floor_c, wall_c, smoothstep(-b, b * 0.6, r.y + 0.12));
    c = mix(c, sky_c, smoothstep(0.30 - b, 0.42 + b, r.y));
    // dark gap at the horizon: what makes metal read as metal
    c *= 1.0 - 0.55 * (1.0 - rough) * exp(-pow((r.y + 0.10) / (0.10 + 0.35 * rough), 2.0));
    // a big soft lamp up on the left, a strip light on the right, a cool one behind
    let e = mix(70.0, 3.0, sqrt(rough));
    let k = mix(3.4, 0.55, sqrt(rough));
    c += vec3<f32>(1.0, 0.965, 0.90) * k * pow(max(dot(r, normalize(vec3<f32>(-0.55, 0.62, 0.56))), 0.0), e);
    let pane = smoothstep(0.02, 0.05 + 0.4 * rough, abs(fract(atan2(r.x, r.z) * 1.9) - 0.5)) * smoothstep(0.0, 0.05 + 0.4 * rough, abs(r.y - 0.48));
    c += vec3<f32>(0.22, 0.25, 0.30) * (1.0 - rough) * (1.0 - rough) * smoothstep(0.12, 0.30, r.y) * smoothstep(0.92, 0.66, r.y) * pane;
    c += vec3<f32>(0.80, 0.90, 1.0) * k * 0.45 * pow(max(dot(r, normalize(vec3<f32>(0.88, 0.22, 0.42))), 0.0), e * 0.8);
    c += vec3<f32>(0.70, 0.84, 1.0) * k * 0.55 * pow(max(dot(r, normalize(vec3<f32>(0.60, 0.45, -0.66))), 0.0), e * 0.6);
    return c;
}

// gentle shoulder, so highlights roll off instead of clipping
fn shoulder(c: vec3<f32>) -> vec3<f32> {
    let k = vec3<f32>(0.72);
    return select(c, k + (1.0 - k) * (1.0 - exp(-(c - k) / (1.0 - k))), c > k);
}

// the finish: a little more depth in the shadows and colour in the middle, white left white
fn finish(c: vec3<f32>, kind: f32) -> vec3<f32> {
    if (kind > 5.5) { return c; }
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let deep = mix(x, x * x * (3.0 - 2.0 * x), select(0.22, 0.10, kind > 1.5 && kind < 2.5));
    let l = dot(deep, vec3<f32>(0.299, 0.587, 0.114));
    return clamp(mix(vec3<f32>(l), deep, 1.07), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn real_material(i: VOut, ng: vec3<f32>, albedo: vec3<f32>) -> vec3<f32> {
    let kind = m.extra.y;
    // her face is lit softly from the front; clothes and metal more from the side, which shows their form
    let l = select(normalize(vec3<f32>(-0.66, 0.50, 0.56)), g.light_dir.xyz, kind > 1.5 && kind < 4.5);
    let v = vec3<f32>(0.0, 0.0, 1.0);
    // directions of the texture's u and v across the surface
    let p1 = dpdx(i.wpos);
    let p2 = dpdy(i.wpos);
    let u1 = dpdx(i.uv);
    let u2 = dpdy(i.uv);
    let a1 = cross(p2, ng);
    let a2 = cross(ng, p1);
    let sg = sign(dot(p1, a1));
    var tu = (a1 * u1.x + a2 * u2.x) * sg;
    var tv = (a1 * u1.y + a2 * u2.y) * sg;
    let lu = length(tu);
    let lv = length(tv);
    let flat_uv = lu * lv < 1e-24;
    tu = tu / max(lu, 1e-12);
    tv = tv / max(lv, 1e-12);
    let nm = textureSampleBias(t_normal, samp, i.uv, -0.6).xy * 2.0 - 1.0;
    let orm_t = textureSampleBias(t_orm, samp, i.uv, -0.6).rgb;
    var n = ng;
    if (m.extra.z > 0.5 && !flat_uv) {
        n = normalize(ng * sqrt(max(1.0 - dot(nm, nm), 0.05)) + tu * nm.x - tv * nm.y);
    }
    var orm = vec3<f32>(1.0, 0.6, 0.0);
    if (m.extra.w > 0.5) { orm = orm_t; }
    let ao = clamp(i.ao, 0.0, 1.0) * orm.x;
    // detail finer than a pixel turns into roughness instead of sparkle
    let d1 = dpdx(n);
    let d2 = dpdy(n);
    let rough = clamp(sqrt(orm.y * orm.y + min(0.6 * (dot(d1, d1) + dot(d2, d2)), 0.22)), 0.06, 1.0);
    let ndl = dot(n, l);
    let ndv = clamp(n.z, 0.0, 1.0);
    let h = normalize(l + v);
    let edge = pow(1.0 - ndv, 3.0);
    let up = n.y * 0.5 + 0.5;
    let back = smoothstep(-0.1, 0.8, dot(n, normalize(vec3<f32>(0.72, 0.42, -0.55))));   // light from behind, right
    let key = vec3<f32>(1.0, 0.972, 0.935);

    if (kind > 5.5) {
        // the petting glove: soft matte white, its form shown by wide, cool shading
        let gl = normalize(vec3<f32>(-0.50, 0.52, 0.70));
        let sh = soft_light(i.wpos, ng, 5.0);
        let w = dot(n, gl);
        // turning away from the light it goes through a warm grey into a cool one, never dark
        var c = mix(vec3<f32>(0.300, 0.335, 0.420), vec3<f32>(0.600, 0.610, 0.635), smoothstep(-0.60, 0.40, w));
        c = mix(c, vec3<f32>(0.930, 0.920, 0.895), smoothstep(0.10, 0.98, w) * mix(0.30, 1.0, sh));
        c *= mix(0.80, 1.0, sh);
        // hollows between the fingers and under the cuff
        c *= mix(vec3<f32>(0.20, 0.225, 0.30), vec3<f32>(1.0), smoothstep(0.22, 1.0, ao));
        c *= 1.0 - 0.26 * pow(1.0 - ndv, 2.0);
        c += vec3<f32>(0.50, 0.66, 1.0) * edge * back * 0.30;
        return shoulder(albedo * c);
    }

    if (kind < 1.5 || kind > 4.5) {
        let cloth = kind > 4.5;
        let metal = orm.z;
        let sh = key_light(i.wpos, ng, 1.3);
        let d = smoothstep(select(-0.02, -0.06, cloth), select(0.72, 1.02, cloth), ndl) * sh;
        let amb = mix(vec3<f32>(0.215, 0.20, 0.20), vec3<f32>(0.36, 0.395, 0.47), up) * mix(0.25, 1.0, ao) * select(1.0, 0.80, cloth);
        let f0 = mix(vec3<f32>(select(0.04, 0.034, cloth)), albedo, metal);
        // light scattered from under the surface
        var c = albedo * (1.0 - metal) * (key * select(0.88, 1.22, cloth) * d * mix(select(1.0, 0.45, cloth), 1.0, smoothstep(0.15, 0.75, ao)) + amb);
        // light mirrored by it: the lamp itself...
        let a = rough * rough;
        let ndh = clamp(dot(n, h), 0.0, 1.0);
        let q = ndh * ndh * (a * a - 1.0) + 1.0;
        let gg = a * a / (3.14159 * q * q);
        let vis = 0.25 / mix(1.0, max(dot(l, h), 0.2) * max(dot(l, h), 0.2), 1.0 - a);
        c += (f0 + (1.0 - f0) * pow(1.0 - clamp(dot(v, h), 0.0, 1.0), 5.0)) * min(gg * vis, 6.0) * clamp(ndl, 0.0, 1.0) * sh * key * select(1.0, 0.9, cloth);
        // ...and the room
        let k4 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022) * rough + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
        let a4 = min(k4.x * k4.x, exp2(-9.28 * ndv)) * k4.x + k4.y;
        let ab = vec2<f32>(-1.04, 1.04) * a4 + k4.zw;
        // (occlusion is baked with her arms out, so it never blacks a mirror out completely)
        let ao2 = mix(0.42, 1.0, ao);
        let so = clamp(pow(ndv + ao2, 1.0 + rough) - 1.0 + ao2, 0.0, 1.0) * mix(0.66, 1.0, sh);
        c += studio(reflect(-v, n), rough) * (f0 * ab.x + ab.y * select(1.0, 0.38, cloth)) * so;
        if (cloth) {
            // the nap: a broad, soft gleam where folds turn towards the light, strongest on dark cloth
            let gleam = pow(clamp(dot(n, h), 0.0, 1.0), 9.0) * d + 0.35 * pow(clamp(dot(n, normalize(vec3<f32>(0.80, 0.35, 0.48))), 0.0, 1.0), 14.0);
            c += (vec3<f32>(0.030, 0.0305, 0.0325) + albedo * 0.10) * gleam * mix(0.3, 1.0, ao) * (1.35 - orm.y);
            // fibres standing up at the edge catch the light
            c += (albedo * 0.8 + 0.008) * pow(1.0 - ndv, 2.6) * (0.20 + 0.5 * d) * ao;
            let rich = smoothstep(0.03, 0.25, max(albedo.r, max(albedo.g, albedo.b)) - min(albedo.r, min(albedo.g, albedo.b)));
            c += albedo * rich * (1.0 - metal) * (0.38 * pow(1.0 - ndv, 1.6) + 0.20 * pow(clamp(dot(n, h), 0.0, 1.0), 5.0)) * mix(0.35, 1.0, sh) * ao;
        }
        c += mix(vec3<f32>(0.55, 0.68, 0.85), albedo, 0.35) * edge * back * select(0.62, 0.16, cloth) * ao;
        // a thin cool light along both sides, so dark clothes keep their outline against a dark desktop
        let side = smoothstep(0.55, 0.95, 1.0 - ndv) * smoothstep(0.05, 0.75, abs(n.x)) * mix(0.35, 1.0, back);
        c += vec3<f32>(0.62, 0.74, 0.95) * side * select(0.10, 0.115, cloth) * mix(0.3, 1.0, ao);
        return shoulder(c);
    }

    if (kind < 2.5) {
        // skin: soft-edged toon shadow, warm where the light fades, never grey
        let sh = soft_light(i.wpos, ng, 8.5);
        let d = smoothstep(-0.20, 0.42, ndl + 0.04) * mix(0.18, 1.0, smoothstep(0.02, 0.98, sh));
        let shade = vec3<f32>(0.800, 0.640, 0.640);
        var c = albedo * mix(shade, vec3<f32>(1.02, 1.005, 0.99), d);
        c += albedo * vec3<f32>(0.120, 0.022, 0.004) * 4.0 * d * (1.0 - d) * 0.50;
        // light coming through from behind at thin places (ears, fingers, the rim of the cheek)
        c += albedo * vec3<f32>(0.16, 0.045, 0.03) * pow(1.0 - ndv, 2.0) * smoothstep(-0.3, 0.6, dot(n, normalize(vec3<f32>(0.6, 0.35, -0.5)))) * 0.8;
        c *= mix(vec3<f32>(0.70, 0.50, 0.48), vec3<f32>(1.0), smoothstep(0.0, 0.85, ao));
        c += vec3<f32>(1.0, 0.86, 0.78) * edge * back * 0.34;
        c += vec3<f32>(0.050) * pow(clamp(dot(n, h), 0.0, 1.0), 26.0) * d;
        // lips and the tip of the nose shine a little
        let gloss = clamp((0.60 - orm.y) * 2.6, 0.0, 1.0);
        c += vec3<f32>(0.42, 0.38, 0.37) * gloss * pow(clamp(dot(n, h), 0.0, 1.0), 70.0) * d;
        return shoulder(c);
    }

    if (kind < 3.5) {
        // hair: gloss that runs across the strands, in two bands
        let sh = soft_light(i.wpos, ng, 6.0);
        let d = smoothstep(-0.25, 0.65, ndl) * mix(0.25, 1.0, sh);
        let deep = smoothstep(0.0, 0.62, ao);
        var c = albedo * (mix(m.shade.rgb, vec3<f32>(1.03, 1.02, 1.005), d));
        // (light finds its way through white hair, so its hollows never go dark)
        let white = smoothstep(0.45, 0.80, dot(albedo, vec3<f32>(0.3, 0.55, 0.15)));
        c *= mix(mix(vec3<f32>(0.42, 0.44, 0.56), vec3<f32>(0.60, 0.63, 0.75), white), vec3<f32>(1.0), deep);
        if (!flat_uv) {
            let j = orm.y - 0.5;
            let t1 = normalize(tv + n * (0.10 + j * 0.45));
            let t2 = normalize(tv + n * (-0.16 + j * 0.60));
            let h1 = dot(t1, h);
            let h2 = dot(t2, h);
            let s1 = pow(sqrt(max(1.0 - h1 * h1, 0.0)), 150.0);
            let s2 = pow(sqrt(max(1.0 - h2 * h2, 0.0)), 34.0);
            let gate = smoothstep(0.05, 0.6, ndl) * mix(0.15, 1.0, sh) * deep * smoothstep(0.1, 0.7, ndv);
            // (white hair gleams white; coloured hair gleams in a paler shade of its own colour)
            let pale = smoothstep(0.30, 0.70, dot(albedo, vec3<f32>(0.3, 0.55, 0.15)));
            let glint = mix(albedo * 1.25 + 0.05, vec3<f32>(0.44, 0.44, 0.46), pale);
            c += (glint * s1 + albedo * vec3<f32>(0.16, 0.17, 0.22) * s2) * gate * orm.x;
        }
        c += mix(vec3<f32>(0.80, 0.88, 1.0), albedo * 1.4, 0.45) * pow(clamp(1.0 - abs(n.y - 0.42) * 2.6, 0.0, 1.0), 2.0) * smoothstep(0.35, 0.9, ndv) * deep * mix(0.35, 1.0, sh) * 0.10;
        c += mix(vec3<f32>(0.75, 0.86, 1.0), albedo, 0.4) * mix(albedo * 1.2 + 0.08, vec3<f32>(1.0), smoothstep(0.30, 0.70, dot(albedo, vec3<f32>(0.3, 0.55, 0.15)))) * edge * back * 0.45 * deep;
        return shoulder(c);
    }

    // eyes: nearly self-lit, a little dimmer under the fringe
    let sh = soft_light(i.wpos, ng, 5.0);
    var c = albedo;
    if (m.extra.z < -0.5 && !flat_uv) {
        // (an iris lies a little way behind the glass: seen from the side, it slides over)
        let side = vec2<f32>(dot(v, tu), dot(v, tv)) / max(n.z, 0.35);
        c = textureSampleLevel(t_main, samp, i.uv - side * 0.010, 0.0).rgb * m.color.rgb;
    }
    c *= mix(vec3<f32>(0.78, 0.74, 0.86), vec3<f32>(1.0), sh);
    return c;
}

// (a knee that's a little way through a skirt doesn't cast its shadow on it either)
fn shaded(pos: vec3<f32>, ao: f32) -> vec4<f32> {
    var c = g.shadow_vp * vec4<f32>(pos, 1.0);
    let layer = floor(ao);
    if (layer < 15.5) { c.z += layer / 15.0 * YIELD * length(vec3<f32>(g.shadow_vp[0].z, g.shadow_vp[1].z, g.shadow_vp[2].z)); }
    return c;
}

struct SOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_shadow(@location(0) pos: vec3<f32>, @location(3) ao: f32) -> @builtin(position) vec4<f32> {
    return shaded(pos, ao);
}

@vertex
fn vs_shadow_holes(@location(0) pos: vec3<f32>, @location(2) uv: vec2<f32>, @location(3) ao: f32) -> SOut {
    return SOut(shaded(pos, ao), uv);
}

// cut-out edges (lace, a coat's notches) cast the shadow of what's left, not of the whole sheet
@fragment
fn fs_shadow(i: SOut) {
    if (m.params.w > 0.5 && textureSampleBias(t_main, samp, i.uv, -0.8).a * m.color.a < m.params.x) {
        discard;
    }
}

@fragment
fn fs(i: VOut, @builtin(front_facing) ff: bool) -> @location(0) vec4<f32> {
    if (HOLES && clipped(i.wpos)) {
        discard;
    }
    let base = textureSampleBias(t_main, samp, i.uv, -0.8) * m.color;
    let sh = textureSampleBias(t_shade, samp, i.uv, -0.8).rgb * m.shade.rgb;
    if (HOLES && m.params.w > 0.5 && m.params.w < 1.5 && base.a < m.params.x) {
        discard;
    }
    var n = normalize(i.nrm);
    if (!ff) { n = -n; }
    if (m.extra.y > 0.5) {
        let c = finish(real_material(i, n, base.rgb), m.extra.y);
        var ra = base.a;
        if (m.params.w < 1.5) { ra = 1.0; }
        ra = ra * g.misc.z;
        return vec4<f32>(c * ra, ra);
    }
    let li = light_amount(n);
    var col = mix(sh, base.rgb, li) * g.light_color.rgb;
    col = col + base.rgb * g.ambient.rgb;
    let rim = pow(clamp(1.0 - abs(n.z), 0.0, 1.0), max(m.rim.w, 0.01));
    col = col + m.rim.rgb * rim;
    var a = base.a;
    if (m.params.w < 1.5) { a = 1.0; }
    a = a * g.misc.z;
    return vec4<f32>(col * a, a);
}

@fragment
fn fs_outline(i: VOut) -> @location(0) vec4<f32> {
    if (HOLES && clipped(i.wpos)) {
        discard;
    }
    let base = textureSampleBias(t_main, samp, i.uv, -0.8) * m.color;
    if (HOLES && m.params.w > 0.5 && m.params.w < 1.5 && base.a < m.params.x) {
        discard;
    }
    let a = g.misc.z;
    if (m.extra.y > 0.5) {
        // a deep tint of the surface's own colour rather than ink
        return vec4<f32>(base.rgb * m.outline.rgb * a, a);
    }
    let lit = mix(vec3<f32>(1.0), g.light_color.rgb, m.extra.x);
    return vec4<f32>(m.outline.rgb * lit * a, a);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    light_dir: [f32; 4],
    light_color: [f32; 4],
    ambient: [f32; 4],
    misc: [f32; 4],
    clip: [f32; 4],
    clip_x: [f32; 4],
    shadow_vp: [[f32; 4]; 4],
    shadow: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MatU {
    color: [f32; 4],
    shade: [f32; 4],
    params: [f32; 4],
    outline: [f32; 4],
    rim: [f32; 4],
    extra: [f32; 4],
}

/// The shadow blur's 24 places, in a spiral, written out: working them out for every pixel is slow.
fn shader() -> String {
    let k = |i: i32| 1.0 - 0.75 * (i as f64 + 0.5) / 24.0;
    let all: f64 = (0..24).map(k).sum();
    let taps: String = (0..24)
        .map(|i| {
            let (d, a) = (((i as f64 + 0.5) / 24.0).sqrt(), i as f64 * 2.399963);
            format!("s += {:.9} * textureSampleCompareLevel(t_shadow, s_shadow, uv + vec2<f32>({:.9}, {:.9}) * r, q.z);\n    ", k(i) / all, a.cos() * d, a.sin() * d)
        })
        .collect();
    SHADER.replace("SPIRAL", &taps).replace("YIELD", &format!("{:.4}", crate::cover::YIELD))
}

/// One part of her. All parts share the same few buffers, one after another, so that the card is told
/// as little as possible for each frame: one go moves every point, and one draws nearly all of her shadow.
struct PrimGpu {
    /// its points in the shared buffers
    first: u32,
    points: u32,
    /// for moving it by itself, while the petting hand is about (None: the hand, which isn't moved here)
    skin: Option<wgpu::BindGroup>,
    shapes: Vec<(usize, f32)>,
    /// it was last worked out on the processor (its `rest` may have been shaded by the petting hand)
    by_hand: bool,
    /// its triangles, and the fewer ones of its shadow (None: in with the others', see `Shared::plain`)
    idx: std::ops::Range<u32>,
    shadow: Option<std::ops::Range<u32>>,
    /// which of the part's points these are (see lod.rs)
    keep: Vec<u32>,
    material: usize,
}

struct Shared {
    /// as modelled (with her face's expression), and as posed
    base: wgpu::Buffer,
    moves: wgpu::Buffer,
    rest: wgpu::Buffer,
    idx: wgpu::Buffer,
    shadow: wgpu::Buffer,
    /// the shadow of everything that's whole and always there
    plain: std::ops::Range<u32>,
    /// for moving everything at once
    skin: wgpu::BindGroup,
    points: u32,
}

#[derive(Hash, PartialEq, Eq, Clone, Copy)]
enum Kind {
    Opaque,
    Blend,
    BlendZ,
    Outline,
}

/// The region hidden behind a taskbar or window (world metres): below the top edge `y`, behind
/// its front face `z`, between its left and right ends `x0`..`x1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    pub y: f32,
    pub z: f32,
    pub x0: f32,
    pub x1: f32,
}

impl Clip {
    #[cfg_attr(windows, allow(dead_code))]
    pub fn hides(&self, p: [f32; 3]) -> bool {
        p[1] < self.y && p[2] < self.z && p[0] > self.x0 && p[0] < self.x1
    }
}

pub struct Renderer {
    /// hide what's behind the taskbar or window she's climbing up from behind
    pub clip: Option<Clip>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub format: wgpu::TextureFormat,
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    pipelines: HashMap<(Kind, u8, bool), wgpu::RenderPipeline>,
    globals: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    mat_bgs: Vec<wgpu::BindGroup>,
    shared: Shared,
    prims: Vec<PrimGpu>,
    /// for every point of every part: is it worn under loose cloth (see `cover`)
    layers: Vec<Vec<crate::cover::Layer>>,
    draw_order: Vec<usize>,
    targets: Option<(u32, u32, wgpu::TextureView, wgpu::TextureView)>,
    outline_mats: Vec<bool>,
    #[cfg_attr(windows, allow(dead_code))]
    crop_tex: Option<(u32, u32, wgpu::Texture, wgpu::TextureView)>,
    /// for drawing her into memory (see `read_back`): the size, the picture, and where it's copied to
    memory: Option<((u32, u32), wgpu::Texture, wgpu::Buffer)>,
    /// what the key light sees, for avatars with real materials
    shadow: Option<ShadowMap>,
    model_height: f32,
    skinner: wgpu::ComputePipeline,
    bones: wgpu::Buffer,
    /// the pose her points were last moved to
    stamp: u64,
    shadow_vp: (Mat4, [f32; 4]),
    /// up to how many pixels a metre she looks as good as she can
    pub sharp_to: f32,
}

/// What a picture holds: colour, numbers in three channels, or a surface's relief in two.
#[derive(Clone, Copy, PartialEq)]
enum Texels {
    Colour,
    Data,
    Relief,
}

struct ShadowMap {
    view: wgpu::TextureView,
    /// for what's whole, and for what has holes in it
    pipelines: [wgpu::RenderPipeline; 2],
    globals_bg: wgpu::BindGroup,
}

/// how many times over her edges are smoothed (eight looks hardly any better, and costs a third more)
const SAMPLES: u32 = 4;
const SHADOW_SIZE: u32 = 2048;
/// bytes a bone takes in `Renderer::bones`: three rows of its matrix
const BONE: usize = 48;

/// A part's points and normals with these face shapes on, as `SKIN` reads them.
fn shaped(p: &crate::model::Primitive, keep: &[u32], active: &[(usize, f32)]) -> Vec<[u32; 5]> {
    keep.iter()
        .map(|&v| {
            let (p, n) = p.shaped(v as usize, active);
            laid_out(p.to_array(), n.normalize_or_zero().to_array())
        })
        .collect()
}

/// What stays the same about a part's points: where they are on the pictures, and their share of sky.
/// (with it: what it's worn over, see `cover`)
fn unchanging(p: &crate::model::Primitive, layer: &[crate::cover::Layer], keep: &[u32]) -> Vec<[f32; 3]> {
    keep.iter().map(|&v| v as usize).map(|v| [p.uvs[v].x, p.uvs[v].y, layer[v].packed(p.ao.get(v).copied().unwrap_or(1.0))]).collect()
}

/// The same triangles in an order that reuses the corners just worked out, so the graphics card does
/// each one fewer times (Sander, Nehab and Barczak 2007, "Fast triangle reordering").
fn neighbours_first(idx: &[u32], n: usize) -> Vec<u32> {
    const CACHE: i64 = 24;
    let mut live = vec![0u32; n];
    idx.iter().for_each(|&v| live[v as usize] += 1);
    let mut start = vec![0usize; n + 1];
    for v in 0..n {
        start[v + 1] = start[v] + live[v] as usize;
    }
    let (mut fill, mut of) = (start.clone(), vec![0u32; idx.len()]);
    for (i, &v) in idx.iter().enumerate() {
        of[fill[v as usize]] = i as u32 / 3;
        fill[v as usize] += 1;
    }
    let mut done = vec![false; idx.len() / 3];
    let mut when = vec![0i64; n];
    let (mut now, mut next, mut recent, mut out) = (CACHE + 1, 0usize, Vec::new(), Vec::with_capacity(idx.len()));
    let mut fan = (n > 0).then_some(0usize);
    while let Some(f) = fan {
        let mut round = Vec::new();
        for &t in &of[start[f]..start[f + 1]] {
            if std::mem::replace(&mut done[t as usize], true) {
                continue;
            }
            for &v in &idx[t as usize * 3..t as usize * 3 + 3] {
                out.push(v);
                recent.push(v);
                round.push(v);
                live[v as usize] -= 1;
                if now - when[v as usize] > CACHE {
                    when[v as usize] = now;
                    now += 1;
                }
            }
        }
        // next: the corner that has waited longest among those that will still be remembered
        fan = round
            .iter()
            .filter(|&&v| live[v as usize] > 0)
            .max_by_key(|&&v| {
                let age = now - when[v as usize];
                if age + 2 * live[v as usize] as i64 <= CACHE { age } else { 0 }
            })
            .map(|&v| v as usize);
        while fan.is_none() {
            match recent.pop() {
                Some(v) if live[v as usize] > 0 => fan = Some(v as usize),
                Some(_) => {}
                None => {
                    while next < n && live[next] == 0 {
                        next += 1;
                    }
                    if next == n {
                        break;
                    }
                    fan = Some(next);
                }
            }
        }
    }
    out
}

/// How many of each picture's largest sizes can't be seen at this many pixels a metre (None: the
/// picture isn't used at all), and up to how many pixels a metre that holds.
fn spare_levels(model: &Model, px_per_m: f32) -> (Vec<Option<u32>>, f32) {
    // per picture: (texels a metre, area) of every triangle it's on
    let mut on: Vec<Option<Vec<(f32, f32)>>> = vec![None; model.textures.len()];
    let mut whole = vec![false; model.textures.len()];
    for p in &model.prims {
        let Some(mat) = model.materials.get(p.material) else { continue };
        let mut used: Vec<usize> = [mat.tex, mat.shade_tex, mat.normal_tex, mat.orm_tex].into_iter().flatten().filter(|&t| t < on.len()).collect();
        used.sort();
        used.dedup();
        if let (true, Some(t)) = (mat.name.contains("Iris"), mat.tex.filter(|&t| t < on.len())) {
            // (the shader always reads the full size of this one)
            whole[t] = true;
        }
        for t in used {
            let (w, h) = (model.textures[t].width as f32, model.textures[t].height as f32);
            let list = on[t].get_or_insert_with(Vec::new);
            for i in p.indices.chunks_exact(3) {
                let [a, b, c] = [i[0] as usize, i[1] as usize, i[2] as usize];
                let (e1, e2) = (p.positions[b] - p.positions[a], p.positions[c] - p.positions[a]);
                let (t1, t2) = (p.uvs[b] - p.uvs[a], p.uvs[c] - p.uvs[a]);
                let area = e1.cross(e2).length();
                if area < 1e-12 {
                    continue;
                }
                // the picture's stretch over the triangle: along x (on e1) and y (square to it)
                let l = e1.length();
                let (x2, y2) = (e2.dot(e1) / l, area / l);
                let (dx, d2) = ((t1.x * w / l, t1.y * h / l), (t2.x * w, t2.y * h));
                let dy = ((d2.0 - dx.0 * x2) / y2, (d2.1 - dx.1 * x2) / y2);
                // its larger principal stretch
                let (e, f, g) = (dx.0 * dx.0 + dx.1 * dx.1, dx.0 * dy.0 + dx.1 * dy.1, dy.0 * dy.0 + dy.1 * dy.1);
                let s = ((e + g) * 0.5 + (((e - g) * 0.5).powi(2) + f * f).sqrt()).sqrt();
                // (small fittings take one flat colour from a single spot: no sharpness to lose)
                if s > 100.0 {
                    list.push((s, area));
                }
            }
        }
    }
    let mut sharp_to = f32::INFINITY;
    let spare = on
        .into_iter()
        .zip(whole)
        .enumerate()
        .map(|(t, (list, whole))| {
            let mut list = list?;
            if whole || list.is_empty() {
                return Some(0);
            }
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            // the most magnified part of it (a few stray slivers, one part in a thousand, don't count)
            let all: f32 = list.iter().map(|x| x.1).sum();
            let mut sum = 0.0;
            let least = list.iter().find(|x| { sum += x.1; sum > all * 0.001 }).map_or(0.0, |x| x.0);
            // the shader asks for 0.8 of a size sharper than usual; a picture lying askew to the pixels
            // counts for up to half a size less, and clothes and skin stretch a little
            let see = least.max(1e-6).log2() - 0.8 - 0.5 - 0.2;
            let levels = 32 - model.textures[t].width.max(model.textures[t].height).leading_zeros();
            let skip = ((see - px_per_m.max(1.0).log2()).floor().max(0.0) as u32).min(levels.saturating_sub(4));
            if skip > 0 {
                sharp_to = sharp_to.min((see - skip as f32).exp2());
            }
            Some(skip)
        })
        .collect();
    (spare, sharp_to)
}

impl Renderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat, model: &Model, px_per_m: f32) -> Result<Self> {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("toon"),
            source: wgpu::ShaderSource::Wgsl(shader().into()),
        });
        let globals_entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let g_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[
                globals_entry,
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let tex_entry = |b| wgpu::BindGroupLayoutEntry {
            binding: b,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let m_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("material"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                tex_entry(1),
                tex_entry(2),
                tex_entry(4),
                tex_entry(5),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("toon"),
            bind_group_layouts: &[Some(&g_layout), Some(&m_layout)],
            immediate_size: 0,
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let casts: Vec<bool> = model
            .prims
            .iter()
            .map(|p| model.materials.get(p.material).is_some_and(|m| m.surface != Surface::Toon && matches!(m.blend, Blend::Opaque | Blend::Cutout)))
            .collect();
        let real = casts.iter().any(|c| *c);
        let side = if real { SHADOW_SIZE } else { 1 };
        let shadow_view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("shadow"),
                size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &g_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&shadow_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&shadow_samp) },
            ],
        });
        let shadow = real.then(|| {
            let l = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("shadow"), entries: &[globals_entry] });
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("shadow"), bind_group_layouts: &[Some(&l), Some(&m_layout)], immediate_size: 0 });
            let with_uv = [piece(&PLACE, MOVES), piece(&REST, 12)];
            let pipelines = [false, true].map(|holes| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("shadow"),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(if holes { "vs_shadow_holes" } else { "vs_shadow" }),
                    compilation_options: Default::default(),
                    buffers: &with_uv,
                },
                primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState { constant: 0, slope_scale: 1.5, clamp: 0.0 },
                }),
                multisample: Default::default(),
                fragment: holes.then(|| wgpu::FragmentState { module: &shader, entry_point: Some("fs_shadow"), compilation_options: Default::default(), targets: &[] }),
                multiview_mask: None,
                cache: None,
            }));
            let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("shadow"),
                layout: &l,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() }],
            });
            ShadowMap { view: shadow_view.clone(), pipelines, globals_bg }
        });

        // textures
        let white = Self::upload_texture(&device, &queue, 1, 1, &[255, 255, 255, 255], Texels::Colour, 0);
        let (spare, sharp_to) = spare_levels(model, px_per_m);
        let texs: Vec<Option<wgpu::TextureView>> = model
            .textures
            .iter()
            .zip(&spare)
            .enumerate()
            .map(|(i, (t, spare))| {
                let kind = if !t.linear { Texels::Colour } else if model.materials.iter().any(|m| m.orm_tex == Some(i) || m.tex == Some(i) || m.shade_tex == Some(i)) { Texels::Data } else { Texels::Relief };
                let view = Self::upload_texture(&device, &queue, t.width, t.height, &t.rgba, kind, (*spare)?);
                // (one at a time: the copies on the way there would otherwise take as much memory again)
                queue.submit([]);
                let _ = device.poll(wgpu::PollType::wait_indefinitely());
                Some(view)
            })
            .collect();
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("samp"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 1,
            ..Default::default()
        });
        let mut mat_bgs = Vec::new();
        let mut outline_mats = Vec::new();
        for mat in &model.materials {
            let blend = match mat.blend {
                Blend::Opaque => 0.0,
                Blend::Cutout => 1.0,
                _ => 2.0,
            };
            let u = MatU {
                color: mat.color.to_array(),
                shade: mat.shade_color.extend(1.0).to_array(),
                params: [mat.cutoff, mat.shade_shift, mat.shade_toony, blend],
                outline: [mat.outline_color.x, mat.outline_color.y, mat.outline_color.z, mat.outline_width],
                rim: [mat.rim_color.x, mat.rim_color.y, mat.rim_color.z, mat.rim_power],
                extra: [mat.outline_lighting_mix, mat.surface as i32 as f32, if mat.name.contains("Iris") { -1.0 } else { mat.normal_tex.is_some() as i32 as f32 }, mat.orm_tex.is_some() as i32 as f32],
            };
            outline_mats.push(mat.outline_width > 0.0 && matches!(mat.blend, Blend::Opaque | Blend::Cutout));
            let ub = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mat"),
                contents: bytemuck::bytes_of(&u),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let main = mat.tex.and_then(|t| texs.get(t)?.as_ref()).unwrap_or(&white);
            let normal = mat.normal_tex.and_then(|t| texs.get(t)?.as_ref()).unwrap_or(&white);
            let orm = mat.orm_tex.and_then(|t| texs.get(t)?.as_ref()).unwrap_or(&white);
            let shade = mat.shade_tex.and_then(|t| texs.get(t)?.as_ref()).unwrap_or(main);
            mat_bgs.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mat"),
                layout: &m_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: ub.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(main) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(shade) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&sampler) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(normal) },
                    wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(orm) },
                ],
            }));
        }

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("skin"), source: wgpu::ShaderSource::Wgsl(SKIN.into()) });
        let skinner = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("skin"),
            layout: None,
            module: &module,
            entry_point: Some("skin"),
            compilation_options: Default::default(),
            cache: None,
        });
        let bones = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bones"),
            size: (model.skins.len().max(1) * model.nodes.len() * BONE) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lods = crate::lod::all(&model.prims, &model.materials, px_per_m);
        let layers = crate::cover::layers(model);
        // (a little bigger than this, and she needs more of her triangles)
        let sharp_to = sharp_to.min(px_per_m * 1.12);
        let is_hand: Vec<bool> = model.prims.iter().map(crate::pethand::is_hand).collect();
        // (the petting hand comes last: it's shaped on the processor)
        let mut order: Vec<usize> = (0..model.prims.len()).collect();
        order.sort_by_key(|&i| is_hand[i]);
        let blend = |i: usize| model.materials.get(model.prims[i].material).map_or(Blend::Opaque, |m| m.blend);
        let (mut base, mut fixed, mut rest, mut idx, mut dark) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut place = vec![(0u32, 0..0u32, None); model.prims.len()];
        for &i in &order {
            let (p, lod) = (&model.prims[i], &lods[i]);
            let first = rest.len() as u32;
            base.extend(shaped(p, &lod.keep, &[]));
            rest.extend(unchanging(p, &layers[i], &lod.keep));
            let bone = (p.skin * model.nodes.len()) as u32;
            fixed.extend(lod.keep.iter().map(|&v| v as usize).map(|v| {
                let (j, w) = (p.joints[v].map(|j| j + bone), p.weights[v].map(|w| (w.clamp(0.0, 1.0) * 65535.0).round() as u32));
                [j[0] | j[1] << 16, j[2] | j[3] << 16, w[0] | w[1] << 16, w[2] | w[3] << 16]
            }));
            let from = idx.len() as u32;
            idx.extend(if matches!(blend(i), Blend::Opaque | Blend::Cutout) { neighbours_first(&lod.idx, lod.keep.len()) } else { lod.idx.clone() });
            place[i] = (first, from..idx.len() as u32, None);
        }
        let alone = |i: usize| is_hand[i] || blend(i) != Blend::Opaque;
        for i in order.iter().copied().filter(|&i| casts[i] && !alone(i)) {
            dark.extend(neighbours_first(&lods[i].shadow, lods[i].keep.len()).into_iter().map(|v| v + place[i].0));
        }
        let plain = 0..dark.len() as u32;
        for i in order.iter().copied().filter(|&i| casts[i] && alone(i)) {
            let from = dark.len() as u32;
            dark.extend(neighbours_first(&lods[i].shadow, lods[i].keep.len()).into_iter().map(|v| v + place[i].0));
            place[i].2 = Some(from..dark.len() as u32);
        }
        let total = order.iter().filter(|&&i| !is_hand[i]).map(|&i| lods[i].keep.len() as u32).sum::<u32>();
        let filled = |label, bytes: &[u8], usage| device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytes, usage });
        use wgpu::BufferUsages as Use;
        let base = filled("base", bytemuck::cast_slice(&base), Use::STORAGE | Use::COPY_DST);
        let moves = device.create_buffer(&wgpu::BufferDescriptor { label: Some("moves"), size: rest.len().max(1) as u64 * MOVES, usage: Use::VERTEX | Use::STORAGE | Use::COPY_DST, mapped_at_creation: false });
        let fixed = filled("fixed", bytemuck::cast_slice(&fixed), Use::STORAGE);
        let mover = |first: u32, points: u32| {
            let info = filled("info", bytemuck::cast_slice(&[first, points, 0, 0]), Use::UNIFORM);
            let entries: Vec<_> = [&info, &base, &fixed, &bones, &moves].iter().enumerate().map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() }).collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("skin"), layout: &skinner.get_bind_group_layout(0), entries: &entries })
        };
        let prims: Vec<PrimGpu> = lods
            .into_iter()
            .zip(place)
            .enumerate()
            .map(|(i, (lod, (first, idx, shadow)))| {
                let points = lod.keep.len() as u32;
                PrimGpu { first, points, skin: (!is_hand[i]).then(|| mover(first, points)), shapes: Vec::new(), by_hand: false, idx, shadow, keep: lod.keep, material: model.prims[i].material.min(model.materials.len() - 1) }
            })
            .collect();
        let shared = Shared {
            skin: mover(0, total),
            points: total,
            rest: filled("rest", bytemuck::cast_slice(&rest), Use::VERTEX | Use::COPY_DST),
            idx: filled("idx", bytemuck::cast_slice(&idx), Use::INDEX),
            shadow: filled("shadow idx", bytemuck::cast_slice(&dark), Use::INDEX),
            plain,
            base,
            moves,
        };
        let mut draw_order: Vec<usize> = (0..prims.len()).collect();
        draw_order.sort_by_key(|&i| {
            let m = &model.materials[prims[i].material];
            let transparent = matches!(m.blend, Blend::Transparent | Blend::TransparentZWrite);
            (transparent as i32, m.render_queue)
        });

        let mut r = Renderer {
            clip: None,
            device,
            queue,
            format,
            shader,
            layers,
            layout,
            pipelines: HashMap::new(),
            globals,
            globals_bg,
            mat_bgs,
            shared,
            prims,
            draw_order,
            targets: None,
            outline_mats,
            crop_tex: None,
            memory: None,
            shadow,
            model_height: model.height,
            skinner,
            bones,
            stamp: 0,
            shadow_vp: (Mat4::IDENTITY, [0.0; 4]),
            sharp_to,
        };
        for cull in 0..3u8 {
            for kind in [Kind::Opaque, Kind::Blend, Kind::BlendZ] {
                r.pipeline(kind, cull, true);
            }
            r.pipeline(Kind::Opaque, cull, false);
        }
        r.pipeline(Kind::Outline, 1, true);
        r.pipeline(Kind::Outline, 1, false);
        Ok(r)
    }

    fn upload_texture(device: &wgpu::Device, queue: &wgpu::Queue, w: u32, h: u32, rgba: &[u8], kind: Texels, skip: u32) -> wgpu::TextureView {
        let halved = |a: u32, level: u32| (a >> level).max(1);
        let size = wgpu::Extent3d { width: halved(w, skip), height: halved(h, skip), depth_or_array_layers: 1 };
        // she's drawn far smaller than her textures: without smaller copies to sample from, fine
        // detail breaks up into dots and shimmers as she moves
        let levels = 32 - w.max(h).max(1).leading_zeros();
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("tex"),
            size,
            mip_level_count: levels - skip,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: match kind {
                Texels::Colour => wgpu::TextureFormat::Rgba8UnormSrgb,
                Texels::Data => wgpu::TextureFormat::Rgba8Unorm,
                Texels::Relief => wgpu::TextureFormat::Rg8Unorm,
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let (mut pw, mut ph, mut prev) = (w, h, std::borrow::Cow::Borrowed(rgba));
        for level in 0..levels {
            if level > 0 {
                let (nw, nh, next) = if kind == Texels::Colour { halve(pw, ph, &prev) } else { halve_data(pw, ph, &prev) };
                (pw, ph, prev) = (nw, nh, std::borrow::Cow::Owned(next));
            }
            if level >= skip {
                let (data, bytes) = if kind == Texels::Relief { (std::borrow::Cow::Owned(prev.chunks_exact(4).flat_map(|p| [p[0], p[1]]).collect::<Vec<u8>>()), 2) } else { (std::borrow::Cow::Borrowed(&prev[..]), 4) };
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: level - skip, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    &data,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bytes * pw), rows_per_image: Some(ph) },
                    wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 },
                );
            }
        }
        tex.create_view(&wgpu::TextureViewDescriptor::default())
    }

    fn pipeline(&mut self, kind: Kind, cull: u8, holes: bool) {
        if self.pipelines.contains_key(&(kind, cull, holes)) {
            return;
        }
        let premul = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let (blend, depth_write, vs, fs) = match kind {
            Kind::Opaque => (Some(premul), true, "vs", "fs"),
            Kind::Blend => (Some(premul), false, "vs", "fs"),
            Kind::BlendZ => (Some(premul), true, "vs", "fs"),
            Kind::Outline => (Some(premul), true, "vs_outline", "fs_outline"),
        };
        let cull_mode = match cull {
            0 => None,
            1 => Some(wgpu::Face::Front),
            _ => Some(wgpu::Face::Back),
        };
        let p = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("toon"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some(vs),
                compilation_options: Default::default(),
                buffers: &[piece(&BOTH, MOVES), piece(&REST, 12)],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(depth_write),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: SAMPLES, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some(fs),
                compilation_options: wgpu::PipelineCompilationOptions { constants: &[("HOLES", holes as i32 as f64)], ..Default::default() },
                targets: &[Some(wgpu::ColorTargetState { format: self.format, blend, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.insert((kind, cull, holes), p);
    }

    fn ensure_targets(&mut self, w: u32, h: u32) {
        if let Some((tw, th, _, _)) = &self.targets {
            if *tw == w && *th == h {
                return;
            }
        }
        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let msaa = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("msaa"),
            size,
            mip_level_count: 1,
            sample_count: SAMPLES,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let depth = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size,
            mip_level_count: 1,
            sample_count: SAMPLES,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.targets = Some((
            w,
            h,
            msaa.create_view(&wgpu::TextureViewDescriptor::default()),
            depth.create_view(&wgpu::TextureViewDescriptor::default()),
        ));
    }

    /// Draw the character. `view_proj` maps world metres to clip space; `px_per_m` keeps outlines >= ~1px.
    pub fn render(
        &mut self,
        target: &wgpu::TextureView,
        w: u32,
        h: u32,
        rig: &Rig,
        model: &Model,
        view_proj: Mat4,
        px_per_m: f32,
        opacity: f32,
    ) {
        let enc = self.draw(target, (w, h), rig, model, view_proj, px_per_m, opacity);
        self.queue.submit(Some(enc.finish()));
    }

    fn draw(&mut self, target: &wgpu::TextureView, (w, h): (u32, u32), rig: &Rig, model: &Model, view_proj: Mat4, px_per_m: f32, opacity: f32) -> wgpu::CommandEncoder {
        self.ensure_targets(w, h);
        let light = Vec3::new(-0.35, 0.55, 0.75).normalize();
        // the shadow map covers a box round her, as the lamp sees her; it moves in whole texels so
        // that shadow edges don't crawl as she walks
        // (on a second monitor she's in the same pose: her points and shadow are ready)
        let moved = self.stamp != rig.stamp;
        self.stamp = rig.stamp;
        if self.shadow.is_some() && moved {
            let (lo, hi) = rig.bounds();
            let r = ((hi - lo).length() * 0.5 + 0.03).clamp(self.model_height * 0.4, self.model_height);
            let r = (r / (self.model_height * 0.1)).ceil() * self.model_height * 0.1;
            let texel = 2.0 * r / SHADOW_SIZE as f32;
            // cast from further forward than she's lit from: short shadows, no long spikes from her fringe
            let from = Vec3::new(-0.20, 0.42, 0.88).normalize();
            let x = Vec3::Y.cross(from).normalize();
            let y = from.cross(x);
            let c = (lo + hi) * 0.5;
            let snap = |a: f32| (a / texel).round() * texel;
            let (cx, cy, cz) = (snap(c.dot(x)), snap(c.dot(y)), c.dot(from));
            let rot = Mat4::from_cols(x.extend(0.0), y.extend(0.0), from.extend(0.0), glam::Vec4::W).transpose();
            let shadow_vp = ortho(cx - r, cx + r, cy - r, cy + r, -cz - 2.0 * r, -cz + 2.0 * r) * rot;
            self.shadow_vp = (shadow_vp, [1.0, 1.0 / SHADOW_SIZE as f32, texel * 2.2, 0.0]);
        }
        let (shadow_vp, shadow_par) = self.shadow_vp;
        let g = Globals {
            view_proj: view_proj.to_cols_array_2d(),
            light_dir: light.extend(0.0).to_array(),
            light_color: [1.0, 1.0, 1.0, 1.0],
            ambient: [0.12, 0.12, 0.13, 1.0],
            misc: [1.0, 0.5 / px_per_m.max(1.0), opacity, 0.0],
            clip: match self.clip {
                Some(c) => [1.0, c.y, c.z, 0.0],
                None => [0.0; 4],
            },
            clip_x: match self.clip {
                Some(c) => [c.x0, c.x1, 0.0, 0.0],
                None => [0.0; 4],
            },
            shadow_vp: shadow_vp.to_cols_array_2d(),
            shadow: shadow_par,
        };
        self.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&g));
        if moved {
            let rows: Vec<[[f32; 4]; 3]> = rig.palette.iter().flatten().map(|m| [m.row(0).to_array(), m.row(1).to_array(), m.row(2).to_array()]).collect();
            self.queue.write_buffer(&self.bones, 0, bytemuck::cast_slice(&rows));
            for (i, p) in self.prims.iter_mut().enumerate() {
                if rig.cpu[i] {
                    let v = &rig.verts[i];
                    let kept = || p.keep.iter().map(|&k| &v[k as usize]);
                    let moves: Vec<[u32; 5]> = kept().map(|v| laid_out(v.pos, v.nrm)).collect();
                    let rest: Vec<[f32; 3]> = p.keep.iter().map(|&k| (&v[k as usize], self.layers[i][k as usize])).map(|(v, l)| [v.uv[0], v.uv[1], l.packed(v.ao)]).collect();
                    self.queue.write_buffer(&self.shared.moves, p.first as u64 * MOVES, bytemuck::cast_slice(&moves));
                    self.queue.write_buffer(&self.shared.rest, p.first as u64 * 12, bytemuck::cast_slice(&rest));
                    p.by_hand = true;
                } else if p.skin.is_some() {
                    if std::mem::take(&mut p.by_hand) {
                        self.queue.write_buffer(&self.shared.rest, p.first as u64 * 12, bytemuck::cast_slice(&unchanging(&model.prims[i], &self.layers[i], &p.keep)));
                    }
                    // her face is reshaped only when its expression changes
                    let shapes = if model.prims[i].morph_pos.is_empty() { Vec::new() } else { rig.shapes(model.prims[i].mesh) };
                    if shapes != p.shapes {
                        self.queue.write_buffer(&self.shared.base, p.first as u64 * MOVES, bytemuck::cast_slice(&shaped(&model.prims[i], &p.keep, &shapes)));
                        p.shapes = shapes;
                    }
                }
            }
        }
        // the petting hand is only there while she's petted
        let there = |i: usize| rig.cpu[i] || self.prims[i].skin.is_some();
        let (_, _, msaa, depth) = self.targets.as_ref().unwrap();
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        if moved {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("skin"), timestamp_writes: None });
            pass.set_pipeline(&self.skinner);
            if !rig.cpu.contains(&true) {
                pass.set_bind_group(0, &self.shared.skin, &[]);
                pass.dispatch_workgroups(self.shared.points.div_ceil(64), 1, 1);
            } else {
                for (p, _) in self.prims.iter().zip(&rig.cpu).filter(|(_, by_hand)| !**by_hand) {
                    if let Some(skin) = &p.skin {
                        pass.set_bind_group(0, skin, &[]);
                        pass.dispatch_workgroups(p.points.div_ceil(64), 1, 1);
                    }
                }
            }
        }
        if let Some(s) = self.shadow.as_ref().filter(|_| moved) {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &s.view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&s.pipelines[0]);
            pass.set_bind_group(0, &s.globals_bg, &[]);
            pass.set_vertex_buffer(0, self.shared.moves.slice(..));
            pass.set_vertex_buffer(1, self.shared.rest.slice(..));
            pass.set_index_buffer(self.shared.shadow.slice(..), wgpu::IndexFormat::Uint32);
            pass.set_bind_group(1, &self.mat_bgs[0], &[]);
            pass.draw_indexed(self.shared.plain.clone(), 0, 0..1);
            for (i, p) in self.prims.iter().enumerate() {
                let Some(shadow) = p.shadow.as_ref().filter(|_| there(i)) else { continue };
                pass.set_pipeline(&s.pipelines[(model.materials[p.material].blend != Blend::Opaque) as usize]);
                pass.set_bind_group(1, &self.mat_bgs[p.material], &[]);
                pass.draw_indexed(shadow.clone(), 0, 0..1);
            }
        }
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: msaa,
                    depth_slice: None,
                    resolve_target: Some(target),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.globals_bg, &[]);
            pass.set_vertex_buffer(0, self.shared.moves.slice(..));
            pass.set_vertex_buffer(1, self.shared.rest.slice(..));
            pass.set_index_buffer(self.shared.idx.slice(..), wgpu::IndexFormat::Uint32);
            // what's solid first, then the outlines (back faces pushed outwards), most of which are hidden
            // behind it and needn't be coloured, then what can be seen through
            let clear = |i: usize| matches!(model.materials[self.prims[i].material].blend, Blend::Transparent | Blend::TransparentZWrite);
            let solid = self.draw_order.iter().filter(|&&i| there(i) && !clear(i)).map(|&i| (i, false));
            let lines = self.draw_order.iter().filter(|&&i| there(i) && self.outline_mats[self.prims[i].material]).map(|&i| (i, true));
            let glass = self.draw_order.iter().filter(|&&i| there(i) && clear(i)).map(|&i| (i, false));
            for (i, outline) in solid.chain(lines).chain(glass) {
                let p = &self.prims[i];
                let mat = &model.materials[p.material];
                let kind = match mat.blend {
                    Blend::Opaque | Blend::Cutout => Kind::Opaque,
                    Blend::Transparent => Kind::Blend,
                    Blend::TransparentZWrite => Kind::BlendZ,
                };
                let cull = match mat.cull {
                    Cull::Off => 0,
                    Cull::Front => 1,
                    Cull::Back => 2,
                };
                let holes = self.clip.is_some() || mat.blend != Blend::Opaque;
                pass.set_pipeline(&self.pipelines[&if outline { (Kind::Outline, 1, holes) } else { (kind, cull, holes) }]);
                pass.set_bind_group(1, &self.mat_bgs[p.material], &[]);
                pass.draw_indexed(p.idx.clone(), p.first as i32, 0..1);
            }
        }
        enc
    }
}

impl Renderer {
    /// Draw only the region `crop` (x, y, w, h in target pixels, y down) into a small offscreen
    /// texture, then clear the full target and copy the region in. Saves memory and fill-rate on
    /// big screens. The target must allow COPY_DST.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn render_cropped(
        &mut self,
        target: &wgpu::Texture,
        full_w: u32,
        full_h: u32,
        crop: (u32, u32, u32, u32),
        world_left: f32,
        world_top: f32,
        rig: &Rig,
        model: &Model,
        px_per_m: f32,
        opacity: f32,
    ) {
        let (cx, cy, cw, ch) = crop;
        let (aw, ah) = (cw.div_ceil(128) * 128, ch.div_ceil(128) * 128);
        let need = match &self.crop_tex {
            Some((w, h, _, _)) => *w < aw || *h < ah,
            None => true,
        };
        if need {
            let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("crop"),
                size: wgpu::Extent3d { width: aw, height: ah, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            self.crop_tex = Some((aw, ah, tex, view));
        }
        let (tw, th) = {
            let c = self.crop_tex.as_ref().unwrap();
            (c.0, c.1)
        };
        // world rectangle covered by the crop texture (its full allocated size)
        let _ = full_h;
        let l = world_left + cx as f32 / px_per_m;
        let r = world_left + (cx + tw) as f32 / px_per_m;
        let t = world_top - cy as f32 / px_per_m;
        let b = world_top - (cy + th) as f32 / px_per_m;
        let vp = ortho(l, r, b, t, 0.1, 40.0) * Mat4::from_translation(Vec3::new(0.0, 0.0, -20.0));
        let view = self.crop_tex.as_ref().unwrap().3.clone();
        let mut enc = self.draw(&view, (tw, th), rig, model, vp, px_per_m, opacity);
        {
            let tv = target.create_view(&wgpu::TextureViewDescriptor::default());
            let _pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &tv,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        let w = cw.min(full_w.saturating_sub(cx)).min(tw);
        let h = ch.min(full_h.saturating_sub(cy)).min(th);
        if w > 0 && h > 0 {
            enc.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { texture: &self.crop_tex.as_ref().unwrap().2, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyTextureInfo { texture: target, mip_level: 0, origin: wgpu::Origin3d { x: cx, y: cy, z: 0 }, aspect: wgpu::TextureAspect::All },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
        }
        self.queue.submit(Some(enc.finish()));
    }

    /// Draw her into memory instead of onto the screen: `w` x `h` pixels whose top left corner is at
    /// (`left`, `top`) in her world, four bytes each as this renderer's format has them. `put` gets them,
    /// and how many bytes there are from one row to the next.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn read_back(&mut self, (w, h): (u32, u32), left: f32, top: f32, rig: &Rig, model: &Model, px_per_m: f32, opacity: f32, put: impl FnOnce(&[u8], usize)) -> Result<()> {
        // (in steps, or every movement would need new ones)
        let (tw, th) = (w.div_ceil(128) * 128, h.div_ceil(128) * 128);
        if self.memory.as_ref().is_none_or(|m| m.0 != (tw, th)) {
            let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("memory"),
                size: wgpu::Extent3d { width: tw, height: th, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            // (rows of 128 pixels or a multiple are as long as the card wants them: 256 bytes or a multiple)
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("memory"), size: (tw * th * 4) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
            self.memory = Some(((tw, th), tex, buf));
        }
        let (_, tex, buf) = self.memory.clone().unwrap();
        let vp = region_projection(left, top, tw as f32, th as f32, px_per_m);
        let mut enc = self.draw(&tex.create_view(&Default::default()), (tw, th), rig, model, vp, px_per_m, opacity);
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(tw * 4), rows_per_image: Some(th) } },
            wgpu::Extent3d { width: tw, height: th, depth_or_array_layers: 1 },
        );
        self.queue.submit(Some(enc.finish()));
        let (tx, rx) = std::sync::mpsc::channel();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        put(&buf.slice(..).get_mapped_range()?, tw as usize * 4);
        buf.unmap();
        Ok(())
    }
}

impl Renderer {
    /// Clear a target to fully transparent.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn clear(&self, target: &wgpu::TextureView) {
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("clear") });
        {
            let _pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        self.queue.submit(Some(enc.finish()));
    }
}

/// Projection for a target whose top-left pixel is world (`left`, `top`).
pub fn region_projection(left: f32, top: f32, w_px: f32, h_px: f32, ppm: f32) -> Mat4 {
    ortho(left, left + w_px / ppm, top - h_px / ppm, top, 0.1, 40.0) * Mat4::from_translation(Vec3::new(0.0, 0.0, -20.0))
}

/// Orthographic projection where world (0,0) is the bottom-left of the screen and 1 m = `ppm` pixels.
pub fn screen_projection(w_px: f32, h_px: f32, ppm: f32) -> Mat4 {
    let proj = ortho(0.0, w_px / ppm, 0.0, h_px / ppm, 0.1, 40.0);
    proj * Mat4::from_translation(Vec3::new(0.0, 0.0, -20.0))
}

fn ortho(l: f32, r: f32, b: f32, t: f32, near: f32, far: f32) -> Mat4 {
    let rw = 1.0 / (r - l);
    let rh = 1.0 / (t - b);
    let rd = 1.0 / (near - far);
    Mat4::from_cols(
        glam::Vec4::new(2.0 * rw, 0.0, 0.0, 0.0),
        glam::Vec4::new(0.0, 2.0 * rh, 0.0, 0.0),
        glam::Vec4::new(0.0, 0.0, rd, 0.0),
        glam::Vec4::new(-(l + r) * rw, -(t + b) * rh, rd * near, 1.0),
    )
}

/// Create a GPU device with no window (used by the preview renderer).
/// Half-size copy of a data map: plain averages.
fn halve_data(w: u32, h: u32, px: &[u8]) -> (u32, u32, Vec<u8>) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        for x in 0..nw {
            let at = |dx: u32, dy: u32, k: usize| px[((((y * 2 + dy).min(h - 1)) * w + (x * 2 + dx).min(w - 1)) * 4) as usize + k] as u32;
            for k in 0..4 {
                out.push(((at(0, 0, k) + at(1, 0, k) + at(0, 1, k) + at(1, 1, k) + 2) / 4) as u8);
            }
        }
    }
    (nw, nh, out)
}

/// Half-size copy of an sRGB image: averaged in linear light, with colours weighted by their alpha
/// so see-through pixels don't bleed into the edges.
fn halve(w: u32, h: u32, px: &[u8]) -> (u32, u32, Vec<u8>) {
    use std::sync::OnceLock;
    static LIN: OnceLock<[f32; 256]> = OnceLock::new();
    static SRGB: OnceLock<Vec<u8>> = OnceLock::new();
    let lin = LIN.get_or_init(|| std::array::from_fn(|i| { let c = i as f32 / 255.0; if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } }));
    let srgb = SRGB.get_or_init(|| (0..=4095).map(|i| { let c = i as f32 / 4095.0; let s = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }; (s * 255.0 + 0.5) as u8 }).collect());
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        let ys = [(y * 2).min(h - 1), (y * 2 + 1).min(h - 1)];
        for x in 0..nw {
            let xs = [(x * 2).min(w - 1), (x * 2 + 1).min(w - 1)];
            let (mut c, mut plain, mut a) = ([0.0f32; 3], [0.0f32; 3], 0.0f32);
            for yy in ys {
                for xx in xs {
                    let i = ((yy * w + xx) * 4) as usize;
                    let al = px[i + 3] as f32 / 255.0;
                    a += al;
                    for k in 0..3 {
                        let v = lin[px[i + k] as usize];
                        c[k] += v * al;
                        plain[k] += v;
                    }
                }
            }
            for k in 0..3 {
                let v = if a > 1e-3 { c[k] / a } else { plain[k] * 0.25 };
                out.push(srgb[(v.clamp(0.0, 1.0) * 4095.0 + 0.5) as usize]);
            }
            out.push((a * 63.75 + 0.5) as u8);
        }
    }
    (nw, nh, out)
}

/// Graphics memory is set aside in small blocks: a large one can't be given back while anything at all is
/// left in it, and every change of avatar would leave some behind.
pub fn device_wants(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    wgpu::DeviceDescriptor {
        memory_hints: wgpu::MemoryHints::Manual { suballocated_device_memory_block_size: 4 << 20..8 << 20 },
        // (overlays as large as the largest screens the card can drive)
        required_limits: wgpu::Limits { max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d, ..wgpu::Limits::default().or_worse_values_from(&adapter.limits()) },
        ..Default::default()
    }
}

pub fn headless_device() -> Result<(wgpu::Instance, wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .map_err(|e| anyhow!("no GPU adapter: {e}"))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&device_wants(&adapter)))?;
    Ok((instance, adapter, device, queue))
}
