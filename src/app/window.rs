use std::sync::Arc;

use crate::{Float, Mat4, Precision, Vec3};

/// The light's projection, and deliberately **not** reversed-Z while the
/// camera's is.
///
/// It is orthographic, so its depth is linear in view-space z and precision is
/// already uniform across the range -- reversing gains it nothing. What it
/// would cost is real: the biases in `mesh_shadow.wgsl` are calibrated against
/// this sense (`notes/2026-09-08_shadow_bias/`), and the per-facet query
/// (`cs_facets`) reads the maps the same way to feed the thermophysical model.
/// See `gpu::SHADOW_COMPARE`.
pub fn light_view_proj(
    pos: Vec3,
    target: Vec3,
    up: Vec3,
    side: Float,
    znear: Float,
    zfar: Float,
) -> Mat4 {
    let dir = (target - pos).normalize();
    let view = Mat4::look_to_rh(pos, dir, up);
    let proj = Mat4::orthographic_rh(-side, side, -side, side, znear, zfar);

    proj * view
}

/// A traced frame drawn in bands (`Window::render`): the next band and how
/// many there are, the HUDs to draw once they are, whether the annotations
/// wait for an export, and the band in flight -- when it was sent and when
/// the GPU finished it, set by the queue's callback.
struct Banded {
    next: u32,
    total: u32,
    huds: Vec<crate::app::config::Hud>,
    axes_after_export: bool,
    /// The target the bands draw into: a frame begun for one there is no
    /// longer -- a resize, a rebuild -- is dropped.
    generation: u64,
    sent: web_time::Instant,
    finished: std::sync::Arc<std::sync::Mutex<Option<web_time::Instant>>>,
    /// The bands' GPU time so far, from each one's sending to its finish.
    busy_ms: f64,
}

/// The GPU time a band is cut to: a band and the UI's frame together within
/// a display's refresh at 120 Hz.
const BAND_MS: f64 = 6.0;

/// A traced frame quicker than this is drawn whole, as any other.
const BANDED_ABOVE_MS: f64 = 12.0;

/// In a page, the most turns' work queued on the GPU while it is little GPU
/// time: a light scene, whose frames wait on the browser's word that the GPU
/// is done rather than on the GPU (`Window::gpu_backlogged`).
#[cfg(target_arch = "wasm32")]
const PAGE_MAX_IN_FLIGHT: usize = 8;

/// The GPU time a page's queue may hold past three turns: more, and a heavy
/// scene's queue would hold the browser's frame -- the panels -- behind it.
#[cfg(target_arch = "wasm32")]
const PAGE_QUEUED_MS: f64 = 4.0;

/// A page's turns on the GPU (`Window::count_in_flight`).
#[cfg(target_arch = "wasm32")]
#[derive(Default)]
struct InFlight {
    /// Submitted, and not yet said done.
    turns: usize,
    /// When the GPU last said a turn was done.
    last_done: Option<web_time::Instant>,
    /// The GPU's time over a turn, in ms, averaged over the last few.
    turn_ms: f64,
}

/// The most bands a frame is cut into.
const MAX_BANDS: u32 = 256;

/// How many shadow layers a scene uses: one per body up to the cap, or one
/// in all when the per-body fit is off. What the array is allocated at --
/// `resolution^2 x 4 bytes` a layer, 268 MB at 8192, so allocating the cap of
/// eight for every scene cost 2.1 GB before a single mesh was loaded.
pub fn shadow_layers_wanted(config: &crate::app::config::Config, bodies: usize) -> u32 {
    let n = if config.shadows.per_body {
        bodies.min(super::uniform::MAX_SHADOW_LAYERS)
    } else {
        1
    };
    n.max(1) as u32
}

/// Light matrix for one body's shadow layer.
///
/// Aimed at that body and sized to it, which is the whole point: one map
/// fitted to the entire scene gives a small body almost no texels beside a
/// large one -- 6 km Deimos next to 3,396 km Mars is the case that forced
/// this.
///
/// The depth range is fitted to the **scene**, not to the body, so anything
/// lying between the Sun and this body is still inside the frustum and still
/// casts into its map. That is what keeps mutual shadowing working while the
/// lateral extent stays tight: self and mutual shadows both land in the same
/// layer, at the same resolution.
/// A fitted shadow layer: the matrix to draw with, and the world-space extents
/// it was built from.
///
/// The extents are returned rather than recovered from `view_proj` later. They
/// cannot be recovered: `view_proj` is `projection * view`, so `x_axis.x` is
/// `R[0][0] / side` and inverting it yields `side / |R[0][0]|`, which is right
/// only when the light happens to look down an axis. It was off by 3,788x on
/// Mars at the Hera swing-by geometry -- `R[0][0]` fell below `f32::EPSILON`
/// there, taking a `1.0` fallback, so a 3,788 km body was biased as though it
/// were 1 km across and the automatic normal offset came out at 0.35 m. The
/// symptom was self-shadow acne over the whole disc that no automatic setting
/// could clear.
#[derive(Clone, Copy)]
pub struct LightFit {
    pub view_proj: Mat4,
    /// The view the extents were measured in, eye included -- what a test
    /// needs to check the depth slab against.
    pub view: Mat4,
    /// Half-extent of the orthographic box, world units.
    pub side: Float,
    pub near: Float,
    pub far: Float,
}

pub fn fit_light_view_proj(
    sun_pos: Vec3,
    body: &crate::mesh::Aabb,
    scene: &crate::mesh::Aabb,
    up_world: Vec3,
) -> LightFit {
    let target = body.center();
    let to_body = target - sun_pos;
    let dir = if to_body.length_squared() > 1e-20 {
        to_body.normalize()
    } else {
        Vec3::Z
    };

    // look_to_rh degenerates if up is parallel to dir.
    let up = if dir.dot(up_world).abs() > 0.999 {
        Vec3::X
    } else {
        up_world
    };

    // The eye sits just outside the scene on the line from the Sun, not at
    // the Sun. The projection is orthographic, so only the direction
    // matters -- and an eye at the Sun's true distance, 1.5e8 km, puts a
    // translation of that size into a matrix the GPU applies in f32, whose
    // precision there is about 9 km. A 2 km scene collapsed into one
    // quantum: the fitted extent and every shadow depth were noise, and
    // Didymos rendered black until `sun.pos` was moved in to 500 km by
    // hand. Two reaches back keeps every scene corner in front of the eye.
    let reach = scene
        .corners()
        .into_iter()
        .map(|c| (c - target).length())
        .fold(0.0 as Float, Float::max)
        .max(Float::EPSILON);
    let eye = target - dir * (2.0 * reach);
    let view = Mat4::look_to_rh(eye, dir, up);

    // Lateral extent: this body alone.
    let mut half = 0.0 as Float;
    for c in body.corners() {
        let p = view.transform_point3(c);
        half = half.max(p.x.abs()).max(p.y.abs());
    }
    let side = (half * 1.05).max(Float::EPSILON);

    // Depth: the whole scene, so occluders in front of this body are kept.
    let (mut near, mut far) = (Float::INFINITY, Float::NEG_INFINITY);
    for c in scene.corners() {
        let d = -view.transform_point3(c).z;
        near = near.min(d);
        far = far.max(d);
    }
    // A flat scene seen edge-on by the Sun has no depth at all, and a slab
    // an epsilon thick is noise to the depth test: a plate lit face-on, a
    // thousand units from the origin, came out black.
    let pad = ((far - near) * 0.01).max(reach * 1e-4).max(Float::EPSILON);
    let (near, far) = (near - pad, far + pad);

    LightFit {
        // Not reversed-Z; see `light_view_proj` above for why.
        view_proj: Mat4::orthographic_rh(-side, side, -side, side, near, far) * view,
        view,
        side,
        near,
        far,
    }
}

/// A shadow layer fitted to spheres rather than a box: aimed at the centre
/// of their box, its lateral extent the spheres' own as the Sun sees them,
/// its depth the scene's, as `fit_light_view_proj` has it.
pub fn fit_light_to_spheres(
    sun_pos: Vec3,
    spheres: &[(Vec3, Float)],
    scene: &crate::mesh::Aabb,
    up_world: Vec3,
) -> LightFit {
    let mut boxed = crate::mesh::Aabb::empty();
    for (c, r) in spheres {
        boxed = boxed.union(&crate::mesh::Aabb { min: *c - Vec3::splat(*r), max: *c + Vec3::splat(*r) });
    }
    let target = boxed.center();
    let to_body = target - sun_pos;
    let dir = if to_body.length_squared() > 1e-20 { to_body.normalize() } else { Vec3::Z };
    let up = if dir.dot(up_world).abs() > 0.999 { Vec3::X } else { up_world };
    let reach = scene
        .corners()
        .into_iter()
        .map(|c| (c - target).length())
        .fold(0.0 as Float, Float::max)
        .max(Float::EPSILON);
    let eye = target - dir * (2.0 * reach);
    let view = Mat4::look_to_rh(eye, dir, up);
    let mut half = 0.0 as Float;
    for (c, r) in spheres {
        let p = view.transform_point3(*c);
        half = half.max(p.x.abs() + r).max(p.y.abs() + r);
    }
    let side = (half * 1.02).max(Float::EPSILON);
    let (mut near, mut far) = (Float::INFINITY, Float::NEG_INFINITY);
    for c in scene.corners() {
        let d = -view.transform_point3(c).z;
        near = near.min(d);
        far = far.max(d);
    }
    // A flat scene seen edge-on by the Sun has no depth at all, and a slab
    // an epsilon thick is noise to the depth test: a plate lit face-on, a
    // thousand units from the origin, came out black.
    let pad = ((far - near) * 0.01).max(reach * 1e-4).max(Float::EPSILON);
    let (near, far) = (near - pad, far + pad);
    LightFit {
        view_proj: Mat4::orthographic_rh(-side, side, -side, side, near, far) * view,
        view,
        side,
        near,
        far,
    }
}

/// What a shadow layer was drawn with, for `shadows.cache`: its matrix and
/// bias, its body's pose and the Sun's way in the body's frame then, and the
/// bodies drawn into it and their poses about it.
#[derive(Clone)]
struct LayerCache {
    view_proj: crate::Mat4,
    bias: crate::Vec4,
    mat: crate::Mat4,
    sun: Vec3,
    casters: Vec<usize>,
    about: Vec<crate::Mat4>,
}

impl LayerCache {
    fn of(
        simulation: &crate::app::simulation::Simulation,
        own: usize,
        casters: &[usize],
        others: &[usize],
        view_proj: crate::Mat4,
        bias: crate::Vec4,
    ) -> Self {
        let mat = simulation.bodies[own].mat;
        let to_body = mat.inverse();
        let mut drawn: Vec<usize> = casters.iter().chain(others).copied().collect();
        drawn.sort_unstable();
        drawn.dedup();
        let about = drawn.iter().map(|&m| to_body * simulation.bodies[m - 1].mat).collect();
        Self {
            view_proj,
            bias,
            mat,
            sun: to_body.transform_point3(simulation.sun.pos).normalize_or_zero(),
            casters: drawn,
            about,
        }
    }

    /// Whether this layer still stands for `now`: the same bodies in it, the
    /// Sun within `limit` radians of where it was in the body's frame, and
    /// each of them turned and moved about the body by no more than that.
    fn still(&self, now: &Self, limit: Float) -> bool {
        // Unchanged to the rounding, at `limit` 0.
        let limit = limit + 1.0e-9;
        if self.casters != now.casters || self.sun.angle_between(now.sun) > limit {
            return false;
        }
        self.about.iter().zip(&now.about).all(|(was, is)| {
            let moved = (was.w_axis - is.w_axis).truncate().length();
            let reach = was.w_axis.truncate().length();
            // The angle between the two rotations, from their difference: by
            // `acos` of the trace, rounding of 1e-16 read as 1e-8 rad, and a
            // body that had not moved was drawn again every frame.
            let turned = (crate::Mat3::from_mat4(*was) - crate::Mat3::from_mat4(*is))
                .to_cols_array()
                .iter()
                .map(|x| x * x)
                .sum::<Float>()
                .sqrt()
                / std::f64::consts::SQRT_2 as Float;
            moved <= limit * reach.max(Float::EPSILON) + 1.0e-9 && turned <= limit
        })
    }
}

/// What the kept layers were all drawn under (`shadows.cache`): a change of
/// any drops them.
#[derive(Clone, PartialEq)]
struct CacheUnder {
    resolution: u32,
    layer_views: usize,
    n_layers: usize,
    apart: u32,
    peel: bool,
    disc: bool,
    per_body: bool,
    back_faces: bool,
    bias: [Option<u32>; 3],
    meshes: u64,
}

/// What a shadow layer is this frame (`Window::update`): the body it shades,
/// its fit, the box it is fitted to, the box nothing beyond which -- from the
/// Sun -- can shadow what it holds, and whether it is the body's near layer.
#[derive(Clone, Copy)]
struct LayerPlan {
    own: usize,
    fit: LightFit,
    region: crate::mesh::Aabb,
    far: Option<crate::mesh::Aabb>,
    near: bool,
}

/// The patches the camera draws of a body (`MeshBuffer::lod_nodes`) as world
/// spheres: centre and radius.
fn drawn_spheres(mesh: &super::gpu::MeshBuffer, mat: &Mat4) -> Vec<(Vec3, Float)> {
    let Some(lod) = mesh.lod.as_ref() else {
        return vec![];
    };
    let s = max_scale(mat);
    mesh.lod_nodes
        .iter()
        .map(|&k| {
            let n = &lod.tree.nodes[k as usize];
            let c = Vec3::new(n.center[0] as Float, n.center[1] as Float, n.center[2] as Float);
            (mat.transform_point3(c), n.radius as Float * s)
        })
        .collect()
}

/// How fine a body's near layer is made: its texels this fraction of the
/// image's pixel where the camera looks closest. Finer than a pixel, for the
/// Sun's disc: a penumbra is walked from six texels (`WALK_MIN_REACH` in
/// `mesh_shadow.wgsl`), and a boulder's on Dimorphos is 4 cm, three pixels
/// from 37 m.
pub const NEAR_TEXEL_PIXELS: Float = 0.5;

/// A near layer for a body seen up close (`shadows.near_layer`): fitted to
/// the patches the camera draws within some distance of it -- as far as keeps
/// the texels `NEAR_TEXEL_PIXELS` of a pixel where it looks closest, of a few
/// distances tried, the nearest if none does -- and the box round them.
/// `None` when the body's own layer, `own`, is within twice that already, or
/// the near layer would not be twice finer than it. `spheres`: each drawn
/// patch's centre, radius and distance from the camera; `pixel` the camera's
/// pixel, an angle.
pub fn near_fit(
    sun_pos: Vec3,
    spheres: &[(Vec3, Float, Float)],
    scene: &crate::mesh::Aabb,
    up_world: Vec3,
    pixel: Float,
    resolution: u32,
    own: &LightFit,
) -> Option<(LightFit, crate::mesh::Aabb)> {
    let nearest = spheres.iter().map(|s| s.2).fold(Float::INFINITY, Float::min);
    if !nearest.is_finite() || nearest <= 0.0 {
        return None;
    }
    let res = resolution.max(1) as Float;
    let want = NEAR_TEXEL_PIXELS * pixel * nearest;
    let own_texel = 2.0 * own.side / res;
    if own_texel <= 2.0 * want {
        return None;
    }
    let mut best: Option<(LightFit, Float, Vec<(Vec3, Float)>)> = None;
    for out in [1.5, 2.0, 3.0, 4.0, 6.0, 8.0] {
        let within: Vec<(Vec3, Float)> =
            spheres.iter().filter(|s| s.2 <= out * nearest).map(|s| (s.0, s.1)).collect();
        if within.is_empty() {
            continue;
        }
        let fit = fit_light_to_spheres(sun_pos, &within, scene, up_world);
        let texel = 2.0 * fit.side / res;
        let fine = texel <= want;
        if fine || best.is_none() {
            best = Some((fit, texel, within));
        }
        if !fine {
            break;
        }
    }
    let (fit, texel, within) = best?;
    if 2.0 * texel > own_texel {
        return None;
    }
    let mut region = crate::mesh::Aabb::empty();
    for (c, r) in &within {
        region = region.union(&crate::mesh::Aabb { min: *c - Vec3::splat(*r), max: *c + Vec3::splat(*r) });
    }
    Some((fit, region))
}

/// A shadow layer `margin` wider on every side, its aim and depth the same.
pub fn widen_light_fit(fit: LightFit, margin: Float) -> LightFit {
    let side = fit.side + margin.max(0.0);
    LightFit {
        view_proj: Mat4::orthographic_rh(-side, side, -side, side, fit.near, fit.far) * fit.view,
        side,
        ..fit
    }
}

/// The planes of a view's frustum, world frame, unnormalised: `p . (x, 1) >= 0`
/// inside. The four sides always; `depth` adds near and far for a `[0, 1]`
/// depth range -- a shadow layer's. A camera's reversed, endless depth is
/// left out, which is the conservative side.
pub fn frustum_planes(view_proj: &Mat4, depth: bool) -> Vec<crate::Vec4> {
    let r = [view_proj.row(0), view_proj.row(1), view_proj.row(2), view_proj.row(3)];
    let mut planes = vec![r[3] + r[0], r[3] - r[0], r[3] + r[1], r[3] - r[1]];
    if depth {
        planes.push(r[2]);
        planes.push(r[3] - r[2]);
    }
    planes
}

/// World planes into a body's own frame, normalised there, for `lod::View`.
pub fn planes_in(planes: &[crate::Vec4], model: &Mat4) -> Vec<[f32; 4]> {
    let t = model.transpose();
    planes
        .iter()
        .map(|p| {
            let q = t * *p;
            let l = q.truncate().length().max(Float::MIN_POSITIVE);
            [(q.x / l) as f32, (q.y / l) as f32, (q.z / l) as f32, (q.w / l) as f32]
        })
        .collect()
}

/// The largest stretch a body's matrix applies, for turning a world length
/// into its own frame's.
pub fn max_scale(model: &Mat4) -> Float {
    model
        .x_axis
        .truncate()
        .length()
        .max(model.y_axis.truncate().length())
        .max(model.z_axis.truncate().length())
        .max(Float::MIN_POSITIVE)
}

/// Whether anything inside `aabb` can rasterise under `view_proj`, an
/// orthographic light projection.
///
/// `false` only when all eight corners lie beyond the same clip plane -- x
/// or y outside [-1, 1], z outside [0, 1] -- which is when every fragment of
/// the body would have been clipped anyway. A box that straddles a plane is
/// kept even if it misses the frustum, so the test is conservative and
/// skipping a draw it rejects leaves the depth map bit for bit as it was.
/// The margin keeps a corner that sits on a plane to within float noise on
/// the drawn side.
///
/// What it buys: a per-body layer is sized laterally to its own body, so
/// for most of an orbit the other body projects wholly beside it and its
/// 3.1 M facets need not be drawn into that layer at all. When it does
/// stand between the Sun and the layer's body -- an eclipse -- it is inside
/// and drawn, which is the whole point of drawing every body into every
/// layer in the first place.
pub fn aabb_may_hit_frustum(aabb: &crate::mesh::Aabb, view_proj: &Mat4) -> bool {
    if aabb.is_empty() {
        return false;
    }
    const MARGIN: Float = 1e-3;
    let mut outside = [true; 6];
    for c in aabb.corners() {
        let p = view_proj.project_point3(c);
        outside[0] &= p.x < -1.0 - MARGIN;
        outside[1] &= p.x > 1.0 + MARGIN;
        outside[2] &= p.y < -1.0 - MARGIN;
        outside[3] &= p.y > 1.0 + MARGIN;
        outside[4] &= p.z < 0.0 - MARGIN;
        outside[5] &= p.z > 1.0 + MARGIN;
    }
    !outside.iter().any(|&o| o)
}


/// Screen position and alignment for one HUD.
///
/// Right- and bottom-anchored HUDs are placed by glyph_brush's own alignment
/// rather than by measuring the text: the text changes every frame, and
/// measuring it to subtract a width would make the block jitter horizontally
/// as digits change width.
/// Classifies each body against the camera frustum, and the light cube too.
///
/// Conservative in the standard way: a body counts as outside only when
/// *every* corner of its box fails the same plane. A box straddling a corner
/// of the frustum can therefore be reported visible when it is not, which is
/// the safe direction for a diagnostic -- it never claims something is missing
/// when it is there.
fn diagnose(
    simulation: &crate::app::simulation::Simulation,
    config: &crate::app::config::Config,
    view_proj: &glam::Mat4,
) -> crate::app::simulation::Diagnostics {
    use crate::app::simulation::Diagnostics;

    let mut d = Diagnostics {
        n_bodies: simulation.bodies.len(),
        ..Default::default()
    };

    for body in &simulation.bodies {
        let Some(mesh) = body.mesh.as_ref() else {
            d.n_bodies = d.n_bodies.saturating_sub(1);
            continue;
        };
        let bounds = mesh.borrow().bounds.transform(&body.mat);
        if bounds.is_empty() {
            continue;
        }

        let (mut l, mut r, mut b, mut t, mut n, mut f) = (true, true, true, true, true, true);
        for c in bounds.corners() {
            let p = *view_proj * c.single().extend(1.0);
            l &= p.x < -p.w;
            r &= p.x > p.w;
            b &= p.y < -p.w;
            t &= p.y > p.w;
            // wgpu clip space is z in 0..w, not -w..w -- and reversed-Z, so
            // the near plane is at z = w and the far one at z = 0. Taking
            // these the other way round swaps the two counts the panel
            // prints, which is what they did until reversed-Z landed.
            //
            // A point behind the eye has w < 0 and z > 0, so it satisfies the
            // near test, which is where "behind you" belongs.
            n &= p.z > p.w;
            f &= p.z < 0.0;
        }

        // Near and far first: a body behind the camera also fails the side
        // tests, and "behind you" is the more useful thing to be told.
        if n {
            d.out_near += 1;
        } else if f {
            d.out_far += 1;
        } else if l || r || b || t {
            d.out_side += 1;
        } else {
            d.n_visible += 1;
        }
    }

    if config.light.cube_show {
        let p = *view_proj * simulation.sun.pos.single().extend(1.0);
        // Only the far plane: the cube being off to one side is the user
        // looking elsewhere, which is not a fault worth warning about. Under
        // reversed-Z that is z < 0; `p.z > p.w` is the near plane, and warned
        // about the wrong thing -- silently, since the Sun is rarely close
        // enough to trip it.
        d.light_cube_clipped = p.z < 0.0;
    }

    d
}

/// The gap from a tick mark -- or from the bar -- to a number, pixels. The
/// mark's own length is `colorbar.tick_size`, centred on the bar's edge.
const COLORBAR_GAP: f32 = 3.0;

/// The size the image is rendered at: `config.image`'s when one is pinned,
/// else the window's -- `(0, 0)` follows the window.
fn image_size(config: &crate::app::config::Config, window: (u32, u32)) -> (u32, u32) {
    match (config.image.width, config.image.height) {
        (0, 0) => window,
        (w, h) => (w.max(1), h.max(1)),
    }
}

/// The range the bar spans: the data's in the data mode, which shows the data
/// map; `0..1` in the shaded one, whose `ambient + cos(i) * visibility` is a
/// fraction by construction, whatever the data spans.
fn colorbar_range(color_mode: crate::app::config::ColorMode, lo: f32, hi: f32) -> (f32, f32) {
    if color_mode == crate::app::config::ColorMode::Data { (lo, hi) } else { (0.0, 1.0) }
}

/// The ticks: their values, from the same rounding the axes use -- a scale
/// from 87 to 349 is labelled 100, 200, 300 rather than at its raw ends --
/// and where each falls along the bar, `0` at its low end, `1` at its high.
fn colorbar_ticks(cb: &crate::app::config::Colorbar, lo: f32, hi: f32) -> Vec<(crate::Float, f32)> {
    crate::app::axes::tick_values(lo as crate::Float, hi as crate::Float, cb.ticks)
        .into_iter()
        .map(|v| {
            let t = if (hi - lo).abs() > f32::EPSILON { (v as f32 - lo) / (hi - lo) } else { 0.0 };
            (v, t)
        })
        .filter(|&(_, t)| (-1e-4..=1.0 + 1e-4).contains(&t))
        .collect()
}

/// A value as a Python format spec prints it -- `.0f`, `.3f`, `.2e`, `d`:
/// what `colorbar.min_max_format` takes. Anything else reads as `.0f`.
fn format_spec(v: f32, spec: &str) -> String {
    let spec = spec.trim().trim_start_matches(':');
    let (digits, kind) = match spec.strip_prefix('.') {
        Some(rest) => {
            let n = rest.chars().take_while(char::is_ascii_digit).count();
            (rest[..n].parse::<usize>().ok(), &rest[n..])
        }
        None => (None, spec),
    };
    match (kind, digits) {
        ("f", p) => format!("{v:.*}", p.unwrap_or(6)),
        ("e", p) => python_exponent(format!("{v:.*e}", p.unwrap_or(6))),
        ("d", None) => format!("{}", v.round() as i64),
        _ => format!("{v:.0}"),
    }
}

/// `1.84e2`, Rust's, as Python writes it: `1.84e+02`.
fn python_exponent(s: String) -> String {
    match s.split_once('e') {
        Some((mantissa, exponent)) => {
            let (sign, digits) = match exponent.strip_prefix('-') {
                Some(d) => ('-', d),
                None => ('+', exponent),
            };
            format!("{mantissa}e{sign}{digits:0>2}")
        }
        None => s,
    }
}

/// The colour bar's rectangle in the image, `(left, top, width, height)`
/// pixels: placed against the same nine anchors the HUD uses, `x` and `y` its
/// inset. Pixels because a bar given as a fraction of the window changes
/// thickness when the window is resized, and a scale bar should not. What the
/// renderer draws and what a drag resizes, from one place.
pub fn colorbar_rect(cb: &crate::app::config::Colorbar, image: (f32, f32)) -> (f32, f32, f32, f32) {
    use crate::app::config::HudAnchor::*;
    let (w, h) = image;
    let (bw, bh) = if cb.is_vertical() { (cb.thickness, cb.length) } else { (cb.length, cb.thickness) };
    let left = match cb.anchor {
        TopLeft | MiddleLeft | BottomLeft => cb.x,
        TopCenter | MiddleCenter | BottomCenter => (w - bw) * 0.5 + cb.x,
        TopRight | MiddleRight | BottomRight => w - cb.x - bw,
    };
    let top = match cb.anchor {
        TopLeft | TopCenter | TopRight => cb.y,
        MiddleLeft | MiddleCenter | MiddleRight => (h - bh) * 0.5 + cb.y,
        BottomLeft | BottomCenter | BottomRight => h - cb.y - bh,
    };
    (left, top, bw, bh)
}

/// An edge of the colour bar, to drag: along the bar it sets the length,
/// across it the thickness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarEdge {
    Left,
    Right,
    Top,
    Bottom,
}

impl BarEdge {
    /// Whether it moves left and right, rather than up and down.
    pub fn sideways(self) -> bool {
        matches!(self, BarEdge::Left | BarEdge::Right)
    }
}

