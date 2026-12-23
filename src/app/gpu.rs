use image::{GenericImageView, ImageBuffer, Rgba};
use wgpu::util::DeviceExt;

use crate::{Mat4, Vec3};

pub const SHADER_MAIN: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/shader_main.wgsl");

pub const SHADER_TRIANGLE: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/triangle.wgsl");

pub const SHADER_TRIANGLE_COLOR_XY: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/triangle_color_xy.wgsl");

pub const SHADER_VERTICES_COLOR: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/vertices_color.wgsl");

pub const SHADER_VERTICES_TEX: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/vertices_tex.wgsl");

pub const SHADER_MESH: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/mesh.wgsl");

pub const SHADER_MESH_SHADOW: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/mesh_shadow.wgsl");

pub const SHADER_DEPTH_RENDER: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/depth_render.wgsl");

pub const SHADER_COLORBAR: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/colorbar.wgsl");

pub const SHADER_AXES: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/axes.wgsl");

pub const SHADER_TEXT_LAYER: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/text_layer.wgsl");

pub const SHADER_MSAA_RESOLVE: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/msaa_resolve.wgsl");

/// A `Mat4` as the column-major `[[f32; 4]; 4]` a uniform wants.
///
/// `Float` may be `f64`, and a uniform never is.
pub fn to_cols_f32(m: crate::Mat4) -> [[f32; 4]; 4] {
    let c = m.to_cols_array_2d();
    let mut out = [[0.0f32; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            out[i][j] = c[i][j] as f32;
        }
    }
    out
}

pub const SHADER_GRID: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/grid.wgsl");

pub const SHADER_GIZMO: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/gizmo.wgsl");

pub const SHADER_LIGHT_RENDER: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/light_render.wgsl");

pub const SHADER_SHADOW: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/shadow.wgsl");


pub const SHADER_DEPTH_PYRAMID: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/depth_pyramid.wgsl");

/// A reference image's sum, mean and error (`app::reference`).
pub const SHADER_REFERENCE: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/reference.wgsl");

/// A camera's response, the image convolved by FFT (`app::response`).
pub const SHADER_RESPONSE: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/response.wgsl");

/// A stretch, the image's values shown as SAO DS9 scales an image
/// (`app::stretch`).
pub const SHADER_STRETCH: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/stretch.wgsl");

/// The flux of what the camera sees, summed by tiles (`app::photometry`).
pub const SHADER_PHOTOMETRY: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/photometry.wgsl");

/// A telescope's frame from the rendered light (`app::telescope`).
pub const SHADER_TELESCOPE: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/telescope.wgsl");

/// That frame shown in the window (`telescope.show`).
pub const SHADER_TELESCOPE_SHOW: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/telescope_show.wgsl");

/// Ray-traced shadows (`app::raytrace`): made only on a device with ray
/// queries, since it does not compile elsewhere.
pub const SHADER_RAYTRACE: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/raytrace.wgsl");

pub const SHADER_HORIZON: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/horizon.wgsl");

pub const SHADER_FACET_ID: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/facet_id.wgsl");

pub const SHADER_HEMICUBE: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/hemicube.wgsl");

pub const SHADER_HEMICUBE_ACCUMULATE: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/hemicube_accumulate.wgsl");

pub const SHADER_OCCLUSION: wgpu::ShaderModuleDescriptor =
    wgpu::include_wgsl!("../../shaders/occlusion.wgsl");

pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Reversed-Z: the camera's depth buffer holds 1.0 at the near plane and 0.0
/// at the far one, so its passes clear to 0.0 and keep the *greater* value.
///
/// Float precision bunches up near zero, and the perspective divide bunches it
/// near the near plane. Aiming the two at opposite ends makes them cancel, so
/// precision stops being a function of `near / far` -- which is what lets
/// `fit_projection` size the near plane from the scene instead of flooring it
/// to keep the ratio respectable.
///
/// Worthless on a fixed-point depth buffer, where the values are evenly spaced
/// and there is nothing to cancel. `DEPTH_FORMAT` is float, so it works here.
pub const DEPTH_COMPARE: wgpu::CompareFunction = wgpu::CompareFunction::Greater;
pub const DEPTH_CLEAR: f32 = 0.0;

/// The shadow map is deliberately **not** reversed: it keeps 0.0 at its near
/// plane and clears to 1.0.
///
/// Its projection is orthographic, so stored depth is linear in view-space z
/// and precision is already uniform over the range -- reversing it would buy
/// nothing. Against that, the biases in `mesh_shadow.wgsl` are calibrated
/// against this sense (`notes/2026-09-08_shadow_bias/`) and the per-facet
/// query (`cs_facets`) reads the maps with the same comparison, so flipping it
/// would move the illumination the thermophysical model runs on in exchange
/// for no precision at all.
pub const SHADOW_COMPARE: wgpu::CompareFunction = wgpu::CompareFunction::Less;
pub const SHADOW_CLEAR: f32 = 1.0;

pub struct Pipelines {
    pub main: RenderPipeline,
    pub more: Vec<RenderPipeline>,
}

/// Whether the fragment stage can name its facet (`@builtin(primitive_index)`),
/// which is what lets a flat mesh be drawn indexed over its shared vertices.
/// Asked once at pipeline creation and once per draw, so the shader built
/// and the draw issued agree; without it the shader's fallback wants the
/// corners (`vertex_index / 3`), and the main pass draws them.
pub fn has_primitive_index(device: &wgpu::Device) -> bool {
    device
        .features()
        .contains(wgpu::Features::from(wgpu::FeaturesWebGPU::PRIMITIVE_INDEX))
}

/// Whether the device took `IMMEDIATES`: a few bytes set per draw, which
/// is how a level-of-detail cut tells the shader where each draw's triangles
/// start in `facet_of` (`lod`).
pub fn has_immediates(device: &wgpu::Device) -> bool {
    device
        .features()
        .contains(wgpu::Features::from(wgpu::FeaturesWebGPU::IMMEDIATES))
}

/// Whether the device took ray queries (`EXPERIMENTAL_RAY_QUERY`), for
/// `shadows.method` "rays" (`raytrace`).
pub fn has_ray_query(device: &wgpu::Device) -> bool {
    device
        .features()
        .contains(wgpu::Features::from(wgpu::FeaturesWGPU::EXPERIMENTAL_RAY_QUERY))
}

/// The tracing of the Sun's light the shaders that trace share, put in at
/// their `//@rays` line (`shader_for`).
const SUN_RAYS: &str = include_str!("../../shaders/sun_rays.wgsl");

/// The main pass's own: light bounced off the surfaces, whose geometry only
/// it binds; put in at its `//@rays_image` line.
const SUN_RAYS_IMAGE: &str = include_str!("../../shaders/sun_rays_image.wgsl");

/// One shader source, several builds. A line ending in `//@prim` is kept
/// only when the device has `PRIMITIVE_INDEX`, one ending in `//@noprim`
/// only when it does not; every other line is kept. The fallback thereby
/// lives in the same file as the path it falls back from, three tagged lines
/// apart, rather than in a second copy of four hundred. `lean` keeps the
/// lines ending in `//@lean` instead of those ending in `//@full`: the
/// mesh shader's build for a flat mesh without the wireframe.
pub fn shader_for(
    device: &wgpu::Device,
    desc: &wgpu::ShaderModuleDescriptor<'static>,
    lean: bool,
) -> wgpu::ShaderModuleDescriptor<'static> {
    shader_for_traced(device, desc, lean, true)
}

/// `shader_for`, the lines that trace rays (`//@rt`, `//@rays`,
/// `//@rays_image`) kept only with `traced` as well as on a device with ray
/// queries. The main pass is built without them unless it traces: there and
/// unused, they made every pixel of it slower -- Dimorphos from 68 m on an M1
/// Pro drew in 9.4 ms a frame rather than 5.1 with the shadow maps, and in
/// 3.7 rather than 1.5 without shadows.
pub fn shader_for_traced(
    device: &wgpu::Device,
    desc: &wgpu::ShaderModuleDescriptor<'static>,
    lean: bool,
    traced: bool,
) -> wgpu::ShaderModuleDescriptor<'static> {
    let prim = has_primitive_index(device);
    let imm = has_immediates(device);
    // `//@rt` likewise for ray queries, which no other device's compiler
    // takes -- `enable wgpu_ray_query` included -- and a `//@rays` line is
    // `sun_rays.wgsl`, there and only there. Last in a file, so the lines
    // before it keep their numbers.
    let rt = traced && has_ray_query(device);
    let wgpu::ShaderSource::Wgsl(src) = &desc.source else {
        unreachable!("every shader here is WGSL");
    };
    let mut out = String::with_capacity(src.len());
    for line in src.lines() {
        let t = line.trim_end();
        // `//@imm` likewise for `IMMEDIATES`, which the level-of-detail
        // draw needs.
        if t.ends_with("//@rays") || t.ends_with("//@rays_image") {
            if rt {
                out.push_str(if t.ends_with("//@rays") { SUN_RAYS } else { SUN_RAYS_IMAGE });
            }
            out.push('\n');
            continue;
        }
        let keep = if t.ends_with("//@rt") {
            rt
        } else if t.ends_with("//@prim") {
            prim
        } else if t.ends_with("//@noprim") {
            !prim
        } else if t.ends_with("//@imm") {
            imm && prim
        } else if t.ends_with("//@full") {
            !lean
        } else if t.ends_with("//@lean") {
            lean
        } else {
            true
        };
        if keep {
            out.push_str(line);
        }
        // An empty line stands in for a dropped one, so the compiler's line
        // numbers still point into the file.
        out.push('\n');
    }
    wgpu::ShaderModuleDescriptor {
        label: desc.label,
        source: wgpu::ShaderSource::Wgsl(out.into()),
    }
}
pub struct RenderPipeline {
    pub inner: wgpu::RenderPipeline,
}

