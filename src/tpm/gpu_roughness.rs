//! Kuehrt's roughness correction on the GPU: the twin of `roughness::Crater`, the same quadrature over the
//! crater, one thread an item, in single precision (`shaders/tpm_kuehrt.wgsl`).
//!
//! The pass counts its threads (`gpu::Tally`) and is given again until each ran.

use std::sync::Arc;

use anyhow::{Result, bail};
use wgpu::util::DeviceExt;

use super::roughness::Crater;
use crate::gpu::{Context, Tally};

/// `Params` of `shaders/tpm_kuehrt.wgsl`, field for field.
#[repr(C)]
#[derive(Copy, Clone, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Params {
    pub(super) sun: [f32; 3],
    pub(super) gamma: f32,
    pub(super) det: [f32; 3],
    pub(super) density: f32,
    pub(super) emissivity: f32,
    pub(super) albedo: f32,
    pub(super) absorbed: f32,
    pub(super) wavelength: f32,
    pub(super) n_items: u32,
    pub(super) stride: u32,
    pub(super) ntheta: u32,
    pub(super) nphi: u32,
    pub(super) from_normals: u32,
    pub(super) sigma: f32,
    pub(super) rough: u32,
    pub(super) lit_on: u32,
    pub(super) band_stride: u32,
    pub(super) band: u32,
    pub(super) refl_stride: u32,
    pub(super) irradiance: f32,
    pub(super) cos_max_emission: f32,
    pub(super) cos_max_incidence: f32,
    pub(super) _pad: [f32; 2],
}

impl Params {
    /// The crater's part of the parameters, for `n` items a dispatch `stride` wide.
    pub(super) fn of(c: &Crater, n: usize, stride: u32) -> Self {
        Self {
            gamma: c.gamma as f32,
            density: c.density as f32,
            emissivity: c.emissivity as f32,
            albedo: c.albedo as f32,
            absorbed: ((1.0 - c.albedo) * c.solar_constant / (c.rh * c.rh)) as f32,
            wavelength: c.wavelength as f32,
            n_items: n as u32,
            stride,
            ntheta: c.ntheta as u32,
            nphi: c.nphi as u32,
            sigma: 5.67e-8,
            ..Self::default()
        }
    }
}

/// `Crater::correction` for many geometries at once on the GPU.
pub struct GpuCrater {
    ctx: Arc<Context>,
    crater: Crater,
    pipeline: wgpu::ComputePipeline,
    params: wgpu::Buffer,
}

impl GpuCrater {
    pub fn new(ctx: Arc<Context>, crater: Crater) -> Result<Self> {
        if !(crater.ntheta >= 2 && crater.nphi >= 2) {
            bail!("{} by {} nodes over the crater: 2 or more each way", crater.ntheta, crater.nphi);
        }
        let device = &ctx.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tpm kuehrt"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/tpm_kuehrt.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("tpm kuehrt"),
            layout: None,
            module: &module,
            entry_point: Some("correction"),
            compilation_options: Default::default(),
            cache: None,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tpm kuehrt params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(Self { ctx, crater, pipeline, params })
    }

    pub fn crater(&self) -> &Crater {
        &self.crater
    }