/// How near an edge, in pixels, the pointer takes it: a few points either
/// side, as a panel's edge takes a drag.
const GRIP: f32 = 8.0;

/// The edge of the colour bar under `p`, image pixels: within `GRIP` of it,
/// along its length. `None` off the bar and deep inside it, where a click
/// still picks the facet under it.
pub fn colorbar_edge_at(rect: (f32, f32, f32, f32), p: (f32, f32)) -> Option<BarEdge> {
    let (left, top, w, h) = rect;
    let (x, y) = p;
    let (right, bottom) = (left + w, top + h);
    let along_x = (left - GRIP..=right + GRIP).contains(&x);
    let along_y = (top - GRIP..=bottom + GRIP).contains(&y);
    // The nearest edge wins, so a thin bar's two sides both stay reachable.
    [
        (BarEdge::Left, (x - left).abs(), along_y),
        (BarEdge::Right, (x - right).abs(), along_y),
        (BarEdge::Top, (y - top).abs(), along_x),
        (BarEdge::Bottom, (y - bottom).abs(), along_x),
    ]
    .into_iter()
    .filter(|&(_, d, along)| along && d <= GRIP)
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .map(|(edge, _, _)| edge)
}

/// The colour bar with `edge` dragged to `p`: its new `(length, thickness,
/// x, y)`. The opposite edge stays where it is -- or, anchored at a centre
/// on that axis, the centre does and both edges move -- and the inset is set
/// so that the anchor's rule puts the bar there. Never shorter than 16
/// pixels, nor thinner than 4.
pub fn colorbar_resized(
    cb: &crate::app::config::Colorbar,
    image: (f32, f32),
    edge: BarEdge,
    p: (f32, f32),
) -> (f32, f32, f32, f32) {
    use crate::app::config::HudAnchor::*;
    let (w, h) = image;
    let (left, top, bw, bh) = colorbar_rect(cb, image);
    let vertical = cb.is_vertical();
    let least = |along: bool| if along { 16.0 } else { 4.0 };
    // One axis at a time: `lo` and `hi` its edges, `inset` its offset, and
    // where the anchor holds it -- 0 from the low side, 1 the middle, 2
    // from the high side.
    let drag = |lo: f32, hi: f32, inset: f32, anchor: u8, extent: f32, at: f32, grab_hi: bool, least: f32| -> (f32, f32) {
        match anchor {
            1 => {
                let middle = (lo + hi) * 0.5;
                ((2.0 * (at - middle).abs()).max(least), inset)
            }
            0 if grab_hi => ((at - lo).max(least), inset),
            0 => {
                let lo = at.min(hi - least);
                (hi - lo, lo)
            }
            _ if grab_hi => {
                let hi = at.max(lo + least);
                (hi - lo, extent - hi)
            }
            _ => ((hi - at).max(least), inset),
        }
    };
    let column = match cb.anchor {
        TopLeft | MiddleLeft | BottomLeft => 0,
        TopCenter | MiddleCenter | BottomCenter => 1,
        TopRight | MiddleRight | BottomRight => 2,
    };
    let row = match cb.anchor {
        TopLeft | TopCenter | TopRight => 0,
        MiddleLeft | MiddleCenter | MiddleRight => 1,
        BottomLeft | BottomCenter | BottomRight => 2,
    };
    let (mut bw, mut bh, mut x, mut y) = (bw, bh, cb.x, cb.y);
    if edge.sideways() {
        (bw, x) = drag(left, left + bw, cb.x, column, w, p.0, edge == BarEdge::Right, least(!vertical));
    } else {
        (bh, y) = drag(top, top + bh, cb.y, row, h, p.1, edge == BarEdge::Bottom, least(vertical));
    }
    let (length, thickness) = if vertical { (bh, bw) } else { (bw, bh) };
    (length, thickness, x, y)
}

/// Where a value falls along the bar, `0..1`, held to its ends.
fn colorbar_at(v: f32, lo: f32, hi: f32) -> f32 {
    if (hi - lo).abs() > f32::EPSILON { ((v - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 }
}

/// Tick labels, the data's extremes and the caption for the colour scale,
/// already in screen pixels, each centred on its point vertically.
///
/// The numbers sit past a tick mark each (`colorbar_lines`): below a
/// horizontal bar, right of a vertical one. With `extremes` -- `min_max` --
/// the lowest and highest value are written on the other side, as
/// `min_max_format` says, each beyond its own mark so the two cannot overlap.
/// The caption goes above a horizontal bar, rising over the extremes; a
/// vertical bar's comes back apart, to be drawn turned, reading upwards,
/// past the tick numbers -- from the point it gives, which the widest of
/// them, measured when drawn, is added to.
fn colorbar_labels(
    cb: &crate::app::config::Colorbar,
    color_mode: crate::app::config::ColorMode,
    rect: (f32, f32, f32, f32),
    lo: f32,
    hi: f32,
    extremes: Option<(f32, f32)>,
) -> (Vec<(String, (f32, f32), wgpu_text::glyph_brush::HorizontalAlign)>, Option<(String, (f32, f32))>) {
    use wgpu_text::glyph_brush::HorizontalAlign;

    let (left, top, w, h) = rect;
    let vertical = cb.is_vertical();
    let (lo, hi) = colorbar_range(color_mode, lo, hi);
    let half = cb.text_size * 0.5;
    // A mark is centred on the bar's edge, half of it outside: the numbers
    // stand past that half.
    let out_of_bar = cb.tick_size * 0.5 + COLORBAR_GAP;
    let mut out = Vec::new();

    let step = crate::app::axes::step_for(lo as crate::Float, hi as crate::Float, cb.ticks);
    for (v, t) in colorbar_ticks(cb, lo, hi) {
        let text = crate::app::axes::format_value(v, step);
        if vertical {
            // Up the right-hand edge, since a vertical bar is usually parked
            // against a side of the frame with room on its inside.
            out.push((text, (left + w + out_of_bar, top + h * (1.0 - t)), HorizontalAlign::Left));
        } else {
            out.push((text, (left + w * t, top + h + out_of_bar + half), HorizontalAlign::Center));
        }
    }

    if let Some((min, max)) = extremes {
        let (a, b) = (colorbar_at(min, lo, hi), colorbar_at(max, lo, hi));
        let (min, max) = (format_spec(min, &cb.min_max_format), format_spec(max, &cb.min_max_format));
        // Centred on their marks, as the tick numbers are on theirs -- and,
        // where the two come too close to be read, pushed apart about their
        // middle just far enough: a surface all at one temperature puts both
        // marks on the same spot.
        let apart = |a: f32, b: f32, need: f32| {
            if b - a >= need {
                (a, b)
            } else {
                let middle = (a + b) * 0.5;
                (middle - need * 0.5, middle + need * 0.5)
            }
        };
        if vertical {
            // Left of the bar, level with their marks. Down is up the page:
            // the lowest is the larger y.
            let x = left - out_of_bar;
            let (up, down) = apart(top + h * (1.0 - b), top + h * (1.0 - a), cb.text_size + COLORBAR_GAP);
            out.push((min, (x, down), HorizontalAlign::Right));
            out.push((max, (x, up), HorizontalAlign::Right));
        } else {
            // Above the bar. A digit is some 0.55 of the text's height wide:
            // an estimate is enough to keep two numbers from touching.
            let y = top - out_of_bar - half;
            let width = |t: &str| t.chars().count() as f32 * cb.text_size * 0.55;
            let need = (width(&min) + width(&max)) * 0.5 + 2.0 * COLORBAR_GAP;
            let (x_min, x_max) = apart(left + w * a, left + w * b, need);
            out.push((min, (x_min, y), HorizontalAlign::Center));
            out.push((max, (x_max, y), HorizontalAlign::Center));
        }
    }

    let mut caption = None;
    if !cb.label.is_empty() {
        if vertical {
            caption = Some((cb.label.clone(), (left + w + out_of_bar, top + h * 0.5)));
        } else {
            let over = if extremes.is_some() { cb.text_size + out_of_bar } else { 0.0 };
            out.push((
                cb.label.clone(),
                (left + w * 0.5, top - 2.0 * COLORBAR_GAP - half - over),
                HorizontalAlign::Center,
            ));
        }
    }

    (out, caption)
}

/// The text brush's projection turned a quarter turn about `pivot`, in
/// pixels: a caption laid out centred there reads upwards, the tops of its
/// letters to the left, as a vertical axis's label does. Along the text is
/// up the screen, down the text is to its right: `(x, y)` to `(y, -x)`, y
/// down, as `wgpu_text::ortho` has it.
fn caption_matrix(pivot: (f32, f32), w: f32, h: f32) -> wgpu_text::Matrix {
    let ortho = glam::Mat4::from_cols_array_2d(&wgpu_text::ortho(w, h));
    let at = glam::Vec3::new(pivot.0, pivot.1, 0.0);
    let turn = glam::Mat4::from_cols(
        glam::Vec4::new(0.0, -1.0, 0.0, 0.0),
        glam::Vec4::new(1.0, 0.0, 0.0, 0.0),
        glam::Vec4::Z,
        glam::Vec4::W,
    );
    (ortho * glam::Mat4::from_translation(at) * turn * glam::Mat4::from_translation(-at)).to_cols_array_2d()
}

/// A colour bar label's section: its size and colour, centred vertically
/// on its point, aligned as asked.
fn bar_section<'a>(
    text: &'a str,
    pos: (f32, f32),
    align: wgpu_text::glyph_brush::HorizontalAlign,
    cb: &crate::app::config::Colorbar,
) -> wgpu_text::glyph_brush::Section<'a> {
    wgpu_text::glyph_brush::Section::default()
        .add_text(
            wgpu_text::glyph_brush::Text::new(text)
                .with_scale(cb.text_size)
                .with_color(cb.text_color),
        )
        .with_screen_position(pos)
        .with_layout(
            wgpu_text::glyph_brush::Layout::default_single_line()
                .h_align(align)
                .v_align(wgpu_text::glyph_brush::VerticalAlign::Center),
        )
}

/// The colour scale's strokes: an outline where `border` asks for one, just
/// outside the strip so no colour of it is covered, and a mark at each tick,
/// pointing at its number -- in the text's colour, as the gizmo's
/// antialiased bars.
fn colorbar_lines(
    cb: &crate::app::config::Colorbar,
    color_mode: crate::app::config::ColorMode,
    rect: (f32, f32, f32, f32),
    range: (f32, f32),
    extremes: Option<(f32, f32)>,
    size: (f32, f32),
) -> Vec<super::gizmo::Vertex> {
    use super::gizmo::bar;

    let (left, top, w, h) = rect;
    let (lo, hi) = colorbar_range(color_mode, range.0, range.1);
    let color = cb.text_color;
    let stroke = 1.5;
    // Each mark centred on the edge it stands on, half inside the strip and
    // half out.
    let reach = cb.tick_size * 0.5;
    let mut out = Vec::new();
    if cb.border {
        let e = stroke * 0.5;
        let (l, r, t, b) = (left - e, left + w + e, top - e, top + h + e);
        // The long edges over the corners, so they close.
        bar(&mut out, size, [l - e, t], [r + e, t], stroke, color);
        bar(&mut out, size, [l - e, b], [r + e, b], stroke, color);
        bar(&mut out, size, [l, t], [l, b], stroke, color);
        bar(&mut out, size, [r, t], [r, b], stroke, color);
    }
    for (_, t) in colorbar_ticks(cb, lo, hi) {
        if cb.is_vertical() {
            let y = top + h * (1.0 - t);
            bar(&mut out, size, [left + w - reach, y], [left + w + reach, y], stroke, color);
        } else {
            let x = left + w * t;
            bar(&mut out, size, [x, top + h - reach], [x, top + h + reach], stroke, color);
        }
    }
    // The data's extremes, on the other edge: where the names point.
    for v in extremes.into_iter().flat_map(|(a, b)| [a, b]) {
        let t = colorbar_at(v, lo, hi);
        if cb.is_vertical() {
            let y = top + h * (1.0 - t);
            bar(&mut out, size, [left - reach, y], [left + reach, y], stroke, color);
        } else {
            let x = left + w * t;
            bar(&mut out, size, [x, top - reach], [x, top + reach], stroke, color);
        }
    }
    out
}

/// Screen positions for the axis tick labels.
///
/// Computed up front rather than inside the draw, because the text brush is
/// borrowed mutably there and these read `self`. Labels behind the camera are
/// dropped -- a point with `w <= 0` projects to a mirrored position in front,
/// which would scatter tick numbers across the wrong side of the frame.
fn axis_label_screen(
    labels: &[crate::app::axes::Label],
    view_proj: &glam::Mat4,
    unit: &str,
    width: f32,
    height: f32,
) -> Vec<(String, (f32, f32))> {
    labels
        .iter()
        .filter_map(|l| {
            let clip = *view_proj * glam::Vec4::new(l.world.x as f32, l.world.y as f32, l.world.z as f32, 1.0);
            if clip.w <= 0.0 {
                return None;
            }
            let ndc = clip.truncate() / clip.w;
            let x = (ndc.x * 0.5 + 0.5) * width;
            // NDC y is up, screen y is down.
            let y = (0.5 - ndc.y * 0.5) * height;
            if !x.is_finite() || !y.is_finite() {
                return None;
            }
            let text = if l.unit {
                format!("{}{}", l.text, unit)
            } else {
                l.text.clone()
            };
            Some((text, (x as f32, y as f32)))
        })
        .collect()
}

/// Each facet's index, at its centre, in screen pixels.
///
/// The same projection the axis labels use, with two filters that matter:
/// facets behind the camera are dropped, and so are those turned away from
/// it. The text is drawn over the finished frame with no depth test, so a
/// label on the far side of a body would sit on top of the surface hiding
/// it.
fn facet_label_screen(
    simulation: &crate::app::simulation::Simulation,
    view_proj: &glam::Mat4,
    eye: crate::Vec3,
    width: f32,
    height: f32,
    limit: usize,
) -> Vec<(String, (f32, f32))> {
    let mut out = Vec::new();
    if limit == 0 {
        return out;
    }

    for body in &simulation.bodies {
        let Some(mesh) = body.mesh.as_ref() else {
            continue;
        };
        let mesh = mesh.borrow();
        let rotation = crate::Mat3::from_mat4(body.mat);

        for (i, facet) in mesh.facets.iter().enumerate() {
            if out.len() >= limit {
                return out;
            }

            let centre = body.mat.transform_point3(facet.pos);
            let normal = (rotation * facet.normal).normalize_or_zero();
            // Turned away: its label would print over whatever hides it.
            if normal.dot(eye - centre) <= 0.0 {
                continue;
            }

            let clip = *view_proj * glam::Vec4::new(
                centre.x as f32,
                centre.y as f32,
                centre.z as f32,
                1.0,
            );
            if clip.w <= 0.0 {
                continue;
            }
            let ndc = clip.truncate() / clip.w;
            let (x, y) = ((ndc.x * 0.5 + 0.5) * width, (0.5 - ndc.y * 0.5) * height);
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            out.push((i.to_string(), (x, y)));
        }
    }
    out
}

fn hud_placement(
    hud: &crate::app::config::Hud,
    width: f32,
    height: f32,
) -> ((f32, f32), wgpu_text::glyph_brush::Layout<wgpu_text::glyph_brush::BuiltInLineBreaker>) {
    use crate::app::config::{HAlign, HudAnchor::*, VAlign};
    use wgpu_text::glyph_brush::{HorizontalAlign, Layout, VerticalAlign};

    // `x`/`y` are an inset *from* the anchor, so the same offset means "8 px
    // in from my corner" whichever corner that is. Centre anchors take the
    // inset as a signed nudge instead: there is no edge to come in from.
    let x = match hud.anchor {
        TopLeft | MiddleLeft | BottomLeft => hud.x,
        TopCenter | MiddleCenter | BottomCenter => width * 0.5 + hud.x,
        TopRight | MiddleRight | BottomRight => width - hud.x,
    };
    let y = match hud.anchor {
        TopLeft | TopCenter | TopRight => hud.y,
        MiddleLeft | MiddleCenter | MiddleRight => height * 0.5 + hud.y,
        BottomLeft | BottomCenter | BottomRight => height - hud.y,
    };

    // Alignment is glyph_brush's, not ours: measuring the text to subtract a
    // width would make the block jitter horizontally as digits change width.
    let (dh, dv) = hud.anchor.default_align();
    let h = match hud.align_h.unwrap_or(dh) {
        HAlign::Left => HorizontalAlign::Left,
        HAlign::Center => HorizontalAlign::Center,
        HAlign::Right => HorizontalAlign::Right,
    };
    let v = match hud.align_v.unwrap_or(dv) {
        VAlign::Top => VerticalAlign::Top,
        VAlign::Center => VerticalAlign::Center,
        VAlign::Bottom => VerticalAlign::Bottom,
    };

    ((x, y), Layout::default_wrap().h_align(h).v_align(v))
}


/// Standard font directories for this platform, most specific first, so a
/// user-installed font beats a system one of the same name.
fn font_dirs() -> Vec<std::path::PathBuf> {
    let home = std::env::var("HOME").ok().map(std::path::PathBuf::from);
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();

    if cfg!(target_os = "macos") {
        if let Some(h) = &home {
            dirs.push(h.join("Library/Fonts"));
        }
        dirs.push("/Library/Fonts".into());
        dirs.push("/System/Library/Fonts".into());
        // Where macOS keeps Arial, Times New Roman and the rest of the
        // names people actually type.
        dirs.push("/System/Library/Fonts/Supplemental".into());
    } else if cfg!(target_os = "windows") {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            dirs.push(std::path::PathBuf::from(local).join("Microsoft/Windows/Fonts"));
        }
        dirs.push("C:/Windows/Fonts".into());
    } else {
        if let Some(h) = &home {
            dirs.push(h.join(".local/share/fonts"));
            dirs.push(h.join(".fonts"));
        }
        dirs.push("/usr/local/share/fonts".into());
        dirs.push("/usr/share/fonts".into());
    }
    dirs
}

/// `Arial`, `arial`, `Arial Black` and `arialblack` all match `Arial.ttf`.
///
/// Matching is on the *filename*, not the family name recorded inside the
/// font. Reading the real family would need a font database dependency; for
/// an overlay, filenames cover the names anyone types and cost nothing.
fn font_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Depth-limited search for a font file whose stem matches `name`.
fn find_font_file(name: &str) -> Option<std::path::PathBuf> {
    let want = font_key(name);
    let exts = ["ttf", "otf", "ttc", "otc"];

    fn walk(dir: &std::path::Path, depth: usize, out: &mut Vec<std::path::PathBuf>) {
        if depth == 0 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, depth - 1, out);
            } else {
                out.push(p);
            }
        }
    }

    for dir in font_dirs() {
        let mut files = Vec::new();
        // 3 is enough for Linux's /usr/share/fonts/truetype/dejavu nesting
        // without walking an entire home directory by accident.
        walk(&dir, 3, &mut files);
        for p in files {
            let is_font = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| exts.contains(&e.to_ascii_lowercase().as_str()))
                .unwrap_or(false);
            if !is_font {
                continue;
            }
            if p.file_stem().and_then(|s| s.to_str()).map(font_key).as_deref() == Some(&want) {
                return Some(p);
            }
        }
    }
    None
}

/// DejaVu Sans: the HUD's font unless the config names another, and the UI's
/// last fallback, for the arrows and symbols egui's own fonts lack (`→`,
/// `⌥`, `●`). One copy for both.
pub(crate) static DEJAVU_SANS: &[u8] = include_bytes!("../../res/DejaVuSans.ttf");

/// The HUD font: `config.hud.font` if it resolves, otherwise the built-in one.
///
/// Accepts either a path or a font name -- `"Arial"` and
/// `"/Library/Fonts/Arial.ttf"` both work. A path is anything that exists on
/// disk; everything else is looked up by name in the platform's font
/// directories.
///
/// A font that will not resolve warns and falls back rather than returning
/// `None`. Losing the whole HUD because a name was mistyped would hide the
/// counters a long run is being watched by, which is worse than the wrong
/// typeface.
fn hud_font(spec: &str) -> Option<wgpu_text::glyph_brush::ab_glyph::FontArc> {
    use wgpu_text::glyph_brush::ab_glyph::{FontArc, FontVec};

    let builtin = || FontArc::try_from_slice(DEJAVU_SANS).ok();

    if spec.is_empty() {
        return builtin();
    }

    let path = if std::path::Path::new(spec).exists() {
        Some(std::path::PathBuf::from(spec))
    } else {
        find_font_file(spec)
    };

    let Some(path) = path else {
        eprintln!(
            "hud_font: no font named {spec:?} in {:?}, using built-in",
            font_dirs()
        );
        return builtin();
    };

    match std::fs::read(&path) {
        Ok(bytes) => {
            // `.ttc`/`.otc` are collections; take the first face.
            match FontVec::try_from_vec(bytes.clone())
                .or_else(|_| FontVec::try_from_vec_and_index(bytes, 0))
                .map(FontArc::from)
            {
                Ok(font) => Some(font),
                Err(e) => {
                    eprintln!("hud_font: {path:?} is not a usable font ({e}), using built-in");
                    builtin()
                }
            }
        }
        Err(e) => {
            eprintln!("hud_font: cannot read {path:?} ({e}), using built-in");
            builtin()
        }
    }
}

type HudBrush = wgpu_text::TextBrush<wgpu_text::glyph_brush::ab_glyph::FontArc>;

pub struct Window {
    /// Draws `Simulation::hud` over the swapchain. `None` if the font would
    /// not load, which is not worth failing a run over.
    pub hud: Option<HudBrush>,
    /// For `hud.antialias` off: made the first time it is.
    text_layer: Option<super::pass::text_layer::TextLayer>,
    /// A second brush on the same font, for a vertical colour bar's
    /// caption: a brush has one projection, and this one's is turned
    /// (`caption_matrix`).
    hud_turned: Option<HudBrush>,
    pub window: Arc<winit::window::Window>,
    pub instance: wgpu::Instance,
    pub surface: wgpu::Surface<'static>,
    /// The last frames' submissions, so the loop can wait for the GPU to be
    /// at most two frames behind; see `render`.
    frame_submissions: std::collections::VecDeque<wgpu::SubmissionIndex>,
    /// In a page, which cannot wait as `render_tail` does: the turns whose
    /// work the GPU has not finished, counted up as a turn ends and down as
    /// the GPU says it is done, and how long it has lately taken over one
    /// (`count_in_flight`, `gpu_backlogged`).
    #[cfg(target_arch = "wasm32")]
    in_flight: Arc<std::sync::Mutex<InFlight>>,
    /// A traced frame being drawn in bands, a band a turn of the loop
    /// (`render`, `render_continue`); `None` between frames.
    banded: Option<Banded>,
    /// How long a traced frame's bodies took the GPU, last measured: how many
    /// bands the next is cut into, each about `BAND_MS`.
    traced_ms: f64,
    /// This frame's light measured (`config.photometry`): the iteration it
    /// is drawn at and a pixel's area, set in `update`, taken by `render`.
    photometry_tag: Option<(u64, f64)>,
    /// Photometry asked of a perspective camera, said once.
    photometry_warned: bool,
    /// Telescope frames asked of this frame, set in `update`, taken by
    /// `render`.
    telescope_requests: Vec<super::telescope::Request>,
    /// A traced frame drawn whole, being timed: when it was sent, and when the
    /// GPU finished it, set by the queue's callback.
    traced_probe: Option<(web_time::Instant, std::sync::Arc<std::sync::Mutex<Option<web_time::Instant>>>)>,
    /// The image as it was before a banded frame began, shown while it is
    /// drawn (`display`).
    held: Option<wgpu::Texture>,
    /// The bodies whose per-facet shadows the frame is asked for -- set by
    /// the app as it begins one, from `access_shadow_map` and
    /// `sim.request_facet_shadow` -- and their answers once it is drawn
    /// (`take_facet_results`).
    pub facet_wanted: Vec<usize>,
    facet_results: Vec<(usize, Vec<f32>)>,
    /// Buffers a body's per-facet lit fractions are written into each frame on the GPU, nothing read back
    /// (`sim.shadows_into`), set by the app as it begins one; the pass that turns the answers into them.
    pub facet_targets: Vec<(usize, wgpu::Buffer)>,
    facet_lit: Option<crate::app::facet_lit::FacetLit>,
    /// Ray-traced per-facet shadows in the UI app, a range of facets a turn
    /// of the loop (`raytrace::FacetPass`): the bodies to go, the one in
    /// hand, the answers so far.
    facet_job: Option<(std::collections::VecDeque<usize>, Option<super::raytrace::FacetPass>, Vec<(usize, Vec<f32>)>)>,
    /// The GPU's time per facet of the rays' query, last measured.
    facet_ms_per_facet: f64,
    /// The frame being drawn may be drawn over turns of the loop (`render`).
    bands_now: bool,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface_config: wgpu::SurfaceConfiguration,
    /// What everything is drawn in: the surface's format, or in a browser,
    /// whose canvas offers no sRGB format, the sRGB view of it -- the colours
    /// encoded as the desktop's sRGB surface encodes them.
    pub format: wgpu::TextureFormat,
    /// What the UI is drawn in: the surface without sRGB where it can be,
    /// so that egui blends in the display's space (see `Window::new`).
    pub ui_format: wgpu::TextureFormat,
    pub is_surface_configured: bool,

    /// Tick labels for the axes, in world space. Projected to screen at draw
    /// time rather than stored as pixels, since the camera moves.
    pub axes_labels: Vec<super::axes::Label>,

    /// Where the pointer is inside the *image*, in its pixels, or `None` when
    /// it is off it. Written by `App` before each update, because the cursor
    /// arrives on window events and the editor letterboxes the scene inside a
    /// panel -- neither of which the window knows about.
    pub pointer: Option<(f32, f32)>,

    /// The navigation gizmo as laid out this frame, kept so a click can be
    /// tested against exactly what was drawn.
    pub gizmo: Option<super::gizmo::Gizmo>,
    /// Its `X`, `Y`, `Z` letters: text, centre in image pixels, colour. Their
    /// own list rather than joining the axis labels, because each carries its
    /// own alpha -- a letter is dimmed with the ball it sits on.
    gizmo_labels: Vec<(String, (f32, f32), [f32; 4])>,

    /// Where the bar landed, in pixels `(left, top, width, height)`, so the
    /// tick labels can be placed against it. `None` when it is off.
    pub colorbar_px: Option<(f32, f32, f32, f32)>,
    /// The data's lowest and highest value, for `colorbar.min_max`: found
    /// with the bar's layout, named with its text.
    colorbar_extremes: Option<(f32, f32)>,

    // 0: white cube
    // 1..: loaded by user in app.simulation.bodies
    pub meshes: Vec<super::gpu::MeshBuffer>,

    // Parallel to `meshes`: `Some` where a body supplied a lower-resolution
    // shadow stand-in, `None` to fall back to the entry in `meshes`. Same
    // indexing (element 0 is the light cube), so the shadow pass can pick
    // per body without a second lookup.
    pub shadow_meshes: Vec<Option<super::gpu::MeshBuffer>>,

