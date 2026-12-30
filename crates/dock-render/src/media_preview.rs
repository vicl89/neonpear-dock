use bytemuck::{Pod, Zeroable};
use cosmic_text::{Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight};
use dock_core::media::{
    format_duration_us, format_remaining_us, LoopStatus, MediaArtwork, MediaPreviewHit,
    MediaPreviewLayout, MprisPlayerState, PlaybackStatus, MEDIA_ART_RADIUS, MEDIA_CORNER_RADIUS,
};
use wgpu::util::DeviceExt;

use crate::preview::{
    blend_premul, blend_premul_pixel, draw_text, fill_circle, fill_rounded_rect, PreviewPalette,
};

const MEDIA_PREVIEW_SHADER: &str = r#"
struct MediaUniforms {
    rect: vec4<f32>,
    resolution: vec2<f32>,
    opacity: f32,
    _pad: f32,
};

@group(0) @binding(0) var<uniform> u: MediaUniforms;
@group(0) @binding(1) var media_tex: texture_2d<f32>;
@group(0) @binding(2) var media_samp: sampler;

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
    let col = textureSample(media_tex, media_samp, in.uv);
    return col * u.opacity;
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MediaUniforms {
    rect: [f32; 4],
    resolution: [f32; 2],
    opacity: f32,
    _pad: f32,
}

pub struct MediaPreviewPipeline {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buffer: wgpu::Buffer,
    texture: Option<wgpu::Texture>,
    tex_size: (u32, u32),
    bind_group: Option<wgpu::BindGroup>,
    visible: bool,
}

