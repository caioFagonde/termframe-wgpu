//! Hardware integration test, ignored during ordinary CI.

use termframe_wgpu::{GpuConfig, HeadlessGpu, OffscreenTarget, PixelSize, TargetConfig};

#[test]
#[ignore = "requires an available Vulkan/Metal/DX12/GL adapter"]
fn clears_and_reads_back_a_real_texture() {
    let gpu = HeadlessGpu::new(&GpuConfig::default()).expect("headless adapter");
    let mut target = OffscreenTarget::new(
        &gpu,
        TargetConfig {
            size: PixelSize::new(257, 129).unwrap(),
            depth: true,
            sample_count: 1,
            ..TargetConfig::default()
        },
    )
    .unwrap();
    let (frame, timings) = target
        .render_blocking(&gpu, |encoder, views| {
            let attachment = views.color_attachment(wgpu::LoadOp::Clear(wgpu::Color {
                r: 0.03,
                g: 0.20,
                b: 0.72,
                a: 1.0,
            }));
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hardware-clear"),
                color_attachments: &[Some(attachment)],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            drop(pass);
            Ok(())
        })
        .unwrap();
    assert_eq!(frame.size(), PixelSize::new(257, 129).unwrap());
    assert_eq!(frame.pixel(0, 0), frame.pixel(256, 128));
    assert_eq!(frame.pixel(0, 0)[3], 255);
    assert!(frame.pixel(0, 0)[2] > frame.pixel(0, 0)[1]);
    assert!(timings.gpu_and_map < std::time::Duration::from_secs(5));
    eprintln!(
        "adapter={} backend={:?} pixel={:?} timings={timings:?}",
        gpu.capabilities().adapter.name,
        gpu.capabilities().adapter.backend,
        frame.pixel(0, 0)
    );
}
