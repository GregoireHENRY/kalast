//! The force and the torque of what the facets send out, on the GPU: the twin of `forces::Recoil::apply`.
//!
//! `Recoil`'s pushes, worked out once on the CPU (each facet's escape from its own body by rays, and what it sends
//! another body), are uploaded once. Each step's force and torque on every body are then added up on the GPU into
//! a slot, from what each facet sends out:
//! - given from the host (`push`);
//! - made from the bodies' steppers (`push_steppers`): `e sigma T^4` of each surface, and the direct sunlight
//!   it scatters, as the exchange's `gather` takes it from the stepper's sunlight pass;
//! - read from an exchange's radiosities (`push_exchange`), the visible and the thermal infrared, which hold
//!   the reflections too.
//!
//! `read` brings back the slots used, all at once: a rotation's steps cost one readback. The sums are in
//! single precision, pairwise: 64 facets a workgroup, then the workgroups (`shaders/tpm_forces.wgsl`).

use std::sync::Arc;

use anyhow::{Result, bail};
use glam::DVec3;
use wgpu::util::DeviceExt;

use super::forces::{Push, Recoil};
use super::gpu_exchange::GpuExchange;
use super::gpu_stepper::GpuStepper;
use crate::gpu::{Context, Tally};
use crate::util::STEFAN_BOLTZMANN;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    n_facets: u32,
    bodies: u32,
    stride: u32,
    groups: u32,
    slot: u32,
    pairs: u32,
    pad0: u32,
    pad1: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Io {
    offset: u32,
    n: u32,
    layers: u32,
    stride: u32,
    from_incident: u32,
    per_facet: u32,
    sigma: f32,
    pad: u32,
}

fn whole(binding: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() }
}

/// A body's stepper for `GpuRecoil::push_steppers`, its facets the next ones of the forces', with its surfaces'
/// albedo and emissivity: one for all, or one a facet.
pub struct StepperBody<'a> {
    pub stepper: &'a GpuStepper,
    pub albedo: &'a [f32],
    pub emissivity: &'a [f32],
}

/// `Recoil` on the GPU: each step's force and torque on every body into a slot, the slots read back together.
pub struct GpuRecoil {
    ctx: Arc<Context>,
    facets: usize,
    bodies: usize,
    slots: usize,
    used: usize,
    dispatch: (u32, u32, u32),
    groups: u32,
    params: wgpu::Buffer,
    push: wgpu::Buffer,
    sent: wgpu::Buffer,
    partials: wgpu::Buffer,
    slot_buf: wgpu::Buffer,
    readback: wgpu::Buffer,
    sum_facets: wgpu::ComputePipeline,
    sum_groups: wgpu::ComputePipeline,
    gather: wgpu::ComputePipeline,
    groups_bind: wgpu::BindGroup,
    /// The threads that ran to their end (`gpu::Tally`), checked at every readback on the context.
    facets_tally: Tally,
    groups_tally: Tally,
}