    // Per shadow layer, the indices into `meshes` drawn into it this frame:
    // the bodies whose bounds can reach the layer's frustum at all. Filled
    // in `update` beside the layer's fit; see `aabb_may_hit_frustum`.
    pub shadow_casters: Vec<Vec<usize>>,
    // Per shadow layer, with the Sun a disc, the other bodies where its own
    // body casts into it too: drawn into a slice of their own after the
    // layers (`light.apart`), so that neither hides the other from the map
    // where one stands in front of the other. Empty where they share it.
    pub shadow_others: Vec<Vec<usize>>,
    // Each layer's first surface, bound for drawing its second depth layer
    // (`shadow::Pass::peel`); made as wanted, dropped with the passes.
    peel_groups: Vec<wgpu::BindGroup>,
    // `shadows.cache`: what each layer was drawn with, and whether this frame
    // keeps it rather than drawing it again; and what the layers were all
    // drawn under, a change of which drops them all.
    shadow_cache: Vec<Option<LayerCache>>,
    shadow_cache_under: Option<CacheUnder>,
    shadow_reuse: Vec<bool>,
    // Counts the times the meshes were sent to the GPU again
    // (`sync_meshes`): a kept layer of older meshes is dropped.
    mesh_epoch: u64,
    // Counts the times a body's colours were sent again: a reference image
    // of the old ones is begun again.
    colors_epoch: u64,
    /// The shadow array's side as allocated: `shadows.resolution`, or less
    /// where that did not fit in the GPU's memory (`shadow_array_that_fits`).
    /// What every fit and lookup uses.
    shadow_resolution: u32,
    /// The side the array was last asked for (`shadow_side`), so one that did
    /// not fit is not asked for again every frame.
    shadow_requested: u32,
    /// The bodies' acceleration structures, on a device with ray queries
    /// (`shadows.method` "rays"); `None` without them.
    raytrace: Option<super::raytrace::RayTracing>,
    /// This frame's rays (`shadows.method` "rays") where the device can, and its rays per
    /// point across the disc: what the per-facet query traces.
    rays: bool,
    ray_samples: u32,
    ray_probe: u32,
    /// The rays guided by the maps this frame (`shadows.ray_guide`): the maps
    /// drawn as well, the disc's rays traced only where they see a penumbra
    /// can be.
    ray_guided: bool,
    /// When the scene was last drawn: for the app to leave a paused scene
    /// undrawn while nothing changes.
    pub last_drawn: web_time::Instant,
    /// The image's target it was drawn into (`render_generation`): one made
    /// since, by a resize or a rebuild, holds nothing yet.
    pub drawn_generation: u64,
    /// Said once that rays (`shadows.method` "rays") cannot be had.
    rays_refused: bool,

    pub uniforms: super::uniform::Uniforms,
    pub passes: super::pass::Passes,
    /// The MSAA sample counts this GPU has, asked once, for every rebuild.
    msaa: super::pass::render::MsaaSupport,

    /// What the surface supports, kept from creation so `vsync` can be
    /// changed without an adapter to re-query.
    present_modes: Vec<wgpu::PresentMode>,

    /// Bumped whenever `render_texture` is replaced.
    ///
    /// The editor hands that texture to egui once and keeps the handle, and a
    /// handle to a freed texture samples black. Size alone does not say --
    /// `rebuild_passes` makes a *new* texture at the *same* size, which is
    /// what a script setting `render_back_face` does, and the viewport went
    /// black the moment it did.
    pub render_generation: u64,

    /// Size of the *scene* render target, in physical pixels.
    ///
    /// The same as the surface when the scene fills the window, which is
    /// every terminal run. The editor draws the scene into a panel smaller
    /// than the window, and then the two differ: everything about the image
    /// -- aspect ratio, the axes projection, where the colour bar sits, what
    /// an exported frame measures -- follows this, while the swapchain and
    /// the UI drawn on it follow `surface_config`.
    pub render_size: (u32, u32),

    pub export_frame: bool,
    pub frame_exporter: super::gpu::FrameExporter,

    // Built lazily: most runs never ask for a per-facet shadow query, and
    // compiling the compute pipeline is not free.
    /// Facet indices already projected to screen pixels, built in `update`
    /// where the simulation is in scope and drawn in `render` where it is
    /// not -- the same split the axis labels use.
    facet_labels: Vec<(String, (f32, f32))>,

    // Same lazy treatment: the ID pass allocates two full-resolution
    // textures, which is wasted on any run that never asks for one.
    pub facet_id: Option<super::facet_id::FacetIdPass>,

    // Built on first use, like the other query passes: it allocates an atlas
    // and a weight texture that most runs never need.
    pub hemicube: Option<super::hemicube::Hemicube>,

    /// Iteration of the last `update`, so a readback can say which frame it
    /// belongs to -- it lands a frame or two after the one it timed.
    pub last_iteration: usize,

    /// Per-pass GPU timings. `None` where the adapter has no timestamp
    /// queries, which is a real possibility rather than an error.
    pub timer: Option<super::gpu_timing::GpuTimer>,
    /// `config.debug.gpu_timing` as the last `render` had it, for the facets'
    /// passes, which run after it without the config (`begin_facets`).
    pub timing: bool,
    /// What the last readback said. One frame behind, by construction.
    pub timings: super::gpu_timing::Timings,
    pub occlusion: super::occlusion::Counts,

    // Body model matrices as of the last `update`. The facet shadow query
    // needs the same transform the shadow map was built with, and it is
    // called from outside the borrow of `Simulation`.
    pub last_body_mats: Vec<Mat4>,
}

/// A window's GPU: what has to be waited for before it can draw. The desktop
/// blocks on it; a page in the browser cannot, and gets it back as an event
/// of its loop (`App::user_event`).
pub struct Gpu {
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    ray_query: bool,
}

impl Window {
    pub async fn new(
        display: winit::event_loop::OwnedDisplayHandle,
        window: Arc<winit::window::Window>,
        config: &crate::app::config::Config,
        // The window's own settings -- `vsync` is a property of the surface,
        // not of the scene drawn into it.
        app: &crate::app::config::AppConfig,
        simulation: &crate::app::simulation::Simulation,
    ) -> Self {
        let gpu = Self::gpu(display, window.clone()).await;
        Self::with_gpu(gpu, window, config, app, simulation)
    }

