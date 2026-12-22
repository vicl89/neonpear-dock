use wgpu::util::DeviceExt;
mod modes;
mod paint;

use bytemuck::{Pod, Zeroable};
use cosmic_text::SwashCache;
use paint::{stylize_thumbnail};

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
    text_style: dock_core::TextStyleConfig,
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
            text_style: dock_core::TextStyleConfig::default_stack(),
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

    pub fn set_text_style(&mut self, style: dock_core::TextStyleConfig) {
        if self.text_style != style {
            self.text_style = style;
            self.clear();
        }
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
