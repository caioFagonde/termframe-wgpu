//! Terminal capability discovery and framebuffer presentation protocols.

mod capabilities;
mod iterm;
mod kitty;
mod png;
mod sixel;
mod unicode;

#[cfg(feature = "ratatui")]
pub mod ratatui;

pub use capabilities::{ProtocolSupport, TerminalCapabilities, TerminalProbe};
pub use kitty::KittyEncoding;

use crate::{Frame, Result};

/// Terminal framebuffer backend.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Backend {
    /// Select from detected capabilities.
    #[default]
    Auto,
    /// Kitty graphics protocol (also implemented by Ghostty and `WezTerm`).
    Kitty,
    /// iTerm2 OSC 1337 inline image.
    Iterm2,
    /// DEC Sixel bitmap protocol.
    Sixel,
    /// Two-color 2×2 Unicode quadrant cells.
    Quadrant,
    /// Two-color 2×4 Unicode Braille cells.
    Braille,
}

impl Backend {
    /// Human-readable diagnostic label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Kitty => "kitty-graphics",
            Self::Iterm2 => "iterm2-inline",
            Self::Sixel => "sixel",
            Self::Quadrant => "quadrant-24bit",
            Self::Braille => "braille-24bit",
        }
    }

    /// Whether payload geometry is made of physical pixels.
    #[must_use]
    pub fn is_pixel(self) -> bool {
        matches!(self, Self::Kitty | Self::Iterm2 | Self::Sixel)
    }
}

/// Character-cell destination and protocol transport options.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    /// One-based column.
    pub column: u16,
    /// One-based row.
    pub row: u16,
    /// Destination width in character cells.
    pub columns: u16,
    /// Destination height in character cells.
    pub rows: u16,
    /// Wrap graphics payloads in tmux DCS passthrough.
    pub tmux_passthrough: bool,
    /// Kitty image z-index.
    pub z_index: i32,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            column: 1,
            row: 1,
            columns: 80,
            rows: 24,
            tmux_passthrough: false,
            z_index: 0,
        }
    }
}

/// Encoded terminal update plus accounting data.
#[derive(Clone, Debug)]
pub struct Presentation {
    /// Concrete backend used.
    pub backend: Backend,
    /// Bytes ready to write atomically to the terminal output stream.
    pub bytes: Vec<u8>,
    /// Source generation.
    pub generation: u64,
    /// Encoded byte count before any caller I/O buffering.
    pub encoded_bytes: usize,
}

/// Stateful terminal presenter. Image identifiers remain stable across frames
/// and clear operations target only this presenter's resources.
pub struct Presenter {
    backend: Backend,
    kitty_encoding: KittyEncoding,
    image_id: u32,
    sixel_dither: bool,
    cell_pixels: Option<crate::PixelSize>,
}

impl Presenter {
    /// Creates a presenter. `Auto` uses the current environment and any protocol
    /// confirmations already added to `capabilities`.
    #[must_use]
    pub fn new(preferred: Backend, capabilities: &TerminalCapabilities) -> Self {
        let backend = if preferred == Backend::Auto {
            capabilities.recommended()
        } else {
            preferred
        };
        Self {
            backend,
            kitty_encoding: KittyEncoding::Png,
            image_id: 0x5446_0001,
            sixel_dither: true,
            cell_pixels: capabilities.cell_pixels,
        }
    }

    /// Selects raw RGBA or compressed PNG for Kitty transmission.
    #[must_use]
    pub fn with_kitty_encoding(mut self, encoding: KittyEncoding) -> Self {
        self.kitty_encoding = encoding;
        self
    }

    /// Selects the application-owned Kitty image id.
    #[must_use]
    pub fn with_image_id(mut self, image_id: u32) -> Self {
        self.image_id = image_id.max(1);
        self
    }

    /// Enables/disables ordered dithering in the Sixel 6×6×6 palette.
    #[must_use]
    pub fn with_sixel_dither(mut self, enabled: bool) -> Self {
        self.sixel_dither = enabled;
        self
    }

    /// Concrete selected backend.
    #[must_use]
    pub fn backend(&self) -> Backend {
        self.backend
    }

    /// Encodes one positioned update without performing I/O.
    pub fn present(&mut self, frame: &Frame, placement: Placement) -> Result<Presentation> {
        let payload = match self.backend {
            Backend::Kitty => kitty::encode(frame, placement, self.image_id, self.kitty_encoding)?,
            Backend::Iterm2 => iterm::encode(frame, placement)?,
            Backend::Sixel => sixel::encode(frame, placement, self.sixel_dither, self.cell_pixels),
            Backend::Quadrant => unicode::encode(frame, placement, unicode::Mode::Quadrant),
            Backend::Braille => unicode::encode(frame, placement, unicode::Mode::Braille),
            Backend::Auto => unreachable!("resolved by constructor"),
        };
        let bytes = if placement.tmux_passthrough && self.backend.is_pixel() {
            position_and_wrap(&payload, placement, true)
        } else if self.backend.is_pixel() {
            position_and_wrap(&payload, placement, false)
        } else {
            payload
        };
        let encoded_bytes = bytes.len();
        Ok(Presentation {
            backend: self.backend,
            bytes,
            generation: frame.generation(),
            encoded_bytes,
        })
    }

    /// Clears resources owned by this presenter where the protocol supports it.
    #[must_use]
    pub fn clear(&self, tmux_passthrough: bool) -> Vec<u8> {
        let payload = match self.backend {
            Backend::Kitty => kitty::delete(self.image_id),
            _ => return Vec::new(),
        };
        if tmux_passthrough {
            tmux_wrap(&payload)
        } else {
            payload
        }
    }
}

fn position_and_wrap(payload: &[u8], placement: Placement, tmux: bool) -> Vec<u8> {
    let payload = if tmux {
        tmux_wrap(payload)
    } else {
        payload.to_vec()
    };
    let mut out = Vec::with_capacity(payload.len() + 32);
    out.extend_from_slice(b"\x1b7");
    out.extend_from_slice(format!("\x1b[{};{}H", placement.row, placement.column).as_bytes());
    out.extend_from_slice(&payload);
    out.extend_from_slice(b"\x1b8");
    out
}

fn tmux_wrap(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() * 2 + 9);
    out.extend_from_slice(b"\x1bPtmux;");
    for &byte in payload {
        if byte == 0x1b {
            out.push(0x1b);
        }
        out.push(byte);
    }
    out.extend_from_slice(b"\x1b\\");
    out
}
