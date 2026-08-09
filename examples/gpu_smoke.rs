//! End-to-end headless GPU + compositor + readback example.
//!
//! Writes `/tmp/termframe-wgpu-smoke.ppm` unless a path is supplied as the
//! first argument.

use std::{fs, time::Duration};
use termframe_wgpu::{
    BlendMode, Compositor, Frame, GpuConfig, Layer, LayerId, OffscreenTarget, PixelSize,
    TargetConfig, gpu::GpuTimer,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let gpu = termframe_wgpu::HeadlessGpu::new(&GpuConfig::default())?;
    let info = &gpu.capabilities().adapter;
    println!(
        "adapter={} backend={:?} type={:?} driver={}",
        info.name, info.backend, info.device_type, info.driver
    );

    let size = PixelSize::new(640, 400)?;
    let mut target = OffscreenTarget::new(
        &gpu,
        TargetConfig {
            size,
            depth: false,
            sample_count: 4,
            ..TargetConfig::default()
        },
    )?;
    let mut compositor = Compositor::new(&gpu, 4)?;
    let background = gradient(size)?;
    let overlay = rings(size)?;
    let layers = [
        Layer {
            blend: BlendMode::Replace,
            ..Layer::new(LayerId(1), &background)
        },
        Layer {
            z_index: 1,
            opacity: 0.88,
            ..Layer::new(LayerId(2), &overlay)
        },
    ];
    let timer = GpuTimer::new(&gpu);
    let (frame, timings) = target.render_blocking(&gpu, |encoder, views| {
        if let Some(timer) = &timer {
            timer.begin(encoder);
        }
        compositor.encode(
            &gpu,
            encoder,
            views,
            wgpu::Color {
                r: 0.005,
                g: 0.008,
                b: 0.015,
                a: 1.0,
            },
            &layers,
        )?;
        if let Some(timer) = &timer {
            timer.end_and_resolve(encoder);
        }
        Ok(())
    })?;
    let gpu_time = timer
        .as_ref()
        .map(|timer| timer.read_blocking(&gpu, Duration::from_secs(2)))
        .transpose()?;

    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "/tmp/termframe-wgpu-smoke.ppm".to_owned());
    write_ppm(&output, &frame)?;
    let checksum = frame
        .data()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    println!(
        "frame={}x{} generation={} checksum={checksum:016x}",
        frame.width(),
        frame.height(),
        frame.generation()
    );
    println!(
        "encode_submit={:?} gpu_map={:?} repack={:?} gpu_timestamp={:?}",
        timings.encode_submit, timings.gpu_and_map, timings.repack, gpu_time
    );
    println!("wrote {output}");
    Ok(())
}

fn gradient(size: PixelSize) -> termframe_wgpu::Result<Frame> {
    let mut pixels = Vec::with_capacity(size.area() * 4);
    for y in 0..size.height {
        for x in 0..size.width {
            let u = x as f32 / (size.width - 1) as f32;
            let v = y as f32 / (size.height - 1) as f32;
            pixels.extend_from_slice(&[
                (8.0 + 35.0 * u) as u8,
                (18.0 + 100.0 * (1.0 - v)) as u8,
                (38.0 + 120.0 * u * v) as u8,
                255,
            ]);
        }
    }
    Frame::new_rgba8(size, pixels).map(|frame| frame.with_update(1, termframe_wgpu::Damage::Full))
}

fn rings(size: PixelSize) -> termframe_wgpu::Result<Frame> {
    let mut pixels = Vec::with_capacity(size.area() * 4);
    let aspect = size.width as f32 / size.height as f32;
    for y in 0..size.height {
        for x in 0..size.width {
            let px = (x as f32 / size.width as f32 - 0.5) * aspect;
            let py = y as f32 / size.height as f32 - 0.5;
            let radius = (px * px + py * py).sqrt();
            let angle = py.atan2(px);
            let band = ((radius * 34.0 + angle * 2.0).sin() * 0.5 + 0.5).powf(8.0);
            let glow = ((0.42 - radius).max(0.0) / 0.42).powf(2.2);
            pixels.extend_from_slice(&[
                (220.0 * band + 45.0 * glow) as u8,
                (35.0 * band + 235.0 * glow) as u8,
                (240.0 * band + 170.0 * glow) as u8,
                (210.0 * band.max(glow * 0.55)) as u8,
            ]);
        }
    }
    Frame::new_rgba8(size, pixels).map(|frame| frame.with_update(1, termframe_wgpu::Damage::Full))
}

fn write_ppm(path: &str, frame: &Frame) -> std::io::Result<()> {
    let mut output = format!("P6\n{} {}\n255\n", frame.width(), frame.height()).into_bytes();
    output.reserve(frame.size().area() * 3);
    for y in 0..frame.height() {
        for pixel in frame.row(y).chunks_exact(4) {
            output.extend_from_slice(&pixel[..3]);
        }
    }
    fs::write(path, output)
}
