use std::path::Path;

use bytemuck::{Pod, Zeroable};
use cosmic_text::{Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight};
use dock_core::stack::{FanLayout, FanStackData, GridLayout, ListLayout};

const ARROW_LIST_FOLDER_SVG: &[u8] = include_bytes!("../assets/arrow_list_folder.svg");
use resvg::tiny_skia::{BlendMode, FillRule, FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, PixmapRef, Transform};

const CURVED_ARROW_SVG: &[u8] = include_bytes!("../assets/curved_arrow.svg");
use wgpu::util::DeviceExt;

use crate::icons::load_icon_rgba;

const QUAD_SHADER: &str = r#"
struct QuadUniform {
    center: vec2<f32>,
    size: vec2<f32>,
    resolution: vec2<f32>,
    angle_rad: f32,
    opacity: f32,
    tint: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: QuadUniform;
@group(0) @binding(1) var quad_tex: texture_2d<f32>;
@group(0) @binding(2) var quad_samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-0.5, -0.5),
        vec2<f32>( 0.5, -0.5),
        vec2<f32>(-0.5,  0.5),
        vec2<f32>( 0.5, -0.5),
        vec2<f32>( 0.5,  0.5),
        vec2<f32>(-0.5,  0.5),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let local = corners[idx] * u.size;
    let c = cos(u.angle_rad);
    let s = sin(u.angle_rad);
    let rotated = vec2<f32>(
        local.x * c - local.y * s,
        local.x * s + local.y * c,
    );
    let px = u.center + rotated;
    let ndc = vec2<f32>(
        (px.x / max(u.resolution.x, 1.0)) * 2.0 - 1.0,
        1.0 - (px.y / max(u.resolution.y, 1.0)) * 2.0,
    );
    var out: VsOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = uvs[idx];
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var col = textureSample(quad_tex, quad_samp, in.uv);
    // Resalte de hover en GPU (mezcla premultiplicada)
    if (u.tint.a > 0.001 && col.a > 0.001) {
        let rgb = mix(col.rgb, u.tint.rgb * col.a, u.tint.a);
        col = vec4<f32>(rgb, col.a);
    }
    return col * u.opacity;
}
"#;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct QuadUniform {
    center: [f32; 2],
    size: [f32; 2],
    resolution: [f32; 2],
    angle_rad: f32,
    opacity: f32,
    tint: [f32; 4],
}

struct GpuSprite {
    _texture: wgpu::Texture,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

struct BakedSlot {
    icon: GpuSprite,
    label: GpuSprite,
}

pub struct FanStackPipeline {
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    bind_group_layout: wgpu::BindGroupLayout,
    swash_cache: SwashCache,
    baked_slots: Vec<BakedSlot>,
    grid_bg: Option<GpuSprite>,
    more_circle: Option<GpuSprite>,
    more_label: Option<GpuSprite>,
    back_button: Option<GpuSprite>,
    #[allow(clippy::type_complexity)]
    baked_key: Option<(String, u32, bool, u8, Option<[u8; 3]>, u8)>,
    visible: bool,
}

impl FanStackPipeline {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fan-quad-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fan-quad-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fan-quad-shader"),
            source: wgpu::ShaderSource::Wgsl(QUAD_SHADER.into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fan-quad-pl"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fan-quad-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        Self {
            pipeline,
            sampler,
            bind_group_layout,
            swash_cache: SwashCache::new(),
            baked_slots: Vec::new(),
            grid_bg: None,
            more_circle: None,
            more_label: None,
            back_button: None,
            baked_key: None,
            visible: false,
        }
    }

