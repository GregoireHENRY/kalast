//! What each facet sends toward an observer in a band, on the GPU: the twin of `observe::observed`.
//!
//! The band radiance of each facet's temperature is read where a `GpuRadiance` of the same context leaves it,
//! Kuehrt's correction is computed for each facet's incidence, emission and azimuth where the surface is rough,
//! weighted by the facet's lit share where it is known (`1 + s (C - 1)`, as on the CPU),
//! and the sunlight a facet reflects in the band is added, with its lit share where a `GpuStepper` holds it (the
//! renderer's shadows, `sim.shadows_into`). The result stays on the GPU, where the thermal image reads it
//! (`sim.request_thermal_image`): from a stepper's temperatures to the image nothing crosses to the host.
//!
//! `shaders/tpm_kuehrt.wgsl`'s second entry, `observed`, with `gpu_roughness`'s parameters.
//!
//! Its pass counts its threads (`gpu::Tally`), checked at every readback on the context: `compute` is given again
//! until it ran whole; a `run` for the thermal image cut short is an error at the next readback.

use std::sync::Arc;

use anyhow::{Result, bail};
use wgpu::util::DeviceExt;

use super::gpu_roughness::Params;
use super::roughness::Crater;
use crate::gpu::{Context, Tally};

pub struct GpuObserved {
    ctx: Arc<Context>,
    pipeline: wgpu::ComputePipeline,
    params: wgpu::Buffer,
    normals: wgpu::Buffer,
    thermal: wgpu::Buffer,
    lit: wgpu::Buffer,
    reflectance: wgpu::Buffer,
    out: wgpu::Buffer,
    readback: wgpu::Buffer,
    bind: wgpu::BindGroup,
    /// The threads of the pass, a facet each, that ran to their end.
    tally: Tally,
    facets: usize,
    bands: u32,
    band: u32,
    refl_stride: u32,
    lit_on: bool,
}

