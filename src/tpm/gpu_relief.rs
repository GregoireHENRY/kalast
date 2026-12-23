//! Roughness in the boundary condition on the GPU: the twin of `relief::ReliefColumns`.
//!
//! The triangles' columns are a `GpuStepper` of `facets * elements` columns. Before each of its steps the passes of
//! `shaders/tpm_relief.wgsl`, one thread a triangle of a facet, read the surfaces where the stepper keeps them and
//! write what each triangle absorbs where the stepper reads it: the sunlight past the relief by the horizons' table,
//! and the exchange inside the relief, followed by a fixed number of bounces that leaves the radiosities within
//! `1e-7` of their sum to every order. A step sends the Sun's direction and the sunlight, and nothing comes back.
//!
//! Every pass counts its threads (`gpu::Tally`: the elements' passes and the facets' each their own), checked at
//! every readback on the context: `radiance` is given again until each of its passes ran whole; a step's passes
//! cut short are an error at the next readback.

use std::sync::Arc;

use anyhow::{Result, bail};
use ndarray::{Array2, ArrayView2};
use wgpu::util::DeviceExt;

use super::core::{Laws, Newton, Thermal};
use super::craters::surfaces;
use super::gpu_stepper::GpuStepper;
use super::relief::{Bounces, ReliefColumns};
use super::stepper::Scheme;
use crate::Float;
use crate::gpu::{Context, Tally};

/// `Params` of `shaders/tpm_relief.wgsl`, field for field.
#[repr(C)]
#[derive(Copy, Clone, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    dir: [f32; 3],
    flux: f32,
    n_facets: u32,
    n_elements: u32,
    samples: u32,
    azimuths: u32,
    stride: u32,
    has_incoming: u32,
    albedo_a: f32,
    albedo_b: f32,
    lommel_seeliger: u32,
    thermal_mode: u32,
    scattered: u32,
    channel: u32,
    wavelength: f32,
    sigma: f32,
    density: f32,
    reflected: u32,
    layers: u32,
    hapke: u32,
    _pad: [u32; 2],
}

fn stored(device: &wgpu::Device, label: &str, contents: &[u8], extra: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | extra })
}

fn whole(binding: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() }
}

/// Bounces that leave a radiosity of reflectance `c` within `1e-7` of its sum to every order.
pub(crate) fn rounds_for(c: f64) -> usize {
    if !(c > 0.0) {
        return 0;
    }
    if c >= 1.0 {
        return 60;
    }
    ((1e-7f64).ln() / c.ln()).ceil().clamp(1.0, 60.0) as usize
}

/// The reliefs of a body's facets, their triangles' columns stepped on the GPU.
pub struct GpuReliefColumns {
    ctx: Arc<Context>,
    columns: ReliefColumns,
    stepper: GpuStepper,
    layers: usize,
    params: wgpu::Buffer,
    geom: wgpu::Buffer,
    horizon: wgpu::Buffer,
    facets: wgpu::Buffer,
    records: Vec<f32>,
    start: wgpu::Buffer,
    index: wgpu::Buffer,
    factor: wgpu::Buffer,
    sources: wgpu::Buffer,
    ping: wgpu::Buffer,
    pong: wgpu::Buffer,
    seen: wgpu::Buffer,
    readback: wgpu::Buffer,
    pipelines: [wgpu::ComputePipeline; 6],
    /// The threads that ran to their end: of the passes over the elements, and of the facets' pass.
    columns_tally: Tally,
    facets_tally: Tally,
    laws: Laws,
    has_incoming: bool,
    /// Bounces a step, and for what an observer sees.
    rounds: usize,
    rounds_seen: usize,
    dispatch: (u32, u32, u32),
    dispatch_facets: (u32, u32, u32),
}

