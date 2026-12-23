//! Shadows from the Sun traced with rays: the GPU's ray queries (wgpu's
//! `EXPERIMENTAL_RAY_QUERY`) against one bottom-level acceleration structure
//! per body, built once from its full-resolution mesh -- never a level of
//! detail's cut, which would be a physics error in the thermophysical model
//! -- and a top level placing the bodies, rebuilt every frame from their
//! matrices. Coordinates stay body-local in the bottom levels.
//!
//! On by `shadows.method` "rays", where the device has ray queries: Vulkan on Windows
//! and Linux (DX12 has them only with DXC, which kalast does not ship), Metal
//! on macOS 15 and later. Elsewhere the shadow maps answer as before. See
//! `notes/2026-10-10_ray_traced_shadows/`.

use wgpu::util::DeviceExt;

/// Whether the adapter can trace rays from a shader.
pub fn supported(adapter: &wgpu::Adapter) -> bool {
    adapter
        .features()
        .contains(wgpu::Features::from(wgpu::FeaturesWGPU::EXPERIMENTAL_RAY_QUERY))
}

/// The uniform of `cs_facets` in `raytrace.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FacetRays {
    mat: [[f32; 4]; 4],
    sun: [f32; 3],
    sun_radius: f32,
    n_facets: u32,
    stride: u32,
    is_flat: u32,
    samples: u32,
    probe: u32,
    /// 1: `guide` says which facets the disc is traced for, one ray a point
    /// elsewhere (`shadows.ray_guide`).
    guided: u32,
    /// The dispatch's first facet, its last `n_facets - 1`: a range of them
    /// (`FacetPass`).
    first: u32,
    _pad: u32,
}

pub struct RayTracing {
    /// One per body, `None` for a body with no surface.
    blas: Vec<Option<wgpu::Blas>>,
    /// The window's `mesh_epoch` the bottom levels were built for.
    epoch: Option<u64>,
    tlas: wgpu::Tlas,
    /// Each body's matrix as the top level has it, for the per-facet query
    /// to place the body's corners where its rays see them.
    mats: Vec<crate::Mat4>,
    /// The longest side of each body's facets, in its mesh's own frame.
    sides: Vec<f32>,
    facets_layout: wgpu::BindGroupLayout,
    facets_pipeline: wgpu::ComputePipeline,
    /// Bound for the guide when there is none.
    no_guide: wgpu::Buffer,
    /// The top level for the main pass, at group 4 (`mesh_shadow.wgsl`):
    /// bound every frame on a device that traces, made again with the top
    /// level.
    pub image_layout: wgpu::BindGroupLayout,
    pub image_group: wgpu::BindGroup,
    /// The bodies' surfaces while light bounced off them is wanted, and a
    /// placeholder for the bindings otherwise.
    geometry: Option<Geometry>,
    empty: Geometry,
}

/// Every body's surface as the rays meet it, for light bounced off it
/// (`ray_bounced` in `sun_rays_image.wgsl`): the vertices of all of them in
/// one buffer, the facets' indices into it, where each body's facets begin,
/// and how each body reflects -- its scattering law and the mean of its
/// facets' colours, three `vec4` a body: the colour and the law's number,
/// then the law's parameters (`gpu::law_words`). A ray's hit names its body
/// (the instance's custom data) and its facet, which find the facet's
/// corners, its normal in the body's frame, and how its body reflects.
struct Geometry {
    positions: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_base: wgpu::Buffer,
    surface: wgpu::Buffer,
    /// Each body's mean colour, and `surface` as last written: written again
    /// when a law or the colours change, which a script may do at any frame.
    colours: Vec<[f32; 3]>,
    written: Vec<[f32; 4]>,
}

/// The longest side of any facet.
fn longest_side(positions: &[[f32; 3]], indices: &[u32]) -> f32 {
    let square = |a: u32, b: u32| {
        let (a, b) = (glam::Vec3::from(positions[a as usize]), glam::Vec3::from(positions[b as usize]));
        a.distance_squared(b)
    };
    indices.chunks_exact(3).fold(0.0f32, |most, t| most.max(square(t[0], t[1])).max(square(t[1], t[2])).max(square(t[2], t[0]))).sqrt()
}

