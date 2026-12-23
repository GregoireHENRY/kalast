//! What facets send to one another, on the GPU: the twin of `exchange`.
//!
//! `exchange` says what is computed. `shaders/tpm_exchange.wgsl` is the same sums, one thread a facet over its own
//! row of the sparse view factors, a dispatch a reflection. The two differ in how fast they run and in rounding:
//! the GPU adds in single precision.
//!
//! A thread cannot say that the series has settled, and reading the radiosity back at each pass would cost more
//! than the passes. So the number of passes is decided here before anything is sent: each pass shrinks what is
//! left by at most the largest of `reflectivity x row sum` over the facets, which is known from the view factors
//! and the surfaces, and the passes are as many as bring that under the tolerance.
//!
//! Every thread of every pass counts itself (`gpu::Tally`), and every readback on the context checks the counts:
//! `absorbed` is given again until each of its passes ran whole; an `exchange` cut short by the system, whose
//! sums went into the steppers' fluxes, is an error at the next readback.

use std::num::NonZeroU64;
use std::sync::Arc;

use anyhow::{Result, bail};
use wgpu::util::DeviceExt;

use super::exchange::{Absorbed, Bounces, ViewFactors, check};
use crate::Float;
use crate::gpu::{Context, Tally};
use crate::util::STEFAN_BOLTZMANN;

/// `Params` of `shaders/tpm_exchange.wgsl`, field for field.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    n_facets: u32,
    stride: u32,
    sigma: f32,
    /// 1: the visible series starts one pass late, its source the second scattering of a law's first.
    delay: u32,
}

/// `LawParams` of `shaders/tpm_exchange_law.wgsl`, field for field.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct LawParams {
    sun: [f32; 3],
    law: u32,
    n_facets: u32,
    stride: u32,
    heights: u32,
    words: u32,
    h: [[f32; 4]; 8],
}

/// The sunlight's first scattering by a law on the GPU (`directional::Scattering`'s): its passes and buffers.
struct GpuLaw {
    params: wgpu::Buffer,
    sun: std::sync::atomic::AtomicBool,
    passes: [(wgpu::ComputePipeline, wgpu::BindGroup); 4],
    /// Kept for the bind groups: the facets' geometry, the counts, the facets' state, the first irradiance.
    _buffers: [wgpu::Buffer; 4],
}

/// A whole buffer at a binding.
fn whole(binding: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() }
}

/// The exchange between the facets of one set of view factors and surfaces, on the GPU.
pub struct GpuExchange {
    ctx: Arc<Context>,
    factors: ViewFactors,
    albedo: Vec<Float>,
    emissivity: Vec<Float>,
    /// The largest `reflectivity x row sum`, in the visible and in the thermal infrared.
    ratio: (f64, f64),
    given: wgpu::Buffer,
    out: wgpu::Buffer,
    readback: wgpu::Buffer,
    /// `[0]` reads the first radiosity array and writes the second, `[1]` the other way.
    binds: [wgpu::BindGroup; 2],
    source: wgpu::ComputePipeline,
    bounce: wgpu::ComputePipeline,
    absorb: wgpu::ComputePipeline,
    dispatch: (u32, u32),
    /// Two a facet, albedo and emissivity, as the passes read them.
    props: wgpu::Buffer,
    gather: wgpu::ComputePipeline,
    scatter: wgpu::ComputePipeline,
    /// What a body without craters binds where the craters' incoming light would be.
    nowhere: wgpu::Buffer,
    /// The two radiosity arrays, two a facet (the visible, the thermal infrared), written in turn from the second.
    radiosity: [wgpu::Buffer; 2],
    /// The passes of the last exchange: its radiosity is in `radiosity[last % 2]` (0: none yet).
    last: std::sync::atomic::AtomicUsize,
    /// The passes' params, whose `delay` a law sets.
    params: wgpu::Buffer,
    /// The view factors' rows: starts, columns, values.
    rows: [wgpu::Buffer; 3],
    /// The sunlight's first scattering by a law, if one is set.
    law: Option<GpuLaw>,
    /// The threads of every pass, a facet each, that ran to their end.
    tally: Tally,
}

/// A body as `GpuExchange::exchange` takes it: its stepper, its facets the next ones of the exchange's, and its
/// craters, if it has them, to be given what other facets send.
pub struct Body<'a> {
    pub stepper: &'a mut super::gpu_stepper::GpuStepper,
    pub craters: Option<&'a mut super::gpu_craters::GpuCraterColumns>,
}

