use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use cosmic_text::{Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight};
use dock_core::preview::{PreviewLayout, PreviewThumbnail};
use wgpu::util::DeviceExt;

const PREVIEW_SHADER: &str = r#"
struct PreviewUniforms {
    rect: vec4<f32>,
    resolution: vec2<f32>,
    opacity: f32,
    _pad: f32,
};

@group(0) @binding(0) var<uniform> u: PreviewUniforms;
@group(0) @binding(1) var preview_tex: texture_2d<f32>;
@group(0) @binding(2) var preview_samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[idx];
    let px = u.rect.xy + c * u.rect.zw;
    let ndc = vec2<f32>(
        (px.x / u.resolution.x) * 2.0 - 1.0,
        1.0 - (px.y / u.resolution.y) * 2.0,
    );
    var out: VsOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = c;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let col = textureSample(preview_tex, preview_samp, in.uv);
    return col * u.opacity;
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PreviewUniforms {
    rect: [f32; 4],
    resolution: [f32; 2],
    opacity: f32,
    _pad: f32,
}

pub struct PreviewPipeline {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buffer: wgpu::Buffer,
    texture: Option<wgpu::Texture>,
    tex_size: (u32, u32),
    bind_group: Option<wgpu::BindGroup>,
    visible: bool,
}

