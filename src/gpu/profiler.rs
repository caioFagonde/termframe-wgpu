//! Optional hardware timestamp queries for precise pass/frame measurement.

use crate::{Error, Result};
use std::{sync::mpsc, time::Duration};

use super::HeadlessGpu;

/// Reusable two-timestamp GPU timer.
///
/// This timer permits one measurement in flight. It is available when the
/// selected adapter exposes both timestamp queries and encoder timestamp writes.
pub struct GpuTimer {
    query_set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    staging: wgpu::Buffer,
    period_ns: f32,
}

impl GpuTimer {
    /// Creates a timer, or returns `None` when the device lacks portable-enough
    /// timestamp features.
    #[must_use]
    pub fn new(gpu: &HeadlessGpu) -> Option<Self> {
        let required =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        if !gpu.capabilities().enabled_features.contains(required) {
            return None;
        }
        let query_set = gpu.device().create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("termframe-timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        });
        let resolve = gpu.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("termframe-timestamps-resolve"),
            size: 16,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let staging = gpu.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("termframe-timestamps-staging"),
            size: 16,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Some(Self {
            query_set,
            resolve,
            staging,
            period_ns: gpu.capabilities().timestamp_period_ns,
        })
    }

    /// Writes the start timestamp.
    pub fn begin(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.write_timestamp(&self.query_set, 0);
    }

    /// Writes the end timestamp and resolves both ticks to the staging buffer.
    pub fn end_and_resolve(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.write_timestamp(&self.query_set, 1);
        encoder.resolve_query_set(&self.query_set, 0..2, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.staging, 0, 16);
    }

    /// Maps the most recently submitted result. The command buffer containing
    /// `end_and_resolve` must already have been submitted.
    pub fn read_blocking(&self, gpu: &HeadlessGpu, timeout: Duration) -> Result<Duration> {
        let (sender, receiver) = mpsc::sync_channel(1);
        self.staging
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        gpu.device().poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(timeout),
        })?;
        receiver
            .recv_timeout(timeout)
            .map_err(|_| Error::ReadbackChannel)??;
        let mapped = self.staging.slice(..).get_mapped_range()?;
        let ticks: &[u64] = bytemuck::try_cast_slice(&mapped).map_err(|error| {
            Error::Presentation(format!("timestamp buffer layout was invalid: {error}"))
        })?;
        let elapsed_ticks = ticks[1].saturating_sub(ticks[0]);
        drop(mapped);
        self.staging.unmap();
        Ok(Duration::from_secs_f64(
            elapsed_ticks as f64 * f64::from(self.period_ns) * 1e-9,
        ))
    }
}
