//! Backend-independent conversion from terminal cells to render resolution.

use crate::frame::PixelSize;

/// Character-cell dimensions of the destination panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TerminalCells {
    /// Columns.
    pub columns: u16,
    /// Rows.
    pub rows: u16,
}

/// Policy for selecting an offscreen resolution.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ResolutionPolicy {
    /// Desired source pixels per terminal column.
    pub pixels_per_column: f32,
    /// Desired source pixels per terminal row.
    pub pixels_per_row: f32,
    /// Lower bound after scaling.
    pub minimum: PixelSize,
    /// Upper bound after scaling.
    pub maximum: PixelSize,
    /// Round each axis up to this multiple for stable allocations.
    pub allocation_quantum: u32,
}

impl Default for ResolutionPolicy {
    fn default() -> Self {
        Self {
            pixels_per_column: 8.0,
            pixels_per_row: 16.0,
            minimum: PixelSize {
                width: 64,
                height: 64,
            },
            maximum: PixelSize {
                width: 1_600,
                height: 1_200,
            },
            allocation_quantum: 16,
        }
    }
}

impl ResolutionPolicy {
    /// Selects a stable physical resolution without consulting the presenter.
    #[must_use]
    pub fn resolve(self, cells: TerminalCells) -> PixelSize {
        let quantum = self.allocation_quantum.max(1);
        let quantize = |value: f32, min: u32, max: u32| {
            let raw = value.ceil().max(1.0) as u32;
            raw.div_ceil(quantum)
                .saturating_mul(quantum)
                .clamp(min, max.max(min))
        };
        PixelSize {
            width: quantize(
                f32::from(cells.columns) * self.pixels_per_column,
                self.minimum.width,
                self.maximum.width,
            ),
            height: quantize(
                f32::from(cells.rows) * self.pixels_per_row,
                self.minimum.height,
                self.maximum.height,
            ),
        }
    }
}