    pub async fn gpu(display: winit::event_loop::OwnedDisplayHandle, window: Arc<winit::window::Window>) -> Gpu {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(
            Box::new(display),
        ));
        let surface = instance.create_surface(window.clone()).unwrap();

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptionsBase {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
                // wgpu 30. Off: bucketing rounds reported limits down to
                // coarse tiers to reduce fingerprinting, which is a browser
                // concern, and this is trusted native code.
                apply_limit_buckets: false,
            })
            .await
            .unwrap();

        // The adapted above isn't guaranteed to work on all devices.
        // In such case, use the adapter auto selection below.
        // let adapter = instance
        //     .enumerate_adapters(wgpu::Backends::all())
        //     .await.iter()
        //     .filter(|adapter| {
        //         adapter.is_surface_supported(&surface)
        //     })
        //     .next()
        //     .unwrap();

        let mut features_wgpu = wgpu::FeaturesWGPU::empty();

        // The GPU's own MSAA sample counts beyond the 1 and 4 WebGPU
        // guarantees -- 2, 8 -- where it has them (`MsaaSupport`): a texture
        // of those counts is refused without this.
        if adapter
            .features()
            .contains(wgpu::Features::from(wgpu::FeaturesWGPU::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES))
        {
            features_wgpu.insert(wgpu::FeaturesWGPU::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
        }
        // features_wgpu.insert(wgpu::FeaturesWGPU::POLYGON_MODE_LINE);

        let mut features_webgpu = wgpu::FeaturesWebGPU::empty();
        // features_webgpu.insert(wgpu::FeaturesWebGPU::DEPTH32FLOAT_STENCIL8);

        // Per-pass GPU timings, when the adapter offers them. Requested
        // rather than required: asking for a feature the adapter lacks fails
        // `request_device` outright, and a machine that cannot time its
        // passes should still be able to draw them.
        if adapter
            .features()
            .contains(wgpu::Features::from(wgpu::FeaturesWebGPU::TIMESTAMP_QUERY))
        {
            features_webgpu.insert(wgpu::FeaturesWebGPU::TIMESTAMP_QUERY);
        }

        // A few bytes set per draw, for a level-of-detail cut's draws to say
        // where their triangles start (`gpu::LodBuffers`). Same policy: a
        // device without them draws every mesh whole.
        if adapter
            .features()
            .contains(wgpu::Features::from(wgpu::FeaturesWebGPU::IMMEDIATES))
        {
            features_webgpu.insert(wgpu::FeaturesWebGPU::IMMEDIATES);
        }

        // The facet of a fragment, for drawing a flat mesh indexed over its
        // shared vertices (`mesh_shadow.wgsl`). Same policy: taken when
        // offered, and the shader has a non-indexed fallback without it.
        if adapter
            .features()
            .contains(wgpu::Features::from(wgpu::FeaturesWebGPU::PRIMITIVE_INDEX))
        {
            features_webgpu.insert(wgpu::FeaturesWebGPU::PRIMITIVE_INDEX);
        }

        // Rays traced from shaders, for `shadows.method` "rays" (`raytrace`). Same
        // policy: taken when offered -- Vulkan, Metal on macOS 15+; DX12 only
        // with DXC, which the default compiler choice does not find here, so
        // on Windows it is Vulkan that has them. Experimental in wgpu, hence
        // the opt-in below.
        let ray_query = super::raytrace::supported(&adapter);
        if ray_query {
            features_wgpu.insert(wgpu::FeaturesWGPU::EXPERIMENTAL_RAY_QUERY);
        }

        // Features::NON_FILL_POLYGON_MODE
        // Features::POLYGON_MODE_LINE
        // Features::POLYGON_MODE_POINT
        // Features::DEPTH_CLIP_CONTROL
        // Requires Features::CONSERVATIVE_RASTERIZATION

        // Default::default() for required_limits is wgpu::Limits::default(),
        // the conservative cross-backend-safe limits (e.g. 256 MiB max
        // buffer size) -- too small for full-resolution shape models
        // (unflattened Didymos alone needs a ~717 MB vertex buffer), and
        // needlessly so, since native backends (Metal here) typically
        // support far larger buffers. Request the adapter's actual limits
        // instead.
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_features: wgpu::Features {
                    features_wgpu,
                    features_webgpu,
                },
                required_limits: adapter.limits(),
                // SAFETY: wgpu's experimental features may have bugs and
                // change between releases; only ray queries are asked for,
                // and only used with the rays (`shadows.method` "rays").
                experimental_features: if ray_query {
                    unsafe { wgpu::ExperimentalFeatures::enabled() }
                } else {
                    wgpu::ExperimentalFeatures::disabled()
                },
                ..Default::default()
            })
            .await
            .unwrap();
        Gpu { instance, surface, adapter, device, queue, ray_query }
    }

    pub fn with_gpu(
        gpu: Gpu,
        window: Arc<winit::window::Window>,
        config: &crate::app::config::Config,
        app: &crate::app::config::AppConfig,
        simulation: &crate::app::simulation::Simulation,
    ) -> Self {
        let Gpu { instance, surface, adapter, device, queue, ray_query } = gpu;
        let raytrace = ray_query.then(|| super::raytrace::RayTracing::new(&device, &queue));

        let caps = surface.get_capabilities(&adapter);

        let surface_format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);
        #[cfg(target_arch = "wasm32")]
        let format = surface_format.add_srgb_suffix();
        #[cfg(not(target_arch = "wasm32"))]
        let format = surface_format;

        // The UI's own view of the surface: not sRGB, so that egui blends its
        // text's edges and its tints in the display's space, as Blender does
        // -- through an sRGB view the blending was in linear light, and the
        // UI read washed out beside Blender's (the user: "looks a bit washed
        // or fade compared to the vibrant UI of Blender"). A browser's canvas
        // is not sRGB itself; a desktop's surface gets the second view where
        // the device allows one (`SURFACE_VIEW_FORMATS`: Vulkan without
        // `VK_KHR_swapchain_mutable_format` does not), and keeps the sRGB one
        // otherwise.
        let ui_format = if !surface_format.is_srgb() {
            surface_format
        } else if adapter.get_downlevel_capabilities().flags.contains(wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS) {
            surface_format.remove_srgb_suffix()
        } else {
            format
        };

        if config.debug.window {
            println!("{:?} (the UI: {:?})", format, ui_format);
        }

        let msaa = super::pass::render::MsaaSupport::of(&adapter, &device, format);

        let size = window.inner_size();

        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            format: surface_format,
            width: size.width,
            height: size.height,
            present_mode: pick_present_mode(&caps, app.vsync),
            color_space: wgpu::SurfaceColorSpace::Auto,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: [format, ui_format].into_iter().filter(|f| *f != surface_format).collect(),
        };

        // List of supported configurations by the adapter, device, surface.
        if config.debug.window {
            let info = adapter.get_info();
            println!(
                "[WINDOW] adapter {:?} {:?} backend {:?} driver {:?}",
                info.name, info.device_type, info.backend, info.driver
            );
            println!("[WINDOW] adapter features: {}", adapter.features());
            println!("[WINDOW] device features: {}", device.features());
            println!("[WINDOW] msaa sample counts: {:?}", msaa.counts);
            println!(
                "[WINDOW] surface capabilities present modes: {:?}",
                caps.present_modes
            );
        }

        // Before the meshes, which each need a bind group made from it, and
        // before `Uniforms`, which ends up owning it.
        let mesh_attrs_layout = super::gpu::mesh_attrs_layout(&device);

        let mut meshes = vec![];

        // TODO: ADD COLOR PER MESH?
        // InstanceInput is full in location (16)
        // need to move that to uniform or something else

        meshes.push(super::gpu::MeshBuffer::new_static(
            &device,
            &mesh_attrs_layout,
            crate::meshes::cube::POSITIONS,
            crate::meshes::cube::INDICES,
            &super::gpu::InstanceInput::default(),
        ));

        // Element 0 pairs with the light cube, which the shadow pass skips.
        let mut shadow_meshes: Vec<Option<super::gpu::MeshBuffer>> = vec![None];

        let mut warned_wireframe = false;

        for body in &simulation.bodies {
            if let Some(mesh) = body.mesh.as_ref() {
                let mesh = mesh.borrow();

                // The wireframe recovers barycentrics from vertex_index,
                // which only holds for flat (non-indexed) meshes. Say so
                // once rather than silently dropping the overlay.
                if config.wireframe.mode != 0 && !mesh.is_flat() && !warned_wireframe {
                    warned_wireframe = true;
                    println!(
                        "[WINDOW] wireframe needs flat meshes (load with flatten=True); \
                         smooth meshes render shaded only"
                    );
                }

                if config.debug.window_mesh {
                    for p in &mesh.positions {
                        println!("v: {}", p);
                    }
                    println!("indices: {:?}", &mesh.indices);
                    println!("mat: {:?}", body.mat);
                }

                let instance = super::gpu::InstanceInput::new(body.mat);

                meshes.push(super::gpu::MeshBuffer::new(
                    &device,
                &queue,
            &mesh_attrs_layout,
                    &mesh,
                    &instance,
                ));

                shadow_meshes.push(body.shadow_mesh.as_ref().map(|shadow| {
                    let shadow = shadow.borrow();
                    super::gpu::MeshBuffer::new(
                        &device,
                &queue,
            &mesh_attrs_layout,
                        &shadow,
                        &instance,
                    )
                }));
            }
        }

        /*
        let texture = super::gpu::Texture::new_image_from_bytes(
            &device,
            &queue,
            include_bytes!("../../res/happy-tree.png"),
        );
        let textures = vec![texture];
        */

        let mut globals = build_globals(config, None, (0.0, 1.0), (surface_config.width, surface_config.height));
        camera_view(&mut globals, &simulation.camera);
        let globals = super::gpu::UniformBuffer::new(&device, globals);

        let camera = super::uniform::Camera {
            view_proj: simulation
                .camera
                .view_proj(size.width as Float / size.height as Float)
                .unwrap()
                .single(),
        };

        // Light needsmto be optimized in pos/proj znear/far/side
        // to have optimized shadow mapping resolution and reduce bias effects.

        let light = super::uniform::Light {
            view_proj: simulation
                .sun
                // .view_proj(size.width as Float / size.height as Float)
                .view_proj(1.0)
                .unwrap()
                .single(),

            pos: simulation.sun.pos.single(),
            color: (super::gpu::color_vec3(&config.light.color) * config.light.exposure as Float).single(),
            ..Default::default()
        };

        let view = super::gpu::UniformBuffer::new(&device, super::uniform::View { camera, light });

        // One layer per body, so each gets a shadow map aimed at it and sized
        // to it. Allocated at the body count and grown as bodies arrive, not
        // at the cap: eight layers at 8192 are 2.1 GB whatever the scene, and
        // a two-body scene uses two. See `shadow_layers_wanted`.
        let (shadow, shadow_resolution) =
            shadow_array_that_fits(&device, config.shadows.resolution, shadow_layers_wanted(config, simulation.bodies.len()));

        let colormap = super::gpu::UniformBuffer::new(
            &device,
            super::uniform::Colormap::default(),
        );

        let bar = super::gpu::UniformBuffer::new(&device, super::uniform::Bar::default());

        let uniforms = super::uniform::Uniforms {
            globals,
            view,
            shadow,
            colormap,
            bar,
            layer_select: super::uniform::LayerSelect::new(&device),
            frame: super::uniform::frame_layout(&device),
            mesh_attrs: mesh_attrs_layout,
        };

        // The image's own size when one is pinned, from the first frame: taken
        // as the window's here, a size set before the window opened was never
        // applied -- the live config takes what it finds at the start as done.
        let render_size = image_size(config, (surface_config.width, surface_config.height));
        // Traced from the start only if rays are wanted already (`traced`).
        let traced = raytrace.as_ref().filter(|_| rays_wanted(config));
        let mut passes = super::pass::Passes::new(
            &device,
            format,
            &config,
            &uniforms,
            render_size,
            &msaa,
            traced.map(|r| &r.image_layout),
            config.shadows.method == crate::app::config::ShadowMethod::Reference,
            config.response.enabled,
            config.stretch_on(),
        );
        passes.bindings.rays = traced.map(|r| r.image_group.clone());

        // The font is embedded rather than read from `res/`, so the overlay
        // works from any working directory. A font that will not load leaves
        // the overlay off rather than failing the run.
        let font = hud_font(&config.hud.font);
        let build = |font| {
            wgpu_text::BrushBuilder::using_font(font).build(
                &device,
                surface_config.width,
                surface_config.height,
                format,
            )
        };
        let hud = font.clone().map(build);
        let hud_turned = font.map(build);

        let timer = super::gpu_timing::GpuTimer::new(&device, &queue);

        Self {
            window,
            instance,
            surface,
            frame_submissions: std::collections::VecDeque::new(),
            #[cfg(target_arch = "wasm32")]
            in_flight: Default::default(),
            banded: None,
            traced_ms: 0.0,
            photometry_tag: None,
            photometry_warned: false,
            telescope_requests: Vec::new(),
            traced_probe: None,
            held: None,
            facet_wanted: Vec::new(),
            facet_results: Vec::new(),
            facet_targets: Vec::new(),
            facet_lit: None,
            facet_job: None,
            facet_ms_per_facet: 1e-4,
            bands_now: false,
            device,
            queue,
            surface_config,
            format,
            ui_format,
            is_surface_configured: false,
            axes_labels: Vec::new(),
            pointer: None,
            gizmo: None,
            gizmo_labels: Vec::new(),
            colorbar_px: None,
            colorbar_extremes: None,

            meshes,
            shadow_meshes,
            shadow_casters: Vec::new(),
            shadow_others: Vec::new(),
            peel_groups: Vec::new(),
            shadow_cache: Vec::new(),
            shadow_cache_under: None,
            shadow_reuse: Vec::new(),
            mesh_epoch: 0,
            colors_epoch: 0,
            shadow_resolution,
            shadow_requested: config.shadows.resolution,
            raytrace,
            rays: false,
            ray_samples: 1,
            ray_probe: 0,
            ray_guided: false,
            last_drawn: web_time::Instant::now(),
            drawn_generation: 0,
            rays_refused: false,
            uniforms,
            passes,
            msaa,
            present_modes: caps.present_modes.clone(),
            render_generation: 0,
            render_size,

            export_frame: false,
            frame_exporter: super::gpu::FrameExporter::new(
                config.export.dir.clone(),
                config.export.sync,
                config.export.max_queued as usize,
            ),

            timer,
            timing: false,
            timings: Default::default(),
            occlusion: Default::default(),
            last_iteration: 0,

            facet_labels: Vec::new(),
            facet_id: None,
            hemicube: None,
            last_body_mats: vec![],
            hud,
            hud_turned,
            text_layer: None,
        }
    }

    /// Occluded fraction per facet for `body` (index into
    /// `simulation.bodies`), read back from the current shadow map.
    ///
    /// Reads the shadow map as it stands after the last rendered frame, so
    /// call it after at least one frame has been drawn for the epoch you
    /// care about. Blocking -- see `penumbra::Pass::facets`.
    ///
    /// Always queries the full-resolution render mesh, never the coarser
    /// `shadow_path` proxy: the proxy decides what the *map* contains, but
    /// the answer is wanted per real facet.
    pub fn facet_shadow_fractions(&mut self, body: usize) -> Vec<f32> {
        // As the image has it, whatever the Sun and the filter
        // (`penumbra::Pass::facets`): the model takes the shadows the user
        // chose.
        let Some(mesh) = self.meshes.get(1 + body) else {
            return vec![];
        };
        // Traced, with `shadows.method` "rays" where the device can.
        if self.rays {
            if let Some(rt) = self.raytrace.as_ref() {
                let light = &self.uniforms.view.uniform.light;
                let sun = [light.pos.x as f32, light.pos.y as f32, light.pos.z as f32];
                // Guided, the maps say first where the disc is traced.
                let guide = self
                    .ray_guided
                    .then(|| self.passes.penumbra.facet_guide(&self.device, &self.queue, &self.passes.bindings, mesh, self.timer.as_ref().filter(|_| self.timing)))
                    .flatten();
                return rt.facet_shadows(
                    &self.device,
                    &self.queue,
                    body,
                    mesh,
                    sun,
                    light.sun_radius,
                    self.ray_samples,
                    self.ray_probe,
                    guide.as_ref(),
                    self.timer.as_ref().filter(|_| self.timing),
                );
            }
        }
        #[cfg(target_arch = "wasm32")]
        return self.passes.penumbra.facets_later(&self.device, &self.queue, &self.passes.bindings, body, mesh, self.timer.as_ref().filter(|_| self.timing));
        #[cfg(not(target_arch = "wasm32"))]
        self.passes.penumbra.facets(&self.device, &self.queue, &self.passes.bindings, mesh, self.timer.as_ref().filter(|_| self.timing))
    }

    /// Facet index per pixel from the camera's point of view, plus the index
    /// offset applied to each body.
    ///
    /// Renders the scene again through the same view matrix into an integer
    /// target and reads it back. Costs a second geometry pass and a blocking
    /// readback, so it is meant for the frames a product is wanted from, not
    /// for every frame of a long run.
    pub fn facet_id_map(&mut self) -> (Vec<u32>, Vec<u32>, u32, u32) {
        let (w, h) = self.render_size;
        if self.facet_id.is_none() {
            self.facet_id = Some(super::facet_id::FacetIdPass::new(
                &self.device,
                &self.uniforms.view.layout,
                w,
                h,
            ));
        }
        let pass = self.facet_id.as_mut().unwrap();
        pass.resize(&self.device, w, h);

        let camera_bind_group = self.uniforms.view.bind_group(&self.device);
        let (pixels, offsets) = pass.render_and_read(
            &self.device,
            &self.queue,
            &camera_bind_group,
            &self.meshes[1..],
        );
        (pixels, offsets, w, h)
    }

    /// The thermal image (`sim.request_thermal_image`): each pixel the radiance of the facet it sees, from
    /// `source`, on the GPU, then read back; `(pixels, width, height)`. A source on the GPU is put together there,
    /// each body's block where the facet-id pass numbers its facets.
    pub fn thermal_image(&mut self, source: &crate::app::simulation::ThermalSource) -> Option<(Vec<f32>, u32, u32)> {
        use wgpu::util::DeviceExt;
        let (w, h) = self.render_size;
        if self.facet_id.is_none() {
            self.facet_id = Some(super::facet_id::FacetIdPass::new(&self.device, &self.uniforms.view.layout, w, h));
        }
        let total: u64 = self.meshes[1..].iter().map(|m| m.n_facets() as u64).sum();
        let (buffer, stride, band) = match source {
            crate::app::simulation::ThermalSource::Host(values) => {
                if values.len() as u64 != total {
                    return None;
                }
                let b = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("thermal image radiance"),
                    contents: bytemuck::cast_slice(values),
                    usage: wgpu::BufferUsages::STORAGE,
                });
                (b, 1, 0)
            }
            crate::app::simulation::ThermalSource::Gpu { parts, band } => {
                let bands = parts.first().map_or(1, |p| p.2);
                if parts.iter().map(|p| p.1 as u64).sum::<u64>() != total || parts.iter().any(|p| p.2 != bands) || *band >= bands {
                    return None;
                }
                let b = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("thermal image radiance"),
                    size: 4 * total.max(1) * bands as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("thermal image radiance") });
                let mut at = 0u64;
                for (part, n, nb) in parts {
                    let size = 4 * *n as u64 * *nb as u64;
                    encoder.copy_buffer_to_buffer(part, 0, &b, at, size);
                    at += size;
                }
                self.queue.submit(Some(encoder.finish()));
                (b, bands, *band)
            }
        };
        let pass = self.facet_id.as_mut().unwrap();
        pass.resize(&self.device, w, h);
        let camera_bind_group = self.uniforms.view.bind_group(&self.device);
        let pixels = pass.thermal_image(&self.device, &self.queue, &camera_bind_group, &self.meshes[1..], &buffer, stride, band);
        Some((pixels, w, h))
    }

    /// The facet under one pixel of the render target.
    ///
    /// The same second geometry pass `facet_id_map` costs, with a single texel
    /// coming back instead of the whole framebuffer -- which is what makes the
    /// pass usable for a click rather than only for a data product. Returns
    /// the raw id (`1 + offsets[body] + facet`, `None` where nothing was
    /// drawn) and the offsets to decode it with.
    pub fn facet_id_at(&mut self, x: u32, y: u32) -> (Option<u32>, Vec<u32>) {
        let (w, h) = self.render_size;
        if self.facet_id.is_none() {
            self.facet_id = Some(super::facet_id::FacetIdPass::new(
                &self.device,
                &self.uniforms.view.layout,
                w,
                h,
            ));
        }
        let pass = self.facet_id.as_mut().unwrap();
        pass.resize(&self.device, w, h);

        let camera_bind_group = self.uniforms.view.bind_group(&self.device);
        pass.read_at(
            &self.device,
            &self.queue,
            &camera_bind_group,
            &self.meshes[1..],
            x,
            y,
        )
    }

    /// View-factor rows for the given facets of `body`, by hemicube.
    ///
    /// Every loaded body is rendered into a shared index space, so one row
    /// carries the self view factors alongside the mutual ones. Returns
    /// `(rows, offsets, n_total)`; `rows` is row-major with entry
    /// `[i * n_total + j]` the fraction of energy leaving `facets[i]` that
    /// reaches global facet `j`, and `offsets[b]` is where body `b` starts.
    /// Occlusion is resolved by the depth test -- including by the *other*
    /// body, which is what makes a mutual eclipse block mutual heating.
    ///
    /// The CPU-side `mesh` is passed in rather than looked up: the window
    /// holds GPU buffers, and the facet centroids and normals the hemicubes
    /// are built from live on the simulation side. They are in that body's
    /// own frame, so the body's model matrix is applied here to place the
    /// hemicubes in the same world the meshes are drawn in.
    ///
    /// `near` matters more than it looks. It is tied to the smallest facet,
    /// because a near plane larger than a facet clips away that facet's
    /// immediate neighbours -- which are exactly the ones that dominate
    /// self-heating.
    pub fn hemicube_rows(
        &mut self,
        body: usize,
        mesh: &crate::mesh::Mesh,
        scene: Option<crate::mesh::Aabb>,
        facets: &[u32],
        resolution: u32,
        batch: u32,
    ) -> (Vec<f32>, Vec<u32>, u32) {
        if self.meshes.len() <= 1 + body {
            return (vec![], vec![], 0);
        }
        let model = self
            .last_body_mats
            .get(body)
            .copied()
            .unwrap_or(Mat4::IDENTITY);
        let normal_mat = crate::Mat3::from_mat4(model);

        let radius = mesh.bounds.radius().max(Float::EPSILON);
        let smallest = mesh
            .facets
            .iter()
            .map(|f| f.area)
            .fold(Float::INFINITY, Float::min)
            .max(Float::EPSILON)
            .sqrt();
        let near = (smallest * 1.0e-3).max(radius * 1.0e-7);

        // The far plane has to reach the whole scene, not just this body. A
        // companion sits at a distance set by the orbit, which for a small
        // secondary is many times its own radius: sizing `far` from the
        // requesting body alone put Didymos beyond Dimorphos's far plane at
        // the real 1.15 km separation, leaving a clipped remnant that read as
        // a mutual view factor 20x too small, and exactly zero past 1.5 km.
        // Measured against `(R/d)^2` over a separation sweep -- the falloff
        // now follows it instead of collapsing.
        //
        // Origins are spread over the body's surface rather than sitting at
        // its centre, so the reach is measured from the centre and the body's
        // own radius added back.
        let far = scene
            .map(|s| {
                let own = mesh.bounds.transform(&model);
                let c = own.center();
                let reach = s
                    .corners()
                    .iter()
                    .map(|p| (*p - c).length())
                    .fold(0.0 as Float, Float::max);
                (reach + own.radius()) * 1.01
            })
            .unwrap_or(0.0)
            .max(radius * 4.0);
        let proj = super::frame::perspective_rh_reversed(
            std::f64::consts::FRAC_PI_2 as Float,
            1.0,
            near,
            far,
        );

        let mut views = Vec::with_capacity(facets.len() * super::hemicube::FACES as usize);
        for &i in facets {
            let Some(facet) = mesh.facets.get(i as usize) else {
                continue;
            };
            let n = facet.normal.normalize_or_zero();
            if n.length_squared() < 0.5 {
                continue;
            }
            // Any tangent will do: the delta form factors are symmetric under
            // rotation about the normal, so the choice changes which side
            // face a given facet lands in, not the total.
            let helper = if n.x.abs() < 0.9 {
                crate::Vec3::X
            } else {
                crate::Vec3::Y
            };
            let t = n.cross(helper).normalize();
            let b = n.cross(t);

            // Lift off the surface so the facet does not fill its own
            // hemicube through depth fighting.
            let o = facet.pos + n * near * 2.0;
            let (o, n, t, b) = (
                model.transform_point3(o),
                (normal_mat * n).normalize_or_zero(),
                (normal_mat * t).normalize_or_zero(),
                (normal_mat * b).normalize_or_zero(),
            );
            for (dir, up) in [(n, t), (t, n), (-t, n), (b, n), (-b, n)] {
                views.push(proj * Mat4::look_to_rh(o, dir, up));
            }
        }

        if self.hemicube.is_none() {
            self.hemicube = Some(super::hemicube::Hemicube::new(
                &self.device,
                &self.queue,
                resolution,
                batch,
            ));
        }
        // Columns come from the shadow proxy where a body has one, rows from
        // the real mesh. The same asymmetry the shadow map exploits: what
        // fills a hemicube is a far-field quantity, so a decimated occluder is
        // as good, while the rows *are* the resolution being asked for.
        //
        // It is not a nicety at scale. The accumulator is
        // `batch * n_columns`, so putting Didymos on the 100k mesh took it
        // from 20 MB to 113 MB and a rebuild from 6 s to 110 s; with a 10k
        // proxy the columns stay at 10k however fine the rows get. Without
        // this the 3.1M mesh is unreachable for mutual heating -- each
        // Dimorphos facet would carry ~150,000 nonzeros.
        //
        // **The body's own columns stay at full resolution.** A proxy is only
        // valid for the companion. The hemicube origin sits on the real
        // surface, while the proxy deviates from it by about a facet, so a
        // fine facet ends up buried inside the coarse hull and sees it in
        // every direction: measured, Didymos's self view-factor row sum went
        // from 0.0011 to 0.3156 and its peak temperature from 352 K to 405 K.
        // That is the same near-field/far-field split that makes the shadow
        // proxy safe -- self view factors are dominated by immediate
        // neighbours, which is exactly what decimation removes.
        let columns: Vec<&super::gpu::MeshBuffer> = (1..self.meshes.len())
            .map(|i| {
                if i == 1 + body {
                    &self.meshes[i]
                } else {
                    self.shadow_meshes
                        .get(i)
                        .and_then(|s| s.as_ref())
                        .unwrap_or(&self.meshes[i])
                }
            })
            .collect();
        let hc = self.hemicube.as_mut().unwrap();
        hc.rows(&self.device, &self.queue, &columns, &views)
    }

    pub fn get_window(&self) -> &winit::window::Window {
        &self.window
    }

    pub fn configure_surface(&self) {
        // todo
    }

    /// The pointer to the window's middle, where the platform lets it be
    /// moved: neither a browser nor Wayland does, and the pointer stays.
    pub fn center_cursor(&self) {
        let width = self.surface_config.width;
        let height = self.surface_config.height;
        let mid = (width / 2, height / 2);
        let _ = self.window.set_cursor_position(winit::dpi::PhysicalPosition::new(mid.0, mid.1));
    }

    pub fn reset_cursor(&self) {
        self.center_cursor();
        self.window.set_cursor_visible(true);
        let _ = self.window.set_cursor_grab(winit::window::CursorGrabMode::None);
    }

    pub fn toggle_export_frame(&mut self) {
        self.export_frame = !self.export_frame;
    }

    pub fn resize(&mut self, width: u32, height: u32, config: &crate::app::config::Config) {
        // Windows reports Resized(0, 0) when the window is minimised, and
        // wgpu rejects a zero-area surface outright ("Both `Surface` width
        // and height must be non-zero"), which is a panic rather than an
        // error we could recover from. macOS does not do this, so a run that
        // is fine on the laptop dies here the moment anything minimises the
        // window -- it killed a phase 2 segment at step 105 of 1,309.
        //
        // Keep the last good configuration and wait: the window sends
        // another Resized with a real size when it is restored. Marking the
        // surface unconfigured makes the redraw path skip frames until then,
        // rather than drawing into a surface that no longer matches.
        if width == 0 || height == 0 {
            self.is_surface_configured = false;

            if config.debug.window {
                println!("[WINDOW] zero-area resize ({width}x{height}), likely minimised -- skipping reconfigure");
            }

            return;
        }

        self.surface_config.width = width;
        self.surface_config.height = height;
        self.surface.configure(&self.device, &self.surface_config);
        // Only when the image is following the window, which is the
        // default. A pinned `simulation.config.width` survives a resize --
        // that is the point of pinning it. The editor overrides this straight
        // afterwards with the viewport panel's size.
        if (config.image.width, config.image.height) == (0, 0) {
            self.render_size = (width, height);
        }
        self.render_generation += 1;

        // The targets at the image's size, which a pinned one keeps; at the
        // window's they threw it away at the first resize.
        let (w, h) = self.render_size;
        self.passes
            .render
            .resize(&self.device, self.format, w, h);
        self.passes.depth.resize(&self.device, w, h);

        let is_surface_configured = self.is_surface_configured;
        self.is_surface_configured = true;
        if !is_surface_configured && self.is_surface_configured {
            if config.debug.window {
                println!(
                    "[WINDOW] surface configured {}x{} physical, scale {:.2}, render {}x{}",
                    self.surface_config.width,
                    self.surface_config.height,
                    self.window.scale_factor(),
                    self.render_size.0,
                    self.render_size.1
                )
            }
        }
    }

    /// Render the scene at a size other than the window's.
    ///
    /// For the editor, whose viewport is a panel. Reallocates the colour,
    /// MSAA and depth targets, so it is guarded on an actual change --
    /// dragging a splitter would otherwise reallocate every frame.
    pub fn set_render_size(&mut self, width: u32, height: u32) {
        let (width, height) = (width.max(1), height.max(1));
        if self.render_size == (width, height) {
            return;
        }
        self.render_size = (width, height);
        self.passes
            .render
            .resize(&self.device, self.format, width, height);
        self.passes.depth.resize(&self.device, width, height);
        self.render_generation += 1;
    }

    /// Re-pick the present mode and reconfigure. Cheap: no GPU resource is
    /// recreated, only the swapchain's pacing changes.
    pub fn set_vsync(&mut self, vsync: bool) {
        self.surface_config.present_mode = pick_present_mode_from(&self.present_modes, vsync);
        self.surface.configure(&self.device, &self.surface_config);
    }

    /// Recompile every render pipeline against the current config.
    ///
    /// What `msaa` and `render_back_face` are baked into: sample count and
    /// cull mode are fixed at pipeline creation, so changing either means new
    /// pipelines. Costs a shader recompile -- fine on a settings change,
    /// not something to do per frame.
    ///
    /// Also the way a new shadow texture reaches the shaders: `Passes::new`
    /// rebuilds the bind groups, which is where the texture view is bound.
    pub fn rebuild_passes(&mut self, config: &crate::app::config::Config) {
        self.peel_groups.clear();
        // The main pass traces only while rays are wanted: its ray code,
        // there and unused, halved its speed on an M1 Pro
        // (`gpu::shader_for_traced`).
        let traced = self.raytrace.as_ref().filter(|_| rays_wanted(config));
        self.passes = super::pass::Passes::new(
            &self.device,
            self.format,
            config,
            &self.uniforms,
            self.render_size,
            &self.msaa,
            traced.map(|r| &r.image_layout),
            config.shadows.method == crate::app::config::ShadowMethod::Reference,
            config.response.enabled,
            config.stretch_on(),
        );
        self.passes.bindings.rays = traced.map(|r| r.image_group.clone());
        // `Passes::new` sizes the offscreen targets from `config.image.width`, which
        // is the *requested* size and need not be the window's current one.
        let (w, h) = self.render_size;
        self.passes
            .render
            .resize(&self.device, self.format, w, h);
        self.passes.depth.resize(&self.device, w, h);
        self.render_generation += 1;
    }

    /// Reallocate the shadow map at a new resolution.
    ///
    /// The texture is bound through the pass bind groups, so the passes have
    /// to be rebuilt with it -- hence the cost of a pipeline recompile on top
    /// of the allocation.
    pub fn set_shadow_resolution(&mut self, config: &crate::app::config::Config) {
        if self.shadow_side(config) == self.shadow_requested {
            return;
        }
        let layers = self.uniforms.shadow.layer_views.len().max(1) as u32;
        self.rebuild_shadow(config, layers);
    }

    /// A reference image's sample this frame, its sums made at the image's
    /// size and begun again whenever the scene is not the one they were
    /// begun for; `None` without a reference, or once it is done.
    fn reference_sample(&mut self, config: &crate::app::config::Config, simulation: &crate::app::simulation::Simulation) -> Option<u32> {
        if !self.passes.reference_on {
            return None;
        }
        let size = self.render_size;
        let scene = reference_scene(config, simulation, size, self.mesh_epoch, self.colors_epoch);
        let format = self.passes.render.format();
        if self.passes.reference.as_ref().is_none_or(|r| r.size != (size.0.max(1), size.1.max(1))) {
            self.passes.reference = Some(super::reference::Reference::new(&self.device, size, format));
        }
        let reference = self.passes.reference.as_mut().unwrap();
        if !reference.scene.as_ref().is_some_and(|s| s.same(&scene)) || reference.samples() == 0 {
            let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("reference reset") });
            reference.reset(&mut encoder, scene);
            self.queue.submit(Some(encoder.finish()));
        }
        (!reference.done && reference.samples() < config.reference.max_samples).then(|| reference.samples())
    }

    /// After a frame of a reference image: every sixteen samples its error
    /// measured, as a share of the image's brightest value, and the sum
    /// stopped once under `reference.error` -- after 64 samples, for the four
    /// replicas' spread to mean something -- or at `reference.max_samples`, or
    /// by the UI's button, the mean then read back; the simulation told how
    /// far it is.
    pub fn reference_after_frame(&mut self, config: &crate::app::config::Config, simulation: &mut crate::app::simulation::Simulation) {
        use crate::app::simulation::ReferenceAsk;
        let Some(reference) = self.passes.reference.as_mut().filter(|_| self.passes.reference_on) else {
            simulation.reference = Default::default();
            return;
        };
        let n = reference.samples();
        let max = config.reference.max_samples;
        let exposure = config.light.exposure as f32;
        // A new exposure is the same sum seen brighter or darker: the mean
        // read back follows it, scaled, without reading the sums again -- the
        // slider dragged, a read a frame was 268 MB at 2048 x 2048. Not the
        // error, a share of the image's own brightest, which no exposure
        // changes: the same sum stops at the same sample whatever it is shown
        // at.
        if let Some(at) = reference.exposure.filter(|&at| at != exposure && at > 0.0) {
            let k = exposure / at;
            if let Some(image) = simulation.reference.image.as_mut() {
                for v in image.mean.iter_mut().chain(image.error.iter_mut()) {
                    *v *= k;
                }
            }
            reference.exposure = Some(exposure);
        }
        // The UI's button: the mean so far made the image, or the sum taken
        // on from where it was stopped.
        match simulation.reference.ask.take() {
            Some(ReferenceAsk::Stop) if !reference.done && n > 0 => {
                let error = reference.measure(&self.device, &self.queue).0;
                reference.error = Some(error);
                reference.done = true;
                reference.stopped = true;
                println!(
                    "reference stopped by hand: {n} samples a pixel, error {} of the brightest",
                    super::reference::percent(error)
                );
            }
            Some(ReferenceAsk::Resume) if reference.stopped && n < max => {
                reference.done = false;
                reference.stopped = false;
            }
            _ => {}
        }
        if !reference.done && n > 0 && (n % 16 == 0 || n >= max) {
            let (error, _) = reference.measure(&self.device, &self.queue);
            reference.error = Some(error);
            if (n >= 64 && error <= config.reference.error) || n >= max {
                reference.done = true;
                // Said where a window without the editor's toolbar shows it:
                // the console, the editor's kalast log.
                let percent = super::reference::percent;
                if error <= config.reference.error {
                    println!("reference converged: {n} samples a pixel, error {} of the brightest", percent(error));
                } else {
                    println!(
                        "reference at its limit: {n} samples a pixel, error {} of the brightest against {}",
                        percent(error),
                        percent(config.reference.error)
                    );
                }
            }
        }
        // Done, the mean read back: again for each new result of a camera's
        // response, which it is then through, and once the response is off.
        let response = self.passes.response.as_ref().filter(|_| self.passes.response_on);
        let wanted = response.map(|r| r.generation);
        if !reference.done {
            simulation.reference.image = None;
        } else if simulation.reference.image.is_none() || reference.response_read != wanted {
            let (mut mean, error) = reference.read(&self.device, &self.queue, exposure);
            if let Some(response) = response {
                mean = response.read(&self.device, &self.queue);
            }
            reference.response_read = wanted;
            simulation.reference.image = Some(super::simulation::ReferenceImage {
                width: reference.size.0,
                height: reference.size.1,
                mean,
                error,
            });
        }
        simulation.reference.samples = n;
        simulation.reference.error = reference.error;
        simulation.reference.done = reference.done;
        simulation.reference.stopped = reference.stopped;
    }

    /// After a frame: the fluxes read back since the last
    /// (`config.photometry`), into the simulation. Never waits.
    pub fn photometry_after_frame(&mut self, simulation: &mut crate::app::simulation::Simulation) {
        if let Some(photometry) = self.passes.photometry.as_mut() {
            let got = photometry.after_frame(&self.device);
            if let Some(last) = got.last() {
                simulation.photometry_last = Some(*last);
            }
            simulation.fluxes.extend(got);
            simulation.photometry_pending = photometry.pending();
        } else {
            simulation.photometry_pending = 0;
        }
    }

    /// After a frame: the telescope frames read back since the last, their
    /// files being written (`app::telescope`). Never waits.
    pub fn telescope_after_frame(&mut self, simulation: &mut crate::app::simulation::Simulation) {
        if let Some(telescope) = self.passes.telescope.as_mut() {
            let got = telescope.after_frame(&self.device);
            simulation.exposed.extend(got);
            simulation.exposures_pending = telescope.pending() + simulation.exposures.len();
            simulation.telescope_frame = telescope.has_frame();
        } else {
            simulation.exposures_pending = simulation.exposures.len();
            simulation.telescope_frame = false;
        }
    }

    /// After a frame shown through a stretch: its limits as last read back,
    /// for the UI and `sim.stretch_limits`, the next read started. Never
    /// waits.
    pub fn stretch_after_frame(&mut self, simulation: &mut crate::app::simulation::Simulation) {
        simulation.stretch_limits = match self.passes.stretch.as_mut().filter(|_| self.passes.stretch_on) {
            Some(stretch) => stretch.after_frame(&self.device, &self.queue),
            None => None,
        };
    }

    /// The shadow array's side: `shadows.resolution`, or with the shadows
    /// traced or off, where nothing reads it, the least there is -- at 16384
    /// the array was gigabytes the rays left unused, beside their
    /// acceleration structures, and the GPU ran out of memory.
    fn shadow_side(&self, config: &crate::app::config::Config) -> u32 {
        if (self.rays && !self.ray_guided) || !config.shadows_on() {
            512
        } else {
            config.shadows.resolution
        }
    }

    /// Reallocate the shadow array at `config.shadows.resolution` with
    /// `layers` layers and rebind it, which means rebuilding the passes.
    fn rebuild_shadow(&mut self, config: &crate::app::config::Config, layers: u32) {
        // The old array let go first: at 16384 it is a gigabyte a layer, and
        // the new one may only fit without it. The passes holding it are
        // rebuilt below, before anything draws.
        self.uniforms.shadow.destroy();
        let side = self.shadow_side(config);
        let (shadow, resolution) = shadow_array_that_fits(&self.device, side, layers);
        self.uniforms.shadow = shadow;
        self.shadow_resolution = resolution;
        self.shadow_requested = side;
        self.rebuild_passes(config);
    }

    /// Load a different HUD font, or fall back to the built-in one.
    ///
    /// A brush owns its glyph atlas, so the font cannot be swapped inside it;
    /// this builds a new brush at the current surface size.
    pub fn set_hud_font(&mut self, config: &crate::app::config::Config) {
        let font = hud_font(&config.hud.font);
        let build = |font| {
            wgpu_text::BrushBuilder::using_font(font).build(
                &self.device,
                self.surface_config.width,
                self.surface_config.height,
                self.format,
            )
        };
        self.hud = font.clone().map(build);
        self.hud_turned = font.map(build);
    }

    /// Point frame export at a different directory, or change how it queues.
    ///
    /// The exporter is replaced rather than mutated, and the old one is
    /// flushed first: frames already queued belong to the directory they were
    /// queued for, and dropping them would lose work silently.
    pub fn set_export_config(&mut self, config: &crate::app::config::Config) {
        let device = self.device.clone();
        self.frame_exporter.finish(&device);
        self.frame_exporter = super::gpu::FrameExporter::new(
            config.export.dir.clone(),
            config.export.sync,
            config.export.max_queued as usize,
        );
    }

    /// Give every body a GPU buffer, and drop buffers for bodies that are
    /// gone.
    ///
    /// Meshes used to be loaded only before the window existed, so the
    /// buffers were built once in `new` and never revisited. The editor loads
    /// them into a *running* app -- pressing Play executes a script that
    /// calls `load_mesh` -- and without this the frame indexes
    /// `meshes[1 + ii]` for a body that has none: "index out of bounds: the
    /// len is 1 but the index is 1".
    ///
    /// Element 0 of `meshes` is the light cube, hence the offset.
    pub fn sync_meshes(&mut self, simulation: &mut crate::app::simulation::Simulation) {
        // A body whose mesh was swapped, reflattened, or inserted before
        // another one keeps its slot and its count, so nothing below would
        // notice. Dropping every body buffer makes the loop rebuild them
        // all -- a re-upload of the scene, which is what a change of
        // topology costs, and only when something asked for it.
        if std::mem::take(&mut simulation.meshes_dirty) {
            self.meshes.truncate(1);
            self.shadow_meshes.truncate(1);
            self.mesh_epoch += 1;
        }

        let want = 1 + simulation.bodies.len();
        if self.meshes.len() > want {
            self.meshes.truncate(want);
            self.shadow_meshes.truncate(want);
        }

        while self.meshes.len() < want {
            let body = &simulation.bodies[self.meshes.len() - 1];
            let instance = super::gpu::InstanceInput::new(body.mat);
            let buffer = match body.mesh.as_ref() {
                Some(mesh) => {
                    let mesh = mesh.borrow();
                    super::gpu::MeshBuffer::new(
                        &self.device,
                        &self.queue,
                        &self.uniforms.mesh_attrs,
                        &mesh,
                        &instance,
                    )
                }
                // A body with no mesh still needs a slot, or every body after
                // it would be indexed one place out.
                None => super::gpu::MeshBuffer::new_static(
                    &self.device,
                    &self.uniforms.mesh_attrs,
                    &[],
                    &[],
                    &instance,
                ),
            };
            self.meshes.push(buffer);
            self.mesh_epoch += 1;
            self.shadow_meshes
                .push(body.shadow_mesh.as_ref().map(|shadow| {
                    let shadow = shadow.borrow();
                    super::gpu::MeshBuffer::new(
                        &self.device,
                        &self.queue,
                        &self.uniforms.mesh_attrs,
                        &shadow,
                        &instance,
                    )
                }));
        }
    }

    pub fn update(
        &mut self,
        simulation: &mut crate::app::simulation::Simulation,
        config: &crate::app::config::Config,
    ) {
        // Before anything indexes `meshes` against `bodies`.
        self.sync_meshes(simulation);

        // The bodies' acceleration structures, while rays are wanted: built
        // again with the meshes, placed where the bodies are this frame.
        // A reference image traces whatever `shadows.method` says: it is
        // nothing if not exact. Its passes are single-sampled and have its
        // float pipelines, so they are built again when it turns on or off.
        // The main pass is built anew to trace, or not to, as well.
        let reference = config.shadows.method == crate::app::config::ShadowMethod::Reference;
        self.rays = rays_wanted(config) && self.raytrace.is_some();
        // The float pipelines while a reference, a camera's response or a
        // stretch wants them: another turned on or off keeps them, and a
        // reference's sum with them.
        let stretch = config.stretch_on();
        let float = reference || config.response.enabled || stretch || config.photometry.enabled;
        if float != self.passes.float_on || self.rays != self.passes.traced || config.photometry.enabled != self.passes.photometry.is_some() {
            self.rebuild_passes(config);
        }
        if !reference {
            self.passes.reference = None;
        }
        self.passes.reference_on = reference;
        self.passes.response_on = config.response.enabled;
        self.passes.stretch_on = stretch;
        self.passes.photometry_on = config.photometry.enabled;
        simulation.rays = self.rays;
        if config.shadows.method.traces() && self.raytrace.is_none() && !self.rays_refused {
            self.rays_refused = true;
            println!(
                "shadows.method = \"{}\": this GPU has no ray queries here, so the shadow maps answer instead",
                config.shadows.method.name()
            );
        }
        self.ray_samples = config.shadows.ray_samples;
        self.ray_probe = config.shadows.ray_probe;
        if self.rays {
            if let Some(rt) = self.raytrace.as_mut() {
                rt.update(&self.device, &self.queue, simulation, self.mesh_epoch, reference && config.reference.bounces > 0);
                // Made again when the top level grew.
                self.passes.bindings.rays = Some(rt.image_group.clone());
            }
        }
        // The image traced too: a ray for a point Sun, the samples across
        // the disc, in place of the maps' lookups; 0, the maps.
        // Guided by the maps (`shadows.ray_guide`), which are then drawn as
        // well: not in a reference, which is nothing if not exact, nor with a
        // point Sun, which takes one ray anyway.
        self.ray_guided = self.rays && !reference && config.shadows.ray_guide && config.light.disc_radius() > 0.0;
        let light = &mut self.uniforms.view.uniform.light;
        light.rays = if self.rays { config.shadows.ray_samples.max(1) } else { 0 };
        // None tried first in a reference: it misses slivers.
        light.ray_probe = if reference { 0 } else { config.shadows.ray_probe };
        light.ray_guide = self.ray_guided as u32;
        // A reference integrates each pixel's area itself, a jittered sample
        // a frame.
        // The patterns there are, a count between them taking the next up.
        light.ray_points = match config.shadows.ray_points {
            _ if reference => 1,
            0 | 1 => 1,
            2..=4 => 4,
            5..=8 => 8,
            _ => 16,
        };
        // The shadow array as small as it goes while the rays answer, and
        // back to `shadows.resolution` when they stop.
        if self.shadow_side(config) != self.shadow_requested {
            let layers = self.uniforms.shadow.layer_views.len().max(1) as u32;
            self.rebuild_shadow(config, layers);
        }

        // The horizon maps the bodies ask for: worked out when one is turned
        // on, a few seconds on the GPU for Mars's 12.9M facets, and let go
        // when it is turned off. With one shadow layer for the scene a body
        // is drawn into it whatever it has, so the map would shadow it twice.
        for ii in 0..simulation.bodies.len() {
            let want = simulation.bodies[ii].horizon_map && config.shadows.per_body;
            let mesh = &mut self.meshes[1 + ii];
            if want && mesh.horizon.is_none() {
                if let Some(m) = simulation.bodies[ii].mesh.as_ref() {
                    let m = m.borrow();
                    if !m.indices.is_empty() {
                        let map = super::horizon::HorizonMap::build(&self.device, &self.queue, &m.positions, &m.indices);
                        mesh.set_horizon(&self.device, Some(map));
                    }
                }
            } else if !want && mesh.horizon.is_some() {
                mesh.set_horizon(&self.device, None);
            }
        }

        let (width, height) = self.render_size;
        // What `Simulation::project` measures in. Only the window knows the
        // size a frame is actually drawn at.
        simulation.image_size = self.render_size;

        // Resolve body-tracking anchors before anything reads them, so an
        // orbiting camera follows a moving body instead of the place it was
        // when the anchor was last assigned.
        for eye in [&mut simulation.camera, &mut simulation.sun] {
            if let Some(i) = eye.anchor_body {
                if let Some(b) = simulation.bodies.get(i) {
                    eye.anchor = b.mat.transform_point3(crate::Vec3::ZERO);
                }
            }
        }

        // Fit the frustums to wherever the bodies are now, then derive the
        // shadow constants from the light's fitted frustum. Both run every
        // frame because bodies and the sun move; user-pinned values survive
        // this untouched (see Projection::resolve_with).
        let shadow_fit = if let Some(bounds) = simulation.scene_bounds() {
            // The camera may be asked to take in the light cube as well, so
            // that turning it on shows something rather than clipping it
            // away. It goes in as *far-only*: a union would put the whole
            // box out at the Sun, and the near plane and frustum width would
            // then be fitted to a debug marker instead of to the scene --
            // which cost the crater example all its depth precision and set
            // the plane z-fighting with the bowl beneath it.
            //
            // The light's own fit below keeps the plain bounds: its frustum
            // is what the shadow map covers, and stretching it to the Sun
            // would spend the map on empty space.
            let cube_bounds = (config.light.cube_show && config.light.cube_fit)
                .then(|| {
                    let half = crate::Vec3::splat(config.light.cube_scale);
                    crate::mesh::Aabb {
                        min: simulation.sun.pos - half,
                        max: simulation.sun.pos + half,
                    }
                });
            simulation
                .camera
                .fit_projection(&bounds, cube_bounds.as_ref(), None);
            simulation
                .sun
                .fit_projection(&bounds, None, Some(self.shadow_resolution));

            Some(super::frame::fit_shadow(
                &simulation.sun.projection.resolved(),
                self.shadow_resolution,
            ))
        } else {
            // Nothing to fit, but an orthographic camera still sizes its box
            // from where it stands: the ground grid draws without geometry.
            simulation.camera.fit_projection(&crate::mesh::Aabb::empty(), None, None);
            simulation.sun.projection.resolve_manual();
            None
        };

        // Globals used to be uploaded once at startup, which silently froze
        // every shading option after start(). The automatic shadow constants
        // change as the scene moves, so it now goes up every frame -- 80
        // bytes, and it makes the other options live as a side effect.
        // Auto range fits the loaded values; a pinned min or max wins over it
        // independently, so half the scale can be fixed and the other fitted.
        // Fitted only while the data map is what is drawn: it is a pass over
        // every value.
        let value_range = if config.shading.color_mode == crate::app::config::ColorMode::Data {
            crate::app::simulation::data_range(config, &simulation.bodies)
        } else {
            (config.data.value_min.unwrap_or(0.0), config.data.value_max.unwrap_or(1.0))
        };
        simulation.value_range = value_range;

        self.uniforms.globals.uniform = build_globals(config, shadow_fit, value_range, self.render_size);
        self.uniforms.globals.uniform.shadow_resolution = self.shadow_resolution;
        // The sample, plus one, and in the top eight bits the bounces.
        let bounces = config.reference.bounces.min(4);
        self.uniforms.globals.uniform.ray_frame =
            self.reference_sample(config, simulation).map_or(0, |k| (bounces << 24) | (k + 1));
        camera_view(&mut self.uniforms.globals.uniform, &simulation.camera);
        // The frame's light (`config.photometry`), when it advances the
        // simulation -- one flux an iteration -- and the camera is
        // orthographic, its pixels all one area.
        self.photometry_tag = None;
        if !config.photometry.enabled && !simulation.exposures.is_empty() {
            eprintln!("telescope: {} exposures asked without photometry.enabled, their light unmeasured: dropped", simulation.exposures.len());
            simulation.exposures.clear();
        }
        if config.photometry.enabled && !simulation.state.held {
            match simulation.camera.projection.pixel_area(self.render_size.1) {
                Some(area) => {
                    let iteration = simulation.state.iteration as u64;
                    self.photometry_tag = Some((iteration, area as f64));
                    // The telescope frames asked of this frame; any asked of
                    // a frame that was not measured are said and dropped.
                    let (now, rest): (Vec<_>, Vec<_>) = simulation.exposures.drain(..).partition(|r| r.iteration == iteration);
                    let stale = rest.iter().filter(|r| r.iteration < iteration).count();
                    if stale > 0 {
                        eprintln!("telescope: {stale} exposures asked of frames not measured, dropped");
                    }
                    simulation.exposures = rest.into_iter().filter(|r| r.iteration > iteration).collect();
                    self.telescope_requests = now;
                }
                None if !self.photometry_warned => {
                    self.photometry_warned = true;
                    eprintln!("photometry: the camera is perspective, its pixels of many areas; frames are measured with an orthographic one");
                }
                None => {}
            }
        }

        // Resampled to the uniform's fixed 256 entries, so any length of table
        // works -- matplotlib's 256 passes through untouched.
        if !config.data.colormap.is_empty() {
            let lut = crate::app::config::resample_colormap(
                &config.data.colormap,
                super::uniform::COLORMAP_SIZE,
            );
            for (i, c) in lut.iter().enumerate() {
                self.uniforms.colormap.uniform.lut[i] = glam::Vec4::new(c[0], c[1], c[2], 1.0);
            }
            self.queue.write_buffer(
                &self.uniforms.colormap.buffer,
                0,
                bytemuck::bytes_of(&self.uniforms.colormap.uniform),
            );
        }
        self.queue.write_buffer(
            &self.uniforms.globals.buffer,
            0,
            bytemuck::bytes_of(&self.uniforms.globals.uniform),
        );

        // In the engine's precision here, for what the CPU computes with it
        // below; the GPU's copy is single.
        let mut camera_view_proj: Mat4 = simulation
            .camera
            .view_proj(width as Float / height as Float)
            .unwrap();
        // A reference image's sample: the camera moved within the pixel, the
        // image's whole shifted by the sample's offset.
        if let Some(r) = self.passes.reference.as_ref().filter(|r| self.passes.reference_on && !r.done) {
            let (jx, jy) = r.jitter();
            let shift = crate::Mat4::from_translation(crate::Vec3::new(
                (2.0 * jx / width as f32) as Float,
                (-2.0 * jy / height as f32) as Float,
                0.0,
            ));
            camera_view_proj = shift * camera_view_proj;
        }
        self.uniforms.view.uniform.camera.view_proj = camera_view_proj.single();

        // The level-of-detail cuts, the camera's first: what it can see of
        // each large mesh, only as fine as the image can show it (`lod`).
        // The box round each cut is what that body's shadow layer fits to
        // below. Not with the wireframe, whose barycentrics need the facets'
        // own corners, and a frame whose shadow maps are read for every facet
        // (`access_shadow_map`, or a query pending) keeps those whole.
        for mesh in &mut self.meshes {
            mesh.poll_lod(&self.device);
        }
        // Not in a reference image, which is of the full meshes.
        let lod_on = config.shading.lod && config.wireframe.mode == 0 && !(config.shadows.method == crate::app::config::ShadowMethod::Reference);
        // Kept from frame to frame (`shadows.cache`), the layers are fitted
        // to their whole bodies too: what the camera sees changes with it.
        let shadow_whole = config.shadows.access_shadow_map
            || simulation.facet_shadow_request.is_some()
            || config.shadows.cache;
        let n_bodies = simulation.bodies.len();
        let mut lod_seen: Vec<Option<crate::mesh::Aabb>> = vec![None; n_bodies];
        let mut lod_hidden = vec![false; n_bodies];
        // Each large body's camera in its own frame, for its shadow cuts: the
        // eye, and what the camera sees by its own measures.
        let mut lod_camera: Vec<Option<([f32; 3], bool)>> = vec![None; n_bodies];
        let mut lod_looks: Vec<Option<super::lod::Seen>> = (0..n_bodies).map(|_| None).collect();
        let camera_pixel;
        {
            let vp = camera_view_proj;
            let proj = simulation.camera.projection.mat(width as Float / height as Float);
            // A pixel, at the centre: an angle in perspective, a length in
            // an orthographic view.
            let pixel = 2.0 / (proj.y_axis.y.abs() * height as Float).max(Float::MIN_POSITIVE);
            camera_pixel = pixel;
            let perspective = matches!(
                simulation.camera.projection.mode,
                super::frame::ProjectionMode::Perspective
            );
            let planes = frustum_planes(&vp, false);
            for ii in 0..n_bodies {
                let mesh = &mut self.meshes[1 + ii];
                let Some(lod) = mesh.lod.as_ref().filter(|_| lod_on) else {
                    mesh.lod_draw = None;
                    continue;
                };
                let m = simulation.bodies[ii].mat;
                let eye = m.inverse().transform_point3(simulation.camera.pos);
                let eye = [eye.x as f32, eye.y as f32, eye.z as f32];
                let looking = m.inverse().transform_vector3(simulation.camera.dir).normalize();
                let view = super::lod::View {
                    planes: planes_in(&planes, &m),
                    seen: None,
                    // Both sides drawn (`render_back_face`): none culled.
                    facing: if config.shading.render_back_face {
                        super::lod::Facing::Any
                    } else if perspective {
                        super::lod::Facing::Point(eye)
                    } else {
                        super::lod::Facing::Along([looking.x as f32, looking.y as f32, looking.z as f32])
                    },
                    eye: perspective.then_some(eye),
                    edge_per_distance: (config.shading.lod_pixels as Float * pixel) as f32,
                    edge_max: if perspective {
                        0.0
                    } else {
                        (config.shading.lod_pixels as Float * pixel / max_scale(&m)) as f32
                    },
                };
                lod_camera[ii] = Some((eye, perspective));
                lod_looks[ii] = Some(super::lod::Seen {
                    planes: view.planes.clone(),
                    edge_per_distance: view.edge_per_distance,
                    edge_max: view.edge_max,
                });
                let mut ranges = mesh.lod_draw.take().unwrap_or_default();
                let seen = lod.tree.select(&view, &mut ranges, Some(&mut mesh.lod_nodes));
                lod_hidden[ii] = seen.is_none();
                lod_seen[ii] = seen.map(|(lo, hi)| {
                    crate::mesh::Aabb {
                        min: Vec3::new(lo[0] as Float, lo[1] as Float, lo[2] as Float),
                        max: Vec3::new(hi[0] as Float, hi[1] as Float, hi[2] as Float),
                    }
                    .transform(&m)
                });
                mesh.lod_draw = Some(ranges);
            }
        }

        // One shadow layer per body: aimed at it, sized to it, depth spanning
        // the scene so occluders still cast. `light.view_proj` is only the
        // scratch the shadow pass draws with, rewritten per layer at render
        // time; what the main pass samples is `view_proj_layers`.
        // None at all without shadows: nothing is drawn for them, and the
        // shaders take no layer and no rays to mean every point sees the
        // whole Sun.
        let n_body_layers = if !config.shadows_on() {
            0
        } else if config.shadows.per_body {
            simulation
                .bodies
                .len()
                .min(super::uniform::MAX_SHADOW_LAYERS)
        } else {
            1
        };

        // The array grows to the layers in use and is never shrunk: a
        // Restart empties the scene for a frame, and shrinking then would
        // pay the rebuild twice. The session's high-water mark is the cost,
        // which for any one scene is its body count.
        let wanted = shadow_layers_wanted(config, simulation.bodies.len()) as usize;
        if wanted > self.uniforms.shadow.layer_views.len() {
            self.rebuild_shadow(config, wanted as u32);
        }

        let keep_apart = config.shadows.per_body && config.light.disc_radius() > 0.0;
        // The bodies whose own shadows are their horizon maps', which are not
        // drawn into their own layers.
        let horizon: Vec<bool> = (0..n_bodies).map(|j| self.meshes[1 + j].horizon.is_some()).collect();
        // The bodies whose shadows on others are their ellipsoids' and their
        // air's: the first `MAX_AIR` with an atmosphere.
        let analytic: Vec<usize> = (0..n_bodies)
            .filter(|&j| simulation.bodies[j].atmosphere.is_some())
            .take(super::uniform::MAX_AIR)
            .collect();

        // What each layer is: the body it shades, its fit, the box of what
        // it is fitted to, and the box nothing beyond which, from the Sun,
        // can shadow; `None` for a layer sampled by nothing this frame. The
        // bodies' own first, then their near layers.
        let mut plans: Vec<Option<LayerPlan>> = vec![None; n_body_layers];
        let scene = simulation.scene_bounds();
        if let Some(scene) = scene {
            for (i, plan) in plans.iter_mut().enumerate() {
                // With per-body off, the single layer is fitted to the scene,
                // which is the pre-layer behaviour.
                let body = if config.shadows.per_body {
                    match simulation.body_bounds(i) {
                        Some(b) => b,
                        None => continue,
                    }
                } else {
                    scene
                };
                // A body drawn by its cut has its layer fitted to what the
                // camera sees of it, which puts the texels where the image is;
                // one the camera does not see at all is sampled by nothing.
                let body = if config.shadows.per_body && !shadow_whole {
                    if lod_hidden[i] {
                        continue;
                    }
                    lod_seen[i].unwrap_or(body)
                } else {
                    body
                };
                // Fitted to the spheres of the patches the camera draws, as the
                // Sun sees them, where there are any: a world box round a curved
                // patch is far wider than the patch.
                let fit = match (lod_seen[i].is_some() && !shadow_whole, self.meshes.get(1 + i)) {
                    (true, Some(mesh)) if mesh.lod.is_some() && !mesh.lod_nodes.is_empty() => {
                        let spheres = drawn_spheres(mesh, &simulation.bodies[i].mat);
                        fit_light_to_spheres(simulation.sun.pos, &spheres, &scene, simulation.sun.up_world)
                    }
                    _ => fit_light_view_proj(simulation.sun.pos, &body, &scene, simulation.sun.up_world),
                };
                *plan = Some(LayerPlan {
                    own: i,
                    fit,
                    region: body,
                    far: if shadow_whole { None } else { lod_seen[i] },
                    near: false,
                });
            }

            // A body seen up close: a layer of its own over where the camera
            // looks closest, its texels finer than the image's pixels there,
            // where the body's own layer, fitted to all the camera sees of
            // it, has them coarser (`near_fit`).
            let perspective = matches!(
                simulation.camera.projection.mode,
                super::frame::ProjectionMode::Perspective
            );
            if config.shadows.per_body && config.shadows.near_layer && !shadow_whole && perspective && lod_on {
                for i in 0..n_body_layers {
                    if plans.len() >= super::uniform::MAX_SHADOW_LAYERS {
                        break;
                    }
                    let Some(own) = plans[i].as_ref().map(|p| p.fit) else {
                        continue;
                    };
                    let Some(mesh) = self.meshes.get(1 + i).filter(|m| m.lod.is_some() && !m.lod_nodes.is_empty())
                    else {
                        continue;
                    };
                    if horizon[i] {
                        continue;
                    }
                    let spheres: Vec<(Vec3, Float, Float)> = drawn_spheres(mesh, &simulation.bodies[i].mat)
                        .into_iter()
                        .map(|(c, r)| (c, r, ((c - simulation.camera.pos).length() - r).max(0.05 * r)))
                        .collect();
                    if let Some((fit, region)) = near_fit(
                        simulation.sun.pos,
                        &spheres,
                        &scene,
                        simulation.sun.up_world,
                        camera_pixel,
                        self.shadow_resolution,
                        &own,
                    ) {
                        plans.push(Some(LayerPlan { own: i, fit, region, far: Some(region), near: true }));
                    }
                }
            }
        }
        let n_layers = plans.len();
        self.uniforms.view.uniform.light.n_layers = n_layers as u32;
        self.shadow_casters.resize_with(n_layers, Vec::new);
        self.shadow_others.resize_with(n_layers, Vec::new);
        self.shadow_others.iter_mut().for_each(Vec::clear);
        // Each body's near layer, and how far into it and how deep a point
        // uses it.
        let mut near_of: Vec<Option<(usize, Float, Float)>> = vec![None; n_bodies];

        for (i, plan) in plans.iter().enumerate() {
            // Cleared first: a layer whose body has no mesh this frame is
            // sampled by nothing, so it gets no casters rather than last
            // frame's.
            self.shadow_casters[i].clear();
            let Some(LayerPlan { own, fit: layer, region: body, far: seen, near }) = *plan else {
                continue;
            };

            // Which bodies to draw into this layer: those whose bounds
            // can reach its frustum. Body `j` is `meshes[1 + j]`; the
            // light cube at 0 never casts.
            // A body with an atmosphere casts on the others by its
            // ellipsoid and its air (`through_air`), not into their
            // layers: its shadow on a moon is far wider than the moon,
            // and a layer widened to hold that penumbra lost the moon's
            // texels.
            let casters = (0..simulation.bodies.len())
                .filter(|&j| {
                    simulation
                        .body_bounds(j)
                        .is_some_and(|b| aabb_may_hit_frustum(&b, &layer.view_proj))
                })
                .filter(|&j| j == own || !config.shadows.per_body || !analytic.contains(&j))
                .filter(|&j| j != own || !horizon[own])
                .map(|j| 1 + j);
            self.shadow_casters[i].extend(casters);
            let light_dir = (body.center() - simulation.sun.pos).normalize();

            // With the Sun a disc, a penumbra reaches past its occluder by
            // the occluder's distance in front times the Sun's angular
            // radius: the layer is widened by the widest it can hold --
            // from as far in front as any caster is, another body or its
            // own's far side -- up to its own size again.
            let along = |b: &crate::mesh::Aabb| {
                b.corners().into_iter().map(|c| light_dir.dot(c)).fold(
                    (Float::INFINITY, Float::NEG_INFINITY),
                    |(lo, hi), d| (lo.min(d), hi.max(d)),
                )
            };
            let back = along(&body).1;
            let tan = config.light.disc_radius() as Float
                / (body.center() - simulation.sun.pos).length().max(Float::EPSILON);
            let ahead = self.shadow_casters[i]
                .iter()
                .filter(|_| tan > 0.0)
                .filter_map(|&m| simulation.body_bounds(m - 1))
                .map(|b| back - along(&b).0)
                .fold(0.0 as Float, Float::max);
            let fitted = layer.side;
            let layer = if ahead > 0.0 {
                let margin = (ahead * tan).min(layer.side);
                widen_light_fit(layer, margin)
            } else {
                layer
            };
            self.uniforms.view.uniform.light.view_proj_layers[i] = layer.view_proj.single();
            // A point of the body uses its near layer only inside what the
            // layer was fitted to: the widening holds the penumbrae reaching
            // in, which a walk from nearer the edge would run past; and no
            // farther from the Sun than it, past which the casters are left
            // out of the layer (`far` below).
            if near {
                let deepest = body
                    .corners()
                    .into_iter()
                    .max_by(|a, b| light_dir.dot(*a).total_cmp(&light_dir.dot(*b)))
                    .unwrap_or(body.center());
                near_of[own] = Some((i, fitted / layer.side, layer.view_proj.project_point3(deepest).z));
            }

            // Each large caster's cut for this layer: in the layer's
            // frustum, facing the Sun, and no finer than either the
            // camera's pixels where it is or `lod_texels` texels -- or
            // every facet, when the map is read per facet. Nothing past
            // the far side of what the camera sees of this layer's body
            // can shadow it, so that goes too.
            let texel = 2.0 * layer.side / self.shadow_resolution.max(1) as Float;
            let mut planes = frustum_planes(&layer.view_proj, true);
            if let Some(seen) = seen {
                let far = seen
                    .corners()
                    .into_iter()
                    .map(|c| light_dir.dot(c))
                    .fold(Float::NEG_INFINITY, Float::max);
                planes.push(crate::Vec4::new(-light_dir.x, -light_dir.y, -light_dir.z, far));
            }
            for j in 0..n_bodies {
                let mesh = &mut self.meshes[1 + j];
                if mesh.lod_shadow.len() < n_layers {
                    mesh.lod_shadow.resize(n_layers, None);
                }
                let Some(lod) = mesh.lod.as_ref().filter(|_| lod_on) else {
                    mesh.lod_shadow[i] = None;
                    continue;
                };
                let m = simulation.bodies[j].mat;
                let toward = m.inverse().transform_vector3(light_dir).normalize();
                let camera = lod_camera[j].filter(|_| !shadow_whole);
                let view = super::lod::View {
                    planes: planes_in(&planes, &m),
                    // Where the camera looks, its own cut: see `Seen`.
                    seen: if shadow_whole {
                        None
                    } else {
                        lod_looks[j].as_ref().map(|l| super::lod::Seen {
                            planes: l.planes.clone(),
                            edge_per_distance: l.edge_per_distance,
                            edge_max: l.edge_max,
                        })
                    },
                    facing: if config.shading.render_back_face {
                        super::lod::Facing::Any
                    } else {
                        super::lod::Facing::Along([toward.x as f32, toward.y as f32, toward.z as f32])
                    },
                    eye: camera.and_then(|(eye, perspective)| perspective.then_some(eye)),
                    edge_per_distance: (config.shadows.lod_pixels as Float * camera_pixel) as f32,
                    edge_max: if shadow_whole {
                        0.0
                    } else {
                        (config.shadows.lod_texels as Float * texel / max_scale(&m)) as f32
                    },
                };
                let mut ranges = mesh.lod_shadow[i].take().unwrap_or_default();
                lod.tree.select(&view, &mut ranges, None);
                mesh.lod_shadow[i] = Some(ranges);
            }

            // Bias from this layer's own extent, so each body gets the
            // bias its texel size actually needs. Taken from the fit
            // itself -- see `LightFit` for why it cannot be read back out
            // of `view_proj`.
            let fit = super::frame::fit_shadow(
                &super::frame::Resolved {
                    near: layer.near,
                    far: layer.far,
                    side: layer.side,
                    offset: [0.0, 0.0],
                },
                self.shadow_resolution,
            );
            self.uniforms.view.uniform.light.layer_bias[i] = glam::Vec4::new(
                config
                    .shadows.normal_offset_scale
                    .unwrap_or(fit.normal_offset_scale) as f32,
                config.shadows.bias_scale.unwrap_or(fit.bias_scale) as f32,
                config.shadows.bias_minimum.unwrap_or(fit.bias_minimum) as f32,
                fit.texel_depth as f32,
            );

            // With the Sun a disc, the body apart from the others: a map
            // holds what the Sun sees first, and the disc walk read
            // Didymos's own relief as not there where Dimorphos stood in
            // front of it, lighting a line along Dimorphos's shadow
            // across Didymos's own. Each in a slice of its own, the walk
            // takes both.
            let own = 1 + own;
            if keep_apart && self.shadow_casters[i].contains(&own) && self.shadow_casters[i].len() > 1 {
                let others = self.shadow_casters[i].iter().copied().filter(|&m| m != own);
                self.shadow_others[i].extend(others);
                self.shadow_casters[i].retain(|&m| m == own);
            }
        }
        // The others' slices after the layers, in order: grown as for the
        // layers, never shrunk.
        let apart = (0..n_layers)
            .filter(|&i| !self.shadow_others[i].is_empty())
            .fold(0u32, |bits, i| bits | 1 << i);
        self.uniforms.view.uniform.light.apart = apart;
        // With the Sun a disc and `second_depth`, each layer's second depth
        // layer after those: a map holds what the Sun sees first, and a rock
        // in the shadow of a bigger one -- near Dimorphos's terminator most
        // of what darkens the ground -- was not in it, and the disc came
        // through.
        // The maps' own disc's; the rays, guided or not, need none.
        let peel = config.light.disc_radius() > 0.0 && config.shadows.second_depth && !self.rays;
        self.uniforms.view.uniform.light.peeled = peel as u32;
        let slices = n_layers + apart.count_ones() as usize + if peel { n_layers } else { 0 };
        if slices > self.uniforms.shadow.layer_views.len() {
            self.rebuild_shadow(config, slices as u32);
        }

        // `shadows.cache`: a layer drawn before and still good is kept, its
        // matrix moved with its body so that its own shadows turn with it;
        // the others are drawn, and remembered.
        self.shadow_reuse.clear();
        self.shadow_reuse.resize(n_layers, false);
        let under = CacheUnder {
            resolution: self.shadow_resolution,
            layer_views: self.uniforms.shadow.layer_views.len(),
            n_layers,
            apart,
            peel,
            disc: config.light.disc_radius() > 0.0,
            per_body: config.shadows.per_body,
            back_faces: config.shading.render_back_face,
            bias: [
                config.shadows.normal_offset_scale.map(f32::to_bits),
                config.shadows.bias_scale.map(f32::to_bits),
                config.shadows.bias_minimum.map(f32::to_bits),
            ],
            meshes: self.mesh_epoch,
        };
        // Not while the shadows are traced, when no layer is drawn to be kept.
        let cache = config.shadows.cache && !self.rays;
        if !cache || self.shadow_cache_under.as_ref() != Some(&under) {
            self.shadow_cache.clear();
        }
        self.shadow_cache_under = cache.then_some(under);
        if cache {
            self.shadow_cache.resize(n_layers, None);
            let limit = (config.shadows.cache_degrees.max(0.0) as Float).to_radians();
            for (i, plan) in plans.iter().enumerate() {
                let Some(plan) = plan.as_ref() else {
                    self.shadow_cache[i] = None;
                    continue;
                };
                let now = LayerCache::of(
                    simulation,
                    plan.own,
                    &self.shadow_casters[i],
                    &self.shadow_others[i],
                    Mat4::of_single(self.uniforms.view.uniform.light.view_proj_layers[i]),
                    crate::Vec4::of_single(self.uniforms.view.uniform.light.layer_bias[i]),
                );
                match &self.shadow_cache[i] {
                    Some(kept) if kept.still(&now, limit) => {
                        // Moved with its body; as drawn, to the bit, where it has not moved.
                        self.uniforms.view.uniform.light.view_proj_layers[i] = if kept.mat == now.mat {
                            kept.view_proj
                        } else {
                            kept.view_proj * kept.mat * now.mat.inverse()
                        }
                        .single();
                        self.uniforms.view.uniform.light.layer_bias[i] = kept.bias.single();
                        self.shadow_reuse[i] = true;
                    }
                    _ => self.shadow_cache[i] = Some(now),
                }
            }
        }

        // The Sun no longer needs aiming. It is a light source, not a camera:
        // it radiates in every direction, so a single `dir` for it was never
        // physical, and making the user call `look_anchor()` to invent one was
        // both a chore and a trap -- forgetting it left the Sun pointed at
        // whatever `anchor` happened to hold, usually the origin.
        //
        // Each layer above derives its own direction from `sun.pos` and the
        // body it is aimed at, so `sun.dir` and `sun.anchor` are ignored for
        // shadowing, and `sun.pos` alone determines the lighting. Seeding the
        // scratch from layer 0 rather than from `sun.view_proj()` also drops
        // an unwrap that panicked if a script assigned a non-normalised dir.
        self.uniforms.view.uniform.light.view_proj =
            self.uniforms.view.uniform.light.view_proj_layers[0];

        self.uniforms.view.uniform.light.pos = simulation.sun.pos.single();
        // Every frame, like the position. It was written once when the window
        // was made and never again, so `light_color` was documented as live
        // and was not: setting it from the config panel, or from a callback,
        // did nothing, and only a value set before `start()` ever reached the
        // shader.
        self.uniforms.view.uniform.light.color =
            (super::gpu::color_vec3(&config.light.color) * config.light.exposure as Float).single();
        self.uniforms.view.uniform.light.sun_radius = config.light.disc_radius();
        // Whether `Passes::render` runs the penumbra pass this frame, for
        // the main pass to read what it found.
        self.uniforms.view.uniform.light.penumbra = (super::pass::penumbra::wanted(config) && !self.rays) as u32;
        // The bodies with an atmosphere, the first two: sunlight passing
        // one's limb on its way to another goes through its dust
        // (`through_air` in `mesh_shadow.wgsl`).
        {
            let light = &mut self.uniforms.view.uniform.light;
            light.air_count = 0;
            light.air_solid = config.shadows.per_body as u32;
            for body in &simulation.bodies {
                let (Some(air), k) = (body.atmosphere.as_ref(), light.air_count as usize) else {
                    continue;
                };
                if k == super::uniform::MAX_AIR {
                    break;
                }
                let s = max_scale(&body.mat);
                let centre = body.mat.transform_point3(Vec3::ZERO);
                let axis = body.mat.transform_vector3(Vec3::Z).normalize_or_zero();
                let polar = air.polar_radius.unwrap_or(air.radius);
                light.air[3 * k] = [centre.x as f32, centre.y as f32, centre.z as f32, (air.radius * s) as f32];
                light.air[3 * k + 1] = [axis.x as f32, axis.y as f32, axis.z as f32, (polar * s) as f32];
                light.air[3 * k + 2] = [air.tau as f32, (air.scale_height * s) as f32, 0.0, 0.0];
                light.air_count += 1;
            }
        }

        self.queue.write_buffer(
            &self.uniforms.view.buffer,
            0,
            bytemuck::bytes_of(&self.uniforms.view.uniform),
        );

        // Rebuilt every frame: the bounds move with the bodies, and the tick
        // step has to follow or the labels stop matching the grid. Cheap --
        // a few hundred line vertices.
        if config.axes.style != super::axes::AxesStyle::Off {
            let bounds = simulation
                .scene_bounds()
                .unwrap_or(crate::mesh::Aabb { min: crate::Vec3::ZERO, max: crate::Vec3::ZERO });
            let built = super::axes::build(
                config.axes.style,
                &bounds,
                config.axes.color,
                config.axes.ticks,
                config.grid.enabled,
            );
            self.passes
                .axes
                .upload(&self.device, &self.queue, &built.lines);
            self.axes_labels = built.labels;

            // The shaded grid needs the camera rather than the geometry: it
            // reconstructs a ray per pixel, so it wants the inverse of the
            // same matrix the bodies were drawn with, and the forward one to
            // give its intersection a depth they can occlude.
            if config.axes.style == super::axes::AxesStyle::Blender && config.grid.enabled {
                // The grid faces the camera in a plane view: looking along X
                // it is the YZ plane, along Y the XZ plane, otherwise the XY
                // ground. Edge-on ground shows nothing, which is the whole
                // complaint a side view has about a fixed plane.
                let in_plane = match simulation.camera.plane_view() {
                    Some((super::frame::Axis::X, _)) => {
                        (1.0, config.grid.axis_y_color, config.grid.axis_z_color)
                    }
                    Some((super::frame::Axis::Y, _)) => {
                        (2.0, config.grid.axis_x_color, config.grid.axis_z_color)
                    }
                    _ => (0.0, config.grid.axis_x_color, config.grid.axis_y_color),
                };
                let vp = camera_view_proj;
                self.passes.grid.upload(
                    &self.queue,
                    super::pass::grid::Uniform {
                        inv_view_proj: super::gpu::to_cols_f32(vp.inverse()),
                        view_proj: super::gpu::to_cols_f32(vp),
                        thin: config.grid.color,
                        thick: config.grid.major_color,
                        // Which two of the three axes lie in the plane,
                        // in the order the shader expects: `axis_x` is the
                        // line where the second in-plane coordinate is zero.
                        axis_x: in_plane.1,
                        axis_y: in_plane.2,
                        // One world unit, fixed, and deliberately *not*
                        // the tick step. The shader's level search runs
                        // both ways now, so this is a unit rather than a
                        // size: it sets where the decades land (1, 10,
                        // 0.1 ...), and the level picks which of them to
                        // draw. Feeding it the scene-derived tick step made
                        // the ground re-rule itself whenever a body moved,
                        // because the step follows the scene bounds.
                        //
                        // The cost is that a grid cell and the gap between
                        // two axis labels are no longer the same number.
                        // They are both round numbers, and the grid being
                        // stable is worth more than them agreeing.
                        spacing: 1.0,
                        width: config.grid.width,
                        major: config.grid.major as f32,
                        // Fractions of the way to the far plane, used as
                        // such: the shader has no need of the scene's scale.
                        fade_near: config.grid.fade_near,
                        fade_far: config.grid.fade_far,
                        plane: in_plane.0,
                        _pad: [0.0; 2],
                    },
                );
            }
        } else {
            self.axes_labels.clear();
        }

        // Laid out from the camera basis and the image size alone -- no
        // scene, no bounds, no projection. Kept afterwards so a click lands
        // on the ball that was drawn rather than on one recomputed slightly
        // differently.
        self.gizmo = if config.axes.style.has_gizmo() {
            let size = (width as f32, height as f32);
            let gizmo = super::gizmo::build(
                &simulation.camera,
                size,
                config.axes.gizmo_anchor,
                config.axes.gizmo_size,
                super::gizmo::MARGIN,
                self.pointer,
            );
            self.passes
                .gizmo
                .upload(&self.device, &self.queue, &gizmo.vertices(size));
            self.gizmo_labels = gizmo.labels(super::gizmo::LABEL_COLOR);
            Some(gizmo)
        } else {
            self.gizmo_labels.clear();
            None
        };

        self.facet_labels = if config.selection.labels {
            facet_label_screen(
                simulation,
                &self.uniforms.view.uniform.camera.view_proj,
                simulation.camera.pos,
                self.render_size.0 as f32,
                self.render_size.1 as f32,
                config.selection.labels_max as usize,
            )
        } else {
            Vec::new()
        };

        if config.colorbar.enabled {
            let (w, h) = (
                self.render_size.0.max(1) as f32,
                self.render_size.1.max(1) as f32,
            );
            let cb = &config.colorbar;
            let vertical = cb.is_vertical();
            let (left, top, bw, bh) = colorbar_rect(cb, (w, h));

            let to_ndc_x = |px: f32| px / w * 2.0 - 1.0;
            let to_ndc_y = |px: f32| 1.0 - px / h * 2.0;
            self.uniforms.bar.uniform = super::uniform::Bar {
                // NDC y runs up, so the rectangle's origin is its bottom edge.
                rect: [
                    to_ndc_x(left),
                    to_ndc_y(top + bh),
                    bw / w * 2.0,
                    bh / h * 2.0,
                ],
                vertical: vertical as u32,
                // 0 = the colormap, 1 = the lighting ramp. Follows
                // `color_mode` rather than a setting of its own, so the
                // legend cannot describe something the surface is not.
                source: if config.shading.color_mode == crate::app::config::ColorMode::Data { 0 } else { 1 },
                _pad: [0; 2],
            };
            self.queue.write_buffer(
                &self.uniforms.bar.buffer,
                0,
                bytemuck::bytes_of(&self.uniforms.bar.uniform),
            );
            self.colorbar_px = Some((left, top, bw, bh));
            self.colorbar_extremes = (cb.min_max && config.shading.color_mode == crate::app::config::ColorMode::Data)
                .then(|| crate::app::simulation::data_extremes(&simulation.bodies))
                .flatten();
            let lines = colorbar_lines(
                cb,
                config.shading.color_mode,
                (left, top, bw, bh),
                simulation.value_range,
                self.colorbar_extremes,
                (w, h),
            );
            self.passes.colorbar.lines.upload(&self.device, &self.queue, &lines);
        } else {
            self.colorbar_px = None;
            self.colorbar_extremes = None;
            self.passes.colorbar.lines.upload(&self.device, &self.queue, &[]);
        }

        simulation.diagnostics = diagnose(
            simulation,
            config,
            &self.uniforms.view.uniform.camera.view_proj,
        );

        // Staged here rather than at draw time: a buffer write lands at the
        // submit, not where it is issued, so every box has to be in place
        // before the pass that reads them is recorded.
        if config.debug.occlusion_queries {
            let boxes: Vec<crate::mesh::Aabb> = simulation
                .bodies
                .iter()
                .map(|b| {
                    b.mesh
                        .as_ref()
                        .map(|m| m.borrow().bounds.transform(&b.mat))
                        .unwrap_or_else(crate::mesh::Aabb::empty)
                })
                .collect();
            self.passes
                .occlusion
                .prepare(&self.queue, &boxes, simulation.camera.pos);
        } else {
            self.passes.occlusion.clear();
            self.occlusion = Default::default();
        }
        simulation.diagnostics.occlusion = self.occlusion;
        // Whatever the last readback landed with, which is a frame or two
        // old; `Timings::frame` says which one, so a caption cannot claim
        // the wrong iteration.
        simulation.diagnostics.gpu = self.timings;
        self.last_iteration = simulation.state.iteration;

        self.last_body_mats.clear();
        self.last_body_mats
            .extend(simulation.bodies.iter().map(|b| b.mat));

        // skip light cube
        for ii in 0..simulation.bodies.len() {
            let mut flags = if self.meshes[1 + ii].is_flat {
                super::gpu::INSTANCE_FLAG_FLAT
            } else {
                0
            };
            // Drawn non-indexed, corners and all, only while the wireframe
            // wants its barycentrics; `render::Pass::render` reads the same
            // field to pick the draw.
            if self.meshes[1 + ii].is_flat && config.wireframe.mode != 0 {
                flags |= super::gpu::INSTANCE_FLAG_CORNERS;
            }
            // Drawn by its level-of-detail cut: the fragment finds its facet
            // through `facet_of` (`gpu::LodBuffers`).
            if self.meshes[1 + ii].lod_draw.is_some() {
                flags |= super::gpu::INSTANCE_FLAG_LOD;
            }
            // Its own shadows from its horizon map (`horizon`), and with
            // nothing else between it and the Sun, its layer empty.
            if self.meshes[1 + ii].horizon.is_some() {
                flags |= super::gpu::INSTANCE_FLAG_HORIZON;
            }
            let own_layer = if config.shadows.per_body { ii.min(super::uniform::MAX_SHADOW_LAYERS - 1) } else { 0 };
            let unshadowed = self.meshes[1 + ii].horizon.is_some()
                && self.shadow_casters.get(own_layer).is_some_and(|c| c.is_empty());
            self.meshes[1 + ii].unshadowed = unshadowed;
            if unshadowed {
                flags |= super::gpu::INSTANCE_FLAG_UNSHADOWED;
            }
            // `KALAST_LOD_STATS=1`: each large mesh's cut, every 60 frames.
            if std::env::var_os("KALAST_LOD_STATS").is_some() && simulation.state.iteration % 60 == 0 {
                if let Some(r) = &self.meshes[1 + ii].lod_draw {
                    let shadow: Vec<String> = self.meshes[1 + ii]
                        .lod_shadow
                        .iter()
                        .map(|l| l.as_ref().map_or("whole".into(), |r| {
                            format!("{} tris in {} draws", super::lod::Lod::count(r), r.len())
                        }))
                        .collect();
                    println!(
                        "[LOD] body {ii}: camera {} tris in {} draws; shadow layers {:?}",
                        super::lod::Lod::count(r),
                        r.len(),
                        shadow
                    );
                    if let Some(lod) = &self.meshes[1 + ii].lod {
                        // The drawn nodes by level: how fine, how many, how heavy.
                        let mut by: std::collections::BTreeMap<u32, (u32, u64, f32)> = Default::default();
                        for &k in &self.meshes[1 + ii].lod_nodes {
                            let n = &lod.tree.nodes[k as usize];
                            let e = by.entry((n.edge * 10.0).round() as u32).or_default();
                            e.0 += 1;
                            e.1 += n.count as u64;
                            e.2 = e.2.max(n.radius);
                        }
                        let rows: Vec<String> = by
                            .iter()
                            .map(|(e, (c, t, r))| format!("edge {:.1}: {c} nodes {t} tris r<={r:.0}", *e as f32 / 10.0))
                            .collect();
                        println!("[LOD]   nodes: {}", rows.join("; "));
                    }
                }
            }
            let has_values = simulation.bodies[ii]
                .mesh
                .as_ref()
                .map(|m| !m.borrow().values.is_empty())
                .unwrap_or(false);
            if has_values {
                flags |= super::gpu::INSTANCE_FLAG_HAS_VALUES;
            }

            // Body ii shades from shadow layer ii. Bodies past the layer cap
            // share the last one: degraded, not wrong.
            let layer = if config.shadows.per_body {
                ii.min(super::uniform::MAX_SHADOW_LAYERS - 1) as u32
            } else {
                0
            };
            let instance = super::gpu::InstanceInput::new_with_layer(
                simulation.bodies[ii].mat,
                flags,
                layer,
            )
            .with_scattering(simulation.bodies[ii].scattering.as_ref())
            .with_atmosphere(simulation.bodies[ii].atmosphere.as_ref(), simulation.bodies[ii].diffuse_albedo())
            .with_horizon(self.meshes[1 + ii].horizon.as_ref())
            .with_near(near_of.get(ii).copied().flatten())
            .with_facet_side(self.raytrace.as_ref().map_or(0.0, |r| r.facet_side(ii)));
            self.meshes[1 + ii].update_instance_buffer(&self.queue, &instance);

            // The shadow stand-in has to follow the same transform, or its
            // occluder would sit somewhere the visible body is not. Its own
            // flat flag applies, since it may be flattened differently.
            if let Some(shadow_buffer) = self.shadow_meshes[1 + ii].as_mut() {
                let shadow_flags = if shadow_buffer.is_flat {
                    super::gpu::INSTANCE_FLAG_FLAT
                } else {
                    0
                };
                let shadow_instance = super::gpu::InstanceInput::new_with_flags(
                    simulation.bodies[ii].mat,
                    shadow_flags,
                );
                shadow_buffer.update_instance_buffer(&self.queue, &shadow_instance);
            }

            let mesh = simulation.bodies[ii].mesh.as_ref().unwrap();
            if mesh.borrow().colors_dirty {
                // `values` rides the same buffer and the same dirty flag:
                // both are per-vertex attributes uploaded together, so a
                // script that changes either marks colours dirty.
                let m = mesh.borrow();
                self.meshes[1 + ii].update_attrib_buffer(&self.queue, &m);
                drop(m);
                mesh.borrow_mut().colors_dirty = false;
                self.colors_epoch += 1;
            }
        }

        if simulation.export_once {
            self.export_frame = true;
        } else {
            self.export_frame = simulation.export;
        }
    }

    pub fn get_surface_texture(
        &mut self,
        config: &crate::app::config::Config,
    ) -> Option<wgpu::SurfaceTexture> {
        match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture) => Some(texture),
            wgpu::CurrentSurfaceTexture::Occluded | wgpu::CurrentSurfaceTexture::Timeout => None,
            wgpu::CurrentSurfaceTexture::Suboptimal(_) | wgpu::CurrentSurfaceTexture::Outdated => {
                if config.debug.window {
                    println!(
                        "[WINDOW] surface texture is suboptimal or outdated, need to reconfigure"
                    )
                }
                self.configure_surface();
                None
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                unreachable!("No error scope registered, so validation errors will panic")
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                if config.debug.window {
                    println!("[WINDOW] surface texture has been lost, need to recreate")
                }
                self.surface = self.instance.create_surface(self.window.clone()).unwrap();
                self.configure_surface();
                None
            }
        }
    }

    /// Draw a frame. `surface_texture` is `None` when there is nowhere to
    /// present -- an occluded window, most often.
    ///
    /// Everything the simulation depends on is offscreen: the shadow map the
    /// TPM reads, and the scene itself, which is drawn into `render_texture`
    /// and only blitted to the swapchain at the end. The surface view reaches
    /// nothing but the optional depth overlay. So a frame without a surface
    /// is a complete frame minus the blit and the present.
    ///
    /// This matters more than it sounds: macOS stops handing out drawables
    /// for an occluded window, and skipping the whole frame on that basis
    /// stopped the simulation dead -- a multi-hour run behind another window
    /// made no progress at all rather than merely rendering less.

    /// Draw the HUDs, axis tick labels and colour-bar labels onto `view`.
    ///
    /// One place, called from three: into `render_texture` before an export
    /// when `export_hud` asks for it, into `render_texture` for the editor's
    /// viewport, and onto the swapchain for an ordinary window. The three
    /// were separate copies of the same forty lines, and one of them extended
    /// `bar_labels` twice -- every colour-bar tick drawn on top of itself in
    /// exported frames.
    #[allow(clippy::too_many_arguments)]
    fn draw_text_overlay(
        &mut self,
        view: &wgpu::TextureView,
        size: (f32, f32),
        label: &'static str,
        config: &crate::app::config::Config,
        huds: &[crate::app::config::Hud],
        axis_labels: &[(String, (f32, f32))],
        facet_labels: &[(String, (f32, f32))],
        bar_labels: &[(String, (f32, f32), wgpu_text::glyph_brush::HorizontalAlign)],
        bar_caption: Option<&(String, (f32, f32))>,
        gizmo_labels: &[(String, (f32, f32), [f32; 4])],
    ) {
        let Some(brush) = self.hud.as_mut() else {
            return;
        };
        let (w, h) = size;

        // The brush projects glyphs against a view it is told about, and the
        // three callers below draw into three different targets: the render
        // texture at `render_size` for the export and for the editor's
        // viewport, the swapchain at the window's size for a plain run.
        //
        // This used to be set only from `resize`, i.e. always the window --
        // so in the editor, where the viewport panel is narrower than the
        // window, the text was projected for one rectangle and drawn into
        // another. It came out scaled by the ratio of the two, differently
        // in x and y, which is to say it followed the panel splitters: drag
        // one and the HUD stretched.
        //
        // Setting it here, from the size actually being drawn into, is the
        // only place that can be right for all three.
        brush.resize_view(w, h, &self.queue);

        let mut sections: Vec<_> = huds
            .iter()
            .filter(|hud| !hud.text.is_empty())
            .map(|hud| {
                let (pos, layout) = hud_placement(hud, w, h);
                wgpu_text::glyph_brush::Section::default()
                    .add_text(
                        wgpu_text::glyph_brush::Text::new(&hud.text)
                            .with_scale(hud.size)
                            .with_color(hud.color),
                    )
                    .with_screen_position(pos)
                    .with_layout(layout)
            })
            .collect();

        sections.extend(bar_labels.iter().map(|(text, pos, align)| bar_section(text, *pos, *align, &config.colorbar)));

        // A vertical bar's caption, turned to read upwards past its tick
        // numbers -- the ones set left-aligned on its right -- by the widest
        // of them, which only the brush can measure.
        let caption = bar_caption.map(|(text, (x, y))| {
            let widest = bar_labels
                .iter()
                .filter(|(_, _, align)| *align == wgpu_text::glyph_brush::HorizontalAlign::Left)
                .filter_map(|(t, pos, align)| brush.glyph_bounds(bar_section(t, *pos, *align, &config.colorbar)))
                .map(|r| r.width())
                .fold(0.0f32, f32::max);
            let pivot = (x + widest + 2.0 * COLORBAR_GAP + config.colorbar.text_size * 0.5, *y);
            (text.as_str(), pivot)
        });

        // Centred on the facet, which is where the point being named is.
        sections.extend(facet_labels.iter().map(|(text, pos)| {
            wgpu_text::glyph_brush::Section::default()
                .add_text(
                    wgpu_text::glyph_brush::Text::new(text)
                        .with_scale(config.selection.label_size)
                        .with_color(config.selection.label_color),
                )
                .with_screen_position(*pos)
                .with_layout(
                    wgpu_text::glyph_brush::Layout::default_single_line()
                        .h_align(wgpu_text::glyph_brush::HorizontalAlign::Center)
                        .v_align(wgpu_text::glyph_brush::VerticalAlign::Center),
                )
        }));

        sections.extend(axis_labels.iter().map(|(text, pos)| {
            wgpu_text::glyph_brush::Section::default()
                .add_text(
                    wgpu_text::glyph_brush::Text::new(text)
                        .with_scale(config.axes.label_size)
                        .with_color(config.axes.label_color),
                )
                .with_screen_position(*pos)
                .with_layout(
                    wgpu_text::glyph_brush::Layout::default_single_line()
                        .h_align(wgpu_text::glyph_brush::HorizontalAlign::Center)
                        .v_align(wgpu_text::glyph_brush::VerticalAlign::Center),
                )
        }));

        // Centred on the ball, and each with its own colour: the alpha
        // carries the same dimming the ball has, so a letter on an axis
        // pointing away does not come out as the brightest thing on screen.
        // Once per bold offset, so the letter comes out with some weight to
        // it; see `gizmo::BOLD_OFFSETS`.
        sections.extend(gizmo_labels.iter().flat_map(|(text, pos, color)| {
            super::gizmo::BOLD_OFFSETS.iter().map(move |(dx, dy)| {
                wgpu_text::glyph_brush::Section::default()
                    .add_text(
                        wgpu_text::glyph_brush::Text::new(text)
                            .with_scale(super::gizmo::label_size(config.axes.gizmo_size))
                            .with_color(*color),
                    )
                    .with_screen_position((pos.0 + dx, pos.1 + dy))
                    .with_layout(
                        wgpu_text::glyph_brush::Layout::default_single_line()
                            .h_align(wgpu_text::glyph_brush::HorizontalAlign::Center)
                            .v_align(wgpu_text::glyph_brush::VerticalAlign::Center),
                    )
            })
        }));

        if brush.queue(&self.device, &self.queue, sections).is_err() {
            return;
        }
        let turned = match (caption, self.hud_turned.as_mut()) {
            (Some((text, pivot)), Some(turned)) => {
                turned.update_matrix(caption_matrix(pivot, w, h), &self.queue);
                let section = bar_section(text, pivot, wgpu_text::glyph_brush::HorizontalAlign::Center, &config.colorbar);
                turned.queue(&self.device, &self.queue, [section]).is_ok().then_some(&*turned)
            }
            _ => None,
        };
        // Taken before the encoder, and from `self.timer` rather than a
        // borrow held by the caller: this runs up to three times a frame --
        // export, viewport, swapchain -- and each takes its own slot, which
        // the readback sums back into one `text` figure.
        let timestamps = self
            .timer
            .as_ref()
            .filter(|_| config.debug.gpu_timing)
            .and_then(|t| t.scope(super::gpu_timing::Scope::Text));

        // `hud.antialias` off: drawn on a layer of its own, cleared to
        // nothing, and copied over with a hard edge (`TextLayer`).
        let format = self.format;
        let layer = match config.hud.antialias {
            true => None,
            false => Some(
                self.text_layer
                    .get_or_insert_with(|| super::pass::text_layer::TextLayer::new(&self.device, format))
                    .prepare(&self.device, (w as u32, h as u32)),
            ),
        };
        let (target, load) = match (layer, self.text_layer.as_ref()) {
            (Some(i), Some(t)) => (t.view(i), wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)),
            _ => (view, wgpu::LoadOp::Load),
        };

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                timestamp_writes: timestamps,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            brush.draw(&mut pass);
            if let Some(turned) = turned {
                turned.draw(&mut pass);
            }
        }
        if let (Some(i), Some(t)) = (layer, self.text_layer.as_ref()) {
            t.copy(&mut encoder, view, i);
        }
        self.queue.submit([encoder.finish()]);
    }

    /// Draw the frame: true once it is drawn. With `bands`, as the UI app
    /// asks, a slow traced frame may be drawn in bands, then false, and
    /// `render_continue` draws the rest a turn of the loop at a time.
    pub fn render(
        &mut self,
        surface_texture: Option<wgpu::SurfaceTexture>,
        config: &crate::app::config::Config,
        huds: &[crate::app::config::Hud],
        bands: bool,
    ) -> bool {
        self.bands_now = bands;
        self.last_drawn = web_time::Instant::now();
        self.drawn_generation = self.render_generation;
        self.timing = config.debug.gpu_timing;
        if let (true, Some(t)) = (config.debug.gpu_timing, self.timer.as_ref()) {
            // Close the previous frame first: resolve what it wrote, start
            // the readback, and only then reset the slots for this one. See
            // `GpuTimer::resolve` for why it cannot happen at the end.
            let mut enc = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            t.resolve(&mut enc);
            self.queue.submit([enc.finish()]);
            t.after_submit(self.last_iteration);
            t.begin_frame();
        }

        // Same shape and the same reason: the queries this reads belong to
        // the frame before, and the readback must not be waited for.
        if config.debug.occlusion_queries {
            let mut enc = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            self.passes.occlusion.resolve(&mut enc);
            self.queue.submit([enc.finish()]);
            self.passes.occlusion.after_submit(self.last_iteration);
        }

        let surface_view = surface_texture
            .as_ref()
            .map(|t| t.texture.create_view(&wgpu::TextureViewDescriptor { format: Some(self.format), ..Default::default() }));
        let offscreen_view;
        let surface_view = match &surface_view {
            Some(v) => v,
            None => {
                offscreen_view = self
                    .passes
                    .render
                    .render_texture
                    .create_view(&wgpu::TextureViewDescriptor::default());
                &offscreen_view
            }
        };

        // Shadow layers first: one pass each, all in one encoder and one
        // submit.
        //
        // This used to be a submit per layer. The pass was told which layer
        // it was drawing by rewriting `light.view_proj` between layers, and a
        // queue write is ordered against submits rather than against command
        // recording -- so every layer sharing an encoder would have drawn
        // with whichever matrix was written last. The layer index reaches the
        // shader as a dynamic offset now (`uniform::LayerSelect`), nothing is
        // rewritten between passes, and the submits collapse into one.
        // None while the shadows are traced: nothing reads them -- but the
        // rays' guide (`shadows.ray_guide`).
        self.passes.rays = self.rays;
        let n_layers = if self.rays && !self.ray_guided {
            0
        } else {
            (self.uniforms.view.uniform.light.n_layers as usize).min(self.uniforms.shadow.layer_views.len())
        };
        if n_layers > 0 {
            let mut enc = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            // A layer kept from an earlier frame (`shadows.cache`) is not
            // drawn again, nor its slices.
            let kept = |i: usize| self.shadow_reuse.get(i).copied().unwrap_or(false);
            for i in (0..n_layers).filter(|&i| !kept(i)) {
                self.passes.render_shadow_layer(
                    &mut enc,
                    &self.uniforms.shadow.layer_views[i],
                    &self.meshes,
                    &self.shadow_meshes,
                    self.shadow_casters.get(i).map(Vec::as_slice),
                    i as u32,
                    self.timer.as_ref().filter(|_| config.debug.gpu_timing),
                    None,
                );
            }
            // The other bodies of a layer whose body is apart from them, in
            // their slice, with the layer's matrix and cuts.
            let mut slices = n_layers;
            for (i, others) in self.shadow_others.iter().enumerate().take(n_layers) {
                if others.is_empty() {
                    continue;
                }
                let Some(target) = self.uniforms.shadow.layer_views.get(slices) else {
                    break;
                };
                if !kept(i) {
                    self.passes.render_shadow_layer(
                        &mut enc,
                        target,
                        &self.meshes,
                        &self.shadow_meshes,
                        Some(others),
                        i as u32,
                        self.timer.as_ref().filter(|_| config.debug.gpu_timing),
                        None,
                    );
                }
                slices += 1;
            }
            // Each layer's second depth layer, the nearest surface behind its
            // first, drawn by the same casters with that first bound.
            if self.uniforms.view.uniform.light.peeled != 0 && slices + n_layers <= self.uniforms.shadow.layer_views.len() {
                while self.peel_groups.len() < n_layers {
                    let k = self.peel_groups.len();
                    self.peel_groups.push(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("shadow peel"),
                        layout: &self.passes.shadow.peel_layout,
                        entries: &[wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&self.uniforms.shadow.layer_views[k]),
                        }],
                    }));
                }
                for i in (0..n_layers).filter(|&i| !kept(i)) {
                    self.passes.render_shadow_layer(
                        &mut enc,
                        &self.uniforms.shadow.layer_views[slices + i],
                        &self.meshes,
                        &self.shadow_meshes,
                        self.shadow_casters.get(i).map(Vec::as_slice),
                        i as u32,
                        self.timer.as_ref().filter(|_| config.debug.gpu_timing),
                        Some(&self.peel_groups[i]),
                    );
                }
                slices += n_layers;
            }
            // With the Sun a disc, the slices' depth pyramid, which the main
            // pass reads to find where a penumbra can be.
            if config.light.disc_radius() > 0.0 && !(0..n_layers).all(kept) {
                if let Some(pyramid) = &self.uniforms.shadow.pyramid {
                    pyramid.build(&mut enc, slices as u32);
                }
            }
            self.queue.submit([enc.finish()]);
        }

        // A frame whose export is to leave the axes out (`export.axes`)
        // draws them in a second pass, once the exporter has copied the
        // scene, so the window keeps them. Only such a frame: every other one
        // draws everything in the one pass, as before.
        let axes_after_export = self.export_frame
            && !config.export.axes
            && config.axes.style != super::axes::AxesStyle::Off;

        // A traced frame slower than `BANDED_ABOVE_MS`, in the UI app: its
        // bodies drawn in bands, a band a turn of the loop and each about
        // `BAND_MS` of the GPU, so the panels' frames are drawn between them
        // rather than after a whole image of rays -- 0.14 to 0.4 s on an M1
        // Pro. The image as it was is shown meanwhile (`display`), and
        // `render_continue` carries the frame on.
        // Photometry's image is drawn whole, measured or not: its sum wants
        // every band, and its draw is its own.
        if self.probe_traced() && bands && surface_texture.is_none() && self.traced_ms > BANDED_ABOVE_MS && !config.photometry.enabled {
            let rows = self.render_size.1.max(1);
            let total = ((self.traced_ms / BAND_MS).ceil() as u32).clamp(2, MAX_BANDS).min(rows);
            self.hold_image();
            self.banded = Some(Banded {
                next: 0,
                total,
                huds: huds.to_vec(),
                axes_after_export,
                generation: self.render_generation,
                sent: web_time::Instant::now(),
                finished: std::sync::Arc::new(std::sync::Mutex::new(None)),
                busy_ms: 0.0,
            });
            self.send_band(config);
            return false;
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());

        // This frame measured for its light, when it is (`update`), and the
        // telescope frames asked of it.
        self.passes.photometry_tag = self.photometry_tag.take();
        self.passes.telescope_requests = std::mem::take(&mut self.telescope_requests);
        self.passes.render(
            &self.device,
            &self.queue,
            &mut encoder,
            &surface_view,
            &self.uniforms.shadow,
            &self.meshes,
            &self.shadow_meshes,
            config,
            self.timer.as_ref().filter(|_| config.debug.gpu_timing),
            !axes_after_export,
            self.render_size,
            Mat4::of_single(self.uniforms.view.uniform.camera.view_proj),
        );

        if let (Some(texture), false) = (&surface_texture, axes_after_export) {
            self.blit(&mut encoder, texture);
        }

        let frame_submission = self.queue.submit([encoder.finish()]);

        // A traced frame drawn whole: how long its bodies take the GPU, which
        // says whether the next is drawn in bands.
        if self.probe_traced() {
            let finished = std::sync::Arc::new(std::sync::Mutex::new(None));
            let f = finished.clone();
            self.queue.on_submitted_work_done(move || {
                *f.lock().unwrap() = Some(web_time::Instant::now());
            });
            self.traced_probe = Some((web_time::Instant::now(), finished));
        }
        self.render_tail(surface_texture, config, huds, axes_after_export, frame_submission);
        self.facet_job.is_none()
    }

    /// Whether this frame's bodies are traced, and a measure taken of the
    /// last such frame drawn whole, if it is in: a reference image summing,
    /// or the rays. A reference done is its mean, quick.
    fn probe_traced(&mut self) -> bool {
        let measured = self
            .traced_probe
            .as_ref()
            .and_then(|(sent, finished)| finished.lock().unwrap().map(|at| (at - *sent).as_secs_f64() * 1000.0));
        if let Some(ms) = measured {
            self.traced_ms = ms;
            self.traced_probe = None;
        }
        let summing = self.passes.reference_on && self.passes.reference.as_ref().is_none_or(|r| !r.done);
        self.rays && (summing || !self.passes.reference_on)
    }

    /// A frame drawn in bands, or its per-facet shadows traced in ranges,
    /// still being drawn (`render`).
    pub fn frame_in_progress(&self) -> bool {
        self.banded.is_some() || self.facet_job.is_some()
    }

    /// A turn of the page's loop submitted its work: counted until the GPU
    /// has done it, which covers everything submitted before. A turn queued
    /// behind another is said done that much after it: the spacing of their
    /// answers is the GPU's time over it -- for a light scene, the browser's
    /// delay in answering shared among the turns queued.
    #[cfg(target_arch = "wasm32")]
    pub fn count_in_flight(&self) {
        let queued = {
            let mut f = self.in_flight.lock().unwrap();
            f.turns += 1;
            f.turns > 1
        };
        let in_flight = self.in_flight.clone();
        self.queue.on_submitted_work_done(move || {
            let mut f = in_flight.lock().unwrap();
            f.turns = f.turns.saturating_sub(1);
            let now = web_time::Instant::now();
            if let (true, Some(last)) = (queued, f.last_done) {
                let ms = (now - last).as_secs_f64() * 1e3;
                f.turn_ms += 0.1 * (ms - f.turn_ms);
            }
            f.last_done = Some(now);
        });
    }

    /// Too much work queued on the GPU for the page's loop to begin a frame
    /// of its own, or it would run ahead of the GPU with nothing to stop it:
    /// three turns', the bound `render_tail` waits on, once they hold more
    /// than `PAGE_QUEUED_MS` of the GPU's time; else `PAGE_MAX_IN_FLIGHT`.
    /// A light scene's frames wait on the browser's word that the GPU is
    /// done -- in Chrome 1.3 ms, at times 16, for an empty frame -- and more
    /// of them queued is more of them a second, and steadier.
    #[cfg(target_arch = "wasm32")]
    pub fn gpu_backlogged(&self) -> bool {
        let f = self.in_flight.lock().unwrap();
        f.turns >= PAGE_MAX_IN_FLIGHT || (f.turns >= 3 && f.turns as f64 * f.turn_ms > PAGE_QUEUED_MS)
    }

    /// The per-facet shadows the frame just drawn was asked for
    /// (`facet_wanted`), by body.
    pub fn take_facet_results(&mut self) -> Vec<(usize, Vec<f32>)> {
        std::mem::take(&mut self.facet_results)
    }

    /// The per-facet shadows asked for, once the image is drawn: at once,
    /// or with the rays in the UI app a range of facets a turn of the loop
    /// (`continue_facets`).
    fn begin_facets(&mut self) {
        self.facet_results.clear();
        self.write_facet_targets();
        let wanted = std::mem::take(&mut self.facet_wanted);
        if wanted.is_empty() {
            return;
        }
        if self.bands_now && self.rays && self.raytrace.is_some() {
            self.facet_job = Some((wanted.into(), None, Vec::new()));
            return;
        }
        for body in wanted {
            let answer = self.facet_shadow_fractions(body);
            self.facet_results.push((body, answer));
        }
    }

    /// Each body's per-facet lit fractions written into the buffers asked for
    /// (`facet_targets`), on the GPU: the same passes as `facet_shadow_fractions`,
    /// maps' or rays', whole rather than a range a turn, and nothing read back.
    fn write_facet_targets(&mut self) {
        let targets = std::mem::take(&mut self.facet_targets);
        if targets.is_empty() {
            return;
        }
        let lit = self.facet_lit.get_or_insert_with(|| crate::app::facet_lit::FacetLit::new(&self.device));
        let mut bodies: Vec<usize> = targets.iter().map(|(b, _)| *b).collect();
        bodies.sort_unstable();
        bodies.dedup();
        for body in bodies {
            let Some(mesh) = self.meshes.get(1 + body) else {
                continue;
            };
            let to: Vec<&wgpu::Buffer> = targets.iter().filter(|(b, _)| *b == body).map(|(_, t)| t).collect();
            if self.rays
                && let Some(rt) = self.raytrace.as_ref()
            {
                let light = &self.uniforms.view.uniform.light;
                let sun = [light.pos.x as f32, light.pos.y as f32, light.pos.z as f32];
                let guide = self
                    .ray_guided
                    .then(|| self.passes.penumbra.facet_guide(&self.device, &self.queue, &self.passes.bindings, mesh, self.timer.as_ref().filter(|_| self.timing)))
                    .flatten();
                rt.facet_shadows_into(&self.device, &self.queue, body, mesh, sun, light.sun_radius, self.ray_samples, self.ray_probe, guide.as_ref(), lit, &to, self.timer.as_ref().filter(|_| self.timing));
            } else {
                self.passes.penumbra.facets_into(&self.device, &self.queue, &self.passes.bindings, mesh, lit, &to, self.timer.as_ref().filter(|_| self.timing));
            }
        }
    }

    /// Carry the rays' per-facet shadows on: true once every body asked for
    /// has its answer. Never waits on the GPU.
    fn continue_facets(&mut self) -> bool {
        loop {
            let Some((bodies, pass, results)) = self.facet_job.as_mut() else {
                return true;
            };
            if pass.is_none() {
                let Some(body) = bodies.pop_front() else {
                    self.facet_results = std::mem::take(results);
                    self.facet_job = None;
                    return true;
                };
                let Some(mesh) = self.meshes.get(1 + body) else {
                    results.push((body, Vec::new()));
                    continue;
                };
                let Some(rt) = self.raytrace.as_ref() else {
                    results.push((body, Vec::new()));
                    continue;
                };
                // Guided, the maps say first where the disc is traced.
                let guide = self
                    .ray_guided
                    .then(|| self.passes.penumbra.facet_guide(&self.device, &self.queue, &self.passes.bindings, mesh, self.timer.as_ref().filter(|_| self.timing)))
                    .flatten();
                let light = &self.uniforms.view.uniform.light;
                let sun = [light.pos.x as f32, light.pos.y as f32, light.pos.z as f32];
                *pass = rt.facet_pass(
                    &self.device,
                    body,
                    mesh,
                    sun,
                    light.sun_radius,
                    self.ray_samples,
                    self.ray_probe,
                    guide.as_ref(),
                    self.facet_ms_per_facet,
                );
                if pass.is_none() {
                    results.push((body, Vec::new()));
                    continue;
                }
            }
            let rt = self.raytrace.as_ref().unwrap();
            let p = pass.as_mut().unwrap();
            let answer = rt.advance(p, &self.device, &self.queue, BAND_MS, self.timer.as_ref().filter(|_| self.timing));
            self.facet_ms_per_facet = p.ms_per_facet;
            match answer {
                Some(answer) => {
                    results.push((p.body, answer));
                    *pass = None;
                }
                None => return false,
            }
        }
    }

    /// Carry a banded frame on: the next band once the GPU has finished the
    /// last one, and after the last what `render` does after the bodies.
    /// True once the frame is drawn, or dropped because its target is gone --
    /// a resize, a rebuild. Never waits on the GPU.
    pub fn render_continue(&mut self, config: &crate::app::config::Config) -> bool {
        let Some(b) = self.banded.as_mut() else {
            return self.continue_facets();
        };
        if b.generation != self.render_generation {
            self.banded = None;
            return self.continue_facets();
        }
        let _ = self.device.poll(wgpu::PollType::Poll);
        let Some(at) = *b.finished.lock().unwrap() else {
            return false;
        };
        b.busy_ms += (at - b.sent).as_secs_f64() * 1000.0;
        if b.next < b.total {
            self.send_band(config);
            return false;
        }
        let b = self.banded.take().unwrap();
        self.traced_ms = b.busy_ms;
        if config.debug.window {
            println!("[WINDOW] a traced frame in {} bands, {:.1} ms of the GPU", b.total, b.busy_ms);
        }
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.passes
            .render_bands_finish(&self.queue, &mut encoder, &self.meshes, config, !b.axes_after_export);
        let submission = self.queue.submit([encoder.finish()]);
        self.render_tail(None, config, &b.huds, b.axes_after_export, submission);
        self.facet_job.is_none()
    }

    /// The next band of a banded frame, sent, and a callback to say when the
    /// GPU has finished it.
    fn send_band(&mut self, config: &crate::app::config::Config) {
        let rows = self.render_size.1.max(1);
        let Some((i, n)) = self.banded.as_ref().map(|b| (b.next, b.total)) else {
            return;
        };
        let band = (i * rows / n, (i + 1) * rows / n);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("a band") });
        self.passes
            .render_band(&self.device, &mut encoder, &self.meshes, config, self.render_size, band, i == 0);
        self.queue.submit([encoder.finish()]);
        let finished = std::sync::Arc::new(std::sync::Mutex::new(None));
        let f = finished.clone();
        self.queue.on_submitted_work_done(move || {
            *f.lock().unwrap() = Some(web_time::Instant::now());
        });
        let b = self.banded.as_mut().unwrap();
        b.finished = finished;
        b.sent = web_time::Instant::now();
        b.next += 1;
    }

    /// The image as it is, copied, for the UI to show while a banded frame
    /// draws over it (`display`).
    fn hold_image(&mut self) {
        let source = &self.passes.render.render_texture;
        let size = source.size();
        let format = source.format();
        if self.held.as_ref().is_none_or(|h| h.size() != size || h.format() != format) {
            self.held = Some(self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("the image held"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[format.remove_srgb_suffix()],
            }));
        }
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("the image held") });
        encoder.copy_texture_to_texture(
            source.as_image_copy(),
            self.held.as_ref().unwrap().as_image_copy(),
            size,
        );
        self.queue.submit([encoder.finish()]);
    }

    /// What the UI shows of the scene: the image, or while a banded frame
    /// is drawn, the image as it was before it (`hold_image`); and a number
    /// that changes when it is another texture.
    pub fn display(&self) -> (&wgpu::Texture, u64) {
        match (&self.banded, &self.held) {
            (Some(_), Some(held)) => (held, 2 * self.render_generation + 1),
            _ => (&self.passes.render.render_texture, 2 * self.render_generation),
        }
    }

    /// What a frame does once its bodies are drawn: the backlog bounded, the
    /// export, the text, the present.
    fn render_tail(
        &mut self,
        surface_texture: Option<wgpu::SurfaceTexture>,
        config: &crate::app::config::Config,
        huds: &[crate::app::config::Hud],
        axes_after_export: bool,
        frame_submission: wgpu::SubmissionIndex,
    ) {
        let surface_view = surface_texture
            .as_ref()
            .map(|t| t.texture.create_view(&wgpu::TextureViewDescriptor { format: Some(self.format), ..Default::default() }));
        let offscreen_view;
        let surface_view = match &surface_view {
            Some(v) => v,
            None => {
                offscreen_view = self
                    .passes
                    .render
                    .render_texture
                    .create_view(&wgpu::TextureViewDescriptor::default());
                &offscreen_view
            }
        };
        // At most two frames in flight behind this one. Without a bound the
        // loop, once it stopped presenting every frame, ran ahead of the GPU
        // to Metal's limit of 64 in-flight command buffers, and a presenting
        // frame's copy into the drawable queued behind all of them: acquisitions
        // of 130-240 ms and six presents a second, on a scene the GPU draws
        // in 0.94 ms. Two keeps the CPU and the GPU overlapped and the queue
        // shallow, and it makes `step()` honest -- the iteration it returns
        // from is at most two frames ahead of what has been drawn
        // (`notes/2026-09-23_presenter_thread/`).
        self.frame_submissions.push_back(frame_submission);
        if self.frame_submissions.len() > 2 {
            let oldest = self.frame_submissions.pop_front().unwrap();
            let _ = self.device.poll(wgpu::PollType::Wait {
                submission_index: Some(oldest),
                timeout: None,
            });
        }

        // Non-blocking: drains any exports whose GPU->CPU copy finished
        // since the last frame. Runs every frame (not just when exporting)
        // so in-flight exports keep progressing even after export_frame
        // turns back off.
        self.frame_exporter.poll(&self.device);

        // Burn the HUD into the frame about to be exported, when asked for.
        // This has to happen here, before the copy: the on-screen pass below
        // targets the swapchain, which the exporter never reads. Drawing it
        // twice is deliberate -- the window keeps its HUD either way, and the
        // cost is one text pass on exported frames only.
        let (bar_labels, bar_caption) = match (
            config.colorbar.enabled,
            self.colorbar_px,
        ) {
            (true, Some(rect)) => colorbar_labels(
                &config.colorbar,
                config.shading.color_mode,
                rect,
                self.uniforms.globals.uniform.value_min,
                self.uniforms.globals.uniform.value_max,
                self.colorbar_extremes,
            ),
            _ => (Vec::new(), None),
        };

        let axis_labels = axis_label_screen(
            &self.axes_labels,
            &self.uniforms.view.uniform.camera.view_proj,
            &config.axes.unit,
            self.render_size.0 as f32,
            self.render_size.1 as f32,
        );

        let facet_labels = std::mem::take(&mut self.facet_labels);
        let gizmo_labels = self.gizmo_labels.clone();
        let any_text = huds.iter().any(|h| !h.text.is_empty())
            || !axis_labels.is_empty()
            || !facet_labels.is_empty()
            || !bar_labels.is_empty()
            || bar_caption.is_some()
            || !gizmo_labels.is_empty();
        let render_size = (self.render_size.0 as f32, self.render_size.1 as f32);

        // The axes' text -- tick labels, the gizmo's letters -- goes with the
        // axes: into an exported frame when `export.axes` keeps them there,
        // whether or not the HUD goes too. Lettered balls with no letters on
        // them read as a bug, and neither is run state: they are part of the
        // picture, as the lines they label are.
        let export_axes_text = config.export.axes && (!axis_labels.is_empty() || !gizmo_labels.is_empty());
        let export_text = self.export_frame && (config.export.hud || export_axes_text);
        if export_text && any_text {
            let view = self
                .passes
                .render
                .render_texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            let none: &[crate::app::config::Hud] = &[];
            self.draw_text_overlay(
                &view,
                render_size,
                "hud export",
                config,
                if config.export.hud { huds } else { none },
                if config.export.axes { &axis_labels } else { &[] },
                if config.export.hud { &facet_labels } else { &[] },
                if config.export.hud { &bar_labels } else { &[] },
                bar_caption.as_ref().filter(|_| config.export.hud),
                if config.export.axes { &gizmo_labels } else { &[] },
            );
        }

        if self.export_frame {
            self.frame_exporter.export_frame(
                &self.device,
                &self.queue,
                &self.passes.render.render_texture,
                self.render_size.0,
                self.render_size.1,
            );
        }

        // The exporter has its copy: now the axes this frame kept out of it,
        // and the window's copy of the result.
        if axes_after_export {
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            self.passes.render_annotations(
                &mut encoder,
                &surface_view,
                config,
                self.timer.as_ref().filter(|_| config.debug.gpu_timing),
            );
            if let Some(texture) = &surface_texture {
                self.blit(&mut encoder, texture);
            }
            self.queue.submit([encoder.finish()]);
        }

        // In the editor there is no swapchain pass -- `render(None, ..)` --
        // so the HUD went nowhere and a script writing `sim.huds[0].text` saw
        // nothing. It goes into `render_texture` instead, which is what the
        // viewport samples.
        //
        // After the export above, so an exported frame stays clean unless
        // `export_hud` asked otherwise, and before egui reads the texture.
        if surface_texture.is_none() && any_text {
            let view = self
                .passes
                .render
                .render_texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            self.draw_text_overlay(
                &view,
                render_size,
                "hud viewport",
                config,
                huds,
                &axis_labels,
                &facet_labels,
                &bar_labels,
                bar_caption.as_ref(),
                &gizmo_labels,
            );
        }

        // The on-screen HUD: drawn after the blit and straight onto the
        // swapchain, so by itself it stays out of `render_texture` and
        // therefore out of exported frames. `Config::export_hud` adds the
        // separate pass above when it should appear in them too.
        if let (Some(texture), true) = (&surface_texture, any_text) {
            let view = texture
                .texture
                .create_view(&wgpu::TextureViewDescriptor { format: Some(self.format), ..Default::default() });
            let size = (
                self.surface_config.width as f32,
                self.surface_config.height as f32,
            );
            self.draw_text_overlay(
                &view,
                size,
                "hud",
                config,
                huds,
                &axis_labels,
                &facet_labels,
                &bar_labels,
                bar_caption.as_ref(),
                &gizmo_labels,
            );
        }

        if let Some(t) = self.timer.as_ref() {
            self.timings = t.poll(&self.device);
        }

        if config.debug.occlusion_queries {
            self.occlusion = self.passes.occlusion.poll(&self.device);
        }

        if let Some(texture) = surface_texture {
            self.queue.present(texture);
        }

        // The per-facet shadows the frame was asked for, from its maps or the
        // rays, now that it is drawn.
        self.begin_facets();
    }

    /// The render texture onto the surface.
    fn blit(&self, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::SurfaceTexture) {
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.passes.render.render_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &texture.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            // The overlap of the two, not the window's size.
            //
            // This is a straight texel copy, so it cannot scale. While the
            // image follows the window they are equal and it copies the
            // whole frame. A *pinned* `simulation.config.width` makes them
            // differ, and then the window shows the top-left of the image
            // rather than a scaled version of it -- the export still gets
            // the full pinned frame, which is what pinning is for.
            //
            // Without the clamp this is a validation error: a 900x700
            // window copying from a 1600x400 image "would end up
            // overrunning the bounds of the Source texture".
            //
            // Scaling instead of cropping needs a fullscreen textured
            // quad. The editor already does the equivalent, since egui
            // samples the texture into a panel of any size.
            wgpu::Extent3d {
                width: self.surface_config.width.min(self.render_size.0),
                height: self.surface_config.height.min(self.render_size.1),
                depth_or_array_layers: 1,
            },
        );
    }
}

