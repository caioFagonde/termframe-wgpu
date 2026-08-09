//! CPU transport benchmarks; no terminal I/O is performed.
#![allow(missing_docs)]

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use termframe_wgpu::{
    Backend, Damage, Frame, PixelSize, Placement, Presenter, TerminalCapabilities,
};

fn frame() -> Frame {
    let size = PixelSize::new(800, 600).unwrap();
    let mut rgba = Vec::with_capacity(size.area() * 4);
    for y in 0..size.height {
        for x in 0..size.width {
            rgba.extend_from_slice(&[(x % 256) as u8, (y % 256) as u8, ((x ^ y) % 256) as u8, 255]);
        }
    }
    Frame::new_rgba8(size, rgba)
        .unwrap()
        .with_update(1, Damage::Full)
}

fn presenters(criterion: &mut Criterion) {
    let frame = frame();
    let capabilities = TerminalCapabilities::detect();
    let placement = Placement {
        columns: 100,
        rows: 36,
        ..Placement::default()
    };
    let mut group = criterion.benchmark_group("present");
    for backend in [
        Backend::Kitty,
        Backend::Iterm2,
        Backend::Sixel,
        Backend::Quadrant,
        Backend::Braille,
    ] {
        let mut presenter = Presenter::new(backend, &capabilities);
        group.bench_with_input(
            BenchmarkId::from_parameter(backend.label()),
            &backend,
            |b, _| {
                b.iter(|| presenter.present(&frame, placement).unwrap());
            },
        );
    }
    group.finish();
}

criterion_group!(benches, presenters);
criterion_main!(benches);
