use super::{Placement, png};
use crate::{Frame, Result};
use base64::Engine;

pub fn encode(frame: &Frame, placement: Placement) -> Result<Vec<u8>> {
    let png = png::encode(frame)?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&png);
    let header = format!(
        "\x1b]1337;File=name=dGVybWZyYW1lLnBuZw==;inline=1;size={};width={};height={};preserveAspectRatio=0:",
        png.len(),
        placement.columns.max(1),
        placement.rows.max(1),
    );
    let mut output = Vec::with_capacity(header.len() + encoded.len() + 2);
    output.extend_from_slice(header.as_bytes());
    output.extend_from_slice(encoded.as_bytes());
    output.push(0x07);
    Ok(output)
}
