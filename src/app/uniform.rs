// What the GPU reads: single precision, whatever the engine's `Float` is.
use glam::{Mat4, Vec3};

#[repr(C)]
#[derive(Debug, Copy, Clone, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Globals {
    // Unused since the flat colour mode went, 12 October: kept so every
    // shader's copy of `Globals` still binds.
    pub color: Vec3,

    // Control fragment color (`ColorMode::code`)
    // - 0: vertex/instance color + lighting + shadow
    // - 1: vertex/instance color, no lighting, show raw color
    // - else: default to 0
    // Shadows off is no layer and no rays (`shadows.method = "none"`).
    pub color_mode: u32,

    // 0: convert srgb to linear to show raw color
    // 1: use srgb
    pub srgb_mode: u32,
    pub gamma: f32,

    pub ambient_strength: f32,
    pub light_cube_scale: f32,

    pub shadow_resolution: u32,
    pub shadow_bias_scale: f32,
    pub shadow_bias_minimum: f32,
    pub shadow_normal_offset_scale: f32,
    pub shadow_pcf: u32,

    pub extra: u32,

    // 0: shaded mesh only
    // 1: wireframe only
    // 2: wireframe over the shaded mesh
    pub wireframe_mode: u32,
    // Half-width in pixels (screen space).
    pub wireframe_width: f32,

    // Must start on a 16-byte boundary (WGSL vec3 alignment), which the four
    // u32/f32 rows above land on exactly. Keep new scalars ahead of it.
    pub wireframe_color: Vec3,

    /// Fade the wireframe out as facets stop being resolvable. `0` off.
    ///
    /// Sitting in what was `value_mode`'s slot, which had been kept as
    /// padding since that field was removed -- so the uniform layout is
    /// unchanged and no shader's copy of this struct shifts under it. That is
    /// the failure this struct's own comments record twice.
    pub wireframe_fade: u32,
    /// Range the colormap spans. Values outside are clamped, not wrapped, so
    /// an outlier saturates rather than aliasing to the far end of the scale.
    pub value_min: f32,
    pub value_max: f32,

    /// `wireframe.antialias`: `1` blends the wire's edges in over a pixel,
    /// `0` cuts them. In what was padding, so nothing before it moves.
    pub wireframe_antialias: u32,
    /// `axes.antialias`, the same for the axes' strips.
    pub axes_antialias: u32,
    /// The image's size in pixels, which the axes' strips are widened in.
    /// Appended: a shader declaring the struct without it still binds.
    pub image_size: [f32; 2],
    // WGSL rounds the struct up to a multiple of 16: 104 bytes to 112.
    pub _padding: [u32; 2],
    /// The camera in the world, for the direction a fragment is seen from,
    /// which every scattering law but Lambert's needs. Appended at 112, where
    /// WGSL puts a `vec3` after the padding, so a shader declaring the struct
    /// without it still binds.
    pub camera_pos: [f32; 3],
    /// A reference image's sample, plus one (`reference`); 0 otherwise: where
    /// `_padding2` was, so every shader's copy still binds.
    pub ray_frame: u32,
    /// Toward the camera along its axis: the direction every point is seen
    /// from when `orthographic` -- an observer far off, each pixel's ray
    /// parallel to the others, where toward `camera_pos` tilted across a
    /// body as the camera's distance made it. Appended at 128.
    pub view_axis: [f32; 3],
    /// 1 for an orthographic camera.
    pub orthographic: u32,
}

#[repr(C)]
#[derive(Debug, Copy, Clone, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct View {
    pub camera: Camera,
    pub light: Light,
}

#[repr(C)]
#[derive(Debug, Copy, Clone, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Camera {
    pub view_proj: Mat4,
}

/// Most shadow maps the renderer will fit at once, one per body.
///
/// Fixed because it sizes a uniform array, and a uniform cannot be resized
/// per frame. Scenes with more bodies than this fall back to sharing the last
/// layer, which is degraded rather than wrong.
pub const MAX_SHADOW_LAYERS: usize = 8;

