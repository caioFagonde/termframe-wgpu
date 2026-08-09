//! A surface-free GPU-to-terminal rendering toolkit.
//!
//! `termframe-wgpu` keeps application geometry independent of the terminal
//! transport:
//!
//! ```text
//! scene / compute / render passes
//!              ↓
//!       offscreen wgpu target
//!              ↓
//!          RGBA frame
//!              ↓
//! Kitty · iTerm2 · Sixel · Unicode
//! ```
//!
//! It deliberately has no `winit`, desktop window, or swapchain. Applications
//! may use the built-in layer compositor or record arbitrary wgpu commands into
//! an [`OffscreenTarget`].

pub mod compositor;
pub mod dirty;
pub mod error;
pub mod frame;
pub mod gpu;
pub mod graph;
#[cfg(feature = "terminal")]
pub mod presenter;
pub mod resolution;
pub mod shader;

pub use compositor::{BlendMode, Compositor, Layer, LayerId, LayerTransform};
pub use dirty::{DirtyGenerations, Generation};
pub use error::{Error, Result};
pub use frame::{AlphaMode, ColorSpace, Damage, Frame, PixelRect, PixelSize};
pub use gpu::{GpuConfig, HeadlessGpu, OffscreenTarget, TargetConfig};
pub use graph::{
    AccessMode, FrameGraph, GraphPass, PassId, RenderPlan, ResourceAccess, ResourceId,
};
#[cfg(feature = "terminal")]
pub use presenter::{Backend, Placement, Presentation, Presenter, TerminalCapabilities};
pub use resolution::{ResolutionPolicy, TerminalCells};

/// The color format guaranteed by the built-in offscreen target and compositor.
pub const OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