/// Builds the globals uniform from config, filling in any shadow constant the
/// user left automatic from `shadow`.
///
/// `shadow` is `None` before the first fit (or when there is no geometry to
/// fit against), in which case an automatic parameter falls back to 0.0 --
/// i.e. no bias, which shows acne rather than silently hiding a failed fit.
/// Whether the shadows are to be traced: `shadows.method` "rays" or
/// "reference", on a device with ray queries.
fn rays_wanted(config: &crate::app::config::Config) -> bool {
    config.shadows.method.traces()
}

/// Where the camera is and which way it looks, as the uniform holds them.
fn camera_view(globals: &mut super::uniform::Globals, camera: &super::frame::Eye) {
    globals.camera_pos = [camera.pos.x as f32, camera.pos.y as f32, camera.pos.z as f32];
    globals.view_axis = [-camera.dir.x as f32, -camera.dir.y as f32, -camera.dir.z as f32];
    globals.orthographic = (camera.projection.mode == super::frame::ProjectionMode::Orthographic) as u32;
}

/// What a reference image is of: the settings but its own, the camera, the
/// Sun, the bodies -- where they are, their laws and atmospheres, their
/// colours -- the image's size and the meshes. A sum is begun again when it
/// changes -- not the iteration: a script stepping a still scene moves it
/// every frame, and the sum never got past its first sample.
fn reference_scene(
    config: &crate::app::config::Config,
    simulation: &crate::app::simulation::Simulation,
    size: (u32, u32),
    mesh_epoch: u64,
    colors_epoch: u64,
) -> super::reference::Scene {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    // The reference's own settings but its bounces, which change the image:
    // a new error or sample limit carries on from the sum there is. Nor the
    // exposure, which the sum is of the samples over (`reference.rs`) -- only
    // whether there is any light at all -- nor `srgb_mode`, which in the
    // shaded mode changes how the mean is shown and not what is summed: the
    // sum re-encodes what "linear" decodes for its target, the stored values
    // either way; and in the data mode changes nothing, its colours stored
    // as given in both. Both change the shaded sum with `shading.gamma`'s
    // power law.
    let mut c = config.clone();
    c.reference = crate::app::config::Reference { bounces: config.reference.bounces, ..Default::default() };
    // A camera's response is applied to the mean, not summed, and a stretch
    // shows it.
    c.response = Default::default();
    c.stretch = Default::default();
    if config.shading.gamma.is_none() {
        c.light.exposure = if config.light.exposure > 0.0 { 1.0 } else { 0.0 };
    }
    if config.shading.gamma.is_none() || config.shading.color_mode == crate::app::config::ColorMode::Data {
        c.shading.srgb_mode = crate::app::config::SrgbMode::Screen;
    }
    format!("{c:?}").hash(&mut h);
    // The camera's pose and its own projection settings, not its matrix:
    // the near and far planes fitted each frame alternated by a unit in the
    // last place on Dimorphos up close.
    let camera = &simulation.camera;
    let projection = &camera.projection;
    format!("{:?}", projection.mode).hash(&mut h);
    let mut values: Vec<f64> = Vec::new();
    for v in [camera.pos, camera.dir, camera.up, simulation.sun.pos] {
        values.extend(v.to_array().iter().map(|&x| x as f64));
    }
    values.extend([projection.fovy as f64, projection.viewport_scale as f64]);
    for v in [projection.near, projection.far, projection.side] {
        values.push(v.map_or(f64::NAN, |x| x as f64));
    }
    for body in &simulation.bodies {
        values.extend(body.mat.to_cols_array().iter().map(|&x| x as f64));
        format!("{:?} {:?}", body.scattering, body.atmosphere).hash(&mut h);
    }
    super::reference::Scene { settings: h.finish(), size, mesh_epoch, colors_epoch, values }
}