impl GpuReliefColumns {
    /// The columns of `columns`' triangles, `layers` deep and `dz` (m) apart, each with its facet's column of
    /// `thermal` (`Properties`, or a `Ground` of the facets), stepped by `scheme`.
    pub fn new<'a>(ctx: Arc<Context>, columns: &ReliefColumns, layers: usize, dz: Float, thermal: impl Into<Thermal<'a>>, scheme: Scheme, newton: Newton) -> Result<Self> {
        let thermal = thermal.into();
        let (facets, n) = (columns.facets(), columns.elements());
        let laws = match &thermal {
            Thermal::Body(p) => p.laws,
            Thermal::Ground(g) => g.laws,
        };
        let stepper = match thermal {
            Thermal::Body(prop) => GpuStepper::new(ctx.clone(), layers, columns.columns(), dz, prop, scheme, newton)?,
            Thermal::Ground(g) => {
                let ground = columns.ground(g, layers)?;
                GpuStepper::new(ctx.clone(), layers, columns.columns(), dz, &ground, scheme, newton)?
            }
        };
        let (albedo, emissivity) = surfaces(thermal, facets)?;
        let at = |a: &ndarray::Array1<Float>, f: usize| if a.len() == 1 { a[0] } else { a[f] } as f64;
        let relief = columns.relief();
        let views = relief.views().expect("a ReliefColumns has its views");
        let geom: Vec<f32> = relief.triangles().iter().zip(&views.sky).flat_map(|(t, s)| [t.normal[0], t.normal[1], t.normal[2], t.area, *s].map(|v| v as f32)).collect();
        let mut records = Vec::with_capacity(14 * facets);
        for (f, fr) in columns.frames().iter().enumerate() {
            records.extend(fr.iter().flat_map(|r| r.map(|v| v as f32)));
            records.extend([at(&albedo, f) as f32, at(&emissivity, f) as f32, 1.0, 0.0, 0.0]);
        }
        let (mut most_v, mut most_ir) = (0.0f64, 0.0f64);
        for f in 0..facets {
            most_v = most_v.max(at(&albedo, f));
            most_ir = most_ir.max(1.0 - at(&emissivity, f));
        }
        let physics = columns.physics;
        let rounds = rounds_for(if physics.scattered { most_v } else { 0.0 }).max(rounds_for(if physics.thermal == Bounces::All { most_ir } else { 0.0 }));
        let rounds_seen = match (physics.reflected, physics.thermal) {
            (false, _) | (_, Bounces::None) => 0,
            (true, Bounces::One) => 1,
            (true, Bounces::All) => rounds_for(most_ir),
        };
        let horizon = relief.horizon_table();
        let device = &ctx.device;
        let none = wgpu::BufferUsages::empty();
        let cells = (facets * n) as u64;
        let scratch = |label: &str, len: u64, extra: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: 4 * len.max(1), usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | extra, mapped_at_creation: false })
        };
        let start: Vec<u32> = views.start.iter().map(|&s| s as u32).collect();
        let index = if views.index.is_empty() { vec![0u32] } else { views.index.clone() };
        let factor: Vec<f32> = if views.factor.is_empty() { vec![0.0] } else { views.factor.iter().map(|&v| v as f32).collect() };
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tpm relief"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/tpm_relief.wgsl").into()),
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
        Ok(Self {
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("tpm relief params"),
                size: std::mem::size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            geom: stored(device, "tpm relief geometry", bytemuck::cast_slice(&geom), none),
            horizon: stored(device, "tpm relief horizons", bytemuck::cast_slice(&horizon), none),
            facets: stored(device, "tpm relief facets", bytemuck::cast_slice(&records), none),
            records,
            start: stored(device, "tpm relief start", bytemuck::cast_slice(&start), none),
            index: stored(device, "tpm relief index", bytemuck::cast_slice(&index), none),
            factor: stored(device, "tpm relief factor", bytemuck::cast_slice(&factor), none),
            sources: scratch("tpm relief sources", 3 * cells, none),
            ping: scratch("tpm relief ping", 2 * cells, none),
            pong: scratch("tpm relief pong", 2 * cells, none),
            seen: scratch("tpm relief seen", facets as u64, wgpu::BufferUsages::COPY_SRC),
            readback: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("tpm relief readback"),
                size: 4 * cells.max(facets as u64),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            pipelines: ["sunlit", "emit", "seed", "bounce", "absorb", "radiance"].map(pipeline),
            columns_tally: Tally::new(&ctx, format!("the relief's passes over {} elements", columns.columns()), columns.columns() as u64),
            facets_tally: Tally::new(&ctx, format!("the relief's pass of {facets} facets"), facets as u64),
            laws,
            has_incoming: false,
            rounds,
            rounds_seen,
            dispatch: Context::dispatch_2d(cells),
            dispatch_facets: Context::dispatch_2d(facets as u64),
            columns: columns.clone(),
            stepper,
            layers,
            ctx,
        })
    }

    pub fn columns(&self) -> &ReliefColumns {
        &self.columns
    }

    pub fn context(&self) -> &Arc<Context> {
        &self.ctx
    }

    /// The stepper of the triangles' columns: `upload`, `download`, `set_bottom_flux`, `reset`.
    pub fn stepper(&mut self) -> &mut GpuStepper {
        &mut self.stepper
    }

    /// Bounces of the radiosities in a step.
    pub fn rounds(&self) -> usize {
        self.rounds
    }

    fn write_records(&self) {
        self.ctx.queue.write_buffer(&self.facets, 0, bytemuck::cast_slice(&self.records));
    }

    /// The lit fraction of each facet (the shadows cast on it by the body and by others), 1 by default.
    pub fn set_lit(&mut self, lit: &[f32]) -> Result<()> {
        let facets = self.columns.facets();
        if lit.len() != facets {
            bail!("{} lit fractions for {facets} facets", lit.len());
        }
        if let Some(v) = lit.iter().find(|v| !(**v >= 0.0 && **v <= 1.0)) {
            bail!("a lit fraction of {v}: from 0 to 1");
        }
        for (f, l) in lit.iter().enumerate() {
            self.records[14 * f + 11] = *l;
        }
        self.write_records();
        Ok(())
    }

    /// What other facets send to each facet, as `exchange::absorbed` gives it to a flat facet (W/m2); `None` for
    /// nothing, the default.
    pub fn set_incoming(&mut self, incoming: Option<(&[f32], &[f32])>) -> Result<()> {
        let facets = self.columns.facets();
        match incoming {
            None => self.has_incoming = false,
            Some((scattered, thermal)) => {
                if scattered.len() != facets || thermal.len() != facets {
                    bail!("{} and {} values of what other facets send, for {facets} facets", scattered.len(), thermal.len());
                }
                if let Some(v) = scattered.iter().chain(thermal).find(|v| !(v.is_finite() && **v >= 0.0)) {
                    bail!("light of {v} W/m2 from other facets: finite, 0 or more");
                }
                for f in 0..facets {
                    self.records[14 * f + 12] = scattered[f];
                    self.records[14 * f + 13] = thermal[f];
                }
                self.write_records();
                self.has_incoming = true;
            }
        }
        Ok(())
    }

    fn params(&self, dir: [f32; 3], flux: f32, channel: u32, wavelength: Option<f32>) -> Result<Params> {
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        if !(len > 0.0 && len.is_finite()) {
            bail!("the direction {dir:?} must be finite and not zero");
        }
        if !(flux >= 0.0 && flux.is_finite()) {
            bail!("sunlight of {flux} W/m2: it must be finite, 0 or more");
        }
        let relief = self.columns.relief();
        let physics = self.columns.physics;
        Ok(Params {
            dir: dir.map(|v| v / len),
            flux,
            n_facets: self.columns.facets() as u32,
            n_elements: self.columns.elements() as u32,
            samples: relief.samples() as u32,
            azimuths: relief.azimuths() as u32,
            stride: if channel == 2 { self.dispatch_facets.2 } else { self.dispatch.2 },
            has_incoming: self.has_incoming as u32,
            albedo_a: self.laws.albedo[0] as f32,
            albedo_b: self.laws.albedo[1] as f32,
            lommel_seeliger: self.laws.lommel_seeliger as u32,
            thermal_mode: match physics.thermal {
                Bounces::None => 0,
                Bounces::One => 1,
                Bounces::All => 2,
            },
            scattered: physics.scattered as u32,
            channel: channel.min(1),
            wavelength: wavelength.unwrap_or(0.0),
            sigma: crate::util::STEFAN_BOLTZMANN as f32,
            density: self.columns.density as f32,
            reflected: physics.reflected as u32,
            layers: self.layers as u32,
            hapke: self.laws.hapke as u32,
            _pad: [0; 2],
        })
    }

    fn bind(&self, pipeline: usize, entries: &[wgpu::BindGroupEntry<'_>]) -> wgpu::BindGroup {
        self.ctx.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("tpm relief"), layout: &self.pipelines[pipeline].get_bind_group_layout(0), entries })
    }

    fn dispatch_one(&self, encoder: &mut wgpu::CommandEncoder, pipeline: usize, bind: &wgpu::BindGroup, dispatch: (u32, u32, u32)) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tpm relief"), timestamp_writes: None });
        pass.set_pipeline(&self.pipelines[pipeline]);
        pass.set_bind_group(0, Some(bind), &[]);
        pass.dispatch_workgroups(dispatch.0, dispatch.1, 1);
    }

    /// `seed` and `rounds` of `bounce`: the radiosities from `sources`, left in the buffer it returns.
    fn follow(&self, encoder: &mut wgpu::CommandEncoder, rounds: usize) -> &wgpu::Buffer {
        let seed = self.bind(2, &[whole(0, &self.params), whole(5, &self.sources), whole(10, &self.ping), whole(14, self.columns_tally.buffer())]);
        self.dispatch_one(encoder, 2, &seed, self.dispatch);
        let (mut cur, mut other) = (&self.ping, &self.pong);
        for _ in 0..rounds {
            let b = self.bind(
                3,
                &[
                    whole(0, &self.params),
                    whole(3, &self.facets),
                    whole(5, &self.sources),
                    whole(6, &self.start),
                    whole(7, &self.index),
                    whole(8, &self.factor),
                    whole(9, cur),
                    whole(10, other),
                    whole(14, self.columns_tally.buffer()),
                ],
            );
            self.dispatch_one(encoder, 3, &b, self.dispatch);
            std::mem::swap(&mut cur, &mut other);
        }
        cur
    }

    /// The passes of a step: what each triangle absorbs, written where the stepper reads it.
    fn absorb(&self, sun: [f32; 3], flux: f32) -> Result<()> {
        let p = self.params(sun, flux, 0, None)?;
        self.ctx.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
        let mut encoder = self.ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tpm relief step") });
        let sunlit = self.bind(
            0,
            &[
                whole(0, &self.params),
                whole(1, &self.geom),
                whole(2, &self.horizon),
                whole(3, &self.facets),
                whole(4, self.stepper.temperatures_buffer()),
                whole(5, &self.sources),
                whole(14, self.columns_tally.buffer()),
            ],
        );
        self.dispatch_one(&mut encoder, 0, &sunlit, self.dispatch);
        let x = self.follow(&mut encoder, self.rounds);
        let absorb = self.bind(
            4,
            &[
                whole(0, &self.params),
                whole(1, &self.geom),
                whole(3, &self.facets),
                whole(5, &self.sources),
                whole(6, &self.start),
                whole(7, &self.index),
                whole(8, &self.factor),
                whole(9, x),
                whole(11, self.stepper.flux_buffer()),
                whole(14, self.columns_tally.buffer()),
            ],
        );
        self.dispatch_one(&mut encoder, 4, &absorb, self.dispatch);
        self.ctx.submit(encoder.finish());
        // sunlit, seed, the rounds, absorb
        for _ in 0..self.rounds + 3 {
            self.columns_tally.given();
        }
        Ok(())
    }

    /// One step of `dt` (s): what each triangle absorbs from the sunlight `flux` (W/m2 at the body) in the
    /// direction `sun` (the body's frame) and from the relief, then the columns. Nothing crosses to the host.
    pub fn step_sun(&mut self, sun: [f32; 3], flux: f32, dt: Float) -> Result<()> {
        self.absorb(sun, flux)?;
        self.stepper.step_flux(dt)
    }

    /// What each triangle absorbs (W/m2) for the surfaces as they stand: `ReliefColumns::absorbed` on the GPU,
    /// read back. For a comparison: `step_sun` does not read anything back.
    pub fn absorbed(&mut self, sun: [f32; 3], flux: f32) -> Result<Vec<f32>> {
        self.absorb(sun, flux)?;
        self.ctx.read_f32(self.stepper.flux_buffer(), &self.readback, self.columns.columns() as u64)
    }

    /// The triangles' temperatures, `(layers, columns)`. Blocking.
    pub fn download(&self) -> Result<Array2<Float>> {
        self.stepper.download()
    }

    /// The triangles' temperatures, `(layers, columns)` as `core::columns` lays them out.
    pub fn upload(&mut self, t: ArrayView2<'_, Float>) -> Result<()> {
        // The columns given anew: what the relief's passes computed before no longer bears on them.
        self.columns_tally.clear();
        self.facets_tally.clear();
        self.stepper.upload(t)
    }

    /// What each facet sends toward the observer in the direction `observer` (the body's frame), per unit of its
    /// area: `ReliefColumns::radiance`, the facets' flat parts read from `flat` -- a `GpuStepper` of the facets
    /// on the same context -- where they are. At `wavelength` (m), or over all wavelengths for `None`. Read back.
    pub fn radiance(&self, observer: [f32; 3], flat: &GpuStepper, wavelength: Option<f32>) -> Result<Vec<f32>> {
        if !Arc::ptr_eq(flat.context(), &self.ctx) {
            bail!("the facets' stepper is on another GPU context: build both on one");
        }
        let (layers, facets) = flat.dim();
        if facets != self.columns.facets() || layers != self.layers {
            bail!("a stepper of {layers} layers under {facets} facets for reliefs of {} facets, {} layers", self.columns.facets(), self.layers);
        }
        if let Some(w) = wavelength
            && !(w > 0.0 && w.is_finite())
        {
            bail!("a wavelength of {w} m: it must be positive");
        }
        let p = self.params(observer, 0.0, 1, wavelength)?;
        self.ctx.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
        self.ctx.until_finished(&[&self.columns_tally, &self.facets_tally], "the relief's radiance", || {
            let mut encoder = self.ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tpm relief radiance") });
            let emit = self.bind(1, &[whole(0, &self.params), whole(3, &self.facets), whole(4, self.stepper.temperatures_buffer()), whole(5, &self.sources), whole(14, self.columns_tally.buffer())]);
            self.dispatch_one(&mut encoder, 1, &emit, self.dispatch);
            let x = self.follow(&mut encoder, self.rounds_seen);
            // The facets' pass reads the same parameters with the facets' dispatch width: a second uniform.
            let pf = Params { stride: self.dispatch_facets.2, ..p };
            let params_f = self.ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("tpm relief radiance params"),
                contents: bytemuck::bytes_of(&pf),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let radiance = self.bind(
                5,
                &[whole(0, &params_f), whole(1, &self.geom), whole(2, &self.horizon), whole(3, &self.facets), whole(9, x), whole(12, flat.temperatures_buffer()), whole(13, &self.seen), whole(14, self.facets_tally.buffer())],
            );
            self.dispatch_one(&mut encoder, 5, &radiance, self.dispatch_facets);
            self.ctx.submit(encoder.finish());
            // emit, seed, the rounds seen; the facets'
            for _ in 0..self.rounds_seen + 2 {
                self.columns_tally.given();
            }
            self.facets_tally.given();
            Ok(())
        })?;
        self.ctx.read_f32(&self.seen, &self.readback, self.columns.facets() as u64)
    }
}

