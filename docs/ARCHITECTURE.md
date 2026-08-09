# Architecture

## Invariants

1. There is no presentation surface. Adapter selection always uses enumerated
   adapters without a compatible window surface.
2. Application scene coordinates and render geometry never depend on terminal
   protocol. A terminal backend transports or downsamples the completed frame.
3. The final readback texture is `Rgba8UnormSrgb`. Sampling sRGB textures in a
   shader produces linear values; attachment writes are encoded back to sRGB by
   wgpu. CPU `Frame` bytes are tagged sRGB explicitly.
4. A frame is immutable after construction and owns its allocation through
   `Arc<[u8]>`. Presentation can be moved to another worker without cloning all
   pixels.
5. Expensive uploads are keyed by stable IDs and monotonic generations. UI
   frequency is not an instruction to re-upload or recompute content.
6. Terminal capability probing never owns stdin. The application that owns the
   input loop owns query timing and response collection.

## Device and target lifecycle

`HeadlessGpu` retains the instance, adapter, logical device, and queue. Adapter
selection filters required features and optional name constraints, then scores
hardware according to power preference and backend quality. Optional features
are intersected with actual support before device creation.

`OffscreenTarget` owns:

- one final single-sample sRGB texture (`RENDER_ATTACHMENT | COPY_SRC |
  TEXTURE_BINDING`);
- optional same-format MSAA texture resolved into the final texture;
- optional same-sample-count `Depth32Float` texture;
- N staging buffers where N defaults to three.

The target is reallocated only if dimensions, sample count, depth policy, or
ring depth changes. Timeouts and labels do not invalidate GPU textures.

## Pipelined readback

Texture rows copied to a buffer must use wgpu's 256-byte row alignment. Each
staging allocation therefore has a padded stride. `ReadbackTicket::wait` maps
the allocation and copies only `width * 4` bytes from every row into a tightly
packed frame.

The staging ring uses shared buffer handles. If a ring slot still has an
outstanding ticket when reused, a replacement staging buffer is allocated for
that slot instead of blocking or overwriting in-flight work. It returns to
normal reuse after the ticket drops.

This supports two application styles:

- `render_blocking`: simplest, lowest latency for one terminal frame at a time;
- `submit` + delayed `wait`: overlap CPU work and terminal encoding with GPU
  work when multiple frames genuinely need readback.

## Composition and custom passes

The primary extension point is the command-recording closure. It receives the
ordinary wgpu encoder and target views. Applications can record compute passes,
render bundles, indirect draws, custom postprocessing, query sets, or copies.

The built-in compositor is a convenience layer, not a mandatory scene graph.
It allocates one texture/uniform/bind group per stable `LayerId`, uploads pixels
only when frame generation or size changes, and updates geometry/tint/opacity
uniforms independently. Each blend mode has a cached fixed-function pipeline.

The compositor's sample count is explicit because render-pipeline sample count
must match the attachment. Recreate it only when the target sample count changes.

## Frame graph

`FrameGraph` accepts pass metadata in declaration order. It combines:

- explicit `after` edges;
- last-writer → reader edges;
- last-writer → writer edges;
- active-readers → next-writer edges.

It then performs deterministic Kahn topological sorting. Cycles, duplicate pass
IDs, and dependencies on missing/disabled passes are errors. A changed pass
generation marks all downstream consumers dirty; unchanged independent branches
remain clean.

The graph does not retain wgpu closures or resources. That avoids self-referential
lifetimes and keeps synchronization/resource ownership auditable in application
code.

## Shader system

WGSL is the canonical source. `ShaderLibrary` performs a minimal comment-shaped
include expansion and rejects recursion. Naga validation is a default feature,
and wgpu performs the final device-specific module/pipeline validation.

Built-ins demonstrate layouts rather than forcing a material model:

- compositor: sampled sRGB layer + sampler + 32-byte uniform;
- tone mapper: sampled HDR + exposure/gamma/dither uniform;
- colormap: scalar field + range/contour/opacity uniform;
- blur: sampled field + `rgba8unorm` storage output;
- primitives: read-only storage array with instanced SDF quads.

Applications may use these sources directly, copy their binding conventions, or
ignore them and use arbitrary shader modules.

## Terminal transport

`Presenter::present` is pure encoding. It returns bytes; the caller decides when
and where to write them. Pixel payloads are positioned with cursor save/move/
restore and optionally wrapped in tmux passthrough.

- Kitty: stable image ID, direct transmission, 4096-byte base64 chunks, PNG or
  raw RGBA, quiet error mode, exact character-cell placement.
- iTerm2: compressed PNG in OSC 1337 with exact cell width/height.
- Sixel: 6×6×6 deterministic palette, optional ordered dithering, RLE, and
  bilinear resize when physical terminal-cell dimensions are confirmed.
- Quadrant: 2×2 samples, farthest-pair initialization, iterative two-color
  clustering, and an exact quadrant glyph mask.
- Braille: the same clustering across 2×4 samples and correct Unicode dot-bit
  mapping. Foreground/background may be swapped to reduce foreground density.

ANSI fallback encoders cache foreground/background SGR state per line and place
each row absolutely, avoiding newline scrolling in the alternate screen.

## Error and recovery model

Fallible public operations return a structured `Error`. Uncaptured wgpu errors
also emit through `tracing`. A lost device invalidates its resource universe;
recovery is deliberately explicit: construct a new `HeadlessGpu`, target,
pipelines, and caches from the application model. Retaining CPU Frames and
generations makes this reconstruction deterministic.
