//! A body's per-facet shadows written straight into the thermal model's GPU buffers (`sim.shadows_into`): the
//! renderer's answer, maps' or rays', turned into lit fractions where `GpuStepper` and `GpuCraterColumns` read
//! them, on the device that draws. Nothing is read back.

use wgpu::util::DeviceExt;

/// How the renderer's answer is held: the maps' fixed-point sums, or the rays' hidden shares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Raw {
    Maps = 0,
    Rays = 1,
}

pub struct FacetLit {
    pipeline: wgpu::ComputePipeline,
}

impl FacetLit {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("facet lit"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/facet_lit.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("facet lit"),
            layout: None,
            module: &module,
            entry_point: Some("convert"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { pipeline }
    }

    /// Into `encoder`: the lit fractions of `n` facets from `raw`, written into each of `targets`.
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        raw: &wgpu::Buffer,
        kind: Raw,
        n: u32,
        targets: &[&wgpu::Buffer],
        timer: Option<&crate::app::gpu_timing::GpuTimer>,
    ) {
        let (gx, gy, stride) = crate::gpu::Context::dispatch_2d(n as u64);
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("facet lit"),
            contents: bytemuck::cast_slice(&[n, stride, kind as u32, 0u32]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        for target in targets {
            if target.size() < 4 * n as u64 {
                continue;
            }
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("facet lit"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: params.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: raw.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: target.as_entire_binding() },
                ],
            });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("facet lit"), timestamp_writes: timer.and_then(|t| t.compute_scope(crate::app::gpu_timing::Scope::FacetShadow)) });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, Some(&bind), &[]);
            pass.dispatch_workgroups(gx, gy, 1);
        }
    }
}
