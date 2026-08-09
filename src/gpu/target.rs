use crate::{AlphaMode, ColorSpace, Error, Frame, OUTPUT_FORMAT, PixelSize, Result};
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use super::HeadlessGpu;

/// Offscreen render-target configuration.
#[derive(Clone, Debug)]
pub struct TargetConfig {
    /// Physical output dimensions.
    pub size: PixelSize,
    /// Allocate a `Depth32Float` attachment.
    pub depth: bool,
    /// Multisample count (`1` disables MSAA).
    pub sample_count: u32,
    /// Number of staging buffers kept for pipelined readback.
    pub readback_buffers: usize,
    /// Upper bound for a blocking readback.
    pub readback_timeout: Duration,
    /// Debug label prefix.
    pub label: String,
}

impl Default for TargetConfig {
    fn default() -> Self {
        Self {
            size: PixelSize {
                width: 800,
                height: 600,
            },
            depth: true,
            sample_count: 1,
            readback_buffers: 3,
            readback_timeout: Duration::from_secs(10),
            label: "termframe-target".to_owned(),
        }
    }
}

/// Views needed to record arbitrary application render passes.
#[derive(Clone, Copy)]
pub struct TargetViews<'a> {
    render: &'a wgpu::TextureView,
    resolve: Option<&'a wgpu::TextureView>,
    depth: Option<&'a wgpu::TextureView>,
    size: PixelSize,
    sample_count: u32,
}

impl<'a> TargetViews<'a> {
    /// Color view to attach to the render pass (MSAA view when enabled).
    #[must_use]
    pub fn color(&self) -> &'a wgpu::TextureView {
        self.render
    }

    /// Resolve destination; attach this when `sample_count > 1`.
    #[must_use]
    pub fn resolve(&self) -> Option<&'a wgpu::TextureView> {
        self.resolve
    }

    /// Optional depth view.
    #[must_use]
    pub fn depth(&self) -> Option<&'a wgpu::TextureView> {
        self.depth
    }

    /// Output pixel dimensions.
    #[must_use]
    pub fn size(&self) -> PixelSize {
        self.size
    }

    /// Target sample count.
    #[must_use]
    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }

    /// Builds the common color attachment descriptor.
    #[must_use]
    pub fn color_attachment(
        &self,
        load: wgpu::LoadOp<wgpu::Color>,
    ) -> wgpu::RenderPassColorAttachment<'a> {
        wgpu::RenderPassColorAttachment {
            view: self.render,
            depth_slice: None,
            resolve_target: self.resolve,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        }
    }
}

/// CPU and GPU-facing timing data for one submitted frame.
#[derive(Clone, Copy, Debug)]
pub struct FrameTimings {
    /// Time spent recording commands and enqueuing readback.
    pub encode_submit: Duration,
    /// Time from submission until mapped bytes were available.
    pub gpu_and_map: Duration,
    /// Time spent removing row padding and forming the immutable frame.
    pub repack: Duration,
}

/// Reusable, resizeable color/depth/MSAA target with a staging-buffer ring.
pub struct OffscreenTarget {
    config: TargetConfig,
    output: wgpu::Texture,
    output_view: wgpu::TextureView,
    _msaa: Option<wgpu::Texture>,
    msaa_view: Option<wgpu::TextureView>,
    _depth: Option<wgpu::Texture>,
    depth_view: Option<wgpu::TextureView>,
    readbacks: Vec<Arc<wgpu::Buffer>>,
    readback_cursor: usize,
    padded_bytes_per_row: u32,
    generation: u64,
}

impl OffscreenTarget {
    /// Allocates an offscreen target and its readback ring.
    pub fn new(gpu: &HeadlessGpu, config: TargetConfig) -> Result<Self> {
        validate_config(gpu, &config)?;
        let mut target = Self::allocate(gpu.device(), config);
        target.ensure_readback_ring(gpu.device());
        Ok(target)
    }

