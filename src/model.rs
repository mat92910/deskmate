#![allow(dead_code)]
//! Loads a VRM 0.x avatar (a glTF 2.0 binary with the `VRM` extension).

use anyhow::{anyhow, Context, Result};
use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use serde_json::Value;
use std::collections::HashMap;

pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub t: Vec3,
    pub r: Quat,
    pub s: Vec3,
}

pub struct Primitive {
    pub mesh: usize,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    /// baked ambient occlusion per vertex (empty = none), from the red vertex colour
    pub ao: Vec<f32>,
    /// node indices of the four influencing joints
    pub joints: Vec<[u32; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub material: usize,
    pub morph_pos: Vec<Vec<Vec3>>,
    pub morph_nrm: Vec<Vec<Vec3>>,
    /// inverse bind matrix per node index used by this primitive's skin
    pub skin: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Blend {
    Opaque,
    Cutout,
    Transparent,
    TransparentZWrite,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cull {
    Off,
    Front,
    Back,
}

/// Which lighting a material gets. `Toon` is plain MToon; the others are read from the
/// `_DeskMateSurface` property and only appear in avatars made for them.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Surface {
    #[default]
    Toon = 0,
    /// metal, leather, coated plate
    Solid = 1,
    Skin = 2,
    Hair = 3,
    Eye = 4,
    Cloth = 5,
    /// the glove that pets her head: soft, matte, white
    Glove = 6,
}

pub struct Material {
    pub name: String,
    pub color: Vec4,
    pub shade_color: Vec3,
    pub tex: Option<usize>,
    pub shade_tex: Option<usize>,
    pub cutoff: f32,
    pub blend: Blend,
    pub cull: Cull,
    pub shade_shift: f32,
    pub shade_toony: f32,
    /// outline width in metres (0 = no outline)
    pub outline_width: f32,
    pub outline_color: Vec3,
    pub outline_lighting_mix: f32,
    /// how it's lit: plain two-tone toon, or as a real material (see render.rs)
    pub surface: Surface,
    /// normal map, and occlusion / roughness / metalness in r / g / b
    pub normal_tex: Option<usize>,
    pub orm_tex: Option<usize>,
    pub rim_color: Vec3,
    pub rim_power: f32,
    pub render_queue: i32,
}

pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// data rather than colour (normal and occlusion/roughness/metal maps)
    pub linear: bool,
}

pub struct Skin {
    pub joints: Vec<usize>,
    pub inverse_bind: Vec<Mat4>,
}

pub struct BlendShapeGroup {
    pub name: String,
    pub preset: String,
    /// (mesh index, morph index, weight 0..1)
    pub binds: Vec<(usize, usize, f32)>,
}

pub struct SpringGroup {
    pub stiffness: f32,
    pub gravity_power: f32,
    pub gravity_dir: Vec3,
    pub drag: f32,
    pub hit_radius: f32,
    pub roots: Vec<usize>,
    pub collider_groups: Vec<usize>,
    /// cloth that hangs in a shape of its own: how firmly it goes back to that while what it hangs from is calm
    /// (like `stiffness`; 0: it doesn't), and which way each bone points then, as she stands upright
    pub hold: f32,
    pub hang: HashMap<usize, Vec3>,
    /// hair: how firmly it keeps its style where it leaves the scalp (1/s²), if not by `stiffness`. A heavy braid
    /// bends right from there
    pub root: Option<f32>,
}

pub struct ColliderGroup {
    pub node: usize,
    pub spheres: Vec<(Vec3, f32)>,
}

pub struct Model {
    pub nodes: Vec<Node>,
    pub roots: Vec<usize>,
    pub prims: Vec<Primitive>,
    pub skins: Vec<Skin>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
    pub humanoid: HashMap<String, usize>,
    pub blendshapes: Vec<BlendShapeGroup>,
    pub springs: Vec<SpringGroup>,
    pub colliders: Vec<ColliderGroup>,
    /// loose clothes simulated by the desk mate, if this avatar has any
    pub cloth: Option<crate::cloth::ClothDef>,
    /// true when the model faces -Z in its own space (VRM 0.x)
    pub faces_neg_z: bool,
    pub height: f32,
    /// the portrait stored in the file (index into `textures`)
    pub thumbnail: Option<usize>,
}

fn f(v: &Value, k: &str, d: f32) -> f32 {
    v.get(k).and_then(|x| x.as_f64()).map(|x| x as f32).unwrap_or(d)
}
fn vec4(v: &Value, k: &str, d: Vec4) -> Vec4 {
    match v.get(k).and_then(|x| x.as_array()) {
        Some(a) if a.len() >= 4 => Vec4::new(
            a[0].as_f64().unwrap_or(0.0) as f32,
            a[1].as_f64().unwrap_or(0.0) as f32,
            a[2].as_f64().unwrap_or(0.0) as f32,
            a[3].as_f64().unwrap_or(1.0) as f32,
        ),
        _ => d,
    }
}

/// glTF/VRM colours are stored in linear space in VRM 0.x MToon vector properties for most exporters,
/// but VRoid writes sRGB values. Treat them as sRGB and convert.
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
fn lin3(v: Vec4) -> Vec3 {
    Vec3::new(srgb_to_linear(v.x), srgb_to_linear(v.y), srgb_to_linear(v.z))
}

impl Primitive {
    /// A point and its normal with these face shapes on (see `Rig::shapes`).
    pub fn shaped(&self, v: usize, active: &[(usize, f32)]) -> (Vec3, Vec3) {
        let (mut pos, mut nrm) = (self.positions[v], self.normals[v]);
        for &(k, w) in active {
            if let Some(mp) = self.morph_pos.get(k) {
                pos += mp[v] * w;
            }
            if let Some(mn) = self.morph_nrm.get(k) {
                nrm += mn[v] * w;
            }
        }
        (pos, nrm)
    }
}

impl Model {
    /// The graphics card has its own copy of every picture now, so let go of these. The portrait
    /// stays: the tray icon is made from it.
    pub fn free_textures(&mut self) {
        for (i, t) in self.textures.iter_mut().enumerate() {
            if Some(i) != self.thumbnail {
                t.rgba = Vec::new();
            }
        }
    }
}

/// Loading an avatar takes a few hundred megabytes for a moment. The C library keeps such memory for
/// later instead of returning it, so without this every change of avatar would leave the program bigger.
pub fn give_back_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: a plain glibc call, safe from any thread; it only releases memory nobody is using
        unsafe {
            malloc_trim(0);
        }
    }
}

