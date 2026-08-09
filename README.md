# termframe-wgpu

`termframe-wgpu` is a surface-free GPU rendering and terminal presentation
library. It renders real pixels with current `wgpu`, reads the result into an
immutable RGBA frame, and carries that same frame through Kitty, iTerm2, Sixel,
or high-detail Unicode transports.

There is no desktop window, `winit`, swapchain, or hidden event loop. The TUI is
the application.

```text
workers / application model
            ↓
 custom render + compute passes ── built-in layer compositor
            ↓
 offscreen wgpu texture (depth / MSAA optional)
            ↓
 pipelined RGBA8 readback + damage metadata
            ↓
  Kitty · iTerm2 · Sixel · quadrant · Braille
```

The project began as the reusable renderer underneath `hubtui` and RF Finder.
It is now an independent Git project with no GIS, RF, Bluetooth, ratatui, or
application-state assumptions in its core.

## What is included

- Current `wgpu 30.0.0`, with Vulkan, Metal, DX12, GL, and WebGPU backends.
- Deterministic headless adapter scoring, hardware/software policy, name
  filtering, optional feature negotiation, limits, diagnostics, and uncaptured
  error logging through `tracing`.
- Resizeable `Rgba8UnormSrgb` offscreen targets with optional `Depth32Float`,
  1/2/4/8/16× MSAA resolve, and arbitrary application render/compute commands.
- A staging-buffer ring. Multiple readback tickets can remain in flight without
  overwriting each other; the blocking convenience path uses the same code.
- Immutable, shared RGBA frames with explicit stride, color space, alpha mode,
  generation, and pixel damage metadata.
- Generation-cached GPU layer composition with transforms, tint, opacity,
  stable z-order, and replace/alpha/premultiplied/add/multiply/screen blending.
- A frame-graph planner with explicit dependencies, inferred read/write hazards,
  deterministic topological ordering, cycle rejection, and upstream dirty
  propagation.
- Naga-backed WGSL validation, named recursive includes, and shader source files
  that remain visible to editors and GPU tooling.
- Built-in WGSL for layer composition, ACES-fit HDR tone mapping, scientific
  colormaps/isolines, separable compute blur, and antialiased SDF primitives.
- Exact hardware timestamp queries when the adapter supports encoder timestamps,
  plus CPU encode/submit, GPU+map, and repack timings on every readback.
- Side-effect-free terminal capability detection. The library supplies a probe
  and parser but never consumes stdin behind the application's event loop.
- Kitty PNG or raw-RGBA transmission with stable image IDs and chunking; iTerm2
  PNG; Sixel with ordered dithering and 216-color quantization; 2×2 two-color
  quadrant clustering; and optional 2×4 two-color Braille.
- Tmux DCS passthrough and an optional direct ratatui buffer adapter.

## Quick start

```toml
[dependencies]
termframe-wgpu = { path = "termframe-wgpu" }
```

```rust,no_run
use termframe_wgpu::{GpuConfig, HeadlessGpu, OffscreenTarget, TargetConfig};

fn draw() -> termframe_wgpu::Result<()> {
    let gpu = HeadlessGpu::new(&GpuConfig::default())?;
    let mut target = OffscreenTarget::new(&gpu, TargetConfig::default())?;

    let (frame, timings) = target.render_blocking(&gpu, |encoder, views| {
        let color = views.color_attachment(wgpu::LoadOp::Clear(wgpu::Color {
            r: 0.01, g: 0.04, b: 0.02, a: 1.0,
        }));
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("my-pass"),
            color_attachments: &[Some(color)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        drop(pass);
        Ok(())
    })?;

    println!("{}x{} in {:?}", frame.width(), frame.height(), timings.gpu_and_map);
    Ok(())
}
```

The custom command closure can bind any wgpu pipelines, textures, storage
buffers, compute fields, depth meshes, or shaders. `termframe-wgpu` owns the
target/readback lifecycle; it does not prescribe the scene.

## Built-in layer compositor

