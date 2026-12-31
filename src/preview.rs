//! Offscreen renderer: draws a contact sheet of poses to a PNG (no Wayland needed).

use crate::anim::{self, Part, Pose};
use crate::model::Model;
use crate::render::{headless_device, screen_projection, Renderer};
use crate::rig::Rig;
use anyhow::Result;
use glam::{Mat4, Vec3};

use crate::anim::{place_hanging, place_standing};

/// when in the petting the preview cells are drawn
const PET_T: f32 = 1.3;

pub fn run(model_path: &str, out: &str) -> Result<()> {
    let mut m = crate::model::load(model_path)?;
    crate::pethand::add_to_model(&mut m);
    let mut hand = crate::pethand::PetHand::new(&m);
    eprintln!(
        "loaded: {} primitives, {} materials, {} nodes, {} spring groups, faces -Z: {}, height {:.2} m",
        m.prims.len(),
        m.materials.len(),
        m.nodes.len(),
        m.springs.len(),
        m.faces_neg_z,
        m.height
    );
    let (_i, _a, device, queue) = headless_device()?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let ppm: f32 = std::env::var("PREVIEW_PPM").ok().and_then(|v| v.parse().ok()).unwrap_or(if std::env::var_os("FILM").is_some() { 300.0 } else { 250.0 });
    let mut r = Renderer::new(device, queue, format, &m, ppm)?;
    let mut rig = Rig::new(&m);
    let met = anim::metrics(&m, &rig);

    if let Ok(what) = std::env::var("FILM") {
        return film(&what, m, hand, r, rig, met, out);
    }
    let (cw, ch) = ((300.0 * ppm / 250.0) as u32, (520.0 * ppm / 250.0) as u32);
    let cx = cw as f32 / 2.0 / ppm;
    type PoseFn = Box<dyn Fn(&Model, &mut Rig) -> (Pose, Mat4)>;
    let floor = std::env::var("PREVIEW_FLOOR").ok().and_then(|v| v.parse().ok()).unwrap_or(0.22);
    let edge = 0.95;
    let yaw_override: Option<f32> = std::env::var("PREVIEW_YAW").ok().and_then(|v| v.parse().ok());
    let mk = |p: Pose, yaw: f32, y: f32| -> PoseFn {
        let yaw = yaw_override.unwrap_or(yaw);
        let mut p = p;
        anim::limit(&mut p, &met);
        Box::new(move |m: &Model, _r: &mut Rig| {
            let pos = Vec3::new(cx, y, 0.0) + p.offset;
            (p.clone(), place_standing(m, pos, yaw, glam::Quat::IDENTITY, p.body, met.hips_h))
        })
    };
    let lk = (0.0, 0.0);
    let only = std::env::var("PREVIEW_ONLY").ok();
    let mut cells: Vec<(&str, PoseFn)> = vec![
        ("idle", mk(anim::idle(0.6, lk), 0.0, floor)),
        ("walk-a", mk(crate::gait::steady(0.00, 0.0, lk, &met, false), 84.0, floor)),
        ("walk-b", mk(crate::gait::steady(0.20, 0.0, lk, &met, false), 84.0, floor)),
        ("walk-c", mk(crate::gait::steady(0.40, 0.0, lk, &met, false), 84.0, floor)),
        ("walk-d", mk(crate::gait::steady(0.60, 0.0, lk, &met, false), 84.0, floor)),
        ("walk-e", mk(crate::gait::steady(0.80, 0.0, lk, &met, false), 84.0, floor)),
        ("wk0", mk(crate::gait::steady(0.00, 0.0, lk, &met, false), 84.0, floor)),
        ("wk1", mk(crate::gait::steady(0.10, 0.0, lk, &met, false), 84.0, floor)),
        ("wk2", mk(crate::gait::steady(0.20, 0.0, lk, &met, false), 84.0, floor)),
        ("wk3", mk(crate::gait::steady(0.30, 0.0, lk, &met, false), 84.0, floor)),
        ("wk4", mk(crate::gait::steady(0.40, 0.0, lk, &met, false), 84.0, floor)),
        ("wk5", mk(crate::gait::steady(0.50, 0.0, lk, &met, false), 84.0, floor)),
        ("wk6", mk(crate::gait::steady(0.60, 0.0, lk, &met, false), 84.0, floor)),
        ("stretch", mk(anim::stretch(0.6, 1.5, 3.4, lk, &met), 0.0, floor)),
        ("triceps", mk(anim::triceps(0.6, 2.5, 5.0, lk, &met, 1.0), 0.0, floor)),
        ("tri-a", mk(anim::triceps(0.6, 0.3, 5.0, lk, &met, 1.0), 0.0, floor)),
        ("tri-b", mk(anim::triceps(0.6, 0.55, 5.0, lk, &met, 1.0), 0.0, floor)),
        ("tri-c", mk(anim::triceps(0.6, 0.8, 5.0, lk, &met, 1.0), 0.0, floor)),
        ("tri-d", mk(anim::triceps(0.6, 4.4, 5.0, lk, &met, 1.0), 0.0, floor)),
        ("tri-e", mk(anim::triceps(0.6, 4.7, 5.0, lk, &met, 1.0), 0.0, floor)),
        ("triceps-l", mk(anim::triceps(0.6, 2.5, 5.0, lk, &met, -1.0), 0.0, floor)),
        ("crossbody", mk(anim::cross_body(0.6, 2.5, 5.0, lk, &met, 1.0), 0.0, floor)),
        ("crossbody-l", mk(anim::cross_body(0.6, 2.5, 5.0, lk, &met, -1.0), 0.0, floor)),
        ("wave", mk(anim::wave(0.6, 1.0, 3.0, lk, &met, 1.0), 0.0, floor)),
        ("point-ul", mk(anim::point(0.6, 1.5, 3.0, (-30.0, -20.0), &met, Vec3::new(-1.0, 0.6, 0.35)), 0.0, floor)),
        ("point-r", mk(anim::point(0.6, 1.5, 3.0, (30.0, 0.0), &met, Vec3::new(1.0, -0.1, 0.35)), 0.0, floor)),
        ("sit", mk(anim::sit(0.3, &met, lk, 3.0), 15.0, edge)),
        ("sit-swing", mk(anim::sit_swing(0.3, 3.0, 8.0, &met, lk), 15.0, edge)),
        ("cx-1", mk(anim::sit_cross(0.3, 0.3, 12.0, &met, lk), 15.0, edge)),
        ("cx-2", mk(anim::sit_cross(0.3, 0.6, 12.0, &met, lk), 15.0, edge)),
        ("cx-3", mk(anim::sit_cross(0.3, 0.9, 12.0, &met, lk), 15.0, edge)),
        ("cx-4", mk(anim::sit_cross(0.3, 1.2, 12.0, &met, lk), 15.0, edge)),
        ("sit-cross", mk(anim::sit_cross(0.3, 5.0, 12.0, &met, lk), 15.0, edge)),
        ("lie-side", mk(anim::lie_side(0.3, 5.0, 12.0, &met, lk, 1.0), 0.0, edge)),
        ("lie-side-r", mk(anim::lie_side(0.3, 5.0, 12.0, &met, lk, -1.0), 0.0, edge)),
        ("lie-belly", mk(anim::lie_belly(0.3, 5.0, 12.0, &met, lk, 1.0), 0.0, edge)),
        ("lie-mid", mk(anim::lie_belly(0.3, 0.6, 12.0, &met, lk, 1.0), 0.0, edge)),
        ("cl-hang", {
            let sh = met.rest[anim::L_UARM].y - met.hips_h;
            let reach = (met.rest[anim::L_HAND] - met.rest[anim::L_UARM]).length();
            let h = -(sh + reach * 0.95);
            mk(anim::climb(0.3, 9.0, &met, met.hips_h - h, 0.0, 0.0, 0.0, lk), 0.0, edge + h - met.hips_h)
        }),
        ("cl-pull", mk(anim::climb(0.3, 9.0, &met, met.hips_h + 0.42, 1.0, 0.0, 0.4, lk), 0.0, edge - 0.42 - met.hips_h)),
        ("cl-mantle", mk(anim::climb(0.3, 9.0, &met, met.hips_h - (-0.17), 1.0, 0.5, 0.7, lk), 0.0, edge - 0.17 - met.hips_h)),
        ("cl-up", mk(anim::climb(0.3, 9.0, &met, met.hips_h - 0.075, 1.0, 1.0, 1.0, lk), 0.0, edge + 0.075 - met.hips_h)),
        ("fall", mk(anim::fall(0.2), 0.0, floor)),
        ("pet-stand", mk(anim::pet(0.3, PET_T, anim::PET_DUR, (0.0, 0.0), &met), 0.0, floor)),
        ("pet-arrive", mk(anim::pet(0.3, 0.12, anim::PET_DUR, (0.0, 0.0), &met), 0.0, floor)),
        ("pet-sit", mk(anim::petted(&anim::sit(0.3, &met, (0.0, 14.0), 3.0), anim::Petted::Rest, 0.3, PET_T, anim::PET_DUR, &met, 1.0), 15.0, edge)),
        ("pet-sit-b", mk(anim::petted(&anim::sit(0.5, &met, (0.0, 14.0), 3.0), anim::Petted::Rest, 0.5, PET_T + 0.4, anim::PET_DUR, &met, 1.0), 15.0, edge)),
        ("pet-swing", mk(anim::petted(&anim::sit_swing(0.3, 3.0, 8.0, &met, (0.0, 14.0)), anim::Petted::Swing, 0.3, PET_T, anim::PET_DUR, &met, 1.0), 15.0, edge)),
        ("pet-cross", mk(anim::petted(&anim::sit_cross(0.3, 5.0, 12.0, &met, (0.0, 14.0)), anim::Petted::Cross, 0.3, PET_T, anim::PET_DUR, &met, 1.0), 15.0, edge)),
        ("pet-lie-side", mk(anim::petted(&anim::lie_side(0.3, 5.0, 12.0, &met, (0.0, 14.0), 1.0), anim::Petted::LieSide, 0.3, PET_T, anim::PET_DUR, &met, 1.0), 0.0, edge)),
        ("pet-lie-side-r", mk(anim::petted(&anim::lie_side(0.3, 5.0, 12.0, &met, (0.0, 14.0), -1.0), anim::Petted::LieSide, 0.3, PET_T, anim::PET_DUR, &met, -1.0), 0.0, edge)),
        ("pet-lie-belly", mk(anim::petted(&anim::lie_belly(0.3, 5.0, 12.0, &met, (0.0, 14.0), 1.0), anim::Petted::LieBelly, 0.3, PET_T, anim::PET_DUR, &met, 1.0), 0.0, edge)),
        ("land", mk(anim::land(0.0, 0.14, lk, &met), 0.0, floor)),
    ];
    let cursor = Vec3::new(cx, 1.95, 0.0);
    for (name, part) in [("hang-head", Part::Head), ("hang-l-arm", Part::LeftArm), ("hang-l-leg", Part::LeftLeg), ("hang-body", Part::Body)] {
        cells.push((
            name,
            Box::new(move |m: &Model, rig: &mut Rig| {
                let p = anim::hang(part, 0.3, &anim::Limp { legs: (2.0, 0.0), arms: (3.0, 0.0), knees: (0.0, 0.0) }, 1.0);
                rig.reset_pose(m);
                anim::apply(m, rig, &p);
                let (root, _) = place_hanging(m, rig, part, cursor, 0.2, 1.0, 1.0, glam::Quat::IDENTITY);
                (p, root)
            }),
        ));
    }
    if let Some(o) = &only {
        cells.retain(|(n, _)| o.split(',').any(|x| x == *n));
    }
    let _ = Mat4::IDENTITY;
    let by_hand = std::env::var_os("PREVIEW_CPU").is_some() || std::env::var_os("PREVIEW_HAND_ONLY").is_some();
    let cols = 7usize.min(cells.len());
    let rows = cells.len().div_ceil(cols);
    let mut sheet = image::RgbaImage::from_pixel(cw * cols as u32, ch * rows as u32, if std::env::var_os("PREVIEW_DARK").is_some() { image::Rgba([24, 26, 32, 255]) } else { image::Rgba([236, 232, 226, 255]) });
    let tex = r.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("target"),
        size: wgpu::Extent3d { width: cw, height: ch, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&Default::default());
    let bpr = (cw * 4).div_ceil(256) * 256;
    let buf = r.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (bpr * ch) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let expr_ids: Vec<Option<usize>> = anim::EXPRS.iter().map(|e| m.blendshape(e)).collect();
    for (ci, (name, f)) in cells.iter().enumerate() {
        rig.reset_pose(&m);
        let (pose, root) = f(&m, &mut rig);
        rig.reset_pose(&m);
        anim::apply(&m, &mut rig, &pose);
        rig.root = root;
        rig.update_world(&m);
        rig.set_ears(if name.starts_with("pet-") && *name != "pet-arrive" { (1.0, 0.0, 0.0) } else { (0.0, 0.0, 0.0) });
        let on_edge = ["sit", "cx-", "lie", "pet-sit", "pet-swing", "pet-cross", "pet-lie"].iter().any(|p| name.starts_with(p));
        rig.ground = if on_edge { Some(edge) } else { (!name.starts_with("cl-") && !name.starts_with("hang") && *name != "fall").then_some(floor) };
        if on_edge && m.cloth.is_some() {
            // loose clothes fall differently depending on how she got there: sit her down from standing
            let yaw = yaw_override.unwrap_or(if name.contains("lie") { 0.0 } else { 15.0 });
            for k in 0..=70 {
                let p = anim::idle(0.6, lk).blend(&pose, (k as f32 / 60.0).min(1.0));
                rig.reset_pose(&m);
                anim::apply(&m, &mut rig, &p);
                rig.root = place_standing(&m, Vec3::new(cx, edge, 0.0) + p.offset, yaw, glam::Quat::IDENTITY, p.body, met.hips_h);
                rig.update_world(&m);
                if k == 0 {
                    rig.reset_springs();
                }
                rig.simulate_springs(&m, 1.0 / 60.0);
            }
            rig.reset_pose(&m);
            anim::apply(&m, &mut rig, &pose);
            rig.root = root;
            rig.update_world(&m);
        } else {
            rig.reset_springs();
        }
        for _ in 0..if m.cloth.is_some() { 200 } else { 40 } {
            rig.simulate_springs(&m, 1.0 / 60.0);
        }
        let ex: Vec<(usize, f32)> = expr_ids.iter().zip(&pose.expr).filter_map(|(id, w)| id.map(|i| (i, *w))).collect();
        rig.set_expressions(&m, &ex);
        if by_hand { rig.skin(&m) } else { rig.prepare(&m, name.starts_with("pet-")) }
        let pet = if name.starts_with("pet-") {
            let t = if *name == "pet-arrive" { 0.12 } else if *name == "pet-sit-b" { PET_T + 0.4 } else { PET_T };
            Some((t, anim::PET_DUR))
        } else {
            None
        };
        hand.update(&m, &mut rig, pet, 1.0);
        if std::env::var_os("PREVIEW_HAND_ONLY").is_some() {
            for (p, vs) in m.prims.iter().zip(rig.verts.iter_mut()) {
                if !crate::pethand::is_hand(p) {
                    vs.iter_mut().for_each(|v| v.pos = [0.0, -9.0, 0.0]);
                }
            }
        }
        // PREVIEW_ORBIT: walk the camera round her by that many degrees
        let orbit: f32 = std::env::var("PREVIEW_ORBIT").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
        let round = Mat4::from_translation(Vec3::new(cx, 0.0, 0.0)) * Mat4::from_rotation_y(orbit.to_radians()) * Mat4::from_translation(Vec3::new(-cx, 0.0, 0.0));
        let vp = screen_projection(cw as f32, ch as f32, ppm) * round;
        r.render(&view, cw, ch, &rig, &m, vp, ppm, 1.0);
        let mut enc = r.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(ch) },
            },
            wgpu::Extent3d { width: cw, height: ch, depth_or_array_layers: 1 },
        );
        r.queue.submit(Some(enc.finish()));
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        r.device.poll(wgpu::PollType::wait_indefinitely())?;
        {
            let data = slice.get_mapped_range()?;
            let (ox, oy) = ((ci % cols) as u32 * cw, (ci / cols) as u32 * ch);
            for y in 0..ch {
                for x in 0..cw {
                    let o = (y * bpr + x * 4) as usize;
                    let a = data[o + 3] as f32 / 255.0;
                    let bg = sheet.get_pixel(ox + x, oy + y).0;
                    let px = [
                        (data[o] as f32 + bg[0] as f32 * (1.0 - a)) as u8,
                        (data[o + 1] as f32 + bg[1] as f32 * (1.0 - a)) as u8,
                        (data[o + 2] as f32 + bg[2] as f32 * (1.0 - a)) as u8,
                        255,
                    ];
                    sheet.put_pixel(ox + x, oy + y, image::Rgba(px));
                }
            }
        }
        buf.unmap();
        eprintln!("rendered {name}");
    }
    sheet.save(out)?;
    eprintln!("wrote {out}");
    Ok(())
}