/// Each body's mean colour, its facets' (or vertices') alike.
fn mean_colours(simulation: &crate::app::simulation::Simulation) -> Vec<[f32; 3]> {
    simulation
        .bodies
        .iter()
        .map(|body| {
            let Some(mesh) = body.mesh.as_ref() else {
                return [0.0; 3];
            };
            let mesh = mesh.borrow();
            let n = mesh.attrs.len().max(1) as f64;
            let sum = mesh.attrs.iter().fold([0.0f64; 3], |s, a| {
                [s[0] + a.color.x as f64, s[1] + a.color.y as f64, s[2] + a.color.z as f64]
            });
            [(sum[0] / n) as f32, (sum[1] / n) as f32, (sum[2] / n) as f32]
        })
        .collect()
}

/// `Geometry::surface`'s words: each body's colour and law.
fn surface_words(simulation: &crate::app::simulation::Simulation, colours: &[[f32; 3]]) -> Vec<[f32; 4]> {
    let mut words = Vec::with_capacity(3 * colours.len());
    for (body, c) in simulation.bodies.iter().zip(colours) {
        let (law, a, b) = crate::app::gpu::law_words(body.scattering.as_ref());
        words.extend([[c[0], c[1], c[2], law as f32], a, b]);
    }
    words
}

impl Geometry {
    fn of(device: &wgpu::Device, simulation: &crate::app::simulation::Simulation) -> Self {
        let mut positions: Vec<f32> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut index_base: Vec<u32> = Vec::new();
        for body in &simulation.bodies {
            index_base.push(indices.len() as u32);
            let Some(mesh) = body.mesh.as_ref() else {
                continue;
            };
            let mesh = mesh.borrow();
            let base = (positions.len() / 3) as u32;
            positions.extend(mesh.positions.iter().flat_map(|p| [p.x as f32, p.y as f32, p.z as f32]));
            let whole = mesh.indices.len() / 3 * 3;
            indices.extend(mesh.indices[..whole].iter().map(|&i| base + i));
        }
        let colours = mean_colours(simulation);
        let written = surface_words(simulation, &colours);
        let buffer = |label, contents: &[u8], usage| {
            let contents = if contents.is_empty() { &[0u8; 16][..] } else { contents };
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
        };
        let storage = wgpu::BufferUsages::STORAGE;
        Self {
            positions: buffer("the bodies' vertices, for bounced light", bytemuck::cast_slice(&positions), storage),
            indices: buffer("the bodies' facets, for bounced light", bytemuck::cast_slice(&indices), storage),
            index_base: buffer("where each body's facets begin", bytemuck::cast_slice(&index_base), storage),
            surface: buffer("how each body reflects", bytemuck::cast_slice(&written), storage | wgpu::BufferUsages::COPY_DST),
            colours,
            written,
        }
    }

    /// The bodies' laws and colours as they are this frame, written where
    /// they changed: a body's colours read again while they wait to be
    /// uploaded (`Mesh::colors_dirty`), before this frame's sample.
    fn refresh(&mut self, queue: &wgpu::Queue, simulation: &crate::app::simulation::Simulation) {
        if simulation.bodies.iter().any(|b| b.mesh.as_ref().is_some_and(|m| m.borrow().colors_dirty)) {
            self.colours = mean_colours(simulation);
        }
        let words = surface_words(simulation, &self.colours);
        if words != self.written && words.len() == self.written.len() {
            queue.write_buffer(&self.surface, 0, bytemuck::cast_slice(&words));
            self.written = words;
        }
    }

    /// Bindings with nothing in them, while no light is bounced.
    fn empty(device: &wgpu::Device) -> Self {
        let buffer = |label| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: &[0u8; 16], usage: wgpu::BufferUsages::STORAGE })
        };
        Self {
            positions: buffer("no vertices"),
            indices: buffer("no facets"),
            index_base: buffer("no bodies"),
            surface: buffer("no surfaces"),
            colours: Vec::new(),
            written: Vec::new(),
        }
    }
}

