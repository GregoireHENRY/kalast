//! Roughness in the boundary condition on the GPU: the twin of `craters::CraterColumns`.
//!
//! The elements' columns are a `GpuStepper` of `facets * elements` columns. Before each of its steps a pass of
//! `shaders/tpm_craters.wgsl`, one thread a facet, reads the elements' surfaces where the stepper keeps them and
//! writes what each element absorbs where the stepper reads it: a step sends the Sun's direction and the sunlight,
//! and nothing comes back. The geometry is `craters`' own: the elements' shares of the sunlight are exact, the rim's
//! shadow clipped from each element in closed form, in single precision here.
//!
//! Both passes count their threads (`gpu::Tally`), checked at every readback on the context: `radiance` is given
//! again until it ran whole; a step's crater pass cut short is an error at the next readback.

use std::num::NonZeroU64;
use std::sync::Arc;

use anyhow::{Result, bail};
use ndarray::{Array2, ArrayView2};
use wgpu::util::DeviceExt;

use super::core::{Newton, Thermal};
use super::craters::CraterColumns;
use super::gpu_stepper::GpuStepper;
use super::stepper::Scheme;
use crate::Float;
use crate::gpu::{Context, Tally};

/// `Params` of `shaders/tpm_craters.wgsl`, field for field.
#[repr(C)]
#[derive(Copy, Clone, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    dir: [f32; 3],
    flux: f32,
    n_facets: u32,
    n_elements: u32,
    layers: u32,
    stride: u32,
    s: f32,
    cos_rim: f32,
    surface_stride: u32,
    has_incoming: u32,
    density: f32,
    wavelength: f32,
    sigma: f32,
    _pad: f32,
}

fn stored(device: &wgpu::Device, label: &str, contents: &[f32], extra: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: bytemuck::cast_slice(contents),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | extra,
    })
}

fn whole(binding: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() }
}

/// The craters of a body's facets, their elements' columns stepped on the GPU.
pub struct GpuCraterColumns {
    ctx: Arc<Context>,
    craters: CraterColumns,
    stepper: GpuStepper,
    layers: usize,
    params: wgpu::Buffer,
    elements: wgpu::Buffer,
    frames: wgpu::Buffer,
    surface: wgpu::Buffer,
    surface_stride: u32,
    lit: wgpu::Buffer,
    incoming: wgpu::Buffer,
    has_incoming: bool,
    seen: wgpu::Buffer,
    readback: wgpu::Buffer,
    /// The threads of both passes, a facet each, that ran to their end.
    tally: Tally,
    absorbed: wgpu::ComputePipeline,
    radiance: wgpu::ComputePipeline,
    absorbed_bind: wgpu::BindGroup,
    dispatch: (u32, u32),
    stride: u32,
}

