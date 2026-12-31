//! Small pictures laid over her overlay in Gaming Mode: the card with the controls, a hint, and the hand.

use anyhow::Result;
use wgpu::util::DeviceExt;

const SHADER: &str = r#"
struct Place { rect: vec4<f32>, alpha: vec4<f32> };
@group(0) @binding(0) var<uniform> place: Place;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;
struct V { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
    let c = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    return V(vec4<f32>(mix(place.rect.xy, place.rect.zw, c), 0.0, 1.0), c);
}
@fragment fn fs(v: V) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(tex, smp, v.uv, 0.0);
    return vec4<f32>(c.rgb * c.a, c.a) * place.alpha.x;
}
"#;

/// Which picture.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Which {
    Card,
    Hint,
    Hand,
    Holding,
}

const FILES: [(Which, &[u8], f32); 4] = [
    // (and how wide each is, as a part of the screen's height)
    (Which::Card, include_bytes!("../assets/pad-card.png"), 1.10),
    (Which::Hint, include_bytes!("../assets/pad-hint.png"), 0.62),
    (Which::Hand, include_bytes!("../assets/pad-hand.png"), 0.055),
    (Which::Holding, include_bytes!("../assets/pad-holding.png"), 0.055),
];

pub struct Sprites {
    /// for a screen this many pixels high, on the card with this number
    pub made_for: (u32, u32),
    pipeline: wgpu::RenderPipeline,
    pics: Vec<(Which, (f32, f32), wgpu::Buffer, wgpu::BindGroup)>,
}

impl Sprites {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat, (w, h): (u32, u32), seq: u32) -> Result<Sprites> {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("sprites"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let blend = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sprites"),
            layout: None,
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: None,
        });
        let smp = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let mut pics = Vec::new();
        for (which, png, wide) in FILES {
            let img = image::load_from_memory(png)?;
            // made exactly as large as it's shown (and never wider than a tall screen)
            let tw = (wide * h as f32).min(w as f32 * 0.94).max(8.0) as u32;
            let th = (tw as f32 * img.height() as f32 / img.width() as f32).round().max(1.0) as u32;
            let img = img.resize_exact(tw, th, image::imageops::FilterType::Lanczos3).to_rgba8();
            let desc = wgpu::TextureDescriptor {
                label: Some("sprite"),
                size: wgpu::Extent3d { width: tw, height: th, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            };
            let tex = device.create_texture_with_data(queue, &desc, wgpu::util::TextureDataOrder::LayerMajor, &img);
            let place = device.create_buffer(&wgpu::BufferDescriptor { label: Some("place"), size: 32, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sprite"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: place.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&tex.create_view(&Default::default())) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&smp) },
                ],
            });
            pics.push((which, (tw as f32, th as f32), place, bg));
        }
        Ok(Sprites { made_for: (h, seq), pipeline, pics })
    }

    /// Draw over what's on `target` (`w` x `h`): each picture by its middle, in pixels, and how solid it is.
    pub fn draw(&self, device: &wgpu::Device, queue: &wgpu::Queue, target: &wgpu::TextureView, (w, h): (f32, f32), what: &[(Which, f32, f32, f32)]) {
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sprites"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            for &(which, x, y, alpha) in what {
                let Some((_, (pw, ph), place, bg)) = self.pics.iter().find(|p| p.0 == which) else { continue };
                // (on whole pixels, so the writing stays crisp)
                let (l, t) = ((x - pw / 2.0).round(), (y - ph / 2.0).round());
                let n = [l / w * 2.0 - 1.0, 1.0 - t / h * 2.0, (l + pw) / w * 2.0 - 1.0, 1.0 - (t + ph) / h * 2.0, alpha, 0.0, 0.0, 0.0];
                queue.write_buffer(place, 0, bytemuck::cast_slice(&n));
                pass.set_bind_group(0, bg, &[]);
                pass.draw(0..4, 0..1);
            }
        }
        queue.submit(Some(enc.finish()));
    }
}