#[cfg(test)]
mod tests {
    use ndarray::{Array1, ArrayView1};

    use super::super::core::columns;
    use super::super::properties::Properties;
    use super::super::relief::{Emission, Physics, Relief, Senshu, ViewMethod};
    use super::super::stepper::{Stepper, Surface};
    use super::*;

    const PI: f64 = std::f64::consts::PI;

    fn device() -> Option<Arc<Context>> {
        Context::with_functions_of_its_own()
    }

    fn measured() -> bool {
        std::env::var("KALAST_MEASURE").is_ok()
    }

    fn material(albedo: Float, emissivity: Float) -> Properties {
        let mut p = Properties { albedo, emissivity, density: 1500.0, heat_capacity: 600.0, thermal_inertia: 200.0, ..Default::default() };
        p.compute_conductivity_diffusivity();
        p
    }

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

    /// Each physics, a relief of 512 triangles under 40 facets: what each triangle absorbs and what each facet
    /// shows, the GPU's against the CPU's. A point whose horizon is within a float's rounding of the Sun's height
    /// is lit on one side and not the other: such elements differ by a point's share of the sunlight. So: most
    /// within 1e-4 of the largest, the rest bounded by a point's share.
    #[test]
    fn the_gpu_is_the_cpu() {
        let Some(ctx) = device() else { return };
        // The albedo's law: none, Lommel-Seeliger's, Hapke's.
        for (physics, method, law) in [(Physics::KALAST, ViewMethod::Rays { rays: 256 }, 0), (Physics::SENSHU, ViewMethod::Disc, 1), (Physics::SENSHU, ViewMethod::Disc, 2)] {
            let mut r = Relief::senshu(Senshu { divisions: 1, ..Default::default() }, true, 4, 360).unwrap();
            r.compute_views(method).unwrap();
            let c = ReliefColumns::new(&normals(40), Arc::new(r), 0.9, physics).unwrap();
            let mut prop = material(0.1, 0.9);
            prop.laws.lommel_seeliger = law == 1;
            prop.laws.hapke = law == 2;
            let layers = 8;
            let mut gpu = GpuReliefColumns::new(ctx.clone(), &c, layers, 0.003, &prop, Scheme::CrankNicolson, Newton::default()).unwrap();
            let t = Array2::from_shape_fn((layers, c.columns()), |(_, k)| 150.0 + 200.0 * ((k * 7919) % 1000) as Float / 1000.0);
            gpu.upload(t.view()).unwrap();
            let lit: Vec<Float> = (0..c.facets()).map(|f| if f % 7 == 0 { 0.4 } else { 1.0 }).collect();
            gpu.set_lit(&lit.iter().map(|v| *v as f32).collect::<Vec<_>>()).unwrap();
            let (sc, th): (Vec<Float>, Vec<Float>) = (0..c.facets()).map(|f| (2.0 * (f % 3) as Float, 15.0 * (f % 4) as Float)).unzip();
            gpu.set_incoming(Some((&sc.iter().map(|v| *v as f32).collect::<Vec<_>>(), &th.iter().map(|v| *v as f32).collect::<Vec<_>>()))).unwrap();
            let point = 1.0 / c.relief().samples() as f64;
            for sun in [[0.3, -0.5, 0.81], [1.0, 0.2, 0.1]] {
                let mut want = vec![0.0 as Float; c.columns()];
                let inc = Some((ArrayView1::from(&sc), ArrayView1::from(&th)));
                c.absorbed(sun, 900.0, Some(ArrayView1::from(&lit)), t.row(0), Thermal::Body(&prop), inc, &mut want).unwrap();
                let got = gpu.absorbed(sun.map(|v| v as f32), 900.0).unwrap();
                let most = want.iter().fold(0.0f64, |m, v| m.max(*v as f64));
                let mut apart: Vec<f64> = got.iter().zip(&want).map(|(g, w)| (*g as f64 - *w as f64).abs() / most).collect();
                apart.sort_by(|a, b| a.partial_cmp(b).unwrap());
                let (median, worst) = (apart[apart.len() / 2], apart[apart.len() - 1]);
                let edge = apart.iter().filter(|&&a| a >= 1e-4).count();
                if measured() {
                    println!("{physics:?}: absorbed, of the largest: median {median:.1e}, worst {worst:.1e}, {edge} of {} past 1e-4", apart.len());
                }
                assert!(median < 1e-5 && worst < 1.01 * point && edge * 100 <= apart.len(), "{physics:?}: median {median}, worst {worst}, {edge} past 1e-4");
            }
            // What each facet shows, its flat parts from a stepper of its own.
            let mut flat = GpuStepper::new(ctx.clone(), layers, c.facets(), 0.003, &prop, Scheme::CrankNicolson, Newton::default()).unwrap();
            let tf = Array2::from_shape_fn((layers, c.facets()), |(_, f)| 200.0 + (f % 9) as Float * 10.0);
            flat.upload(tf.view()).unwrap();
            let observer = [-0.2, 0.4, 0.89];
            let got = gpu.radiance(observer.map(|v| v as f32), &flat, Some(10e-6)).unwrap();
            let mut want = vec![0.0 as Float; c.facets()];
            c.radiance(observer, tf.row(0), t.row(0), Thermal::Body(&prop), Emission::Wavelength(10e-6), &mut want).unwrap();
            let most = want.iter().fold(0.0f64, |m, v| m.max(*v as f64));
            let worst = got.iter().zip(&want).map(|(g, w)| (*g as f64 - *w as f64).abs() / most).fold(0.0, f64::max);
            if measured() {
                println!("{physics:?}: radiance, worst {worst:.1e} of the largest");
            }
            assert!(worst < 2e-3, "{physics:?}: {worst}");
        }
    }