impl RenderPipeline {
    /// Opaque: the fragment colour replaces what is there.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        cull_mode: Option<wgpu::Face>,
        shader: wgpu::ShaderModuleDescriptor,
        bind_group_layouts: &[Option<&wgpu::BindGroupLayout>],
        depth_stencil: bool,
        fragment: bool,
        samples: u32,
        depth_write: bool,
        depth_compare: wgpu::CompareFunction,
        topology: wgpu::PrimitiveTopology,
        buffers: &[Option<wgpu::VertexBufferLayout>],
    ) -> Self {
        Self::build(
            device,
            format,
            cull_mode,
            shader,
            bind_group_layouts,
            depth_stencil,
            fragment,
            samples,
            depth_write,
            depth_compare,
            topology,
            buffers,
            wgpu::BlendState::REPLACE,
            0,
            &[],
        )
    }

    /// As `new`, with `immediate_size` bytes of immediates: the main pass's,
    /// for a level-of-detail draw's first triangle.
    #[allow(clippy::too_many_arguments)]
    pub fn with_immediates(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        cull_mode: Option<wgpu::Face>,
        shader: wgpu::ShaderModuleDescriptor,
        bind_group_layouts: &[Option<&wgpu::BindGroupLayout>],
        samples: u32,
        buffers: &[Option<wgpu::VertexBufferLayout>],
        immediate_size: u32,
    ) -> Self {
        Self::build(
            device,
            format,
            cull_mode,
            shader,
            bind_group_layouts,
            true,
            true,
            samples,
            true,
            DEPTH_COMPARE,
            wgpu::PrimitiveTopology::TriangleList,
            buffers,
            wgpu::BlendState::REPLACE,
            immediate_size,
            &[],
        )
    }

    /// The main pass's mesh pipeline built for photometry (`pass::photometry`):
    /// the shader's `PHOTOMETRY` constant set, so a fragment is what it adds
    /// to the flux -- its law times the Sun it sees, with its facet's own
    /// normal -- into a float target, single-sampled.
    #[allow(clippy::too_many_arguments)]
    pub fn photometric(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        cull_mode: Option<wgpu::Face>,
        shader: wgpu::ShaderModuleDescriptor,
        bind_group_layouts: &[Option<&wgpu::BindGroupLayout>],
        buffers: &[Option<wgpu::VertexBufferLayout>],
        immediate_size: u32,
    ) -> Self {
        Self::build(
            device,
            format,
            cull_mode,
            shader,
            bind_group_layouts,
            true,
            true,
            1,
            true,
            DEPTH_COMPARE,
            wgpu::PrimitiveTopology::TriangleList,
            buffers,
            wgpu::BlendState::REPLACE,
            immediate_size,
            &[("PHOTOMETRY", 1.0)],
        )
    }

    /// Straight alpha over what is there.
    ///
    /// Only for a pass whose fragments are genuinely partly transparent --
    /// the ground grid, whose antialiasing *is* its alpha. Everything else
    /// here is opaque, and the shared constructor hardcoded `REPLACE` for
    /// long enough that the grid's alpha was silently thrown away: its lines
    /// came out flat, and where coverage saturated near the horizon the plane
    /// filled in solid instead of fading.
    #[allow(clippy::too_many_arguments)]
    pub fn blended(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        cull_mode: Option<wgpu::Face>,
        shader: wgpu::ShaderModuleDescriptor,
        bind_group_layouts: &[Option<&wgpu::BindGroupLayout>],
        depth_stencil: bool,
        fragment: bool,
        samples: u32,
        depth_write: bool,
        depth_compare: wgpu::CompareFunction,
        topology: wgpu::PrimitiveTopology,
        buffers: &[Option<wgpu::VertexBufferLayout>],
    ) -> Self {
        Self::build(
            device,
            format,
            cull_mode,
            shader,
            bind_group_layouts,
            depth_stencil,
            fragment,
            samples,
            depth_write,
            depth_compare,
            topology,
            buffers,
            wgpu::BlendState::ALPHA_BLENDING,
            0,
            &[],
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        cull_mode: Option<wgpu::Face>,
        shader: wgpu::ShaderModuleDescriptor,
        bind_group_layouts: &[Option<&wgpu::BindGroupLayout>],
        depth_stencil: bool,
        fragment: bool,
        samples: u32,
        // Whether this pipeline writes depth. Off for debug overlays: they
        // must be occluded *by* the scene without ever occluding it.
        depth_write: bool,
        // `DEPTH_COMPARE` for anything drawn through the camera, which is
        // reversed-Z, and `SHADOW_COMPARE` for the shadow map, which is not.
        // Must agree with the clear value the pass loads with, or the first
        // fragment tested against a cleared texel decides wrongly.
        depth_compare: wgpu::CompareFunction,
        // Lines for the axes, triangles for everything else. Line width is
        // always 1 px: WebGPU has no line width, so a thicker axis would have
        // to be built from triangles.
        topology: wgpu::PrimitiveTopology,
        // Vertex layouts. The axes carry their own -- position and colour,
        // no normals or instancing -- so this cannot be the mesh layout for
        // every pipeline.
        buffers: &[Option<wgpu::VertexBufferLayout>],
        blend: wgpu::BlendState,
        immediate_size: u32,
        // The fragment stage's pipeline-overridable constants: none but the
        // photometry's (`photometric`).
        constants: &[(&str, f64)],
    ) -> Self {
        // wireframe: bool,

        let shader = device.create_shader_module(shader);

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            bind_group_layouts,
            immediate_size,
            ..Default::default()
        });

        // let polygon_mode = wireframe
        //     .then(|| wgpu::PolygonMode::Line)
        //     .unwrap_or_else(|| wgpu::PolygonMode::Fill);

        let depth_stencil = (depth_stencil).then(|| wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(depth_write),
            depth_compare: Some(depth_compare),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState {
                // constant: 2, // bilinear filtering
                // slope_scale: 2.0,
                constant: 0, // bilinear filtering
                slope_scale: 0.0,
                clamp: 0.0,
            },
        });

        let fragment = if fragment {
            Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // None where the format cannot blend -- the reference's
                    // float samples (`reference::FORMAT`) -- which REPLACE is
                    // the same as, and which a float32 target refuses.
                    blend: format
                        .guaranteed_format_features(device.features())
                        .flags
                        .contains(wgpu::TextureFormatFeatureFlags::BLENDABLE)
                        .then_some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
            })
        } else {
            None
        };

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers,
                compilation_options: Default::default(),
            },
            fragment,
            primitive: wgpu::PrimitiveState {
                topology,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil,
            multisample: wgpu::MultisampleState {
                count: samples,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
            label: None,
        });

        Self { inner: pipeline }
    }
}

pub struct UniformBuffer<U: bytemuck::NoUninit> {
    pub uniform: U,
    pub buffer: wgpu::Buffer,
    pub layout: wgpu::BindGroupLayout,
}

impl<U: bytemuck::NoUninit> UniformBuffer<U> {
    pub fn new(device: &wgpu::Device, uniform: U) -> Self {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            contents: bytemuck::cast_slice(&[uniform]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            label: None,
        });

        // Compute too: the penumbra pass's walks read the globals.
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
            label: None,
        });

        Self {
            uniform,
            buffer,
            layout,
        }
    }

    pub fn bind_group(&self, device: &wgpu::Device) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: self.buffer.as_entire_binding(),
            }],
            label: None,
        })
    }
}

// crate::mesh::Vertex interleaves static geometry (pos/tex/normal/tangent/
// bitangent) with attributes that some scripts mutate every frame (color/
// color_mode/extra, e.g. a per-facet colormap). Uploading that whole
// interleaved struct to the GPU on every change meant re-uploading
// geometry that never changes just because a color did. These two packed
// structs mirror the same fields split into two GPU buffers instead, so
// geometry can be uploaded once while attributes get updated independently
// -- see MeshBuffer's geometry_buffer/attrib_buffer.
//
// crate::mesh::Vertex itself (and the CPU-side Python API built on its
// interleaved layout, e.g. kalast.mesh.Mesh.positions/.colors) is
// unchanged; this split only affects how it's uploaded to the GPU.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GeometryVertex {
    pub pos: [f32; 3],
}

/// Everything about a surface that is not its position: read from a storage
/// buffer by the vertex stage, **one entry per facet** for a flat mesh and one
/// per vertex for a smooth one.
///
/// Per corner it was 20 bytes over 9.4 M corners on a 3M-facet model; per
/// facet it is 32 over 3.1 M. The normal moved here for the same reason: a
/// flat mesh's three corners carry one facet normal between them, so storing
/// it three times was storing it twice too often.
///
/// Laid out for std430 -- both `vec3`s land on a 16-byte boundary, so the
/// struct is exactly 32 bytes with no implicit padding. Keep it in step with
/// `MeshAttr` in `mesh_shadow.wgsl`.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct MeshAttr {
    pub normal: [f32; 3],
    /// The facet's scalar, when the mesh carries `values`.
    pub value: f32,
    pub color: [f32; 3],
    pub color_mode: u32,
}

/// `crate::Vec3` is `f64` under `use_f64`; the GPU always wants `f32`.
fn f32x3(v: Vec3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

/// How many entries the attribute buffer holds: one per facet for a flat
/// mesh, one per vertex for a smooth one -- which is exactly what
/// `vertex_index / 3` and `vertex_index` index in the vertex shader.
pub fn n_attrs(mesh: &crate::mesh::Mesh) -> usize {
    if mesh.flat {
        mesh.facets.len()
    } else {
        mesh.positions.len()
    }
}

/// Which bind group the per-mesh attribute buffer occupies: after the five
/// the `Bindings` set, so nothing else moves.
pub const ATTRS_GROUP: u32 = 2;

/// The bind group layout the attribute buffer is bound through: one read-only
/// storage buffer, visible to both stages.
pub fn mesh_attrs_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("mesh attrs"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                // The vertex stage reads it for a smooth mesh, the fragment
                // stage for a flat one (by primitive index).
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            // The facet each triangle of a level-of-detail cut stands for
            // (`lod`); one dummy word for a mesh drawn whole.
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            // The instance buffer, read by the fragment stage for the body's
            // flags, layer, normal matrix and law: `Body` in
            // `mesh_shadow.wgsl`. And by the per-facet query with the Sun a
            // disc (`cs_facets`), for its pose and layer.
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT.union(wgpu::ShaderStages::COMPUTE),
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            // A level-of-detail cut's vertices, and for each skirt vertex the
            // outline vertex it hangs from: the vertex stage lights a skirt
            // as the surface above it (`lod`). One dummy word each for a mesh
            // drawn whole.
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            // The body's horizon map (`horizon`), for its own shadows; one
            // dummy word without one. The per-facet query reads it too.
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::FRAGMENT.union(wgpu::ShaderStages::COMPUTE),
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    })
}

