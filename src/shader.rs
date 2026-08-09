//! WGSL source libraries, deterministic includes, validation, and built-ins.

use crate::{Error, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};

/// Built-in shader sources shipped as ordinary `.wgsl` files for tooling.
pub mod builtins {
    /// Alpha-aware, transformed texture-layer composition.
    pub const COMPOSITE: &str = include_str!("../shaders/composite.wgsl");
    /// HDR exposure, ACES-fit tone mapping, and sRGB output.
    pub const TONEMAP: &str = include_str!("../shaders/tonemap.wgsl");
    /// Scientific perceptual colormap and isoline overlay.
    pub const COLORMAP: &str = include_str!("../shaders/colormap.wgsl");
    /// Separable compute blur for fields and glow layers.
    pub const GAUSSIAN_BLUR: &str = include_str!("../shaders/gaussian_blur.wgsl");
    /// Antialiased signed-distance primitives for overlays.
    pub const PRIMITIVES: &str = include_str!("../shaders/primitives.wgsl");
}

/// Named WGSL snippets with recursive `// #include "name"` expansion.
///
/// Includes are deliberately comment-shaped, so editors and WGSL language
/// servers can still parse leaf shaders. Cycles and missing sources are errors.
#[derive(Clone, Debug, Default)]
pub struct ShaderLibrary {
    sources: BTreeMap<String, String>,
}

impl ShaderLibrary {
    /// Empty library.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Library populated with the crate's complete shader suite.
    #[must_use]
    pub fn with_builtins() -> Self {
        let mut library = Self::new();
        library.insert("composite", builtins::COMPOSITE);
        library.insert("tonemap", builtins::TONEMAP);
        library.insert("colormap", builtins::COLORMAP);
        library.insert("gaussian_blur", builtins::GAUSSIAN_BLUR);
        library.insert("primitives", builtins::PRIMITIVES);
        library
    }

    /// Inserts/replaces one source.
    pub fn insert(&mut self, name: impl Into<String>, source: impl Into<String>) {
        self.sources.insert(name.into(), source.into());
    }

    /// Expands a source and all of its includes.
    pub fn resolve(&self, name: &str) -> Result<String> {
        let mut active = BTreeSet::new();
        self.resolve_inner(name, &mut active)
    }

    fn resolve_inner(&self, name: &str, active: &mut BTreeSet<String>) -> Result<String> {
        if !active.insert(name.to_owned()) {
            return Err(Error::Shader {
                label: name.to_owned(),
                message: "cyclic // #include chain".to_owned(),
            });
        }
        let source = self.sources.get(name).ok_or_else(|| Error::Shader {
            label: name.to_owned(),
            message: "source is not registered".to_owned(),
        })?;
        let mut expanded = String::with_capacity(source.len());
        for line in source.lines() {
            if let Some(include) = parse_include(line) {
                let _ = writeln!(expanded, "// begin include: {include}");
                expanded.push_str(&self.resolve_inner(include, active)?);
                let _ = writeln!(expanded, "// end include: {include}");
            } else {
                expanded.push_str(line);
                expanded.push('\n');
            }
        }
        active.remove(name);
        Ok(expanded)
    }
}

/// Validates WGSL with the same Naga frontend family used by wgpu.
#[cfg(feature = "shader-validation")]
pub fn validate_wgsl(label: &str, source: &str) -> Result<()> {
    let module = naga::front::wgsl::parse_str(source).map_err(|error| Error::Shader {
        label: label.to_owned(),
        message: error.emit_to_string(source),
    })?;
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    );
    validator.validate(&module).map_err(|error| Error::Shader {
        label: label.to_owned(),
        message: error.to_string(),
    })?;
    Ok(())
}

/// No-op validation when the feature is disabled; wgpu still validates at
/// module/pipeline creation.
#[cfg(not(feature = "shader-validation"))]
pub fn validate_wgsl(_label: &str, _source: &str) -> Result<()> {
    Ok(())
}

/// Validates then creates a wgpu shader module.
pub fn create_module(
    device: &wgpu::Device,
    label: &str,
    source: &str,
) -> Result<wgpu::ShaderModule> {
    validate_wgsl(label, source)?;
    Ok(device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    }))
}

fn parse_include(line: &str) -> Option<&str> {
    let rest = line.trim().strip_prefix("// #include")?.trim();
    rest.strip_prefix('"')?.strip_suffix('"')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_builtins_validate() {
        let library = ShaderLibrary::with_builtins();
        for name in [
            "composite",
            "tonemap",
            "colormap",
            "gaussian_blur",
            "primitives",
        ] {
            let source = library.resolve(name).unwrap();
            validate_wgsl(name, &source).unwrap();
        }
    }

    #[test]
    fn includes_expand_and_cycles_fail() {
        let mut library = ShaderLibrary::new();
        library.insert("math", "fn one() -> f32 { return 1.0; }");
        library.insert(
            "main",
            "// #include \"math\"\nfn two() -> f32 { return one()+one(); }",
        );
        assert!(library.resolve("main").unwrap().contains("fn one"));
        library.insert("math", "// #include \"main\"");
        assert!(library.resolve("main").is_err());
    }
}
