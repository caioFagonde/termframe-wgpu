//! Encode a synthetic frame through any supported terminal backend.
//!
//! `cargo run --example terminal_demo -- auto` paints to stdout. Use
//! `--payload /tmp/frame.esc` as the second/third arguments to avoid drawing.

use std::io::Write;
use termframe_wgpu::{
    Backend, Damage, Frame, PixelSize, Placement, Presenter, TerminalCapabilities,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let preferred = match args.first().map_or("auto", String::as_str) {
        "kitty" => Backend::Kitty,
        "iterm" => Backend::Iterm2,
        "sixel" => Backend::Sixel,
        "quadrant" => Backend::Quadrant,
        "braille" => Backend::Braille,
        _ => Backend::Auto,
    };
    let capabilities = TerminalCapabilities::detect();
    let mut presenter = Presenter::new(preferred, &capabilities);
    let frame = test_card(PixelSize::new(480, 288)?)?;
    let presentation = presenter.present(
        &frame,
        Placement {
            columns: 80,
            rows: 24,
            tmux_passthrough: capabilities.tmux,
            ..Placement::default()
        },
    )?;

    if let Some(index) = args.iter().position(|arg| arg == "--payload")
        && let Some(path) = args.get(index + 1)
    {
        std::fs::write(path, &presentation.bytes)?;
        eprintln!(
            "backend={} payload={} bytes path={path}",
            presentation.backend.label(),
            presentation.encoded_bytes
        );
        return Ok(());
    }
    std::io::stdout().write_all(&presentation.bytes)?;
    eprintln!(
        "\nbackend={} payload={} bytes",
        presentation.backend.label(),
        presentation.encoded_bytes
    );
    Ok(())
}

fn test_card(size: PixelSize) -> termframe_wgpu::Result<Frame> {
    let mut pixels = Vec::with_capacity(size.area() * 4);
    for y in 0..size.height {
        for x in 0..size.width {
            let u = x as f32 / size.width as f32;
            let v = y as f32 / size.height as f32;
            let grid = u32::from(x % 48 < 2 || y % 48 < 2) as f32;
            let wave = ((u * 19.0 + v * 11.0).sin() * 0.5 + 0.5).powf(3.0);
            pixels.extend_from_slice(&[
                (255.0 * (0.12 + 0.78 * wave + 0.1 * grid).min(1.0)) as u8,
                (255.0 * (0.10 + 0.72 * (1.0 - v) + 0.14 * grid).min(1.0)) as u8,
                (255.0 * (0.18 + 0.72 * u + 0.1 * grid).min(1.0)) as u8,
                255,
            ]);
        }
    }
    Frame::new_rgba8(size, pixels).map(|frame| frame.with_update(1, Damage::Full))
}