    fn upload_sprite(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        w: u32,
        h: u32,
        rgba: &[u8],
    ) -> GpuSprite {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fan-sprite-tex"),
            size: wgpu::Extent3d {
                width: w.max(1),
                height: h.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(4 * w.max(1)),
                rows_per_image: Some(h.max(1)),
            },
            wgpu::Extent3d {
                width: w.max(1),
                height: h.max(1),
                depth_or_array_layers: 1,
            },
        );
        let init_u = QuadUniform {
            center: [0.0, 0.0],
            size: [0.0, 0.0],
            resolution: [1.0, 1.0],
            angle_rad: 0.0,
            opacity: 0.0,
            tint: [0.0; 4],
        };
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fan-sprite-ub"),
            contents: bytemuck::bytes_of(&init_u),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fan-sprite-bg"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        GpuSprite {
            _texture: texture,
            uniform_buffer,
            bind_group,
        }
    }

    /// Hornea las texturas solo si cambió la carpeta, el tamaño de ícono o el tema.
    /// En animación y hover solo actualiza uniforms (0 CPU, 60+ fps).
    #[allow(clippy::too_many_arguments)]
    pub fn update_fan(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        font_system: &mut FontSystem,
        data: &FanStackData,
        layout: &FanLayout,
        canvas_w: u32,
        canvas_h: u32,
        scale: f32,
        hovered_slot: Option<usize>,
        hover_more: bool,
        is_dark: bool,
        custom_tint: Option<[u8; 3]>,
        opacity: f32,
    ) {
        let icon_px = layout
            .slots
            .first()
            .map(|s| (s.icon_size * scale).round().max(32.0) as u32)
            .unwrap_or(48);
        self.grid_bg = None;
        let key = (data.folder_path.clone(), icon_px, is_dark, 0u8, custom_tint, 0u8);

        if self.baked_key.as_ref() != Some(&key) || self.baked_slots.len() != data.items.len() {
            self.baked_slots.clear();
            let text_color = if is_dark {
                Color::rgba(242, 242, 248, 245)
            } else {
                Color::rgba(28, 30, 38, 245)
            };

            let fan_pad_u = (5.0 * scale).ceil() as u32;
            let fan_pad = fan_pad_u as f32;
            for (item, slot) in data.items.iter().zip(layout.slots.iter()) {
                let raw = load_icon_rgba(item.icon_path.as_deref().map(Path::new), icon_px);
                let decoded = if is_thumbnail_item(item.is_dir, item.icon_path.as_deref(), &item.path) {
                    stylize_thumbnail(&raw)
                } else {
                    raw
                };
                let icon_sprite =
                    self.upload_sprite(device, queue, decoded.width, decoded.height, &decoded.rgba_premul);

                let pw = (slot.label_w * scale).ceil().max(16.0) as u32;
                let ph = (slot.label_h * scale).ceil().max(12.0) as u32;
                let tw = pw + fan_pad_u * 2;
                let th = ph + fan_pad_u * 2;
                let Some(mut pm) = alloc_pixmap(tw, th) else { return; };
                draw_pill_shadow(&mut pm, fan_pad, fan_pad, pw as f32, ph as f32, scale);
                draw_pill(&mut pm, fan_pad, fan_pad, pw as f32, ph as f32, is_dark);
                draw_text_centered(
                    font_system,
                    &mut self.swash_cache,
                    &mut pm,
                    &truncate_single_line(&item.name, 34),
                    fan_pad + 10.0 * scale,
                    fan_pad,
                    (pw as f32 - 16.0 * scale).max(12.0),
                    ph as f32,
                    15.4 * scale,
                    text_color,
                );
                let label_sprite = self.upload_sprite(device, queue, tw, th, pm.data());
                self.baked_slots.push(BakedSlot {
                    icon: icon_sprite,
                    label: label_sprite,
                });
            }

            if let (Some([_, _]), Some([_, _, lw, lh]), Some(label)) = (
                layout.more_button_center,
                layout.more_label_rect,
                layout.more_label_text.as_deref(),
            ) {
                let d = (layout.more_button_radius * 2.0 * scale).ceil().max(24.0) as u32;
                let cd = d + fan_pad_u * 2;
                let Some(mut cpm) = alloc_pixmap(cd, cd) else { return; };
                draw_circle_shadow(&mut cpm, cd as f32 * 0.5, cd as f32 * 0.5, d as f32 * 0.48, scale);
                draw_more_circle(&mut cpm, cd as f32 * 0.5, cd as f32 * 0.5, d as f32 * 0.48, is_dark, custom_tint);
                self.more_circle = Some(self.upload_sprite(device, queue, cd, cd, cpm.data()));

                let pw = (lw * scale).ceil().max(24.0) as u32;
                let ph = (lh * scale).ceil().max(12.0) as u32;
                let tw = pw + fan_pad_u * 2;
                let th = ph + fan_pad_u * 2;
                let Some(mut lpm) = alloc_pixmap(tw, th) else { return; };
                draw_pill_shadow(&mut lpm, fan_pad, fan_pad, pw as f32, ph as f32, scale);
                draw_pill(&mut lpm, fan_pad, fan_pad, pw as f32, ph as f32, is_dark);
                draw_text_centered(
                    font_system,
                    &mut self.swash_cache,
                    &mut lpm,
                    label,
                    fan_pad + 8.0 * scale,
                    fan_pad,
                    (pw as f32 - 16.0 * scale).max(12.0),
                    ph as f32,
                    12.0 * scale,
                    text_color,
                );
                self.more_label = Some(self.upload_sprite(device, queue, tw, th, lpm.data()));
            } else {
                self.more_circle = None;
                self.more_label = None;
            }
            self.baked_key = Some(key);
        }

        let res = [canvas_w.max(1) as f32, canvas_h.max(1) as f32];
        let hover_tint = [0.25, 0.52, 0.96, 0.65];
        let no_tint = [0.0; 4];

        for (i, (baked, slot)) in self.baked_slots.iter().zip(layout.slots.iter()).enumerate() {
            let is_hov = hovered_slot == Some(i);
            let zoom = if is_hov { 1.12 } else { 1.0 };

            let icon_u = QuadUniform {
                center: [
                    (slot.icon_x + slot.icon_size * 0.5) * scale,
                    (slot.icon_y + slot.icon_size * 0.5) * scale,
                ],
                size: [slot.icon_size * scale * zoom, slot.icon_size * scale * zoom],
                resolution: res,
                angle_rad: slot.angle_rad,
                opacity,
                tint: no_tint,
            };
            queue.write_buffer(&baked.icon.uniform_buffer, 0, bytemuck::bytes_of(&icon_u));

            let fan_pad_px = (5.0 * scale).ceil();
            let label_u = QuadUniform {
                center: [
                    (slot.label_x + slot.label_w * 0.5) * scale,
                    (slot.label_y + slot.label_h * 0.5) * scale,
                ],
                size: [
                    slot.label_w * scale + fan_pad_px * 2.0,
                    slot.label_h * scale + fan_pad_px * 2.0,
                ],
                resolution: res,
                angle_rad: slot.angle_rad,
                opacity,
                tint: if is_hov { hover_tint } else { no_tint },
            };
            queue.write_buffer(&baked.label.uniform_buffer, 0, bytemuck::bytes_of(&label_u));
        }

        let fan_pad_px = (5.0 * scale).ceil();
        if let (Some([cx, cy]), Some(ref circle)) = (layout.more_button_center, &self.more_circle) {
            let zoom = if hover_more { 1.1 } else { 1.0 };
            let d = (layout.more_button_radius * 2.0 * scale + fan_pad_px * 2.0) * zoom;
            let u = QuadUniform {
                center: [cx * scale, cy * scale],
                size: [d, d],
                resolution: res,
                angle_rad: layout.more_angle_rad,
                opacity,
                tint: if hover_more { hover_tint } else { no_tint },
            };
            queue.write_buffer(&circle.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }
        if let (Some([lx, ly, lw, lh]), Some(ref label)) = (layout.more_label_rect, &self.more_label) {
            let u = QuadUniform {
                center: [(lx + lw * 0.5) * scale, (ly + lh * 0.5) * scale],
                size: [lw * scale + fan_pad_px * 2.0, lh * scale + fan_pad_px * 2.0],
                resolution: res,
                angle_rad: layout.more_angle_rad,
                opacity,
                tint: if hover_more { hover_tint } else { no_tint },
            };
            queue.write_buffer(&label.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }

        self.visible = opacity > 0.001;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_grid(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        font_system: &mut FontSystem,
        data: &FanStackData,
        layout: &GridLayout,
        canvas_w: u32,
        canvas_h: u32,
        scale: f32,
        hovered_slot: Option<usize>,
        hover_more: bool,
        hover_back: bool,
        is_dark: bool,
        custom_tint: Option<[u8; 3]>,
        glass_opacity: f32,
        opacity: f32,
    ) {
        let icon_px = layout
            .slots
            .first()
            .map(|s| (s.icon_rect[2] * scale).round().max(32.0) as u32)
            .unwrap_or((54.0 * scale).round() as u32);
        let alpha_u8 = (glass_opacity.clamp(0.35, 0.92) * 255.0).round() as u8;
        let mode_tag = 1u8 + u8::from(layout.back_button_rect.is_some()) * 10;
        let key = (data.folder_path.clone(), icon_px, is_dark, mode_tag, custom_tint, alpha_u8);

        if self.baked_key.as_ref() != Some(&key) || self.baked_slots.len() != data.items.len() {
            self.baked_slots.clear();
            let text_color = if is_dark {
                Color::rgba(242, 242, 248, 245)
            } else {
                Color::rgba(28, 30, 38, 245)
            };
            let title_color = if is_dark {
                Color::rgba(225, 228, 238, 235)
            } else {
                Color::rgba(45, 48, 58, 235)
            };

            // 1. Fondo del popover + título centrado
            let [bx, by, bw, bh] = layout.box_rect;
            let pad = 10.0_f32;
            let bg_w = ((bw + pad * 2.0) * scale).ceil().max(32.0) as u32;
            let bg_h = ((bh + pad * 2.0) * scale).ceil().max(32.0) as u32;
            let Some(mut bg_pm) = alloc_pixmap(bg_w, bg_h) else { return; };
            draw_grid_panel(
                &mut bg_pm,
                pad * scale,
                pad * scale,
                bw * scale,
                bh * scale,
                (layout.arrow_tip[0] - bx + pad) * scale,
                (layout.arrow_tip[1] - by + pad) * scale,
                layout.position,
                14.0 * scale,
                is_dark,
                custom_tint,
                alpha_u8,
            );
            let title_x_offset = if let Some([_, _, brw, _]) = layout.back_button_rect {
                12.0 + brw + 10.0
            } else {
                16.0
            };
            draw_text_centered(
                font_system,
                &mut self.swash_cache,
                &mut bg_pm,
                &truncate_single_line(&data.folder_name, 30),
                (pad + title_x_offset) * scale,
                (pad + 4.0) * scale,
                (bw - title_x_offset - 16.0).max(20.0) * scale,
                (layout.header_rect[3]).max(16.0) * scale,
                17.0 * scale,
                title_color,
            );
            self.grid_bg = Some(self.upload_sprite(device, queue, bg_w, bg_h, bg_pm.data()));

            // Botón "Atrás" con flecha SVG espejada en cabecera si estamos en subcarpeta
            if let Some([_, _, brw, brh]) = layout.back_button_rect {
                let bpw = (brw * scale).ceil().max(24.0) as u32;
                let bph = (brh * scale).ceil().max(16.0) as u32;
                let Some(mut bpm) = alloc_pixmap(bpw, bph) else { return; };
                draw_back_arrow(&mut bpm, scale, text_color, 5.0);
                draw_text_centered(
                    font_system,
                    &mut self.swash_cache,
                    &mut bpm,
                    &layout.back_button_label,
                    21.0 * scale,
                    0.0,
                    (bpw as f32 - 24.0 * scale).max(10.0),
                    bph as f32,
                    14.5 * scale,
                    text_color,
                );
                self.back_button = Some(self.upload_sprite(device, queue, bpw, bph, bpm.data()));
            } else {
                self.back_button = None;
            }

            // 2. Íconos y etiquetas de cada celda
            for (item, slot) in data.items.iter().zip(layout.slots.iter()) {
                let raw = load_icon_rgba(item.icon_path.as_deref().map(Path::new), icon_px);
                let decoded = if is_thumbnail_item(item.is_dir, item.icon_path.as_deref(), &item.path) {
                    stylize_thumbnail(&raw)
                } else {
                    raw
                };
                let icon_sprite = self.upload_sprite(
                    device,
                    queue,
                    decoded.width,
                    decoded.height,
                    &decoded.rgba_premul,
                );

                let pw = (slot.label_rect[2] * scale).ceil().max(16.0) as u32;
                let ph = (slot.label_rect[3] * scale).ceil().max(12.0) as u32;
                let Some(mut pm) = alloc_pixmap(pw, ph) else { return; };
                draw_text_centered(
                    font_system,
                    &mut self.swash_cache,
                    &mut pm,
                    &truncate_single_line(&item.name, 16),
                    2.0 * scale,
                    0.0,
                    (pw as f32 - 4.0 * scale).max(10.0),
                    ph as f32,
                    14.2 * scale,
                    text_color,
                );
                let label_sprite = self.upload_sprite(device, queue, pw, ph, pm.data());
                self.baked_slots.push(BakedSlot {
                    icon: icon_sprite,
                    label: label_sprite,
                });
            }

            // 3. Botón final "Abrir en gestor de archivos"
            let d = (layout.open_button_slot.icon_rect[2] * scale).ceil().max(24.0) as u32;
            let Some(mut cpm) = alloc_pixmap(d, d) else { return; };
            draw_more_circle(&mut cpm, d as f32 * 0.5, d as f32 * 0.5, d as f32 * 0.46, is_dark, custom_tint);
            self.more_circle = Some(self.upload_sprite(device, queue, d, d, cpm.data()));

            let pw = (layout.open_button_slot.label_rect[2] * scale).ceil().max(24.0) as u32;
            let ph = (layout.open_button_slot.label_rect[3] * scale).ceil().max(12.0) as u32;
            let Some(mut lpm) = alloc_pixmap(pw, ph) else { return; };
            draw_text_centered(
                font_system,
                &mut self.swash_cache,
                &mut lpm,
                &truncate_single_line(&layout.open_button_label, 16),
                2.0 * scale,
                0.0,
                (pw as f32 - 4.0 * scale).max(10.0),
                ph as f32,
                14.2 * scale,
                text_color,
            );
            self.more_label = Some(self.upload_sprite(device, queue, pw, ph, lpm.data()));
            self.baked_key = Some(key);
        }

        let res = [canvas_w.max(1) as f32, canvas_h.max(1) as f32];
        let hover_tint = [0.25, 0.52, 0.96, 0.55];
        let no_tint = [0.0; 4];

        if let Some(ref bg) = self.grid_bg {
            let [bx, by, bw, bh] = layout.box_rect;
            let pad = 10.0_f32;
            let u = QuadUniform {
                center: [(bx + bw * 0.5) * scale, (by + bh * 0.5) * scale],
                size: [(bw + pad * 2.0) * scale, (bh + pad * 2.0) * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: no_tint,
            };
            queue.write_buffer(&bg.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }

        for (i, (baked, slot)) in self.baked_slots.iter().zip(layout.slots.iter()).enumerate() {
            let is_hov = hovered_slot == Some(i);
            let zoom = if is_hov { 1.08 } else { 1.0 };

            let [ix, iy, iw, ih] = slot.icon_rect;
            let icon_u = QuadUniform {
                center: [(ix + iw * 0.5) * scale, (iy + ih * 0.5) * scale],
                size: [iw * scale * zoom, ih * scale * zoom],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: no_tint,
            };
            queue.write_buffer(&baked.icon.uniform_buffer, 0, bytemuck::bytes_of(&icon_u));

            let [lx, ly, lw, lh] = slot.label_rect;
            let label_u = QuadUniform {
                center: [(lx + lw * 0.5) * scale, (ly + lh * 0.5) * scale],
                size: [lw * scale, lh * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: if is_hov { hover_tint } else { no_tint },
            };
            queue.write_buffer(&baked.label.uniform_buffer, 0, bytemuck::bytes_of(&label_u));
        }

        if let Some(ref circle) = self.more_circle {
            let zoom = if hover_more { 1.08 } else { 1.0 };
            let [ix, iy, iw, ih] = layout.open_button_slot.icon_rect;
            let u = QuadUniform {
                center: [(ix + iw * 0.5) * scale, (iy + ih * 0.5) * scale],
                size: [iw * scale * zoom, ih * scale * zoom],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: if hover_more { hover_tint } else { no_tint },
            };
            queue.write_buffer(&circle.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }
        if let Some(ref label) = self.more_label {
            let [lx, ly, lw, lh] = layout.open_button_slot.label_rect;
            let u = QuadUniform {
                center: [(lx + lw * 0.5) * scale, (ly + lh * 0.5) * scale],
                size: [lw * scale, lh * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: if hover_more { hover_tint } else { no_tint },
            };
            queue.write_buffer(&label.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }
        if let (Some(ref back), Some([bx, by, bw, bh])) = (&self.back_button, layout.back_button_rect) {
            let u = QuadUniform {
                center: [(bx + bw * 0.5) * scale, (by + bh * 0.5) * scale],
                size: [bw * scale, bh * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: if hover_back { hover_tint } else { no_tint },
            };
            queue.write_buffer(&back.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }

        self.visible = opacity > 0.001;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_list(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        font_system: &mut FontSystem,
        data: &FanStackData,
        layout: &ListLayout,
        canvas_w: u32,
        canvas_h: u32,
        scale: f32,
        hovered_slot: Option<usize>,
        hover_more: bool,
        hover_back: bool,
        is_dark: bool,
        custom_tint: Option<[u8; 3]>,
        glass_opacity: f32,
        opacity: f32,
    ) {
        let icon_px = (22.0 * scale).round().max(18.0) as u32;
        let alpha_u8 = (glass_opacity.clamp(0.35, 0.92) * 255.0).round() as u8;
        let mode_tag = 2u8 + u8::from(layout.back_row_rect.is_some()) * 10;
        let key = (data.folder_path.clone(), icon_px, is_dark, mode_tag, custom_tint, alpha_u8);

        if self.baked_key.as_ref() != Some(&key) || self.baked_slots.len() != data.items.len() {
            self.baked_slots.clear();
            let text_color = if is_dark {
                Color::rgba(242, 242, 248, 245)
            } else {
                Color::rgba(28, 30, 38, 245)
            };

            // 1. Fondo del popover + línea separadora inferior
            let [bx, by, bw, bh] = layout.box_rect;
            let pad = 10.0_f32;
            let bg_w = ((bw + pad * 2.0) * scale).ceil().max(32.0) as u32;
            let bg_h = ((bh + pad * 2.0) * scale).ceil().max(32.0) as u32;
            let Some(mut bg_pm) = alloc_pixmap(bg_w, bg_h) else { return; };
            draw_grid_panel(
                &mut bg_pm,
                pad * scale,
                pad * scale,
                bw * scale,
                bh * scale,
                (layout.arrow_tip[0] - bx + pad) * scale,
                (layout.arrow_tip[1] - by + pad) * scale,
                layout.position,
                12.0 * scale,
                is_dark,
                custom_tint,
                alpha_u8,
            );

            // Separador horizontal sobre el botón inferior
            let sep_y = (layout.separator_y - by + pad) * scale;
            let mut sep_pb = resvg::tiny_skia::PathBuilder::new();
            sep_pb.move_to((pad + 10.0) * scale, sep_y);
            sep_pb.line_to((pad + bw - 10.0) * scale, sep_y);
            if let Some(sep_path) = sep_pb.finish() {
                let mut sep_paint = resvg::tiny_skia::Paint { anti_alias: true, ..Default::default() };
                sep_paint.set_color(if is_dark {
                    resvg::tiny_skia::Color::from_rgba8(255, 255, 255, 34)
                } else {
                    resvg::tiny_skia::Color::from_rgba8(0, 0, 0, 28)
                });
                let stroke = resvg::tiny_skia::Stroke {
                    width: (1.0 * scale).max(1.0),
                    ..Default::default()
                };
                bg_pm.stroke_path(
                    &sep_path,
                    &sep_paint,
                    &stroke,
                    resvg::tiny_skia::Transform::identity(),
                    None,
                );
            }
            // Separador horizontal debajo del botón "‹ Atrás" si aplica
            if let Some(top_sep) = layout.top_separator_y {
                let tsep_y = (top_sep - by + pad) * scale;
                let mut tsep_pb = resvg::tiny_skia::PathBuilder::new();
                tsep_pb.move_to((pad + 10.0) * scale, tsep_y);
                tsep_pb.line_to((pad + bw - 10.0) * scale, tsep_y);
                if let Some(tsep_path) = tsep_pb.finish() {
                    let mut tsep_paint = resvg::tiny_skia::Paint { anti_alias: true, ..Default::default() };
                    tsep_paint.set_color(if is_dark {
                        resvg::tiny_skia::Color::from_rgba8(255, 255, 255, 34)
                    } else {
                        resvg::tiny_skia::Color::from_rgba8(0, 0, 0, 28)
                    });
                    let stroke = resvg::tiny_skia::Stroke {
                        width: (1.0 * scale).max(1.0),
                        ..Default::default()
                    };
                    bg_pm.stroke_path(
                        &tsep_path,
                        &tsep_paint,
                        &stroke,
                        resvg::tiny_skia::Transform::identity(),
                        None,
                    );
                }
            }

            self.grid_bg = Some(self.upload_sprite(device, queue, bg_w, bg_h, bg_pm.data()));

            // Botón "Atrás" superior con flecha SVG espejada si estamos en subcarpeta
            if let Some([_, _, brw, brh]) = layout.back_row_rect {
                let bpw = (brw * scale).ceil().max(24.0) as u32;
                let bph = (brh * scale).ceil().max(16.0) as u32;
                let Some(mut bpm) = alloc_pixmap(bpw, bph) else { return; };
                draw_back_arrow(&mut bpm, scale, text_color, 8.0);
                draw_text_centered(
                    font_system,
                    &mut self.swash_cache,
                    &mut bpm,
                    &layout.back_button_label,
                    25.0 * scale,
                    0.0,
                    (bpw as f32 - 30.0 * scale).max(10.0),
                    bph as f32,
                    14.2 * scale,
                    text_color,
                );
                self.back_button = Some(self.upload_sprite(device, queue, bpw, bph, bpm.data()));
            } else {
                self.back_button = None;
            }

            // 2. Filas (ícono pequeño + etiqueta)
            for (item, slot) in data.items.iter().zip(layout.slots.iter()) {
                let raw = load_icon_rgba(item.icon_path.as_deref().map(Path::new), icon_px);
                let decoded = if is_thumbnail_item(item.is_dir, item.icon_path.as_deref(), &item.path) {
                    stylize_thumbnail(&raw)
                } else {
                    raw
                };
                let icon_sprite = self.upload_sprite(
                    device,
                    queue,
                    decoded.width,
                    decoded.height,
                    &decoded.rgba_premul,
                );

                let pw = (slot.label_rect[2] * scale).ceil().max(16.0) as u32;
                let ph = (slot.label_rect[3] * scale).ceil().max(12.0) as u32;
                let Some(mut pm) = alloc_pixmap(pw, ph) else { return; };
                let display_name = truncate_single_line(&item.name, if item.is_dir { 26 } else { 32 });
                let right_reserve = if item.is_dir { 22.0 * scale } else { 8.0 * scale };
                draw_text_centered(
                    font_system,
                    &mut self.swash_cache,
                    &mut pm,
                    &display_name,
                    4.0 * scale,
                    0.0,
                    (pw as f32 - right_reserve).max(10.0),
                    ph as f32,
                    14.2 * scale,
                    text_color,
                );
                if item.is_dir {
                    draw_list_folder_arrow(&mut pm, scale, text_color);
                }
                let label_sprite = self.upload_sprite(device, queue, pw, ph, pm.data());
                self.baked_slots.push(BakedSlot {
                    icon: icon_sprite,
                    label: label_sprite,
                });
            }

            // 3. Fila inferior "Abrir en gestor de archivos"
            self.more_circle = None;
            let pw = (layout.open_row_rect[2] * scale).ceil().max(24.0) as u32;
            let ph = (layout.open_row_rect[3] * scale).ceil().max(12.0) as u32;
            let Some(mut lpm) = alloc_pixmap(pw, ph) else { return; };
            draw_text_centered(
                font_system,
                &mut self.swash_cache,
                &mut lpm,
                &truncate_single_line(&layout.open_button_label, 32),
                6.0 * scale,
                0.0,
                (pw as f32 - 12.0 * scale).max(10.0),
                ph as f32,
                15.4 * scale,
                text_color,
            );
            self.more_label = Some(self.upload_sprite(device, queue, pw, ph, lpm.data()));
            self.baked_key = Some(key);
        }

        let res = [canvas_w.max(1) as f32, canvas_h.max(1) as f32];
        let hover_tint = [0.25, 0.52, 0.96, 0.55];
        let no_tint = [0.0; 4];

        if let Some(ref bg) = self.grid_bg {
            let [bx, by, bw, bh] = layout.box_rect;
            let pad = 10.0_f32;
            let u = QuadUniform {
                center: [(bx + bw * 0.5) * scale, (by + bh * 0.5) * scale],
                size: [(bw + pad * 2.0) * scale, (bh + pad * 2.0) * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: no_tint,
            };
            queue.write_buffer(&bg.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }

        for (i, (baked, slot)) in self.baked_slots.iter().zip(layout.slots.iter()).enumerate() {
            let is_hov = hovered_slot == Some(i);

            let [ix, iy, iw, ih] = slot.icon_rect;
            let icon_u = QuadUniform {
                center: [(ix + iw * 0.5) * scale, (iy + ih * 0.5) * scale],
                size: [iw * scale, ih * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: no_tint,
            };
            queue.write_buffer(&baked.icon.uniform_buffer, 0, bytemuck::bytes_of(&icon_u));

            let [lx, ly, lw, lh] = slot.label_rect;
            let label_u = QuadUniform {
                center: [(lx + lw * 0.5) * scale, (ly + lh * 0.5) * scale],
                size: [lw * scale, lh * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: if is_hov { hover_tint } else { no_tint },
            };
            queue.write_buffer(&baked.label.uniform_buffer, 0, bytemuck::bytes_of(&label_u));
        }

        if let Some(ref label) = self.more_label {
            let [rx, ry, rw, rh] = layout.open_row_rect;
            let u = QuadUniform {
                center: [(rx + rw * 0.5) * scale, (ry + rh * 0.5) * scale],
                size: [rw * scale, rh * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: if hover_more { hover_tint } else { no_tint },
            };
            queue.write_buffer(&label.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }
        if let (Some(ref back), Some([bx, by, bw, bh])) = (&self.back_button, layout.back_row_rect) {
            let u = QuadUniform {
                center: [(bx + bw * 0.5) * scale, (by + bh * 0.5) * scale],
                size: [bw * scale, bh * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: if hover_back { hover_tint } else { no_tint },
            };
            queue.write_buffer(&back.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }

        self.visible = opacity > 0.001;
    }


    /// Reemplaza en caliente la textura de un icono ya horneado conservando su uniform_buffer.
    pub fn update_slot_icon(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot_idx: usize,
        decoded: &crate::icons::DecodedIcon,
    ) -> bool {
        let Some(slot) = self.baked_slots.get_mut(slot_idx) else {
            return false;
        };
        let styled = stylize_thumbnail(decoded);
        let decoded = &styled;
        let w = decoded.width.max(1);
        let h = decoded.height.max(1);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("stack_async_thumb_tex"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &decoded.rgba_premul,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(4 * w),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stack_async_thumb_bg"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: slot.icon.uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        slot.icon._texture = texture;
        slot.icon.bind_group = bind_group;
        true
    }

    pub fn reset_font_cache(&mut self) {
        self.swash_cache = SwashCache::new();
        self.clear();
    }

    pub fn clear(&mut self) {
        if !self.visible && self.baked_key.is_none() {
            return;
        }
        self.visible = false;
        self.baked_slots.clear();
        self.grid_bg = None;
        self.more_circle = None;
        self.more_label = None;
        self.back_button = None;
        self.baked_key = None;
    }

    pub fn draw<'a>(&'a self, rpass: &mut wgpu::RenderPass<'a>) {
        if !self.visible {
            return;
        }
        rpass.set_pipeline(&self.pipeline);
        if let Some(ref bg) = self.grid_bg {
            rpass.set_bind_group(0, &bg.bind_group, &[]);
            rpass.draw(0..6, 0..1);
        }
        for slot in &self.baked_slots {
            rpass.set_bind_group(0, &slot.label.bind_group, &[]);
            rpass.draw(0..6, 0..1);
            rpass.set_bind_group(0, &slot.icon.bind_group, &[]);
            rpass.draw(0..6, 0..1);
        }
        if let Some(ref label) = self.more_label {
            rpass.set_bind_group(0, &label.bind_group, &[]);
            rpass.draw(0..6, 0..1);
        }
        if let Some(ref circle) = self.more_circle {
            rpass.set_bind_group(0, &circle.bind_group, &[]);
            rpass.draw(0..6, 0..1);
        }
        if let Some(ref back) = self.back_button {
            rpass.set_bind_group(0, &back.bind_group, &[]);
            rpass.draw(0..6, 0..1);
        }
    }
}

fn draw_pill(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, is_dark: bool) {
    let r = (h * 0.5).min(w * 0.5);
    let Some(path) = rounded_rect_path(x, y, w, h, r) else {
        return;
    };
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    if is_dark {
        paint.set_color_rgba8(38, 40, 50, 210);
    } else {
        paint.set_color_rgba8(240, 242, 248, 220);
    }
    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

fn draw_more_circle(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    r: f32,
    is_dark: bool,
    custom_tint: Option<[u8; 3]>,
) {
    let Some(circle) = PathBuilder::from_circle(cx, cy, r) else {
        return;
    };

    let effective_dark = match custom_tint {
        Some([tr, tg, tb]) => {
            let lum = 0.2126 * (tr as f32) + 0.7152 * (tg as f32) + 0.0722 * (tb as f32);
            lum < 140.0
        }
        None => is_dark,
    };

    let mut bg = Paint { anti_alias: true, ..Default::default() };
    if let Some([tr, tg, tb]) = custom_tint {
        let shift = |c: u8| -> u8 {
            if effective_dark {
                c.saturating_add(24)
            } else {
                c.saturating_sub(20)
            }
        };
        bg.set_color_rgba8(shift(tr), shift(tg), shift(tb), 225);
    } else if effective_dark {
        bg.set_color_rgba8(50, 54, 66, 225);
    } else {
        bg.set_color_rgba8(235, 238, 245, 230);
    }
    pixmap.fill_path(&circle, &bg, FillRule::Winding, Transform::identity(), None);

    // Rasterizar curved_arrow.svg y aplicar tinte adaptativo según luminancia
    let icon_d = (r * 1.18).round().max(12.0) as u32;
    let opt = resvg::usvg::Options::default();
    if let Ok(tree) = resvg::usvg::Tree::from_data(CURVED_ARROW_SVG, &opt) {
        if let Some(mut arrow_pm) = Pixmap::new(icon_d, icon_d) {
            let svg_size = tree.size();
            let sw = svg_size.width().max(1.0);
            let sh = svg_size.height().max(1.0);
            let fit = (icon_d as f32 / sw).min(icon_d as f32 / sh);
            let tx = (icon_d as f32 - sw * fit) * 0.5;
            let ty = (icon_d as f32 - sh * fit) * 0.5;
            let transform = Transform::from_scale(fit, fit).post_translate(tx, ty);
            resvg::render(&tree, transform, &mut arrow_pm.as_mut());

            let (fr, fg, fb): (u16, u16, u16) = if effective_dark {
                (245, 245, 250)
            } else {
                (32, 34, 42)
            };
            for px in arrow_pm.pixels_mut() {
                let a = px.alpha();
                if a == 0 {
                    continue;
                }
                let a16 = a as u16;
                let pr = ((fr * a16 + 127) / 255) as u8;
                let pg = ((fg * a16 + 127) / 255) as u8;
                let pb = ((fb * a16 + 127) / 255) as u8;
                if let Some(tinted) =
                    resvg::tiny_skia::PremultipliedColorU8::from_rgba(pr, pg, pb, a)
                {
                    *px = tinted;
                }
            }

            let dx = (cx - icon_d as f32 * 0.5).round() as i32;
            let dy = (cy - icon_d as f32 * 0.5).round() as i32;
            pixmap.draw_pixmap(
                dx,
                dy,
                arrow_pm.as_ref(),
                &resvg::tiny_skia::PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<resvg::tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    let x1 = x + w;
    let y1 = y + h;
    pb.move_to(x + r, y);
    pb.line_to(x1 - r, y);
    pb.quad_to(x1, y, x1, y + r);
    pb.line_to(x1, y1 - r);
    pb.quad_to(x1, y1, x1 - r, y1);
    pb.line_to(x + r, y1);
    pb.quad_to(x, y1, x, y1 - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

#[allow(clippy::too_many_arguments)]
fn draw_text_centered(
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    pixmap: &mut Pixmap,
    text: &str,
    x: f32,
    y: f32,
    max_w: f32,
    box_h: f32,
    font_size: f32,
    color: Color,
) {
    let metrics = Metrics::new(font_size, font_size * 1.25);
    let mut buffer = Buffer::new(font_system, metrics);
    let _ = max_w;
    buffer.set_size(font_system, None, Some(box_h));
    let attrs = Attrs::new().family(Family::SansSerif).weight(Weight::MEDIUM);
    buffer.set_text(font_system, text, attrs, Shaping::Advanced);
    buffer.shape_until_scroll(font_system, false);

    let y_offset = (box_h - font_size * 1.2) * 0.5;
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let data = pixmap.data_mut();

    buffer.draw(font_system, swash_cache, color, |gx, gy, w, h, c| {
        if c.a() == 0 || w == 0 || h == 0 {
            return;
        }
        let px = gx + x.round() as i32;
        let py = gy + (y + y_offset).round() as i32;
        if px < 0 || py < 0 || px >= pw || py >= ph {
            return;
        }
        let idx = ((py * pw + px) * 4) as usize;
        let sa = c.a() as f32 / 255.0;
        let inv = 1.0 - sa;
        let sr = (c.r() as f32) * sa;
        let sg = (c.g() as f32) * sa;
        let sb = (c.b() as f32) * sa;

        data[idx] = (sr + data[idx] as f32 * inv).min(255.0) as u8;
        data[idx + 1] = (sg + data[idx + 1] as f32 * inv).min(255.0) as u8;
        data[idx + 2] = (sb + data[idx + 2] as f32 * inv).min(255.0) as u8;
        data[idx + 3] = ((sa * 255.0) + data[idx + 3] as f32 * inv).min(255.0) as u8;
    });
}

fn truncate_single_line(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}


#[allow(clippy::too_many_arguments)]
fn draw_grid_panel(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    tip_x: f32,
    tip_y: f32,
    position: dock_core::DockPosition,
    r: f32,
    is_dark: bool,
    custom_tint: Option<[u8; 3]>,
    alpha_u8: u8,
) {
    let r = r.min(w * 0.5).min(h * 0.5);
    let mut pb = resvg::tiny_skia::PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();

    let mut fill = resvg::tiny_skia::Paint { anti_alias: true, ..Default::default() };
    let bg_alpha = alpha_u8.saturating_add(64).clamp(165, 242);
    fill.set_color(if let Some([tr, tg, tb]) = custom_tint {
        resvg::tiny_skia::Color::from_rgba8(tr, tg, tb, bg_alpha)
    } else if is_dark {
        resvg::tiny_skia::Color::from_rgba8(24, 26, 38, bg_alpha)
    } else {
        resvg::tiny_skia::Color::from_rgba8(245, 246, 250, bg_alpha)
    });

    if let Some(path) = pb.finish() {
        pm.fill_path(&path, &fill, resvg::tiny_skia::FillRule::Winding, resvg::tiny_skia::Transform::identity(), None);

        let mut stroke_paint = resvg::tiny_skia::Paint { anti_alias: true, ..Default::default() };
        stroke_paint.set_color(if is_dark {
            resvg::tiny_skia::Color::from_rgba8(255, 255, 255, 36)
        } else {
            resvg::tiny_skia::Color::from_rgba8(0, 0, 0, 28)
        });
        let stroke = resvg::tiny_skia::Stroke {
            width: 1.25,
            ..Default::default()
        };
        pm.stroke_path(&path, &stroke_paint, &stroke, resvg::tiny_skia::Transform::identity(), None);
    }

    // Flecha apuntando al ícono del dock
    let half = 8.0_f32;
    let mut apb = resvg::tiny_skia::PathBuilder::new();
    match position {
        dock_core::DockPosition::Bottom => {
            apb.move_to(tip_x - half, y + h - 1.0);
            apb.line_to(tip_x + half, y + h - 1.0);
            apb.line_to(tip_x, tip_y);
        }
        dock_core::DockPosition::Top => {
            apb.move_to(tip_x - half, y + 1.0);
            apb.line_to(tip_x + half, y + 1.0);
            apb.line_to(tip_x, tip_y);
        }
        dock_core::DockPosition::Left => {
            apb.move_to(x + 1.0, tip_y - half);
            apb.line_to(x + 1.0, tip_y + half);
            apb.line_to(tip_x, tip_y);
        }
        dock_core::DockPosition::Right => {
            apb.move_to(x + w - 1.0, tip_y - half);
            apb.line_to(x + w - 1.0, tip_y + half);
            apb.line_to(tip_x, tip_y);
        }
    }
    apb.close();
    if let Some(apath) = apb.finish() {
        pm.fill_path(&apath, &fill, resvg::tiny_skia::FillRule::Winding, resvg::tiny_skia::Transform::identity(), None);
    }
}


fn draw_list_folder_arrow(pixmap: &mut Pixmap, scale: f32, color: Color) {
    let opt = resvg::usvg::Options::default();
    let Ok(tree) = resvg::usvg::Tree::from_data(ARROW_LIST_FOLDER_SVG, &opt) else {
        return;
    };
    let arrow_sz = (11.0 * scale).round().max(8.0) as u32;
    let Some(mut apm) = Pixmap::new(arrow_sz, arrow_sz) else {
        return;
    };
    let svg_sz = tree.size();
    let sx = arrow_sz as f32 / svg_sz.width().max(1.0);
    let sy = arrow_sz as f32 / svg_sz.height().max(1.0);
    resvg::render(&tree, Transform::from_scale(sx, sy), &mut apm.as_mut());

    let tr = color.r() as u32;
    let tg = color.g() as u32;
    let tb = color.b() as u32;
    let ta = ((color.a() as u32) * 190) / 255;

    let ox = (pixmap.width() as i32 - arrow_sz as i32 - (6.0 * scale).round() as i32).max(0);
    let oy = (pixmap.height() as i32 - arrow_sz as i32) / 2;
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let dst = pixmap.data_mut();
    let src = apm.data();

    for y in 0..arrow_sz as i32 {
        let dy = oy + y;
        if dy < 0 || dy >= ph {
            continue;
        }
        for x in 0..arrow_sz as i32 {
            let dx = ox + x;
            if dx < 0 || dx >= pw {
                continue;
            }
            let si = ((y as u32 * arrow_sz + x as u32) * 4) as usize;
            let sa = (src[si + 3] as u32 * ta) / 255;
            if sa == 0 {
                continue;
            }
            let di = ((dy as u32 * pw as u32 + dx as u32) * 4) as usize;
            let sr = (tr * sa) / 255;
            let sg = (tg * sa) / 255;
            let sb = (tb * sa) / 255;
            let inv = 255 - sa;
            dst[di] = (sr + (dst[di] as u32 * inv) / 255).min(255) as u8;
            dst[di + 1] = (sg + (dst[di + 1] as u32 * inv) / 255).min(255) as u8;
            dst[di + 2] = (sb + (dst[di + 2] as u32 * inv) / 255).min(255) as u8;
            dst[di + 3] = (sa + (dst[di + 3] as u32 * inv) / 255).min(255) as u8;
        }
    }
}


fn draw_back_arrow(pixmap: &mut Pixmap, scale: f32, color: Color, left_pad: f32) {
    let opt = resvg::usvg::Options::default();
    let Ok(tree) = resvg::usvg::Tree::from_data(ARROW_LIST_FOLDER_SVG, &opt) else {
        return;
    };
    let arrow_sz = (11.0 * scale).round().max(8.0) as u32;
    let Some(mut apm) = Pixmap::new(arrow_sz, arrow_sz) else {
        return;
    };
    let svg_sz = tree.size();
    let sx = arrow_sz as f32 / svg_sz.width().max(1.0);
    let sy = arrow_sz as f32 / svg_sz.height().max(1.0);
    resvg::render(&tree, Transform::from_scale(sx, sy), &mut apm.as_mut());

    let tr = color.r() as u32;
    let tg = color.g() as u32;
    let tb = color.b() as u32;
    let ta = ((color.a() as u32) * 210) / 255;

    let ox = (left_pad * scale).round() as i32;
    let oy = (pixmap.height() as i32 - arrow_sz as i32) / 2;
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let dst = pixmap.data_mut();
    let src = apm.data();

    for y in 0..arrow_sz as i32 {
        let dy = oy + y;
        if dy < 0 || dy >= ph {
            continue;
        }
        for x in 0..arrow_sz as i32 {
            let dx = ox + x;
            if dx < 0 || dx >= pw {
                continue;
            }
            // Espejado horizontal: leer de derecha a izquierda
            let src_x = arrow_sz - 1 - x as u32;
            let si = ((y as u32 * arrow_sz + src_x) * 4) as usize;
            let sa = (src[si + 3] as u32 * ta) / 255;
            if sa == 0 {
                continue;
            }
            let di = ((dy as u32 * pw as u32 + dx as u32) * 4) as usize;
            let sr = (tr * sa) / 255;
            let sg = (tg * sa) / 255;
            let sb = (tb * sa) / 255;
            let inv = 255 - sa;
            dst[di] = (sr + (dst[di] as u32 * inv) / 255).min(255) as u8;
            dst[di + 1] = (sg + (dst[di + 1] as u32 * inv) / 255).min(255) as u8;
            dst[di + 2] = (sb + (dst[di + 2] as u32 * inv) / 255).min(255) as u8;
            dst[di + 3] = (sa + (dst[di + 3] as u32 * inv) / 255).min(255) as u8;
        }
    }
}

fn is_thumbnail_item(is_dir: bool, icon_path: Option<&str>, item_path: &str) -> bool {
    if is_dir {
        return false;
    }
    let Some(icon_p) = icon_path else {
        return false;
    };
    let lower_icon = icon_p.to_ascii_lowercase();
    if lower_icon.ends_with(".svg") || lower_icon.ends_with(".svgz") {
        return false;
    }
    if lower_icon.contains("/.cache/thumbnails/") {
        return true;
    }
    let lower_item = item_path.to_ascii_lowercase();
    matches!(
        Path::new(&lower_item).extension().and_then(|e| e.to_str()),
        Some(
            "png"
                | "jpg"
                | "jpeg"
                | "webp"
                | "gif"
                | "bmp"
                | "avif"
                | "tif"
                | "tiff"
                | "jxl"
                | "heic"
                | "heif"
                | "qoi"
        )
    )
}

fn stylize_thumbnail(decoded: &crate::icons::DecodedIcon) -> crate::icons::DecodedIcon {
    let w = decoded.width;
    let h = decoded.height;
    if w < 12 || h < 12 || decoded.rgba_premul.len() != (w as usize) * (h as usize) * 4 {
        return decoded.clone();
    }

    // Detectar el rectángulo real de la foto (respetando fotos panorámicas o verticales)
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    for y in 0..h {
        let row = (y * w) as usize * 4;
        for x in 0..w {
            let a = decoded.rgba_premul[row + (x as usize) * 4 + 3];
            if a > 8 {
                if x < min_x { min_x = x; }
                if y < min_y { min_y = y; }
                if x > max_x { max_x = x; }
                if y > max_y { max_y = y; }
            }
        }
    }
    if min_x >= max_x || min_y >= max_y {
        return decoded.clone();
    }
    let src_w = (max_x - min_x + 1) as f32;
    let src_h = (max_y - min_y + 1) as f32;
    if src_w < 8.0 || src_h < 8.0 {
        return decoded.clone();
    }

    let min_dim = w.min(h) as f32;
    let pad = (min_dim * 0.075).clamp(2.5, 6.0);
    let avail_w = (w as f32 - pad * 2.0).max(4.0);
    let avail_h = (h as f32 - pad * 2.0).max(4.0);
    let fit = (avail_w / src_w).min(avail_h / src_h).min(1.0);
    let dst_w = (src_w * fit).max(4.0);
    let dst_h = (src_h * fit).max(4.0);
    let dst_x = (w as f32 - dst_w) * 0.5;
    let dst_y = (h as f32 - dst_h) * 0.5;
    let radius = (dst_w.min(dst_h) * 0.14).clamp(2.5, 7.5);

    let Some(src_ref) = PixmapRef::from_bytes(&decoded.rgba_premul, w, h) else {
        return decoded.clone();
    };
    let Some(mut img_pm) = Pixmap::new(w, h) else {
        return decoded.clone();
    };
    let paint = PixmapPaint {
        opacity: 1.0,
        blend_mode: BlendMode::SourceOver,
        quality: FilterQuality::Bilinear,
    };
    let transform = Transform::from_translate(-(min_x as f32), -(min_y as f32))
        .post_scale(fit, fit)
        .post_translate(dst_x, dst_y);
    img_pm.draw_pixmap(0, 0, src_ref, &paint, transform, None);

    // Máscara SDF con esquinas redondeadas y antialiasing subpíxel en los 4 bordes
    let cx = dst_x + dst_w * 0.5;
    let cy = dst_y + dst_h * 0.5;
    let hx = dst_w * 0.5;
    let hy = dst_h * 0.5;
    let data = img_pm.data_mut();
    for y in 0..h {
        let py = y as f32 + 0.5;
        let qy = (py - cy).abs() - (hy - radius);
        let row = (y * w) as usize * 4;
        for x in 0..w {
            let px = x as f32 + 0.5;
            let qx = (px - cx).abs() - (hx - radius);
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            let inside = qx.max(qy).min(0.0);
            let dist = outside + inside - radius;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov < 0.999 {
                let idx = row + (x as usize) * 4;
                if cov <= 0.001 {
                    data[idx] = 0;
                    data[idx + 1] = 0;
                    data[idx + 2] = 0;
                    data[idx + 3] = 0;
                } else {
                    data[idx] = (data[idx] as f32 * cov).round() as u8;
                    data[idx + 1] = (data[idx + 1] as f32 * cov).round() as u8;
                    data[idx + 2] = (data[idx + 2] as f32 * cov).round() as u8;
                    data[idx + 3] = (data[idx + 3] as f32 * cov).round() as u8;
                }
            }
        }
    }

    // Sombra suave multicapa estilo macOS debajo de la miniatura redondeada
    let Some(mut out_pm) = Pixmap::new(w, h) else {
        return decoded.clone();
    };
    let s_factor = (min_dim / 64.0).clamp(0.45, 1.5);
    for &(expand, dy, alpha) in &[(2.4_f32, 1.8_f32, 14_u8), (1.3, 1.1, 22), (0.4, 0.6, 28)] {
        let e = expand * s_factor;
        let oy = dy * s_factor;
        if let Some(path) = rounded_rect_path(
            dst_x - e,
            dst_y + oy - e * 0.45,
            dst_w + e * 2.0,
            dst_h + e * 2.0,
            radius + e,
        ) {
            let mut sp = Paint { anti_alias: true, ..Default::default() };
            sp.set_color_rgba8(0, 0, 0, alpha);
            out_pm.fill_path(&path, &sp, FillRule::Winding, Transform::identity(), None);
        }
    }

    out_pm.draw_pixmap(0, 0, img_pm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);

    crate::icons::DecodedIcon {
        width: w,
        height: h,
        rgba_premul: out_pm.take(),
    }
}

fn draw_pill_shadow(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, scale: f32) {
    let base_r = (h * 0.5).min(w * 0.5);
    for &(expand, dy, alpha) in &[(2.4_f32, 1.8_f32, 14_u8), (1.3, 1.1, 22), (0.4, 0.6, 26)] {
        let e = expand * scale;
        let oy = dy * scale;
        if let Some(path) = rounded_rect_path(
            x - e,
            y + oy - e * 0.45,
            w + e * 2.0,
            h + e * 2.0,
            base_r + e,
        ) {
            let mut sp = Paint { anti_alias: true, ..Default::default() };
            sp.set_color_rgba8(0, 0, 0, alpha);
            pixmap.fill_path(&path, &sp, FillRule::Winding, Transform::identity(), None);
        }
    }
}

fn draw_circle_shadow(pixmap: &mut Pixmap, cx: f32, cy: f32, r: f32, scale: f32) {
    for &(expand, dy, alpha) in &[(2.4_f32, 1.8_f32, 14_u8), (1.3, 1.1, 22), (0.4, 0.6, 26)] {
        if let Some(circle) = PathBuilder::from_circle(cx, cy + dy * scale, r + expand * scale) {
            let mut sp = Paint { anti_alias: true, ..Default::default() };
            sp.set_color_rgba8(0, 0, 0, alpha);
            pixmap.fill_path(&circle, &sp, FillRule::Winding, Transform::identity(), None);
        }
    }
}

fn alloc_pixmap(w: u32, h: u32) -> Option<Pixmap> {
    let w = w.clamp(1, 8192);
    let h = h.clamp(1, 8192);
    let pm = Pixmap::new(w, h);
    if pm.is_none() {
        tracing::warn!(w, h, "No se pudo asignar Pixmap para stack");
    }
    pm
}
