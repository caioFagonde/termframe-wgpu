//! Error types shared by the GPU and terminal halves of the crate.

/// Crate-local result alias.
pub type Result<T> = std::result::Result<T, Error>;

/// Errors surfaced by `termframe-wgpu`.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A framebuffer or target dimension was zero or exceeded a device limit.
    #[error("invalid dimensions {width}x{height}: {reason}")]
    InvalidDimensions {
        /// Requested width.
        width: u32,
        /// Requested height.
        height: u32,
        /// Why the dimensions are invalid.
        reason: &'static str,
    },

    /// Pixel data does not match the declared dimensions and stride.
    #[error("invalid frame data: expected at least {expected} bytes, got {actual}")]
    InvalidFrameData {
        /// Minimum byte count.
        expected: usize,
        /// Actual byte count.
        actual: usize,
    },

    /// No headless adapter met the requested constraints.
    #[error("no compatible headless GPU adapter was found")]
    NoAdapter,

    /// Logical device creation failed.
    #[error("requesting a wgpu device failed: {0}")]
    RequestDevice(#[from] wgpu::RequestDeviceError),

    /// Waiting for GPU work failed.
    #[error("polling the wgpu device failed: {0}")]
    Poll(#[from] wgpu::PollError),

    /// Mapping a staging buffer failed.
    #[error("GPU readback mapping failed: {0}")]
    BufferMap(#[from] wgpu::BufferAsyncError),

    /// Accessing the mapped byte range failed.
    #[error("GPU mapped range is unavailable: {0}")]
    MapRange(#[from] wgpu::MapRangeError),

    /// A map callback disappeared without returning a result.
    #[error("GPU readback callback channel closed")]
    ReadbackChannel,

    /// WGSL did not parse or validate.
    #[error("shader `{label}` is invalid: {message}")]
    Shader {
        /// Shader label/path.
        label: String,
        /// Parser or validator diagnostic.
        message: String,
    },

    /// A render-graph dependency is missing or cyclic.
    #[error("render graph is invalid: {0}")]
    Graph(String),

    /// A terminal backend rejected the frame or options.
    #[error("terminal presentation failed: {0}")]
    Presentation(String),

    /// PNG encoding failed.
    #[cfg(feature = "terminal")]
    #[error("PNG encoding failed: {0}")]
    Png(#[from] png::EncodingError),
}
