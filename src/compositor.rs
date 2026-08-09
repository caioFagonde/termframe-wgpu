//! Generation-aware GPU composition of transformed RGBA texture layers.

use crate::{Frame, OUTPUT_FORMAT, Result, gpu::HeadlessGpu, shader};
use bytemuck::{Pod, Zeroable};
use std::collections::{BTreeMap, BTreeSet};

/// Stable application-defined layer identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayerId(pub u64);

/// Fixed-function blend used by a layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BlendMode {
    /// Replace destination pixels.
    Replace,
    /// Straight-alpha source-over.
    #[default]
    Alpha,
    /// Premultiplied-alpha source-over.
    PremultipliedAlpha,
    /// Add source contribution.
    Additive,
    /// Multiply source and destination color.
    Multiply,
    /// Screen-like brightening.
    Screen,
}

/// Clip-space layer transform.
#[derive(Clone, Copy, Debug)]
pub struct LayerTransform {
    /// Scale relative to the complete output (`[1,1]` fills it).
    pub scale: [f32; 2],
    /// Translation in clip coordinates (`[-1,1]`).
    pub translation: [f32; 2],
}

impl Default for LayerTransform {
    fn default() -> Self {
        Self {
            scale: [1.0, 1.0],
            translation: [0.0, 0.0],
        }
    }
}

/// Borrowed layer submitted to the built-in compositor.
#[derive(Clone, Debug)]
pub struct Layer<'a> {
    /// Stable cache identity.
    pub id: LayerId,
    /// Source RGBA texture.
    pub frame: &'a Frame,
    /// Lower values draw first.
    pub z_index: i32,
    /// Visibility without destroying cached GPU content.
    pub enabled: bool,
    /// Composition operation.
    pub blend: BlendMode,
    /// Geometry transform.
    pub transform: LayerTransform,
    /// Per-channel color multiplier.
    pub tint: [f32; 3],
    /// Additional layer alpha.
    pub opacity: f32,
}

