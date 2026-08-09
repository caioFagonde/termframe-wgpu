//! Surface-free adapter/device setup, offscreen targets, uploads, and readback.

mod context;
mod profiler;
mod target;
mod texture;

pub use context::{GpuCapabilities, GpuConfig, HeadlessGpu};
pub use profiler::GpuTimer;
pub use target::{FrameTimings, OffscreenTarget, ReadbackTicket, TargetConfig, TargetViews};
pub use texture::{GpuTexture, TextureUpload};
