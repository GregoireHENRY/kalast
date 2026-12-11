//! TPM2's relief on the GPU (Shimaki et al. 2020): the twin of `relief::ReliefProfiles`.
//!
//! The reference facets, one a latitude, are a `GpuReliefColumns` stepped through the turns; after each step of the
//! last, `keep` in `shaders/tpm_relief_profiles.wgsl` copies their triangles' surfaces into a buffer that stays on
//! the GPU, `(latitude, step, triangle)` as the CPU keeps them. What a facet of any shape shows: the radiance each
//! triangle sends at each latitude and kept step, made once an emission (`emit`, then `bounce` as far as the
//! physics follows the reflections) and kept for the next images; then one thread a facet reads the reliefs of its
//! normal's two nearest latitudes, one look at each serving its two nearest steps, since what is seen of a relief
//! does not change with the time of day. Where each facet falls among the latitudes and the steps, and the observer
//! in each reference's frame, are the CPU's arithmetic in double precision on the host: only the steps and the sums
//! over the triangles are single precision.
//!
//! A pass may not finish. macOS aborts a command buffer of a process that keeps the GPU from the screen ("Impacting
//! Interactivity" in the system's log, seen on an M-series laptop for the facets' pass queued behind the radiances'
//! hundreds of submissions): the threads it had not reached write nothing, the rest of the command buffer runs, and
//! wgpu reports nothing. So the passes that make the radiances and the facets' count the threads that reach their
//! end (`done`), the host reads the counts back before it uses what a pass wrote, and a pass that fell short is run
//! again after a pause that grows (the system aborts at once what is given back at once: three tries in a fifth of
//! a second were seen to fail), an error after `TRIES`. Reading the counts back is also the wait that keeps the
//! queue short. The steps' passes are not counted: each is a few milliseconds.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use wgpu::util::DeviceExt;

use super::core::Newton;
use super::craters::for_each_facet;
use super::gpu_relief::{GpuReliefColumns, rounds_for};
use super::properties::Properties;
use super::relief::{Bounces, Emission, Physics, Relief, ReliefColumns};
use super::roughness::{C1, C2};
use super::stepper::Scheme;
use crate::Float;
use crate::gpu::Context;

const PI: f64 = std::f64::consts::PI;

/// Facets a submission of the radiance's pass: a pass of any size stays a short one (a tenth of a second on a
/// laptop's GPU for a relief of 2048 triangles), which neither Windows resets nor macOS aborts as a rule.
const FACETS_A_PASS: usize = 1 << 14;
/// Threads a count of `done`: the shader's `>> 10`.
const BLOCK: usize = 1 << 10;
/// Times a pass is given to the GPU before its not finishing is an error, and the pause before the first new try
/// (ms), three times longer before each next: 5 ms to 3.6 s, 5.5 s in all.
const TRIES: usize = 8;
const PAUSE_MS: u64 = 5;

const KEEP: usize = 0;
const EMIT: usize = 1;
const BOUNCE: usize = 2;
const RADIANCE: usize = 3;

/// `Params` of `shaders/tpm_relief_profiles.wgsl`, field for field.
#[repr(C)]
#[derive(Copy, Clone, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    n_elements: u32,
    samples: u32,
    azimuths: u32,
    steps: u32,
    count: u32,
    stride: u32,
    layers: u32,
    step: u32,
    base: u32,
    mode: u32,
    n_table: u32,
    _pad0: u32,
    emissivity: f32,
    planck_a: f32,
    planck_b: f32,
    sigma: f32,
    t_min: f32,
    t_scale: f32,
    reflect: f32,
    _pad1: f32,
}

fn stored(device: &wgpu::Device, label: &str, contents: &[u8], extra: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | extra })
}

fn empty(device: &wgpu::Device, label: &str, len: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: 4 * len.max(1), usage, mapped_at_creation: false })
}

fn whole(binding: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() }
}

/// `relief::dot` and `relief::unit`, the same arithmetic.
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let n = dot(a, a).sqrt();
    (n > 0.0 && n.is_finite()).then(|| [a[0] / n, a[1] / n, a[2] / n])
}

/// The radiance each triangle sends at each latitude and kept step, of one emission (`Emission::key`, the CPU's
/// own), and a latitude's scratch.
struct Radiances {
    key: Option<(u8, u64)>,
    all: wgpu::Buffer,
    sources: wgpu::Buffer,
    ping: wgpu::Buffer,
    pong: wgpu::Buffer,
}

/// What the radiance's pass reads of a facet: `looks` and `which` of the shader.
#[derive(Clone, Copy, Default)]
struct Look {
    f: [f32; 12],
    u: [u32; 6],
}