    fn allocate(device: &wgpu::Device, config: TargetConfig) -> Self {
        let output = make_color_texture(
            device,
            config.size,
            1,
            &format!("{}-output", config.label),
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let output_view = output.create_view(&wgpu::TextureViewDescriptor::default());

        let msaa = (config.sample_count > 1).then(|| {
            make_color_texture(
                device,
                config.size,
                config.sample_count,
                &format!("{}-msaa", config.label),
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            )
        });
        let msaa_view = msaa
            .as_ref()
            .map(|texture| texture.create_view(&wgpu::TextureViewDescriptor::default()));
        let depth = config.depth.then(|| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(&format!("{}-depth", config.label)),
                size: extent(config.size),
                mip_level_count: 1,
                sample_count: config.sample_count,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
        });
        let depth_view = depth
            .as_ref()
            .map(|texture| texture.create_view(&wgpu::TextureViewDescriptor::default()));
        let padded_bytes_per_row = padded_bytes_per_row(config.size.width);

        Self {
            config,
            output,
            output_view,
            _msaa: msaa,
            msaa_view,
            _depth: depth,
            depth_view,
            readbacks: Vec::new(),
            readback_cursor: 0,
            padded_bytes_per_row,
            generation: 0,
        }
    }

    /// Resize and/or alter target attachments. Identical configurations do not
    /// reallocate resources.
    pub fn reconfigure(&mut self, gpu: &HeadlessGpu, config: TargetConfig) -> Result<bool> {
        validate_config(gpu, &config)?;
        if self.config.size == config.size
            && self.config.depth == config.depth
            && self.config.sample_count == config.sample_count
            && self.config.readback_buffers == config.readback_buffers
        {
            self.config.readback_timeout = config.readback_timeout;
            return Ok(false);
        }
        *self = Self::allocate(gpu.device(), config);
        self.ensure_readback_ring(gpu.device());
        Ok(true)
    }

    /// Current target views.
    #[must_use]
    pub fn views(&self) -> TargetViews<'_> {
        TargetViews {
            render: self.msaa_view.as_ref().unwrap_or(&self.output_view),
            resolve: self.msaa_view.as_ref().map(|_| &self.output_view),
            depth: self.depth_view.as_ref(),
            size: self.config.size,
            sample_count: self.config.sample_count,
        }
    }

    /// Final single-sample color texture, suitable for custom compute/postprocess
    /// passes before submission.
    #[must_use]
    pub fn output_texture(&self) -> &wgpu::Texture {
        &self.output
    }

    /// Final single-sample color view.
    #[must_use]
    pub fn output_view(&self) -> &wgpu::TextureView {
        &self.output_view
    }

    /// Current physical size.
    #[must_use]
    pub fn size(&self) -> PixelSize {
        self.config.size
    }

    /// Records arbitrary commands, queues a texture-to-buffer copy, and returns
    /// a ticket. Multiple tickets may remain in flight up to the staging-ring
    /// depth without overwriting each other.
    pub fn submit<F>(&mut self, gpu: &HeadlessGpu, record: F) -> Result<ReadbackTicket>
    where
        F: FnOnce(&mut wgpu::CommandEncoder, TargetViews<'_>) -> Result<()>,
    {
        let started = Instant::now();
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(&format!("{}-encoder", self.config.label)),
            });
        record(&mut encoder, self.views())?;

        let staging = self.acquire_readback(gpu.device());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.output,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_bytes_per_row),
                    rows_per_image: Some(self.config.size.height),
                },
            },
            extent(self.config.size),
        );

        let submission = gpu.queue().submit([encoder.finish()]);
        let submitted_at = Instant::now();
        let (sender, receiver) = mpsc::sync_channel(1);
        staging
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        self.generation = self.generation.saturating_add(1);

        Ok(ReadbackTicket {
            device: gpu.device().clone(),
            staging,
            receiver,
            submission,
            size: self.config.size,
            padded_bytes_per_row: self.padded_bytes_per_row,
            generation: self.generation,
            timeout: self.config.readback_timeout,
            encode_submit: submitted_at.duration_since(started),
            submitted_at,
        })
    }

    /// Convenience path for applications that need the pixels immediately.
    pub fn render_blocking<F>(
        &mut self,
        gpu: &HeadlessGpu,
        record: F,
    ) -> Result<(Frame, FrameTimings)>
    where
        F: FnOnce(&mut wgpu::CommandEncoder, TargetViews<'_>) -> Result<()>,
    {
        self.submit(gpu, record)?.wait()
    }

    fn ensure_readback_ring(&mut self, device: &wgpu::Device) {
        let depth = self.config.readback_buffers.max(1);
        while self.readbacks.len() < depth {
            self.readbacks.push(Arc::new(make_readback_buffer(
                device,
                self.config.size,
                self.padded_bytes_per_row,
                &self.config.label,
            )));
        }
        self.readbacks.truncate(depth);
    }

    fn acquire_readback(&mut self, device: &wgpu::Device) -> Arc<wgpu::Buffer> {
        self.ensure_readback_ring(device);
        let index = self.readback_cursor % self.readbacks.len();
        self.readback_cursor = (self.readback_cursor + 1) % self.readbacks.len();
        if Arc::strong_count(&self.readbacks[index]) > 1 {
            self.readbacks[index] = Arc::new(make_readback_buffer(
                device,
                self.config.size,
                self.padded_bytes_per_row,
                &self.config.label,
            ));
        }
        Arc::clone(&self.readbacks[index])
    }
}

