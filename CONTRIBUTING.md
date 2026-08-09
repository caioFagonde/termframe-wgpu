# Contributing

Keep the core surface-free and transport-neutral. Do not add a window, swapchain,
hidden input reader, or application-domain model.

Before submitting a change:

```bash
cargo fmt --all -- --check
cargo clippy --all-features --all-targets -- -D warnings
cargo test --all-features --all-targets
cargo package --allow-dirty
```

If a real GPU is available, also run:

```bash
cargo test --release --test gpu_hardware -- --ignored --nocapture
cargo run --release --example gpu_smoke
```

New WGSL belongs in `shaders/`, must be included in `ShaderLibrary::with_builtins`
when public, and must pass the built-in validation test. Protocol encoders must
have byte-level tests and may not perform I/O themselves.

Update `CHANGELOG.md` for public API, shader binding-layout, format, capability,
or protocol behavior changes.