/// A mesh's attributes bind group (`mesh_attrs_layout`): `lod` its cut's
/// `facet_of`, vertices and skirt tops; `none` a word for what it lacks.
fn attr_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    attrs: &wgpu::Buffer,
    instance: &wgpu::Buffer,
    lod: Option<(&wgpu::Buffer, &wgpu::Buffer, &wgpu::Buffer)>,
    horizon: Option<&wgpu::Buffer>,
    none: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let (facet_of, vertices, tops) = lod.unwrap_or((none, none, none));
    fn entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry { binding, resource: buffer.as_entire_binding() }
    }
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("mesh attrs"),
        layout,
        entries: &[
            entry(0, attrs),
            entry(1, facet_of),
            entry(2, instance),
            entry(3, vertices),
            entry(4, tops),
            entry(5, horizon.unwrap_or(none)),
        ],
    })
}

/// Vertices per upload slice. The GPU copies used to be built whole -- 56 +
/// 32 bytes a vertex, 830 MB for a 3M-facet model -- and then staged whole
/// again by `create_buffer_init`, so the first frame cost 2.3 GB of transient
/// RAM for the Didymos pair. Written in slices this size, the transient is one
/// slice: 23 MB. `notes/2026-09-18_memory_meshes_and_shadow_maps/`.
const UPLOAD_CHUNK: usize = 1 << 18;

/// Fill `buffer` with `n` elements produced a slice at a time.
///
/// The slices of one batch are produced on all cores at once and then
/// written in order; the batch is one slice per core, so the transient stays
/// bounded (23 MB a slice) while the conversion -- which was a third of the
/// frame that uploads a 3M-facet mesh -- runs in parallel. The copies
/// themselves are memory-bound and stay sequential.
fn upload_chunked<T: bytemuck::Pod + Send>(
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    n: usize,
    make: impl Fn(std::ops::Range<usize>) -> Vec<T> + Sync,
) {
    let stride = std::mem::size_of::<T>() as u64;
    let ranges: Vec<std::ops::Range<usize>> = (0..n)
        .step_by(UPLOAD_CHUNK)
        .map(|s| s..(s + UPLOAD_CHUNK).min(n))
        .collect();
    for batch in ranges.chunks(crate::mesh::load_threads()) {
        // One slice is made where it is: on one core, and in the browser,
        // which has no threads to start.
        let slices: Vec<Vec<T>> = if batch.len() == 1 {
            vec![make(batch[0].clone())]
        } else {
            std::thread::scope(|scope| {
                let handles: Vec<_> = batch
                    .iter()
                    .map(|r| {
                        let (make, r) = (&make, r.clone());
                        scope.spawn(move || make(r))
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            })
        };
        for (r, slice) in batch.iter().zip(&slices) {
            queue.write_buffer(buffer, r.start as u64 * stride, bytemuck::cast_slice(slice));
        }
    }
}

/// An empty buffer of `n` elements of `T` (one at least: a zero-size buffer
/// is a validation error), to be filled by `upload_chunked`.
fn empty_buffer<T>(
    device: &wgpu::Device,
    n: usize,
    usage: wgpu::BufferUsages,
    label: &str,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (n.max(1) * std::mem::size_of::<T>()) as u64,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// The GPU's vertex positions for entries `range`.
///
/// A flat mesh is drawn non-indexed with one vertex per *corner*, so its
/// corners are expanded here -- `positions[indices[c]]` -- and nowhere on the
/// CPU, which is what lets the mesh keep its shared vertices. A smooth mesh
/// is drawn indexed and its positions go up as they are.
fn extract_geometry(mesh: &crate::mesh::Mesh, range: std::ops::Range<usize>) -> Vec<GeometryVertex> {
    if mesh.flat {
        range
            .map(|c| GeometryVertex {
                pos: f32x3(mesh.positions[mesh.indices[c] as usize]),
            })
            .collect()
    } else {
        extract_positions(mesh, range)
    }
}

/// The shared vertices `range`, as loaded: a smooth mesh's geometry, and a
/// flat mesh's `shared_positions`.
fn extract_positions(mesh: &crate::mesh::Mesh, range: std::ops::Range<usize>) -> Vec<GeometryVertex> {
    range
        .map(|v| GeometryVertex {
            pos: f32x3(mesh.positions[v]),
        })
        .collect()
}

/// How many vertices the GPU draws: one per corner for a flat mesh, one per
/// shared vertex for a smooth one.
pub fn n_gpu_vertices(mesh: &crate::mesh::Mesh) -> usize {
    if mesh.flat {
        mesh.indices.len()
    } else {
        mesh.positions.len()
    }
}

/// The attributes of entries `range` of the buffer: facets of a flat mesh,
/// vertices of a smooth one.
///
/// A flat facet takes its first corner's colour and mode. All three carry the
/// same one wherever anything in kalast writes them -- the selection, a
/// colormap, `update_all_vertices_colors` -- and three different colours on
/// one flat-shaded facet was never something flat shading could express.
///
/// `values` is per facet, so only a flat mesh has one to read; `set_values`
/// refuses an indexed mesh for that reason, and a smooth one gets zero.
fn extract_attrs(mesh: &crate::mesh::Mesh, range: std::ops::Range<usize>) -> Vec<MeshAttr> {
    let default = crate::mesh::Attr::default();
    range
        .map(|i| {
            let a = mesh.attrs.get(i).copied().unwrap_or(default);
            MeshAttr {
                normal: f32x3(if mesh.flat {
                    mesh.facets
                        .get(i)
                        .map(|f| f.normal)
                        .unwrap_or(crate::Vec3::ZERO)
                } else {
                    mesh.normals.get(i).copied().unwrap_or(crate::Vec3::ZERO)
                }),
                value: if mesh.flat {
                    mesh.values.get(i).copied().unwrap_or(0.0) as f32
                } else {
                    0.0
                },
                color: f32x3(a.color),
                color_mode: a.color_mode,
            }
        })
        .collect()
}

impl crate::mesh::Vertex {
    /// The position, and nothing else. Everything else a surface has is per
    /// facet and comes from the storage buffer -- see `MeshAttr`.
    pub const GEOMETRY_ATTRIBS: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![
        0 => Float32x3,
    ];

    pub fn geometry_desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GeometryVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::GEOMETRY_ATTRIBS,
        }
    }
}

#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct InstanceInput {
    pub mat: Mat4,

    normal: Mat4,
    //

    // Per-mesh flags. Bit 0 marks the mesh as flat (one vertex per triangle
    // corner, drawn non-indexed), which is what lets the shader recover
    // barycentric coordinates from vertex_index for the wireframe. Indexed
    // meshes share vertices, so the shader must skip wireframing them rather
    // than draw nonsense -- hence a per-mesh flag and not a global uniform.
    pub flags: u32,

    /// Which shadow layer shades this body. Each body's layer is aimed at
    /// and sized to that body, so the fragment shader must sample its own
    /// rather than a shared map.
    pub shadow_layer: u32,

    /// The body's scattering law: `0` Lambert, the colour times `cos i` it
    /// always was; `1` the Lommel-Seeliger and Lambert mix; `2` Hapke.
    pub law: u32,
    /// The law's numbers: the mix's `(w, c, 0, 0)`, Hapke's `(w, b, c, b0)`.
    pub law_params: [f32; 4],
    /// Hapke's `(h, theta_bar, k, 0)`: the surge's width, the roughness, the
    /// porosity factor.
    pub law_params2: [f32; 4],

    /// 1 with an atmosphere (`crate::atmosphere`), then its numbers: `tau,
    /// scale_height, radius, omega, g1, g2, q`, the surroundings' albedo (-1
    /// for each facet's own), and the polar radius. Read by the fragment
    /// stage alone, from this buffer bound as storage; not vertex
    /// attributes.
    pub atmosphere_on: u32,
    pub atmosphere: [f32; 12],
    /// With a horizon map, the sine of the highest any facet's horizon
    /// rises: a Sun above it lights every facet, and the fragment stage
    /// skips the map (`horizon_seen`).
    pub horizon_top: f32,
    /// For a body seen up close, the layer fitted to where the camera looks
    /// closest (`Window::update`, `shadows.near_layer`), `u32::MAX` without
    /// one; how far into it, as a fraction of its half-side, a point may lie
    /// and be looked up there -- the rest holds penumbrae reaching in -- and
    /// how deep, in its depth: no farther from the Sun than what it was
    /// fitted to, past which its casters are left out.
    pub near_layer: u32,
    pub near_inner: f32,
    pub near_depth: f32,
    /// The longest side of its facets in the scene, for the rays to start far
    /// enough off them (`RayTracing::facet_side`); 0 without rays.
    pub facet_side: f32,
    _pad: [f32; 3],
    // instance color used in vertex if color mode is 1
    // pub color: Vec3,

    // Control vertex instance color
    // - 0: vertex color
    // - 1: instance color
    // pub color_mode: u32,
}

/// The mesh is flat: its attributes are per facet, and the fragment stage
/// reads them by primitive index (`mesh_shadow.wgsl`). Says nothing about
/// how it is drawn; see `INSTANCE_FLAG_CORNERS`.
pub const INSTANCE_FLAG_FLAT: u32 = 1;

/// The mesh carries per-facet `values`, so `color_mode == 1` shows the data
/// map rather than the vertex colours.
///
/// Needed because an empty `values` array uploads as zeros, which the shader
/// cannot tell from real zeros.
pub const INSTANCE_FLAG_HAS_VALUES: u32 = 2;