impl GpuCraterColumns {
    /// The columns of `craters`' elements, `layers` deep and `dz` (m) apart, each with its facet's column of
    /// `thermal` (`Properties`, or a `Ground` of the facets), stepped by `scheme`.
    pub fn new<'a>(
        ctx: Arc<Context>,
        craters: &CraterColumns,
        layers: usize,
        dz: Float,
        thermal: impl Into<Thermal<'a>>,
        scheme: Scheme,
        newton: Newton,
    ) -> Result<Self> {
        let thermal = thermal.into();
        let (facets, columns) = (craters.facets(), craters.columns());
        let stepper = match thermal {
            Thermal::Body(prop) => GpuStepper::new(ctx.clone(), layers, columns, dz, prop, scheme, newton)?,
            Thermal::Ground(g) => {
                let ground = craters.ground(g, layers)?;
                GpuStepper::new(ctx.clone(), layers, columns, dz, &ground, scheme, newton)?
            }
        };
        let (albedo, emissivity) = super::craters::surfaces(thermal, facets)?;
        let one = albedo.len() == 1 && emissivity.len() == 1;
        let pairs = if one { 1 } else { facets };
        let at = |a: &ndarray::Array1<Float>, f: usize| if a.len() == 1 { a[0] } else { a[f] };
        let surface: Vec<f32> = (0..pairs).flat_map(|f| [at(&albedo, f) as f32, at(&emissivity, f) as f32]).collect();
        let elements: Vec<f32> = (0..craters.elements())
            .flat_map(|k| {
                let el = craters.element(k);
                let b = el.bounds;
                [
                    b.u0,
                    b.u1,
                    b.phi0,
                    b.width,
                    el.area,
                    el.vector_area[0],
                    el.vector_area[1],
                    el.vector_area[2],
                    el.centre[0],
                    el.centre[1],
                    el.centre[2],
                    el.spread,
                ]
                .map(|v| v as f32)
            })
            .collect();
        let frames: Vec<f32> = craters.frames().iter().flat_map(|fr| fr.iter().flat_map(|v| v.map(|x| x as f32))).collect();

        let device = &ctx.device;
        let none = wgpu::BufferUsages::empty();
        let elements = stored(device, "tpm craters elements", &elements, none);
        let frames = stored(device, "tpm craters frames", &frames, none);
        let surface = stored(device, "tpm craters surface", &surface, none);
        let lit = stored(device, "tpm craters lit", &vec![1.0; facets], none);
        let incoming = stored(device, "tpm craters incoming", &vec![0.0; 2 * facets], none);
        let seen = stored(device, "tpm craters seen", &vec![0.0; facets], wgpu::BufferUsages::COPY_SRC);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tpm craters readback"),
            size: 4 * columns.max(facets) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tpm craters params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tpm craters"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/tpm_craters.wgsl").into()),
        });
        let pipeline = |entry_point: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry_point),
                layout: None,
                module: &module,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let absorbed = pipeline("absorbed");
        let radiance = pipeline("radiance");
        let tally = Tally::new(&ctx, format!("the craters' pass of {facets} facets"), facets as u64);
        let absorbed_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tpm craters absorbed"),
            layout: &absorbed.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &params,
                        offset: 0,
                        size: NonZeroU64::new(std::mem::size_of::<Params>() as u64),
                    }),
                },
                whole(1, &elements),
                whole(2, &frames),
                whole(3, &surface),
                whole(4, &lit),
                whole(5, &incoming),
                whole(6, stepper.temperatures_buffer()),
                whole(7, stepper.flux_buffer()),
                whole(10, tally.buffer()),
            ],
        });
        let (gx, gy, stride) = Context::dispatch_2d(facets as u64);
        Ok(Self {
            craters: craters.clone(),
            stepper,
            layers,
            params,
            elements,
            frames,
            surface,
            surface_stride: (!one) as u32,
            lit,
            incoming,
            has_incoming: false,
            seen,
            readback,
            absorbed,
            radiance,
            absorbed_bind,
            dispatch: (gx, gy),
            tally,
            stride,
            ctx,
        })
    }

    pub fn craters(&self) -> &CraterColumns {
        &self.craters
    }

    /// The device and queue it steps on.
    pub fn context(&self) -> &Arc<Context> {
        &self.ctx
    }

    /// Each facet's lit fraction, `set_lit`'s: for a pass on the same context that writes it (the renderer's
    /// shadows, `sim.shadows_into`).
    pub(crate) fn lit_buffer(&self) -> &wgpu::Buffer {
        &self.lit
    }

    /// What other facets send to each facet, `set_incoming`'s, for `GpuExchange::exchange` to write; from then
    /// on the crater pass reads it.
    pub(crate) fn incoming_from_the_gpu(&mut self) -> &wgpu::Buffer {
        self.has_incoming = true;
        &self.incoming
    }

    /// The stepper of the elements' columns: `upload`, `download`, `set_bottom_flux`, `reset`.
    pub fn stepper(&mut self) -> &mut GpuStepper {
        &mut self.stepper
    }

    /// The lit fraction of each facet (the shadows cast on it by the body and by others), 1 by default.
    pub fn set_lit(&mut self, lit: &[f32]) -> Result<()> {
        if lit.len() != self.craters.facets() {
            bail!("{} lit fractions for {} facets", lit.len(), self.craters.facets());
        }
        if let Some(v) = lit.iter().find(|v| !(**v >= 0.0 && **v <= 1.0)) {
            bail!("a lit fraction of {v}: from 0 to 1");
        }
        self.ctx.queue.write_buffer(&self.lit, 0, bytemuck::cast_slice(lit));
        Ok(())
    }

    /// What other facets send to each facet, as `exchange::absorbed` gives it to a flat facet (W/m2); `None` for
    /// nothing, the default.
    pub fn set_incoming(&mut self, incoming: Option<(&[f32], &[f32])>) -> Result<()> {
        let facets = self.craters.facets();
        match incoming {
            None => self.has_incoming = false,
            Some((scattered, thermal)) => {
                if scattered.len() != facets || thermal.len() != facets {
                    bail!("{} and {} values of what other facets send, for {facets} facets", scattered.len(), thermal.len());
                }
                if let Some(v) = scattered.iter().chain(thermal).find(|v| !(v.is_finite() && **v >= 0.0)) {
                    bail!("light of {v} W/m2 from other facets: finite, 0 or more");
                }
                let pairs: Vec<f32> = scattered.iter().zip(thermal).flat_map(|(s, t)| [*s, *t]).collect();
                self.ctx.queue.write_buffer(&self.incoming, 0, bytemuck::cast_slice(&pairs));
                self.has_incoming = true;
            }
        }
        Ok(())
    }

    fn params(&self, dir: [f32; 3], flux: f32, wavelength: Option<f32>) -> Result<Params> {
        let n = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        if !(n > 0.0 && n.is_finite()) {
            bail!("the direction {dir:?} must be finite and not zero");
        }
        if !(flux >= 0.0 && flux.is_finite()) {
            bail!("sunlight of {flux} W/m2: it must be finite, 0 or more");
        }
        Ok(Params {
            dir: dir.map(|v| v / n),
            flux,
            n_facets: self.craters.facets() as u32,
            n_elements: self.craters.elements() as u32,
            layers: self.layers as u32,
            stride: self.stride,
            s: self.craters.self_view() as f32,
            cos_rim: self.craters.cos_rim() as f32,
            surface_stride: self.surface_stride,
            has_incoming: self.has_incoming as u32,
            density: self.craters.density as f32,
            wavelength: wavelength.unwrap_or(0.0),
            sigma: crate::util::STEFAN_BOLTZMANN as f32,
            _pad: 0.0,
        })
    }

    /// The crater pass alone: what each element absorbs, written where the stepper reads it.
    fn absorb(&self, sun: [f32; 3], flux: f32) -> Result<()> {
        let p = self.params(sun, flux, None)?;
        self.ctx.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
        let mut encoder = self.ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tpm craters") });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tpm craters absorbed"), timestamp_writes: None });
            pass.set_pipeline(&self.absorbed);
            pass.set_bind_group(0, Some(&self.absorbed_bind), &[]);
            pass.dispatch_workgroups(self.dispatch.0, self.dispatch.1, 1);
        }
        self.ctx.submit(encoder.finish());
        self.tally.given();
        Ok(())
    }

    /// One step of `dt` (s): what each element absorbs from the sunlight `flux` (W/m2 at the body) in the
    /// direction `sun` (the body's frame) and from the crater, then the columns. Nothing crosses to the host.
    pub fn step_sun(&mut self, sun: [f32; 3], flux: f32, dt: Float) -> Result<()> {
        self.absorb(sun, flux)?;
        self.stepper.step_flux(dt)
    }

    /// What each element absorbs (W/m2) for the elements' surfaces as they stand: `CraterColumns::absorbed` on the
    /// GPU, read back. For a comparison: `step_sun` does not read anything back.
    pub fn absorbed(&mut self, sun: [f32; 3], flux: f32) -> Result<Vec<f32>> {
        self.absorb(sun, flux)?;
        self.ctx.read_f32(self.stepper.flux_buffer(), &self.readback, self.craters.columns() as u64)
    }

    /// The elements' temperatures, `(layers, columns)`. Blocking.
    pub fn download(&self) -> Result<Array2<Float>> {
        self.stepper.download()
    }

    /// The elements' temperatures, `(layers, columns)` as `core::columns` lays them out.
    pub fn upload(&mut self, t: ArrayView2<'_, Float>) -> Result<()> {
        // The columns given anew: what the crater passes computed before no longer bears on them.
        self.tally.clear();
        self.stepper.upload(t)
    }

    /// What each facet sends toward the observer in the direction `observer` (the body's frame), per unit of its
    /// area: `CraterColumns::radiance`, the facets' flat parts read from `flat` -- a `GpuStepper` of the facets on
    /// the same context -- where they are. At `wavelength` (m), or over all wavelengths for `None`. Read back.
    pub fn radiance(&self, observer: [f32; 3], flat: &GpuStepper, wavelength: Option<f32>) -> Result<Vec<f32>> {
        if !Arc::ptr_eq(flat.context(), &self.ctx) {
            bail!("the facets' stepper is on another GPU context: build both on one");
        }
        let (layers, facets) = flat.dim();
        if facets != self.craters.facets() || layers != self.layers {
            bail!("a stepper of {layers} layers under {facets} facets for craters of {} facets, {} layers", self.craters.facets(), self.layers);
        }
        if let Some(w) = wavelength
            && !(w > 0.0 && w.is_finite())
        {
            bail!("a wavelength of {w} m: it must be positive");
        }
        // The pass reads the sunlight's place in `params` as the observer's.
        let p = self.params(observer, 0.0, wavelength)?;
        self.ctx.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
        let bind = self.ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tpm craters radiance"),
            layout: &self.radiance.get_bind_group_layout(0),
            entries: &[
                whole(0, &self.params),
                whole(1, &self.elements),
                whole(2, &self.frames),
                whole(3, &self.surface),
                whole(6, self.stepper.temperatures_buffer()),
                whole(8, flat.temperatures_buffer()),
                whole(9, &self.seen),
                whole(10, self.tally.buffer()),
            ],
        });
        self.ctx.until_finished(&[&self.tally], "the craters' radiance", || {
            let mut encoder = self.ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tpm craters radiance") });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tpm craters radiance"), timestamp_writes: None });
                pass.set_pipeline(&self.radiance);
                pass.set_bind_group(0, Some(&bind), &[]);
                pass.dispatch_workgroups(self.dispatch.0, self.dispatch.1, 1);
            }
            self.ctx.submit(encoder.finish());
            self.tally.given();
            Ok(())
        })?;
        self.ctx.read_f32(&self.seen, &self.readback, self.craters.facets() as u64)
    }
}