/// The shadow array at `wanted` texels a side, or the largest power of two
/// under it that the GPU's memory holds, and its side. At 16384 a layer is
/// a gigabyte, and with the second depth layers, the near layer and two
/// bodies' acceleration structures it did not fit: wgpu's out-of-memory was
/// fatal, and the app crashed as the resolution was raised up close.
fn shadow_array_that_fits(device: &wgpu::Device, wanted: u32, layers: u32) -> (super::gpu::Texture, u32) {
    let mut side = wanted.max(1);
    loop {
        // Both kinds: the views and the pyramid made of a texture that did
        // not fit fail validation, which was as fatal as the memory.
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let texture = super::gpu::Texture::create_depth_texture_shadow_pass(device, side, side, layers);
        #[cfg(not(target_arch = "wasm32"))]
        let failed = pollster::block_on(memory.pop()).is_some() || pollster::block_on(validation.pop()).is_some();
        // The browser does not let a page wait for the answer: taken as it
        // comes, a failure the browser's console's.
        #[cfg(target_arch = "wasm32")]
        let failed = {
            drop((memory, validation));
            false
        };
        if !failed || side <= 512 {
            if side != wanted {
                println!(
                    "shadows.resolution {wanted} does not fit in the GPU's memory with {layers} layers: {side} instead"
                );
            }
            return (texture, side);
        }
        drop(texture);
        side /= 2;
    }
}

