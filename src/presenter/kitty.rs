use super::{Placement, png};
use crate::{Frame, Result};
use base64::Engine;

/// Payload representation sent through Kitty graphics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KittyEncoding {
    /// PNG is usually much smaller for satellite imagery and dashboards.
    #[default]
    Png,
    /// Raw RGBA avoids compression latency for tiny or rapidly changing frames.
    RawRgba,
}

pub fn encode(
    frame: &Frame,
    placement: Placement,
    image_id: u32,
    encoding: KittyEncoding,
) -> Result<Vec<u8>> {
    let (format, bytes) = match encoding {
        KittyEncoding::Png => (100, png::encode(frame)?),
        KittyEncoding::RawRgba => (32, frame.tightly_packed().into_owned()),
    };
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    let chunks = encoded.as_bytes().chunks(4096).collect::<Vec<_>>();
    let mut output = Vec::with_capacity(encoded.len() + chunks.len() * 32);
    for (index, chunk) in chunks.iter().enumerate() {
        let more = u8::from(index + 1 < chunks.len());
        output.extend_from_slice(b"\x1b_G");
        if index == 0 {
            let header = format!(
                "a=T,t=d,f={format},s={},v={},i={image_id},c={},r={},C=1,q=2,z={},m={more};",
                frame.width(),
                frame.height(),
                placement.columns.max(1),
                placement.rows.max(1),
                placement.z_index,
            );
            output.extend_from_slice(header.as_bytes());
        } else {
            output.extend_from_slice(format!("m={more};").as_bytes());
        }
        output.extend_from_slice(chunk);
        output.extend_from_slice(b"\x1b\\");
    }
    Ok(output)
}

pub fn delete(image_id: u32) -> Vec<u8> {
    format!("\x1b_Ga=d,d=i,i={}\x1b\\", image_id.max(1)).into_bytes()
}