impl GpuRecoil {
    /// `recoil`'s pushes on the GPU of `ctx`, with room for `slots` steps between two readbacks.
    pub fn new(ctx: Arc<Context>, recoil: &Recoil, slots: usize) -> Result<Self> {
        let facets = recoil.facets();
        let bodies = recoil.bodies().len();
        if facets == 0 {
            bail!("no facets");
        }
        if slots == 0 {
            bail!("no slots: one a step kept between two readbacks, 1 or more");
        }
        let device = &ctx.device;
        let mut data: Vec<f32> = Vec::with_capacity(recoil.per_facet().len() * 8);
        for p in recoil.per_facet() {
            data.extend([p.force.x as f32, p.force.y as f32, p.force.z as f32, 0.0, p.torque.x as f32, p.torque.y as f32, p.torque.z as f32, 0.0]);
        }
        let push = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tpm forces push"),
            contents: bytemuck::cast_slice(&data),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let dispatch = Context::dispatch_2d(facets as u64);
        let groups = dispatch.0 * dispatch.1;
        let storage = |label: &str, size: u64, extra: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size.max(16),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | extra,
                mapped_at_creation: false,
            })
        };
        let sent = storage("tpm forces sent", 4 * facets as u64, wgpu::BufferUsages::empty());
        let partials = storage("tpm forces partials", 32 * groups as u64 * bodies as u64, wgpu::BufferUsages::empty());
        let slot_buf = storage("tpm forces slots", 32 * (slots * bodies) as u64, wgpu::BufferUsages::COPY_SRC);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tpm forces readback"),
            size: 32 * (slots * bodies) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tpm forces params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tpm forces"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/tpm_forces.wgsl").into()),
        });
        let io_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tpm forces io"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/tpm_forces_io.wgsl").into()),
        });
        let pipeline = |module: &wgpu::ShaderModule, entry_point: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry_point),
                layout: None,
                module,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let (sum_facets, sum_groups, gather) = (pipeline(&module, "sum_facets"), pipeline(&module, "sum_groups"), pipeline(&io_module, "gather"));
        // The threads that ran to their end: the gathers' and the facets' sums, a facet each; the sums over the
        // workgroups, all of theirs.
        let facets_tally = Tally::new(&ctx, format!("the recoil's sums over {facets} facets"), facets as u64);
        let groups_tally = Tally::new(&ctx, "the recoil's sums over the workgroups", 2 * bodies as u64 * 64);
        let groups_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tpm forces groups"),
            layout: &sum_groups.get_bind_group_layout(0),
            entries: &[whole(0, &params), whole(3, &partials), whole(4, &slot_buf), whole(5, groups_tally.buffer())],
        });
        Ok(Self {
            ctx,
            facets,
            bodies,
            slots,
            used: 0,
            dispatch,
            groups,
            params,
            push,
            sent,
            partials,
            slot_buf,
            readback,
            sum_facets,
            sum_groups,
            gather,
            groups_bind,
            facets_tally,
            groups_tally,
        })
    }

    pub fn facets(&self) -> usize {
        self.facets
    }

    pub fn bodies(&self) -> usize {
        self.bodies
    }

    pub fn slots(&self) -> usize {
        self.slots
    }

    /// The slots holding a step not read back yet.
    pub fn used(&self) -> usize {
        self.used
    }

    pub fn context(&self) -> &Arc<Context> {
        &self.ctx
    }

    /// What each facet sends out (W/m2), from the host, added up into the next slot.
    pub fn push(&mut self, sent: &[f32]) -> Result<()> {
        if sent.len() != self.facets {
            bail!("{} values sent out for {} facets", sent.len(), self.facets);
        }
        if let Some(i) = sent.iter().position(|w| !w.is_finite()) {
            bail!("facet {i}: {} W/m2 sent out", sent[i]);
        }
        self.ctx.queue.write_buffer(&self.sent, 0, bytemuck::cast_slice(sent));
        let sent = self.sent.clone();
        self.sum(&sent, false)
    }

    /// What each facet sends out made from the bodies' steppers, in the order of the forces' facets, added up
    /// into the next slot: `e sigma T^4` of its surface, and the direct sunlight it scatters, from what the
    /// stepper's sunlight pass wrote (`step_sun` or `insolate`; the flux given to `step`, where the albedo does
    /// not change with the angle of incidence). The stepper's flux has to be the direct sunlight alone: with an
    /// exchange, `push_exchange`.
    pub fn push_steppers(&mut self, bodies: &[StepperBody<'_>]) -> Result<()> {
        let total: usize = bodies.iter().map(|b| b.stepper.dim().1).sum();
        if total != self.facets {
            bail!("{total} facets in the steppers for forces on {}", self.facets);
        }
        let device = &self.ctx.device;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tpm forces gather") });
        let mut offset = 0u32;
        let mut gathered = Vec::with_capacity(bodies.len());
        for (k, b) in bodies.iter().enumerate() {
            let (layers, n) = b.stepper.dim();
            if !Arc::ptr_eq(b.stepper.context(), &self.ctx) {
                bail!("body {k}'s stepper is on another GPU context: build them all on one");
            }
            let pairs = match (b.albedo.len(), b.emissivity.len()) {
                (1, 1) => 1,
                (a, e) if a == n && e == n => n,
                (a, e) => bail!("body {k}: {a} albedos and {e} emissivities for {n} facets: one for all, or one a facet"),
            };
            if let Some(v) = b.albedo.iter().chain(b.emissivity).find(|v| !(**v >= 0.0 && **v <= 1.0)) {
                bail!("body {k}: an albedo or an emissivity of {v}: from 0 to 1");
            }
            let changes = b.stepper.albedo_law() != [0.0, 0.0] || b.stepper.albedo_lommel_seeliger() || b.stepper.albedo_hapke();
            let (incident, current) = b.stepper.incident_buffer();
            if changes && !current {
                bail!(
                    "body {k}'s albedo changes with the angle of incidence and its flux did not come from its sunlight pass \
                     (step_sun or insolate): what a facet scatters is then the sunlight less the flux, which that pass writes"
                );
            }
            let surfaces: Vec<f32> = (0..pairs).flat_map(|i| [b.albedo[i], b.emissivity[i]]).collect();
            let surfaces = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("tpm forces surfaces"),
                contents: bytemuck::cast_slice(&surfaces),
                usage: wgpu::BufferUsages::STORAGE,
            });
            let (gx, gy, stride) = Context::dispatch_2d(n as u64);
            let io = Io {
                offset,
                n: n as u32,
                layers: layers as u32,
                stride,
                from_incident: changes as u32,
                per_facet: (pairs != 1) as u32,
                sigma: STEFAN_BOLTZMANN as f32,
                pad: 0,
            };
            let io = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("tpm forces io"),
                contents: bytemuck::bytes_of(&io),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("tpm forces gather"),
                layout: &self.gather.get_bind_group_layout(0),
                entries: &[
                    whole(0, &io),
                    whole(1, b.stepper.flux_buffer()),
                    whole(2, b.stepper.temperatures_buffer()),
                    whole(3, incident),
                    whole(4, &surfaces),
                    whole(5, &self.sent),
                    whole(6, self.facets_tally.buffer()),
                ],
            });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tpm forces gather"), timestamp_writes: None });
                pass.set_pipeline(&self.gather);
                pass.set_bind_group(0, Some(&bind), &[]);
                pass.dispatch_workgroups(gx, gy, 1);
            }
            offset += n as u32;
            gathered.push(n as u64);
        }
        self.ctx.submit(encoder.finish());
        // Each body's gather, a dispatch of its facets (counted from 0).
        for n in gathered {
            self.facets_tally.given_range(0, n);
        }
        let sent = self.sent.clone();
        self.sum(&sent, false)
    }

    /// What each facet sends out read where `exchange`'s last pass (`exchange` or `absorbed`) left it, its two
    /// radiosities, added up into the next slot. The exchange's facets are the forces', in the same order.
    pub fn push_exchange(&mut self, exchange: &GpuExchange) -> Result<()> {
        if !Arc::ptr_eq(exchange.context(), &self.ctx) {
            bail!("the exchange is on another GPU context: build both on one");
        }
        if exchange.facets() != self.facets {
            bail!("an exchange between {} facets for forces on {}", exchange.facets(), self.facets);
        }
        let Some(radiosity) = exchange.last_radiosity() else { bail!("the exchange has not been run yet") };
        let radiosity = radiosity.clone();
        self.sum(&radiosity, true)
    }

    /// The slots used, read back: each step's push on every body, in the order they were added. The slots are
    /// then free.
    pub fn read(&mut self) -> Result<Vec<Vec<Push>>> {
        let used = self.used;
        if used == 0 {
            return Ok(Vec::new());
        }
        let flat = self.ctx.read_f32(&self.slot_buf, &self.readback, (8 * used * self.bodies) as u64)?;
        self.used = 0;
        let v = |k: usize| DVec3::new(flat[k] as f64, flat[k + 1] as f64, flat[k + 2] as f64);
        Ok((0..used).map(|s| (0..self.bodies).map(|b| Push { force: v(8 * (s * self.bodies + b)), torque: v(8 * (s * self.bodies + b) + 4) }).collect()).collect())
    }

    /// The pushes of what `sent` holds (one value a facet, or two with `pairs`), added up into the next slot.
    fn sum(&mut self, sent: &wgpu::Buffer, pairs: bool) -> Result<()> {
        if self.used >= self.slots {
            bail!("the {} slots are full: read them first", self.slots);
        }
        let p = Params {
            n_facets: self.facets as u32,
            bodies: self.bodies as u32,
            stride: self.dispatch.2,
            groups: self.groups,
            slot: self.used as u32,
            pairs: pairs as u32,
            pad0: 0,
            pad1: 0,
        };
        self.ctx.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
        let device = &self.ctx.device;
        let facets_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tpm forces facets"),
            layout: &self.sum_facets.get_bind_group_layout(0),
            entries: &[whole(0, &self.params), whole(1, &self.push), whole(2, sent), whole(3, &self.partials), whole(5, self.facets_tally.buffer())],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tpm forces") });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tpm forces"), timestamp_writes: None });
            pass.set_pipeline(&self.sum_facets);
            pass.set_bind_group(0, Some(&facets_bind), &[]);
            pass.dispatch_workgroups(self.dispatch.0, self.dispatch.1, 1);
            pass.set_pipeline(&self.sum_groups);
            pass.set_bind_group(0, Some(&self.groups_bind), &[]);
            pass.dispatch_workgroups(2 * self.bodies as u32, 1, 1);
        }
        self.ctx.submit(encoder.finish());
        self.facets_tally.given();
        self.groups_tally.given();
        self.used += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::core::Newton;
    use super::super::exchange::{Bounces, ViewFactors, leaving_with};
    use super::super::forces::{Body, Facet};
    use super::super::properties::Properties;
    use super::super::stepper::Scheme;
    use super::*;
    use crate::{Float, Vec3};

    fn device() -> Option<Arc<Context>> {
        match Context::for_tests() {
            Ok(ctx) => Some(ctx),
            Err(e) => {
                println!("    no GPU here, nothing checked: {e}");
                None
            }
        }
    }

    struct Dice(u64);
    impl Dice {
        fn roll(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 40) as f64 / (1u64 << 24) as f64
        }
    }

    /// A lumpy closed body of 320 facets (an icosahedron cut twice, its corners pushed in and out), at `shift`.
    fn lumpy(shift: DVec3, dice: &mut Dice) -> Vec<[Vec3; 3]> {
        let t = (1.0 + 5.0_f64.sqrt()) / 2.0;
        let mut v: Vec<DVec3> = [
            (-1.0, t, 0.0),
            (1.0, t, 0.0),
            (-1.0, -t, 0.0),
            (1.0, -t, 0.0),
            (0.0, -1.0, t),
            (0.0, 1.0, t),
            (0.0, -1.0, -t),
            (0.0, 1.0, -t),
            (t, 0.0, -1.0),
            (t, 0.0, 1.0),
            (-t, 0.0, -1.0),
            (-t, 0.0, 1.0),
        ]
        .iter()
        .map(|&(x, y, z)| DVec3::new(x, y, z).normalize())
        .collect();
        let mut f: Vec<[usize; 3]> = vec![
            [0, 11, 5],
            [0, 5, 1],
            [0, 1, 7],
            [0, 7, 10],
            [0, 10, 11],
            [1, 5, 9],
            [5, 11, 4],
            [11, 10, 2],
            [10, 7, 6],
            [7, 1, 8],
            [3, 9, 4],
            [3, 4, 2],
            [3, 2, 6],
            [3, 6, 8],
            [3, 8, 9],
            [4, 9, 5],
            [2, 4, 11],
            [6, 2, 10],
            [8, 6, 7],
            [9, 8, 1],
        ];
        for _ in 0..2 {
            let mut cache = std::collections::HashMap::new();
            let mut next = Vec::new();
            for &[a, b, c] in &f {
                let mut mid = |p: usize, q: usize| -> usize {
                    *cache.entry((p.min(q), p.max(q))).or_insert_with(|| {
                        v.push(((v[p] + v[q]) / 2.0).normalize());
                        v.len() - 1
                    })
                };
                let (ab, bc, ca) = (mid(a, b), mid(b, c), mid(c, a));
                next.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
            }
            f = next;
        }
        let v: Vec<DVec3> = v.iter().map(|p| *p * (0.75 + 0.5 * dice.roll()) * 100.0 + shift).collect();
        let p = |i: usize| Vec3::new(v[i].x as Float, v[i].y as Float, v[i].z as Float);
        f.iter().map(|&[a, b, c]| [p(a), p(b), p(c)]).collect()
    }

    /// Two lumpy bodies 300 m apart, their pushes with the escape found by rays and the view factors between them.
    fn pair(dice: &mut Dice) -> (Vec<[Vec3; 3]>, Vec<Body>, ViewFactors, Recoil) {
        let a = lumpy(DVec3::ZERO, dice);
        let b = lumpy(DVec3::new(300.0, 0.0, 0.0), dice);
        let t: Vec<[Vec3; 3]> = a.iter().chain(&b).copied().collect();
        let factors = ViewFactors::visible(&t, 4, 1e-9, true).unwrap();
        let bodies = vec![Body { first: 0, count: a.len(), centre: DVec3::ZERO }, Body { first: a.len(), count: b.len(), centre: DVec3::new(300.0, 0.0, 0.0) }];
        let recoil = Recoil::new(&t, &bodies, Some(&factors), 32).unwrap();
        (t, bodies, factors, recoil)
    }

    /// Within single precision of the CPU: against the sum of the pushes' sizes.
    fn close(gpu: &[Push], cpu: &[Push], recoil: &Recoil, sent: &[Float], what: &str) {
        let nb = cpu.len();
        for b in 0..nb {
            let (mut gross_f, mut gross_t) = (0.0, 0.0);
            for (i, &w) in sent.iter().enumerate() {
                let p = recoil.per_facet()[i * nb + b];
                gross_f += (w as f64).abs() * p.force.length();
                gross_t += (w as f64).abs() * p.torque.length();
            }
            let (df, dt) = ((gpu[b].force - cpu[b].force).length(), (gpu[b].torque - cpu[b].torque).length());
            assert!(df <= 2e-6 * gross_f && dt <= 2e-6 * gross_t, "{what}, body {b}: GPU {:?} against CPU {:?} (gross {gross_f:.3e}, {gross_t:.3e})", gpu[b], cpu[b]);
            assert!(cpu[b].force.length() > 1e-4 * gross_f, "{what}, body {b}: a push too small to test: {:?}", cpu[b]);
        }
    }

    #[test]
    fn the_gpu_pushes_two_bodies_as_the_cpu_does() {
        let Some(ctx) = device() else { return };
        let mut dice = Dice(7);
        let (t, _, _, recoil) = pair(&mut dice);
        let mut gpu = GpuRecoil::new(ctx, &recoil, 4).unwrap();
        // Three steps into three slots, read back together.
        let steps: Vec<Vec<Float>> = (0..3).map(|_| (0..t.len()).map(|_| (50.0 + 900.0 * dice.roll()) as Float).collect()).collect();
        for sent in &steps {
            let w: Vec<f32> = sent.iter().map(|&x| x as f32).collect();
            gpu.push(&w).unwrap();
        }
        assert_eq!(gpu.used(), 3);
        let got = gpu.read().unwrap();
        assert_eq!((got.len(), gpu.used()), (3, 0));
        for (k, sent) in steps.iter().enumerate() {
            let cpu = recoil.apply(sent).unwrap();
            close(&got[k], &cpu, &recoil, sent, &format!("step {k}"));
        }
        // Full slots are refused until read.
        for _ in 0..4 {
            gpu.push(&vec![1.0; t.len()]).unwrap();
        }
        assert!(gpu.push(&vec![1.0; t.len()]).is_err());
    }

    #[test]
    fn the_gpu_pushes_from_a_stepper_and_from_an_exchange() {
        let Some(ctx) = device() else { return };
        let mut dice = Dice(11);
        let (t, bodies, factors, recoil) = pair(&mut dice);
        let n = t.len();
        let prop = Properties { albedo: 0.2, emissivity: 0.9, density: 1500.0, heat_capacity: 600.0, thermal_inertia: 50.0, conductivity: 50.0 * 50.0 / 9e5, diffusivity: 50.0 * 50.0 / 9e5 / 9e5, ..Default::default() };
        let (layers, dz, dt) = (12, 0.002 as Float, 60.0 as Float);
        let newton = Newton { threshold: 1e-4, iterations: 30 };
        // Each body's stepper, its columns from 150 to 350 K, one step with a flux of direct sunlight.
        let mut steppers: Vec<GpuStepper> = bodies.iter().map(|b| GpuStepper::new(ctx.clone(), layers, b.count, dz, &prop, Scheme::CrankNicolson, newton).unwrap()).collect();
        let mut flux_all = Vec::new();
        for (s, b) in steppers.iter_mut().zip(&bodies) {
            let t0 = ndarray::Array2::from_shape_fn((layers, b.count), |_| (150.0 + 200.0 * dice.roll()) as Float);
            s.upload(t0.view()).unwrap();
            let flux: Vec<f32> = (0..b.count).map(|_| (800.0 * dice.roll()) as f32).collect();
            s.step(&flux, dt).unwrap();
            flux_all.extend(flux);
        }
        let surface: Vec<Float> = steppers.iter().flat_map(|s| s.surface().unwrap()).collect();
        let (a, e) = (prop.albedo as f64, prop.emissivity as f64);
        let sent: Vec<Float> = (0..n)
            .map(|i| (e * STEFAN_BOLTZMANN as f64 * (surface[i] as f64).powi(4) + a * flux_all[i] as f64 / (1.0 - a)) as Float)
            .collect();
        let mut gpu = GpuRecoil::new(ctx.clone(), &recoil, 2).unwrap();
        let (albedo, emissivity) = ([prop.albedo as f32], [prop.emissivity as f32]);
        let with: Vec<StepperBody<'_>> = steppers.iter().map(|s| StepperBody { stepper: s, albedo: &albedo, emissivity: &emissivity }).collect();
        gpu.push_steppers(&with).unwrap();
        let got = gpu.read().unwrap();
        close(&got[0], &recoil.apply(&sent).unwrap(), &recoil, &sent, "from the steppers");

        // From an exchange's radiosities: the CPU's `leaving_with` on the same sunlight and temperatures.
        let albedo_all = vec![prop.albedo; n];
        let emissivity_all = vec![prop.emissivity; n];
        let incident: Vec<Float> = flux_all.iter().map(|&q| (q as f64 / (1.0 - a)) as Float).collect();
        let exchange = GpuExchange::new(ctx.clone(), &factors, &albedo_all, &emissivity_all).unwrap();
        let bounces = Bounces { most: 0, tolerance: 1e-6 };
        exchange.absorbed(Some(&incident), Some(&surface), bounces).unwrap();
        gpu.push_exchange(&exchange).unwrap();
        let got = gpu.read().unwrap();
        let cpu = leaving_with(&factors, &albedo_all, &emissivity_all, Some(&incident), None, Some(&surface), bounces).unwrap();
        let sent: Vec<Float> = cpu.scattered.iter().zip(&cpu.thermal).map(|(s, t)| s + t).collect();
        close(&got[0], &recoil.apply(&sent).unwrap(), &recoil, &sent, "from the exchange");
        // The facets that see the other body are a few: what each sends it is in the radiosities too.
        let seen = (0..n).filter(|&i| Facet::of(&t[i]).normal.x.abs() > 0.5).count();
        assert!(seen > 0);
    }
}