pub fn load(path: &str) -> Result<Model> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {path}"))?;
    // raw JSON for the VRM extension
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err(anyhow!("{path} is not a binary glTF / VRM file"));
    }
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json: Value = serde_json::from_slice(&bytes[20..20 + json_len])?;
    let vrm = json
        .get("extensions")
        .and_then(|e| e.get("VRM"))
        .ok_or_else(|| anyhow!("no VRM 0.x extension found (VRM 1.0 files are not supported yet)"))?;

    let (doc, buffers, images) = gltf::import_slice(&bytes).context("parsing glTF")?;

    // nodes
    let mut nodes: Vec<Node> = doc
        .nodes()
        .map(|n| {
            let (t, r, s) = n.transform().decomposed();
            Node {
                name: n.name().unwrap_or("").to_string(),
                parent: None,
                children: n.children().map(|c| c.index()).collect(),
                t: Vec3::from(t),
                r: Quat::from_array(r),
                s: Vec3::from(s),
            }
        })
        .collect();
    for i in 0..nodes.len() {
        for c in nodes[i].children.clone() {
            nodes[c].parent = Some(i);
        }
    }
    let roots = (0..nodes.len()).filter(|&i| nodes[i].parent.is_none()).collect();

    // textures (decoded RGBA8)
    let mut textures: Vec<Texture> = images
        .into_iter()
        .map(|img| {
            let rgba = match img.format {
                gltf::image::Format::R8G8B8A8 => img.pixels,
                gltf::image::Format::R8G8B8 => img.pixels.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
                gltf::image::Format::R8 => img.pixels.iter().flat_map(|&p| [p, p, p, 255]).collect(),
                gltf::image::Format::R8G8 => img.pixels.chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
                _ => vec![255; (img.width * img.height * 4) as usize],
            };
            Texture { width: img.width, height: img.height, rgba, linear: false }
        })
        .collect();
    // glTF texture index -> image index
    let tex_to_img: Vec<usize> = doc.textures().map(|t| t.source().index()).collect();

    // skins
    let skins: Vec<Skin> = doc
        .skins()
        .map(|s| {
            let reader = s.reader(|b| Some(&buffers[b.index()]));
            let ibm: Vec<Mat4> = reader
                .read_inverse_bind_matrices()
                .map(|it| it.map(|m| Mat4::from_cols_array_2d(&m)).collect())
                .unwrap_or_else(|| vec![Mat4::IDENTITY; s.joints().count()]);
            Skin { joints: s.joints().map(|j| j.index()).collect(), inverse_bind: ibm }
        })
        .collect();

    // which skin each mesh uses
    let mut mesh_skin: HashMap<usize, usize> = HashMap::new();
    for n in doc.nodes() {
        if let (Some(m), Some(s)) = (n.mesh(), n.skin()) {
            mesh_skin.insert(m.index(), s.index());
        }
    }

    // primitives
    let mut prims = Vec::new();
    for mesh in doc.meshes() {
        let skin = *mesh_skin.get(&mesh.index()).unwrap_or(&0);
        for p in mesh.primitives() {
            let r = p.reader(|b| Some(&buffers[b.index()]));
            let positions: Vec<Vec3> = r.read_positions().context("positions")?.map(Vec3::from).collect();
            let n = positions.len();
            let normals: Vec<Vec3> = r
                .read_normals()
                .map(|it| it.map(Vec3::from).collect())
                .unwrap_or_else(|| vec![Vec3::Y; n]);
            let uvs: Vec<Vec2> = r
                .read_tex_coords(0)
                .map(|it| it.into_f32().map(Vec2::from).collect())
                .unwrap_or_else(|| vec![Vec2::ZERO; n]);
            let ao: Vec<f32> = r.read_colors(0).map(|it| it.into_rgba_f32().map(|c| c[0]).collect()).unwrap_or_default();
            let sk = &skins[skin];
            let joints: Vec<[u32; 4]> = r
                .read_joints(0)
                .map(|it| {
                    it.into_u16()
                        .map(|j| {
                            [
                                sk.joints[j[0] as usize] as u32,
                                sk.joints[j[1] as usize] as u32,
                                sk.joints[j[2] as usize] as u32,
                                sk.joints[j[3] as usize] as u32,
                            ]
                        })
                        .collect()
                })
                .unwrap_or_else(|| vec![[0; 4]; n]);
            let weights: Vec<[f32; 4]> = r
                .read_weights(0)
                .map(|it| {
                    it.into_f32()
                        .map(|w| {
                            let s = w[0] + w[1] + w[2] + w[3];
                            if s > 0.0 { [w[0] / s, w[1] / s, w[2] / s, w[3] / s] } else { [1.0, 0.0, 0.0, 0.0] }
                        })
                        .collect()
                })
                .unwrap_or_else(|| vec![[1.0, 0.0, 0.0, 0.0]; n]);
            let indices: Vec<u32> = r
                .read_indices()
                .map(|it| it.into_u32().collect())
                .unwrap_or_else(|| (0..n as u32).collect());
            let mut morph_pos = Vec::new();
            let mut morph_nrm = Vec::new();
            for (pos, nrm, _tan) in r.read_morph_targets() {
                morph_pos.push(pos.map(|it| it.map(Vec3::from).collect()).unwrap_or_else(|| vec![Vec3::ZERO; n]));
                morph_nrm.push(nrm.map(|it| it.map(Vec3::from).collect()).unwrap_or_else(|| vec![Vec3::ZERO; n]));
            }
            prims.push(Primitive {
                mesh: mesh.index(),
                positions,
                normals,
                uvs,
                ao,
                joints,
                weights,
                indices,
                material: p.material().index().unwrap_or(0),
                morph_pos,
                morph_nrm,
                skin,
            });
        }
    }

    // materials: MToon properties from the VRM extension, falling back to glTF PBR
    let props = vrm.get("materialProperties").and_then(|m| m.as_array()).cloned().unwrap_or_default();
    let mut materials = Vec::new();
    for m in doc.materials() {
        let name = m.name().unwrap_or("").to_string();
        let pbr = m.pbr_metallic_roughness();
        let base_tex = pbr.base_color_texture().map(|t| tex_to_img[t.texture().index()]);
        let base_col = Vec4::from(pbr.base_color_factor());
        let prop = props.iter().find(|p| p.get("name").and_then(|n| n.as_str()) == Some(name.as_str()));
        let mut mat = Material {
            name: name.clone(),
            color: base_col,
            shade_color: base_col.truncate() * 0.8,
            tex: base_tex,
            shade_tex: base_tex,
            cutoff: m.alpha_cutoff().unwrap_or(0.5),
            blend: match m.alpha_mode() {
                gltf::material::AlphaMode::Opaque => Blend::Opaque,
                gltf::material::AlphaMode::Mask => Blend::Cutout,
                gltf::material::AlphaMode::Blend => Blend::Transparent,
            },
            cull: if m.double_sided() { Cull::Off } else { Cull::Back },
            shade_shift: 0.0,
            shade_toony: 0.9,
            outline_width: 0.0,
            outline_color: Vec3::ZERO,
            outline_lighting_mix: 1.0,
            surface: Surface::Toon,
            normal_tex: None,
            orm_tex: None,
            rim_color: Vec3::ZERO,
            rim_power: 1.0,
            render_queue: 2000,
        };
        if let Some(p) = prop {
            if p.get("shader").and_then(|s| s.as_str()) == Some("VRM/MToon") {
                let fp = p.get("floatProperties").cloned().unwrap_or(Value::Null);
                let vp = p.get("vectorProperties").cloned().unwrap_or(Value::Null);
                let tp = p.get("textureProperties").cloned().unwrap_or(Value::Null);
                let c = vec4(&vp, "_Color", Vec4::ONE);
                mat.color = lin3(c).extend(c.w);
                mat.shade_color = lin3(vec4(&vp, "_ShadeColor", Vec4::splat(0.8)));
                if let Some(t) = tp.get("_MainTex").and_then(|x| x.as_u64()) {
                    mat.tex = tex_to_img.get(t as usize).copied();
                }
                mat.shade_tex = tp
                    .get("_ShadeTexture")
                    .and_then(|x| x.as_u64())
                    .and_then(|t| tex_to_img.get(t as usize).copied())
                    .or(mat.tex);
                mat.cutoff = f(&fp, "_Cutoff", 0.5);
                mat.blend = match f(&fp, "_BlendMode", 0.0) as i32 {
                    0 => Blend::Opaque,
                    1 => Blend::Cutout,
                    2 => Blend::Transparent,
                    _ => Blend::TransparentZWrite,
                };
                mat.cull = match f(&fp, "_CullMode", 2.0) as i32 {
                    0 => Cull::Off,
                    1 => Cull::Front,
                    _ => Cull::Back,
                };
                mat.shade_shift = f(&fp, "_ShadeShift", 0.0);
                mat.shade_toony = f(&fp, "_ShadeToony", 0.9);
                let mode = f(&fp, "_OutlineWidthMode", 0.0) as i32;
                // MToon world-coordinate outline width is in centimetres
                mat.outline_width = if mode == 1 { f(&fp, "_OutlineWidth", 0.0) * 0.01 } else if mode == 2 { 0.0012 } else { 0.0 };
                mat.outline_color = lin3(vec4(&vp, "_OutlineColor", Vec4::new(0.0, 0.0, 0.0, 1.0)));
                mat.outline_lighting_mix = f(&fp, "_OutlineLightingMix", 1.0);
                mat.rim_color = lin3(vec4(&vp, "_RimColor", Vec4::ZERO));
                mat.rim_power = f(&fp, "_RimFresnelPower", 1.0);
                mat.surface = match f(&fp, "_DeskMateSurface", 0.0) as i32 {
                    1 => Surface::Solid,
                    2 => Surface::Skin,
                    3 => Surface::Hair,
                    4 => Surface::Eye,
                    5 => Surface::Cloth,
                    _ => Surface::Toon,
                };
                let data = |k: &str| tp.get(k).and_then(|x| x.as_u64()).and_then(|t| tex_to_img.get(t as usize).copied());
                mat.normal_tex = data("_DeskMateNormal");
                mat.orm_tex = data("_DeskMateOrm");
                mat.render_queue = p.get("renderQueue").and_then(|q| q.as_i64()).unwrap_or(2000) as i32;
            }
        }
        materials.push(mat);
    }
    for i in materials.iter().flat_map(|m| [m.normal_tex, m.orm_tex]).flatten() {
        textures[i].linear = true;
    }
    if materials.is_empty() {
        materials.push(Material {
            name: "default".into(),
            color: Vec4::ONE,
            shade_color: Vec3::splat(0.7),
            tex: None,
            shade_tex: None,
            cutoff: 0.5,
            blend: Blend::Opaque,
            cull: Cull::Back,
            shade_shift: 0.0,
            shade_toony: 0.9,
            outline_width: 0.0,
            outline_color: Vec3::ZERO,
            outline_lighting_mix: 1.0,
            surface: Surface::Toon,
            normal_tex: None,
            orm_tex: None,
            rim_color: Vec3::ZERO,
            rim_power: 1.0,
            render_queue: 2000,
        });
    }

    // humanoid
    let mut humanoid = HashMap::new();
    if let Some(bones) = vrm.pointer("/humanoid/humanBones").and_then(|b| b.as_array()) {
        for b in bones {
            if let (Some(name), Some(node)) = (b.get("bone").and_then(|x| x.as_str()), b.get("node").and_then(|x| x.as_u64())) {
                humanoid.insert(name.to_string(), node as usize);
            }
        }
    }
    for req in ["hips", "spine", "chest", "neck", "head", "leftUpperArm", "rightUpperArm", "leftUpperLeg", "rightUpperLeg"] {
        if !humanoid.contains_key(req) {
            return Err(anyhow!("VRM humanoid bone '{req}' is missing"));
        }
    }

    // blend shapes
    let mut blendshapes = Vec::new();
    if let Some(groups) = vrm.pointer("/blendShapeMaster/blendShapeGroups").and_then(|b| b.as_array()) {
        for g in groups {
            let binds = g
                .get("binds")
                .and_then(|b| b.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|b| {
                            Some((
                                b.get("mesh")?.as_u64()? as usize,
                                b.get("index")?.as_u64()? as usize,
                                b.get("weight").and_then(|w| w.as_f64()).unwrap_or(100.0) as f32 / 100.0,
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            blendshapes.push(BlendShapeGroup {
                name: g.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                preset: g.get("presetName").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                binds,
            });
        }
    }

    // spring bones
    let mut colliders = Vec::new();
    if let Some(cgs) = vrm.pointer("/secondaryAnimation/colliderGroups").and_then(|b| b.as_array()) {
        for cg in cgs {
            let node = cg.get("node").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
            let spheres = cg
                .get("colliders")
                .and_then(|c| c.as_array())
                .map(|a| {
                    a.iter()
                        .map(|c| {
                            let o = c.get("offset").cloned().unwrap_or(Value::Null);
                            // VRM 0.x stores offsets in Unity's left-handed space
                            (Vec3::new(f(&o, "x", 0.0), f(&o, "y", 0.0), -f(&o, "z", 0.0)), f(c, "radius", 0.05))
                        })
                        .collect()
                })
                .unwrap_or_default();
            colliders.push(ColliderGroup { node, spheres });
        }
    }
    let mut springs = Vec::new();
    if let Some(bgs) = vrm.pointer("/secondaryAnimation/boneGroups").and_then(|b| b.as_array()) {
        for g in bgs {
            let gd = g.get("gravityDir").cloned().unwrap_or(Value::Null);
            springs.push(SpringGroup {
                stiffness: f(g, "stiffiness", 1.0),
                gravity_power: f(g, "gravityPower", 0.0),
                gravity_dir: Vec3::new(f(&gd, "x", 0.0), f(&gd, "y", -1.0), -f(&gd, "z", 0.0)),
                drag: f(g, "dragForce", 0.4),
                hit_radius: f(g, "hitRadius", 0.02),
                hold: f(g, "deskMateHold", 0.0),
                root: g.get("deskMateRoot").and_then(|x| x.as_f64()).map(|x| x as f32),
                hang: g
                    .get("deskMateHang")
                    .and_then(|x| x.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|x| {
                        let v = |i: usize| x.get(i).and_then(|y| y.as_f64()).map(|y| y as f32);
                        Some((x.get(0)?.as_u64()? as usize, Vec3::new(v(1)?, v(2)?, v(3)?).normalize_or(Vec3::NEG_Y)))
                    })
                    .collect(),
                roots: g
                    .get("bones")
                    .and_then(|b| b.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_u64()).map(|x| x as usize).collect())
                    .unwrap_or_default(),
                collider_groups: g
                    .get("colliderGroups")
                    .and_then(|b| b.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_u64()).map(|x| x as usize).collect())
                    .unwrap_or_default(),
            });
        }
    }

    // facing: in a model facing the viewer (+Z), the left arm sits at +X
    let n_nodes = nodes.len();
    let mut model = Model {
        nodes,
        roots,
        prims,
        skins,
        materials,
        textures,
        humanoid,
        blendshapes,
        cloth: crate::cloth::ClothDef::read(&vrm, n_nodes),
        springs,
        colliders,
        faces_neg_z: false,
        height: 1.6,
        thumbnail: vrm.pointer("/meta/texture").and_then(|t| t.as_u64()).and_then(|t| tex_to_img.get(t as usize).copied()),
    };
    let rest = model.rest_world();
    let l = rest[model.humanoid["leftUpperArm"]].w_axis.x;
    let r = rest[model.humanoid["rightUpperArm"]].w_axis.x;
    model.faces_neg_z = l < r;
    let mut top = 0.0f32;
    for p in &model.prims {
        // (a hat doesn't make her any bigger)
        let hat = |v: usize| (0..4).any(|k| p.weights[v][k] > 0.5 && crate::hat::is_hat(&model.nodes[p.joints[v][k] as usize].name));
        for (v, at) in p.positions.iter().enumerate() {
            if at.y > top && !hat(v) {
                top = at.y;
            }
        }
    }
    model.height = top;
    Ok(model)
}

impl Model {
    pub fn local(&self, i: usize) -> Mat4 {
        let n = &self.nodes[i];
        Mat4::from_scale_rotation_translation(n.s, n.r, n.t)
    }
    pub fn node(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }
    /// World matrices of the rest pose.
    pub fn rest_world(&self) -> Vec<Mat4> {
        let mut out = vec![Mat4::IDENTITY; self.nodes.len()];
        let mut stack: Vec<(usize, Mat4)> = self.roots.iter().map(|&r| (r, Mat4::IDENTITY)).collect();
        while let Some((i, pm)) = stack.pop() {
            let w = pm * self.local(i);
            out[i] = w;
            for &c in &self.nodes[i].children {
                stack.push((c, w));
            }
        }
        out
    }
    /// Topological order (parents before children).
    pub fn order(&self) -> Vec<usize> {
        let mut out = Vec::with_capacity(self.nodes.len());
        let mut stack: Vec<usize> = self.roots.iter().rev().copied().collect();
        while let Some(i) = stack.pop() {
            out.push(i);
            for &c in self.nodes[i].children.iter().rev() {
                stack.push(c);
            }
        }
        out
    }
    pub fn blendshape(&self, preset_or_name: &str) -> Option<usize> {
        let k = preset_or_name.to_lowercase();
        self.blendshapes
            .iter()
            .position(|g| g.preset.to_lowercase() == k && g.preset != "unknown")
            .or_else(|| self.blendshapes.iter().position(|g| g.name.to_lowercase() == k))
    }
}