/// The mesh is drawn non-indexed, one vertex per triangle corner, so
/// `vertex_index % 3` is the corner and the shader can recover barycentric
/// coordinates for the wireframe. A flat mesh is drawn that way only while
/// the wireframe is on; otherwise it goes indexed over its shared vertices,
/// a sixth of the vertex work, and this bit is clear. Set in
/// `Window::update` from the same config the draw path reads.
pub const INSTANCE_FLAG_CORNERS: u32 = 4;

/// The mesh is drawn by its level-of-detail cut (`lod`): a flat mesh's
/// fragment then finds its facet through `facet_of`, not by primitive index.
pub const INSTANCE_FLAG_LOD: u32 = 8;

/// The body's own shadows are its horizon map's (`horizon`), and it is not
/// drawn into its own shadow layer.
pub const INSTANCE_FLAG_HORIZON: u32 = 16;

/// Nothing is drawn into the body's shadow layer this frame -- its own
/// shadows its horizon map's, and no other body between it and the Sun --
/// so the fragment stage does not look the layer up, and the penumbra pass
/// does not draw it.
pub const INSTANCE_FLAG_UNSHADOWED: u32 = 32;

/// A mesh's level-of-detail tree, and the GPU copies of its cuts' geometry:
/// every node's triangles in one index buffer over the shared positions, and
/// the facet each stands for.
pub struct LodBuffers {
    /// The nodes; their geometry lives on the GPU only.
    pub tree: crate::app::lod::Lod,
    /// The mesh's positions, then its skirts' vertices; read as storage by
    /// the vertex stage too, for the skirts' tops.
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub facet_of: wgpu::Buffer,
    /// For each skirt vertex, the vertex it hangs from (`Lod::skirt_top`).
    pub skirt_top: wgpu::Buffer,
}

impl Default for InstanceInput {
    fn default() -> Self {
        Self {
            mat: Mat4::IDENTITY,
            normal: Mat4::IDENTITY,
            flags: 0,
            shadow_layer: 0,
            law: 0,
            law_params: [0.0; 4],
            law_params2: [0.0; 4],
            atmosphere_on: 0,
            atmosphere: [0.0; 12],
            horizon_top: 1.0,
            near_layer: u32::MAX,
            near_inner: 0.0,
            near_depth: 0.0,
            facet_side: 0.0,
            _pad: [0.0; 3],
            // color: Vec3::new(1.0, 1.0, 1.0),
            // color_mode: 0,
        }
    }
}

impl InstanceInput {
    pub fn new(mat: Mat4) -> Self {
        Self::new_with_flags(mat, 0)
    }

    pub fn new_with_flags(mat: Mat4, flags: u32) -> Self {
        Self::new_with_layer(mat, flags, 0)
    }

    pub fn new_with_layer(mat: Mat4, flags: u32, shadow_layer: u32) -> Self {
        let mut instance = Self {
            mat,
            flags,
            shadow_layer,
            ..Default::default()
        };
        instance.compute_normal();
        instance
    }

    pub fn compute_normal(&mut self) {
        self.normal = self.mat.inverse().transpose();
    }

    /// The body's atmosphere, for `mesh_shadow.wgsl`.
    /// The body's atmosphere, for `mesh_shadow.wgsl`, and `diffuse`, how
    /// bright its surface is under a diffuse sky per unit of colour
    /// (`Body::diffuse_albedo`): the sky and the surroundings light it so.
    pub fn with_atmosphere(mut self, atmosphere: Option<&crate::atmosphere::Atmosphere>, diffuse: crate::Float) -> Self {
        match atmosphere {
            None => self.atmosphere_on = 0,
            Some(a) => {
                self.atmosphere_on = 1;
                self.atmosphere = [
                    a.tau as f32,
                    a.scale_height as f32,
                    a.radius as f32,
                    a.omega as f32,
                    a.g1 as f32,
                    a.g2 as f32,
                    a.q as f32,
                    a.albedo.map_or(-1.0, |x| x as f32),
                    a.polar_radius.unwrap_or(a.radius) as f32,
                    diffuse as f32,
                    0.0,
                    0.0,
                ];
            }
        }
        self
    }

    /// The highest its horizon map's horizons rise, as a sine.
    pub fn with_horizon(mut self, horizon: Option<&crate::app::horizon::HorizonMap>) -> Self {
        self.horizon_top = horizon.map_or(1.0, |h| h.top);
        self
    }

    /// The body's near layer and how far into it and how deep a point uses
    /// it, or none.
    pub fn with_near(mut self, near: Option<(usize, crate::Float, crate::Float)>) -> Self {
        (self.near_layer, self.near_inner, self.near_depth) =
            near.map_or((u32::MAX, 0.0, 0.0), |(layer, inner, depth)| (layer as u32, inner as f32, depth as f32));
        self
    }

    /// The longest side of its facets in the scene.
    pub fn with_facet_side(mut self, side: f32) -> Self {
        self.facet_side = side;
        self
    }

    /// The body's scattering law, for `mesh_shadow.wgsl`: `None` is Lambert.
    pub fn with_scattering(mut self, law: Option<&crate::lightcurve::Law>) -> Self {
        (self.law, self.law_params, self.law_params2) = law_words(law);
        self
    }
}

/// A scattering law as the shaders' `law_factor` takes it: `0` Lambert, `1`
/// the mix with `(w, c, 0, 0)`, `2` Hapke with `(w, b, c, b0)` and `(h,
/// theta_bar, k, 0)`.
pub fn law_words(law: Option<&crate::lightcurve::Law>) -> (u32, [f32; 4], [f32; 4]) {
    use crate::lightcurve::Law;
    match law {
        None => (0, [0.0; 4], [0.0; 4]),
        Some(Law::Mix(m)) => (1, [m.w as f32, m.c as f32, 0.0, 0.0], [0.0; 4]),
        Some(Law::Hapke(h)) => (
            2,
            [h.w as f32, h.b as f32, h.c as f32, h.b0 as f32],
            [h.h as f32, h.theta_bar as f32, h.k as f32, 0.0],
        ),
    }
}

pub struct MeshBuffer {
    pub n_vertices: u32,
    pub n_indices: u32,
    pub is_flat: bool,

    // Static: uploaded once in `new`, never re-uploaded -- no script
    // mutates vertex positions/normals/tex at runtime.
    pub geometry_buffer: wgpu::Buffer,
    // Dynamic: some scripts recolor every frame (e.g. a per-facet
    // colormap). Persistent buffer, updated in place via write_buffer
    // rather than reallocated -- see update_attrib_buffer. A storage
    // buffer, one entry per facet (flat) or per vertex (smooth), read by
    // the vertex stage through `attr_bind_group`.
    pub attrib_buffer: wgpu::Buffer,
    pub attr_bind_group: wgpu::BindGroup,
    pub index_buffer: wgpu::Buffer,
    // A flat mesh's shared vertices -- `positions` as loaded -- for the
    // passes that draw depth alone. `geometry_buffer` holds the corners
    // expanded, three per facet, because the shaded pass finds a facet's
    // attributes by `vertex_index / 3`; a depth-only pass has no attributes
    // to find and draws the shared vertices through `index_buffer` instead,
    // which shades 1.6 M vertices per pass on a 3M-facet model rather than
    // 9.4 M corners. `None` for a smooth mesh, whose `geometry_buffer`
    // already is the shared vertices.
    pub shared_positions: Option<wgpu::Buffer>,

    // Dynamic: the body's transform, changes every frame it moves.
    // Persistent buffer, updated in place via write_buffer.
    pub instance_buffer: wgpu::Buffer,

    /// The level-of-detail tree, for a flat mesh of `lod::MIN_FACETS` or
    /// more on a device with immediates and the primitive index, once its
    /// thread has built it (`lod_pending`, `poll_lod`).
    pub lod: Option<LodBuffers>,
    pub lod_pending: Option<std::sync::mpsc::Receiver<(crate::app::lod::Lod, f64, usize)>>,
    /// To bind `facet_of` when the tree comes in.
    attrs_layout: wgpu::BindGroupLayout,
    /// This frame's cut for the camera, set by `Window::update`; `None`
    /// draws the mesh whole.
    pub lod_draw: Option<Vec<[u32; 2]>>,
    /// The nodes of that cut, which its shadow layer fits to.
    pub lod_nodes: Vec<u32>,
    /// This frame's cut for each shadow layer; `None` for a layer draws the
    /// mesh whole into it.
    pub lod_shadow: Vec<Option<Vec<[u32; 2]>>>,
    /// Its horizon map, while the body wants one (`Body::horizon_map`).
    pub horizon: Option<crate::app::horizon::HorizonMap>,
    /// Its shadow layer is empty this frame (`INSTANCE_FLAG_UNSHADOWED`).
    pub unshadowed: bool,
    /// A word bound where a buffer it does not have would be.
    none: wgpu::Buffer,
}