impl GpuExchange {
    /// For `factors`, a row and a column for each facet of every body, and each facet's albedo and emissivity.
    pub fn new(ctx: Arc<Context>, factors: &ViewFactors, albedo: &[Float], emissivity: &[Float]) -> Result<Self> {
        check(factors, albedo, emissivity, None, None, Bounces::default())?;
        let n = factors.rows();
        if n == 0 {
            bail!("an exchange between no facets");
        }
        let (start, column, value) = factors.csr();
        if value.len() > u32::MAX as usize {
            bail!("{} view factors: more than a row start of the GPU counts", value.len());
        }
        let sums = factors.row_sums();
        let most = |reflects: &dyn Fn(usize) -> f64| (0..n).fold(0.0_f64, |m, i| m.max(reflects(i) * sums[i] as f64));
        let ratio = (most(&|i| albedo[i] as f64), most(&|i| 1.0 - emissivity[i] as f64));

        let device = &ctx.device;
        let (gx, gy, stride) = Context::dispatch_2d(n as u64);
        let stored = |label: &str, contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            })
        };
        // a buffer cannot be empty: a matrix without a view factor keeps one that no row reaches
        let start32: Vec<u32> = start.iter().map(|&s| s as u32).collect();
        let column32: Vec<u32> = if column.is_empty() { vec![0] } else { column.to_vec() };
        let value32: Vec<f32> = if value.is_empty() { vec![0.0] } else { value.iter().map(|&v| v as f32).collect() };
        let props: Vec<f32> = (0..n).flat_map(|i| [albedo[i] as f32, emissivity[i] as f32]).collect();
        let start_buf = stored("tpm exchange start", bytemuck::cast_slice(&start32));
        let column_buf = stored("tpm exchange column", bytemuck::cast_slice(&column32));
        let value_buf = stored("tpm exchange value", bytemuck::cast_slice(&value32));
        let props_buf = stored("tpm exchange props", bytemuck::cast_slice(&props));
        let zeros = |label: &str, extra: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 2 * n as u64 * 4,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | extra,
                mapped_at_creation: false,
            })
        };
        let given = zeros("tpm exchange given", wgpu::BufferUsages::empty());
        let radiosity = [zeros("tpm exchange radiosity a", wgpu::BufferUsages::empty()), zeros("tpm exchange radiosity b", wgpu::BufferUsages::empty())];
        let out = zeros("tpm exchange absorbed", wgpu::BufferUsages::COPY_SRC);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tpm exchange readback"),
            size: 2 * n as u64 * 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let params = Params { n_facets: n as u32, stride, sigma: STEFAN_BOLTZMANN as f32, delay: 0 };
        let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tpm exchange params"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let storage = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let tally = Tally::new(&ctx, format!("the exchange between {n} facets"), n as u64);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tpm exchange"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(std::mem::size_of::<Params>() as u64),
                    },
                    count: None,
                },
                storage(1, true),
                storage(2, true),
                storage(3, true),
                storage(4, true),
                storage(5, true),
                storage(6, true),
                storage(7, false),
                storage(8, false),
                storage(9, false),
            ],
        });
        let bind = |before: &wgpu::Buffer, after: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("tpm exchange"),
                layout: &layout,
                entries: &[
                    whole(0, &params_buf),
                    whole(1, &start_buf),
                    whole(2, &column_buf),
                    whole(3, &value_buf),
                    whole(4, &props_buf),
                    whole(5, &given),
                    whole(6, before),
                    whole(7, after),
                    whole(8, &out),
                    whole(9, tally.buffer()),
                ],
            })
        };
        let binds = [bind(&radiosity[0], &radiosity[1]), bind(&radiosity[1], &radiosity[0])];

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tpm exchange"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/tpm_exchange.wgsl").into()),
        });
        let io = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tpm exchange io"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/tpm_exchange_io.wgsl").into()),
        });
        let io_pipeline = |entry_point: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry_point),
                layout: None,
                module: &io,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tpm exchange"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry_point: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let nowhere = stored("tpm exchange nowhere", bytemuck::cast_slice(&[0.0f32; 2]));
        let (gather, scatter) = (io_pipeline("gather"), io_pipeline("scatter"));
        Ok(Self {
            source: pipeline("source"),
            bounce: pipeline("bounce"),
            absorb: pipeline("absorb"),
            ctx,
            factors: factors.clone(),
            albedo: albedo.to_vec(),
            emissivity: emissivity.to_vec(),
            ratio,
            given,
            out,
            readback,
            binds,
            dispatch: (gx, gy),
            gather,
            scatter,
            nowhere,
            props: props_buf,
            radiosity: radiosity.clone(),
            last: std::sync::atomic::AtomicUsize::new(0),
            params: params_buf.clone(),
            rows: [start_buf.clone(), column_buf.clone(), value_buf.clone()],
            law: None,
            tally,
        })
    }

    /// The sunlight's first scattering by `scattering`'s law (`directional`), from now on: Lommel–Seeliger's or
    /// Hapke's; Lambert's takes it back to the exchange as it was. Its facets are the exchange's. The direction
    /// of the Sun is to be given before each run (`set_sun`). At most 64 rays a point (32 heights).
    pub fn set_scattering(&mut self, scattering: &super::directional::Scattering) -> Result<()> {
        use super::directional::Law;
        let n = self.facets();
        if scattering.facets() != n {
            bail!("a scattering law for {} facets and an exchange between {n}", scattering.facets());
        }
        let law = match scattering.law() {
            Law::Lambert => {
                self.law = None;
                return Ok(());
            }
            Law::LommelSeeliger => 1u32,
            Law::Hapke => 2u32,
        };
        let (heights, counts) = scattering.counts();
        if heights.len() > 32 {
            bail!("{} heights of rays: the GPU takes 32 at most (64 directions a point)", heights.len());
        }
        let nh = heights.len();
        let words = nh.div_ceil(4);
        let mut packed = vec![0u32; n * words];
        for i in 0..n {
            for h in 0..nh {
                packed[i * words + h / 4] |= (counts[i * nh + h] as u32) << (8 * (h % 4));
            }
        }
        let geometry: Vec<f32> = (0..n)
            .flat_map(|i| {
                let (f, body) = scattering.facet(i);
                [f.centre.x as f32, f.centre.y as f32, f.centre.z as f32, body as f32, f.normal.x as f32, f.normal.y as f32, f.normal.z as f32, 0.0]
            })
            .collect();
        let mut h = [[0.0f32; 4]; 8];
        for (k, &v) in heights.iter().enumerate() {
            h[k / 4][k % 4] = v as f32;
        }
        let (_, _, stride) = Context::dispatch_2d(n as u64);
        let device = &self.ctx.device;
        let lp = LawParams { sun: [0.0, 0.0, 1.0], law, n_facets: n as u32, stride, heights: nh as u32, words: words as u32, h };
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tpm exchange law params"),
            contents: bytemuck::bytes_of(&lp),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let stored = |label: &str, contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage: wgpu::BufferUsages::STORAGE })
        };
        let geometry = stored("tpm exchange law geometry", bytemuck::cast_slice(&geometry));
        let counts = stored("tpm exchange law counts", bytemuck::cast_slice(if packed.is_empty() { &[0u32][..] } else { &packed }));
        let blank = |label: &str, size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false })
        };
        let state = blank("tpm exchange law state", 16 * n as u64);
        let first = blank("tpm exchange law first", 4 * n as u64);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tpm exchange law"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/tpm_exchange_law.wgsl").into()),
        });
        let [start, column, value] = &self.rows;
        let pass = |entry_point: &str, entries: &[wgpu::BindGroupEntry<'_>]| {
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry_point),
                layout: None,
                module: &module,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            });
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(entry_point), layout: &pipeline.get_bind_group_layout(0), entries });
            (pipeline, bind)
        };
        let passes = [
            pass(
                "prepare",
                &[
                    whole(0, &params),
                    whole(1, start),
                    whole(2, column),
                    whole(3, value),
                    whole(4, &self.props),
                    whole(5, &self.given),
                    whole(6, &geometry),
                    whole(7, &counts),
                    whole(8, &state),
                    whole(11, self.tally.buffer()),
                ],
            ),
            pass(
                "first_light",
                &[
                    whole(0, &params),
                    whole(1, start),
                    whole(2, column),
                    whole(3, value),
                    whole(5, &self.given),
                    whole(6, &geometry),
                    whole(8, &state),
                    whole(9, &first),
                    whole(11, self.tally.buffer()),
                ],
            ),
            pass("law_source", &[whole(0, &params), whole(4, &self.props), whole(5, &self.given), whole(9, &first), whole(11, self.tally.buffer())]),
            pass("law_after", &[whole(0, &params), whole(4, &self.props), whole(9, &first), whole(10, &self.out), whole(11, self.tally.buffer())]),
        ];
        self.law = Some(GpuLaw { params, sun: std::sync::atomic::AtomicBool::new(false), passes, _buffers: [geometry, counts, state, first] });
        Ok(())
    }

    /// The direction of the Sun in the facets' frame, for a law's first scattering (`set_scattering`).
    pub fn set_sun(&self, sun: glam::DVec3) -> Result<()> {
        let Some(law) = &self.law else { bail!("no scattering law: set_scattering first") };
        let s = sun.normalize_or_zero();
        if s == glam::DVec3::ZERO || !s.is_finite() {
            bail!("the direction of the Sun is {sun}");
        }
        // The sun's place in LawParams: its first twelve bytes.
        self.ctx.queue.write_buffer(&law.params, 0, bytemuck::cast_slice(&[s.x as f32, s.y as f32, s.z as f32]));
        law.sun.store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    /// Whether a law is set, and the Sun given for it.
    fn law_ready(&self) -> Result<Option<&GpuLaw>> {
        match &self.law {
            None => Ok(None),
            Some(law) if law.sun.load(std::sync::atomic::Ordering::Relaxed) => Ok(Some(law)),
            Some(_) => bail!("a scattering law is set and the direction of the Sun is not: set_sun first"),
        }
    }

    /// The law's passes before the series (`prepare`, `first_light`, `law_source`) or after it (`law_after`).
    fn law_passes<'p>(&'p self, law: &'p GpuLaw, pass: &mut wgpu::ComputePass<'_>, after: bool) {
        let range = if after { 3..4 } else { 0..3 };
        for k in range {
            let (pipeline, bind) = &law.passes[k];
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, Some(bind), &[]);
            pass.dispatch_workgroups(self.dispatch.0, self.dispatch.1, 1);
        }
    }

    /// `delay` of the passes' params: 1 with a law.
    fn set_delay(&self, law: bool) {
        // `delay` is Params' fourth u32.
        self.ctx.queue.write_buffer(&self.params, 12, bytemuck::bytes_of(&(law as u32)));
    }

    pub fn context(&self) -> &Arc<Context> {
        &self.ctx
    }

    /// Where the last exchange (`exchange` or `absorbed`) left the radiosities, two a facet (what each sends out
    /// in the visible and in the thermal infrared, W/m2), for `GpuRecoil`; `None` before the first.
    pub(crate) fn last_radiosity(&self) -> Option<&wgpu::Buffer> {
        match self.last.load(std::sync::atomic::Ordering::Relaxed) {
            0 => None,
            passes => Some(&self.radiosity[passes % 2]),
        }
    }

    /// The exchange inside the GPU's stepping loop, nothing crossing to the host: what each body's facets scatter
    /// of the direct sunlight (from what its stepper's `insolate` wrote: the flux over `1 - A` times `A`, or with
    /// an albedo that changes with the angle of incidence the sunlight less the flux) and their surface
    /// temperatures gathered into the exchange, the
    /// reflections followed as `absorbed` follows them, and what each facet absorbs added to its stepper's flux,
    /// for `step_flux`; a body's craters are given it as what other facets send. `bodies` in the order of the
    /// exchange's facets, all on its context.
    pub fn exchange(&self, bodies: &mut [Body<'_>], bounces: Bounces) -> Result<()> {
        let total: usize = bodies.iter().map(|b| b.stepper.dim().1).sum();
        if total != self.facets() {
            bail!("{total} facets in the bodies for an exchange between {}", self.facets());
        }
        for b in bodies.iter() {
            if !Arc::ptr_eq(b.stepper.context(), &self.ctx) || b.craters.as_ref().is_some_and(|c| !Arc::ptr_eq(c.context(), &self.ctx)) {
                bail!("a body's stepper or craters on another GPU context: build them all on one");
            }
            if let Some(c) = &b.craters
                && c.craters().facets() != b.stepper.dim().1
            {
                bail!("craters of {} facets for a body of {}", c.craters().facets(), b.stepper.dim().1);
            }
            // With an albedo that changes with the angle of incidence, what a facet scatters of the direct
            // sunlight is what falls on it less what it absorbs, both written by the stepper's sunlight pass.
            if b.stepper.albedo_law() != [0.0, 0.0] && !b.stepper.incident_buffer().1 {
                bail!(
                    "a body's albedo changes with the angle of incidence (albedo_incidence) and its flux did not come \
                     from insolate: the exchange inside the GPU's loop takes what a facet scatters as the sunlight \
                     falling on it less what it absorbs, which insolate writes. Call insolate before the exchange, or \
                     give the exchange the sunlight from the host (absorbed, with incident_albedo)"
                );
            }
        }
        let law = self.law_ready()?;
        if law.is_some() && bodies.iter().any(|b| !b.stepper.incident_buffer().1) {
            bail!(
                "a scattering law takes the sunlight falling on each facet, which a body's sunlight pass writes: call \
                 insolate (or step_sun) on every body before the exchange"
            );
        }
        let passes = self.passes(bounces)?;
        // The sources and the passes write the radiosity arrays in turn, the first write the second array: the
        // last, `passes % 2`.
        self.last.store(passes, std::sync::atomic::Ordering::Relaxed);
        self.set_delay(law.is_some());
        let device = &self.ctx.device;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tpm exchange in the loop") });
        let mut offset = 0u32;
        let mut ios = Vec::with_capacity(bodies.len());
        for b in bodies.iter_mut() {
            let (layers, n) = b.stepper.dim();
            let (gx, gy, stride) = Context::dispatch_2d(n as u64);
            let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("tpm exchange io"),
                contents: bytemuck::cast_slice(&[
                    offset,
                    n as u32,
                    layers as u32,
                    stride,
                    b.craters.is_some() as u32,
                    (b.stepper.albedo_law() != [0.0, 0.0]) as u32,
                    law.is_some() as u32,
                    0,
                ]),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let gather = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("tpm exchange gather"),
                layout: &self.gather.get_bind_group_layout(0),
                entries: &[
                    whole(0, &params),
                    whole(1, &self.props),
                    whole(2, b.stepper.flux_buffer()),
                    whole(3, b.stepper.temperatures_buffer()),
                    whole(4, &self.given),
                    whole(8, b.stepper.incident_buffer().0),
                    whole(9, self.tally.buffer()),
                ],
            });
            let incoming = match b.craters.as_mut() {
                Some(c) => c.incoming_from_the_gpu().clone(),
                None => self.nowhere.clone(),
            };
            let scatter = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("tpm exchange scatter"),
                layout: &self.scatter.get_bind_group_layout(0),
                entries: &[whole(0, &params), whole(5, &self.out), whole(6, b.stepper.flux_buffer()), whole(7, &incoming), whole(9, self.tally.buffer())],
            });
            ios.push((gather, scatter, (gx, gy), n as u64));
            offset += n as u32;
        }
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tpm exchange in the loop"), timestamp_writes: None });
            pass.set_pipeline(&self.gather);
            for (gather, _, (gx, gy), _) in &ios {
                pass.set_bind_group(0, Some(gather), &[]);
                pass.dispatch_workgroups(*gx, *gy, 1);
            }
            if let Some(law) = law {
                self.law_passes(law, &mut pass, false);
            }
            let mut turn = 0;
            pass.set_pipeline(&self.source);
            pass.set_bind_group(0, Some(&self.binds[turn]), &[]);
            pass.dispatch_workgroups(self.dispatch.0, self.dispatch.1, 1);
            pass.set_pipeline(&self.bounce);
            for _ in 1..passes {
                turn = 1 - turn;
                pass.set_bind_group(0, Some(&self.binds[turn]), &[]);
                pass.dispatch_workgroups(self.dispatch.0, self.dispatch.1, 1);
            }
            turn = 1 - turn;
            pass.set_pipeline(&self.absorb);
            pass.set_bind_group(0, Some(&self.binds[turn]), &[]);
            pass.dispatch_workgroups(self.dispatch.0, self.dispatch.1, 1);
            if let Some(law) = law {
                self.law_passes(law, &mut pass, true);
            }
            pass.set_pipeline(&self.scatter);
            for (_, scatter, (gx, gy), _) in &ios {
                pass.set_bind_group(0, Some(scatter), &[]);
                pass.dispatch_workgroups(*gx, *gy, 1);
            }
        }
        self.ctx.submit(encoder.finish());
        // Each body's gather and scatter, a dispatch of its facets (counted from 0); the series, `passes` and the
        // absorbed; a law, four.
        for (_, _, _, n) in &ios {
            self.tally.given_range(0, *n);
            self.tally.given_range(0, *n);
        }
        for _ in 0..passes + 1 + 4 * law.is_some() as usize {
            self.tally.given();
        }
        Ok(())
    }

    /// The facets.
    pub fn facets(&self) -> usize {
        self.factors.rows()
    }

    /// The passes `absorbed` will take for `bounces`: as given, or, to follow the reflections to the end, as many
    /// as bring what is left under the tolerance in both series.
    pub fn passes(&self, bounces: Bounces) -> Result<usize> {
        if !(bounces.tolerance > 0.0 && bounces.tolerance.is_finite()) {
            bail!("a tolerance of {} on the radiosity", bounces.tolerance);
        }
        if bounces.most != 0 {
            return Ok(bounces.most);
        }
        let needs = |ratio: f64, name: &str| -> Result<usize> {
            if ratio <= 0.0 {
                return Ok(1);
            }
            if ratio >= 1.0 {
                bail!("the {name} does not settle: a cavity that absorbs nothing");
            }
            // after k passes what is left is under ratio^k / (1 - ratio) of the largest source
            let k = ((bounces.tolerance as f64 * (1.0 - ratio)).ln() / ratio.ln()).ceil().max(0.0) as usize + 1;
            if k > Bounces::LIMIT {
                bail!("the {name} needs {k} reflections to settle to {}: more than {}", bounces.tolerance, Bounces::LIMIT);
            }
            Ok(k)
        };
        Ok(needs(self.ratio.0, "scattered sunlight")?.max(needs(self.ratio.1, "thermal radiation")?))
    }

    /// What every facet absorbs from the others, as `exchange::absorbed`. Blocking: the result is read back.
    pub fn absorbed(&self, incident: Option<&[Float]>, temperature: Option<&[Float]>, bounces: Bounces) -> Result<Absorbed> {
        self.absorbed_with(incident, None, temperature, bounces)
    }

    /// `absorbed`, with each facet's albedo for the direct sunlight given apart, as `exchange::absorbed_with`.
    pub fn absorbed_with(&self, incident: Option<&[Float]>, incident_albedo: Option<&[Float]>, temperature: Option<&[Float]>, bounces: Bounces) -> Result<Absorbed> {
        check(&self.factors, &self.albedo, &self.emissivity, incident, temperature, bounces)?;
        let n = self.facets();
        super::exchange::check_incident_albedo(incident_albedo, n)?;
        let law = self.law_ready()?;
        let passes = self.passes(bounces)?;
        self.last.store(passes, std::sync::atomic::Ordering::Relaxed);
        let direct = incident_albedo.unwrap_or(&self.albedo);
        // What each facet scatters of the direct sunlight, in single precision as the shader multiplied it; with a
        // law, the sunlight falling on it, which the law's passes scatter.
        let given: Vec<f32> = (0..n)
            .flat_map(|i| {
                let sun = incident.map_or(0.0, |s| if law.is_some() { s[i] as f32 } else { direct[i] as f32 * s[i] as f32 });
                [sun, temperature.map_or(0.0, |t| t[i] as f32)]
            })
            .collect();
        self.set_delay(law.is_some());
        // Given until each pass ran whole, the inputs written again each time: a law's passes write over them.
        self.ctx.until_finished(&[&self.tally], "the exchange between facets", || {
            self.ctx.queue.write_buffer(&self.given, 0, bytemuck::cast_slice(&given));
            let mut encoder = self.ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tpm exchange") });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tpm exchange"), timestamp_writes: None });
                if let Some(law) = law {
                    self.law_passes(law, &mut pass, false);
                }
                // the sources go to the second array; each pass then reads the array the one before wrote
                let mut turn = 0;
                pass.set_pipeline(&self.source);
                pass.set_bind_group(0, Some(&self.binds[turn]), &[]);
                pass.dispatch_workgroups(self.dispatch.0, self.dispatch.1, 1);
                pass.set_pipeline(&self.bounce);
                for _ in 1..passes {
                    turn = 1 - turn;
                    pass.set_bind_group(0, Some(&self.binds[turn]), &[]);
                    pass.dispatch_workgroups(self.dispatch.0, self.dispatch.1, 1);
                }
                turn = 1 - turn;
                pass.set_pipeline(&self.absorb);
                pass.set_bind_group(0, Some(&self.binds[turn]), &[]);
                pass.dispatch_workgroups(self.dispatch.0, self.dispatch.1, 1);
                if let Some(law) = law {
                    self.law_passes(law, &mut pass, true);
                }
            }
            self.ctx.submit(encoder.finish());
            for _ in 0..passes + 1 + 4 * law.is_some() as usize {
                self.tally.given();
            }
            Ok(())
        })?;
        let flat = self.ctx.read_f32(&self.out, &self.readback, 2 * n as u64)?;
        Ok(Absorbed {
            scattered: (0..n).map(|i| if incident.is_some() { flat[2 * i] as Float } else { 0.0 }).collect(),
            thermal: (0..n).map(|i| if temperature.is_some() { flat[2 * i + 1] as Float } else { 0.0 }).collect(),
            scattered_bounces: if incident.is_some() { passes } else { 0 },
            thermal_bounces: if temperature.is_some() { passes } else { 0 },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::exchange::absorbed;
    use super::*;
    use crate::Vec3;

    fn measured(what: &str) {
        if std::env::var("KALAST_MEASURE").is_ok() {
            println!("    measured: {what}");
        }
    }

    /// A device, or `None` with a word where there is none: these tests then check nothing.
    fn device() -> Option<Arc<Context>> {
        match Context::for_tests() {
            Ok(ctx) => Some(ctx),
            Err(e) => {
                println!("    no GPU here, nothing checked: {e}");
                None
            }
        }
    }

    /// Numbers that look random and are the same every time.
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self) -> Float {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 40) as f64 / (1u64 << 24) as f64) as Float
        }
    }

    /// `n` facets, each seeing about `per_row` others, every row summing to `sum`.
    fn scattered_factors(n: usize, per_row: usize, sum: Float, dice: &mut Dice) -> ViewFactors {
        let (mut start, mut column, mut value) = (vec![0], Vec::new(), Vec::new());
        for i in 0..n {
            let mut row: Vec<(u32, Float)> = Vec::new();
            for _ in 0..per_row {
                let j = (dice.roll() * n as Float) as usize % n;
                if j != i && !row.iter().any(|(c, _)| *c as usize == j) {
                    row.push((j as u32, 0.05 + dice.roll()));
                }
            }
            row.sort_by_key(|(c, _)| *c);
            let total: Float = row.iter().map(|(_, v)| v).sum();
            for (c, v) in row {
                column.push(c);
                value.push(v * sum / total);
            }
            start.push(value.len());
        }
        ViewFactors::from_csr(n, start, column, value).unwrap()
    }

    fn apart(a: &[Float], b: &[Float]) -> f64 {
        let scale = b.iter().fold(0.0_f64, |m, &v| m.max(v.abs() as f64)).max(1.0e-30);
        a.iter().zip(b).fold(0.0_f64, |m, (&x, &y)| m.max((x as f64 - y as f64).abs())) / scale
    }

    #[test]
    fn the_exchange_in_the_gpu_s_loop_is_the_hosts() {
        plates(false);
    }

    /// The same with an albedo that grows with the Sun's angle of incidence, under a low Sun: what a facet
    /// scatters of the direct sunlight is what it does not absorb of it, on the GPU (the sunlight falling on it
    /// less the flux, both from its stepper's sunlight pass) as on the host (`absorbed_with`).
    #[test]
    fn the_exchange_in_the_gpu_s_loop_takes_the_albedos_law() {
        plates(true);
    }

    fn plates(law: bool) {
        // Two plates facing each other, one in the sunlight, the other facing away: what warms the second is the
        // first's scattered sunlight and heat. Stepped on the GPU without a readback, and on the host as a script
        // would, insolation, exchange and step one after another.
        use super::super::core::{Newton, columns};
        use super::super::gpu_stepper::GpuStepper;
        use super::super::properties::Properties;
        use super::super::stepper::{Scheme, Stepper, Surface};
        // With the law the sunlight comes through the shader's own `acos`: not on a software adapter, whose
        // functions are approximations (`Context::with_functions_of_its_own`).
        let Some(ctx) = (if law { Context::with_functions_of_its_own() } else { device() }) else { return };
        let plate = |z: Float, up: bool| -> Vec<[Vec3; 3]> {
            let mut out = Vec::new();
            for i in 0..3 {
                for j in 0..3 {
                    let (x, y) = (i as Float * 0.5 - 0.75, j as Float * 0.5 - 0.75);
                    let (a, b, c, d) = (Vec3::new(x, y, z), Vec3::new(x + 0.5, y, z), Vec3::new(x + 0.5, y + 0.5, z), Vec3::new(x, y + 0.5, z));
                    if up { out.extend([[a, b, c], [a, c, d]]) } else { out.extend([[a, c, b], [a, d, c]]) }
                }
            }
            out
        };
        let (lower, upper) = (plate(0.0, true), plate(1.0, false));
        let all: Vec<[Vec3; 3]> = lower.iter().chain(&upper).copied().collect();
        let factors = ViewFactors::exact(&all);
        let n = all.len();
        let mut prop = Properties { albedo: 0.3, emissivity: 0.8, density: 1500.0, heat_capacity: 600.0, thermal_inertia: 50.0, conductivity: 50.0 * 50.0 / 9e5, diffusivity: 50.0 * 50.0 / 9e5 / 9e5, ..Default::default() };
        if law {
            prop.laws.albedo = super::super::core::Laws::MOON_ALBEDO;
        }
        let (albedo, emissivity) = (vec![prop.albedo; n], vec![prop.emissivity; n]);
        let (layers, dz, dt, steps) = (20, 0.002 as Float, 60.0 as Float, 200);
        let gpu_ex = GpuExchange::new(ctx.clone(), &factors, &albedo, &emissivity).unwrap();
        let newton = Newton { threshold: 1e-4, iterations: 30 };
        let mut gpu: Vec<GpuStepper> = [lower.len(), upper.len()].iter().map(|&m| GpuStepper::new(ctx.clone(), layers, m, dz, &prop, Scheme::CrankNicolson, newton).unwrap()).collect();
        let mut cpu: Vec<(Stepper, ndarray::Array2<Float>)> = [lower.len(), upper.len()]
            .iter()
            .map(|&m| {
                let mut s = Stepper::new(Scheme::CrankNicolson);
                s.newton = newton;
                (s, columns(layers, m, 150.0))
            })
            .collect();
        let centres_normals = |tris: &[[Vec3; 3]]| -> (Vec<f32>, Vec<f32>) {
            let c: Vec<f32> = tris.iter().flat_map(|t| ((t[0] + t[1] + t[2]) / 3.0).to_array()).map(|v| v as f32).collect();
            let nn: Vec<f32> = tris.iter().flat_map(|t| (t[1] - t[0]).cross(t[2] - t[0]).normalize().to_array()).map(|v| v as f32).collect();
            (c, nn)
        };
        for (g, tris) in gpu.iter_mut().zip([&lower, &upper]) {
            let (c, nn) = centres_normals(tris);
            g.set_geometry(&c, &nn).unwrap();
            g.upload(columns(layers, tris.len(), 150.0).view()).unwrap();
        }
        let au = 1.495978707e11f32;
        // With the law, a Sun 70 degrees from the lower plate's normal, where its albedo is nearly twice 0.3.
        let sun = if law { [au, 0.1 * au, 0.36 * au] } else { [0.2 * au, 0.1 * au, au] };
        let mut most_albedo = 0.0 as Float;
        for _ in 0..steps {
            // On the GPU: nothing read back.
            for g in gpu.iter_mut() {
                g.insolate(sun, au).unwrap();
            }
            {
                let (a, b) = gpu.split_at_mut(1);
                let mut bodies = [Body { stepper: &mut a[0], craters: None }, Body { stepper: &mut b[0], craters: None }];
                gpu_ex.exchange(&mut bodies, Bounces::default()).unwrap();
            }
            for g in gpu.iter_mut() {
                g.step_flux(dt).unwrap();
            }
            // On the host.
            let mut incident = Vec::with_capacity(n);
            let mut direct = Vec::with_capacity(n);
            let mut surface = Vec::with_capacity(n);
            for ((_, t), tris) in cpu.iter().zip([&lower, &upper]) {
                for (f, tri) in tris.iter().enumerate() {
                    let p = (tri[0] + tri[1] + tri[2]) / 3.0;
                    let nn = (tri[1] - tri[0]).cross(tri[2] - tri[0]).normalize();
                    let v = Vec3::from_array(sun.map(|x| x as Float)) - p;
                    let d = v.length();
                    let cosi = nn.dot(v / d).max(0.0);
                    let r = d / au as Float;
                    incident.push(crate::util::SOLAR_CONSTANT as Float * cosi / (r * r));
                    direct.push(prop.laws.albedo_at(prop.albedo, cosi));
                    surface.push(t[[0, f]]);
                }
            }
            most_albedo = direct.iter().zip(&incident).filter(|(_, s)| **s > 0.0).fold(most_albedo, |m, (a, _)| m.max(*a));
            let got = super::super::exchange::absorbed_with(&factors, &albedo, &emissivity, Some(&incident), Some(&direct), Some(&surface), Bounces::default()).unwrap();
            let mut at = 0;
            for (s, t) in cpu.iter_mut() {
                let m = t.ncols();
                let flux: Vec<Float> = (0..m).map(|f| (1.0 - direct[at + f]) * incident[at + f] + got.scattered[at + f] + got.thermal[at + f]).collect();
                s.step(t.view_mut(), Surface::Flux(ndarray::ArrayView1::from(&flux)), &prop, dt, dz, 0.0).unwrap();
                at += m;
            }
        }
        let mut worst = 0.0 as Float;
        for (g, (_, t)) in gpu.iter().zip(&cpu) {
            let d = g.download().unwrap();
            worst = worst.max(d.iter().zip(t.iter()).map(|(a, b)| (a - b).abs()).fold(0.0, Float::max));
        }
        // The plate facing away is warmed by the other: well over what it would be without.
        let away = cpu[1].1.row(0).iter().copied().fold(Float::INFINITY, Float::min);
        measured(&format!(
            "the exchange inside the GPU's loop against the host's, {steps} steps{}: {worst:.4} K at most; the plate facing away at {away:.1} K",
            if law { format!(", the albedo's law (the lit plate's albedo {most_albedo:.3})") } else { String::new() }
        ));
        assert!(worst < 0.01, "{worst} K");
        if law {
            assert!(most_albedo > 0.5, "the law at work: {most_albedo}");
            assert!(away > 150.5, "{away} K");
        } else {
            assert!(away > 160.0, "{away} K");
        }
    }

    #[test]
    fn the_gpu_takes_an_albedo_for_the_direct_sunlight() {
        let Some(ctx) = device() else { return };
        let mut dice = Dice(11);
        let n = 2000;
        let factors = scattered_factors(n, 30, 0.7, &mut dice);
        let albedo: Vec<Float> = (0..n).map(|_| 0.05 + 0.3 * dice.roll()).collect();
        let direct: Vec<Float> = albedo.iter().map(|a| (a + 0.5 * dice.roll()).min(1.0)).collect();
        let emissivity = vec![0.9 as Float; n];
        let sun: Vec<Float> = (0..n).map(|_| (1361.0 * (dice.roll() - 0.4)).max(0.0)).collect();
        let gpu = GpuExchange::new(ctx, &factors, &albedo, &emissivity).unwrap();
        let want = super::super::exchange::absorbed_with(&factors, &albedo, &emissivity, Some(&sun), Some(&direct), None, Bounces::default()).unwrap();
        let got = gpu.absorbed_with(Some(&sun), Some(&direct), None, Bounces::default()).unwrap();
        let plain = gpu.absorbed(Some(&sun), None, Bounces::default()).unwrap();
        let most = want.scattered.iter().fold(0.0 as Float, |m, v| m.max(*v));
        let apart = |a: &[Float], b: &[Float]| a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0 as Float, Float::max) / most;
        measured(&format!("an albedo for the direct sunlight, GPU against CPU: {:.1e} of the largest flux", apart(&got.scattered, &want.scattered)));
        assert!(apart(&got.scattered, &want.scattered) < 1e-5, "{}", apart(&got.scattered, &want.scattered));
        assert!(apart(&plain.scattered, &want.scattered) > 0.1, "the two albedos are told apart");
        assert!(gpu.absorbed_with(Some(&sun), Some(&direct[..5]), None, Bounces::default()).is_err());
    }

    #[test]
    fn the_gpu_absorbs_what_the_cpu_absorbs() {
        let Some(ctx) = device() else { return };
        let mut dice = Dice(7);
        let n = 3000;
        let factors = scattered_factors(n, 40, 0.7, &mut dice);
        let albedo: Vec<Float> = (0..n).map(|_| 0.05 + 0.5 * dice.roll()).collect();
        let emissivity: Vec<Float> = (0..n).map(|_| 0.6 + 0.4 * dice.roll()).collect();
        let sun: Vec<Float> = (0..n).map(|_| (1361.0 * (dice.roll() - 0.4)).max(0.0)).collect();
        let temperature: Vec<Float> = (0..n).map(|_| 120.0 + 250.0 * dice.roll()).collect();
        let gpu = GpuExchange::new(ctx, &factors, &albedo, &emissivity).unwrap();
        for most in [1, 2, 5, 0] {
            let bounces = Bounces { most, ..Default::default() };
            let want = absorbed(&factors, &albedo, &emissivity, Some(&sun), Some(&temperature), bounces).unwrap();
            let got = gpu.absorbed(Some(&sun), Some(&temperature), bounces).unwrap();
            let (s, t) = (apart(&got.scattered, &want.scattered), apart(&got.thermal, &want.thermal));
            measured(&format!(
                "{n} facets, bounces {most}: the GPU within {s:.1e} (scattered) and {t:.1e} (thermal) of the CPU, in {} passes against {} and {}",
                got.scattered_bounces, want.scattered_bounces, want.thermal_bounces
            ));
            // followed to the end, the two stop at different passes, each within its tolerance of the sum
            let allowed = if most == 0 { 5.0e-6 } else { 2.0e-6 };
            assert!(s < allowed && t < allowed, "bounces {most}: {s} and {t}");
        }
        // one of the two left out is zero, and the other unchanged
        let only = gpu.absorbed(None, Some(&temperature), Bounces { most: 3, ..Default::default() }).unwrap();
        let both = gpu.absorbed(Some(&sun), Some(&temperature), Bounces { most: 3, ..Default::default() }).unwrap();
        assert!(only.scattered.iter().all(|&v| v == 0.0) && only.thermal == both.thermal && only.scattered_bounces == 0);
    }

    #[test]
    fn an_isothermal_closed_box_absorbs_what_it_emits_on_the_gpu() {
        let Some(ctx) = device() else { return };
        let (x, y, z) = (Vec3::X * 1.3, Vec3::Y * 0.8, Vec3::Z * 2.1);
        let o = Vec3::new(-0.4, 0.2, 0.1);
        let face = |origin: Vec3, e1: Vec3, e2: Vec3| [[origin, origin + e1, origin + e1 + e2], [origin, origin + e1 + e2, origin + e2]];
        let faces = [face(o, x, y), face(o + z, y, x), face(o, z, x), face(o + y, x, z), face(o, y, z), face(o + x, z, y)];
        let triangles: Vec<_> = faces.iter().flatten().copied().collect();
        let factors = ViewFactors::exact(&triangles);
        let temperature = vec![280.0; 12];
        let black = STEFAN_BOLTZMANN as f64 * 280.0_f64.powi(4);
        for e in [1.0, 0.9, 0.5, 0.2] {
            let gpu = GpuExchange::new(ctx.clone(), &factors, &[0.1; 12], &[e; 12]).unwrap();
            let got = gpu.absorbed(None, Some(&temperature), Bounces { most: 0, tolerance: 1.0e-7 }).unwrap();
            let worst = got.thermal.iter().fold(0.0_f64, |m, &v| m.max((v as f64 / (e as f64 * black) - 1.0).abs()));
            measured(&format!("isothermal box on the GPU, emissivity {e}: within {worst:.1e} of e sigma T^4 in {} passes", got.thermal_bounces));
            assert!(worst < 2.0e-5, "emissivity {e}: off by {worst}");
        }
    }

    #[test]
    fn a_law_s_first_scattering_on_the_gpu_is_the_cpu_s() {
        use super::super::directional::{Law, Scattering, absorbed as by_law};
        let Some(ctx) = device() else { return };
        // An open box looking inward, each face cut in four, and a plate above it facing down: two bodies.
        let quad = |o: Vec3, e1: Vec3, e2: Vec3| -> Vec<[Vec3; 3]> {
            let mut t = Vec::new();
            for (a, b) in [(0.0, 0.0), (0.5, 0.0), (0.0, 0.5), (0.5, 0.5)] {
                let p = o + e1 * a + e2 * b;
                let (u, v) = (e1 * 0.5, e2 * 0.5);
                t.extend([[p, p + u, p + u + v], [p, p + u + v, p + v]]);
            }
            t
        };
        let (x, y, z) = (Vec3::X * 2.0, Vec3::Y * 1.5, Vec3::Z);
        let o = Vec3::ZERO;
        let mut t: Vec<[Vec3; 3]> = [quad(o, x, y), quad(o, z, x), quad(o + y, x, z), quad(o, y, z), quad(o + x, z, y)].concat();
        let box_facets = t.len();
        t.extend(quad(Vec3::new(-0.5, -0.5, 1.8), Vec3::Y * 2.5, Vec3::X * 3.0));
        let n = t.len();
        let factors = ViewFactors::exact(&t);
        let sun = glam::DVec3::new(0.3, 0.2, 0.93).normalize();
        let normals: Vec<glam::DVec3> = t.iter().map(|t| super::super::forces::Facet::of(t).normal).collect();
        let incident: Vec<Float> = normals.iter().map(|nn| (1000.0 * nn.dot(sun).max(0.0)) as Float).collect();
        let temperature: Vec<Float> = (0..n).map(|i| (200.0 + 7.0 * i as f64) as Float).collect();
        let (albedo, emissivity) = (vec![0.12 as Float; n], vec![0.9 as Float; n]);
        for law in [Law::LommelSeeliger, Law::Hapke] {
            let sc = Scattering::new(&t, &[(0, box_facets), (box_facets, n - box_facets)], law, 32).unwrap();
            let mut gpu = GpuExchange::new(ctx.clone(), &factors, &albedo, &emissivity).unwrap();
            // A law set and no Sun given is refused.
            gpu.set_scattering(&sc).unwrap();
            assert!(gpu.absorbed(Some(&incident), Some(&temperature), Bounces::default()).is_err());
            gpu.set_sun(sun).unwrap();
            for most in [1, 3, 0] {
                let b = Bounces { most, tolerance: 1e-7 };
                let cpu = by_law(&factors, &albedo, &emissivity, Some(&incident), None, Some(&temperature), sun, &sc, b).unwrap();
                let got = gpu.absorbed(Some(&incident), Some(&temperature), b).unwrap();
                let scale = cpu.scattered.iter().fold(0.0_f64, |m, &v| m.max(v as f64));
                assert!(scale > 1.0, "{law:?}: little light scattered ({scale})");
                for i in 0..n {
                    let d = (got.scattered[i] as f64 - cpu.scattered[i] as f64).abs();
                    assert!(d < 2e-5 * scale, "{law:?}, {most} bounces, facet {i}: GPU {} against CPU {}", got.scattered[i], cpu.scattered[i]);
                    let dt = (got.thermal[i] as f64 - cpu.thermal[i] as f64).abs();
                    assert!(dt < 2e-5 * cpu.thermal.iter().fold(0.0_f64, |m, &v| m.max(v as f64)), "{law:?} thermal, facet {i}");
                }
            }
            // Lambert's takes the exchange back as it was.
            gpu.set_scattering(&Scattering::new(&t, &[(0, n)], Law::Lambert, 2).unwrap()).unwrap();
            let plain = gpu.absorbed(Some(&incident), Some(&temperature), Bounces::default()).unwrap();
            let host = super::super::exchange::absorbed(&factors, &albedo, &emissivity, Some(&incident), Some(&temperature), Bounces::default()).unwrap();
            let scale = host.scattered.iter().fold(0.0_f64, |m, &v| m.max(v as f64));
            assert!(plain.scattered.iter().zip(&host.scattered).all(|(g, c)| ((g - c) as f64).abs() < 2e-5 * scale));
        }
    }

    #[test]
    fn the_gpu_refuses_what_the_cpu_refuses() {
        let Some(ctx) = device() else { return };
        let square = ViewFactors::from_csr(2, vec![0, 1, 2], vec![1, 0], vec![0.3, 0.1]).unwrap();
        assert!(GpuExchange::new(ctx.clone(), &square, &[0.1], &[0.9, 0.9]).is_err());
        assert!(GpuExchange::new(ctx.clone(), &square, &[0.1, 1.2], &[0.9, 0.9]).is_err());
        let wide = ViewFactors::from_csr(3, vec![0, 1, 2], vec![1, 2], vec![0.3, 0.1]).unwrap();
        assert!(GpuExchange::new(ctx.clone(), &wide, &[0.1, 0.1], &[0.9, 0.9]).is_err());
        let gpu = GpuExchange::new(ctx.clone(), &square, &[0.1, 0.1], &[0.9, 0.9]).unwrap();
        assert!(gpu.absorbed(Some(&[1.0]), None, Bounces::default()).is_err());
        assert!(gpu.absorbed(None, Some(&[200.0, -1.0]), Bounces::default()).is_err());
        assert!(gpu.absorbed(None, None, Bounces { most: 0, tolerance: 0.0 }).is_err());
        let none = gpu.absorbed(None, None, Bounces::default()).unwrap();
        assert!(none.scattered == vec![0.0, 0.0] && none.thermal == vec![0.0, 0.0]);
        // two mirrors facing each other and nothing else: it never settles, and says so before sending anything
        let mirrors = ViewFactors::from_csr(2, vec![0, 1, 2], vec![1, 0], vec![1.0, 1.0]).unwrap();
        let gpu = GpuExchange::new(ctx, &mirrors, &[1.0, 1.0], &[0.9, 0.9]).unwrap();
        let err = gpu.absorbed(Some(&[10.0, 0.0]), None, Bounces::default()).unwrap_err();
        assert!(err.to_string().contains("does not settle"), "{err}");
        // a number of bounces asked for is taken as given
        assert_eq!(gpu.passes(Bounces { most: 4, ..Default::default() }).unwrap(), 4);
    }
}