impl RayTracing {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let module = device.create_shader_module(crate::app::gpu::shader_for(device, &crate::app::gpu::SHADER_RAYTRACE, false));
        let storage = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let facets_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ray-traced facet shadows"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::AccelerationStructure { vertex_return: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage(2, true),
                storage(3, true),
                storage(4, false),
                storage(5, true),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ray-traced facet shadows"),
            bind_group_layouts: &[Some(&facets_layout)],
            immediate_size: 0,
        });
        let facets_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("ray-traced facet shadows"),
            layout: Some(&layout),
            module: &module,
            entry_point: Some("cs_facets"),
            compilation_options: Default::default(),
            cache: None,
        });
        let fragment_storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ray-traced shadows, the image"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::AccelerationStructure { vertex_return: false },
                    count: None,
                },
                // The bodies' surfaces, for light bounced off them
                // (`Geometry`, `sun_rays_image.wgsl`).
                fragment_storage(1),
                fragment_storage(2),
                fragment_storage(3),
                fragment_storage(4),
            ],
        });
        let tlas = Self::tlas_for(device, 8);
        // Built empty at once: the main pass binds it every frame, rays or
        // not, and a top level never built may not be bound.
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        encoder.build_acceleration_structures(std::iter::empty(), std::iter::once(&tlas));
        queue.submit(Some(encoder.finish()));
        let empty = Geometry::empty(device);
        let image_group = Self::image_group_for(device, &image_layout, &tlas, &empty);
        Self {
            blas: Vec::new(),
            epoch: None,
            tlas,
            mats: Vec::new(),
            sides: Vec::new(),
            facets_layout,
            facets_pipeline,
            no_guide: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("no guide"),
                contents: &[0u8; 16],
                usage: wgpu::BufferUsages::STORAGE,
            }),
            image_layout,
            image_group,
            geometry: None,
            empty,
        }
    }

    fn image_group_for(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, tlas: &wgpu::Tlas, geometry: &Geometry) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ray-traced shadows, the image"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: tlas.as_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: geometry.positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: geometry.indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: geometry.index_base.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: geometry.surface.as_entire_binding() },
            ],
        })
    }

    fn rebind(&mut self, device: &wgpu::Device) {
        let geometry = self.geometry.as_ref().unwrap_or(&self.empty);
        self.image_group = Self::image_group_for(device, &self.image_layout, &self.tlas, geometry);
    }

    fn tlas_for(device: &wgpu::Device, max_instances: u32) -> wgpu::Tlas {
        device.create_tlas(&wgpu::CreateTlasDescriptor {
            label: Some("the bodies"),
            max_instances,
            flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        })
    }

    /// The acceleration structures for this frame: each body's bottom level
    /// built again when the window's meshes were (`epoch`), the top level
    /// placing the bodies where they are now.
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        simulation: &crate::app::simulation::Simulation,
        epoch: u64,
        // Light bounced off the surfaces is wanted (`reference.bounces`):
        // their geometry kept, for the hits' normals and reflectance.
        bounces: bool,
    ) {
        let n = simulation.bodies.len();
        let mut rebind = false;
        if self.epoch != Some(epoch) || self.blas.len() != n {
            self.build_bodies(device, queue, simulation);
            self.epoch = Some(epoch);
            self.geometry = None;
            rebind = true;
        }
        if bounces && self.geometry.is_none() {
            self.geometry = Some(Geometry::of(device, simulation));
            rebind = true;
        } else if !bounces && self.geometry.is_some() {
            self.geometry = None;
            rebind = true;
        } else if let Some(geometry) = self.geometry.as_mut() {
            geometry.refresh(queue, simulation);
        }
        if self.tlas.get().len() < n {
            self.tlas = Self::tlas_for(device, (n as u32).next_power_of_two());
            rebind = true;
        }
        if rebind {
            self.rebind(device);
        }
        self.mats = simulation.bodies.iter().map(|b| b.mat).collect();
        let slots = self.tlas.get().len();
        for i in 0..slots {
            let instance = self.blas.get(i).and_then(|b| b.as_ref()).map(|blas| {
                wgpu::TlasInstance::new(blas, rows_3x4(&self.mats[i]), i as u32, 0xff)
            });
            if let Some(slot) = self.tlas.get_mut_single(i) {
                *slot = instance;
            }
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("the bodies' top level"),
        });
        encoder.build_acceleration_structures(std::iter::empty(), std::iter::once(&self.tlas));
        queue.submit(Some(encoder.finish()));
    }

    /// Every body's bottom level, from its mesh as loaded: the shared
    /// vertices and the facets' indices, in the body's own frame. In a
    /// submission of their own, before any top level is built over them --
    /// Metal did not order the two within one (gfx-rs/wgpu #9215).
    fn build_bodies(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, simulation: &crate::app::simulation::Simulation) {
        self.blas.clear();
        self.sides = vec![0.0; simulation.bodies.len()];
        let mut inputs = Vec::new();
        for body in &simulation.bodies {
            let Some(mesh) = body.mesh.as_ref() else {
                self.blas.push(None);
                continue;
            };
            let mesh = mesh.borrow();
            if mesh.indices.len() < 3 || mesh.positions.is_empty() {
                self.blas.push(None);
                continue;
            }
            let positions: Vec<[f32; 3]> = mesh
                .positions
                .iter()
                .map(|p| [p.x as f32, p.y as f32, p.z as f32])
                .collect();
            let n_indices = (mesh.indices.len() / 3 * 3) as u32;
            self.sides[self.blas.len()] = longest_side(&positions, &mesh.indices);
            let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("a body's vertices, for its acceleration structure"),
                contents: bytemuck::cast_slice(&positions),
                usage: wgpu::BufferUsages::BLAS_INPUT,
            });
            let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("a body's facets, for its acceleration structure"),
                contents: bytemuck::cast_slice(&mesh.indices[..n_indices as usize]),
                usage: wgpu::BufferUsages::BLAS_INPUT,
            });
            let size = wgpu::BlasTriangleGeometrySizeDescriptor {
                vertex_format: wgpu::VertexFormat::Float32x3,
                vertex_count: positions.len() as u32,
                index_format: Some(wgpu::IndexFormat::Uint32),
                index_count: Some(n_indices),
                flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
            };
            let blas = device.create_blas(
                &wgpu::CreateBlasDescriptor {
                    label: Some("a body"),
                    flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE
                        | wgpu::AccelerationStructureFlags::ALLOW_COMPACTION,
                    update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                },
                wgpu::BlasGeometrySizeDescriptors::Triangles { descriptors: vec![size.clone()] },
            );
            inputs.push((self.blas.len(), size, vertices, indices));
            self.blas.push(Some(blas));
        }
        if inputs.is_empty() {
            return;
        }
        let entries: Vec<wgpu::BlasBuildEntry> = inputs
            .iter()
            .map(|(i, size, vertices, indices)| wgpu::BlasBuildEntry {
                blas: self.blas[*i].as_ref().unwrap(),
                geometry: wgpu::BlasGeometries::TriangleGeometries(vec![wgpu::BlasTriangleGeometry {
                    size,
                    vertex_buffer: vertices,
                    first_vertex: 0,
                    vertex_stride: 12,
                    index_buffer: Some(indices),
                    first_index: Some(0),
                    transform_buffer: None,
                    transform_buffer_offset: None,
                }]),
            })
            .collect();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("the bodies' bottom levels"),
        });
        encoder.build_acceleration_structures(entries.iter(), std::iter::empty());
        queue.submit(Some(encoder.finish()));
        drop(entries);

        // Compacted, once built: a build reserves for the worst case, and
        // the copy holds what the bodies took. Turning the rays on cost the
        // Didymos pair, two of 3.1 million triangles, 770 MiB of the GPU's
        // memory, and costs 258 compacted -- which the Mac, sharing its
        // memory with everything, needs most.
        for blas in self.blas.iter().flatten() {
            blas.prepare_compaction_async(|_| {});
        }
        let _ = device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None });
        for slot in self.blas.iter_mut() {
            if let Some(blas) = slot.as_ref().filter(|b| b.ready_for_compaction()) {
                *slot = Some(queue.compact_blas(blas));
            }
        }
        // And waited for, so the copies built first, and their inputs, are
        // let go now: without this they stayed, and the rays cost as much
        // as before compacting.
        queue.submit(None);
        let _ = device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None });
    }

    /// The longest side of `body`'s facets in the scene: what its rays start
    /// off the surface by, with the point's coordinates (`ray_lift` in
    /// `sun_rays.wgsl`).
    pub fn facet_side(&self, body: usize) -> f32 {
        let (Some(&side), Some(m)) = (self.sides.get(body), self.mats.get(body)) else {
            return 0.0;
        };
        let stretch = [m.x_axis, m.y_axis, m.z_axis].iter().fold(0.0, |s: crate::Float, c| s.max(c.truncate().length()));
        side * stretch as f32
    }

    /// `facet_shadows` drawn out over turns of the loop: the pass for `body`,
    /// to be carried on by `advance` until it answers. `None` for a body with
    /// no facets.
    #[allow(clippy::too_many_arguments)]
    pub fn facet_pass(
        &self,
        device: &wgpu::Device,
        body: usize,
        mesh: &crate::app::gpu::MeshBuffer,
        sun: [f32; 3],
        sun_radius: f32,
        samples: u32,
        probe: u32,
        guide: Option<&wgpu::Buffer>,
        ms_per_facet: f64,
    ) -> Option<FacetPass> {
        let n = mesh.n_facets();
        let mat = self.mats.get(body)?;
        if n == 0 {
            return None;
        }
        let m = mat.to_cols_array_2d();
        let uniform = FacetRays {
            mat: m.map(|c| c.map(|v| v as f32)),
            sun,
            sun_radius,
            n_facets: n,
            stride: 0,
            is_flat: mesh.is_flat as u32,
            samples: samples.max(1),
            probe,
            guided: guide.is_some() as u32,
            first: 0,
            _pad: 0,
        };
        let query = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ray-traced facet shadows, by ranges"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let size = n as u64 * 4;
        let out = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ray-traced facet shadows, by ranges"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ray-traced facet shadows, by ranges, read"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ray-traced facet shadows, by ranges"),
            layout: &self.facets_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.tlas.as_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: query.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: mesh.geometry_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: mesh.index_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: out.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: guide.unwrap_or(&self.no_guide).as_entire_binding() },
            ],
        });
        Some(FacetPass {
            body,
            n,
            next: 0,
            uniform,
            query,
            group,
            out,
            read,
            sent: web_time::Instant::now(),
            in_flight: 0,
            finished: std::sync::Arc::new(std::sync::Mutex::new(None)),
            mapped: None,
            ms_per_facet,
        })
    }

    /// Carry a `FacetPass` on, never waiting on the GPU: the next range of
    /// about `range_ms` once the last is finished, then the readback, then the
    /// answer -- `Some` on the call that reads it.
    pub fn advance(&self, pass: &mut FacetPass, device: &wgpu::Device, queue: &wgpu::Queue, range_ms: f64, timer: Option<&crate::app::gpu_timing::GpuTimer>) -> Option<Vec<f32>> {
        let _ = device.poll(wgpu::PollType::Poll);
        if pass.in_flight > 0 {
            let Some(at) = *pass.finished.lock().unwrap() else {
                return None;
            };
            let ms = (at - pass.sent).as_secs_f64() * 1000.0;
            pass.ms_per_facet = ms / pass.in_flight as f64;
            pass.in_flight = 0;
        }
        if pass.next < pass.n {
            let count = ((range_ms / pass.ms_per_facet.max(1e-7)) as u32).max(1024).min(pass.n - pass.next);
            let (groups_x, groups_y, stride) = crate::gpu::Context::dispatch_2d(count as u64);
            pass.uniform.first = pass.next;
            pass.uniform.n_facets = pass.next + count;
            pass.uniform.stride = stride;
            queue.write_buffer(&pass.query, 0, bytemuck::bytes_of(&pass.uniform));
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("facet shadows, a range") });
            {
                let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("ray-traced facet shadows, a range"),
                    timestamp_writes: timer.and_then(|t| t.compute_scope(crate::app::gpu_timing::Scope::FacetShadow)),
                });
                cpass.set_pipeline(&self.facets_pipeline);
                cpass.set_bind_group(0, Some(&pass.group), &[]);
                cpass.dispatch_workgroups(groups_x, groups_y, 1);
            }
            queue.submit(Some(encoder.finish()));
            let finished = std::sync::Arc::new(std::sync::Mutex::new(None));
            let f = finished.clone();
            queue.on_submitted_work_done(move || {
                *f.lock().unwrap() = Some(web_time::Instant::now());
            });
            pass.finished = finished;
            pass.sent = web_time::Instant::now();
            pass.in_flight = count;
            pass.next += count;
            return None;
        }
        match &pass.mapped {
            None => {
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("facet shadows, read") });
                encoder.copy_buffer_to_buffer(&pass.out, 0, &pass.read, 0, pass.n as u64 * 4);
                queue.submit(Some(encoder.finish()));
                let mapped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let m = mapped.clone();
                pass.read.slice(..).map_async(wgpu::MapMode::Read, move |_| {
                    m.store(true, std::sync::atomic::Ordering::Release);
                });
                pass.mapped = Some(mapped);
                None
            }
            Some(mapped) if mapped.load(std::sync::atomic::Ordering::Acquire) => {
                let data = pass.read.slice(..).get_mapped_range().unwrap();
                let answer = bytemuck::cast_slice::<u8, f32>(&data).to_vec();
                drop(data);
                pass.read.unmap();
                Some(answer)
            }
            Some(_) => None,
        }
    }

    /// Per facet of `body`, the share of the Sun's light that does not reach
    /// it, as the shadow maps' query answers (`penumbra::Pass::facets`):
    /// each facet's corners and centre, each tracing `samples` rays across
    /// the Sun's disc of `sun_radius`, one for a point -- `probe` of them
    /// first, the rest only where those disagree. With `guide`, per facet 1
    /// where the maps see a penumbra can reach it (`penumbra::Pass::
    /// facet_guide`), the disc only there, one ray a point elsewhere.
    /// Blocking.
    #[allow(clippy::too_many_arguments)]
    pub fn facet_shadows(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        body: usize,
        mesh: &crate::app::gpu::MeshBuffer,
        sun: [f32; 3],
        sun_radius: f32,
        samples: u32,
        probe: u32,
        guide: Option<&wgpu::Buffer>,
        timer: Option<&crate::app::gpu_timing::GpuTimer>,
    ) -> Vec<f32> {
        let Some((mut encoder, out)) = self.facet_shadows_encode(device, body, mesh, sun, sun_radius, samples, probe, guide, timer) else {
            return vec![];
        };
        let size = out.size();
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ray-traced facet shadows, read"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_buffer_to_buffer(&out, 0, &read, 0, size);
        let mark = crate::gpu::Mark::new(device, queue);
        mark.copy(&mut encoder);
        queue.submit(Some(encoder.finish()));
        let slice = read.slice(..);
        mark.map_and_check(device, &slice).unwrap_or_else(|e| panic!("the ray-traced facet shadows read back: {e}"));
        let data = slice.get_mapped_range().unwrap();
        let answer = bytemuck::cast_slice::<u8, f32>(&data).to_vec();
        drop(data);
        read.unmap();
        answer
    }

    /// `facet_shadows` kept on the GPU: each facet's lit fraction written
    /// into each of `targets` (`sim.shadows_into`), nothing read back.
    #[allow(clippy::too_many_arguments)]
    pub fn facet_shadows_into(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        body: usize,
        mesh: &crate::app::gpu::MeshBuffer,
        sun: [f32; 3],
        sun_radius: f32,
        samples: u32,
        probe: u32,
        guide: Option<&wgpu::Buffer>,
        lit: &crate::app::facet_lit::FacetLit,
        targets: &[&wgpu::Buffer],
        timer: Option<&crate::app::gpu_timing::GpuTimer>,
    ) {
        if targets.is_empty() {
            return;
        }
        if let Some((mut encoder, out)) = self.facet_shadows_encode(device, body, mesh, sun, sun_radius, samples, probe, guide, timer) {
            lit.encode(device, &mut encoder, &out, crate::app::facet_lit::Raw::Rays, mesh.n_facets(), targets, timer);
            queue.submit(Some(encoder.finish()));
        }
    }

    /// The facet pass in an encoder not yet submitted, and the buffer it
    /// writes, each facet's share of the Sun hidden.
    #[allow(clippy::too_many_arguments)]
    fn facet_shadows_encode(
        &self,
        device: &wgpu::Device,
        body: usize,
        mesh: &crate::app::gpu::MeshBuffer,
        sun: [f32; 3],
        sun_radius: f32,
        samples: u32,
        probe: u32,
        guide: Option<&wgpu::Buffer>,
        timer: Option<&crate::app::gpu_timing::GpuTimer>,
    ) -> Option<(wgpu::CommandEncoder, wgpu::Buffer)> {
        let n = mesh.n_facets();
        let mat = self.mats.get(body)?;
        if n == 0 {
            return None;
        }
        let (groups_x, groups_y, stride) = crate::gpu::Context::dispatch_2d(n as u64);
        let m = mat.to_cols_array_2d();
        let uniform = FacetRays {
            mat: m.map(|c| c.map(|v| v as f32)),
            sun,
            sun_radius,
            n_facets: n,
            stride,
            is_flat: mesh.is_flat as u32,
            samples: samples.max(1),
            probe,
            guided: guide.is_some() as u32,
            first: 0,
            _pad: 0,
        };
        let query = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ray-traced facet shadows"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let size = n as u64 * 4;
        let out = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ray-traced facet shadows"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ray-traced facet shadows"),
            layout: &self.facets_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.tlas.as_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: query.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: mesh.geometry_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: mesh.index_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: out.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: guide.unwrap_or(&self.no_guide).as_entire_binding() },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("ray-traced facet shadows"),
                timestamp_writes: timer.and_then(|t| t.compute_scope(crate::app::gpu_timing::Scope::FacetShadow)),
            });
            pass.set_pipeline(&self.facets_pipeline);
            pass.set_bind_group(0, Some(&group), &[]);
            pass.dispatch_workgroups(groups_x, groups_y, 1);
        }
        Some((encoder, out))
    }
}

