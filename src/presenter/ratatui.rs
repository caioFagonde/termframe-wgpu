//! Optional direct painting into a ratatui cell buffer.

use super::{Backend, unicode};
use crate::Frame;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
};

/// Paints a quadrant/Braille frame directly into `buf`.
pub fn paint(frame: &Frame, area: Rect, buf: &mut Buffer, backend: Backend) {
    let mode = match backend {
        Backend::Braille => unicode::Mode::Braille,
        _ => unicode::Mode::Quadrant,
    };
    for row in 0..usize::from(area.height) {
        for column in 0..usize::from(area.width) {
            let cell = unicode::sample_cell(
                frame,
                column,
                row,
                usize::from(area.width),
                usize::from(area.height),
                mode,
            );
            let foreground = cell.foreground;
            let background = cell.background;
            buf[(area.x + column as u16, area.y + row as u16)]
                .set_char(cell.glyph)
                .set_style(
                    Style::new()
                        .fg(Color::Rgb(foreground[0], foreground[1], foreground[2]))
                        .bg(Color::Rgb(background[0], background[1], background[2])),
                );
        }
    }
}