#[cfg(test)]
mod tests {
    use ndarray::{Array1, ArrayView1};

    use super::super::core::{Ground, columns};
    use super::super::properties::Properties;
    use super::super::stepper::{Stepper, Surface};
    use super::*;

    const PI: f64 = std::f64::consts::PI;

    fn device() -> Option<Arc<Context>> {
        Context::with_functions_of_its_own()
    }

    fn measured() -> bool {
        std::env::var("KALAST_MEASURE").is_ok()
    }

    fn regolith(albedo: Float, emissivity: Float, inertia: Float) -> Properties {
        let (density, heat_capacity) = (1500.0, 600.0);
        let conductivity = inertia * inertia / (density * heat_capacity);
        Properties { albedo, emissivity, density, heat_capacity, thermal_inertia: inertia, conductivity, diffusivity: conductivity / (density * heat_capacity), ..Default::default() }
    }

    /// Normals spread over a sphere, so that every facet sees the Sun at its own height and azimuth.
    fn normals(n: usize) -> Vec<[f64; 3]> {
        (0..n)
            .map(|i| {
                let z = 1.0 - 2.0 * (i as f64 + 0.5) / n as f64;
                let r = (1.0 - z * z).sqrt();
                let phi = i as f64 * PI * (3.0 - 5f64.sqrt());
                [r * phi.cos(), r * phi.sin(), z]
            })
            .collect()
    }