/// In-flight GPU readback. Dropping a ticket is safe; its staging allocation is
/// retained until backend work releases the handle.
pub struct ReadbackTicket {
    device: wgpu::Device,
    staging: Arc<wgpu::Buffer>,
    receiver: mpsc::Receiver<std::result::Result<(), wgpu::BufferAsyncError>>,
    submission: wgpu::SubmissionIndex,
    size: PixelSize,
    padded_bytes_per_row: u32,
    generation: u64,
    timeout: Duration,
    encode_submit: Duration,
    submitted_at: Instant,
}

impl ReadbackTicket {
    /// Waits for the ticket using the target's configured timeout.
    pub fn wait(self) -> Result<(Frame, FrameTimings)> {
        let poll = wgpu::PollType::Wait {
            submission_index: Some(self.submission.clone()),
            timeout: Some(self.timeout),
        };
        self.device.poll(poll)?;
        self.receiver
            .recv_timeout(self.timeout)
            .map_err(|_| Error::ReadbackChannel)??;
        let mapped_at = Instant::now();

        let mapped = self.staging.slice(..).get_mapped_range()?;
        let row_bytes = self.size.width as usize * 4;
        let padded = self.padded_bytes_per_row as usize;
        let mut rgba = Vec::with_capacity(row_bytes * self.size.height as usize);
        for y in 0..self.size.height as usize {
            let start = y * padded;
            rgba.extend_from_slice(&mapped[start..start + row_bytes]);
        }
        drop(mapped);
        self.staging.unmap();
        let finished = Instant::now();

        let frame = Frame::new_rgba8(self.size, rgba)?
            .with_color(ColorSpace::Srgb, AlphaMode::Straight)
            .with_update(self.generation, crate::Damage::Full);
        Ok((
            frame,
            FrameTimings {
                encode_submit: self.encode_submit,
                gpu_and_map: mapped_at.duration_since(self.submitted_at),
                repack: finished.duration_since(mapped_at),
            },
        ))
    }
}

fn validate_config(gpu: &HeadlessGpu, config: &TargetConfig) -> Result<()> {
    let limits = &gpu.capabilities().limits;
    if config.size.width == 0
        || config.size.height == 0
        || config.size.width > limits.max_texture_dimension_2d
        || config.size.height > limits.max_texture_dimension_2d
    {
        return Err(Error::InvalidDimensions {
            width: config.size.width,
            height: config.size.height,
            reason: "zero or exceeds max_texture_dimension_2d",
        });
    }
    if !matches!(config.sample_count, 1 | 2 | 4 | 8 | 16) {
        return Err(Error::InvalidDimensions {
            width: config.size.width,
            height: config.size.height,
            reason: "sample_count must be one of 1, 2, 4, 8, 16",
        });
    }
    let flags = gpu
        .adapter()
        .get_texture_format_features(OUTPUT_FORMAT)
        .flags;
    if config.sample_count > 1 && !flags.sample_count_supported(config.sample_count) {
        return Err(Error::InvalidDimensions {
            width: config.size.width,
            height: config.size.height,
            reason: "requested MSAA sample count is unsupported for RGBA8 sRGB",
        });
    }
    Ok(())
}

fn extent(size: PixelSize) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: size.width,
        height: size.height,
        depth_or_array_layers: 1,
    }
}

fn make_color_texture(
    device: &wgpu::Device,
    size: PixelSize,
    sample_count: u32,
    label: &str,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: extent(size),
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format: OUTPUT_FORMAT,
        usage,
        view_formats: &[],
    })
}

fn padded_bytes_per_row(width: u32) -> u32 {
    let unpadded = width.saturating_mul(4);
    unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT
}

fn make_readback_buffer(
    device: &wgpu::Device,
    size: PixelSize,
    padded_bytes_per_row: u32,
    label: &str,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(&format!("{label}-readback")),
        size: u64::from(padded_bytes_per_row) * u64::from(size.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    })
}