impl PreviewPipeline {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("preview-shader"),
            source: wgpu::ShaderSource::Wgsl(PREVIEW_SHADER.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("preview-bgl"),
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

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("preview-pl"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("preview-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("preview-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("preview-uniforms"),
            contents: bytemuck::bytes_of(&PreviewUniforms {
                rect: [0.0; 4],
                resolution: [1.0, 1.0],
                opacity: 1.0,
                _pad: 0.0,
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        Self {
            pipeline,
            bind_group_layout,
            sampler,
            uniform_buffer,
            texture: None,
            tex_size: (0, 0),
            bind_group: None,
            visible: false,
        }
    }

    pub fn clear(&mut self) {
        self.visible = false;
        self.bind_group = None;
        self.texture = None;
        self.tex_size = (0, 0);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        res: [f32; 2],
        scale: f32,
        glass: crate::GlassStyle,
        layout: &PreviewLayout,
        thumbnails: &HashMap<u64, PreviewThumbnail>,
        hover: (Option<usize>, Option<usize>),
        font_system: &mut FontSystem,
        swash_cache: &mut SwashCache,
    ) {
        let [bx, by, bw, bh] = layout.box_rect;
        let tex_w = (bw * scale).ceil().max(2.0) as u32;
        let tex_h = (bh * scale).ceil().max(2.0) as u32;

        let pixels = rasterize_preview(
            layout,
            thumbnails,
            tex_w,
            tex_h,
            scale,
            glass,
            hover.0,
            hover.1,
            font_system,
            swash_cache,
        );

        let tex_size = wgpu::Extent3d {
            width: tex_w,
            height: tex_h,
            depth_or_array_layers: 1,
        };
        let needs_realloc = self.tex_size != (tex_w, tex_h)
            || self.texture.is_none()
            || self.bind_group.is_none();

        if needs_realloc {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("preview-tex"),
                size: tex_size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("preview-bg"),
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform_buffer.as_entire_binding(),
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
            self.texture = Some(texture);
            self.bind_group = Some(bind_group);
            self.tex_size = (tex_w, tex_h);
        }

        if let Some(ref texture) = self.texture {
            queue.write_texture(
                wgpu::ImageCopyTexture {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &pixels,
                wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * tex_w),
                    rows_per_image: Some(tex_h),
                },
                tex_size,
            );
        }

        let uniforms = PreviewUniforms {
            rect: [bx * scale, by * scale, bw * scale, bh * scale],
            resolution: res,
            opacity: 1.0,
            _pad: 0.0,
        };
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
        self.visible = true;
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if !self.visible {
            return;
        }
        if let Some(ref bg) = self.bind_group {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..6, 0..1);
        }
    }
}

pub(crate) fn blend_premul(dst: &mut [u8], r: u8, g: u8, b: u8, a: u8) {
    if a == 0 {
        return;
    }
    let sa = a as f32 / 255.0;
    let inv = 1.0 - sa;
    let sr = r as f32 * sa;
    let sg = g as f32 * sa;
    let sb = b as f32 * sa;
    dst[0] = (sr + dst[0] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[1] = (sg + dst[1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[2] = (sb + dst[2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[3] = (a as f32 + dst[3] as f32 * inv).round().clamp(0.0, 255.0) as u8;
}

pub(crate) fn blend_premul_pixel(dst: &mut [u8], sr: f32, sg: f32, sb: f32, sa: f32) {
    if sa <= 0.0 {
        return;
    }
    let inv = 1.0 - (sa / 255.0);
    dst[0] = (sr + dst[0] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[1] = (sg + dst[1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[2] = (sb + dst[2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[3] = (sa + dst[3] as f32 * inv).round().clamp(0.0, 255.0) as u8;
}

pub(crate) fn fill_rounded_rect(
    buf: &mut [u8],
    w: u32,
    h: u32,
    rect: [f32; 4],
    radius: f32,
    fill: [u8; 4],
    border: Option<([u8; 4], f32)>,
) {
    let [rx, ry, rw, rh] = rect;
    let x0 = rx.floor().max(0.0) as u32;
    let y0 = ry.floor().max(0.0) as u32;
    let x1 = (rx + rw).ceil().min(w as f32) as u32;
    let y1 = (ry + rh).ceil().min(h as f32) as u32;
    let cx = rx + rw * 0.5;
    let cy = ry + rh * 0.5;
    let hx = (rw * 0.5 - radius).max(0.0);
    let hy = (rh * 0.5 - radius).max(0.0);

    for py in y0..y1 {
        for px in x0..x1 {
            let dx = (px as f32 + 0.5 - cx).abs() - hx;
            let dy = (py as f32 + 0.5 - cy).abs() - hy;
            let dist = (dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0)) - radius;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let idx = ((py * w + px) * 4) as usize;
            let fa = (fill[3] as f32 * cov).round() as u8;
            blend_premul(&mut buf[idx..idx + 4], fill[0], fill[1], fill[2], fa);

            if let Some((bc, bw)) = border {
                let inner = (0.5 - (dist + bw)).clamp(0.0, 1.0);
                let ring = (cov - inner).clamp(0.0, 1.0);
                if ring > 0.0 {
                    let ba = (bc[3] as f32 * ring).round() as u8;
                    blend_premul(&mut buf[idx..idx + 4], bc[0], bc[1], bc[2], ba);
                }
            }
        }
    }
}

fn blit_thumbnail_rounded(
    buf: &mut [u8],
    w: u32,
    h: u32,
    rect: [f32; 4],
    radius: f32,
    thumb: &PreviewThumbnail,
) {
    if thumb.width == 0 || thumb.height == 0 {
        return;
    }
    let [rx, ry, rw, rh] = rect;
    let scale_fit = (rw / thumb.width as f32).min(rh / thumb.height as f32);
    let draw_w = (thumb.width as f32 * scale_fit).max(1.0);
    let draw_h = (thumb.height as f32 * scale_fit).max(1.0);
    let ox = rx + (rw - draw_w) * 0.5;
    let oy = ry + (rh - draw_h) * 0.5;

    let x0 = ox.floor().max(rx.floor()).max(0.0) as u32;
    let y0 = oy.floor().max(ry.floor()).max(0.0) as u32;
    let x1 = (ox + draw_w).ceil().min((rx + rw).ceil()).min(w as f32) as u32;
    let y1 = (oy + draw_h).ceil().min((ry + rh).ceil()).min(h as f32) as u32;

    let cx = ox + draw_w * 0.5;
    let cy = oy + draw_h * 0.5;
    let r = radius.min(draw_w * 0.5).min(draw_h * 0.5);
    let hx = (draw_w * 0.5 - r).max(0.0);
    let hy = (draw_h * 0.5 - r).max(0.0);

    let tw = thumb.width as f32;
    let th = thumb.height as f32;

    for py in y0..y1 {
        let v = ((py as f32 + 0.5 - oy) / draw_h).clamp(0.0, 1.0);
        let sy = (v * (th - 1.0)).clamp(0.0, th - 1.0);
        let sy0 = sy.floor() as u32;
        let sy1 = (sy0 + 1).min(thumb.height - 1);
        let fy = sy - sy0 as f32;

        for px in x0..x1 {
            let dx = (px as f32 + 0.5 - cx).abs() - hx;
            let dy = (py as f32 + 0.5 - cy).abs() - hy;
            let dist = (dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0)) - r;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }

            let u = ((px as f32 + 0.5 - ox) / draw_w).clamp(0.0, 1.0);
            let sx = (u * (tw - 1.0)).clamp(0.0, tw - 1.0);
            let sx0 = sx.floor() as u32;
            let sx1 = (sx0 + 1).min(thumb.width - 1);
            let fx = sx - sx0 as f32;

            let i00 = ((sy0 * thumb.width + sx0) * 4) as usize;
            let i10 = ((sy0 * thumb.width + sx1) * 4) as usize;
            let i01 = ((sy1 * thumb.width + sx0) * 4) as usize;
            let i11 = ((sy1 * thumb.width + sx1) * 4) as usize;

            let mut c = [0.0f32; 4];
            for ch in 0..4 {
                let top = thumb.rgba_premul[i00 + ch] as f32 * (1.0 - fx)
                    + thumb.rgba_premul[i10 + ch] as f32 * fx;
                let bot = thumb.rgba_premul[i01 + ch] as f32 * (1.0 - fx)
                    + thumb.rgba_premul[i11 + ch] as f32 * fx;
                c[ch] = (top * (1.0 - fy) + bot * fy) * cov;
            }

            let idx = ((py * w + px) * 4) as usize;
            blend_premul_pixel(&mut buf[idx..idx + 4], c[0], c[1], c[2], c[3]);
        }
    }
}

pub(crate) fn fill_circle(buf: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, r: f32, color: [u8; 4]) {
    let x0 = (cx - r - 1.0).floor().max(0.0) as u32;
    let y0 = (cy - r - 1.0).floor().max(0.0) as u32;
    let x1 = (cx + r + 1.0).ceil().min(w as f32) as u32;
    let y1 = (cy + r + 1.0).ceil().min(h as f32) as u32;
    for py in y0..y1 {
        for px in x0..x1 {
            let dist = (px as f32 + 0.5 - cx).hypot(py as f32 + 0.5 - cy) - r;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let idx = ((py * w + px) * 4) as usize;
            let a = (color[3] as f32 * cov).round() as u8;
            blend_premul(&mut buf[idx..idx + 4], color[0], color[1], color[2], a);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_text(
    buf: &mut [u8],
    w: u32,
    h: u32,
    text: &str,
    pos: (f32, f32),
    max_size: (f32, f32),
    font_px: f32,
    weight: Weight,
    color: Color,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
) {
    let mut buffer = Buffer::new(font_system, Metrics::new(font_px, font_px * 1.25));
    buffer.set_size(font_system, Some(max_size.0), Some(max_size.1));
    let attrs = Attrs::new().family(Family::SansSerif).weight(weight);
    buffer.set_text(font_system, text, attrs, Shaping::Advanced);
    buffer.shape_until_scroll(font_system, false);

    let ox = pos.0.round() as i32;
    let oy = pos.1.round() as i32;
    let max_x = (ox + max_size.0.ceil() as i32).min(w as i32);
    let max_y = (oy + max_size.1.ceil() as i32).min(h as i32);

    buffer.draw(font_system, swash_cache, color, |gx, gy, _gw, _gh, c| {
        let px = ox + gx;
        let py = oy + gy;
        if px < 0 || py < 0 || px >= max_x || py >= max_y {
            return;
        }
        let idx = ((py as u32 * w + px as u32) * 4) as usize;
        blend_premul(&mut buf[idx..idx + 4], c.r(), c.g(), c.b(), c.a());
    });
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PreviewPalette {
    pub(crate) bg: [u8; 4],
    pub(crate) border: [u8; 4],
    pub(crate) card_bg: [u8; 4],
    pub(crate) card_hover: [u8; 4],
    pub(crate) thumb_bg: [u8; 4],
    pub(crate) card_border: [u8; 4],
    pub(crate) card_active_border: [u8; 4],
    pub(crate) close_bg_idle: [u8; 4],
    pub(crate) close_bg_hover: [u8; 4],
    pub(crate) fg: Color,
    pub(crate) sub_fg: Color,
}

impl PreviewPalette {
    fn channel_u8(v: f32) -> u8 {
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    }

    pub(crate) fn from_glass(glass: crate::GlassStyle) -> Self {
        let is_dark = glass.is_dark.clamp(0.0, 1.0);
        let auto_r = 0.95 + (0.10 - 0.95) * is_dark;
        let auto_g = 0.97 + (0.11 - 0.97) * is_dark;
        let auto_b = 1.00 + (0.14 - 1.00) * is_dark;

        let tint_a = glass.custom_tint[3].clamp(0.0, 1.0);
        let base_r = auto_r + (glass.custom_tint[0].clamp(0.0, 1.0) - auto_r) * tint_a;
        let base_g = auto_g + (glass.custom_tint[1].clamp(0.0, 1.0) - auto_g) * tint_a;
        let base_b = auto_b + (glass.custom_tint[2].clamp(0.0, 1.0) - auto_b) * tint_a;
        let base_alpha = glass.opacity.clamp(0.0, 1.0);

        let bg = [
            Self::channel_u8(base_r),
            Self::channel_u8(base_g),
            Self::channel_u8(base_b),
            Self::channel_u8(base_alpha),
        ];

        let border_strength = glass.border_strength.clamp(0.0, 2.0);
        let outer_border_a = ((0.55 + (0.22 - 0.55) * is_dark) * border_strength).clamp(0.0, 1.0);
        let border = [255, 255, 255, Self::channel_u8(outer_border_a)];

        let effective_dark = if tint_a > 0.5 {
            (0.2126 * base_r + 0.7152 * base_g + 0.0722 * base_b) < 0.55
        } else {
            is_dark >= 0.5
        };

        if effective_dark {
            Self {
                bg,
                border,
                card_bg: [255, 255, 255, 20],
                card_hover: [255, 255, 255, 42],
                thumb_bg: [12, 14, 22, 68],
                card_border: [
                    255,
                    255,
                    255,
                    Self::channel_u8((0.14 * border_strength).clamp(0.0, 0.45)),
                ],
                card_active_border: [137, 180, 250, 220],
                close_bg_idle: [255, 255, 255, 38],
                close_bg_hover: [243, 139, 168, 235],
                fg: Color::rgba(236, 240, 250, 255),
                sub_fg: Color::rgba(198, 206, 224, 220),
            }
        } else {
            Self {
                bg,
                border,
                card_bg: [255, 255, 255, 64],
                card_hover: [255, 255, 255, 118],
                thumb_bg: [30, 34, 48, 32],
                card_border: [
                    30,
                    34,
                    48,
                    Self::channel_u8((0.12 * border_strength).clamp(0.0, 0.40)),
                ],
                card_active_border: [30, 102, 245, 215],
                close_bg_idle: [30, 34, 48, 36],
                close_bg_hover: [243, 139, 168, 235],
                fg: Color::rgba(24, 28, 40, 255),
                sub_fg: Color::rgba(74, 80, 98, 225),
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn rasterize_preview(
    layout: &PreviewLayout,
    thumbnails: &HashMap<u64, PreviewThumbnail>,
    tex_w: u32,
    tex_h: u32,
    scale: f32,
    glass: crate::GlassStyle,
    hovered_card: Option<usize>,
    hovered_close: Option<usize>,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
) -> Vec<u8> {
    let mut buf = vec![0u8; (tex_w * tex_h * 4) as usize];
    let [bx, by, _, _] = layout.box_rect;
    let palette = PreviewPalette::from_glass(glass);

    fill_rounded_rect(
        &mut buf,
        tex_w,
        tex_h,
        [0.5, 0.5, tex_w as f32 - 1.0, tex_h as f32 - 1.0],
        14.0 * scale,
        palette.bg,
        (palette.border[3] > 0).then_some((palette.border, 1.2 * scale)),
    );

    for (i, card) in layout.cards.iter().enumerate() {
        let rx = (card.rect[0] - bx) * scale;
        let ry = (card.rect[1] - by) * scale;
        let rw = card.rect[2] * scale;
        let rh = card.rect[3] * scale;

        let is_hovered = hovered_card == Some(i) || hovered_close == Some(i);
        let fill = if is_hovered {
            palette.card_hover
        } else {
            palette.card_bg
        };
        let c_border = if card.active {
            Some((palette.card_active_border, 1.5 * scale))
        } else if palette.card_border[3] > 0 {
            Some((palette.card_border, 1.0 * scale))
        } else {
            None
        };

        fill_rounded_rect(&mut buf, tex_w, tex_h, [rx, ry, rw, rh], 9.0 * scale, fill, c_border);

        // Indicador de estado en cabecera
        let dot_color = if card.active {
            [137, 180, 250, 255]
        } else if card.minimized {
            [147, 153, 178, 170]
        } else {
            [166, 227, 161, 220]
        };
        fill_circle(
            &mut buf,
            tex_w,
            tex_h,
            rx + 12.0 * scale,
            ry + 15.0 * scale,
            3.5 * scale,
            dot_color,
        );

        // Botón cerrar ×
        let close_x = (card.close_rect[0] - bx) * scale;
        let close_y = (card.close_rect[1] - by) * scale;
        let close_s = card.close_rect[2] * scale;
        let close_bg = if hovered_close == Some(i) {
            palette.close_bg_hover
        } else {
            palette.close_bg_idle
        };
        fill_circle(
            &mut buf,
            tex_w,
            tex_h,
            close_x + close_s * 0.5,
            close_y + close_s * 0.5,
            close_s * 0.5,
            close_bg,
        );
        let x_color = if hovered_close == Some(i) {
            Color::rgba(30, 30, 46, 255)
        } else {
            palette.fg
        };
        draw_text(
            &mut buf,
            tex_w,
            tex_h,
            "×",
            (close_x + 4.5 * scale, close_y + 0.5 * scale),
            (close_s, close_s),
            13.0 * scale,
            Weight::BOLD,
            x_color,
            font_system,
            swash_cache,
        );

        // Título en una línea
        let title = if card.title.trim().is_empty() {
            layout.app_name.as_str()
        } else {
            card.title.as_str()
        };
        draw_text(
            &mut buf,
            tex_w,
            tex_h,
            title,
            (rx + 22.0 * scale, ry + 7.5 * scale),
            (rw - close_s - 32.0 * scale, 18.0 * scale),
            11.5 * scale,
            if card.active { Weight::SEMIBOLD } else { Weight::NORMAL },
            palette.fg,
            font_system,
            swash_cache,
        );

        // Recuadro de miniatura
        let tx = (card.thumb_rect[0] - bx) * scale;
        let ty = (card.thumb_rect[1] - by) * scale;
        let tw = card.thumb_rect[2] * scale;
        let th = card.thumb_rect[3] * scale;
        fill_rounded_rect(
            &mut buf,
            tex_w,
            tex_h,
            [tx, ty, tw, th],
            6.0 * scale,
            palette.thumb_bg,
            (palette.card_border[3] > 0).then_some((palette.card_border, 0.8 * scale)),
        );

        if let Some(thumb) = thumbnails.get(&card.window_id) {
            blit_thumbnail_rounded(&mut buf, tex_w, tex_h, [tx, ty, tw, th], 6.0 * scale, thumb);
        } else {
            let placeholder = if card.minimized {
                "Minimizada"
            } else {
                "Sin vista previa"
            };
            draw_text(
                &mut buf,
                tex_w,
                tex_h,
                placeholder,
                (tx + 10.0 * scale, ty + th * 0.5 - 8.0 * scale),
                (tw - 20.0 * scale, 20.0 * scale),
                11.0 * scale,
                Weight::NORMAL,
                palette.sub_fg,
                font_system,
                swash_cache,
            );
        }
    }

    buf
}

#[cfg(test)]
mod preview_palette_tests {
    use super::*;
    use crate::GlassStyle;

    #[test]
    fn palette_matches_dock_pill_rgb_and_opacity_for_dark_light_and_custom() {
        let dark = PreviewPalette::from_glass(GlassStyle {
            is_dark: 1.0,
            opacity: 0.50,
            border_strength: 1.0,
            custom_tint: [0.0, 0.0, 0.0, 0.0],
        });
        assert_eq!(dark.bg, [26, 28, 36, 128]);
        assert!(dark.border[3] > 0);
        assert!(dark.card_bg[3] < 64);

        let light = PreviewPalette::from_glass(GlassStyle {
            is_dark: 0.0,
            opacity: 0.35,
            border_strength: 1.0,
            custom_tint: [0.0, 0.0, 0.0, 0.0],
        });
        assert_eq!(light.bg, [242, 247, 255, 89]);
        assert!(light.border[3] > dark.border[3]);

        let custom = PreviewPalette::from_glass(GlassStyle {
            is_dark: 1.0,
            opacity: 0.60,
            border_strength: 0.0,
            custom_tint: [0.2, 0.4, 0.8, 1.0],
        });
        assert_eq!(custom.bg, [51, 102, 204, 153]);
        assert_eq!(custom.border[3], 0);
        assert_eq!(custom.card_border[3], 0);
    }
}
