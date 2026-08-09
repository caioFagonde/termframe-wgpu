use super::Placement;
use crate::Frame;
use std::fmt::Write;

#[derive(Clone, Copy)]
pub enum Mode {
    Quadrant,
    Braille,
}

#[derive(Clone, Copy)]
pub(crate) struct Cell {
    pub glyph: char,
    pub foreground: [u8; 3],
    pub background: [u8; 3],
}

pub fn encode(frame: &Frame, placement: Placement, mode: Mode) -> Vec<u8> {
    let columns = usize::from(placement.columns.max(1));
    let rows = usize::from(placement.rows.max(1));
    let mut output = String::with_capacity(columns * rows * 28);
    output.push_str("\x1b7");
    for row in 0..rows {
        let _ = write!(
            output,
            "\x1b[{};{}H\x1b[0m",
            usize::from(placement.row) + row,
            placement.column
        );
        let mut last_fg = None;
        let mut last_bg = None;
        for column in 0..columns {
            let cell = sample_cell(frame, column, row, columns, rows, mode);
            if last_fg != Some(cell.foreground) {
                let [r, g, b] = cell.foreground;
                let _ = write!(output, "\x1b[38;2;{r};{g};{b}m");
                last_fg = Some(cell.foreground);
            }
            if last_bg != Some(cell.background) {
                let [r, g, b] = cell.background;
                let _ = write!(output, "\x1b[48;2;{r};{g};{b}m");
                last_bg = Some(cell.background);
            }
            output.push(cell.glyph);
        }
    }
    output.push_str("\x1b[0m\x1b8");
    output.into_bytes()
}

pub(crate) fn sample_cell(
    frame: &Frame,
    column: usize,
    row: usize,
    columns: usize,
    rows: usize,
    mode: Mode,
) -> Cell {
    let (sw, sh) = match mode {
        Mode::Quadrant => (2, 2),
        Mode::Braille => (2, 4),
    };
    let mut samples = Vec::with_capacity(sw * sh);
    for sy in 0..sh {
        for sx in 0..sw {
            let x = (((column * sw + sx) as f64 + 0.5) * f64::from(frame.width())
                / (columns * sw) as f64)
                .floor() as u32;
            let y = (((row * sh + sy) as f64 + 0.5) * f64::from(frame.height())
                / (rows * sh) as f64)
                .floor() as u32;
            let pixel = frame.pixel(x, y);
            samples.push([pixel[0], pixel[1], pixel[2]]);
        }
    }
    let (mask, foreground, background) = cluster_two(&samples);
    let glyph = match mode {
        Mode::Quadrant => [
            ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
        ][mask as usize],
        Mode::Braille => {
            let mut dots = 0u8;
            let map = [0, 3, 1, 4, 2, 5, 6, 7];
            for (sample, dot) in map.into_iter().enumerate() {
                if mask & (1 << sample) != 0 {
                    dots |= 1 << dot;
                }
            }
            char::from_u32(0x2800 + u32::from(dots)).unwrap_or(' ')
        }
    };
    Cell {
        glyph,
        foreground,
        background,
    }
}

fn cluster_two(samples: &[[u8; 3]]) -> (u8, [u8; 3], [u8; 3]) {
    let mut farthest = (0, 0, 0u32);
    for a in 0..samples.len() {
        for b in a + 1..samples.len() {
            let distance = rgb_distance(samples[a], samples[b]);
            if distance > farthest.2 {
                farthest = (a, b, distance);
            }
        }
    }
    if farthest.2 < 768 {
        let average = average(samples, u8::MAX, true);
        return (((1u16 << samples.len()) - 1) as u8, average, average);
    }
    let mut foreground = samples[farthest.0];
    let mut background = samples[farthest.1];
    let mut mask = 0;
    for _ in 0..3 {
        mask = assign(samples, foreground, background);
        foreground = average(samples, mask, true);
        background = average(samples, mask, false);
    }
    // Prefer fewer foreground dots/blocks; swapping colors preserves the image.
    let bits = mask.count_ones() as usize;
    if bits > samples.len() / 2 {
        let all = ((1u16 << samples.len()) - 1) as u8;
        (all ^ mask, background, foreground)
    } else {
        (mask, foreground, background)
    }
}

fn assign(samples: &[[u8; 3]], foreground: [u8; 3], background: [u8; 3]) -> u8 {
    samples.iter().enumerate().fold(0, |mask, (index, &color)| {
        if rgb_distance(color, foreground) <= rgb_distance(color, background) {
            mask | (1 << index)
        } else {
            mask
        }
    })
}

fn average(samples: &[[u8; 3]], mask: u8, selected: bool) -> [u8; 3] {
    let mut sum = [0u32; 3];
    let mut count = 0;
    for (index, color) in samples.iter().enumerate() {
        if ((mask & (1 << index)) != 0) == selected {
            sum[0] += u32::from(color[0]);
            sum[1] += u32::from(color[1]);
            sum[2] += u32::from(color[2]);
            count += 1;
        }
    }
    if count == 0 {
        return [0; 3];
    }
    [
        (sum[0] / count) as u8,
        (sum[1] / count) as u8,
        (sum[2] / count) as u8,
    ]
}

fn rgb_distance(a: [u8; 3], b: [u8; 3]) -> u32 {
    let dr = i32::from(a[0]) - i32::from(b[0]);
    let dg = i32::from(a[1]) - i32::from(b[1]);
    let db = i32::from(a[2]) - i32::from(b[2]);
    (dr * dr + dg * dg + db * db) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadrant_preserves_two_colors() {
        let mut pixels = Vec::new();
        for color in [
            [255, 0, 0, 255],
            [0, 0, 255, 255],
            [0, 0, 255, 255],
            [255, 0, 0, 255],
        ] {
            pixels.extend_from_slice(&color);
        }
        let frame = Frame::new_rgba8(crate::PixelSize::new(2, 2).unwrap(), pixels).unwrap();
        let cell = sample_cell(&frame, 0, 0, 1, 1, Mode::Quadrant);
        assert!(matches!(cell.glyph, '▞' | '▚'));
        assert_ne!(cell.foreground, cell.background);
    }
}
