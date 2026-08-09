//! Validated, transport-neutral RGBA framebuffers and damage metadata.

use crate::{Error, Result};
use std::sync::Arc;

/// Pixel dimensions of a framebuffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PixelSize {
    /// Width in physical pixels.
    pub width: u32,
    /// Height in physical pixels.
    pub height: u32,
}

impl PixelSize {
    /// Validates non-zero dimensions.
    pub fn new(width: u32, height: u32) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(Error::InvalidDimensions {
                width,
                height,
                reason: "both dimensions must be non-zero",
            });
        }
        Ok(Self { width, height })
    }

    /// Number of pixels, saturating at `usize::MAX` on exotic targets.
    #[must_use]
    pub fn area(self) -> usize {
        (self.width as usize).saturating_mul(self.height as usize)
    }
}

/// Color encoding attached to the CPU framebuffer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ColorSpace {
    /// Standard sRGB transfer function and D65 primaries.
    #[default]
    Srgb,
    /// Linear-light sRGB primaries represented in 8-bit RGBA.
    LinearSrgb,
}

/// Alpha representation of a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum AlphaMode {
    /// RGB components are independent of alpha.
    #[default]
    Straight,
    /// RGB components have already been multiplied by alpha.
    Premultiplied,
    /// Every pixel is treated as opaque.
    Opaque,
}

/// A physical-pixel rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PixelRect {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

impl PixelRect {
    /// Clips the rectangle to `bounds`; returns `None` if it becomes empty.
    #[must_use]
    pub fn clipped(self, bounds: PixelSize) -> Option<Self> {
        let x1 = self.x.min(bounds.width);
        let y1 = self.y.min(bounds.height);
        let x2 = self.x.saturating_add(self.width).min(bounds.width);
        let y2 = self.y.saturating_add(self.height).min(bounds.height);
        (x2 > x1 && y2 > y1).then_some(Self {
            x: x1,
            y: y1,
            width: x2 - x1,
            height: y2 - y1,
        })
    }
}

/// Damage attached to a frame so incremental presenters can avoid full updates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Damage {
    /// The entire framebuffer changed.
    #[default]
    Full,
    /// Only these clipped pixel regions changed.
    Regions(Vec<PixelRect>),
    /// The framebuffer is byte-for-byte reusable.
    None,
}

/// Immutable row-major RGBA8 framebuffer.
///
/// Data uses an explicit stride and shared ownership, so sub-systems can pass a
/// frame through encoders without cloning its pixel allocation.
#[derive(Clone, Debug)]
pub struct Frame {
    size: PixelSize,
    stride: usize,
    rgba: Arc<[u8]>,
    color_space: ColorSpace,
    alpha_mode: AlphaMode,
    generation: u64,
    damage: Damage,
}

impl Frame {
    /// Builds a tightly packed sRGB frame.
    pub fn new_rgba8(size: PixelSize, rgba: impl Into<Arc<[u8]>>) -> Result<Self> {
        Self::with_stride(size, size.width as usize * 4, rgba)
    }

    /// Builds a frame with an explicit byte stride.
    pub fn with_stride(size: PixelSize, stride: usize, rgba: impl Into<Arc<[u8]>>) -> Result<Self> {
        let rgba = rgba.into();
        let row_bytes = size.width as usize * 4;
        if stride < row_bytes {
            return Err(Error::InvalidFrameData {
                expected: row_bytes,
                actual: stride,
            });
        }
        let expected = stride.saturating_mul(size.height as usize);
        if rgba.len() < expected {
            return Err(Error::InvalidFrameData {
                expected,
                actual: rgba.len(),
            });
        }
        Ok(Self {
            size,
            stride,
            rgba,
            color_space: ColorSpace::Srgb,
            alpha_mode: AlphaMode::Straight,
            generation: 0,
            damage: Damage::Full,
        })
    }

    /// Convenience constructor for the historical `Vec<[u8; 4]>` shape.
    pub fn from_pixels(size: PixelSize, pixels: Vec<[u8; 4]>) -> Result<Self> {
        let rgba = bytemuck::cast_slice(&pixels).to_vec();
        Self::new_rgba8(size, rgba)
    }

    /// Sets color and alpha metadata.
    #[must_use]
    pub fn with_color(mut self, color_space: ColorSpace, alpha_mode: AlphaMode) -> Self {
        self.color_space = color_space;
        self.alpha_mode = alpha_mode;
        self
    }

    /// Sets generation and damage metadata.
    #[must_use]
    pub fn with_update(mut self, generation: u64, damage: Damage) -> Self {
        self.generation = generation;
        self.damage = damage;
        self
    }

    /// Physical pixel dimensions.
    #[must_use]
    pub fn size(&self) -> PixelSize {
        self.size
    }

    /// Width in pixels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.size.width
    }

    /// Height in pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.size.height
    }

    /// Bytes between starts of adjacent rows.
    #[must_use]
    pub fn stride(&self) -> usize {
        self.stride
    }

    /// Complete underlying allocation, including row padding if present.
    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.rgba
    }

    /// Returns one row without its padding.
    #[must_use]
    pub fn row(&self, y: u32) -> &[u8] {
        let y = y.min(self.size.height - 1) as usize;
        let start = y * self.stride;
        &self.rgba[start..start + self.size.width as usize * 4]
    }

    /// Returns one clamped pixel.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let x = x.min(self.size.width - 1) as usize;
        let row = self.row(y);
        let p = &row[x * 4..x * 4 + 4];
        [p[0], p[1], p[2], p[3]]
    }

    /// Copies a strided frame into tightly packed RGBA bytes when needed.
    #[must_use]
    pub fn tightly_packed(&self) -> std::borrow::Cow<'_, [u8]> {
        let row_bytes = self.size.width as usize * 4;
        if self.stride == row_bytes {
            return std::borrow::Cow::Borrowed(&self.rgba[..row_bytes * self.height() as usize]);
        }
        let mut out = Vec::with_capacity(row_bytes * self.height() as usize);
        for y in 0..self.height() {
            out.extend_from_slice(self.row(y));
        }
        std::borrow::Cow::Owned(out)
    }

    /// Frame generation supplied by the producer.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Damage supplied by the producer.
    #[must_use]
    pub fn damage(&self) -> &Damage {
        &self.damage
    }

    /// Declared color space.
    #[must_use]
    pub fn color_space(&self) -> ColorSpace {
        self.color_space
    }

    /// Declared alpha representation.
    #[must_use]
    pub fn alpha_mode(&self) -> AlphaMode {
        self.alpha_mode
    }
}