```rust,no_run
use termframe_wgpu::{BlendMode, Compositor, Layer, LayerId};
# fn example(gpu: &termframe_wgpu::HeadlessGpu, target: &mut termframe_wgpu::OffscreenTarget,
#            base: &termframe_wgpu::Frame, overlay: &termframe_wgpu::Frame) -> termframe_wgpu::Result<()> {
let mut compositor = Compositor::new(gpu, 1)?;
let layers = [
    Layer { blend: BlendMode::Replace, ..Layer::new(LayerId(1), base) },
    Layer { z_index: 1, opacity: 0.7, ..Layer::new(LayerId(2), overlay) },
];
let (_frame, _timings) = target.render_blocking(gpu, |encoder, views| {
    compositor.encode(gpu, encoder, views, wgpu::Color::BLACK, &layers)
})?;
# Ok(()) }
```

Advance a frame's generation when its pixels change. Geometry/opacity changes
update only a tiny uniform; unchanged pixel generations are not re-uploaded.

## Terminal presentation

```rust,no_run
use termframe_wgpu::{Backend, Placement, Presenter, TerminalCapabilities};
# fn present(frame: &termframe_wgpu::Frame) -> termframe_wgpu::Result<()> {
let mut capabilities = TerminalCapabilities::detect();

// Before starting the input loop, optionally write TerminalProbe::query_bytes()
// and feed the collected reply back into capabilities.confirm_from_reply(...).
let mut presenter = Presenter::new(Backend::Auto, &capabilities);
let update = presenter.present(frame, Placement {
    column: 2,
    row: 3,
    columns: 100,
    rows: 32,
    tmux_passthrough: capabilities.tmux,
    ..Placement::default()
})?;
// Write update.bytes to the terminal after the TUI cell frame flushes.
# Ok(()) }
```

Backend order is Kitty → iTerm2 → Sixel → quadrant. Braille is opt-in because
its 2×4 spatial density can look worse than quadrant clustering for rich color
imagery. Sixel uses the XTWINOPS cell-size response when available to resample
to the exact destination cell box; without it, it preserves source resolution.

### Capability probing without key theft

Environment detection is conservative. Active probing belongs in the owner of
the terminal event loop:

1. Enable raw mode, before spawning the input-reader task.
2. Write `TerminalProbe::query_bytes()` and flush.
3. Collect the Kitty/DA1/XTWINOPS response with your existing input parser and a
   short deadline.
4. Call `confirm_from_reply`.
5. Start the normal input loop.

This design avoids the common failure where a detached probe thread consumes a
real keypress hundreds of milliseconds later.

## Resolution policy

`ResolutionPolicy::default()` targets eight source pixels per cell width and 16
per cell height, quantized to 16-pixel allocation steps and capped at 1600×1200.
The result depends only on panel geometry, never on terminal backend:

```rust
use termframe_wgpu::{ResolutionPolicy, TerminalCells};

let pixels = ResolutionPolicy::default().resolve(TerminalCells {
    columns: 120,
    rows: 40,
});
assert_eq!((pixels.width, pixels.height), (960, 640));
```

## Shaders

All built-ins live under `shaders/`, are compiled into the crate, and are
validated by tests:

| Shader | Purpose |
|---|---|
| `composite.wgsl` | transformed alpha-aware layers |
| `tonemap.wgsl` | exposure, ACES fit, gamma, dithering |
| `colormap.wgsl` | perceptual scientific field + contours |
| `gaussian_blur.wgsl` | separable storage-texture compute blur |
| `primitives.wgsl` | instanced antialiased rectangle/circle SDFs |

`ShaderLibrary` supports deterministic `// #include "name"` expansion with
missing-source and cycle errors. With the default `shader-validation` feature,
expanded sources pass through Naga before wgpu pipeline creation, yielding
actionable diagnostics without waiting for an uncaptured device error.

## Frame graph and profiling

`FrameGraph` is deliberately a planner rather than an owner of closures. The
application retains ordinary Rust ownership of wgpu resources and encoders.
Pass declarations give the planner enough information to order compute/render
work and decide which expensive products are dirty.