impl<'a> Layer<'a> {
    /// Creates a full-frame alpha-composited layer.
    #[must_use]
    pub fn new(id: LayerId, frame: &'a Frame) -> Self {
        Self {
            id,
            frame,
            z_index: 0,
            enabled: true,
            blend: BlendMode::Alpha,
            transform: LayerTransform::default(),
            tint: [1.0; 3],
            opacity: 1.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LayerUniforms {
    transform: [f32; 4],
    tint_opacity: [f32; 4],
}

struct CachedLayer {
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    generation: u64,
    size: crate::PixelSize,
    uniforms: LayerUniforms,
}

/// Texture-layer compositor with cached uploads and pipelines for all blend
/// modes. It records into any compatible [`TargetViews`](crate::gpu::TargetViews).
pub struct Compositor {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipelines: BTreeMap<BlendMode, wgpu::RenderPipeline>,
    layers: BTreeMap<LayerId, CachedLayer>,
    sample_count: u32,
}

impl Compositor {
    /// Builds pipelines for a target sample count.
    pub fn new(gpu: &HeadlessGpu, sample_count: u32) -> Result<Self> {
        let device = gpu.device();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("termframe-compositor-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<LayerUniforms>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("termframe-compositor-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let module =
            shader::create_module(device, "termframe-composite", shader::builtins::COMPOSITE)?;
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("termframe-compositor-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let mut pipelines = BTreeMap::new();
        for blend in [
            BlendMode::Replace,
            BlendMode::Alpha,
            BlendMode::PremultipliedAlpha,
            BlendMode::Additive,
            BlendMode::Multiply,
            BlendMode::Screen,
        ] {
            let blend_state = blend_state(blend);
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(blend.label()),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState {
                    count: sample_count,
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: OUTPUT_FORMAT,
                        blend: blend_state,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            });
            pipelines.insert(blend, pipeline);
        }
        Ok(Self {
            layout,
            sampler,
            pipelines,
            layers: BTreeMap::new(),
            sample_count,
        })
    }

    /// Pipeline sample count.
    #[must_use]
    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }

    /// Synchronizes dirty textures/uniforms and records the composition pass.
    pub fn encode(
        &mut self,
        gpu: &HeadlessGpu,
        encoder: &mut wgpu::CommandEncoder,
        target: crate::gpu::TargetViews<'_>,
        clear: wgpu::Color,
        layers: &[Layer<'_>],
    ) -> Result<()> {
        if target.sample_count() != self.sample_count {
            return Err(crate::Error::Presentation(format!(
                "compositor sample count {} does not match target {}",
                self.sample_count,
                target.sample_count()
            )));
        }
        self.sync(gpu, layers)?;
        let mut order = layers
            .iter()
            .filter(|layer| layer.enabled)
            .collect::<Vec<_>>();
        order.sort_by_key(|layer| (layer.z_index, layer.id));
        let attachment = target.color_attachment(wgpu::LoadOp::Clear(clear));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("termframe-compositor-pass"),
            color_attachments: &[Some(attachment)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        for layer in order {
            let cached = &self.layers[&layer.id];
            pass.set_pipeline(&self.pipelines[&layer.blend]);
            pass.set_bind_group(0, &cached.bind_group, &[]);
            pass.draw(0..6, 0..1);
        }
        Ok(())
    }

    fn sync(&mut self, gpu: &HeadlessGpu, layers: &[Layer<'_>]) -> Result<()> {
        let live = layers.iter().map(|layer| layer.id).collect::<BTreeSet<_>>();
        self.layers.retain(|id, _| live.contains(id));

        for layer in layers {
            let uniforms = LayerUniforms {
                transform: [
                    layer.transform.scale[0],
                    layer.transform.scale[1],
                    layer.transform.translation[0],
                    layer.transform.translation[1],
                ],
                tint_opacity: [
                    layer.tint[0],
                    layer.tint[1],
                    layer.tint[2],
                    layer.opacity.clamp(0.0, 1.0),
                ],
            };
            let needs_texture = self.layers.get(&layer.id).is_none_or(|cached| {
                cached.generation != layer.frame.generation() || cached.size != layer.frame.size()
            });
            if needs_texture {
                self.layers.insert(
                    layer.id,
                    make_cached_layer(gpu, &self.layout, &self.sampler, layer.frame, uniforms)?,
                );
            } else if self.layers[&layer.id].uniforms.transform != uniforms.transform
                || self.layers[&layer.id].uniforms.tint_opacity != uniforms.tint_opacity
            {
                let cached = self.layers.get_mut(&layer.id).expect("checked above");
                gpu.queue()
                    .write_buffer(&cached.uniform, 0, bytemuck::bytes_of(&uniforms));
                cached.uniforms = uniforms;
            }
        }
        Ok(())
    }
}

impl BlendMode {
    fn label(self) -> &'static str {
        match self {
            Self::Replace => "termframe-composite-replace",
            Self::Alpha => "termframe-composite-alpha",
            Self::PremultipliedAlpha => "termframe-composite-premultiplied",
            Self::Additive => "termframe-composite-additive",
            Self::Multiply => "termframe-composite-multiply",
            Self::Screen => "termframe-composite-screen",
        }
    }
}

fn make_cached_layer(
    gpu: &HeadlessGpu,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    frame: &Frame,
    uniforms: LayerUniforms,
) -> Result<CachedLayer> {
    use wgpu::util::DeviceExt;
    let upload = crate::gpu::GpuTexture::upload(
        gpu,
        crate::gpu::TextureUpload {
            label: "termframe-layer-texture",
            frame,
            extra_usage: wgpu::TextureUsages::empty(),
        },
    )?;
    let uniform = gpu
        .device()
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("termframe-layer-uniform"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
    let bind_group = gpu.device().create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("termframe-layer-bind-group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(upload.view()),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: uniform.as_entire_binding(),
            },
        ],
    });
    Ok(CachedLayer {
        uniform,
        bind_group,
        generation: frame.generation(),
        size: frame.size(),
        uniforms,
    })
}

fn blend_state(mode: BlendMode) -> Option<wgpu::BlendState> {
    use wgpu::{BlendComponent, BlendFactor as F, BlendOperation as O};
    match mode {
        BlendMode::Replace => None,
        BlendMode::Alpha => Some(wgpu::BlendState::ALPHA_BLENDING),
        BlendMode::PremultipliedAlpha => Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        BlendMode::Additive => Some(wgpu::BlendState {
            color: BlendComponent {
                src_factor: F::SrcAlpha,
                dst_factor: F::One,
                operation: O::Add,
            },
            alpha: BlendComponent::OVER,
        }),
        BlendMode::Multiply => Some(wgpu::BlendState {
            color: BlendComponent {
                src_factor: F::Dst,
                dst_factor: F::Zero,
                operation: O::Add,
            },
            alpha: BlendComponent::OVER,
        }),
        BlendMode::Screen => Some(wgpu::BlendState {
            color: BlendComponent {
                src_factor: F::One,
                dst_factor: F::OneMinusSrc,
                operation: O::Add,
            },
            alpha: BlendComponent::OVER,
        }),
    }
}