impl MediaPreviewPipeline {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("media-preview-shader"),
            source: wgpu::ShaderSource::Wgsl(MEDIA_PREVIEW_SHADER.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("media-preview-bgl"),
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
            label: Some("media-preview-pl"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("media-preview-pipeline"),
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
            label: Some("media-preview-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("media-preview-uniforms"),
            contents: bytemuck::bytes_of(&MediaUniforms {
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
        layout: &MediaPreviewLayout,
        player: &MprisPlayerState,
        app_name: &str,
        position_us: i64,
        artwork: Option<&MediaArtwork>,
        hovered: Option<MediaPreviewHit>,
        font_system: &mut FontSystem,
        swash_cache: &mut SwashCache,
    ) {
        let [bx, by, bw, bh] = layout.box_rect;
        let tex_w = (bw * scale).ceil().max(2.0) as u32;
        let tex_h = (bh * scale).ceil().max(2.0) as u32;

        let pixels = rasterize_media_preview(
            layout,
            player,
            app_name,
            position_us,
            artwork,
            hovered,
            tex_w,
            tex_h,
            scale,
            glass,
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
                label: Some("media-preview-tex"),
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
                label: Some("media-preview-bg"),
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

        let uniforms = MediaUniforms {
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

fn color_rgba(c: Color, alpha_scale: f32) -> [u8; 4] {
    let a = (f32::from(c.a()) * alpha_scale.clamp(0.0, 1.0))
        .round()
        .clamp(0.0, 255.0) as u8;
    [c.r(), c.g(), c.b(), a]
}

fn measure_text_width(
    text: &str,
    font_px: f32,
    weight: Weight,
    font_system: &mut FontSystem,
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let mut buffer = Buffer::new(font_system, Metrics::new(font_px, font_px * 1.25));
    buffer.set_size(font_system, Some(4096.0), Some(font_px * 2.0));
    let attrs = Attrs::new().family(Family::SansSerif).weight(weight);
    buffer.set_text(font_system, text, attrs, Shaping::Advanced);
    buffer.shape_until_scroll(font_system, false);
    buffer
        .layout_runs()
        .next()
        .map_or(0.0, |run| run.line_w)
}

fn truncate_with_ellipsis(
    text: &str,
    max_w: f32,
    font_px: f32,
    weight: Weight,
    font_system: &mut FontSystem,
) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || max_w <= 4.0 {
        return String::new();
    }
    if measure_text_width(trimmed, font_px, weight, font_system) <= max_w {
        return trimmed.to_string();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        if measure_text_width(&candidate, font_px, weight, font_system) <= max_w {
            lo = mid;
        } else {
            hi = mid.saturating_sub(1);
        }
    }
    if lo == 0 {
        "…".to_string()
    } else {
        let mut out: String = chars[..lo].iter().collect();
        while out.ends_with(char::is_whitespace) {
            out.pop();
        }
        out.push('…');
        out
    }
}

/// Dibuja la portada recortada en cuadrado (*cover*) con esquinas redondeadas antialias.
fn blit_artwork_cover_rounded(
    buf: &mut [u8],
    w: u32,
    h: u32,
    rect: [f32; 4],
    radius: f32,
    art: &MediaArtwork,
) {
    if art.width == 0 || art.height == 0 {
        return;
    }
    let expected = (art.width as usize)
        .saturating_mul(art.height as usize)
        .saturating_mul(4);
    if art.rgba_premul.len() < expected {
        return;
    }

    let [rx, ry, rw, rh] = rect;
    let x0 = rx.floor().max(0.0) as u32;
    let y0 = ry.floor().max(0.0) as u32;
    let x1 = (rx + rw).ceil().min(w as f32) as u32;
    let y1 = (ry + rh).ceil().min(h as f32) as u32;

    let cx = rx + rw * 0.5;
    let cy = ry + rh * 0.5;
    let r = radius.min(rw * 0.5).min(rh * 0.5);
    let hx = (rw * 0.5 - r).max(0.0);
    let hy = (rh * 0.5 - r).max(0.0);

    let aw = art.width as f32;
    let ah = art.height as f32;
    let src_side = aw.min(ah);
    let src_ox = (aw - src_side) * 0.5;
    let src_oy = (ah - src_side) * 0.5;

    for py in y0..y1 {
        let v = ((py as f32 + 0.5 - ry) / rh.max(1.0)).clamp(0.0, 1.0);
        let sy = (src_oy + v * (src_side - 1.0)).clamp(0.0, ah - 1.0);
        let sy0 = sy.floor() as u32;
        let sy1 = (sy0 + 1).min(art.height - 1);
        let fy = sy - sy0 as f32;

        for px in x0..x1 {
            let dx = (px as f32 + 0.5 - cx).abs() - hx;
            let dy = (py as f32 + 0.5 - cy).abs() - hy;
            let dist = (dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0)) - r;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }

            let u = ((px as f32 + 0.5 - rx) / rw.max(1.0)).clamp(0.0, 1.0);
            let sx = (src_ox + u * (src_side - 1.0)).clamp(0.0, aw - 1.0);
            let sx0 = sx.floor() as u32;
            let sx1 = (sx0 + 1).min(art.width - 1);
            let fx = sx - sx0 as f32;

            let i00 = ((sy0 * art.width + sx0) * 4) as usize;
            let i10 = ((sy0 * art.width + sx1) * 4) as usize;
            let i01 = ((sy1 * art.width + sx0) * 4) as usize;
            let i11 = ((sy1 * art.width + sx1) * 4) as usize;

            let mut c = [0.0f32; 4];
            for ch in 0..4 {
                let top = f32::from(art.rgba_premul[i00 + ch]) * (1.0 - fx)
                    + f32::from(art.rgba_premul[i10 + ch]) * fx;
                let bot = f32::from(art.rgba_premul[i01 + ch]) * (1.0 - fx)
                    + f32::from(art.rgba_premul[i11 + ch]) * fx;
                c[ch] = (top * (1.0 - fy) + bot * fy) * cov;
            }

            let idx = ((py * w + px) * 4) as usize;
            blend_premul_pixel(&mut buf[idx..idx + 4], c[0], c[1], c[2], c[3]);
        }
    }
}

fn dist_segment(px: f32, py: f32, a: [f32; 2], b: [f32; 2]) -> f32 {
    let vx = b[0] - a[0];
    let vy = b[1] - a[1];
    let wx = px - a[0];
    let wy = py - a[1];
    let len_sq = vx * vx + vy * vy;
    let t = if len_sq > 1e-6 {
        ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = px - (a[0] + vx * t);
    let dy = py - (a[1] + vy * t);
    dx.hypot(dy)
}

fn stroke_segment(
    buf: &mut [u8],
    w: u32,
    h: u32,
    a: [f32; 2],
    b: [f32; 2],
    half_width: f32,
    color: [u8; 4],
) {
    let pad = half_width + 1.5;
    let x0 = (a[0].min(b[0]) - pad).floor().max(0.0) as u32;
    let y0 = (a[1].min(b[1]) - pad).floor().max(0.0) as u32;
    let x1 = (a[0].max(b[0]) + pad).ceil().min(w as f32) as u32;
    let y1 = (a[1].max(b[1]) + pad).ceil().min(h as f32) as u32;
    for py in y0..y1 {
        for px in x0..x1 {
            let d = dist_segment(px as f32 + 0.5, py as f32 + 0.5, a, b) - half_width;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let idx = ((py * w + px) * 4) as usize;
            let alpha = (f32::from(color[3]) * cov).round() as u8;
            blend_premul(&mut buf[idx..idx + 4], color[0], color[1], color[2], alpha);
        }
    }
}

fn fill_triangle(
    buf: &mut [u8],
    w: u32,
    h: u32,
    v0: [f32; 2],
    v1: [f32; 2],
    v2: [f32; 2],
    color: [u8; 4],
) {
    let x0 = (v0[0].min(v1[0]).min(v2[0]) - 1.5).floor().max(0.0) as u32;
    let y0 = (v0[1].min(v1[1]).min(v2[1]) - 1.5).floor().max(0.0) as u32;
    let x1 = (v0[0].max(v1[0]).max(v2[0]) + 1.5).ceil().min(w as f32) as u32;
    let y1 = (v0[1].max(v1[1]).max(v2[1]) + 1.5).ceil().min(h as f32) as u32;

    let edge = |a: [f32; 2], b: [f32; 2], p: [f32; 2]| -> f32 {
        (p[0] - a[0]) * (b[1] - a[1]) - (p[1] - a[1]) * (b[0] - a[0])
    };
    let area = edge(v0, v1, v2);
    if area.abs() < 1e-4 {
        return;
    }
    let sign = area.signum();

    for py in y0..y1 {
        for px in x0..x1 {
            let p = [px as f32 + 0.5, py as f32 + 0.5];
            let e0 = edge(v0, v1, p) * sign;
            let e1 = edge(v1, v2, p) * sign;
            let e2 = edge(v2, v0, p) * sign;
            let inside = e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0;
            let d = dist_segment(p[0], p[1], v0, v1)
                .min(dist_segment(p[0], p[1], v1, v2))
                .min(dist_segment(p[0], p[1], v2, v0));
            let signed_d = if inside { -d } else { d };
            let cov = (0.5 - signed_d).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let idx = ((py * w + px) * 4) as usize;
            let alpha = (f32::from(color[3]) * cov).round() as u8;
            blend_premul(&mut buf[idx..idx + 4], color[0], color[1], color[2], alpha);
        }
    }
}

fn draw_music_note_placeholder(buf: &mut [u8], w: u32, h: u32, rect: [f32; 4], color: [u8; 4]) {
    let [rx, ry, rw, rh] = rect;
    let cx = rx + rw * 0.5;
    let cy = ry + rh * 0.5;
    let u = rw.min(rh) / 72.0;

    // Dos cabezas de corchea + mástiles + barra superior
    let head1 = [cx - 10.0 * u, cy + 12.0 * u];
    let head2 = [cx + 9.0 * u, cy + 8.5 * u];
    let r = 5.2 * u;
    fill_circle(buf, w, h, head1[0], head1[1], r, color);
    fill_circle(buf, w, h, head2[0], head2[1], r, color);

    let stem_w = 1.6 * u;
    let top1 = [head1[0] + r - stem_w, cy - 12.0 * u];
    let top2 = [head2[0] + r - stem_w, cy - 15.5 * u];
    stroke_segment(buf, w, h, [top1[0], head1[1]], top1, stem_w, color);
    stroke_segment(buf, w, h, [top2[0], head2[1]], top2, stem_w, color);
    stroke_segment(buf, w, h, top1, top2, 2.6 * u, color);
}

fn draw_play_icon(buf: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, scale: f32, color: [u8; 4]) {
    let ox = cx + 1.2 * scale;
    let v0 = [ox - 5.2 * scale, cy - 6.4 * scale];
    let v1 = [ox + 6.4 * scale, cy];
    let v2 = [ox - 5.2 * scale, cy + 6.4 * scale];
    fill_triangle(buf, w, h, v0, v1, v2, color);
}

fn draw_pause_icon(buf: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, scale: f32, color: [u8; 4]) {
    let bar_w = 3.4 * scale;
    let bar_h = 12.4 * scale;
    let gap = 3.4 * scale;
    let r = 1.3 * scale;
    fill_rounded_rect(
        buf,
        w,
        h,
        [cx - gap * 0.5 - bar_w, cy - bar_h * 0.5, bar_w, bar_h],
        r,
        color,
        None,
    );
    fill_rounded_rect(
        buf,
        w,
        h,
        [cx + gap * 0.5, cy - bar_h * 0.5, bar_w, bar_h],
        r,
        color,
        None,
    );
}

fn draw_prev_icon(buf: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, scale: f32, color: [u8; 4]) {
    let bar_w = 2.1 * scale;
    let bar_h = 10.6 * scale;
    fill_rounded_rect(
        buf,
        w,
        h,
        [cx - 6.0 * scale, cy - bar_h * 0.5, bar_w, bar_h],
        0.9 * scale,
        color,
        None,
    );
    let v0 = [cx + 5.6 * scale, cy - 5.4 * scale];
    let v1 = [cx - 3.2 * scale, cy];
    let v2 = [cx + 5.6 * scale, cy + 5.4 * scale];
    fill_triangle(buf, w, h, v0, v1, v2, color);
}

fn draw_next_icon(buf: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, scale: f32, color: [u8; 4]) {
    let bar_w = 2.1 * scale;
    let bar_h = 10.6 * scale;
    fill_rounded_rect(
        buf,
        w,
        h,
        [cx + 3.9 * scale, cy - bar_h * 0.5, bar_w, bar_h],
        0.9 * scale,
        color,
        None,
    );
    let v0 = [cx - 5.6 * scale, cy - 5.4 * scale];
    let v1 = [cx + 3.2 * scale, cy];
    let v2 = [cx - 5.6 * scale, cy + 5.4 * scale];
    fill_triangle(buf, w, h, v0, v1, v2, color);
}

fn draw_shuffle_icon(buf: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, scale: f32, color: [u8; 4]) {
    let sw = 0.85 * scale;
    let lx = cx - 5.8 * scale;
    let rx = cx + 4.0 * scale;
    let ty = cy - 3.6 * scale;
    let by = cy + 3.6 * scale;
    let mx1 = cx - 2.2 * scale;
    let mx2 = cx + 1.4 * scale;

    // Trazo superior-izquierda -> inferior-derecha
    stroke_segment(buf, w, h, [lx, ty], [mx1, ty], sw, color);
    stroke_segment(buf, w, h, [mx1, ty], [mx2, by], sw, color);
    stroke_segment(buf, w, h, [mx2, by], [rx, by], sw, color);

    // Trazo inferior-izquierda -> superior-derecha
    stroke_segment(buf, w, h, [lx, by], [mx1, by], sw, color);
    stroke_segment(buf, w, h, [mx1, by], [mx2, ty], sw, color);
    stroke_segment(buf, w, h, [mx2, ty], [rx, ty], sw, color);

    // Dos puntas de flecha derechas
    fill_triangle(
        buf,
        w,
        h,
        [rx - 0.5 * scale, ty - 2.4 * scale],
        [rx + 2.8 * scale, ty],
        [rx - 0.5 * scale, ty + 2.4 * scale],
        color,
    );
    fill_triangle(
        buf,
        w,
        h,
        [rx - 0.5 * scale, by - 2.4 * scale],
        [rx + 2.8 * scale, by],
        [rx - 0.5 * scale, by + 2.4 * scale],
        color,
    );
}

fn draw_loop_icon(
    buf: &mut [u8],
    w: u32,
    h: u32,
    center: [f32; 2],
    scale: f32,
    color: [u8; 4],
    single_track: bool,
) {
    let [cx, cy] = center;
    let sw = 0.85 * scale;
    let lx = cx - 5.2 * scale;
    let rx = cx + 5.2 * scale;
    let ty = cy - 3.6 * scale;
    let by = cy + 3.6 * scale;

    // Bucle superior -> flecha a la derecha
    stroke_segment(buf, w, h, [lx, cy - 0.8 * scale], [lx, ty], sw, color);
    stroke_segment(buf, w, h, [lx, ty], [rx - 1.2 * scale, ty], sw, color);
    fill_triangle(
        buf,
        w,
        h,
        [rx - 2.2 * scale, ty - 2.4 * scale],
        [rx + 1.2 * scale, ty],
        [rx - 2.2 * scale, ty + 2.4 * scale],
        color,
    );

    // Bucle inferior -> flecha a la izquierda
    stroke_segment(buf, w, h, [rx, cy + 0.8 * scale], [rx, by], sw, color);
    stroke_segment(buf, w, h, [rx, by], [lx + 1.2 * scale, by], sw, color);
    fill_triangle(
        buf,
        w,
        h,
        [lx + 2.2 * scale, by - 2.4 * scale],
        [lx - 1.2 * scale, by],
        [lx + 2.2 * scale, by + 2.4 * scale],
        color,
    );

    if single_track {
        // Indicador compacto "1" / punto central para LoopStatus::Track
        fill_circle(buf, w, h, cx, cy, 1.8 * scale, color);
    }
}

#[allow(clippy::too_many_arguments)]
fn rasterize_media_preview(
    layout: &MediaPreviewLayout,
    player: &MprisPlayerState,
    app_name: &str,
    position_us: i64,
    artwork: Option<&MediaArtwork>,
    hovered: Option<MediaPreviewHit>,
    tex_w: u32,
    tex_h: u32,
    scale: f32,
    glass: crate::GlassStyle,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
) -> Vec<u8> {
    let mut buf = vec![0u8; (tex_w * tex_h * 4) as usize];
    let [bx, by, _, _] = layout.box_rect;
    let palette = PreviewPalette::from_glass(glass);
    let accent = palette.card_active_border;

    let to_local = |r: [f32; 4]| -> [f32; 4] {
        [
            (r[0] - bx) * scale,
            (r[1] - by) * scale,
            r[2] * scale,
            r[3] * scale,
        ]
    };

    // Contenedor de cristal unificado con `popover_glass_style`
    fill_rounded_rect(
        &mut buf,
        tex_w,
        tex_h,
        [0.5, 0.5, tex_w as f32 - 1.0, tex_h as f32 - 1.0],
        MEDIA_CORNER_RADIUS * scale,
        palette.bg,
        (palette.border[3] > 0).then_some((palette.border, 1.2 * scale)),
    );

    // Portada cuadrada redondeada
    let art_r = to_local(layout.art_rect);
    fill_rounded_rect(
        &mut buf,
        tex_w,
        tex_h,
        art_r,
        MEDIA_ART_RADIUS * scale,
        palette.thumb_bg,
        (palette.card_border[3] > 0).then_some((palette.card_border, 1.0 * scale)),
    );
    if let Some(art) = artwork {
        blit_artwork_cover_rounded(
            &mut buf,
            tex_w,
            tex_h,
            art_r,
            MEDIA_ART_RADIUS * scale,
            art,
        );
    } else {
        draw_music_note_placeholder(
            &mut buf,
            tex_w,
            tex_h,
            art_r,
            color_rgba(palette.sub_fg, 0.85),
        );
    }

    // Metadatos con truncado limpio
    let title_r = to_local(layout.title_rect);
    let title_text = truncate_with_ellipsis(
        &player.display_title(app_name),
        title_r[2],
        13.2 * scale,
        Weight::SEMIBOLD,
        font_system,
    );
    draw_text(
        &mut buf,
        tex_w,
        tex_h,
        &title_text,
        (title_r[0], title_r[1]),
        (title_r[2], title_r[3]),
        13.2 * scale,
        Weight::SEMIBOLD,
        palette.fg,
        font_system,
        swash_cache,
    );

    let artist_line = player.artist_line();
    let artist_r = to_local(layout.artist_rect);
    if !artist_line.is_empty() {
        let artist_text = truncate_with_ellipsis(
            &artist_line,
            artist_r[2],
            11.4 * scale,
            Weight::NORMAL,
            font_system,
        );
        draw_text(
            &mut buf,
            tex_w,
            tex_h,
            &artist_text,
            (artist_r[0], artist_r[1]),
            (artist_r[2], artist_r[3]),
            11.4 * scale,
            Weight::NORMAL,
            palette.sub_fg,
            font_system,
            swash_cache,
        );
    }

    let album_trimmed = player.album.trim();
    if !album_trimmed.is_empty() && !album_trimmed.eq_ignore_ascii_case(player.title.trim()) {
        let album_r = to_local(layout.album_rect);
        let album_text = truncate_with_ellipsis(
            album_trimmed,
            album_r[2],
            10.4 * scale,
            Weight::NORMAL,
            font_system,
        );
        let album_color = Color::rgba(
            palette.sub_fg.r(),
            palette.sub_fg.g(),
            palette.sub_fg.b(),
            (f32::from(palette.sub_fg.a()) * 0.78).round() as u8,
        );
        draw_text(
            &mut buf,
            tex_w,
            tex_h,
            &album_text,
            (album_r[0], album_r[1]),
            (album_r[2], album_r[3]),
            10.4 * scale,
            Weight::NORMAL,
            album_color,
            font_system,
            swash_cache,
        );
    }

    // Barra de progreso interactiva + tiempos transcurrido / restante
    if let (Some(bar_l), Some(el_l), Some(rem_l)) = (
        layout.progress_bar_rect,
        layout.elapsed_rect,
        layout.remaining_rect,
    ) {
        let bar_r = to_local(bar_l);
        let el_r = to_local(el_l);
        let rem_r = to_local(rem_l);

        let time_px = 10.2 * scale;
        let elapsed_str = format_duration_us(position_us);
        draw_text(
            &mut buf,
            tex_w,
            tex_h,
            &elapsed_str,
            (el_r[0], el_r[1]),
            (el_r[2], el_r[3]),
            time_px,
            Weight::NORMAL,
            palette.sub_fg,
            font_system,
            swash_cache,
        );

        let remaining_str = format_remaining_us(position_us, player.length_us);
        let rem_w = measure_text_width(&remaining_str, time_px, Weight::NORMAL, font_system);
        let rem_x = (rem_r[0] + rem_r[2] - rem_w).max(rem_r[0]);
        draw_text(
            &mut buf,
            tex_w,
            tex_h,
            &remaining_str,
            (rem_x, rem_r[1]),
            (rem_r[2], rem_r[3]),
            time_px,
            Weight::NORMAL,
            palette.sub_fg,
            font_system,
            swash_cache,
        );

        let bar_hover = matches!(hovered, Some(MediaPreviewHit::SeekBar(_))) && player.can_seek;
        let track_bg = if bar_hover {
            palette.card_hover
        } else {
            palette.close_bg_idle
        };
        let bar_radius = bar_r[3] * 0.5;
        fill_rounded_rect(&mut buf, tex_w, tex_h, bar_r, bar_radius, track_bg, None);

        let frac = if player.length_us > 0 {
            ((position_us.max(0) as f64) / (player.length_us as f64)).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let fill_w = (bar_r[2] * frac).clamp(0.0, bar_r[2]);
        if fill_w > 0.5 {
            fill_rounded_rect(
                &mut buf,
                tex_w,
                tex_h,
                [bar_r[0], bar_r[1], fill_w, bar_r[3]],
                bar_radius.min(fill_w * 0.5),
                accent,
                None,
            );
        }
        if bar_hover {
            let thumb_x = (bar_r[0] + fill_w).clamp(bar_r[0], bar_r[0] + bar_r[2]);
            let thumb_y = bar_r[1] + bar_r[3] * 0.5;
            fill_circle(
                &mut buf,
                tex_w,
                tex_h,
                thumb_x,
                thumb_y,
                4.8 * scale,
                color_rgba(palette.fg, 1.0),
            );
        }
    }

    // Controles de reproducción
    let draw_btn_bg = |buf: &mut [u8], rect: [f32; 4], fill: [u8; 4]| {
        if fill[3] > 0 {
            fill_circle(
                buf,
                tex_w,
                tex_h,
                rect[0] + rect[2] * 0.5,
                rect[1] + rect[3] * 0.5,
                rect[2].min(rect[3]) * 0.5,
                fill,
            );
        }
    };

    // Shuffle (opcional)
    if let (Some(sh_l), Some(shuffle_on)) = (layout.shuffle_rect, player.shuffle) {
        let sh_r = to_local(sh_l);
        let is_hover = matches!(hovered, Some(MediaPreviewHit::Shuffle));
        let bg = if is_hover {
            palette.card_hover
        } else if shuffle_on {
            [accent[0], accent[1], accent[2], 46]
        } else {
            [0, 0, 0, 0]
        };
        draw_btn_bg(&mut buf, sh_r, bg);
        let icon_col = if shuffle_on {
            accent
        } else {
            color_rgba(palette.sub_fg, 0.92)
        };
        draw_shuffle_icon(
            &mut buf,
            tex_w,
            tex_h,
            sh_r[0] + sh_r[2] * 0.5,
            sh_r[1] + sh_r[3] * 0.5,
            scale,
            icon_col,
        );
    }

    // Previous
    {
        let prev_r = to_local(layout.prev_rect);
        let enabled = player.can_go_previous;
        if enabled && matches!(hovered, Some(MediaPreviewHit::Previous)) {
            draw_btn_bg(&mut buf, prev_r, palette.card_hover);
        }
        let col = color_rgba(palette.fg, if enabled { 0.95 } else { 0.32 });
        draw_prev_icon(
            &mut buf,
            tex_w,
            tex_h,
            prev_r[0] + prev_r[2] * 0.5,
            prev_r[1] + prev_r[3] * 0.5,
            scale,
            col,
        );
    }

    // Play / Pause (botón principal destacado)
    {
        let pp_r = to_local(layout.play_pause_rect);
        let enabled = player.can_toggle_play_pause();
        let is_hover = enabled && matches!(hovered, Some(MediaPreviewHit::PlayPause));
        let bg = if is_hover {
            palette.card_hover
        } else {
            palette.card_bg
        };
        draw_btn_bg(&mut buf, pp_r, bg);
        let col = color_rgba(palette.fg, if enabled { 1.0 } else { 0.35 });
        let cx = pp_r[0] + pp_r[2] * 0.5;
        let cy = pp_r[1] + pp_r[3] * 0.5;
        if player.status == PlaybackStatus::Playing {
            draw_pause_icon(&mut buf, tex_w, tex_h, cx, cy, scale, col);
        } else {
            draw_play_icon(&mut buf, tex_w, tex_h, cx, cy, scale, col);
        }
    }

    // Next
    {
        let next_r = to_local(layout.next_rect);
        let enabled = player.can_go_next;
        if enabled && matches!(hovered, Some(MediaPreviewHit::Next)) {
            draw_btn_bg(&mut buf, next_r, palette.card_hover);
        }
        let col = color_rgba(palette.fg, if enabled { 0.95 } else { 0.32 });
        draw_next_icon(
            &mut buf,
            tex_w,
            tex_h,
            next_r[0] + next_r[2] * 0.5,
            next_r[1] + next_r[3] * 0.5,
            scale,
            col,
        );
    }

    // Loop (opcional)
    if let (Some(lp_l), Some(loop_status)) = (layout.loop_rect, player.loop_status) {
        let lp_r = to_local(lp_l);
        let active = loop_status != LoopStatus::None;
        let is_hover = matches!(hovered, Some(MediaPreviewHit::Loop));
        let bg = if is_hover {
            palette.card_hover
        } else if active {
            [accent[0], accent[1], accent[2], 46]
        } else {
            [0, 0, 0, 0]
        };
        draw_btn_bg(&mut buf, lp_r, bg);
        let icon_col = if active {
            accent
        } else {
            color_rgba(palette.sub_fg, 0.92)
        };
        draw_loop_icon(
            &mut buf,
            tex_w,
            tex_h,
            [lp_r[0] + lp_r[2] * 0.5, lp_r[1] + lp_r[3] * 0.5],
            scale,
            icon_col,
            loop_status == LoopStatus::Track,
        );
    }

    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GlassStyle;

    #[test]
    fn media_preview_palette_matches_glass_style_dark_light_and_borderless() {
        let dark = PreviewPalette::from_glass(GlassStyle {
            is_dark: 1.0,
            opacity: 0.5,
            border_strength: 1.0,
            custom_tint: [0.0, 0.0, 0.0, 0.0],
        });
        assert_eq!(dark.bg, [26, 28, 36, 128]);
        assert!(dark.border[3] > 0);

        let light = PreviewPalette::from_glass(GlassStyle {
            is_dark: 0.0,
            opacity: 0.4,
            border_strength: 0.0,
            custom_tint: [0.0, 0.0, 0.0, 0.0],
        });
        assert_eq!(light.bg, [242, 247, 255, 102]);
        assert_eq!(light.border[3], 0);
    }

    #[test]
    fn color_rgba_scales_alpha_safely() {
        let c = Color::rgba(200, 100, 50, 200);
        assert_eq!(color_rgba(c, 0.5), [200, 100, 50, 100]);
        assert_eq!(color_rgba(c, 2.0), [200, 100, 50, 200]);
        assert_eq!(color_rgba(c, -1.0), [200, 100, 50, 0]);
    }
}