#[repr(C)]
#[derive(Debug, Copy, Clone, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Light {
    /// The layer currently being rendered *into*. Rewritten before each
    /// shadow pass, and read by `shadow.wgsl`, which draws one layer at a
    /// time and so needs a single matrix rather than the array.
    pub view_proj: Mat4,

    /// One matrix per body, for sampling in the main pass. Each is aimed at
    /// its own body and sized to it -- that is the resolution win -- while
    /// reaching far enough along the sunlight direction to contain whatever
    /// else lies between the Sun and that body, so mutual shadowing survives.
    pub view_proj_layers: [Mat4; MAX_SHADOW_LAYERS],

    /// Per layer: `(normal_offset_scale, bias_scale, bias_minimum, unused)`.
    ///
    /// The bias has to be per layer for the same reason the matrices do. Each
    /// layer covers a different world extent at the same texel count, so one
    /// texel is a different distance in each, and a single shared bias would
    /// be right for at most one body -- too small on the coarse layers (acne)
    /// and too large on the fine ones (detached shadows). Resolved on the CPU
    /// so a user-pinned value still wins, exactly as before.
    pub layer_bias: [glam::Vec4; MAX_SHADOW_LAYERS],

    pub pos: Vec3,
    /// How many of `view_proj_layers` are valid this frame.
    pub n_layers: u32,

    pub color: Vec3,
    /// The Sun's radius, 0 for a point (`Light::disc_radius` in the config);
    /// in the padding after `color`, so every shader's copy of this struct
    /// still binds.
    pub sun_radius: f32,
    /// How many of `air` hold an atmosphere, the bodies' first two: such a
    /// body's shadow on another is its ellipsoid's and its dust's
    /// (`mesh_shadow.wgsl`, `through_air`). Last, with `air`, which the
    /// shaders that do not read them leave out.
    pub air_count: u32,
    /// 1 when those bodies cast into no other body's layer, so their solid
    /// shadow is the ellipsoid's too; 0 with one layer for the scene, which
    /// holds them, and leaves the dust alone to `through_air`.
    pub air_solid: u32,
    /// 1 when the penumbra pass runs this frame (`pass::penumbra`), so the
    /// main pass reads what it found.
    pub penumbra: u32,
    /// Bit `i`: layer `i`'s body and the other bodies cast into slices of
    /// their own, the others' after the layers in order (`Window::update`,
    /// `others_slice` in `mesh_shadow.wgsl`).
    pub apart: u32,
    /// Per atmosphere, three rows: the body's centre and equatorial radius;
    /// its z axis and polar radius; the dust's optical depth at that
    /// ellipsoid and its scale height -- world units.
    pub air: [[f32; 4]; 3 * MAX_AIR],
    /// 1 when each layer has a second depth layer, the nearest surface
    /// behind its first (`shadow::Pass::peel`), after the others' slices in
    /// layer order. With the Sun a disc.
    pub peeled: u32,
    /// 1 when the disc's rays are traced only where the maps see a penumbra
    /// can be, one ray elsewhere (`shadows.ray_guide`); where the cascades'
    /// count was, so the struct keeps its size.
    pub ray_guide: u32,
    /// With `shadows.method` "rays" on a device that traces them, the rays each pixel
    /// traces across the Sun's disc (1 for a point), in place of the shadow
    /// maps' lookups (`raytrace`); 0, the maps. Where `_peel_pad` was, so
    /// the struct's size and every shader's copy are as before.
    pub rays: u32,
    /// The rays tried first (`shadows.ray_probe`).
    pub ray_probe: u32,
    /// The points of a pixel its rays start from (`shadows.ray_points`), 1
    /// its centre. After `ray_probe`, so the shaders that do not read it
    /// keep their shorter copies of the struct.
    pub ray_points: u32,
    pub _ray_pad: [u32; 3],
}

/// Atmospheres whose shadows other bodies see: Mars's is the one there is.
pub const MAX_AIR: usize = 2;

/// Number of entries in the colour lookup table.
///
/// 256 is what matplotlib hands out by default, so a colormap passed straight
/// from Python needs no resampling.
pub const COLORMAP_SIZE: usize = 256;

/// The colour lookup table, as a uniform rather than a texture.
///
/// A uniform because the colorbar has to read the *same* table: a texture
/// would need a sampler in a second pipeline and two chances to bind the wrong
/// one, and 4 KB sits comfortably inside the 64 KB uniform limit.
#[repr(C)]
#[derive(Debug, Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Colormap {
    /// `rgb` in xyz; `w` unused, present because uniform arrays are stride-16.
    pub lut: [glam::Vec4; COLORMAP_SIZE],
}

impl Default for Colormap {
    fn default() -> Self {
        // Greyscale, so a mesh with values but no colormap set still reads as
        // data rather than as a single flat colour.
        let mut lut = [glam::Vec4::ZERO; COLORMAP_SIZE];
        for (i, e) in lut.iter_mut().enumerate() {
            let t = i as f32 / (COLORMAP_SIZE - 1) as f32;
            *e = glam::Vec4::new(t, t, t, 1.0);
        }
        Self { lut }
    }
}

/// Placement and mode for the colour scale.
#[repr(C)]
#[derive(Debug, Copy, Clone, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Bar {
    /// NDC rectangle: `xy` min corner, `zw` size.
    pub rect: [f32; 4],
    pub vertical: u32,
    pub source: u32,
    pub _pad: [u32; 2],
}