    #[test]
    fn what_each_element_absorbs_is_the_cpus() {
        let Some(ctx) = device() else { return };
        let craters = CraterColumns::new(&normals(300), 2.6, 0.6, 4).unwrap();
        let prop = regolith(0.12, 0.9, 200.0);
        let mut ground = Ground::new(&prop, 10, craters.facets()).unwrap();
        for f in 0..craters.facets() {
            ground.albedo[f] = 0.05 + 0.2 * (f as Float / craters.facets() as Float);
        }
        let mut gpu = GpuCraterColumns::new(ctx, &craters, 10, 0.002, &ground, Scheme::CrankNicolson, Newton::default()).unwrap();
        // Surfaces from 150 to 350 K, column by column.
        let t = Array2::from_shape_fn((10, craters.columns()), |(_, c)| 150.0 + 200.0 * ((c * 7919) % 1000) as Float / 1000.0);
        gpu.upload(t.view()).unwrap();
        let lit = Array1::from_shape_fn(craters.facets(), |f| if f % 7 == 0 { 0.4 } else { 1.0 } as Float);
        gpu.set_lit(&lit.iter().map(|v| *v as f32).collect::<Vec<_>>()).unwrap();
        let (mut worst, mut edge, mut count) = (0.0f64, 0usize, 0usize);
        for sun in [[0.3, -0.5, 0.81], [1.0, 0.0, 0.0], [-0.2, 0.9, -0.4]] {
            let mut want = vec![0.0 as Float; craters.columns()];
            craters.absorbed(sun, 900.0, Some(lit.view()), t.row(0), Thermal::Ground(ground.view()), None, &mut want).unwrap();
            let got = gpu.absorbed(sun.map(|v| v as f32), 900.0).unwrap();
            let most = want.iter().fold(0.0f64, |m, v| m.max(*v as f64));
            for (g, w) in got.iter().zip(&want) {
                let apart = (*g as f64 - *w as f64).abs() / most;
                worst = worst.max(apart);
                count += 1;
                if apart >= 1e-4 {
                    edge += 1;
                }
            }
        }
        if measured() {
            println!("what the elements absorb, GPU against CPU: {worst:.1e} of the largest at worst; {edge} of {count} elements over 1e-4");
        }
        // The share of an element that the rim leaves in the sunlight comes through the GPU's own square
        // roots and arccosines, which lose their last digits where the rim's shadow crosses the element. On
        // Apple's GPU every element is within 3e-5 of the largest flux; on an Intel one (GitHub's macOS
        // runner) 450 of the 57,600 were between 1e-4 and 4e-3 of it. So: all but a few in a hundred within
        // 1e-4, and those few, at the shadow's edge, within a hundredth.
        assert!(edge * 100 <= 3 * count && worst < 1e-2, "{edge} of {count} elements differ by more than 1e-4, {worst} at worst");
    }