/// A relief stepped through a day at each of a set of latitudes on the GPU, and what a facet of any shape shows by
/// the latitude and the local time of its normal: `ReliefProfiles`, the same arguments, the same results to a
/// float's rounding.
pub struct GpuReliefProfiles {
    ctx: Arc<Context>,
    columns: ReliefColumns,
    /// The latitudes (rad), increasing.
    latitudes: Vec<f64>,
    steps: usize,
    /// The Sun's hour angle at the first kept step, and its change from a step to the next (rad).
    hour0: f64,
    dhour: f64,
    emissivity: f64,
    /// Bounces of what the triangles reflect in what is seen.
    rounds_seen: usize,
    params: wgpu::Buffer,
    geom: wgpu::Buffer,
    horizon: wgpu::Buffer,
    start: wgpu::Buffer,
    index: wgpu::Buffer,
    factor: wgpu::Buffer,
    /// The triangles' surfaces through the last turn, `(latitude, step, triangle)`.
    kept: wgpu::Buffer,
    /// The threads that ran to their end since it was cleared, a count a block of `BLOCK`, and its readback.
    done: wgpu::Buffer,
    done_back: wgpu::Buffer,
    /// Passes run again because the GPU had not finished them.
    redone: AtomicUsize,
    pipelines: [wgpu::ComputePipeline; 4],
    /// The last emission's radiances: one radiance a call at a time, which also keeps one call's `params` its own.
    radiances: Mutex<Option<Radiances>>,
}