impl MeshBuffer {
    // matrix model
    pub const ATTRIBS: [wgpu::VertexAttribute; 13] = wgpu::vertex_attr_array![
        8  => Float32x4,
        9  => Float32x4,
        10 => Float32x4,
        11 => Float32x4,
        12  => Float32x4,
        13  => Float32x4,
        14 => Float32x4,
        15 => Float32x4,
        16 => Uint32,
        17 => Uint32,
        // The scattering law: its kind, then its numbers. Contiguous, as
        // `InstanceInput` lays them out from byte 136.
        18 => Uint32,
        19 => Float32x4,
        20 => Float32x4,
    ];

    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        attrs_layout: &wgpu::BindGroupLayout,
        mesh: &crate::mesh::Mesh,
        instance: &InstanceInput,
    ) -> Self {
        let n = n_gpu_vertices(mesh);
        // STORAGE so the per-facet shadow query can read exactly the
        // geometry that gets drawn, rather than a second upload that could
        // drift out of sync. Filled a slice at a time; see `UPLOAD_CHUNK`
        // for why not `create_buffer_init`.
        let geometry_buffer = empty_buffer::<GeometryVertex>(
            device,
            n,
            wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
            "mesh geometry",
        );
        upload_chunked(queue, &geometry_buffer, n, |r| extract_geometry(mesh, r));

        let shared_positions = mesh.flat.then(|| {
            let nv = mesh.positions.len();
            let buffer = empty_buffer::<GeometryVertex>(
                device,
                nv,
                wgpu::BufferUsages::VERTEX,
                "mesh shared positions",
            );
            upload_chunked(queue, &buffer, nv, |r| extract_positions(mesh, r));
            buffer
        });

        let na = n_attrs(mesh);
        let attrib_buffer =
            empty_buffer::<MeshAttr>(device, na, wgpu::BufferUsages::STORAGE, "mesh attributes");
        upload_chunked(queue, &attrib_buffer, na, |r| extract_attrs(mesh, r));

        // The level-of-detail tree is built on its own thread, from copies:
        // a 12.9M-facet mesh takes a second or two, which a frame must not
        // wait for. Until it is in, the mesh is drawn whole.
        // Not in the browser, which has no thread to build it on: there a
        // mesh is drawn whole.
        let lod_pending = (cfg!(not(target_arch = "wasm32"))
            && mesh.flat
            && mesh.facets.len() >= crate::app::lod::MIN_FACETS
            && has_immediates(device)
            && has_primitive_index(device))
        .then(|| {
            let positions = mesh.positions.clone();
            let indices = mesh.indices.clone();
            let normals: Vec<crate::Vec3> = mesh.facets.iter().map(|f| f.normal).collect();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let started = web_time::Instant::now();
                let tree = crate::app::lod::Lod::build(&positions, &indices, &normals);
                let _ = tx.send((tree, started.elapsed().as_secs_f64(), normals.len()));
            });
            rx
        });

        let mut buffer = Self::with_vertex_buffers(
            device,
            attrs_layout,
            geometry_buffer,
            attrib_buffer,
            shared_positions,
            n,
            &mesh.indices,
            instance,
            mesh.flat,
            None,
        );
        buffer.lod_pending = lod_pending;
        buffer
    }

    /// Take the level-of-detail tree in if its thread has finished: upload
    /// its geometry and bind the facets its triangles stand for. Called each
    /// frame by `Window::update`; cheap while there is nothing to take.
    pub fn poll_lod(&mut self, device: &wgpu::Device) {
        let Some(rx) = &self.lod_pending else {
            return;
        };
        let (mut tree, secs, facets) = match rx.try_recv() {
            Ok(done) => done,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.lod_pending = None;
                return;
            }
        };
        self.lod_pending = None;
        // The mesh's positions in the tree's order, then the skirts'.
        let vertices: Vec<GeometryVertex> = tree
            .positions
            .iter()
            .chain(&tree.skirt)
            .map(|p| GeometryVertex { pos: *p })
            .collect();
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
            label: Some("mesh lod vertices"),
        });
        drop(vertices);
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            contents: bytemuck::cast_slice(&tree.indices),
            usage: wgpu::BufferUsages::INDEX,
            label: Some("mesh lod indices"),
        });
        let facet_of = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            contents: bytemuck::cast_slice(&tree.facet_of),
            usage: wgpu::BufferUsages::STORAGE,
            label: Some("mesh lod facets"),
        });
        // Never empty: a binding needs a word.
        let tops: &[u32] = if tree.skirt_top.is_empty() { &[0] } else { &tree.skirt_top };
        let skirt_top = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            contents: bytemuck::cast_slice(tops),
            usage: wgpu::BufferUsages::STORAGE,
            label: Some("mesh lod skirt tops"),
        });
        println!(
            "[LOD] {} facets: {} nodes, {} triangles at every level, built in {:.1} s",
            facets,
            tree.nodes.len(),
            tree.facet_of.len(),
            secs
        );
        // On the GPU now; the nodes are all the CPU keeps.
        tree.indices = Vec::new();
        tree.facet_of = Vec::new();
        tree.skirt = Vec::new();
        tree.skirt_top = Vec::new();
        tree.positions = Vec::new();
        self.lod = Some(LodBuffers { tree, vertex_buffer, index_buffer, facet_of, skirt_top });
        self.rebind(device);
    }

    /// Its horizon map's buffer, or a word where it has none.
    pub fn horizon_or_none(&self) -> &wgpu::Buffer {
        self.horizon.as_ref().map_or(&self.none, |h| &h.buffer)
    }

    /// Give it a horizon map, or take it away.
    pub fn set_horizon(&mut self, device: &wgpu::Device, horizon: Option<crate::app::horizon::HorizonMap>) {
        self.horizon = horizon;
        self.rebind(device);
    }

    /// Its attributes' bind group again, for what it has now: the
    /// level-of-detail cut's buffers and the horizon map, or `none` where it
    /// has not.
    fn rebind(&mut self, device: &wgpu::Device) {
        self.attr_bind_group = attr_group(
            device,
            &self.attrs_layout,
            &self.attrib_buffer,
            &self.instance_buffer,
            self.lod.as_ref().map(|l| (&l.facet_of, &l.vertex_buffer, &l.skirt_top)),
            self.horizon.as_ref().map(|h| &h.buffer),
            &self.none,
        );
    }

    /// For a mesh built into the program -- the light cube, the depth pass's
    /// quad -- where staging it whole is a few hundred bytes and no queue is
    /// to hand. Drawn indexed and never shaded, so its attributes are one
    /// default per position. Loaded meshes go through `new`.
    pub fn new_static(
        device: &wgpu::Device,
        attrs_layout: &wgpu::BindGroupLayout,
        positions: &[crate::Vec3],
        indices: &[u32],
        instance: &InstanceInput,
    ) -> Self {
        let geometry: Vec<GeometryVertex> = positions
            .iter()
            .map(|p| GeometryVertex { pos: f32x3(*p) })
            .collect();
        let geometry_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            contents: bytemuck::cast_slice(&geometry),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
            label: Some("mesh geometry"),
        });
        let attrs = vec![
            MeshAttr {
                normal: [0.0; 3],
                value: 0.0,
                color: [1.0; 3],
                color_mode: 0,
            };
            positions.len().max(1)
        ];
        let attrib_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            contents: bytemuck::cast_slice(&attrs),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            label: Some("mesh attributes"),
        });
        Self::with_vertex_buffers(
            device,
            attrs_layout,
            geometry_buffer,
            attrib_buffer,
            None,
            positions.len(),
            indices,
            instance,
            false,
            None,
        )
    }

    fn with_vertex_buffers(
        device: &wgpu::Device,
        attrs_layout: &wgpu::BindGroupLayout,
        geometry_buffer: wgpu::Buffer,
        attrib_buffer: wgpu::Buffer,
        shared_positions: Option<wgpu::Buffer>,
        n_vertices: usize,
        indices: &[u32],
        instance: &InstanceInput,
        is_flat: bool,
        facet_of: Option<&wgpu::Buffer>,
    ) -> Self {
        let none = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mesh attrs (none)"),
            size: 4,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let instance_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            contents: bytemuck::bytes_of(instance),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            label: None,
        });
        let attr_bind_group = attr_group(
            device,
            attrs_layout,
            &attrib_buffer,
            &instance_buffer,
            facet_of.map(|f| (f, &none, &none)),
            None,
            &none,
        );
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            contents: bytemuck::cast_slice(indices),
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::STORAGE,
            label: None,
        });

        Self {
            n_vertices: n_vertices as _,
            n_indices: indices.len() as _,
            is_flat,

            geometry_buffer,
            attrib_buffer,
            attr_bind_group,
            index_buffer,
            shared_positions,

            instance_buffer,

            lod: None,
            lod_pending: None,
            attrs_layout: attrs_layout.clone(),
            lod_draw: None,
            lod_nodes: Vec::new(),
            lod_shadow: Vec::new(),
            horizon: None,
            unshadowed: false,
            none,
        }
    }

    /// Facet count as the compute pass indexes them: a flat mesh is
    /// triangle-major so every 3 vertices are one facet, an indexed one
    /// uses every 3 indices.
    pub fn n_facets(&self) -> u32 {
        if self.is_flat {
            self.n_vertices / 3
        } else {
            self.n_indices / 3
        }
    }

    // pub fn n_indices(&self) -> u32 {
    //     (self.index_buffer.size() / 4) as _
    // }

    /// Re-uploads normal/colour/mode/value, in place (no reallocation). Only
    /// call when they've actually changed -- e.g. a per-facet colormap script
    /// sets Mesh::colors_dirty after mutating `mesh.colors`, and
    /// Window::update checks that flag before calling this, so a
    /// static-coloured mesh never pays this cost after its initial upload in
    /// `new`.
    pub fn update_attrib_buffer(&mut self, queue: &wgpu::Queue, mesh: &crate::mesh::Mesh) {
        let n = n_attrs(mesh);
        upload_chunked(queue, &self.attrib_buffer, n, |r| extract_attrs(mesh, r));
    }

    /// Re-uploads the instance transform in place (no reallocation) --
    /// cheap (64 bytes), safe to call unconditionally every frame a body
    /// might have moved.
    pub fn update_instance_buffer(&mut self, queue: &wgpu::Queue, instance: &InstanceInput) {
        queue.write_buffer(&self.instance_buffer, 0, bytemuck::bytes_of(instance));
    }

    /// Draw it with positions alone -- what the facet-id, hemicube and
    /// light-cube passes want, none of which shade. A flat mesh goes
    /// non-indexed, one vertex per corner, because those passes still name
    /// the facet by `vertex_index / 3`; a pass that wants depth and nothing
    /// else should call `render_depth`.
    pub fn render(&self, pass: &mut wgpu::RenderPass) {
        pass.set_vertex_buffer(0, self.geometry_buffer.slice(..));
        pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
        pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);

        if self.is_flat {
            pass.draw(0..self.n_vertices, 0..1);
        } else {
            pass.draw_indexed(0..self.n_indices, 0, 0..1);
        }
    }

    /// Draw it for its depth alone -- the shadow pass. Same triangles as
    /// `render`, but a flat mesh is drawn indexed over its shared vertices
    /// (`shared_positions`), so the vertex stage runs once per vertex rather
    /// than once per corner. Nothing downstream of a depth-only pass reads
    /// `vertex_index`, which is what makes the indexed draw equivalent.
    pub fn render_depth(&self, pass: &mut wgpu::RenderPass) {
        let Some(shared) = &self.shared_positions else {
            return self.render(pass);
        };
        pass.set_vertex_buffer(0, shared.slice(..));
        pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
        pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.n_indices, 0, 0..1);
    }

    /// Draw it shaded: with the attribute buffer at group `ATTRS_GROUP`,
    /// which only the main pass's pipeline declares, so only the main pass
    /// may call this.
    ///
    /// A flat mesh is drawn indexed over its shared vertices, like
    /// `render_depth`: the fragment stage finds the facet by primitive index
    /// (`mesh_shadow.wgsl`), so the corners need not be expanded. Except
    /// with `corners`, which the wireframe needs -- its barycentrics come
    /// from `vertex_index % 3`, which only a non-indexed draw has -- and
    /// which `Window::update` announces to the shader as
    /// `INSTANCE_FLAG_CORNERS` from the same config.
    ///
    /// With a level-of-detail cut (`lod_draw`), only its ranges, each with
    /// its first triangle in the immediates so the fragment stage finds the
    /// facet in `facet_of`, and the first skirt vertex. `immediates`:
    /// whether the pipeline has them, in which case a whole draw sets them
    /// to zero and no skirt.
    pub fn render_shaded(&self, pass: &mut wgpu::RenderPass, corners: bool, immediates: bool) {
        pass.set_bind_group(ATTRS_GROUP, Some(&self.attr_bind_group), &[]);
        if let (false, Some(lod), Some(ranges)) = (corners, &self.lod, &self.lod_draw) {
            pass.set_vertex_buffer(0, lod.vertex_buffer.slice(..));
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            pass.set_index_buffer(lod.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            for r in ranges {
                pass.set_immediates(0, bytemuck::cast_slice(&[r[0], lod.tree.n_positions]));
                pass.draw_indexed(3 * r[0]..3 * (r[0] + r[1]), 0, 0..1);
            }
            return;
        }
        if immediates {
            pass.set_immediates(0, bytemuck::cast_slice(&[0u32, u32::MAX]));
        }
        if corners {
            self.render(pass);
        } else {
            self.render_depth(pass);
        }
    }

    /// As `render_shaded`, the whole mesh whatever its level of detail: the
    /// photometry's draw (`app::photometry`), every facet as the CPU's disc
    /// integral has it.
    pub fn render_full(&self, pass: &mut wgpu::RenderPass, corners: bool, immediates: bool) {
        pass.set_bind_group(ATTRS_GROUP, Some(&self.attr_bind_group), &[]);
        if immediates {
            pass.set_immediates(0, bytemuck::cast_slice(&[0u32, u32::MAX]));
        }
        if corners {
            self.render(pass);
        } else {
            self.render_depth(pass);
        }
    }

    /// Draw it for depth into shadow layer `layer`: that layer's cut when it
    /// has one (`lod_shadow`), the whole mesh otherwise.
    pub fn render_depth_layer(&self, pass: &mut wgpu::RenderPass, layer: usize) {
        if let (Some(lod), Some(Some(ranges))) = (&self.lod, self.lod_shadow.get(layer)) {
            pass.set_vertex_buffer(0, lod.vertex_buffer.slice(..));
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            pass.set_index_buffer(lod.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            for r in ranges {
                pass.draw_indexed(3 * r[0]..3 * (r[0] + r[1]), 0, 0..1);
            }
            return;
        }
        self.render_depth(pass);
    }

    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<InstanceInput>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRIBS,
        }
    }
}