    #[test]
    fn a_turn_on_the_gpu_is_the_cpus() {
        let Some(ctx) = device() else { return };
        let craters = CraterColumns::new(&normals(64), PI, 0.5, 3).unwrap();
        let prop = regolith(0.1, 0.9, 150.0);
        let period = 6.0 * 3600.0;
        let skin = (prop.diffusivity as f64 * period / PI).sqrt();
        let (dz, layers, steps) = ((skin / 8.0) as Float, 40, 400);
        let dt = (period / steps as f64) as Float;
        for scheme in [Scheme::Explicit, Scheme::CrankNicolson, Scheme::Bdf2] {
            let dt = if scheme == Scheme::Explicit { super::super::core::stability_maxdt(prop.diffusivity, dz * dz, 0.5) * 0.9 } else { dt };
            let steps = if scheme == Scheme::Explicit { (period / dt as f64).ceil() as usize } else { steps };
            let mut t = columns(layers, craters.columns(), 200.0);
            let mut gpu = GpuCraterColumns::new(ctx.clone(), &craters, layers, dz, &prop, scheme, Newton { threshold: 1e-4, iterations: 30 }).unwrap();
            gpu.upload(t.view()).unwrap();
            let mut cpu = Stepper::new(scheme);
            cpu.newton = Newton { threshold: 1e-4, iterations: 30 };
            let mut flux = vec![0.0 as Float; craters.columns()];
            for step in 0..steps {
                let w = 2.0 * PI * (step as f64 + 0.5) / steps as f64;
                let sun = [w.sin(), 0.3, w.cos()];
                craters.absorbed(sun, 1361.0, None, t.row(0), Thermal::Body(&prop), None, &mut flux).unwrap();
                cpu.step(t.view_mut(), Surface::Flux(ArrayView1::from(&flux)), &prop, dt, dz, 0.0).unwrap();
                gpu.step_sun(sun.map(|v| v as f32), 1361.0, dt).unwrap();
            }
            let g = gpu.download().unwrap();
            let worst = g.iter().zip(t.iter()).map(|(a, b)| (a - b).abs()).fold(0.0 as Float, Float::max);
            if measured() {
                println!("{}: a turn of {} steps, GPU against CPU: {worst:.4} K at most", scheme.name(), steps);
            }
            assert!(worst < 0.02, "{}: {worst} K", scheme.name());
        }
    }