impl GpuReliefProfiles {
    /// `relief` stepped at each of `latitudes` (rad; a facet of a sphere whose normal is there, at the longitude 0,
    /// spin about `z`), the Sun from `suns` (its direction in the body's frame at equal steps over one turn) at
    /// `flux` W/m2, `rotations` turns of `period` seconds by `scheme`, through `layers` layers `dz` apart of `prop`
    /// from `t0` K: `ReliefProfiles::run`. What the last turn leaves stays on the GPU.
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        ctx: Arc<Context>,
        relief: Arc<Relief>,
        physics: Physics,
        latitudes: &[f64],
        prop: &Properties,
        suns: &[[f64; 3]],
        flux: f64,
        period: f64,
        rotations: usize,
        layers: usize,
        dz: Float,
        scheme: Scheme,
        newton: Newton,
        t0: Float,
    ) -> Result<Self> {
        if latitudes.is_empty() || latitudes.windows(2).any(|w| !(w[1] > w[0])) || latitudes.iter().any(|b| !(b.abs() <= PI / 2.0)) {
            bail!("latitudes from -90 to 90 degrees, increasing, one or more");
        }
        if suns.len() < 8 {
            bail!("{} directions of the Sun for a turn: 8 or more", suns.len());
        }
        if !(period > 0.0 && period.is_finite()) || rotations == 0 {
            bail!("{rotations} turns of {period} s: one or more, of a positive length");
        }
        let hour = |s: &[f64; 3]| s[1].atan2(s[0]);
        let hour0 = hour(&suns[0]);
        let mut dhour = (hour(&suns[1]) - hour0 + PI).rem_euclid(2.0 * PI) - PI;
        if dhour.abs() < 1e-12 {
            bail!("the Sun does not turn about the body's z axis from a step to the next");
        }
        let steps = suns.len();
        // One turn in `steps` steps, whatever way the body spins.
        dhour = dhour.signum() * 2.0 * PI / steps as f64;
        let normals: Vec<[f64; 3]> = latitudes.iter().map(|b| [b.cos(), 0.0, b.sin()]).collect();
        let columns = ReliefColumns::new(&normals, relief, 1.0, physics)?;
        let this = Self::on(ctx.clone(), columns, latitudes.to_vec(), steps, hour0, dhour, prop.emissivity as f64)?;

        let dt = (period / steps as f64) as Float;
        let mut gpu = GpuReliefColumns::new(ctx, &this.columns, layers, dz, prop, scheme, newton)?;
        gpu.upload(super::core::columns(layers, this.columns.columns(), t0).view())?;
        let surfaces = gpu.stepper().temperatures_buffer().clone();
        let cells = this.columns.columns();
        let dispatch = Context::dispatch_2d(cells as u64);
        let keep = this.bind(KEEP, &[whole(0, &this.params), whole(3, &surfaces), whole(4, &this.kept)]);
        for turn in 0..rotations {
            for (m, sun) in suns.iter().enumerate() {
                gpu.step_sun(sun.map(|v| v as f32), flux as f32, dt)?;
                if turn + 1 == rotations {
                    let p = Params { count: cells as u32, stride: dispatch.2, layers: layers as u32, step: m as u32, ..this.base() };
                    this.submit(&p, |encoder| this.dispatch_one(encoder, KEEP, &keep, dispatch));
                }
            }
            // A turn done before the next is given, so that what waits on the queue stays a turn's.
            this.wait()?;
        }
        Ok(this)
    }

    /// The buffers and the passes, for `columns`' reliefs kept at `steps` steps.
    fn on(ctx: Arc<Context>, columns: ReliefColumns, latitudes: Vec<f64>, steps: usize, hour0: f64, dhour: f64, emissivity: f64) -> Result<Self> {
        let n = columns.elements();
        let kept = (latitudes.len() * steps * n) as u64;
        let limits = ctx.device.limits();
        let most = (limits.max_storage_buffer_binding_size as u64).min(limits.max_buffer_size);
        if 4 * kept > most || kept > u32::MAX as u64 {
            bail!(
                "{} latitudes of {steps} steps of {n} triangles are {:.0} MB a buffer, past this GPU's {:.0} MB: fewer latitudes or steps",
                latitudes.len(),
                4.0 * kept as f64 / 1e6,
                most as f64 / 1e6
            );
        }
        let relief = columns.relief();
        let views = relief.views().expect("a ReliefColumns has its views");
        let geom: Vec<f32> = relief.triangles().iter().zip(&views.sky).flat_map(|(t, s)| [t.normal[0], t.normal[1], t.normal[2], t.area, *s].map(|v| v as f32)).collect();
        let start: Vec<u32> = views.start.iter().map(|&s| s as u32).collect();
        let index = if views.index.is_empty() { vec![0u32] } else { views.index.clone() };
        let factor: Vec<f32> = if views.factor.is_empty() { vec![0.0] } else { views.factor.iter().map(|&v| v as f32).collect() };
        // `ReliefColumns::radiances`: the emitted radiance alone, or with what is reflected of it once or to every
        // order (`radiosity` to 1e-7 of its sum, `rounds_for` the bounces that leave as little).
        let physics = columns.physics;
        let rounds_seen = match (physics.reflected && emissivity < 1.0, physics.thermal) {
            (false, _) | (_, Bounces::None) => 0,
            (true, Bounces::One) => 1,
            (true, Bounces::All) => rounds_for(1.0 - emissivity),
        };
        // A count a block of threads, for the largest pass counted: a latitude's steps, or a pass of facets.
        let blocks = (steps * n).max(FACETS_A_PASS).div_ceil(BLOCK) as u64;
        let device = &ctx.device;
        let none = wgpu::BufferUsages::empty();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tpm relief profiles"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/tpm_relief_profiles.wgsl").into()),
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
                label: Some("tpm relief profiles params"),
                size: std::mem::size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            geom: stored(device, "tpm relief profiles geometry", bytemuck::cast_slice(&geom), none),
            horizon: stored(device, "tpm relief profiles horizons", bytemuck::cast_slice(relief.horizon_table()), none),
            start: stored(device, "tpm relief profiles start", bytemuck::cast_slice(&start), none),
            index: stored(device, "tpm relief profiles index", bytemuck::cast_slice(&index), none),
            factor: stored(device, "tpm relief profiles factor", bytemuck::cast_slice(&factor), none),
            kept: empty(device, "tpm relief profiles kept", kept, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC),
            done: empty(device, "tpm relief profiles done", blocks, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC),
            done_back: empty(device, "tpm relief profiles done, read back", blocks, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
            redone: AtomicUsize::new(0),
            pipelines: ["keep", "emit", "bounce", "radiance"].map(pipeline),
            radiances: Mutex::new(None),
            columns,
            latitudes,
            steps,
            hour0,
            dhour,
            emissivity,
            rounds_seen,
            ctx,
        })
    }

    pub fn context(&self) -> &Arc<Context> {
        &self.ctx
    }

    pub fn latitudes(&self) -> &[f64] {
        &self.latitudes
    }

    pub fn steps(&self) -> usize {
        self.steps
    }

    pub fn elements(&self) -> usize {
        self.columns.elements()
    }

    /// Passes run again because the GPU had not finished them: 0 as a rule (the module's text).
    pub fn redone(&self) -> usize {
        self.redone.load(Ordering::Relaxed)
    }

    fn kept_len(&self) -> usize {
        self.latitudes.len() * self.steps * self.elements()
    }

    /// The triangles' surfaces through the last turn (K), `latitude, step, triangle` as
    /// `ReliefProfiles::temperatures`. Blocks on a readback.
    pub fn temperatures(&self) -> Result<Vec<Float>> {
        let len = self.kept_len() as u64;
        let readback = empty(&self.ctx.device, "tpm relief profiles readback", len, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        Ok(self.ctx.read_f32(&self.kept, &readback, len)?.into_iter().map(|v| v as Float).collect())
    }

    /// The surfaces the images read, `latitude, step, triangle`, in place of the ones stepped: profiles kept from
    /// before, or the CPU's (`ReliefProfiles::temperatures`) for its images on the GPU.
    pub fn set_temperatures(&mut self, t: &[Float]) -> Result<()> {
        let len = self.kept_len();
        if t.len() != len {
            bail!("{} temperatures for {} latitudes of {} steps of {} triangles", t.len(), self.latitudes.len(), self.steps, self.elements());
        }
        if let Some(v) = t.iter().find(|v| !v.is_finite()) {
            bail!("a temperature of {v} K: it must be finite");
        }
        let flat: Vec<f32> = t.iter().map(|&v| v as f32).collect();
        self.ctx.queue.write_buffer(&self.kept, 0, bytemuck::cast_slice(&flat));
        if let Some(r) = self.radiances.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
            r.key = None;
        }
        Ok(())
    }

    /// The parameters every pass shares.
    fn base(&self) -> Params {
        let relief = self.columns.relief();
        Params {
            n_elements: self.elements() as u32,
            samples: relief.samples() as u32,
            azimuths: relief.azimuths() as u32,
            steps: self.steps as u32,
            emissivity: self.emissivity as f32,
            sigma: crate::util::STEFAN_BOLTZMANN as f32,
            ..Default::default()
        }
    }

    fn bind(&self, pipeline: usize, entries: &[wgpu::BindGroupEntry<'_>]) -> wgpu::BindGroup {
        self.ctx.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("tpm relief profiles"), layout: &self.pipelines[pipeline].get_bind_group_layout(0), entries })
    }

    fn dispatch_one(&self, encoder: &mut wgpu::CommandEncoder, pipeline: usize, bind: &wgpu::BindGroup, dispatch: (u32, u32, u32)) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tpm relief profiles"), timestamp_writes: None });
        pass.set_pipeline(&self.pipelines[pipeline]);
        pass.set_bind_group(0, Some(bind), &[]);
        pass.dispatch_workgroups(dispatch.0, dispatch.1, 1);
    }

    /// `p` written and the passes `encode` adds submitted: the write reaches the GPU before them, and after the
    /// ones submitted before.
    fn submit(&self, p: &Params, encode: impl FnOnce(&mut wgpu::CommandEncoder)) {
        self.ctx.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(p));
        let mut encoder = self.ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tpm relief profiles") });
        encode(&mut encoder);
        self.ctx.queue.submit([encoder.finish()]);
    }

    /// The counts of `threads` threads set to 0, with the next submission.
    fn clear_done(&self, threads: usize) {
        self.ctx.queue.write_buffer(&self.done, 0, &vec![0u8; 4 * threads.div_ceil(BLOCK)]);
    }

    /// Whether each of `threads` threads ran to its end in each of the `passes` passes given since the counts were
    /// cleared. Blocks on a readback, so that what was given is done when this returns.
    fn finished(&self, threads: usize, passes: usize) -> Result<bool> {
        let blocks = threads.div_ceil(BLOCK);
        let counts = self.ctx.read_f32(&self.done, &self.done_back, blocks as u64)?;
        Ok(counts.iter().enumerate().all(|(b, c)| c.to_bits() as usize == passes * BLOCK.min(threads - b * BLOCK)))
    }

    /// A pass that the GPU did not finish, counted, and a pause before it is given again; an error at the last try.
    fn again(&self, tries: &mut usize, what: &str) -> Result<()> {
        *tries += 1;
        self.redone.fetch_add(1, Ordering::Relaxed);
        if *tries >= TRIES {
            bail!("the GPU did not finish {what} in {TRIES} tries: something stops its passes before their end (on macOS, a process that keeps the GPU from the screen)");
        }
        std::thread::sleep(std::time::Duration::from_millis(PAUSE_MS * 3u64.pow(*tries as u32 - 1)));
        Ok(())
    }

    fn wait(&self) -> Result<()> {
        if let Err(e) = self.ctx.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }) {
            bail!("waiting for the GPU failed ({e})");
        }
        self.ctx.check()
    }

    /// The radiance each triangle sends at each latitude and kept step for `emission` (`ReliefColumns::radiances`),
    /// made where `radiances` holds another emission's, or none.
    fn radiances_of<'a>(&self, radiances: &'a mut Option<Radiances>, emission: &Emission<'_>) -> Result<&'a Radiances> {
        let key = emission.key();
        let chunk = (self.steps * self.elements()) as u64;
        let device = &self.ctx.device;
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST;
        let r = radiances.get_or_insert_with(|| Radiances {
            key: None,
            all: empty(device, "tpm relief profiles radiances", self.kept_len() as u64, storage),
            sources: empty(device, "tpm relief profiles sources", chunk, storage),
            ping: empty(device, "tpm relief profiles ping", chunk, storage),
            pong: empty(device, "tpm relief profiles pong", chunk, storage),
        });
        if r.key == Some(key) {
            return Ok(r);
        }
        r.key = None;
        let mut p = Params { count: chunk as u32, stride: Context::dispatch_2d(chunk).2, reflect: (1.0 - self.emissivity) as f32, ..self.base() };
        let table: Vec<f32> = match emission {
            Emission::Total => vec![0.0; 2],
            Emission::Wavelength(w) => {
                (p.mode, p.planck_a, p.planck_b) = (1, (C1 * w.powi(-5)) as f32, (C2 / w) as f32);
                vec![0.0; 2]
            }
            Emission::Band(b) => {
                let (lo, hi) = b.range();
                let t = b.table();
                (p.mode, p.n_table, p.t_min, p.t_scale) = (2, t.len() as u32, lo as f32, ((t.len() - 1) as f64 / (hi - lo)) as f32);
                t.iter().map(|&v| v as f32).collect()
            }
        };
        let table = stored(device, "tpm relief profiles band", bytemuck::cast_slice(&table), wgpu::BufferUsages::empty());
        let dispatch = Context::dispatch_2d(chunk);
        let emit = self.bind(EMIT, &[whole(0, &self.params), whole(4, &self.kept), whole(5, &table), whole(10, &r.ping), whole(11, &r.sources), whole(16, &self.done)]);
        let bounce = |x: &wgpu::Buffer, y: &wgpu::Buffer| {
            self.bind(BOUNCE, &[whole(0, &self.params), whole(6, &self.start), whole(7, &self.index), whole(8, &self.factor), whole(9, x), whole(10, y), whole(11, &r.sources), whole(16, &self.done)])
        };
        let bounces = [bounce(&r.ping, &r.pong), bounce(&r.pong, &r.ping)];
        let last = if self.rounds_seen % 2 == 0 { &r.ping } else { &r.pong };
        for l in 0..self.latitudes.len() {
            // A latitude a submission, and a bounce one: none long, whatever the relief. Kept only once every
            // thread of every pass is counted: a latitude at a time, so that no pass waits behind another's.
            p.base = (l as u64 * chunk) as u32;
            let mut tries = 0;
            loop {
                self.clear_done(chunk as usize);
                self.submit(&p, |encoder| self.dispatch_one(encoder, EMIT, &emit, dispatch));
                for round in 0..self.rounds_seen {
                    self.submit(&p, |encoder| self.dispatch_one(encoder, BOUNCE, &bounces[round % 2], dispatch));
                }
                if self.finished(chunk as usize, 1 + self.rounds_seen)? {
                    break;
                }
                self.again(&mut tries, "the radiances of a latitude")?;
            }
            self.submit(&p, |encoder| encoder.copy_buffer_to_buffer(last, 0, &r.all, 4 * l as u64 * chunk, 4 * chunk));
        }
        r.key = Some(key);
        Ok(r)
    }

    /// Where each facet's normal falls among the latitudes and the steps, and the observer in the frames of its two
    /// latitudes' references: `ReliefProfiles::radiance`'s arithmetic, and `Relief::lit_into`'s for the direction's
    /// azimuth among the horizons' table. A facet without a normal looks at nothing, and shows nothing.
    fn looks(&self, normals: &[[f64; 3]], sun: [f64; 3], observers: &[[f64; 3]]) -> Vec<Look> {
        let (steps, hour0, dhour) = (self.steps, self.hour0, self.dhour);
        let lats = &self.latitudes[..];
        let frames = self.columns.frames();
        let a = self.columns.relief().azimuths();
        let mut out = vec![Look::default(); normals.len()];
        for_each_facet(&mut out, 1, |f, one| {
            let Some(nrm) = unit(normals[f]) else { return };
            let beta = nrm[2].clamp(-1.0, 1.0).asin();
            let lambda = nrm[1].atan2(nrm[0]);
            // The Sun's hour angle from the facet's meridian, found among the kept steps of the reference's.
            let h = sun[1].atan2(sun[0]) - lambda;
            let x = ((h - hour0) / dhour).rem_euclid(steps as f64);
            let m0 = (x.floor() as usize).min(steps - 1);
            let (m1, tm) = ((m0 + 1) % steps, x - m0 as f64);
            // The observer turned with the facet back to the reference's meridian.
            let observer = if observers.len() == 1 { observers[0] } else { observers[f] };
            let (c, s) = (lambda.cos(), lambda.sin());
            let o = [c * observer[0] + s * observer[1], -s * observer[0] + c * observer[1], observer[2]];
            let (l0, l1, tl) = match lats.iter().position(|&b| b >= beta) {
                Some(0) => (0, 0, 0.0),
                None => (lats.len() - 1, lats.len() - 1, 0.0),
                Some(i) => (i - 1, i, (beta - lats[i - 1]) / (lats[i] - lats[i - 1])),
            };
            let look = &mut one[0];
            for (j, l) in [l0, l1].into_iter().enumerate() {
                let fr = &frames[l];
                let d = [dot(fr[0], o), dot(fr[1], o), dot(fr[2], o)];
                let flat = (d[0] * d[0] + d[1] * d[1]).sqrt();
                let x = d[1].atan2(d[0]).rem_euclid(2.0 * PI) / (2.0 * PI) * a as f64;
                let m = (x.floor() as usize).min(a - 1);
                // Straight up (`Relief::above`'s 1e-12) every point sees the observer: a length of 0 says so.
                let flat = if flat < 1e-12 { 0.0 } else { flat };
                look.f[5 * j..5 * j + 5].copy_from_slice(&[d[0] as f32, d[1] as f32, d[2] as f32, flat as f32, (x - m as f64) as f32]);
                look.u[4 + j] = m as u32;
            }
            look.f[10] = tm as f32;
            look.f[11] = tl as f32;
            look.u[..4].copy_from_slice(&[l0 as u32, l1 as u32, m0 as u32, m1 as u32]);
        });
        out
    }

    /// What each facet of normal `normals` (the body's frame, spin about `z`) sends toward `observers` per unit of
    /// its area when the Sun is in the direction `sun` (the body's frame): `ReliefProfiles::radiance`, the relief of
    /// its normal's latitude at its normal's local time, read between the two nearest latitudes and the two nearest
    /// steps. `observers` one direction for all, or one a facet. The radiances of `emission` are made on its first
    /// call and kept for the next with the same. Blocks on a readback.
    pub fn radiance(&self, normals: &[[f64; 3]], sun: [f64; 3], observers: &[[f64; 3]], emission: Emission<'_>) -> Result<Vec<Float>> {
        if let Emission::Wavelength(w) = emission
            && !(w > 0.0 && w.is_finite())
        {
            bail!("a wavelength of {w} m: it must be positive");
        }
        if observers.len() != 1 && observers.len() != normals.len() {
            bail!("{} observers' directions for {} facets: one, or one a facet", observers.len(), normals.len());
        }
        let observers: Vec<[f64; 3]> = observers
            .iter()
            .map(|o| unit(*o).ok_or_else(|| anyhow::anyhow!("the observer's direction {o:?} must be finite and not zero")))
            .collect::<Result<_>>()?;
        let sun = unit(sun).ok_or_else(|| anyhow::anyhow!("the Sun's direction {sun:?} must be finite and not zero"))?;
        let facets = normals.len();
        if facets == 0 {
            return Ok(Vec::new());
        }
        let looks = self.looks(normals, sun, &observers);
        let mut radiances = self.radiances.lock().unwrap_or_else(|p| p.into_inner());
        let r = self.radiances_of(&mut radiances, &emission)?;
        let device = &self.ctx.device;
        let none = wgpu::BufferUsages::empty();
        let lf: Vec<f32> = looks.iter().flat_map(|l| l.f).collect();
        let lu: Vec<u32> = looks.iter().flat_map(|l| l.u).collect();
        let looks = stored(device, "tpm relief profiles looks", bytemuck::cast_slice(&lf), none);
        let which = stored(device, "tpm relief profiles which", bytemuck::cast_slice(&lu), none);
        let seen = empty(device, "tpm relief profiles seen", facets as u64, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let readback = empty(device, "tpm relief profiles seen, read back", facets as u64, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        let b = self.bind(
            RADIANCE,
            &[whole(0, &self.params), whole(1, &self.geom), whole(2, &self.horizon), whole(12, &r.all), whole(13, &looks), whole(14, &which), whole(15, &seen), whole(16, &self.done)],
        );
        for first in (0..facets).step_by(FACETS_A_PASS) {
            let end = (first + FACETS_A_PASS).min(facets);
            let dispatch = Context::dispatch_2d((end - first) as u64);
            let p = Params { base: first as u32, count: end as u32, stride: dispatch.2, ..self.base() };
            let mut tries = 0;
            loop {
                self.clear_done(end - first);
                self.submit(&p, |encoder| self.dispatch_one(encoder, RADIANCE, &b, dispatch));
                if self.finished(end - first, 1)? {
                    break;
                }
                self.again(&mut tries, "a pass of facets")?;
            }
        }
        Ok(self.ctx.read_f32(&seen, &readback, facets as u64)?.into_iter().map(|v| v as Float).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::super::radiance::Band;
    use super::super::relief::{ReliefProfiles, Senshu, ViewMethod};
    use super::super::stepper::Stepper;
    use super::*;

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

    /// Directions spread over the sphere by the golden angle.
    fn sphere(n: usize) -> Vec<[f64; 3]> {
        (0..n)
            .map(|i| {
                let z = 1.0 - 2.0 * (i as f64 + 0.5) / n as f64;
                let r = (1.0 - z * z).sqrt();
                let phi = i as f64 * PI * (3.0 - 5f64.sqrt());
                [r * phi.cos(), r * phi.sin(), z]
            })
            .collect()
    }

    /// The Sun over a turn, the body spinning one way or the other, 20 degrees north.
    fn suns(steps: usize, sign: f64) -> Vec<[f64; 3]> {
        suns_from(steps, sign, 0.0)
    }

    /// The same, the first step `first` of a step past the reference's noon.
    fn suns_from(steps: usize, sign: f64, first: f64) -> Vec<[f64; 3]> {
        let dec = 20f64.to_radians();
        (0..steps)
            .map(|m| {
                let w = sign * 2.0 * PI * (m as f64 + first) / steps as f64;
                [dec.cos() * w.cos(), dec.cos() * w.sin(), dec.sin()]
            })
            .collect()
    }

    /// `(median, worst)` of how far `got` is from `want`, of the largest of `want`.
    fn apart(got: &[Float], want: &[Float]) -> (f64, f64) {
        let most = want.iter().fold(0.0f64, |m, v| m.max((*v as f64).abs()));
        let mut d: Vec<f64> = got.iter().zip(want).map(|(g, w)| (*g as f64 - *w as f64).abs() / most).collect();
        d.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (d[d.len() / 2], d[d.len() - 1])
    }

    /// Each physics: the profiles stepped on the GPU against the CPU's, then what facets of any normal show, the
    /// GPU reading the CPU's profiles so that only the images differ: over all wavelengths, at one, in a band; one
    /// observer for all and one a facet. A point whose horizon the Sun crosses within a float's rounding in a step
    /// is lit on one side and not the other, a quarter of its triangle's sunlight for that step: hence the worst of
    /// the profiles, the bound `a_day_on_the_gpu_is_the_cpus` holds the columns to.
    #[test]
    fn the_profiles_on_the_gpu_are_the_cpus() {
        let Some(ctx) = device() else { return };
        let lats: Vec<f64> = [-75.0, -40.0, -10.0, 0.0, 25.0, 60.0, 85.0].iter().map(|d: &f64| d.to_radians()).collect();
        let wavelength: Vec<f64> = (0..801).map(|i| 6e-6 + 8e-6 * i as f64 / 800.0).collect();
        let response: Vec<f64> = wavelength.iter().map(|&w| if (8e-6..=12e-6).contains(&w) { 1.0 } else { 0.0 }).collect();
        let band = Band::new(&wavelength, &response, 0.95, 30.0, 520.0, 20000).unwrap();
        let normals = sphere(400);
        let near: Vec<[f64; 3]> = normals.iter().enumerate().map(|(f, n)| [n[0] + 0.3 * (f % 5) as f64, n[1] - 0.2, n[2] + 0.9]).collect();
        for (physics, method, sign) in [(Physics::KALAST, ViewMethod::Rays { rays: 256 }, 1.0), (Physics::SENSHU, ViewMethod::Disc, -1.0)] {
            let mut r = Relief::senshu(Senshu { divisions: 1, ..Default::default() }, true, 4, 360).unwrap();
            r.compute_views(method).unwrap();
            let relief = Arc::new(r);
            let prop = material(0.1, 0.9);
            // Steps that do not fall on the quarter turn. There the Sun is in the plane of the equator's reference,
            // above it by the rounding of a cosine (6e-17), at an azimuth that is an entry of the horizons' table
            // (20 degrees, the Sun's declination): a point whose horizon is level from that entry on is lit or not
            // by the rounding of the azimuth alone. The CPU lights it, in double; so does an RTX 5080; Metal does
            // not (the profiles then 18 K apart at one triangle for that step, the rest as here).
            let suns = suns_from(48, sign, 0.3);
            let (layers, dz, period, rotations) = (24, 0.004, 6.0 * 3600.0, 2);
            let mut stepper = Stepper::new(Scheme::CrankNicolson);
            let cpu = ReliefProfiles::run(relief.clone(), physics, &lats, &prop, &suns, 1000.0, period, rotations, layers, dz, &mut stepper, 220.0).unwrap();
            let started = std::time::Instant::now();
            let mut gpu = GpuReliefProfiles::run(ctx.clone(), relief, physics, &lats, &prop, &suns, 1000.0, period, rotations, layers, dz, Scheme::CrankNicolson, Newton::default(), 220.0).unwrap();
            let g = gpu.temperatures().unwrap();
            let took = started.elapsed().as_secs_f64();
            let w = cpu.temperatures();
            let d: Vec<f64> = g.iter().zip(w).map(|(a, b)| *a as f64 - *b as f64).collect();
            let mean = d.iter().map(|v| v.abs()).sum::<f64>() / d.len() as f64;
            let worst = d.iter().fold(0.0f64, |m, v| m.max(v.abs()));
            let per = d.len() / lats.len();
            let bias = d.chunks(per).map(|c| (c.iter().sum::<f64>() / per as f64).abs()).fold(0.0, f64::max);
            if measured() {
                let same = d.iter().filter(|v| **v == 0.0).count();
                println!(
                    "{physics:?}: profiles, the GPU's {mean:.1e} K from the CPU's on the mean, {worst:.1e} K at worst, {bias:.1e} K at most on a latitude's mean, {same} of {} the same to the bit ({took:.2} s)",
                    d.len()
                );
            }
            assert!(mean < 0.05 && worst < 3.0 && bias < 0.01, "{physics:?}: mean {mean} K, worst {worst} K, a latitude's mean {bias} K");

            gpu.set_temperatures(w).unwrap();
            let sun = [0.6, -0.7, 0.35];
            for (name, emission) in [("all wavelengths", Emission::Total), ("10 um", Emission::Wavelength(10e-6)), ("the band", Emission::Band(&band))] {
                for observers in [vec![[-0.2, 0.5, 0.84]], near.clone()] {
                    let want = cpu.radiance(&normals, sun, &observers, emission).unwrap();
                    let got = gpu.radiance(&normals, sun, &observers, emission).unwrap();
                    let (median, worst) = apart(&got, &want);
                    if measured() {
                        println!("{physics:?}, {name}, {} observers: radiance, of the largest: median {median:.1e}, worst {worst:.1e}", observers.len());
                    }
                    assert!(median < 1e-5 && worst < 2e-3, "{physics:?}, {name}: median {median}, worst {worst}");
                }
            }
        }
    }

    /// A latitude's profile is the same whatever other latitudes are stepped beside it, to the bit: each column is
    /// a thread of its own, and a job checks a few latitudes run apart against the same in the whole run.
    #[test]
    fn a_latitude_is_the_same_among_others() {
        let Some(ctx) = device() else { return };
        let mut r = Relief::senshu(Senshu { divisions: 1, ..Default::default() }, true, 4, 360).unwrap();
        r.compute_views(ViewMethod::Rays { rays: 256 }).unwrap();
        let relief = Arc::new(r);
        let prop = material(0.1, 0.9);
        let suns = suns(32, 1.0);
        let all: Vec<f64> = [-50.0, -20.0, 0.0, 30.0, 70.0].iter().map(|d: &f64| d.to_radians()).collect();
        let some = vec![all[1], all[3]];
        let run = |lats: &[f64]| {
            GpuReliefProfiles::run(ctx.clone(), relief.clone(), Physics::KALAST, lats, &prop, &suns, 1000.0, 6.0 * 3600.0, 2, 16, 0.004, Scheme::CrankNicolson, Newton::default(), 220.0)
                .unwrap()
                .temperatures()
                .unwrap()
        };
        let (whole, part) = (run(&all), run(&some));
        let per = whole.len() / all.len();
        assert_eq!(&part[..per], &whole[per..2 * per]);
        assert_eq!(&part[per..], &whole[3 * per..4 * per]);
    }

    /// A facet without a normal shows nothing, a facet beyond the latitudes takes the nearest, the same emission
    /// asked again reads the radiances kept, and the threads' counts tell a pass that finished.
    #[test]
    fn the_edges_are_the_cpus() {
        let Some(ctx) = device() else { return };
        let mut r = Relief::senshu(Senshu { divisions: 1, ..Default::default() }, true, 4, 360).unwrap();
        r.compute_views(ViewMethod::Disc).unwrap();
        let relief = Arc::new(r);
        let prop = material(0.1, 0.9);
        // 25 steps of 512 triangles: 12,800 threads a latitude, whose last block of counts is half full.
        let suns = suns(25, 1.0);
        let lats: Vec<f64> = [-30.0, 10.0, 40.0].iter().map(|d: &f64| d.to_radians()).collect();
        let mut stepper = Stepper::new(Scheme::CrankNicolson);
        let cpu = ReliefProfiles::run(relief.clone(), Physics::SENSHU, &lats, &prop, &suns, 1000.0, 3600.0, 1, 12, 0.004, &mut stepper, 250.0).unwrap();
        let mut gpu = GpuReliefProfiles::run(ctx, relief, Physics::SENSHU, &lats, &prop, &suns, 1000.0, 3600.0, 1, 12, 0.004, Scheme::CrankNicolson, Newton::default(), 250.0).unwrap();
        gpu.set_temperatures(cpu.temperatures()).unwrap();
        let normals = [[0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.1], [0.3, 0.9, -0.2], [f64::NAN, 0.0, 1.0]];
        let observer = [[0.1, 0.2, 0.97]];
        let want = cpu.radiance(&normals, [1.0, 0.3, 0.2], &observer, Emission::Wavelength(9e-6)).unwrap();
        let once = gpu.radiance(&normals, [1.0, 0.3, 0.2], &observer, Emission::Wavelength(9e-6)).unwrap();
        let again = gpu.radiance(&normals, [1.0, 0.3, 0.2], &observer, Emission::Wavelength(9e-6)).unwrap();
        assert_eq!(once, again);
        assert_eq!((once[0], once[5]), (0.0, 0.0));
        // The counts of the last pass, six facets: finished as it ran, and not had a thread more or a pass more been
        // asked of it, which is how a pass cut short is told.
        assert!(gpu.finished(normals.len(), 1).unwrap());
        assert!(!gpu.finished(normals.len() + 1, 1).unwrap());
        assert!(!gpu.finished(normals.len(), 2).unwrap());
        assert_eq!(gpu.redone(), 0);
        let most = want.iter().fold(0.0f64, |m, v| m.max((*v as f64).abs()));
        for (g, w) in once.iter().zip(&want) {
            assert!((*g as f64 - *w as f64).abs() <= 2e-3 * most, "{g} against {w}");
        }
        assert!(gpu.radiance(&normals, [1.0, 0.3, 0.2], &[[0.0, 0.0, 1.0], [0.0, 0.0, 1.0]], Emission::Total).is_err());
        assert!(gpu.radiance(&normals, [1.0, 0.3, 0.2], &observer, Emission::Wavelength(-1.0)).is_err());
        assert!(gpu.set_temperatures(&[200.0; 3]).is_err());
    }
}