impl GpuObserved {
    /// For the facets of `normals` (one a facet, any length, in the frame the Sun's and the observer's
    /// directions will be given in), reading band `band` of `radiance`, on its context. `radiance.run()` before
    /// each `run` here, when the temperatures have changed.
    pub fn new(radiance: &super::radiance::GpuRadiance, band: u32, normals: &[[f32; 3]]) -> Result<Self> {
        let ctx = radiance.context().clone();
        let facets = radiance.n_facets() as usize;
        if normals.len() != facets {
            bail!("{} normals for the radiance's {facets} facets", normals.len());
        }
        if facets == 0 {
            bail!("no facets");
        }
        if band >= radiance.n_bands() {
            bail!("band {band} of {}", radiance.n_bands());
        }
        if let Some(n) = normals.iter().find(|n| !(n.iter().all(|v| v.is_finite()) && n.iter().any(|v| *v != 0.0))) {
            bail!("the normal {n:?}: it must be finite and not zero");
        }
        let device = &ctx.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tpm observed"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/tpm_kuehrt.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("tpm observed"),
            layout: None,
            module: &module,
            entry_point: Some("observed"),
            compilation_options: Default::default(),
            cache: None,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tpm observed params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let stored = |label: &str, contents: &[f32]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::cast_slice(contents),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            })
        };
        let flat: Vec<f32> = normals.iter().flatten().copied().collect();
        let normals = stored("tpm observed normals", &flat);
        let lit = stored("tpm observed lit", &vec![1.0f32; facets]);
        let reflectance = stored("tpm observed reflectance", &vec![0.0f32; facets]);
        let out = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tpm observed out"),
            size: 4 * facets as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tpm observed readback"),
            size: 4 * facets as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let thermal = radiance.out_buffer().clone();
        let tally = Tally::new(&ctx, format!("the observed fluxes of {facets} facets"), facets as u64);
        let bind = Self::bound(device, &pipeline, &params, &normals, &out, &thermal, &lit, &reflectance, &tally);
        Ok(Self { ctx, pipeline, params, normals, thermal, lit, reflectance, out, readback, bind, tally, facets, bands: radiance.n_bands(), band, refl_stride: 0, lit_on: false })
    }

    #[allow(clippy::too_many_arguments)]
    fn bound(
        device: &wgpu::Device,
        pipeline: &wgpu::ComputePipeline,
        params: &wgpu::Buffer,
        normals: &wgpu::Buffer,
        out: &wgpu::Buffer,
        thermal: &wgpu::Buffer,
        lit: &wgpu::Buffer,
        reflectance: &wgpu::Buffer,
        tally: &Tally,
    ) -> wgpu::BindGroup {
        fn entry(binding: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() }
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tpm observed"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[entry(0, params), entry(1, normals), entry(2, out), entry(3, thermal), entry(4, lit), entry(5, reflectance), entry(6, tally.buffer())],
        })
    }

    /// Each facet's lit share, from the host: 1 where fully lit. Without it, and without `bind_stepper`, every
    /// facet is lit.
    pub fn set_lit(&mut self, lit: &[f32]) -> Result<()> {
        if lit.len() != self.facets {
            bail!("{} lit shares for {} facets", lit.len(), self.facets);
        }
        if let Some((i, v)) = lit.iter().enumerate().find(|(_, v)| !(**v >= 0.0 && **v <= 1.0)) {
            bail!("the lit share of facet {i} is {v}: from 0 to 1");
        }
        let device = &self.ctx.device;
        self.lit = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tpm observed lit"),
            contents: bytemuck::cast_slice(lit),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        self.bind = Self::bound(device, &self.pipeline, &self.params, &self.normals, &self.out, &self.thermal, &self.lit, &self.reflectance, &self.tally);
        self.lit_on = true;
        Ok(())
    }

    /// Each facet's lit share read where `stepper` holds it (`set_lit`'s, or the renderer's shadows written
    /// by `sim.shadows_into`), on the same context: nothing crosses to the host.
    pub fn bind_stepper(&mut self, stepper: &super::gpu_stepper::GpuStepper) -> Result<()> {
        if !Arc::ptr_eq(&self.ctx, stepper.context()) {
            bail!("the stepper was built on another GPU context: build both from one, or use set_lit");
        }
        if stepper.dim().1 != self.facets {
            bail!("the stepper has {} facets, this {}", stepper.dim().1, self.facets);
        }
        self.lit = stepper.lit_buffer().clone();
        self.bind = Self::bound(&self.ctx.device, &self.pipeline, &self.params, &self.normals, &self.out, &self.thermal, &self.lit, &self.reflectance, &self.tally);
        self.lit_on = true;
        Ok(())
    }

    /// The facets' reflectance in the band, for the sunlight they send back: one for all, or one a facet.
    /// `1 - emissivity` for a grey opaque surface.
    pub fn set_reflectance(&mut self, reflectance: &[f32]) -> Result<()> {
        if reflectance.len() != 1 && reflectance.len() != self.facets {
            bail!("{} reflectances for {} facets: one a facet, or one for all", reflectance.len(), self.facets);
        }
        if let Some(v) = reflectance.iter().find(|v| !(**v >= 0.0 && **v <= 1.0)) {
            bail!("a reflectance of {v}: from 0 to 1");
        }
        self.ctx.queue.write_buffer(&self.reflectance, 0, bytemuck::cast_slice(reflectance));
        self.refl_stride = (reflectance.len() != 1) as u32;
        Ok(())
    }

    /// What each facet sends toward the observer, left on the GPU: `sun` and `det` the directions of the Sun and
    /// of the observer in the normals' frame, `crater` the rough surface whose correction is applied where the
    /// emission angle is under `bounds.0` and the incidence under `bounds.1` (rad; `observe::Rough` has why),
    /// `irradiance` the Sun's in the band at the body (W/m2), 0 for no reflected sunlight. Does not block.
    pub fn run(&self, sun: [f32; 3], det: [f32; 3], crater: Option<&Crater>, irradiance: f32, bounds: (f32, f32)) -> Result<()> {
        let (max_emission, max_incidence) = bounds;
        for v in [sun, det] {
            if !(v.iter().all(|x| x.is_finite()) && v.iter().any(|x| *x != 0.0)) {
                bail!("the direction {v:?} must be finite and not zero");
            }
        }
        if !(irradiance >= 0.0 && irradiance.is_finite()) {
            bail!("the Sun's irradiance in the band is {irradiance} W/m2: it must be finite and not negative");
        }
        if !(max_emission > 0.0 && max_emission.is_finite() && max_incidence > 0.0 && max_incidence.is_finite()) {
            bail!("the largest emission and incidence angles are {max_emission} and {max_incidence} rad: they must be positive");
        }
        if let Some(c) = crater
            && !(c.ntheta >= 2 && c.nphi >= 2)
        {
            bail!("{} by {} nodes over the crater: 2 or more each way", c.ntheta, c.nphi);
        }
        let (gx, gy, stride) = Context::dispatch_2d(self.facets as u64);
        let p = Params {
            sun,
            det,
            from_normals: 1,
            rough: crater.is_some() as u32,
            lit_on: self.lit_on as u32,
            band_stride: self.bands,
            band: self.band,
            refl_stride: self.refl_stride,
            irradiance,
            cos_max_emission: max_emission.cos(),
            cos_max_incidence: max_incidence.cos(),
            ..Params::of(crater.unwrap_or(&Crater::default()), self.facets, stride)
        };
        self.ctx.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
        let mut encoder = self.ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tpm observed") });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tpm observed"), timestamp_writes: None });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, Some(&self.bind), &[]);
            pass.dispatch_workgroups(gx, gy, 1);
        }
        self.ctx.submit(encoder.finish());
        self.tally.given();
        Ok(())
    }

    /// `run`, read back: one value a facet (W/m2/sr), the pass given again until every facet's thread ran.
    pub fn compute(&self, sun: [f32; 3], det: [f32; 3], crater: Option<&Crater>, irradiance: f32, bounds: (f32, f32)) -> Result<Vec<f32>> {
        self.ctx.until_finished(&[&self.tally], "the observed fluxes", || self.run(sun, det, crater, irradiance, bounds))?;
        self.ctx.read_f32(&self.out, &self.readback, self.facets as u64)
    }

    /// Where `run` leaves its result, one value a facet: for the thermal image.
    pub(crate) fn out_buffer(&self) -> &wgpu::Buffer {
        &self.out
    }

    pub fn n_facets(&self) -> u32 {
        self.facets as u32
    }

    pub fn context(&self) -> &Arc<Context> {
        &self.ctx
    }
}