`GpuTimer` becomes available only when both `TIMESTAMP_QUERY` and
`TIMESTAMP_QUERY_INSIDE_ENCODERS` were enabled. It records exact GPU ticks around
arbitrary commands. The ordinary `FrameTimings` remains available everywhere.

## Features

| Feature | Default | Effect |
|---|---:|---|
| `terminal` | yes | Kitty/iTerm2/Sixel/Unicode presenters and PNG |
| `shader-validation` | yes | Naga WGSL parse + validation |
| `ratatui` | no | paint quadrant/Braille directly into a ratatui buffer |
| `serde` | no | serialize portable configuration/value types |

Core GPU rendering remains independent of ratatui/crossterm. The terminal
presenter does no I/O itself.

## Tested commands

```bash
cargo fmt --all -- --check
cargo clippy --all-features --all-targets -- -D warnings
cargo test --all-features --all-targets
cargo test --release --test gpu_hardware -- --ignored --nocapture
cargo run --release --example gpu_smoke
cargo run --release --example terminal_demo -- quadrant --payload /tmp/frame.esc
cargo bench --bench presenters
cargo package --allow-dirty
```

The GPU test intentionally uses width 257, forcing padded readback rows and
verifying that padding never leaks into `Frame`.

## Measurements on the development machine

Measured 2026-08-08 on Ubuntu, NVIDIA GeForce RTX 3050 6GB Laptop GPU, Vulkan,
release build, `wgpu 30.0.0`:

| Workload | Result |
|---|---:|
| 257×129 clear + map | 0.217 ms GPU/map, 0.034 ms repack |
| 640×400, 4× MSAA, two composited layers | 1.213 ms encode/submit |
| same frame, GPU timestamp around compositor | 0.041 ms |
| same frame, readback map | 0.437 ms |
| same frame, row repack | 0.543 ms |

CPU terminal encoding benchmark for a synthetic 800×600 frame targeting
100×36 cells (10-sample Criterion smoke measurement):

| Encoder | Median-range time |
|---|---:|
| Kitty PNG | 5.10 ms |
| iTerm2 PNG | 4.82 ms |
| Sixel, dithered 216-color | 39.54 ms |
| quadrant 24-bit | 0.74 ms |
| Braille 24-bit | 1.11 ms |

The smoke artifact checksum was `d171fbcfe6d69da6` over RGBA bytes. These are
observations, not cross-machine promises; terminal encoding/I/O is separate and
should be profiled against the chosen protocol and scene entropy.

Sixel's deterministic full-frame quantization is visibly the expensive fallback
in this workload. Use dirty generations to avoid re-encoding static content,
disable dithering for rapidly changing scenes when acceptable, or present it on
a worker. The Unicode paths comfortably fit a 20–30 FPS loop on this machine.

On this machine GNOME Terminal advertises no pixel protocol, so automatic
presentation correctly chooses `quadrant-24bit`. Kitty, iTerm2, and Sixel
payloads are covered by deterministic encoding tests but were not falsely
claimed as visibly tested in GNOME Terminal.

## Versioning and compatibility

- Semantic Versioning. Until 1.0, minor releases may refine public APIs.
- MSRV is 1.87, inherited from `wgpu 30`.
- The `wgpu` major is part of this crate's compatibility surface. It is pinned
  intentionally so applications do not end up with incompatible GPU handle
  types.
- Shader binding layouts and built-in frame format changes are documented in
  `CHANGELOG.md`.
- Device loss is reported through wgpu/tracing. The application should drop and
  reconstruct `HeadlessGpu` and dependent resources; the library never hides a
  second device behind stale handles.

## Scope boundaries

This crate does not own your alternate screen, raw mode, event loop, terminal
writer, application model, or worker threads. It does not download imagery,
decode domain data, or introduce a windowing stack. It supplies the reusable
GPU/frame/transport substrate and keeps those boundaries explicit.

See [architecture](docs/ARCHITECTURE.md) for invariants and extension points.

## License

Licensed under either Apache-2.0 or MIT, at your option.
