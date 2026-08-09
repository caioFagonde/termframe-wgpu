use crate::{Frame, OUTPUT_FORMAT, PixelSize, Result};

use super::HeadlessGpu;

/// Parameters for uploading an application texture.
#[derive(Clone, Copy, Debug)]
pub struct TextureUpload<'a> {
    /// Debug label.
    pub label: &'a str,
    /// RGBA frame to upload.
    pub frame: &'a Frame,
    /// Extra usages in addition to sampling/copy destination.
    pub extra_usage: wgpu::TextureUsages,
}

/// Owned sampled texture and view.
pub struct GpuTexture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: PixelSize,
    generation: u64,
}

impl GpuTexture {
    /// Uploads one RGBA8 sRGB frame. Strided CPU frames are repacked only when
    /// required by the queue write.
    pub fn upload(gpu: &HeadlessGpu, upload: TextureUpload<'_>) -> Result<Self> {
        let size = upload.frame.size();
        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some(upload.label),
            size: wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OUTPUT_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | upload.extra_usage,
            view_formats: &[],
        });
        let packed = upload.frame.tightly_packed();
        gpu.queue().write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &packed,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.width * 4),
                rows_per_image: Some(size.height),
            },
            wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Ok(Self {
            texture,
            view,
            size,
            generation: upload.frame.generation(),
        })
    }

    /// Texture view for binding.
    #[must_use]
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Underlying texture.
    #[must_use]
    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    /// Physical dimensions.
    #[must_use]
    pub fn size(&self) -> PixelSize {
        self.size
    }

    /// Source generation.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }
}