#[cfg(test)]
mod tests {
    use super::super::observe::{Rough, Sunlight, observed};
    use super::super::radiance::{Band, GpuRadiance};
    use super::*;

    fn device() -> Option<Arc<Context>> {
        Context::with_functions_of_its_own()
    }

    /// Normals spread over a sphere.
    fn normals(n: usize) -> Vec<[f64; 3]> {
        (0..n)
            .map(|i| {
                let z = 1.0 - 2.0 * (i as f64 + 0.5) / n as f64;
                let r = (1.0 - z * z).sqrt();
                let phi = i as f64 * std::f64::consts::PI * (3.0 - 5f64.sqrt());
                [r * phi.cos(), r * phi.sin(), z]
            })
            .collect()
    }

    #[test]
    fn what_is_observed_is_the_cpus() {
        let Some(ctx) = device() else { return };
        let n = 600;
        let normals = normals(n);
        // A band about 10 micrometres, and temperatures that follow the Sun's height.
        let wavelength: Vec<f64> = (0..60).map(|i| 8e-6 + 6e-6 * i as f64 / 59.0).collect();
        let response: Vec<f64> = wavelength.iter().map(|w| (-((w - 10.5e-6) / 1.5e-6).powi(2)).exp()).collect();
        let band = Band::new(&wavelength, &response, 0.9, 30.0, 500.0, 4000).unwrap();
        let (sun, det) = ([0.5, 0.3, 0.81], [0.2, -0.6, 0.77]);
        let temperature: Vec<f64> = normals.iter().map(|m| 120.0 + 260.0 * (m[0] * sun[0] + m[1] * sun[1] + m[2] * sun[2]).max(0.0).powf(0.25)).collect();
        let thermal: Vec<f64> = temperature.iter().map(|&t| band.radiance(t)).collect();
        let lit: Vec<f64> = (0..n).map(|k| if k % 5 == 0 { 0.35 } else { 1.0 }).collect();
        let reflectance: Vec<f64> = (0..n).map(|k| 0.05 + 0.1 * (k % 7) as f64 / 6.0).collect();
        let irradiance = band.solar_irradiance(1.2, 5772.0).unwrap();
        let crater = Crater { density: 0.6, emissivity: 0.9, albedo: 0.1, rh: 1.2, wavelength: 10.5e-6, ..Crater::default() };

        let table: Vec<f32> = band.table().iter().map(|&v| v as f32).collect();
        let mut radiance = GpuRadiance::new(ctx.clone(), n as u32, 1, &table, 30.0, 500.0).unwrap();
        radiance.set_temperatures(&temperature.iter().map(|&t| t as f32).collect::<Vec<_>>()).unwrap();
        radiance.run(0);
        let mut gpu = GpuObserved::new(&radiance, 0, &normals.iter().map(|m| m.map(|v| v as f32)).collect::<Vec<_>>()).unwrap();
        let (s32, d32) = (sun.map(|v| v as f32), det.map(|v| v as f32));
        let (bound, sunward) = (Rough::MAX_EMISSION, Rough::MAX_INCIDENCE);
        let bounds = (bound as f32, sunward as f32);
        let scale = thermal.iter().cloned().fold(0.0, f64::max);
        let worst = |got: &[f32], want: &[f64], skip_horizon: bool| {
            let mut worst = 0.0f64;
            for k in 0..n {
                let (i, e, _) = Crater::angles(normals[k], sun, det);
                // Within a degree of a horizon or of the bound the two sides cut the model off a rounding apart.
                if skip_horizon && (i > 89f64.to_radians() || e > 89f64.to_radians() || (e - bound).abs() < 1e-3 || (i - sunward).abs() < 1e-3) {
                    continue;
                }
                worst = worst.max((got[k] as f64 - want[k]).abs() / scale);
            }
            worst
        };

        // The thermal radiance alone comes back as it is.
        let plain = gpu.compute(s32, d32, None, 0.0, bounds).unwrap();
        let a = worst(&plain, &thermal, false);
        assert!(a < 1e-5, "{a}");

        // With the sunlight a surface reflects, every facet lit and one reflectance.
        gpu.set_reflectance(&[0.1]).unwrap();
        let got = gpu.compute(s32, d32, None, irradiance as f32, bounds).unwrap();
        let want = observed(&normals, &thermal, sun, det, None, Some(Sunlight { irradiance, reflectance: &[0.1], lit: None })).unwrap();
        let b = worst(&got, &want, false);
        assert!(b < 1e-5, "{b}");
        assert!(want.iter().zip(&thermal).any(|(w, t)| w > t), "the sunlight adds something");

        // A rough surface, shadows, a reflectance a facet.
        gpu.set_reflectance(&reflectance.iter().map(|&v| v as f32).collect::<Vec<_>>()).unwrap();
        gpu.set_lit(&lit.iter().map(|&v| v as f32).collect::<Vec<_>>()).unwrap();
        let got = gpu.compute(s32, d32, Some(&crater), irradiance as f32, bounds).unwrap();
        let want = observed(
            &normals,
            &thermal,
            sun,
            det,
            Some(Rough { crater: &crater, max_emission: bound, max_incidence: sunward, lit: Some(&lit) }),
            Some(Sunlight { irradiance, reflectance: &reflectance, lit: Some(&lit) }),
        )
        .unwrap();
        let c = worst(&got, &want, true);
        if std::env::var("KALAST_MEASURE").is_ok() {
            println!("observed, GPU against CPU, of the largest radiance: thermal alone {a:.1e}, with sunlight {b:.1e}, rough with shadows {c:.1e}");
        }
        // Kuehrt's quadrature in single precision: a node on the rim's shadow moves it by its share, and
        // how many nodes fall on the other side is the GPU's own rounding (`gpu_roughness`'s tests): a row
        // of nodes bounds it.
        let row = 1.0 / crater.ntheta.min(crater.nphi) as f64;
        assert!(c < row, "{c} at worst, a row of nodes being {row}");
    }