pub struct Texture {
    pub inner: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    pub layout: Option<wgpu::BindGroupLayout>,
    /// One single-layer view per array layer, for rendering *into* a layer.
    /// `view` is the whole array and is what the main pass samples; a render
    /// pass cannot target an array view, so it needs these. Empty for
    /// non-layered textures.
    pub layer_views: Vec<wgpu::TextureView>,
    /// The shadow array's depth pyramid, bound beside it; `None` for every
    /// other texture.
    pub pyramid: Option<DepthPyramid>,
}

/// The shadow layers' depth pyramid (`shaders/depth_pyramid.wgsl`): mip `m`
/// holds, per block of `4 * 2^m` texels of a layer, the depths nearest and
/// farthest from the Sun in it. With the Sun a disc, the main pass reads it
/// to know in a few loads whether anything near a receiver is far enough in
/// front to cast a penumbra six texels wide -- which nearly nowhere is -- or
/// whether everything within reach is in front, the umbra; only between
/// does it walk the map. A quarter of the map's side at mip 0: 11 MB a layer
/// at 4096.
pub struct DepthPyramid {
    _texture: wgpu::Texture,
    /// Every mip, for the main pass.
    pub view: wgpu::TextureView,
    first: wgpu::ComputePipeline,
    next: wgpu::ComputePipeline,
    /// Per mip, what builds it and its size.
    mips: Vec<(wgpu::BindGroup, [u32; 2])>,
}

impl Texture {
    /// Let the GPU's memory go now, not when the last bind group holding it
    /// does: a shadow array at 16384 is a gigabyte a layer, and its
    /// replacement may only fit without it. Nothing may use it after.
    pub fn destroy(&self) {
        self.inner.destroy();
        if let Some(pyramid) = &self.pyramid {
            pyramid._texture.destroy();
        }
    }
}

impl DepthPyramid {
    /// Over `depth`, the shadow array's view, `side` texels square.
    pub fn new(device: &wgpu::Device, depth: &wgpu::TextureView, side: u32, layers: u32) -> Self {
        let base = side.div_ceil(4).max(1);
        let levels = u32::BITS - base.leading_zeros();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            size: wgpu::Extent3d { width: base, height: base, depth_or_array_layers: layers },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rg32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
            label: Some("shadow depth pyramid"),
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let mip = |m: u32| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                base_mip_level: m,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let module = device.create_shader_module(SHADER_DEPTH_PYRAMID);
        let pipeline = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("shadow depth pyramid"),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let (first, next) = (pipeline("from_depth"), pipeline("from_min"));
        let gather = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow depth pyramid"),
            ..Default::default()
        });
        let mips = (0..levels)
            .map(|m| {
                let target = mip(m);
                let group = if m == 0 {
                    device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("shadow depth pyramid"),
                        layout: &first.get_bind_group_layout(0),
                        entries: &[
                            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(depth) },
                            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&target) },
                            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&gather) },
                        ],
                    })
                } else {
                    device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("shadow depth pyramid"),
                        layout: &next.get_bind_group_layout(0),
                        entries: &[
                            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&target) },
                            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&mip(m - 1)) },
                        ],
                    })
                };
                let n = (base >> m).max(1);
                (group, [n, n])
            })
            .collect();
        Self { _texture: texture, view, first, next, mips }
    }

    /// Build it from the shadow pass's `layers` layers.
    pub fn build(&self, encoder: &mut wgpu::CommandEncoder, layers: u32) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("shadow depth pyramid"),
            timestamp_writes: None,
        });
        for (m, (group, [w, h])) in self.mips.iter().enumerate() {
            pass.set_pipeline(if m == 0 { &self.first } else { &self.next });
            pass.set_bind_group(0, Some(group), &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), layers.max(1));
        }
    }
}

impl Texture {
    pub fn new_image_from_bytes(device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) -> Self {
        let image = image::load_from_memory(bytes).unwrap();
        let rgba = image.to_rgba8();
        let dimensions = image.dimensions();
        let size = wgpu::Extent3d {
            width: dimensions.0,
            height: dimensions.1,
            depth_or_array_layers: 1,
        };

        // Bgra8Unorm to see the exact color you ask
        // Rgba8UnormSrgb to have physically correct lighting
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            // format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            label: None,
        });

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * dimensions.0),
                rows_per_image: Some(dimensions.1),
            },
            size,
        );

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
            label: None,
        });

        Self {
            inner: texture,
            view,
            sampler,
            layout: Some(layout),
            layer_views: vec![],
            pyramid: None,
        }
    }

    pub fn load_image<P: AsRef<std::path::Path>>(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: P,
    ) -> Self {
        Self::new_image_from_bytes(device, queue, &crate::fs::read(path.as_ref()).unwrap())
    }

    /// A layered shadow map: one depth layer per body.
    ///
    /// One shared map has to be fitted to the whole scene, so a small body
    /// beside a large one gets almost no texels -- 6 km Deimos next to
    /// 3,396 km Mars is the case that forced this. A layer each lets every
    /// body's map be aimed at it and sized to it.
    ///
    /// The array view is what the main pass samples; `layer_views` are what
    /// the shadow pass renders into, since a render pass cannot target an
    /// array view.
    pub fn create_depth_texture_shadow_pass(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        layers: u32,
    ) -> Self {
        let layers = layers.max(1);
        let mut texture = Self::create_depth_texture_layered(
            device,
            width,
            height,
            layers,
            wgpu::FilterMode::Linear,
            Some(wgpu::CompareFunction::LessEqual),
        );

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            entries: &[
                // The layers and their pyramid are read by the penumbra
                // pass's walks too, in compute.
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    count: None,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                    },
                    visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                },
                // The comparison: the per-facet query with the Sun a disc
                // takes it in compute, as the image does at `pcf = 0`.
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    count: None,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                },
                // Its depth pyramid, for the Sun as a disc.
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    count: None,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                    },
                    visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                },
            ],
            label: None,
        });
        texture.layout = Some(layout);
        texture.pyramid = Some(DepthPyramid::new(device, &texture.view, width.max(height), layers));

        texture
    }

    pub fn create_depth_texture_shadow_debug(
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> Self {
        let mut texture =
            Self::create_depth_texture(device, width, height, wgpu::FilterMode::Nearest, None);

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    count: None,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    visibility: wgpu::ShaderStages::FRAGMENT,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    count: None,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                    visibility: wgpu::ShaderStages::FRAGMENT,
                },
            ],
            label: None,
        });
        texture.layout = Some(layout);

        texture
    }

    pub fn create_depth_texture_render_debug(
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> Self {
        let mut texture =
            Self::create_depth_texture(device, width, height, wgpu::FilterMode::Nearest, None);

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    count: None,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    visibility: wgpu::ShaderStages::FRAGMENT,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    count: None,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                    visibility: wgpu::ShaderStages::FRAGMENT,
                },
            ],
            label: None,
        });
        texture.layout = Some(layout);

        texture
    }

    /// As `create_depth_texture`, with `layers` array layers, an array view
    /// for sampling and one single-layer view per layer for rendering into.
    pub fn create_depth_texture_layered(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        layers: u32,
        mag_min_filter: wgpu::FilterMode,
        compare: Option<wgpu::CompareFunction>,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            label: Some("shadow array"),
        });

        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });

        let layer_views = (0..layers)
            .map(|i| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: i,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: mag_min_filter,
            min_filter: mag_min_filter,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            compare,
            lod_min_clamp: 0.0,
            lod_max_clamp: 100.0,
            ..Default::default()
        });

        Self {
            inner: texture,
            view,
            sampler,
            layout: None,
            layer_views,
            pyramid: None,
        }
    }

    pub fn create_depth_texture(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        mag_min_filter: wgpu::FilterMode,
        compare: Option<wgpu::CompareFunction>,
    ) -> Self {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            label: None,
        });

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: mag_min_filter,
            min_filter: mag_min_filter,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            compare,
            lod_min_clamp: 0.0,
            lod_max_clamp: 100.0,
            ..Default::default()
        });

        Self {
            inner: texture,
            view,
            sampler,
            layout: None,
            layer_views: vec![],
            pyramid: None,
        }
    }

    pub fn bind_group(&self, device: &wgpu::Device) -> Option<wgpu::BindGroup> {
        self.layout.as_ref().map(|layout| {
            let mut entries = vec![
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ];
            if let Some(pyramid) = &self.pyramid {
                entries.push(wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&pyramid.view),
                });
            }
            device.create_bind_group(&wgpu::BindGroupDescriptor { layout, entries: &entries, label: None })
        })
    }
}

