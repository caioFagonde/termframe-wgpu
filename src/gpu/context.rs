use crate::{Error, Result};

/// Headless adapter and logical-device selection.
#[derive(Clone, Debug)]
pub struct GpuConfig {
    /// Native/WebGPU backends eligible for enumeration.
    pub backends: wgpu::Backends,
    /// Adapter power preference used as a scoring hint.
    pub power_preference: wgpu::PowerPreference,
    /// Optional case-insensitive adapter-name substring.
    pub adapter_name: Option<String>,
    /// Permit a CPU/software adapter if no hardware device wins.
    pub allow_software: bool,
    /// Features that must exist.
    pub required_features: wgpu::Features,
    /// Features enabled only when supported.
    pub optional_features: wgpu::Features,
    /// Device limits to request.
    pub required_limits: wgpu::Limits,
    /// Memory-allocation hint.
    pub memory_hints: wgpu::MemoryHints,
    /// Debug label visible in `RenderDoc` and backend diagnostics.
    pub label: String,
}

impl Default for GpuConfig {
    fn default() -> Self {
        Self {
            backends: wgpu::Backends::VULKAN
                | wgpu::Backends::METAL
                | wgpu::Backends::DX12
                | wgpu::Backends::GL,
            power_preference: wgpu::PowerPreference::HighPerformance,
            adapter_name: None,
            allow_software: true,
            required_features: wgpu::Features::empty(),
            optional_features: wgpu::Features::TIMESTAMP_QUERY
                | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::Performance,
            label: "termframe-wgpu".to_owned(),
        }
    }
}

/// Immutable report of the selected device's useful capabilities.
#[derive(Clone, Debug)]
pub struct GpuCapabilities {
    /// Adapter metadata reported by the backend.
    pub adapter: wgpu::AdapterInfo,
    /// Features physically exposed by the adapter.
    pub adapter_features: wgpu::Features,
    /// Features enabled on the logical device.
    pub enabled_features: wgpu::Features,
    /// Limits exposed by the logical device.
    pub limits: wgpu::Limits,
    /// Lower-level WebGPU compliance flags.
    pub downlevel: wgpu::DownlevelCapabilities,
    /// Timestamp period in nanoseconds, or zero when unsupported.
    pub timestamp_period_ns: f32,
}

/// An instance, adapter, logical device, and queue with no compatible surface.
///
/// One `HeadlessGpu` should normally live for the entire application. Both the
/// device and queue are cloneable handles, but resource ownership remains
/// explicit at the application/library boundary.
pub struct HeadlessGpu {
    // Retain instance/adapter for diagnostics and backend lifetime.
    _instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    capabilities: GpuCapabilities,
}

impl HeadlessGpu {
    /// Initializes on the calling thread using a tiny executor.
    pub fn new(config: &GpuConfig) -> Result<Self> {
        pollster::block_on(Self::new_async(config))
    }

    /// Initializes a surface-free adapter and device.
    pub async fn new_async(config: &GpuConfig) -> Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: config.backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });

        let adapters = instance.enumerate_adapters(config.backends).await;
        let mut scored = adapters
            .into_iter()
            .filter_map(|adapter| {
                let info = adapter.get_info();
                let features = adapter.features();
                if !features.contains(config.required_features) {
                    return None;
                }
                if let Some(filter) = &config.adapter_name
                    && !info.name.to_lowercase().contains(&filter.to_lowercase())
                {
                    return None;
                }
                let software = matches!(
                    info.device_type,
                    wgpu::DeviceType::Cpu | wgpu::DeviceType::Other
                );
                if software && !config.allow_software {
                    return None;
                }
                let score = adapter_score(&info, config.power_preference);
                Some((score, adapter))
            })
            .collect::<Vec<_>>();
        scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        let (_, adapter) = scored.into_iter().next().ok_or(Error::NoAdapter)?;

        let supported = adapter.features();
        let enabled = config.required_features | (config.optional_features & supported);
        let limits = config
            .required_limits
            .clone()
            .using_resolution(adapter.limits());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some(&config.label),
                required_features: enabled,
                required_limits: limits,
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: config.memory_hints.clone(),
                trace: wgpu::Trace::Off,
            })
            .await?;

        device.on_uncaptured_error(std::sync::Arc::new(|error| {
            tracing::error!(%error, "uncaptured wgpu validation/device error");
        }));

        let capabilities = GpuCapabilities {
            adapter: adapter.get_info(),
            adapter_features: supported,
            enabled_features: device.features(),
            limits: device.limits(),
            downlevel: adapter.get_downlevel_capabilities(),
            timestamp_period_ns: queue.get_timestamp_period(),
        };

        tracing::info!(
            adapter = %capabilities.adapter.name,
            backend = ?capabilities.adapter.backend,
            device_type = ?capabilities.adapter.device_type,
            "initialized surface-free GPU"
        );

        Ok(Self {
            _instance: instance,
            adapter,
            device,
            queue,
            capabilities,
        })
    }

    /// Logical device.
    #[must_use]
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Submission/upload queue.
    #[must_use]
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Selected physical adapter.
    #[must_use]
    pub fn adapter(&self) -> &wgpu::Adapter {
        &self.adapter
    }

    /// Selected adapter and device capabilities.
    #[must_use]
    pub fn capabilities(&self) -> &GpuCapabilities {
        &self.capabilities
    }
}

fn adapter_score(info: &wgpu::AdapterInfo, preference: wgpu::PowerPreference) -> i32 {
    let type_score = match (preference, info.device_type) {
        (wgpu::PowerPreference::HighPerformance, wgpu::DeviceType::DiscreteGpu)
        | (wgpu::PowerPreference::LowPower, wgpu::DeviceType::IntegratedGpu) => 500,
        (_, wgpu::DeviceType::DiscreteGpu) => 400,
        (_, wgpu::DeviceType::IntegratedGpu) => 350,
        (_, wgpu::DeviceType::VirtualGpu) => 200,
        (_, wgpu::DeviceType::Other) => 100,
        (_, wgpu::DeviceType::Cpu) => 0,
    };
    let backend_score = match info.backend {
        wgpu::Backend::Vulkan | wgpu::Backend::Metal | wgpu::Backend::Dx12 => 40,
        wgpu::Backend::Gl => 20,
        _ => 0,
    };
    type_score + backend_score
}