fn build_globals(
    config: &crate::app::config::Config,
    shadow: Option<super::frame::ShadowFit>,
    value_range: (f32, f32),
    image: (u32, u32),
) -> super::uniform::Globals {
    super::uniform::Globals {
        wireframe_fade: config.wireframe.fade as u32,
        wireframe_antialias: config.wireframe.antialias as u32,
        axes_antialias: config.axes.antialias as u32,
        image_size: [image.0.max(1) as f32, image.1.max(1) as f32],
        value_min: value_range.0,
        value_max: value_range.1,

        color: Default::default(),
        color_mode: config.shading.color_mode.code(),

        srgb_mode: config.shading.srgb_mode.code(),
        // Unset is sRGB's own curve, which the shaders take as 0.
        gamma: config.shading.gamma.unwrap_or(0.0) as f32,

        ambient_strength: config.light.ambient,
        light_cube_scale: config.light.cube_scale as f32,

        shadow_resolution: config.shadows.resolution,
        shadow_bias_scale: config
            .shadows.bias_scale
            .or(shadow.map(|s| s.bias_scale))
            .unwrap_or(0.0),
        shadow_bias_minimum: config
            .shadows.bias_minimum
            .or(shadow.map(|s| s.bias_minimum))
            .unwrap_or(0.0),
        shadow_normal_offset_scale: config
            .shadows.normal_offset_scale
            .or(shadow.map(|s| s.normal_offset_scale))
            .unwrap_or(0.0),
        shadow_pcf: config.shadows.pcf,

        extra: config.debug.extra,

        wireframe_mode: config.wireframe.mode,
        wireframe_width: config.wireframe.width,
        wireframe_color: super::gpu::color_vec3(&config.wireframe.color).single(),

        ..Default::default()
    }
}