pub fn color_vec3(c: &wgpu::Color) -> Vec3 {
    Vec3::new(c.r as _, c.g as _, c.b as _)
}

pub fn linear_to_srgb_u8(x: u8) -> u8 {
    let f = (x as f32) / 255.0;
    let srgb = f.powf(1.0 / 2.2);
    (srgb * 255.0).min(255.0) as u8
}

struct PooledBuffer {
    buffer: wgpu::Buffer,
    size: wgpu::BufferAddress,
}

struct InFlightExport {
    buffer: wgpu::Buffer,
    buffer_size: wgpu::BufferAddress,
    ready: std::sync::Arc<std::sync::atomic::AtomicBool>,
    padded_bytes_per_row: u32,
    unpadded_bytes_per_row: u32,
    width: u32,
    height: u32,
    bgra_swap: bool,
    path: std::path::PathBuf,
}

struct SaveJob {
    buffer: wgpu::Buffer,
    buffer_size: wgpu::BufferAddress,
    pool_tx: std::sync::mpsc::Sender<PooledBuffer>,
    padded_bytes_per_row: u32,
    unpadded_bytes_per_row: u32,
    width: u32,
    height: u32,
    bgra_swap: bool,
    path: std::path::PathBuf,
}

/// Unpads rows, fixes channel order, PNG-encodes and writes one already-
/// mapped frame, then returns its buffer to the pool. Shared by the async
/// worker pool and the synchronous export path so both produce byte-for-
/// byte identical files.
fn save_job(job: SaveJob) {
    let data = job.buffer.slice(..).get_mapped_range().unwrap();

    let mut pixels = vec![0u8; (job.width * job.height * 4) as usize];

    for y in 0..job.height as usize {
        let src_offset = y * job.padded_bytes_per_row as usize;
        let dst_offset = y * job.unpadded_bytes_per_row as usize;
        pixels[dst_offset..dst_offset + job.unpadded_bytes_per_row as usize]
            .copy_from_slice(&data[src_offset..src_offset + job.unpadded_bytes_per_row as usize]);
    }

    if job.bgra_swap {
        for i in (0..pixels.len()).step_by(4) {
            pixels.swap(i, i + 2);
        }
    }

    drop(data);
    job.buffer.unmap();

    if let Some(img) = ImageBuffer::<Rgba<u8>, _>::from_raw(job.width, job.height, pixels) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(e) = img.save(&job.path) {
            eprintln!("[EXPORT] failed to save {:?}: {e}", job.path);
        }
        #[cfg(target_arch = "wasm32")]
        page_save(&img, &job.path);
    }

    let _ = job.pool_tx.send(PooledBuffer {
        buffer: job.buffer,
        size: job.buffer_size,
    });
}

/// In a page, a frame's PNG into the visitor's folder (`app::PageFolder`),
/// not kept in the page's memory; encoded fast, the page's one thread
/// drawing the frames too. The pixels are the desktop's, the bytes the
/// compression's.
#[cfg(target_arch = "wasm32")]
fn page_save(img: &ImageBuffer<Rgba<u8>, Vec<u8>>, path: &std::path::Path) {
    use image::ImageEncoder;
    let mut png = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        &mut png,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Adaptive,
    );
    if let Err(e) = encoder.write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgba8) {
        eprintln!("[EXPORT] failed to encode {path:?}: {e}");
        return;
    }
    if let Some(folder) = crate::app::page_folder() {
        folder.write(&page_path(path), &png);
    }
}

/// `path` as a page's files name it, from its root (`kalast::fs`).
#[cfg(target_arch = "wasm32")]
fn page_path(path: &std::path::Path) -> String {
    let names: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    names.join("/")
}

/// Exports render-target frames to PNG (`{export_dir}/000000.png`) without
/// blocking the render loop.
///
/// The old `export_frame` free function did a full GPU pipeline stall
/// every call (`device.poll(PollType::Wait { timeout: None })`) followed by
/// synchronous PNG encoding + disk I/O on the render thread -- ~25x slower
/// than rendering with export disabled. This spreads the GPU->CPU copy
/// across frames (drained non-blockingly by `poll`) and moves the
/// encode/write work to a background thread, so `export_frame` only ever
/// costs a buffer copy + a cheap ownership handoff on the render thread.
pub struct FrameExporter {
    export_dir: std::path::PathBuf,
    /// The directory exists: made at the first frame written, not when the
    /// exporter is, which is every window -- an empty `out/frames` turned up
    /// beside every script run from its own folder, whether it exported
    /// anything or not, and a path typed into the panel made a directory at
    /// each keystroke.
    dir_made: bool,
    in_flight: Vec<InFlightExport>,
    pool_tx: std::sync::mpsc::Sender<PooledBuffer>,
    pool_rx: std::sync::mpsc::Receiver<PooledBuffer>,
    // Option so `finish` can drop the sender to let the workers' receive
    // loop end, while still holding the rest of `self` (e.g. to log).
    save_tx: Option<std::sync::mpsc::Sender<SaveJob>>,
    save_workers: Vec<std::thread::JoinHandle<()>>,
    // Queued-or-encoding job count, for finish()'s progress message.
    pending: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    next_index: usize,
    // When set, export_frame blocks until the frame is on disk instead of
    // queueing it -- see Config::export_sync.
    sync: bool,
    // Max frames outstanding before export_frame blocks; 0 = unbounded.
    // See Config::export_max_queued.
    max_queued: usize,
    /// In a page, said once: its frames go to a folder of the visitor's,
    /// and none is open.
    #[cfg(target_arch = "wasm32")]
    told: bool,
}