    #[test]
    fn what_cannot_be_observed_is_refused() {
        let Some(ctx) = device() else { return };
        let radiance = GpuRadiance::new(ctx, 4, 1, &[0.0, 1.0], 30.0, 500.0).unwrap();
        let up = [[0.0f32, 0.0, 1.0]; 4];
        assert!(GpuObserved::new(&radiance, 1, &up).is_err(), "a band it has not");
        assert!(GpuObserved::new(&radiance, 0, &up[..3]).is_err(), "too few normals");
        let mut gpu = GpuObserved::new(&radiance, 0, &up).unwrap();
        assert!(gpu.set_lit(&[1.0; 3]).is_err());
        assert!(gpu.set_lit(&[1.0, 2.0, 0.0, 0.5]).is_err());
        assert!(gpu.set_reflectance(&[0.1, 0.2]).is_err());
        assert!(gpu.run([0.0; 3], [0.0, 0.0, 1.0], None, 0.0, (1.3, 1.4)).is_err(), "no direction to the Sun");
        assert!(gpu.run([0.0, 0.0, 1.0], [0.0, 0.0, 1.0], None, -1.0, (1.3, 1.4)).is_err());
        assert!(gpu.run([0.0, 0.0, 1.0], [0.0, 0.0, 1.0], None, 0.0, (1.3, 0.0)).is_err());
    }
}