/// Picks a present mode honouring `vsync`, falling back to the surface's
/// preferred mode (`present_modes[0]`, always supported) when the one we'd
/// want isn't available.
///
/// Note `present_modes[0]` is typically `Fifo` -- it was the unconditional
/// choice before this was configurable, which meant a GPU fast enough to
/// beat the display refresh rate was silently capped by it.
fn pick_present_mode(caps: &wgpu::SurfaceCapabilities, vsync: bool) -> wgpu::PresentMode {
    let picked = pick_present_mode_from(&caps.present_modes, vsync);
    // Printed unconditionally rather than under `debug_window`, because a
    // `vsync = false` that silently got `Fifo` is the difference between a
    // number that means something and the panel's refresh rate, and it has
    // already produced one wrong conclusion in this repo's notes. Not in a
    // browser, where it is always so and the loop does not follow it: a page
    // presents at the display's rate, and its own turns draw the frames
    // between (`App::page_frame`).
    if !vsync && picked != wgpu::PresentMode::Immediate && cfg!(not(target_arch = "wasm32")) {
        println!(
            "[WINDOW] vsync is off but this surface offers no Immediate mode:              presenting {picked:?}, so the loop runs at the display refresh rate.              Available: {:?}",
            caps.present_modes
        );
    }
    picked
}

/// Same choice from the mode list alone, for a `vsync` change made after the
/// adapter has been dropped.
/// Which present mode a `vsync` setting actually gets.
///
/// `vsync = false` asks for `Immediate` and **does not always get it**: a
/// surface that does not offer it falls back to `modes[0]`, which is `Fifo`
/// on Metal -- so the loop runs at the panel's refresh rate no matter what
/// the config says. Worth knowing before reading any it/s figure; the
/// `debug_window` print below names what was chosen.
fn pick_present_mode_from(modes: &[wgpu::PresentMode], vsync: bool) -> wgpu::PresentMode {
    let wanted = if vsync {
        wgpu::PresentMode::Fifo
    } else {
        wgpu::PresentMode::Immediate
    };

    if modes.contains(&wanted) {
        wanted
    } else {
        modes[0]
    }
}

#[cfg(test)]
mod colorbar_tests {
    use super::*;
    use wgpu_text::glyph_brush::HorizontalAlign;

    fn bar(vertical: bool, min_max: bool) -> crate::app::config::Colorbar {
        crate::app::config::Colorbar {
            vertical: Some(vertical),
            min_max,
            label: "Surface temperature (K)".into(),
            ..Default::default()
        }
    }

    /// An outline of four strokes around the strip, a mark at each tick,
    /// and one at each of the data's extremes; no outline when `border` is
    /// off.
    #[test]
    fn the_bar_is_outlined_and_marked_at_its_ticks() {
        let rect = (100.0, 500.0, 320.0, 18.0);
        let cb = bar(false, false);
        let ticks = colorbar_ticks(&cb, 100.0, 380.0).len();
        assert!(ticks >= 3, "{ticks}");
        let quads = |cb: &crate::app::config::Colorbar, extremes| {
            colorbar_lines(cb, crate::app::config::ColorMode::Data, rect, (100.0, 380.0), extremes, (800.0, 600.0)).len() / 6
        };
        assert_eq!(quads(&cb, None), 4 + ticks);
        assert_eq!(quads(&cb, Some((128.6, 371.0))), 4 + ticks + 2);
        let bare = crate::app::config::Colorbar { border: false, ..cb.clone() };
        assert_eq!(quads(&bare, None), ticks);
    }

    /// A mark is centred on the bar's edge, half inside the strip and half
    /// out, and the numbers stand past its outer half. Asked for: "tick size
    /// should be centered on bottom line so be inside and outisde".
    #[test]
    fn a_tick_mark_is_centred_on_the_edge() {
        let (left, top, w, h) = (100.0, 500.0, 320.0, 18.0);
        let size = (800.0, 600.0);
        let cb = crate::app::config::Colorbar { tick_size: 10.0, border: false, ..bar(false, false) };
        let lines = colorbar_lines(&cb, crate::app::config::ColorMode::Data, (left, top, w, h), (100.0, 380.0), None, size);
        // The first tick's quad, its corners back to pixels: across the
        // bottom edge, 5 above it and 5 below.
        let ys: Vec<f32> = lines[..6].iter().map(|v| (1.0 - v.pos[1]) * 0.5 * size.1).collect();
        let (low, high) = ys.iter().fold((f32::MAX, f32::MIN), |(l, h), &y| (l.min(y), h.max(y)));
        assert!((low - (top + h - 5.0)).abs() < 1e-3 && (high - (top + h + 5.0)).abs() < 1e-3, "{low}..{high}");

        let (labels, _) = colorbar_labels(&cb, crate::app::config::ColorMode::Data, (left, top, w, h), 100.0, 380.0, None);
        let number = labels.iter().find(|l| l.0 == "200").expect("a tick number");
        assert_eq!(number.1.1, top + h + 5.0 + COLORBAR_GAP + cb.text_size * 0.5, "past the mark's outer half");
    }

    /// The data's extremes opposite the tick numbers -- above a horizontal
    /// bar, left of a vertical one -- each beyond its own mark, where it
    /// falls on the scale or at the end past which it lies; written as
    /// `min_max_format` says, the numbers alone; the caption over them.
    #[test]
    fn the_extremes_are_written_opposite_the_ticks() {
        let (left, top, w, h) = (100.0, 500.0, 320.0, 18.0);
        // A pinned 200..380 and data from 183.97 to 370.93: the lowest is
        // off the scale's low end.
        let cb = crate::app::config::Colorbar { min_max_format: ".3f".into(), ..bar(false, true) };
        let (labels, caption) = colorbar_labels(&cb, crate::app::config::ColorMode::Data, (left, top, w, h), 200.0, 380.0, Some((183.9666, 370.9291)));
        assert!(caption.is_none(), "a horizontal bar's caption is one of its labels");
        let find = |t: &str| labels.iter().find(|l| l.0 == t).unwrap_or_else(|| panic!("{t}: {labels:?}")).clone();
        let (min, max, caption) = (find("183.967"), find("370.929"), find("Surface temperature (K)"));
        assert_eq!((min.1.0, min.2), (left, HorizontalAlign::Center), "held at the low end, centred on its mark");
        let at = left + w * (370.9291 - 200.0) / 180.0;
        assert!((max.1.0 - at).abs() < 1e-3 && max.2 == HorizontalAlign::Center, "{max:?}");
        assert!(min.1.1 < top && caption.1.1 < min.1.1, "above the bar, the caption above them: {labels:?}");
        let ticks: Vec<_> = labels.iter().filter(|l| l.1.1 > top + h).collect();
        assert!(ticks.len() >= 3 && ticks.iter().all(|l| l.2 == HorizontalAlign::Center), "the numbers below: {ticks:?}");

        // Values off the ticks' round numbers, which are written bare too.
        let cb = crate::app::config::Colorbar { min_max_format: ".0f".into(), ..bar(true, true) };
        let (labels, _) = colorbar_labels(&cb, crate::app::config::ColorMode::Data, (left, top, 18.0, 320.0), 200.0, 380.0, Some((262.4, 311.8)));
        let find = |t: &str| labels.iter().find(|l| l.0 == t).unwrap_or_else(|| panic!("{t}: {labels:?}")).clone();
        let (min, max) = (find("262"), find("312"));
        assert!(min.1.0 < left && max.1.0 < left && min.2 == HorizontalAlign::Right, "{labels:?}");
        let level = |v: f32| top + 320.0 * (1.0 - (v - 200.0) / 180.0);
        assert!((min.1.1 - level(262.4)).abs() < 1e-3 && (max.1.1 - level(311.8)).abs() < 1e-3, "level with their marks");
        assert!(labels.iter().filter(|l| l.2 == HorizontalAlign::Left).all(|l| l.1.0 > left + 18.0));

        let (plain, _) = colorbar_labels(&bar(false, false), crate::app::config::ColorMode::Data, (left, top, w, h), 200.0, 380.0, None);
        assert!(plain.iter().all(|l| l.0 != "184" && l.0 != "371"), "only when asked for: {plain:?}");

        // A surface all at one temperature: both marks on one spot, the two
        // numbers pushed apart about it, far enough not to touch.
        let cb = crate::app::config::Colorbar { min_max_format: ".1f".into(), ..bar(false, true) };
        let (labels, _) = colorbar_labels(&cb, crate::app::config::ColorMode::Data, (left, top, w, h), 200.0, 380.0, Some((280.0, 280.4)));
        let (a, b) = (find_in(&labels, "280.0"), find_in(&labels, "280.4"));
        let mark = left + w * 80.2 / 180.0;
        assert!(b.1.0 - a.1.0 >= 4.0 * 0.55 * 13.0 && ((a.1.0 + b.1.0) * 0.5 - mark).abs() < 0.5, "{a:?} {b:?}");
    }

    fn find_in(labels: &[(String, (f32, f32), HorizontalAlign)], t: &str) -> (String, (f32, f32), HorizontalAlign) {
        labels.iter().find(|l| l.0 == t).unwrap_or_else(|| panic!("{t}: {labels:?}")).clone()
    }

    /// A vertical bar's caption comes back apart, to be drawn turned beside
    /// its tick numbers, halfway up; a horizontal bar's is one of its labels.
    #[test]
    fn a_vertical_bars_caption_comes_apart_to_be_turned() {
        let (left, top, w, h) = (40.0, 100.0, 18.0, 320.0);
        let (labels, caption) = colorbar_labels(&bar(true, false), crate::app::config::ColorMode::Data, (left, top, w, h), 200.0, 380.0, None);
        let (text, (x, y)) = caption.expect("turned apart");
        assert_eq!(text, "Surface temperature (K)");
        assert!(x > left + w && (y - (top + h * 0.5)).abs() < 1e-4, "{x} {y}");
        assert!(labels.iter().all(|l| l.0 != text), "not drawn flat as well");
    }

    /// Turned about its point, a caption reads upwards: along its text is
    /// up the screen, and its point stays where it was.
    #[test]
    fn the_caption_reads_upwards() {
        let (w, h, pivot) = (800.0, 600.0, (700.0, 300.0));
        let m = glam::Mat4::from_cols_array_2d(&caption_matrix(pivot, w, h));
        let o = glam::Mat4::from_cols_array_2d(&wgpu_text::ortho(w, h));
        let at = |m: glam::Mat4, x: f32, y: f32| m * glam::Vec4::new(x, y, 0.0, 1.0);
        assert!((at(m, pivot.0, pivot.1) - at(o, pivot.0, pivot.1)).length() < 1e-6, "the point stays");
        assert!((at(m, pivot.0 + 10.0, pivot.1) - at(o, pivot.0, pivot.1 - 10.0)).length() < 1e-6, "along the text is up");
        assert!((at(m, pivot.0, pivot.1 + 10.0) - at(o, pivot.0 + 10.0, pivot.1)).length() < 1e-6, "below the text is to its right");
    }

    /// An edge is taken within a few pixels of it, along the bar; inside
    /// and away from it, nothing, so a click there still picks a facet.
    #[test]
    fn an_edge_is_taken_near_it() {
        let rect = (100.0, 500.0, 320.0, 18.0);
        assert_eq!(colorbar_edge_at(rect, (103.0, 509.0)), Some(BarEdge::Left));
        assert_eq!(colorbar_edge_at(rect, (425.0, 505.0)), Some(BarEdge::Right));
        assert_eq!(colorbar_edge_at(rect, (250.0, 497.0)), Some(BarEdge::Top));
        assert_eq!(colorbar_edge_at(rect, (250.0, 521.0)), Some(BarEdge::Bottom));
        assert_eq!(colorbar_edge_at(rect, (250.0, 470.0)), None, "above it");
        assert_eq!(colorbar_edge_at(rect, (600.0, 509.0)), None, "past its end");
    }

    /// Dragged, the grabbed edge follows the pointer: the other one held, or
    /// about a centre anchor both moving; and the rectangle the renderer then
    /// draws has the edge where the pointer let go.
    #[test]
    fn a_dragged_edge_follows_the_pointer() {
        use crate::app::config::HudAnchor;
        let image = (1000.0, 800.0);
        let with = |cb: &crate::app::config::Colorbar, (l, t, x, y)| crate::app::config::Colorbar {
            length: l,
            thickness: t,
            x,
            y,
            ..cb.clone()
        };

        // Bottom centre: the right end dragged out 40, both ends move.
        let cb = crate::app::config::Colorbar { vertical: Some(false), ..Default::default() };
        let (l0, t0, w0, _) = colorbar_rect(&cb, image);
        let after = with(&cb, colorbar_resized(&cb, image, BarEdge::Right, (l0 + w0 + 40.0, 0.0)));
        let (l, _, w, _) = colorbar_rect(&after, image);
        assert!((w - (w0 + 80.0)).abs() < 1e-3 && (l + w - (l0 + w0 + 40.0)).abs() < 1e-3, "{l} {w}");
        // Its top dragged up 10: thicker, the bottom held by the anchor.
        let after = with(&cb, colorbar_resized(&cb, image, BarEdge::Top, (0.0, t0 - 10.0)));
        let (_, t, _, h) = colorbar_rect(&after, image);
        assert!((t - (t0 - 10.0)).abs() < 1e-3 && (h - (cb.thickness + 10.0)).abs() < 1e-3, "{t} {h}");
        // Its bottom dragged down 6: thicker, and the inset follows.
        let after = with(&cb, colorbar_resized(&cb, image, BarEdge::Bottom, (0.0, t0 + cb.thickness + 6.0)));
        let (_, t, _, h) = colorbar_rect(&after, image);
        assert!((t - t0).abs() < 1e-3 && (h - (cb.thickness + 6.0)).abs() < 1e-3, "{t} {h}");

        // Top left, vertical: the bottom end dragged up, the top held.
        let cb = crate::app::config::Colorbar { anchor: HudAnchor::TopLeft, vertical: Some(true), x: 20.0, y: 30.0, ..Default::default() };
        let after = with(&cb, colorbar_resized(&cb, image, BarEdge::Bottom, (0.0, 30.0 + 200.0)));
        let (l, t, _, h) = colorbar_rect(&after, image);
        assert_eq!((l, t, h), (20.0, 30.0, 200.0));
        // Its left edge dragged left 8: thicker, the right side held.
        let (l0, _, w0, _) = colorbar_rect(&cb, image);
        let after = with(&cb, colorbar_resized(&cb, image, BarEdge::Left, (l0 - 8.0, 0.0)));
        let (l, _, w, _) = colorbar_rect(&after, image);
        assert!((l - (l0 - 8.0)).abs() < 1e-3 && (l + w - (l0 + w0)).abs() < 1e-3, "{l} {w}");

        // Never shorter than 16 pixels, nor thinner than 4.
        let (length, thickness, _, _) = colorbar_resized(&cb, image, BarEdge::Bottom, (0.0, -500.0));
        assert_eq!(length, 16.0);
        let (_, thickness2, _, _) = colorbar_resized(&cb, image, BarEdge::Right, (-500.0, 0.0));
        assert_eq!((thickness, thickness2), (cb.thickness, 4.0));
    }

    #[test]
    fn a_format_spec_writes_as_python_s() {
        assert_eq!(format_spec(183.9666, ".0f"), "184");
        assert_eq!(format_spec(183.9666, ".3f"), "183.967");
        assert_eq!(format_spec(183.9666, ".2e"), "1.84e+02");
        assert_eq!(format_spec(0.00123, ".1e"), "1.2e-03");
        assert_eq!(format_spec(183.9666, "d"), "184");
        assert_eq!(format_spec(183.9666, ":.2f"), "183.97");
        assert_eq!(format_spec(183.9666, ""), "184");
        assert_eq!(format_spec(183.9666, "nonsense"), "184");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aabb(center: Vec3, half: Float) -> crate::mesh::Aabb {
        crate::mesh::Aabb {
            min: center - Vec3::splat(half),
            max: center + Vec3::splat(half),
        }
    }

    fn body_at(centre: Vec3, half: Float) -> crate::app::body::Body {
        let mut mesh = crate::mesh::Mesh::load("res/cube.obj", move |v| v * half + centre);
        mesh.bounds = crate::mesh::Aabb::from_positions(&mesh.positions);
        crate::app::body::Body {
            mesh: Some(crate::locked::Locked::new(mesh)),
            ..Default::default()
        }
    }

    /// The Visibility panel must name the plane a body fell off, not the
    /// opposite one.
    ///
    /// `diagnose` tests clip-space depth directly, and reversed-Z moved the
    /// near plane to `z = w` and the far one to `z = 0`. The two tests kept
    /// their old senses through that, so every body clipped near was reported
    /// as clipped far and the other way round -- invisibly, since the visible
    /// count is right either way and only the labels swap.
    #[test]
    fn a_clipped_body_is_reported_against_the_plane_it_actually_left() {
        let mut sim = crate::app::simulation::Simulation::new();
        // One in view, *two* behind the eye and one far beyond it. The counts
        // have to be unequal: with one body on each side a swap merely
        // exchanges which is which, and both counts still read 1.
        sim.bodies.push(body_at(Vec3::new(0.0, 0.0, 0.0), 1.0));
        sim.bodies.push(body_at(Vec3::new(0.0, -60.0, 0.0), 1.0));
        sim.bodies.push(body_at(Vec3::new(0.0, -90.0, 0.0), 1.0));
        sim.bodies.push(body_at(Vec3::new(0.0, 1.0e6, 0.0), 1.0));

        let mut eye = crate::app::frame::Eye::new();
        eye.pos = Vec3::new(0.0, -30.0, 0.0);
        eye.anchor = Vec3::ZERO;
        eye.look_anchor();
        // Pinned, so the fit cannot quietly stretch to take all three in.
        eye.projection.near = Some(1.0);
        eye.projection.far = Some(100.0);
        eye.projection.resolve_manual();

        let view_proj = eye.view_proj(1.0).expect("a basis");
        let config = crate::app::config::Config::default();
        let d = diagnose(&sim, &config, &view_proj.single());

        assert_eq!(d.n_bodies, 4);
        assert_eq!(d.n_visible, 1, "only the one in front is visible");
        assert_eq!(d.out_near, 2, "both bodies behind the eye are clipped near");
        assert_eq!(d.out_far, 1, "the body past the far plane is clipped far");
    }

    /// The fitted half-extent must describe the body, whatever direction the
    /// light comes from.
    ///
    /// It used to be recovered afterwards as `1.0 / view_proj.x_axis.x`, which
    /// is `side / |R[0][0]|` -- correct only when the light looks down an
    /// axis. At the Hera Mars swing-by geometry `R[0][0]` fell below
    /// `f32::EPSILON` and a `1.0` fallback took over, so Mars was biased as a
    /// 1 km body instead of a 3,788 km one and the whole disc rendered with
    /// self-shadow acne no automatic setting could clear.
    /// The caster test rejects a body only when the GPU would have clipped
    /// every fragment of it: beside the frustum, out; astride its edge, in;
    /// inside, in; beyond the far plane, out.
    #[test]
    fn a_body_beside_the_layer_is_skipped_and_one_astride_it_is_not() {
        let unit = crate::mesh::Aabb {
            min: Vec3::splat(-1.0),
            max: Vec3::splat(1.0),
        };
        let at = |x: Float, y: Float, z: Float| crate::mesh::Aabb {
            min: unit.min + Vec3::new(x, y, z),
            max: unit.max + Vec3::new(x, y, z),
        };
        // Light along -z, from z = +10 towards the origin, a scene 20 wide.
        let scene = at(0.0, 0.0, 0.0);
        let scene = crate::mesh::Aabb {
            min: scene.min * 10.0,
            max: scene.max * 10.0,
        };
        let fit = fit_light_view_proj(Vec3::new(0.0, 0.0, 100.0), &unit, &scene, Vec3::Y);
        let vp = &fit.view_proj;

        assert!(aabb_may_hit_frustum(&unit, vp), "the layer's own body is inside");
        assert!(
            aabb_may_hit_frustum(&at(0.0, 0.0, 5.0), vp),
            "a body between the Sun and it casts"
        );
        assert!(
            !aabb_may_hit_frustum(&at(5.0, 0.0, 0.0), vp),
            "a body wholly beside the frustum cannot"
        );
        assert!(
            !aabb_may_hit_frustum(&at(0.0, -5.0, 3.0), vp),
            "nor one beside it in y, whatever its depth"
        );
        assert!(
            aabb_may_hit_frustum(&at(2.0, 0.0, 0.0), vp),
            "one astride the frustum's edge is kept"
        );
        assert!(
            !aabb_may_hit_frustum(&at(0.0, 0.0, -40.0), vp),
            "one beyond the far plane is not"
        );
        assert!(
            !aabb_may_hit_frustum(&crate::mesh::Aabb::empty(), vp),
            "an empty box draws nothing"
        );
    }

    #[test]
    fn light_fit_reports_its_own_extent_from_every_direction() {
        let r = 3396.0;
        let body = aabb(Vec3::new(1.0e5, -2.0e4, 3.0e4), r);
        let scene = body.union(&aabb(Vec3::new(9.0e4, -1.0e4, 2.0e4), 10.0));

        // Includes directions that put a near-zero in the view rotation, which
        // is exactly the case that used to collapse to the fallback.
        let dirs = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 1.0, 1.0).normalize(),
            Vec3::new(-0.3, 0.87, 0.39).normalize(),
        ];

        for d in dirs {
            let sun = body.center() + d * 2.5e8;
            let fit = fit_light_view_proj(sun, &body, &scene, Vec3::Y);

            // A sphere of radius r inside its AABB: the box half-diagonal is
            // r*sqrt(3), and the fit pads by 5%.
            let lo = r * 1.05;
            let hi = r * 3.0f64.sqrt() as Float * 1.05 * 1.001;
            assert!(
                fit.side >= lo && fit.side <= hi,
                "side {} outside [{}, {}] for light dir {:?}",
                fit.side,
                lo,
                hi,
                d
            );
            assert!(fit.far > fit.near, "degenerate depth range for {:?}", d);

            // The whole scene has to sit inside the depth slab, or occluders
            // in front of the body stop casting into its layer.
            for c in scene.corners() {
                let z = -fit.view.transform_point3(c).z;
                assert!(
                    z >= fit.near && z <= fit.far,
                    "scene corner at depth {} outside [{}, {}] for {:?}",
                    z,
                    fit.near,
                    fit.far,
                    d
                );
            }
        }
    }

    /// The light matrix must not carry the Sun's distance. It used to: the
    /// eye sat at `sun.pos`, so with the Sun at its true 1 AU the matrix held
    /// a translation of 1.5e8 km, which the GPU applies in f32 with a
    /// precision of about 9 km -- a 2 km scene collapsed into one quantum
    /// and rendered black. The projection is orthographic, so the eye only
    /// has to be on the line from the Sun; it sits just outside the scene.
    #[test]
    fn light_fit_survives_the_sun_at_its_true_distance() {
        let r = 0.4;
        let body = aabb(Vec3::new(0.3, -0.2, 0.1), r);
        let scene = body.union(&aabb(Vec3::new(1.2, 0.0, 0.0), 0.1));
        let target = body.center();
        let reach = scene
            .corners()
            .into_iter()
            .map(|c| (c - target).length())
            .fold(0.0 as Float, Float::max);

        for d in [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(-0.3, 0.87, 0.39).normalize(),
            Vec3::new(1.0, 1.0, 1.0).normalize(),
        ] {
            let sun = target + d * 1.496e8;
            let fit = fit_light_view_proj(sun, &body, &scene, Vec3::Y);

            let (lo, hi) = (r * 1.05, r * 3.0f64.sqrt() as Float * 1.05 * 1.001);
            assert!(
                fit.side >= lo && fit.side <= hi,
                "side {} outside [{}, {}] for {:?}",
                fit.side,
                lo,
                hi,
                d
            );
            // The translation is the eye's own coordinates and nothing
            // larger: the Sun's distance stays out of the matrix.
            let shift = fit.view.w_axis.truncate().length();
            let bound = target.length() + 4.0 * reach + 1.0;
            assert!(
                shift <= bound,
                "light view carries a translation of {shift}, bound {bound}, for {:?}",
                d
            );
            for c in scene.corners() {
                let z = -fit.view.transform_point3(c).z;
                assert!(
                    z >= fit.near && z <= fit.far,
                    "scene corner at depth {} outside [{}, {}] for {:?}",
                    z,
                    fit.near,
                    fit.far,
                    d
                );
            }
        }
    }
}
