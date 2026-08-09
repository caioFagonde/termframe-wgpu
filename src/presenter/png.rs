use crate::{Frame, Result};
use std::io::Cursor;

pub fn encode(frame: &Frame) -> Result<Vec<u8>> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut encoder = png::Encoder::new(&mut cursor, frame.width(), frame.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Balanced);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&frame.tightly_packed())?;
        writer.finish()?;
    }
    Ok(cursor.into_inner())
}
