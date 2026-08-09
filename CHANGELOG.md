# Changelog

All notable changes follow [Keep a Changelog](https://keepachangelog.com/) and
Semantic Versioning.

## [Unreleased]

## [0.1.0] - 2026-08-08

### Added

- Surface-free `wgpu 30` adapter/device layer.
- Resizeable depth/MSAA offscreen targets and pipelined RGBA readback.
- Immutable color/alpha/generation/damage-aware Frame abstraction.
- Generation-cached GPU layer compositor with six blend modes.
- Dependency/resource-hazard frame graph and dirty propagation.
- Naga WGSL library, includes, validation, and five built-in shaders.
- Optional hardware GPU timestamp timer.
- Kitty, iTerm2, Sixel, quadrant, Braille, tmux, and ratatui transports.
- Side-effect-free Kitty/DA1/XTWINOPS capability probe parser.
- Hardware integration test, examples, presenter benchmarks, and CI.