/// Which shadow layer a pass is drawing into, selected by dynamic offset.
///
/// The shadow pass used to be told this by rewriting `Light::view_proj`
/// between passes -- which forced one *submit* per layer, since a queue write
/// is ordered against submits and not against command recording, and every
/// layer recorded into one encoder would have drawn with the last matrix
/// written. All the matrices are already uploaded in `view_proj_layers`, so
/// the only thing that varies per pass is an index; handing that over as a
/// dynamic offset lets every layer share one encoder and one submit.
///
/// A dynamic offset rather than an immediate (push constant) because it needs
/// no device feature and behaves the same on every backend.
pub struct LayerSelect {
    pub buffer: wgpu::Buffer,
    pub layout: wgpu::BindGroupLayout,
    pub bind_group: wgpu::BindGroup,
    /// Stride between entries: the device's minimum uniform offset alignment,
    /// 256 bytes on Metal. A dynamic offset must be a multiple of it.
    pub stride: u32,
}

impl LayerSelect {
    pub fn new(device: &wgpu::Device) -> Self {
        // 16 bytes of payload, because a uniform binding's size must be a
        // multiple of 16; the other 12 are padding the shader declares.
        const ENTRY: u64 = 16;
        let stride = device
            .limits()
            .min_uniform_buffer_offset_alignment
            .max(ENTRY as u32);

        let mut contents = vec![0u8; stride as usize * MAX_SHADOW_LAYERS];
        for i in 0..MAX_SHADOW_LAYERS {
            contents[i * stride as usize..][..4].copy_from_slice(&(i as u32).to_ne_bytes());
        }

        let buffer = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("shadow layer index"),
                contents: &contents,
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow layer index"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: std::num::NonZeroU64::new(ENTRY),
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow layer index"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buffer,
                    offset: 0,
                    size: std::num::NonZeroU64::new(ENTRY),
                }),
            }],
        });

        Self {
            buffer,
            layout,
            bind_group,
            stride,
        }
    }
}

/// The frame's group, group 0 of the shaded pipelines: the globals, the view,
/// the colour table and the colour bar, at bindings 0 to 3. One group rather
/// than four, which a browser's WebGPU would not take -- it allows a pipeline
/// four groups in all. Each buffer keeps its own group too, for the passes
/// that bind it alone (`Bindings::for_shadow`).
pub fn frame_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        // Compute too: the penumbra pass's walks read the globals.
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("frame"),
        entries: &[entry(0), entry(1), entry(2), entry(3)],
    })
}

pub struct Uniforms {
    pub globals: super::gpu::UniformBuffer<Globals>,
    pub view: super::gpu::UniformBuffer<View>,
    pub colormap: super::gpu::UniformBuffer<Colormap>,
    pub bar: super::gpu::UniformBuffer<Bar>,
    pub shadow: super::gpu::Texture,
    pub layer_select: LayerSelect,
    /// `frame_layout`'s.
    pub frame: wgpu::BindGroupLayout,
    /// The per-mesh attribute buffer's layout, held here so the pipeline that
    /// declares it and the meshes that fill it cannot drift apart.
    pub mesh_attrs: wgpu::BindGroupLayout,
    // pub textures: Vec<super::gpu::Texture>,
}

impl Uniforms {
    /// The frame's group and the shadow layers'.
    pub fn layouts_all(&self) -> Vec<Option<&wgpu::BindGroupLayout>> {
        vec![Some(&self.frame), Some(&self.shadow.layout.as_ref().unwrap())]
    }

    /// `layouts_all` plus the per-mesh attributes at `ATTRS_GROUP`. Only the
    /// main pass takes this: every group a pipeline declares must be bound
    /// before a draw, and the light cube, axes and colour bar share
    /// `layouts_all` while carrying no attributes of their own.
    pub fn layouts_shaded(&self) -> Vec<Option<&wgpu::BindGroupLayout>> {
        let mut layouts = self.layouts_all();
        layouts.push(Some(&self.mesh_attrs));
        layouts
    }

    pub fn layouts_for_shadow(&self) -> Vec<Option<&wgpu::BindGroupLayout>> {
        vec![
            Some(&self.globals.layout),
            Some(&self.view.layout),
            Some(&self.layer_select.layout),
        ]
    }

    pub fn bindings(&self, device: &wgpu::Device) -> super::pass::Bindings {
        super::pass::Bindings {
            frame: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("frame"),
                layout: &self.frame,
                entries: &[&self.globals.buffer, &self.view.buffer, &self.colormap.buffer, &self.bar.buffer]
                    .iter()
                    .enumerate()
                    .map(|(i, buffer)| wgpu::BindGroupEntry { binding: i as u32, resource: buffer.as_entire_binding() })
                    .collect::<Vec<_>>(),
            }),
            globals: self.globals.bind_group(device),
            view: self.view.bind_group(device),
            shadow: self.shadow.bind_group(device).unwrap(),
            shadow_layer: self.layer_select.bind_group.clone(),
            layer_stride: self.layer_select.stride,
            rays: None,
            // textures: self.textures[0].bind_group(device).unwrap(),
        }
    }
}