/// Film her: the real behaviour, stepped at 60 frames a second, drawn every `FILM_EVERY` steps into
/// `out`/0000.png… `what` is `[state@]action[+pet]`: see `Brain::stage`. (Or `held:head`, `held:arm`, `held:leg`,
/// `held:body`: swung to and fro by that, FILM_FAR metres, FILM_QUICK radians a second.) The camera goes with her
/// (over a floor marked every 10 cm) unless FILM_FIXED is set. Also writes `out`/joints.csv: time,
/// then where each joint is.
fn film(what: &str, mut m: Model, mut hand: crate::pethand::PetHand, mut r: Renderer, mut rig: Rig, met: anim::Metrics, out: &str) -> Result<()> {
    use crate::brain::{Brain, Placement, Region, Surface, SurfaceId};
    use glam::{Quat, Vec2};
    use std::io::Write;
    let num = |n: &str, d: f32| std::env::var(n).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let ppm = num("PREVIEW_PPM", 300.0);
    let (x0, x1, y0, y1) = (num("FILM_X0", -0.75), num("FILM_X1", 0.75), num("FILM_Y0", -0.12), num("FILM_Y1", 1.95));
    let (cw, ch) = ((((x1 - x0) * ppm) as u32) & !1, (((y1 - y0) * ppm) as u32) & !1);
    let (t0, t1, every) = (num("FILM_T0", 0.0), num("FILM_T1", 3.0), num("FILM_EVERY", 2.0) as usize);
    let orbit = num("PREVIEW_ORBIT", 0.0);
    let fixed = std::env::var_os("FILM_FIXED").is_some();
    std::fs::create_dir_all(out)?;
    let mut csv = std::fs::File::create(format!("{out}/joints.csv"))?;
    writeln!(csv, "t,{}", anim::BONES.iter().chain(["leftToes", "rightToes"].iter()).map(|b| format!("{b}_x,{b}_y,{b}_z")).collect::<Vec<_>>().join(","))?;
    let regions = vec![Region { x0: 0.0, x1: 40.0, y0: 0.0, y1: 4.5 }];
    let surfaces = vec![Surface { id: SurfaceId::Floor(0), y: 1.0, x0: 0.0, x1: 40.0, win_x: 0.0 }];
    fastrand::seed(5);
    let mut b = Brain::new(regions, Vec2::new(20.0, 1.2));
    let dt = 1.0 / 60.0;
    let (first, then) = what.split_once('@').map(|(a, b)| (a, Some(b))).unwrap_or((what, None));
    let act = then.unwrap_or(first);
    let (act, pet) = act.strip_suffix("+pet").map(|a| (a, true)).unwrap_or((act, false));
    let warm = 150usize;
    let steps = warm + ((t1 / dt) as usize);
    if let Some(t) = &mut rig.tail {
        t.only = match std::env::var("FILM_TAIL").as_deref() {
            Ok("stay") => Some(crate::tail::Habit::Stay),
            Ok("sway") => Some(crate::tail::Habit::Sway),
            Ok("tap") => Some(crate::tail::Habit::Tap),
            _ => None,
        };
    }
    let mut ears = crate::ears::Ears::new();
    let expr_ids: Vec<Option<usize>> = anim::EXPRS.iter().map(|e| m.blendshape(e)).collect();
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let tex = r.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("film"),
        size: wgpu::Extent3d { width: cw, height: ch, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&Default::default());
    let bpr = (cw * 4).div_ceil(256) * 256;
    let buf = r.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (bpr * ch) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    // an avatar's prims are only drawn when they're needed: `m` must stay as it is
    let m = &mut m;
    let mut n = 0;
    let mut hips0 = Vec3::ZERO;
    let by_hand = std::env::var_os("PREVIEW_CPU").is_some();
    for f in 0..steps {
        if f == 90 {
            b.stage(if then.is_some() { first } else if pet { act } else { "idle" }, 20.0, &surfaces);
        }
        if f == warm {
            if pet {
                b.pet();
            } else {
                b.stage(act, b.pos.x, &surfaces);
            }
        }
        // `held:head`, `held:arm`, `held:leg`, `held:body`: picked up, swung to and fro and held still again
        if let (Some(by), true) = (act.strip_prefix("held:"), f >= warm) {
            let at = Vec2::new(20.0, 3.4);
            if f == warm {
                let part = match by { "head" => anim::Part::Head, "arm" => anim::Part::RightArm, "leg" => anim::Part::LeftLeg, _ => anim::Part::Body };
                b.grab(part, at, 20.0, 0.0);
            }
            let (t, far, quick) = ((f - warm) as f32 * dt, num("FILM_FAR", 1.0), num("FILM_QUICK", 4.0));
            b.cursor_moved(at + Vec2::new(far * (t.min(3.6) * quick).sin(), 0.0), Some(f as f64 * dt as f64));
        }
        let (pose, placement) = b.update(dt, &surfaces, &met);
        let prev = rig.pos(m.humanoid["hips"]);
        rig.reset_pose(m);
        anim::apply(m, &mut rig, &pose);
        rig.root = match placement {
            Placement::Standing { pos, yaw, tilt, body } => place_standing(m, pos, yaw, tilt, body, met.hips_h),
            Placement::Hanging { part, cursor, swing, flip, side, start } => place_hanging(m, &mut rig, part, cursor, swing, flip, side, start).0,
        };
        rig.update_world(m);
        let hips = rig.pos(m.humanoid["hips"]);
        if b.teleported || (hips - prev).length() > 1.5 {
            rig.reset_springs();
            b.teleported = false;
        }
        rig.carry_springs(hips - prev, 0.6, dt);
        let touch = b.pet_hand().map_or(0.0, |(t, len)| anim::pet_hand(t, len).1);
        rig.set_ears(ears.update(dt, touch));
        rig.ground = b.ground();
        rig.simulate_springs(m, dt);
        let t = (f as f32 - warm as f32) * dt;
        if f >= warm {
            let mut row = format!("{t:.4}");
            for bone in anim::BONES.iter().chain(["leftToes", "rightToes"].iter()) {
                let p = m.humanoid.get(*bone).map(|&n| rig.pos(n)).unwrap_or(Vec3::ZERO);
                row += &format!(",{:.4},{:.4},{:.4}", p.x, p.y, p.z);
            }
            writeln!(csv, "{row}")?;
        }
        let shoot = f >= warm && t >= t0 - 1e-4 && (f - warm) % every == 0;
        if shoot || b.pet_hand().is_some() {
            let mut ex: Vec<(usize, f32)> = expr_ids.iter().zip(&pose.expr).filter_map(|(id, w)| id.map(|i| (i, *w))).collect();
            // (to look at one shape of the face by itself)
            if let Ok(f) = std::env::var("FILM_FACE") {
                ex = m.blendshape(&f).map(|i| (i, 1.0)).into_iter().collect();
            }
            rig.set_expressions(m, &ex);
            if by_hand { rig.skin(m) } else { rig.prepare(m, b.pet_hand().is_some()) }
            hand.update(m, &mut rig, b.pet_hand(), dt);
        }
        if !shoot || std::env::var_os("FILM_NO_PICTURES").is_some() {
            continue;
        }
        if f == warm || !fixed {
            hips0 = hips;
        }
        hand.update(m, &mut rig, b.pet_hand(), 0.0);
        let c = Vec3::new(hips0.x, 1.0, 0.0);
        let round = Mat4::from_translation(Vec3::new(-x0, -y0, 0.0)) * Mat4::from_rotation_y(orbit.to_radians()) * Mat4::from_translation(-c);
        let vp = screen_projection(cw as f32, ch as f32, ppm) * round;
        r.render(&view, cw, ch, &rig, m, vp, ppm, 1.0);
        let mut enc = r.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(ch) } },
            wgpu::Extent3d { width: cw, height: ch, depth_or_array_layers: 1 },
        );
        r.queue.submit(Some(enc.finish()));
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        r.device.poll(wgpu::PollType::wait_indefinitely())?;
        let mut img = image::RgbImage::from_pixel(cw, ch, image::Rgb([236, 232, 226]));
        // the floor, marked every 10 cm (she walks along x)
        let gy = (ch as f32 + y0 * ppm) as i32;
        for y in gy.max(0)..ch as i32 {
            for x in 0..cw {
                let wx = (x as f32 / ppm + x0) / orbit.to_radians().cos().abs().max(0.05) + hips0.x;
                let dark = orbit.abs() < 60.0 && (wx * 10.0).rem_euclid(2.0) < 1.0;
                img.put_pixel(x, y as u32, image::Rgb(if y < gy + 6 && dark { [120, 116, 110] } else { [205, 200, 192] }));
            }
        }
        {
            let data = slice.get_mapped_range()?;
            for y in 0..ch {
                for x in 0..cw {
                    let o = (y * bpr + x * 4) as usize;
                    let k = 255 - data[o + 3] as u32;
                    let p = img.get_pixel_mut(x, y);
                    for c in 0..3 {
                        p.0[c] = (data[o + c] as u32 + p.0[c] as u32 * k / 255).min(255) as u8;
                    }
                }
            }
        }
        buf.unmap();
        img.save(format!("{out}/{n:04}.png"))?;
        n += 1;
    }
    let _ = Quat::IDENTITY;
    eprintln!("filmed {n} frames");
    Ok(())
}