    /// A day of steps on the GPU against the same on the CPU.
    #[test]
    fn a_day_on_the_gpu_is_the_cpus() {
        let Some(ctx) = device() else { return };
        let mut r = Relief::senshu(Senshu { divisions: 1, ..Default::default() }, true, 4, 360).unwrap();
        r.compute_views(ViewMethod::Rays { rays: 256 }).unwrap();
        let c = ReliefColumns::new(&normals(12), Arc::new(r), 1.0, Physics::KALAST).unwrap();
        let prop = material(0.1, 0.9);
        let (layers, dz, steps) = (24, 0.004, 96);
        let period = 6.0 * 3600.0;
        let dt = (period / steps as f64) as Float;
        let mut gpu = GpuReliefColumns::new(ctx, &c, layers, dz, &prop, Scheme::CrankNicolson, Newton::default()).unwrap();
        let mut t = columns(layers, c.columns(), 220.0);
        gpu.upload(t.view()).unwrap();
        let mut stepper = Stepper::new(Scheme::CrankNicolson);
        let mut q = vec![0.0 as Float; c.columns()];
        for m in 0..2 * steps {
            let w = 2.0 * PI * (m as f64 + 0.5) / steps as f64;
            let sun = [w.cos(), w.sin(), 0.3];
            c.absorbed(sun, 1000.0, None, t.row(0), Thermal::Body(&prop), None, &mut q).unwrap();
            stepper.step(t.view_mut(), Surface::Flux(Array1::from(q.clone()).view()), &prop, dt, dz, 0.0).unwrap();
            gpu.step_sun(sun.map(|v| v as f32), 1000.0, dt).unwrap();
        }
        let g = gpu.download().unwrap();
        let worst = g.iter().zip(t.iter()).map(|(a, b)| (*a as f64 - *b as f64).abs()).fold(0.0, f64::max);
        let mean = g.iter().zip(t.iter()).map(|(a, b)| (*a as f64 - *b as f64).abs()).sum::<f64>() / t.len() as f64;
        if measured() {
            println!("two days: the GPU's columns {mean:.3} K from the CPU's on the mean, {worst:.3} K at worst");
        }
        assert!(mean < 0.05 && worst < 3.0, "mean {mean} K, worst {worst} K");
    }
}