    #[test]
    fn what_an_observer_sees_is_the_cpus() {
        let Some(ctx) = device() else { return };
        let craters = CraterColumns::new(&normals(200), 2.2, 0.7, 4).unwrap();
        let prop = regolith(0.1, 0.9, 150.0);
        let layers = 8;
        let mut gpu = GpuCraterColumns::new(ctx.clone(), &craters, layers, 0.002, &prop, Scheme::CrankNicolson, Newton::default()).unwrap();
        let mut flat = GpuStepper::new(ctx, layers, craters.facets(), 0.002, &prop, Scheme::CrankNicolson, Newton::default()).unwrap();
        let te = Array2::from_shape_fn((layers, craters.columns()), |(_, c)| 120.0 + 260.0 * ((c * 104729) % 1000) as Float / 1000.0);
        let tf = Array2::from_shape_fn((layers, craters.facets()), |(_, f)| 150.0 + 200.0 * ((f * 7919) % 1000) as Float / 1000.0);
        gpu.upload(te.view()).unwrap();
        flat.upload(tf.view()).unwrap();
        let mut worst = 0.0f64;
        for (observer, wavelength) in [([0.2, 0.3, 0.93], Some(10e-6)), ([0.9, -0.4, 0.1], Some(8e-6)), ([0.0, 0.0, 1.0], None), ([-0.6, 0.6, 0.5], None)] {
            let mut want = vec![0.0 as Float; craters.facets()];
            craters.radiance(observer, tf.row(0), te.row(0), Thermal::Body(&prop), wavelength, &mut want).unwrap();
            let got = gpu.radiance(observer.map(|v| v as f32), &flat, wavelength.map(|w| w as f32)).unwrap();
            let most = want.iter().fold(0.0f64, |m, v| m.max(*v as f64));
            for (g, w) in got.iter().zip(&want) {
                worst = worst.max((*g as f64 - *w as f64).abs() / most);
            }
        }
        if measured() {
            println!("what an observer sees, GPU against CPU: {worst:.1e} of the largest");
        }
        assert!(worst < 1e-4, "{worst}");
    }
}