impl FrameExporter {
    /// `export_dir` is where frames get written, as
    /// "{export_dir}/{N:06}.png". The resume scan below parses the stem as a
    /// number, which accepts both the padded form and the unpadded names
    /// earlier runs wrote, so an existing directory still resumes correctly.
    /// Give test/dev instances their own directory (e.g. a scratch path)
    /// distinct from a real run's -- two FrameExporters writing into the
    /// same directory concurrently will race on both the initial index
    /// scan and any cleanup (`rm -rf` of one process's directory can
    /// delete files a concurrently-running process just wrote).
    ///
    /// `sync` trades throughput for bounded memory -- see `Config::export_sync`.
    /// The worker pool is still spawned when set, so the mode is only read
    /// per-export and the two paths share all their machinery.
    ///
    /// `max_queued` bounds the async path's backlog -- see
    /// `Config::export_max_queued`. Ignored when `sync` is set, which already
    /// bounds the backlog to nothing.
    pub fn new(export_dir: impl Into<std::path::PathBuf>, sync: bool, max_queued: usize) -> Self {
        let export_dir = export_dir.into();

        // Resume numbering after files already in export_dir (matches the
        // old behavior of never overwriting a previous run's frames),
        // scanned once here instead of on every export.
        let mut next_index = 0usize;
        if let Ok(entries) = std::fs::read_dir(&export_dir) {
            for entry in entries.flatten() {
                if let Some(stem) = entry.path().file_stem().and_then(|s| s.to_str()) {
                    if let Ok(n) = stem.parse::<usize>() {
                        next_index = next_index.max(n + 1);
                    }
                }
            }
        }

        let (pool_tx, pool_rx) = std::sync::mpsc::channel::<PooledBuffer>();
        let (save_tx, save_rx) = std::sync::mpsc::channel::<SaveJob>();
        let pending = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));

        // Pool of worker threads sharing one receiver: each reads a
        // (already-mapped) buffer, unpads rows, swaps channels if needed,
        // PNG-encodes and writes to disk -- all off the render thread, and
        // in parallel with each other, since encode+write for one frame was
        // otherwise the throughput ceiling for the whole pipeline. The
        // buffer is unmapped and handed back through pool_tx once done, for
        // reuse by future exports.
        let save_rx = std::sync::Arc::new(std::sync::Mutex::new(save_rx));
        // None in the browser, which has no threads to start nor a disk to
        // write to: `export_frame` exports nothing there.
        let n_workers = if cfg!(target_arch = "wasm32") {
            0
        } else {
            std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8)
        };

        let save_workers = (0..n_workers)
            .map(|_| {
                let save_rx = save_rx.clone();
                let pending = pending.clone();

                std::thread::spawn(move || {
                    loop {
                        // Only hold the lock long enough to pop a job, so
                        // workers don't serialize on each other while
                        // encoding/writing.
                        let job = {
                            let rx = save_rx.lock().unwrap();
                            rx.recv()
                        };
                        let Ok(job) = job else { break };

                        save_job(job);

                        pending.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                    }
                })
            })
            .collect();

        Self {
            export_dir,
            dir_made: false,
            in_flight: Vec::new(),
            pool_tx,
            pool_rx,
            save_tx: Some(save_tx),
            save_workers,
            pending,
            next_index,
            sync,
            max_queued,
            #[cfg(target_arch = "wasm32")]
            told: false,
        }
    }

    /// Moves any in_flight entries whose GPU->CPU copy has completed onto
    /// the save queue. Returns false if there's no sender left to send to
    /// (i.e. `finish` already ran).
    fn drain_ready(&mut self) -> bool {
        let Some(save_tx) = self.save_tx.as_ref() else {
            return false;
        };

        let mut ii = 0;
        while ii < self.in_flight.len() {
            if self.in_flight[ii]
                .ready
                .load(std::sync::atomic::Ordering::Acquire)
            {
                let job = self.in_flight.remove(ii);
                let job = SaveJob {
                    buffer: job.buffer,
                    buffer_size: job.buffer_size,
                    pool_tx: self.pool_tx.clone(),
                    padded_bytes_per_row: job.padded_bytes_per_row,
                    unpadded_bytes_per_row: job.unpadded_bytes_per_row,
                    width: job.width,
                    height: job.height,
                    bgra_swap: job.bgra_swap,
                    path: job.path,
                };
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let _ = save_tx.send(job);
                    self.pending
                        .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                }
                // A page has no threads to hand it to: saved now.
                #[cfg(target_arch = "wasm32")]
                {
                    let _ = save_tx;
                    save_job(job);
                }
            } else {
                ii += 1;
            }
        }
        true
    }

    /// Non-blocking: drains any GPU->CPU copies that have completed since
    /// the last call and hands them off to the save worker pool. Call once
    /// per frame regardless of whether an export was requested this frame,
    /// so in-flight exports from previous frames keep progressing.
    pub fn poll(&mut self, device: &wgpu::Device) {
        device.poll(wgpu::PollType::Poll).unwrap();
        self.drain_ready();
    }

    /// Blocks until every queued export has been saved to disk: first
    /// force-completes any GPU->CPU copies still pending (blocking, since
    /// this is only meant to be called once, at shutdown), then drops the
    /// job sender (so each worker's receive loop ends once the queue is
    /// drained) and joins all workers. Call this before the app actually
    /// exits (e.g. on window close), otherwise any export still queued,
    /// in-flight, or mid-encode when the process dies is silently lost --
    /// the OS kills the worker threads along with it, there is nothing to
    /// resume.
    pub fn finish(&mut self, device: &wgpu::Device) {
        while !self.in_flight.is_empty() {
            device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                })
                .unwrap();
            self.drain_ready();
        }

        let n = self.pending.load(std::sync::atomic::Ordering::Acquire);
        if n > 0 {
            println!("[EXPORT] waiting for {n} pending frame export(s) to finish saving...");
        }

        self.save_tx.take();
        for handle in self.save_workers.drain(..) {
            let _ = handle.join();
        }
    }

    /// Queues a non-blocking export of `texture`. The GPU->CPU copy
    /// completes over the following frames (drained by `poll`), and PNG
    /// encoding + the disk write happen on a background thread -- this
    /// call never blocks the render loop.
    pub fn export_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
    ) {
        // In a page, which has no disk, into a folder of the visitor's
        // (`app::PageFolder`); with none open, the frames have nowhere to go.
        #[cfg(target_arch = "wasm32")]
        if !crate::app::page_folder().is_some_and(|f| f.connected().is_some()) {
            if !self.told {
                println!(
                    "[EXPORT] a page writes its frames into a folder of yours: open one in the files tab \
                     (Chrome, Edge)"
                );
                self.told = true;
            }
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.save_workers.is_empty() {
            return;
        }
        let bytes_per_pixel = 4;
        let unpadded_bytes_per_row = bytes_per_pixel * width;
        let padding = (256 - unpadded_bytes_per_row % 256) % 256;
        let padded_bytes_per_row = unpadded_bytes_per_row + padding;
        let buffer_size = (padded_bytes_per_row * height) as wgpu::BufferAddress;

        // Reuse a pooled buffer of the right size if one's available
        // (stale sizes, e.g. after a resize, are just dropped), else
        // allocate a new one.
        let buffer = loop {
            match self.pool_rx.try_recv() {
                Ok(pooled) if pooled.size == buffer_size => break pooled.buffer,
                Ok(_) => continue,
                Err(_) => {
                    break device.create_buffer(&wgpu::BufferDescriptor {
                        size: buffer_size,
                        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                        mapped_at_creation: false,
                        label: None,
                    });
                }
            }
        };

        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        queue.submit(Some(encoder.finish()));

        let bgra_swap = matches!(
            texture.format(),
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );

        let ready = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ready_cb = ready.clone();

        // Cheap: just flips a flag, invoked from within device.poll() on
        // the render thread once the copy is done. No I/O, no encoding.
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                if result.is_ok() {
                    ready_cb.store(true, std::sync::atomic::Ordering::Release);
                }
            });

        // Zero-padded so the filenames sort the same way lexicographically
        // as numerically. Unpadded names ("9.png", "10.png") scramble in any
        // file browser, image viewer or shell glob -- 0, 1, 10, 100, ..., 11,
        // 110 -- which silently reorders a frame sequence. That once made a
        // 13-hour eclipse movie appear to contain fourteen separate eclipses
        // instead of two, and looked convincingly like a rendering bug.
        //
        // Six digits also matches ffmpeg's "%06d" input pattern directly.
        if !self.dir_made {
            #[cfg(not(target_arch = "wasm32"))]
            std::fs::create_dir_all(&self.export_dir).unwrap();
            // In a page, numbered after the frames already in the folder, as
            // `new` numbers them after the disk's -- read here, the folder
            // being open by the first frame and maybe not before.
            #[cfg(target_arch = "wasm32")]
            if let Some(folder) = crate::app::page_folder() {
                for name in folder.names(&page_path(&self.export_dir)) {
                    let stem = std::path::Path::new(&name).file_stem().and_then(|s| s.to_str()).map(str::to_string);
                    if let Some(n) = stem.and_then(|s| s.parse::<usize>().ok()) {
                        self.next_index = self.next_index.max(n + 1);
                    }
                }
            }
            self.dir_made = true;
        }
        let path = self
            .export_dir
            .join(format!("{:06}.png", self.next_index));
        self.next_index += 1;

        self.in_flight.push(InFlightExport {
            buffer,
            buffer_size,
            ready,
            padded_bytes_per_row,
            unpadded_bytes_per_row,
            width,
            height,
            bgra_swap,
            path,
        });

        // A page cannot wait on the GPU: its frames are saved as their
        // copies come back, a frame or more later (`poll`).
        if cfg!(target_arch = "wasm32") {
            return;
        }
        if self.sync {
            self.save_last_blocking(device);
        } else {
            self.apply_backpressure(device);
        }
    }

    /// Number of frames exported but not yet on disk: copies still running on
    /// the GPU, plus jobs queued for or being encoded by the worker pool.
    fn outstanding(&self) -> usize {
        self.in_flight.len() + self.pending.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Blocks the render loop while more than `max_queued` frames are
    /// outstanding, so export memory stays bounded.
    ///
    /// Without this the queue is unbounded: whenever the render loop is
    /// faster than the encoders -- which it is by ~100x on a fast GPU -- the
    /// backlog grows until the process dies, and every frame still queued at
    /// that point is lost. Blocking here trades the (fictitious) uncapped
    /// frame rate for one that reflects what actually reaches disk.
    ///
    /// `Wait` rather than `Poll` so a blocked render thread isn't spinning:
    /// `drain_ready` can only make progress once copies actually complete.
    fn apply_backpressure(&mut self, device: &wgpu::Device) {
        if self.max_queued == 0 {
            return;
        }

        while self.outstanding() > self.max_queued {
            // If the copies are all done and the workers are the bottleneck,
            // there is nothing for the device to wait on -- yield instead of
            // burning the core.
            if self.in_flight.is_empty() {
                std::thread::yield_now();
            } else {
                device
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: None,
                    })
                    .unwrap();
            }

            if !self.drain_ready() {
                return;
            }
        }
    }

    /// Force-completes the copy just queued by `export_frame` and saves it
    /// on the calling (render) thread, so no more than one frame's buffer
    /// is ever alive. This is the whole cost of `Config::export_sync`: a
    /// full GPU stall plus PNG encode and disk write inline, per frame.
    ///
    /// Encoding here rather than handing off to the worker pool is
    /// deliberate -- a handoff plus a wait would pay the same stall and
    /// still need the render thread parked until the workers drained.
    fn save_last_blocking(&mut self, device: &wgpu::Device) {
        while !self
            .in_flight
            .last()
            .is_some_and(|f| f.ready.load(std::sync::atomic::Ordering::Acquire))
        {
            if self.in_flight.is_empty() {
                return;
            }

            device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                })
                .unwrap();
        }

        let job = self.in_flight.pop().unwrap();
        save_job(SaveJob {
            buffer: job.buffer,
            buffer_size: job.buffer_size,
            pool_tx: self.pool_tx.clone(),
            padded_bytes_per_row: job.padded_bytes_per_row,
            unpadded_bytes_per_row: job.unpadded_bytes_per_row,
            width: job.width,
            height: job.height,
            bgra_swap: job.bgra_swap,
            path: job.path,
        });
    }
}

impl Drop for FrameExporter {
    /// Safety net for shutdown paths that don't call `finish` explicitly.
    /// Unlike `finish`, this has no `&wgpu::Device` to force-complete any
    /// still-in_flight copies, so those are abandoned -- call `finish`
    /// explicitly (e.g. in App::exit) to guarantee nothing queued is lost.
    fn drop(&mut self) {
        self.save_tx.take();
        for handle in self.save_workers.drain(..) {
            let _ = handle.join();
        }
    }
}