/// A ray-traced per-facet query of one body drawn out over turns of the UI
/// app's loop (`RayTracing::facet_pass`, `advance`): its facets traced a
/// range at a time, the next range sent once the GPU has finished the last,
/// and the answer read back without waiting -- a query of the Didymos pair
/// with the Sun's disc is seconds on an M1 Pro, the UI's frames drawn between
/// its ranges.
pub struct FacetPass {
    pub body: usize,
    n: u32,
    next: u32,
    uniform: FacetRays,
    query: wgpu::Buffer,
    group: wgpu::BindGroup,
    out: wgpu::Buffer,
    read: wgpu::Buffer,
    /// The range in flight: when it was sent, how many facets it holds, and
    /// when the GPU finished it.
    sent: web_time::Instant,
    in_flight: u32,
    finished: std::sync::Arc<std::sync::Mutex<Option<web_time::Instant>>>,
    /// The answer's readback, once every range is in: whether it is mapped.
    mapped: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// The GPU's time per facet, last measured: the next range's size.
    pub ms_per_facet: f64,
}

/// A body's matrix as a top-level instance takes it: three rows of four.
fn rows_3x4(m: &crate::Mat4) -> [f32; 12] {
    let c = m.to_cols_array_2d();
    let mut r = [0.0f32; 12];
    for row in 0..3 {
        for col in 0..4 {
            r[row * 4 + col] = c[col][row] as f32;
        }
    }
    r
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_longest_side_is_of_any_facet_and_any_of_its_sides() {
        let p = [[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [0.0, 4.0, 0.0], [0.0, 0.0, 12.0]];
        assert_eq!(super::longest_side(&p, &[0, 1, 2]), 5.0);
        for facet in [[0, 1, 3], [1, 3, 0], [3, 0, 1]] {
            assert_eq!(super::longest_side(&p, &[&[0, 1, 2], &facet[..]].concat()), 153.0f32.sqrt());
        }
        assert_eq!(super::longest_side(&p, &[]), 0.0);
    }

    /// Rows of the matrix, the translation in each row's last place.
    #[test]
    fn a_matrix_goes_in_by_rows() {
        let m = crate::Mat4::from_cols_array_2d(&[
            [1.0, 2.0, 3.0, 0.0],
            [4.0, 5.0, 6.0, 0.0],
            [7.0, 8.0, 9.0, 0.0],
            [10.0, 11.0, 12.0, 1.0],
        ]);
        assert_eq!(super::rows_3x4(&m), [1.0, 4.0, 7.0, 10.0, 2.0, 5.0, 8.0, 11.0, 3.0, 6.0, 9.0, 12.0]);
    }
}
