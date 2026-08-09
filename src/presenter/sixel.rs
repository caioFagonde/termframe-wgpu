use super::Placement;
use crate::{Frame, PixelSize};
use std::collections::{BTreeMap, BTreeSet};

pub fn encode(
    frame: &Frame,
    placement: Placement,
    dither: bool,
    cell_pixels: Option<PixelSize>,
) -> Vec<u8> {
    let target = cell_pixels.map_or(frame.size(), |cell| PixelSize {
        width: u32::from(placement.columns.max(1)).saturating_mul(cell.width),
        height: u32::from(placement.rows.max(1)).saturating_mul(cell.height),
    });
    let width = target.width as usize;
    let height = target.height as usize;
    let mut indices = vec![0u8; width * height];
    let mut used = BTreeSet::new();
    for y in 0..height {
        for x in 0..width {
            let p = bilinear_sample(frame, x, y, width, height);
            let index = quantize(p, x, y, dither);
            indices[y * width + x] = index;
            used.insert(index);
        }
    }

    let mut output = Vec::with_capacity(width * height / 2);
    output.extend_from_slice(b"\x1bP0;1;0q");
    output.extend_from_slice(format!("\"1;1;{width};{height}").as_bytes());
    for &index in &used {
        let (r, g, b) = palette(index);
        output.extend_from_slice(
            format!("#{index};2;{};{};{}", percent(r), percent(g), percent(b)).as_bytes(),
        );
    }

    for band_y in (0..height).step_by(6) {
        let mut masks = BTreeMap::<u8, Vec<u8>>::new();
        for &index in &used {
            masks.insert(index, vec![0; width]);
        }
        for dy in 0..6 {
            let y = band_y + dy;
            if y >= height {
                break;
            }
            for x in 0..width {
                masks.get_mut(&indices[y * width + x]).unwrap()[x] |= 1 << dy;
            }
        }
        for (&index, mask) in &masks {
            let Some(last) = mask.iter().rposition(|&value| value != 0) else {
                continue;
            };
            output.extend_from_slice(format!("#{index}").as_bytes());
            encode_run_length(&mask[..=last], &mut output);
            output.push(b'$');
        }
        output.push(b'-');
    }
    output.extend_from_slice(b"\x1b\\");
    output
}

fn bilinear_sample(frame: &Frame, x: usize, y: usize, width: usize, height: usize) -> [u8; 4] {
    let source_x = ((x as f64 + 0.5) * f64::from(frame.width()) / width as f64 - 0.5)
        .clamp(0.0, f64::from(frame.width() - 1));
    let source_y = ((y as f64 + 0.5) * f64::from(frame.height()) / height as f64 - 0.5)
        .clamp(0.0, f64::from(frame.height() - 1));
    let x0 = source_x.floor() as u32;
    let y0 = source_y.floor() as u32;
    let x1 = (x0 + 1).min(frame.width() - 1);
    let y1 = (y0 + 1).min(frame.height() - 1);
    let tx = source_x.fract();
    let ty = source_y.fract();
    let pixels = [
        frame.pixel(x0, y0),
        frame.pixel(x1, y0),
        frame.pixel(x0, y1),
        frame.pixel(x1, y1),
    ];
    let mut output = [0; 4];
    for channel in 0..4 {
        let top = f64::from(pixels[0][channel]) * (1.0 - tx) + f64::from(pixels[1][channel]) * tx;
        let bottom =
            f64::from(pixels[2][channel]) * (1.0 - tx) + f64::from(pixels[3][channel]) * tx;
        output[channel] = (top * (1.0 - ty) + bottom * ty).round() as u8;
    }
    output
}

fn quantize(pixel: [u8; 4], x: usize, y: usize, dither: bool) -> u8 {
    const BAYER: [[i16; 4]; 4] = [
        [-8, 0, -6, 2],
        [4, -4, 6, -2],
        [-5, 3, -7, 1],
        [7, -1, 5, -3],
    ];
    let adjustment = if dither { BAYER[y % 4][x % 4] * 2 } else { 0 };
    let channel = |value: u8| {
        let adjusted = (i16::from(value) + adjustment).clamp(0, 255) as u16;
        ((adjusted * 5 + 127) / 255) as u8
    };
    channel(pixel[0]) * 36 + channel(pixel[1]) * 6 + channel(pixel[2])
}

fn palette(index: u8) -> (u8, u8, u8) {
    let r = index / 36;
    let g = (index % 36) / 6;
    let b = index % 6;
    (r * 51, g * 51, b * 51)
}

fn percent(value: u8) -> u16 {
    (u16::from(value) * 100 + 127) / 255
}

fn encode_run_length(values: &[u8], output: &mut Vec<u8>) {
    let mut start = 0;
    while start < values.len() {
        let value = values[start];
        let mut end = start + 1;
        while end < values.len() && values[end] == value {
            end += 1;
        }
        let count = end - start;
        let sixel = value + 63;
        if count >= 4 {
            output.extend_from_slice(format!("!{count}").as_bytes());
            output.push(sixel);
        } else {
            output.extend(std::iter::repeat_n(sixel, count));
        }
        start = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixel_has_raster_and_terminator() {
        let frame =
            Frame::new_rgba8(crate::PixelSize::new(2, 2).unwrap(), vec![255; 2 * 2 * 4]).unwrap();
        let encoded = encode(&frame, Placement::default(), false, None);
        assert!(encoded.starts_with(b"\x1bP0;1;0q\"1;1;2;2"));
        assert!(encoded.ends_with(b"\x1b\\"));
    }
}