    fn run(&self, items: &[f32], from_normals: bool, sun: [f32; 3], det: [f32; 3]) -> Result<Vec<f32>> {
        let n = items.len() / 3;
        if n == 0 {
            return Ok(Vec::new());
        }
        let c = &self.crater;
        let (_, _, stride) = Context::dispatch_2d(n as u64);
        let p = Params { sun, det, from_normals: from_normals as u32, ..Params::of(c, n, stride) };
        let device = &self.ctx.device;
        self.ctx.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
        let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tpm kuehrt items"),
            contents: bytemuck::cast_slice(items),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let out = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tpm kuehrt out"),
            size: 4 * n as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tpm kuehrt readback"),
            size: 4 * n as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let tally = Tally::new(&self.ctx, format!("the craters' corrections of {n} geometries"), n as u64);
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tpm kuehrt"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: input.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: out.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: tally.buffer().as_entire_binding() },
            ],
        });
        let (gx, gy, _) = Context::dispatch_2d(n as u64);
        self.ctx.until_finished(&[&tally], "the craters' corrections", || {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tpm kuehrt") });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tpm kuehrt"), timestamp_writes: None });
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, Some(&bind), &[]);
                pass.dispatch_workgroups(gx, gy, 1);
            }
            self.ctx.submit(encoder.finish());
            tally.given();
            Ok(())
        })?;
        self.ctx.read_f32(&out, &readback, n as u64)
    }

    /// The correction for each `(incidence, emission, psi)` (rad), as `Crater::correction`'s first value.
    pub fn correction_of_angles(&self, angles: &[[f32; 3]]) -> Result<Vec<f32>> {
        if let Some(a) = angles.iter().find(|a| !a.iter().all(|v| v.is_finite())) {
            bail!("the angles {a:?}: they must be finite");
        }
        let flat: Vec<f32> = angles.iter().flatten().copied().collect();
        self.run(&flat, false, [0.0; 3], [0.0; 3])
    }

    /// The correction for each facet of normals `normals`, the Sun and the detector in the directions `sun` and
    /// `det` of the normals' frame: `Crater::corrections`.
    pub fn corrections(&self, normals: &[[f32; 3]], sun: [f32; 3], det: [f32; 3]) -> Result<Vec<f32>> {
        for v in [sun, det] {
            if !(v.iter().all(|x| x.is_finite()) && v.iter().any(|x| *x != 0.0)) {
                bail!("the direction {v:?} must be finite and not zero");
            }
        }
        let flat: Vec<f32> = normals.iter().flatten().copied().collect();
        self.run(&flat, true, sun, det)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> Option<Arc<Context>> {
        Context::with_functions_of_its_own()
    }

    #[test]
    fn the_correction_is_the_cpus() {
        let Some(ctx) = device() else { return };
        let mut worst = 0.0f64;
        let mut all = Vec::new();
        let mut row: f64 = 0.0;
        for crater in [
            Crater::default(),
            Crater { gamma: 2.0, density: 0.8, albedo: 0.05, emissivity: 0.9, wavelength: 10.27e-6, rh: 1.5, ..Crater::default() },
            Crater { gamma: 1.2, density: 0.4, albedo: 0.3, emissivity: 0.7, wavelength: 20e-6, ntheta: 64, nphi: 48, ..Crater::default() },
        ] {
            let gpu = GpuCrater::new(ctx.clone(), crater).unwrap();
            let mut angles = Vec::new();
            for sun in (0..=17).map(|i| (i as f64 * 5.0).to_radians()) {
                for det in (0..=15).map(|i| (i as f64 * 5.0).to_radians()) {
                    for psi in (0..=6).map(|i| (i as f64 * 30.0).to_radians()) {
                        angles.push([sun, det, psi]);
                    }
                }
            }
            let got = gpu.correction_of_angles(&angles.iter().map(|a| a.map(|v| v as f32)).collect::<Vec<_>>()).unwrap();
            for (a, g) in angles.iter().zip(&got) {
                let want = crater.correction(a[0], a[1], a[2]).0;
                let apart = (*g as f64 - want).abs() / want;
                worst = worst.max(apart);
                all.push(apart);
            }
            row = row.max(1.0 / crater.ntheta.min(crater.nphi) as f64);
        }
        all.sort_by(|a, b| a.total_cmp(b));
        let (median, most) = (all[all.len() / 2], all[all.len() * 99 / 100]);
        if std::env::var("KALAST_MEASURE").is_ok() {
            println!("Kuehrt's correction, GPU against CPU, incidence and emission to 85 and 75 degrees: {worst:.1e} at worst, {median:.1e} at the median, {most:.1e} for 99 in 100");
        }
        // A node of the quadrature lying on the rim's shadow to within the rounding is lit on one side and
        // dark on the other, and these angles, multiples of 5 and 30 degrees, lay the shadow along rows of
        // nodes. How many fall on the other side is the GPU's own rounding of its sines: none on Apple's
        // (5.4e-5 at worst, where one node would be a thousandth of the integral at 32 by 32 nodes), eight
        // on an Intel one. So: every case within a row's share, and the bulk of them to the rounding.
        assert!(worst < row, "{worst} at worst, a row of nodes being {row}");
        assert!(median < 1e-4, "{median} at the median");
    }

    #[test]
    fn the_correction_of_facets_is_the_cpus() {
        let Some(ctx) = device() else { return };
        let crater = Crater { density: 0.6, ..Crater::default() };
        let gpu = GpuCrater::new(ctx, crater).unwrap();
        let normals: Vec<[f64; 3]> = (0..400)
            .map(|i| {
                let z = 1.0 - 2.0 * (i as f64 + 0.5) / 400.0;
                let r = (1.0 - z * z).sqrt();
                let phi = i as f64 * std::f64::consts::PI * (3.0 - 5f64.sqrt());
                [r * phi.cos(), r * phi.sin(), z]
            })
            .collect();
        let (sun, det) = ([0.6, 0.2, 0.77], [0.1, 0.7, 0.7]);
        let want = crater.corrections(&normals, sun, det);
        let got = gpu.corrections(&normals.iter().map(|n| n.map(|v| v as f32)).collect::<Vec<_>>(), sun.map(|v| v as f32), det.map(|v| v as f32)).unwrap();
        let mut worst = 0.0f64;
        for (k, (g, w)) in got.iter().zip(&want).enumerate() {
            // Within a degree of a horizon the two cut the model off at different heights.
            let (i, e, _) = Crater::angles(normals[k], sun, det);
            if i < 89f64.to_radians() && e < 89f64.to_radians() {
                worst = worst.max((*g as f64 - w).abs() / w);
            }
        }
        // As above: a node on the rim's shadow may fall on either side; a row of nodes bounds it.
        let row = 1.0 / crater.ntheta.min(crater.nphi) as f64;
        assert!(worst < row, "{worst} at worst, a row of nodes being {row}");
    }
}
