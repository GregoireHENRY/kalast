use crate::Mat4;

/// Where a thermal image's radiance comes from: given from the host, one value a facet of every body in the facet-id
/// pass's order, or each body's `GpuRadiance` on the window's GPU, `n_bands` values a facet, the one at `band` used.
#[derive(Debug)]
pub enum ThermalSource {
    Host(Vec<f32>),
    Gpu { parts: Vec<(wgpu::Buffer, u32, u32)>, band: u32 },
}

#[derive(Debug)]
pub struct ThermalImageRequest {
    pub source: ThermalSource,
    /// The observer's distance, for an orthographic camera's flux (its pixels are areas, not solid angles).
    pub distance: f64,
}

#[derive(Debug)]
pub struct Simulation {
    /// How this simulation is shaded, shadowed, labelled and exported.
    ///
    /// Owned here, not by `App`. Nearly every option describes the thing
    /// being simulated or the image made of it, so this is where it belongs;
    /// `App` has a config of its own for the application around it.
    ///
    /// A handle rather than a plain field because Python holds it too --
    /// `app.simulation.config` has to stay reachable while the render loop
    /// borrows the simulation.
    pub config: crate::locked::Locked<crate::app::config::Config>,

    pub state: State,

    pub bodies: Vec<crate::app::body::Body>,
    pub camera: crate::app::frame::Eye,
    pub sun: crate::app::frame::Eye,

    pub export: bool,
    pub export_once: bool,

    /// One-off request for a single body's fractions, for callers that only
    /// want them at particular epochs. `config.shadows.access_shadow_map` is the usual
    /// route and covers every body every frame.
    pub facet_shadow_request: Option<usize>,
    /// Per-facet occluded fractions, indexed by body. Empty for bodies not
    /// queried this frame. Written after the render pass, which is the first
    /// moment the shadow map reflects this frame's geometry.
    pub facet_shadow_result: Vec<Vec<f32>>,
    /// Buffers of the thermal model's GPU parts that a body's per-facet lit fractions are written into every
    /// frame, on the GPU, nothing read back (`sim.shadows_into`): `(body, buffer)`.
    pub facet_lit_targets: Vec<(usize, wgpu::Buffer)>,
    /// The device and queue the window draws with, once it is open: for the thermal model's GPU parts to run
    /// where the renderer's results are (`sim.gpu_context()`).
    pub gpu: Option<std::sync::Arc<crate::gpu::Context>>,

    /// One-off request for the camera-view facet index map. Never a
    /// per-frame config flag: it costs a second geometry pass and a blocking
    /// readback, and it is wanted for the handful of frames a data product
    /// comes from, not for every frame of a run.
    pub facet_id_request: bool,
    /// `(pixels, offsets, width, height)` from the last request. Pixels hold
    /// `1 + offset[body] + facet`, or 0 where no facet was drawn.
    pub facet_id_result: Option<(Vec<u32>, Vec<u32>, u32, u32)>,

    /// The thermal image asked for this frame (`sim.request_thermal_image`): the radiance of each facet of every
    /// body, and the observer's distance for an orthographic camera's flux.
    pub thermal_image_request: Option<ThermalImageRequest>,
    /// The image drawn, `(radiance a pixel, width, height, flux at the camera)`.
    pub thermal_image_result: Option<(Vec<f32>, u32, u32, f64)>,

    /// Pending pick: the pixel to read the facet id at. The same second
    /// geometry pass as `facet_id_request`, reading back one texel instead of
    /// the whole target -- which is the difference between a data product and
    /// something a click can afford.
    pub facet_pick_request: Option<(u32, u32)>,
    pub facet_pick_result: Option<FacetPick>,

    /// Pending hemicube request: `(body, facets, resolution, batch)`.
    /// A one-off like the ID map, and for the same reason -- it is a
    /// precompute, not something a frame loop should carry.
    pub hemicube_request: Option<(usize, Vec<u32>, u32, u32)>,
    /// From the last request: row-major view factors, the number of rows,
    /// the total facet count across bodies, and each body's index offset.
    pub hemicube_result: Option<(Vec<f32>, usize, usize, Vec<u32>)>,

    /// Text drawn in the window's top-left corner, or empty for none.
    ///
    /// Set from a callback. Deliberately a free string rather than an
    /// automatic iteration counter: the number worth watching is usually not
    /// `state.iteration` -- a TPM run steps its own counter, which stops
    /// while a view-factor rebuild spans several frames, so the two diverge.
    ///
    /// Drawn onto the swapchain after the scene has been blitted to it, so it
    /// never reaches `render_texture` and never appears in exported frames.
    /// The live HUDs, shared with `Config::huds` -- the same objects, so
    /// editing one here is editing the one that gets drawn.
    pub huds: Vec<crate::locked::Locked<crate::app::config::Hud>>,

    /// Set when a body's geometry has been replaced rather than moved --
    /// a mesh reloaded from another file, flattened or smoothed, a body
    /// added in the middle or removed. The GPU buffers are built from the
    /// meshes once and then only their transforms are re-uploaded, so a
    /// change of topology is invisible until they are rebuilt; `sync_meshes`
    /// takes this flag and does that.
    ///
    /// Adding or removing at the *end* is noticed on its own, from the body
    /// count. This is for everything that leaves the count the same, or
    /// shifts which body an index means.
    pub meshes_dirty: bool,
    /// A reference image's progress (`reference`), set by the window each
    /// frame.
    pub reference: ReferenceState,
    /// A stretch's limits as last read back (`config.stretch`): low, high,
    /// and the image's least and greatest values; `None` without one. Set by
    /// the window each frame.
    pub stretch_limits: Option<[f32; 4]>,
    /// The flux of what the camera saw, frame by frame (`config.photometry`):
    /// appended as the readbacks arrive, a frame or two after their frames,
    /// for a script to take (`take_fluxes`).
    pub fluxes: Vec<crate::app::photometry::Flux>,
    /// The last of them, for the panel.
    pub photometry_last: Option<crate::app::photometry::Flux>,
    /// Readbacks of fluxes still in flight, set by the window each frame.
    pub photometry_pending: usize,
    /// Telescope frames asked of the frames to come (`app::telescope`), each
    /// tagged with the iteration whose frame makes it.
    pub exposures: Vec<crate::app::telescope::Request>,
    /// Those written since `take_exposed`, and those still being made,
    /// read or written, set by the window each frame.
    pub exposed: Vec<crate::app::telescope::Exposed>,
    pub exposures_pending: usize,
    /// A telescope frame has been made, to be shown (`telescope.show`):
    /// what the settings show its switch for.
    pub telescope_frame: bool,
    /// Whether this frame's shadows, the image's and the per-facet query's,
    /// were traced with rays:
    /// `shadows.method` "rays" and the GPU able to, set by the window each frame.
    pub rays: bool,

    /// Facets picked by clicking, or added by index.
    ///
    /// Each remembers what its vertices looked like before, so deselecting
    /// puts the facet back rather than leaving it a colour nobody chose.
    pub selected_facets: Vec<Selection>,

    /// What the last rendered frame could actually see. Written by the
    /// renderer after the frustums are fitted, read by the HUD placeholders.
    pub diagnostics: Diagnostics,

    /// The size in pixels of the image the last frame was drawn at: what
    /// `project` measures in, and what an exported frame measures. `(0, 0)`
    /// until a frame has been drawn.
    ///
    /// Written by the renderer, the only thing that knows it: `config.image`
    /// is a request whose `(0, 0)` means "follow the window", and the
    /// editor's viewport overrides it with its own size.
    pub image_size: (u32, u32),
    /// The range the data map spanned in the last frame drawn, `data_range`'s
    /// while `shading.color_mode` is 1. Written by the renderer, as
    /// `image_size` is, and read by the panel that names a selected facet's
    /// colour beside its value -- the colour the surface shows.
    pub value_range: (f32, f32),
}

/// The lowest and highest finite value the bodies carry, `None` with none.
/// A pass over every value.
pub fn data_extremes(bodies: &[super::body::Body]) -> Option<(f32, f32)> {
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for body in bodies {
        let Some(mesh) = body.mesh.as_ref() else { continue };
        for v in &mesh.borrow().values {
            let v = *v as f32;
            if v.is_finite() {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

/// The range the data map spans: `data.value_min` and `value_max` where
/// pinned, each on its own, else fitted to the finite values the bodies
/// carry -- `0..1` with none. A pass over every value, unless both are
/// pinned.
pub fn data_range(config: &crate::app::config::Config, bodies: &[super::body::Body]) -> (f32, f32) {
    let fit = || data_extremes(bodies).unwrap_or((0.0, 1.0));
    match (config.data.value_min, config.data.value_max) {
        (Some(lo), Some(hi)) => (lo, hi),
        (lo, hi) => {
            let (a, b) = fit();
            (lo.unwrap_or(a), hi.unwrap_or(b))
        }
    }
}

/// Which bodies the camera frustum contains, and why the others are missing.
///
/// The automatic frustum fits to the bodies, so a body outside it is usually a
/// sign something else is wrong -- a stale transform, a body parked far away
/// to hide it, a pinned plane left over from an older script. Worth being able
/// to see rather than infer from an empty frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct Diagnostics {
    pub n_bodies: usize,
    pub n_visible: usize,
    /// Bodies wholly outside one plane. A body can only be counted once, so
    /// these sum with `n_visible` to `n_bodies`.
    pub out_near: usize,
    pub out_far: usize,
    pub out_side: usize,
    /// The debug light cube is enabled but sits beyond the camera's far
    /// plane, so it is being drawn and clipped away.
    pub light_cube_clipped: bool,
    /// Per-pass GPU times, when `config.debug.gpu_timing` is on. All zero and
    /// `valid: false` otherwise, and on an adapter without timestamp queries.
    pub gpu: crate::app::gpu_timing::Timings,
    /// What each body actually drew, when `config.debug.occlusion_queries` is on.
    /// `valid: false` otherwise, and until the first readback lands.
    pub occlusion: crate::app::occlusion::Counts,
}

impl Simulation {
    /// The fluxes measured since the last call (`config.photometry`), in
    /// the order of their iterations: each arrives a frame or two after the
    /// frame it measures.
    pub fn take_fluxes(&mut self) -> Vec<crate::app::photometry::Flux> {
        std::mem::take(&mut self.fluxes)
    }

    /// Ask for a telescope's frame of the frame this iteration draws
    /// (`app::telescope`): its light the frame's photometry. Needs
    /// `config.photometry`.
    pub fn expose(&mut self, mut request: crate::app::telescope::Request) {
        request.iteration = self.state.iteration as u64;
        self.exposures.push(request);
    }

    /// The frames written since the last call, in the order of their
    /// iterations.
    pub fn take_exposed(&mut self) -> Vec<crate::app::telescope::Exposed> {
        std::mem::take(&mut self.exposed)
    }

    pub fn new() -> Self {
        let mut sun = crate::app::frame::Eye::new();
        sun.projection.mode = crate::app::frame::ProjectionMode::Orthographic;

        Self {
            config: crate::locked::Locked::new(crate::app::config::Config::default()),

            state: State::new(),

            bodies: vec![],
            camera: crate::app::frame::Eye::standing_back(),
            sun,

            export: false,
            export_once: false,

            facet_shadow_request: None,
            facet_shadow_result: vec![],
            facet_lit_targets: Vec::new(),
            gpu: None,

            facet_id_request: false,
            facet_id_result: None,
            thermal_image_request: None,
            thermal_image_result: None,

            facet_pick_request: None,
            facet_pick_result: None,

            hemicube_request: None,
            hemicube_result: None,
            huds: Vec::new(),
            selected_facets: Vec::new(),
            meshes_dirty: false,
            rays: false,
            reference: ReferenceState::default(),
            stretch_limits: None,
            fluxes: Vec::new(),
            photometry_last: None,
            photometry_pending: 0,
            exposures: Vec::new(),
            exposed: Vec::new(),
            exposures_pending: 0,
            telescope_frame: false,
            diagnostics: Diagnostics::default(),
            image_size: (0, 0),
            value_range: (0.0, 1.0),
        }
    }

    /// Load a mesh as a body. Flat by default -- each facet owning its three
    /// vertices, which is what per-facet data, the wireframe overlay and the
    /// facet index map need. `smooth` keeps the file's shared vertices
    /// instead, for a smooth-shaded surface.
    /// Point the camera and the Sun at everything loaded.
    ///
    /// What a mesh opened with nothing else set needs: `./kalast some.obj`
    /// gave a black window, camera and Sun both at the origin, inside the
    /// body. The camera stands where Blender's default view stands, backed
    /// off until the whole scene fits; the Sun stands where Blender's
    /// default light stands -- high, and to the camera's right rather than
    /// behind it, so the relief reads. Bounds are taken through each body's
    /// transform, so a body placed by its `mat` counts where it is.
    pub fn frame_all(&mut self) {
        // By the scene's sphere, which a spinning body leaves as it is: the
        // same framing whenever it is asked for.
        let Some((centre, radius)) = self.scene_sphere() else {
            return;
        };
        // Blender's default camera, `BLENDER_VIEW`, and its default light,
        // `(4.08, 1.01, 5.90)`, both toward the origin: the view everyone who
        // has opened Blender knows.
        self.camera.frame_sphere(centre, radius, crate::app::frame::BLENDER_VIEW);
        let radius = radius.max(1e-6);
        self.sun.anchor = centre;
        self.sun.anchor_body = None;
        self.sun.pos = centre + crate::Vec3::new(4.08, 1.01, 5.90).normalize() * radius * 10.0;
        self.sun.look_anchor();
    }

    /// A mesh dressed to be looked at rather than measured, as the page shown
    /// inside another shows one (`web/embed.js`): no wireframe, a little
    /// ambient light so that a shadow is dark rather than black, an exposure
    /// that leaves lit ground grey rather than white, and the Sun over the
    /// viewer's left shoulder -- 50 degrees left of the camera and 35 above
    /// it, a phase of 58 degrees -- so that the relief shows. After
    /// `frame_all`, from the camera it placed.
    pub fn dress_for_viewing(&mut self) {
        let Some((centre, radius)) = self.scene_sphere() else {
            return;
        };
        {
            let mut config = self.config.borrow_mut();
            config.wireframe.mode = 0;
            config.light.ambient = 0.08;
            config.light.exposure = 0.55;
        }
        self.sun.anchor = centre;
        self.sun.anchor_body = None;
        self.sun.pos = centre + self.sun_for_viewing() * radius.max(1e-6) * 10.0;
        self.sun.look_anchor();
    }

    /// Where a Sun lights the view well: 50 degrees left of the camera's back
    /// and 35 up, a unit vector.
    fn sun_for_viewing(&self) -> crate::Vec3 {
        let (sa, ca) = (50.0 as crate::Float).to_radians().sin_cos();
        let (se, ce) = (35.0 as crate::Float).to_radians().sin_cos();
        (self.camera.back() * ce * ca - self.camera.right() * ce * sa + self.camera.up() * se).normalize()
    }

    /// The Sun placed to light what the UI app just loaded, when nothing has
    /// placed it: at its default, the origin, a body there was lit from
    /// inside itself (the user: "by default Sun is 0 0 0 which when loading a
    /// body doesnt show it, make Sun somewhere else"). Where `dress_for_viewing`
    /// puts it, at 1 au, the distance a script gives it. A script's Sun, set,
    /// is left alone, and so is the default for scripts, whose bodies may go
    /// round the Sun at the origin.
    pub fn light_for_viewing(&mut self) {
        if self.sun.pos != crate::Vec3::ZERO {
            return;
        }
        let Some((centre, _)) = self.scene_sphere() else {
            return;
        };
        self.sun.anchor = centre;
        self.sun.anchor_body = None;
        self.sun.pos = centre + self.sun_for_viewing() * crate::util::AU;
        self.sun.look_anchor();
    }

    pub fn load_mesh<P>(&mut self, path: P, mat: Mat4, smooth: bool)
    where
        P: AsRef<std::path::Path>,
    {
        self.load_mesh_with_shadow(path, mat, smooth, None::<&std::path::Path>);
    }

    /// As `load_mesh`, but renders `shadow_path` into the shadow map instead
    /// of the main mesh. See `Body::shadow_mesh` for why that is safe for
    /// facet-indexed data when swapping the main mesh would not be.
    pub fn load_mesh_with_shadow<P, S>(
        &mut self,
        path: P,
        mat: Mat4,
        smooth: bool,
        shadow_path: Option<S>,
    ) where
        P: AsRef<std::path::Path>,
        S: AsRef<std::path::Path>,
    {
        let body = Self::read_body(path, mat, smooth, shadow_path);
        self.bodies.push(body);
    }

    /// The body `load_mesh_with_shadow` adds, read without the simulation:
    /// in the UI app a script holding the simulation holds the window too
    /// (`locked`), and reading a large mesh takes seconds.
    pub fn read_body<P, S>(path: P, mat: Mat4, smooth: bool, shadow_path: Option<S>) -> super::body::Body
    where
        P: AsRef<std::path::Path>,
        S: AsRef<std::path::Path>,
    {
        // Flat is built as flat, with nothing kept to smoothen back to;
        // smooth is the shared mesh the file describes. Neither is made
        // from the other.
        let mesh = if smooth {
            crate::mesh::Mesh::load(path, |x| x)
        } else {
            crate::mesh::Mesh::load_flat(path, |x| x)
        };

        let shadow_mesh = shadow_path.map(|p| {
            // Match the main mesh's flattening: the shadow pass shares the
            // render pipeline's vertex layout and flat/indexed draw path.
            let shadow = if smooth {
                crate::mesh::Mesh::load(p, |x| x)
            } else {
                crate::mesh::Mesh::load_flat(p, |x| x)
            };

            crate::locked::Locked::new(shadow)
        });

        super::body::Body {
            mesh: Some(crate::locked::Locked::new(mesh)),
            shadow_mesh,
            mat,
            ..Default::default()
        }
    }

    pub fn add_mesh(&mut self, mesh: crate::mesh::Mesh, mat: Mat4) {
        self.bodies.push(super::body::Body {
            mesh: Some(crate::locked::Locked::new(mesh)),
            mat,
            ..Default::default()
        });
    }

    /// World-space bounds of every body, or `None` when there is nothing to
    /// bound. Feeds the automatic camera/light frustum fitting -- 8 corners
    /// per body per frame, so it is cheap enough to redo every frame as
    /// bodies move.
    /// The scene's bounding sphere, `(centre, radius)`, from each body's own:
    /// the sphere around its mesh's box, in the body's frame, carried
    /// through `mat` -- merged into one around them all.
    ///
    /// For framing a view -- a gizmo's plane view, `frame_all`, a script's
    /// `view_along` -- where `scene_bounds` would not do: a box around a
    /// turned box grows and shrinks with the turn, 29 % across a sphere's
    /// between 0 and 45 degrees, so a view framed on it zoomed with the
    /// body's spin, and one gizmo ball clicked twice gave two zooms. A
    /// sphere turned about its centre stays itself. For a body as loaded it
    /// is the sphere around its box, so views frame as they did.
    pub fn scene_sphere(&self) -> Option<(crate::Vec3, crate::Float)> {
        let mut out: Option<(crate::Vec3, crate::Float)> = None;
        for body in &self.bodies {
            let Some(mesh) = body.mesh.as_ref() else { continue };
            let local = mesh.borrow().bounds;
            if local.is_empty() {
                continue;
            }
            // The most `mat` stretches any direction: 1 for a rotation.
            let stretch = [crate::Vec3::X, crate::Vec3::Y, crate::Vec3::Z]
                .map(|a| body.mat.transform_vector3(a).length())
                .into_iter()
                .fold(0.0, crate::Float::max);
            let sphere = (body.mat.transform_point3(local.center()), local.radius() * stretch);
            out = Some(match out {
                None => sphere,
                Some(s) => enclosing(s, sphere),
            });
        }
        out
    }

    pub fn scene_bounds(&self) -> Option<crate::mesh::Aabb> {
        let mut bounds = crate::mesh::Aabb::empty();

        for body in &self.bodies {
            let Some(mesh) = body.mesh.as_ref() else {
                continue;
            };
            bounds = bounds.union(&mesh.borrow().bounds.transform(&body.mat));
        }

        (!bounds.is_empty()).then_some(bounds)
    }

    /// World bounds of one body, for fitting that body's own shadow layer.
    pub fn body_bounds(&self, index: usize) -> Option<crate::mesh::Aabb> {
        let body = self.bodies.get(index)?;
        let mesh = body.mesh.as_ref()?;
        let b = mesh.borrow().bounds.transform(&body.mat);
        (!b.is_empty()).then_some(b)
    }

    /// Empty the scene, ready for a script to build it again.
    ///
    /// What Restart needs, and what a first Play needs too: `load_mesh`
    /// *appends*, so running a script twice without this loads its meshes
    /// twice and the bodies stack up.
    ///
    /// The config is deliberately **not** reset. It is what the script sets
    /// on its way through, and it is also what the panel edits by hand --
    /// wiping it would throw away the second along with the first.
    ///
    /// Pending GPU requests and their results go too: they describe a scene
    /// that no longer exists, and a stale `facet_shadow_result` indexed by
    /// body would be read against a different set of bodies.
    pub fn reset(&mut self) {
        self.bodies.clear();
        self.huds.clear();
        // The selection names facets of the bodies just cleared.
        self.selected_facets.clear();
        // And the window's buffers are theirs, to rebuild from the next
        // bodies whatever their count. It went by the count alone, so a
        // script loading as many bodies as the last was drawn with the last
        // one's meshes, moved to its own bodies' places.
        self.meshes_dirty = true;
        self.state.iteration = 0;
        self.state.pause_after_iteration = None;
        self.state.hold_after_iteration = None;
        self.state.step_requested = false;

        self.export_once = false;
        self.facet_shadow_request = None;
        self.facet_shadow_result.clear();
        // Another script's bodies: its own buffers, if any.
        self.facet_lit_targets.clear();
        self.facet_id_request = false;
        self.facet_id_result = None;
        self.facet_pick_request = None;
        self.facet_pick_result = None;
        self.hemicube_request = None;
        self.hemicube_result = None;
    }

    /// The scene cleared as `reset` clears it, and the rest back to how a
    /// new app has it: config, camera, Sun, clock, export. For a script other
    /// than the last, which should not inherit its wireframe, its light cube
    /// or its view. The config keeps its cell -- the panel and a script's
    /// `app.simulation.config` hold it -- and is refilled.
    pub fn renew(&mut self) {
        self.reset();
        let fresh = Self::new();
        *self.config.borrow_mut() = fresh.config.borrow().clone();
        self.camera = fresh.camera;
        self.sun = fresh.sun;
        self.state = fresh.state;
        self.export = false;
    }

    pub fn update(&mut self) {
        self.state.advance();
    }

    pub fn toggle_export(&mut self) {
        self.export = !self.export;
    }

    pub fn export_once(&mut self) {
        self.export_once = true;
    }

    /// Ask for `body`'s per-facet occluded fractions to be read back from
    /// the shadow map after this frame renders. Only needed when
    /// `config.shadows.access_shadow_map` is off and you want them for one frame.
    pub fn request_hemicube(&mut self, body: usize, facets: Vec<u32>, resolution: u32, batch: u32) {
        self.hemicube_request = Some((body, facets, resolution, batch));
    }

    pub fn hemicube_result(&self) -> Option<&(Vec<f32>, usize, usize, Vec<u32>)> {
        self.hemicube_result.as_ref()
    }

    pub fn request_facet_id(&mut self) {
        self.facet_id_request = true;
    }

    pub fn facet_id_map(&self) -> Option<&(Vec<u32>, Vec<u32>, u32, u32)> {
        self.facet_id_result.as_ref()
    }

    pub fn request_facet_pick(&mut self, x: u32, y: u32) {
        self.facet_pick_request = Some((x, y));
    }

    pub fn facet_pick(&self) -> Option<&FacetPick> {
        self.facet_pick_result.as_ref()
    }

    /// Whether the facet-id pass can answer for this scene at all.
    ///
    /// It draws only flattened meshes -- the facet index comes from the vertex
    /// index -- so a single indexed body makes every answer suspect, not just
    /// its own: it is missing from the target, and a body behind it would be
    /// picked straight through it. The CPU ray handles both, so that is the
    /// fallback.
    pub fn pickable_on_gpu(&self) -> bool {
        !self.bodies.is_empty()
            && self
                .bodies
                .iter()
                .all(|b| b.mesh.as_ref().is_some_and(|m| m.borrow().is_flat()))
    }

    /// Turn a facet-id texel into the answer `pick_facet` gives.
    ///
    /// The GPU says *which* facet in one texel; one triangle test says
    /// *where*, which the ray had to sweep every facet to find.
    ///
    /// `None` when the id decodes to no body, or when the ray misses the facet
    /// the rasteriser filled -- a pixel centre and the ray through it agree
    /// only up to the fill rule, so a hit right on an edge can fall the other
    /// side of it. Callers fall back to `pick_facet` there rather than
    /// reporting nothing.
    pub fn resolve_facet_id(
        &self,
        id: u32,
        offsets: &[u32],
        origin: crate::Vec3,
        dir: crate::Vec3,
    ) -> Option<(usize, usize, crate::Vec3, crate::Vec3)> {
        // `id = 1 + offsets[body] + facet`, and the offsets are cumulative,
        // so the body is the last one starting below it.
        let body = offsets.iter().rposition(|o| *o < id)?;
        let facet = (id - 1 - offsets[body]) as usize;

        let b = self.bodies.get(body)?;
        let mesh = b.mesh.as_ref()?;
        let inverse = b.mat.inverse();
        let local_origin = inverse.transform_point3(origin);
        let local_dir = inverse.transform_vector3(dir).normalize_or_zero();
        if local_dir == crate::Vec3::ZERO {
            return None;
        }
        let local = mesh
            .borrow()
            .intersect_facet(&local_origin, &local_dir, facet)?;
        Some((body, facet, b.mat.transform_point3(local), local))
    }

    pub fn request_facet_shadow(&mut self, body: usize) {
        self.facet_shadow_request = Some(body);
    }

    /// Per-facet occluded fractions for `body`, or `None` if they were not
    /// computed this frame.
    pub fn facet_shadow(&self, body: usize) -> Option<&[f32]> {
        self.facet_shadow_result
            .get(body)
            .filter(|v| !v.is_empty())
            .map(|v| v.as_slice())
    }

    /// Per-facet direct insolation, normalised: `max(0, cos i) * (1 - occluded)`.
    ///
    /// **This, not `facet_shadow`, is what "lit" means.** The shadow map
    /// answers one question -- is anything between this facet and the Sun --
    /// and a facet with nothing in the way is still dark if it faces away.
    /// On a crater the difference is most of the far wall: unoccluded,
    /// pointing into the ground, receiving nothing. Counting those as lit
    /// overstates the illuminated fraction by however much of the body has
    /// its back to the Sun, which for a convex body is about half of it.
    ///
    /// Same quantity the shader shades with, without the `ambient_strength`
    /// floor: the `Lighting` colour bar is this plus ambient. The cosine is
    /// clamped at zero for the reason `tpm::core::radiation_sun` gives --
    /// a facet tilted away receives nothing, it does not radiate into the
    /// Sun -- so 0 means dark and 1 means facing the Sun with nothing in
    /// the way.
    ///
    /// Derived rather than read back: the occlusion comes from the GPU, the
    /// cosine is geometry this already has, and computing it here keeps the
    /// per-frame readback the size it was -- which matters at 3.1M facets.
    ///
    /// `None` when no shadow result for that body has been read this frame,
    /// exactly as `facet_shadow`.
    pub fn facet_illumination(&self, body: usize) -> Option<Vec<f32>> {
        let shadow = self.facet_shadow(body)?;
        let incidence = self.facet_incidence(body)?;
        Some(
            incidence
                .iter()
                .zip(shadow)
                .map(|(&cosi, &occluded)| cosi as f32 * (1.0 - occluded))
                .collect(),
        )
    }

    /// Per-facet `max(0, cos i)`: how squarely each facet faces the Sun, from
    /// the body's pose and the Sun's position as they stand -- the moment
    /// `mat` or `sun.pos` is set, with no frame drawn.
    ///
    /// Geometry alone: nothing in the way is counted, which is right for a
    /// convex body on its own. What shadows itself, or another body,
    /// wants `facet_illumination`, which is this times the unblocked
    /// fraction the shadow map reads back.
    ///
    /// A pose that scales the body -- flattened along its pole, `mat` a
    /// rotation times `diag(a, b, c)` -- is taken as the renderer takes it:
    /// each normal turned by the inverse transpose, still normal to the
    /// surface as drawn, where the pose itself would tilt it the wrong way.
    ///
    /// `None` for a body that does not exist or has no mesh.
    pub fn facet_incidence(&self, body: usize) -> Option<Vec<crate::Float>> {
        let b = self.bodies.get(body)?;
        let mesh = b.mesh.as_ref()?.borrow();

        // Not the translation: a normal is a direction. The inverse
        // transpose of the pose, the shader's normal matrix
        // (`Instance::compute_normal`): a rotation's own, and for a scale
        // the one that keeps a normal normal. Renormalised after.
        let normals = crate::Mat3::from_mat4(b.mat).inverse().transpose();

        Some(
            mesh.facets
                .iter()
                .map(|f| {
                    let pos = b.mat.transform_point3(f.pos);
                    let normal = (normals * f.normal).normalize_or_zero();
                    let to_sun = (self.sun.pos - pos).normalize_or_zero();
                    normal.dot(to_sun).max(0.0)
                })
                .collect(),
        )
    }

    /// Per-facet `max(0, cos i)` averaged over a spin about `axis` -- the
    /// body's own, in its frame -- from the body's pose and the Sun's
    /// position as they stand: each facet's `tpm::core::mean_incidence`, of
    /// its latitude and the Sun's. What `tpm::core::effective_temperature`
    /// takes as `r`, to start each column at its latitude's effective
    /// temperature: none in the polar night, all spin long in the polar day.
    ///
    /// The pose is read as `facet_incidence` reads it, a scale in it and
    /// all. The Sun's latitude is the pose's as it stands, so a tilted axis
    /// wants the tilt set first. Shadows cast by the rest of the body are not
    /// counted.
    ///
    /// `None` for a body that does not exist or has no mesh.
    pub fn facet_mean_incidence(&self, body: usize, axis: crate::Vec3) -> Option<Vec<crate::Float>> {
        let b = self.bodies.get(body)?;
        let mesh = b.mesh.as_ref()?.borrow();

        let pose = crate::Mat3::from_mat4(b.mat);
        let normals = pose.inverse().transpose();
        // A line through the body, turned as its points are.
        let spin = (pose * axis).normalize_or_zero();
        let to_sun = (self.sun.pos - b.mat.transform_point3(crate::Vec3::ZERO)).normalize_or_zero();
        let latitude = |v: crate::Vec3| v.dot(spin).clamp(-1.0, 1.0).asin();
        let sun = latitude(to_sun);

        Some(
            mesh.facets
                .iter()
                .map(|f| crate::tpm::core::mean_incidence(latitude((normals * f.normal).normalize_or_zero()), sun))
                .collect(),
        )
    }

    /// The facets along a meridian of `body`, pole to pole, and the latitude
    /// each has (degrees): for each latitude from -90 to 90 `step` apart, the
    /// facet whose centre lies nearest it in direction from the body's centre
    /// on the meridian at `longitude` (degrees) -- each facet once, so a
    /// coarse mesh can give fewer.
    ///
    /// In the body's own frame, `z` its spin axis and `x` longitude 0, and on
    /// its shape as its pose stretches it: the pose's rotation left out -- a
    /// spin or a tilt changes nothing -- and a scale along the body's own axes
    /// kept, which the pose's columns carry as their lengths. Any shape
    /// centred on its origin; on a concave one, where a direction crosses the
    /// surface twice, the facet pointing most nearly along it. `None` for a
    /// body that does not exist or has no mesh, or a `step` outside (0, 180].
    pub fn meridian_facets(
        &self,
        body: usize,
        longitude: crate::Float,
        step: crate::Float,
    ) -> Option<(Vec<usize>, Vec<crate::Float>)> {
        if !(step > 0.0 && step <= 180.0) {
            return None;
        }
        let b = self.bodies.get(body)?;
        let mesh = b.mesh.as_ref()?.borrow();
        let pose = crate::Mat3::from_mat4(b.mat);
        let turn = crate::Mat3::from_cols(
            pose.x_axis.normalize_or_zero(),
            pose.y_axis.normalize_or_zero(),
            pose.z_axis.normalize_or_zero(),
        );
        let shape = turn.transpose() * pose;
        let up: Vec<crate::Vec3> = mesh.facets.iter().map(|f| (shape * f.pos).normalize_or_zero()).collect();
        let (sin_lon, cos_lon) = longitude.to_radians().sin_cos();
        let mut facets = vec![];
        for k in 0..=(180.0 / step).floor() as usize {
            let (sin_lat, cos_lat) = (-90.0 + k as crate::Float * step).to_radians().sin_cos();
            let along = crate::Vec3::new(cos_lat * cos_lon, cos_lat * sin_lon, sin_lat);
            let nearest = (0..up.len()).max_by(|&i, &j| up[i].dot(along).total_cmp(&up[j].dot(along)))?;
            if !facets.contains(&nearest) {
                facets.push(nearest);
            }
        }
        let latitudes = facets.iter().map(|&i| up[i].z.clamp(-1.0, 1.0).asin().to_degrees()).collect();
        Some((facets, latitudes))
    }

    /// Where a world point lands in the last frame drawn: `x` right and `y`
    /// down, in pixels from the image's top-left corner. See `Eye::project`
    /// for the pixel convention and for when there is no answer.
    ///
    /// Read once the frame is drawn -- `after_render`, or after `step()`
    /// returns -- and before anything moves. The camera, the bodies and the
    /// size are taken as they stand, and they describe the frame on screen
    /// only until the next one is set up: the pointer's orbit and the
    /// orthographic fit are applied at the start of a frame, after
    /// `before_render`.
    pub fn project(&self, point: crate::Vec3) -> Option<crate::Vec2> {
        self.camera.project(point, self.image_size)
    }

    /// Where `body`'s centre lands in the last frame drawn: the origin of its
    /// own frame, which is where `mat` puts it -- the SPICE position, for a
    /// body placed from SPICE. `None` for a body that does not exist, as well
    /// as for a centre `project` has no answer for.
    pub fn project_body(&self, body: usize) -> Option<crate::Vec2> {
        let b = self.bodies.get(body)?;
        self.project(b.mat.transform_point3(crate::Vec3::ZERO))
    }

    /// Where the centre of one of `body`'s facets lands in the last frame
    /// drawn -- the mean of its three corners, where `selection.labels`
    /// writes its index.
    ///
    /// A projection, not a visibility test: a facet on the far side of the
    /// body, or behind the other one, lands on the disc that hides it.
    /// `facet_id_map` says which facets were actually drawn.
    pub fn project_facet(&self, body: usize, facet: usize) -> Option<crate::Vec2> {
        let b = self.bodies.get(body)?;
        let centre = b.mesh.as_ref()?.borrow().facets.get(facet)?.pos;
        self.project(b.mat.transform_point3(centre))
    }
}

#[derive(Clone, Debug)]
pub struct State {
    /// Frames advanced so far. Both callbacks see the same value for a given
    /// frame: it increments only once both have run.
    pub iteration: usize,
    /// Whether `P` has paused the simulation.
    ///
    /// The render loop keeps running -- the window stays responsive and the camera
    /// still moves -- but `before_render` and `after_render` are both skipped, so a
    /// script does not need its own check.
    pub is_paused: bool,
    /// Pause automatically once this iteration has run: `Some(0)` holds the
    /// run after its first, which the log says as "paused after iteration 0".
    ///
    /// Plus one, also what `{nit}` reads in a HUD template -- the number of
    /// iterations in the run -- since it is the only thing that tells the
    /// engine how long a run is meant to be.
    pub pause_after_iteration: Option<usize>,
    /// Pause once this iteration has run, and forget it: the app's own
    /// one-iteration steps -- Step, `K`, the iteration an opened script or a
    /// paused Restart shows.
    ///
    /// Apart from `pause_after_iteration`, which is the run's length and a
    /// script's to set. They were one field, so a script giving its length
    /// undid the hold -- opened, it played straight through -- and a Step
    /// wiped the length that `{nit}` reads.
    pub hold_after_iteration: Option<usize>,
    /// Cap the frame rate at `rate_limit`. Off, the loop runs as fast as it can.
    ///
    /// For watching something that otherwise flashes past -- a mutual event at
    /// 600 it/s is a blink. The frame itself waits for its turn
    /// (`frame_wait`), and since one step is one frame the iteration rate is
    /// the frame rate: one number, not two. It used to hold the counter and
    /// let the frame run free, which gave an `it/s` beside an `fps`.
    pub rate_limited: bool,
    /// Frames per second while `rate_limited`. Kept when the cap is off, so
    /// switching it back on returns to the same speed.
    pub rate_limit: crate::Float,
    /// Set by `begin_frame`: this frame does not advance, because the run is
    /// paused. Read by `advance`.
    pub held: bool,
    /// One iteration asked for -- Step, `K` -- and granted at the end of the
    /// frame it was asked in (`grant_step`), never by that frame itself.
    pub step_requested: bool,
    /// When the next frame is due under the cap.
    ///
    /// Scheduled one period on from when it *was* due, not from when it
    /// happened. Measured from the last advance, a cap equal to the run's own
    /// rate held every frame that came a hair early and the run fell towards
    /// half speed -- a beat between two nearly equal periods. Scheduling
    /// forward, a late advance does not push the next one later, so the
    /// average is the cap exactly while frames are faster than it.
    pub due: Option<web_time::Instant>,
}

impl State {
    pub fn new() -> Self {
        Self {
            iteration: 0,
            is_paused: false,
            pause_after_iteration: None,
            hold_after_iteration: None,
            rate_limited: false,
            rate_limit: 10.0,
            held: false,
            step_requested: false,
            due: None,
        }
    }

    /// How long this frame has to wait for its turn under the cap, if at
    /// all. The caller sleeps it out before the frame runs.
    ///
    /// The next frame is due one period on from when this one *was* due,
    /// not from when it happened, so lateness does not accumulate into a
    /// slower rate -- but never behind `now`, so frames slower than the cap
    /// cannot bank a burst for later. A paused run is not paced: its frames
    /// draw nothing new and the window should stay as live as it is.
    pub fn frame_wait(&mut self, now: web_time::Instant) -> Option<std::time::Duration> {
        if !self.rate_limited || !(self.rate_limit > 0.0) || self.is_paused {
            // Forgotten while off, so switching the cap on starts at once.
            self.due = None;
            return None;
        }
        let period = std::time::Duration::from_secs_f64(1.0 / self.rate_limit as f64);
        let wait = self.due.filter(|due| *due > now).map(|due| due - now);
        // One period on from when this frame was due -- also when it came
        // late, up to `CATCH_UP`, so the lateness is made up by the next
        // frames going at once rather than shifting the whole schedule. A
        // sleep overshoots by 100 us (macOS coalesces timers) and a swapchain
        // acquisition blocks 10-16 ms now and then; resetting to `now` on
        // any late frame read 480 fps under a cap of 500, and resetting
        // beyond one period still dropped those 5-8 frames from the second
        // they fell in (491, 494 on the toolbar). Beyond `CATCH_UP` -- a
        // window dragged, a real stall -- it resyncs and banks nothing, so a
        // stretch of frames slower than the cap releases no burst.
        const CATCH_UP: std::time::Duration = std::time::Duration::from_millis(50);
        self.due = Some(match self.due {
            Some(due) if now.saturating_duration_since(due) < CATCH_UP => due + period,
            _ => now + period,
        });
        wait
    }

    /// Whether a frame may begin now under the cap, for a page, which cannot
    /// sleep out `frame_wait`'s wait -- `std::thread::sleep` panics in a
    /// browser's WebAssembly, and switching the cap on stopped the page. A
    /// frame not due yet is left for a later turn of the page's loop; one
    /// that is due is scheduled by `frame_wait` as on the desktop, and waits
    /// nothing.
    pub fn frame_due(&self, now: web_time::Instant) -> bool {
        !self.rate_limited || !(self.rate_limit > 0.0) || self.is_paused || self.due.is_none_or(|due| due <= now)
    }

    /// Sleep `wait` out to within a few microseconds. `std::thread::sleep`
    /// alone wakes late by up to a millisecond on macOS, which under a cap
    /// of 500 fps is half the period and made the rate wander; so it sleeps
    /// to just short of the deadline and yields the rest of the way.
    ///
    /// Nothing in a page, which cannot sleep and begins a frame only once it
    /// is due (`frame_due`), so has nothing to wait out.
    pub fn wait_out(wait: std::time::Duration) {
        if cfg!(target_arch = "wasm32") {
            return;
        }
        let deadline = web_time::Instant::now() + wait;
        const SLACK: std::time::Duration = std::time::Duration::from_micros(400);
        if wait > SLACK {
            std::thread::sleep(wait - SLACK);
        }
        while web_time::Instant::now() < deadline {
            std::thread::yield_now();
        }
    }

    /// One frame's decision: does the simulation advance this frame?
    ///
    /// `false` while paused: the frame draws either way, so the window
    /// stays live, but the callbacks are skipped and `advance` does nothing,
    /// so a physics script never steps one iteration twice.
    pub fn begin_frame(&mut self, _now: web_time::Instant) -> bool {
        self.held = self.is_paused;
        !self.held
    }

    /// Advances the counter, unless `begin_frame` held this frame. Once per
    /// frame, after both callbacks, so they see the same value.
    pub fn advance(&mut self) {
        if self.is_paused || self.held {
            return;
        }

        let done = self.iteration;
        self.iteration += 1;

        // The mark was set in three places and enforced in none: the Step
        // button raised it and unpaused, and nothing ever paused again, so
        // Step ran on like Play. A HUD's `{nit}` read it the whole time.
        //
        // `==`, not `>=`: the counter moves one at a time, so exact is
        // enough, and it means Play after an automatic pause advances past
        // the mark instead of stopping on it again. It is left set, because
        // `{nit}` uses it for the length of the run.
        //
        // Compared with the iteration that has just run, not the counter. It
        // was `pause_at`, the counter to stop on, which read one ahead of the
        // log: `pause_at = 1` was "paused after iteration 0".
        if self.pause_after_iteration == Some(done) {
            self.is_paused = true;
        }
        if self.hold_after_iteration == Some(done) {
            self.hold_after_iteration = None;
            self.is_paused = true;
        }
    }

    /// One iteration, then hold: what Step and `K` ask for. Granted by
    /// `grant_step` at the end of the frame.
    pub fn request_step(&mut self) {
        self.step_requested = true;
    }

    /// The iteration asked for, granted: the run unpaused until it has run.
    /// At the end of a frame, after that frame decided whether it advances --
    /// so the iteration is the *next* frame's, and a script driving its own
    /// loop, which does its work between two `app.step()` calls and only
    /// while `is_paused` is false, sees the run unpaused for exactly one
    /// turn. `K` arrives before the frame's own start in the same event pump,
    /// and unpausing there let that frame take the iteration and hold again
    /// inside one `app.step()`: the counter moved, the loop never ran.
    pub fn grant_step(&mut self) {
        if std::mem::take(&mut self.step_requested) {
            self.hold_after_iteration = Some(self.iteration);
            self.is_paused = false;
        }
    }

    /// The run's length, as a script gives it: pause once iteration `n` has
    /// run -- or, `None`, never on its own, the app's hold at the start
    /// dropped too. A driven script that wants to run straight says so this
    /// way (`examples/landmark_tracking/main.py`), which it did when the two
    /// were one field.
    pub fn set_pause_after_iteration(&mut self, n: Option<usize>) {
        self.pause_after_iteration = n;
        if n.is_none() {
            self.hold_after_iteration = None;
        }
    }

    /// Flip the pause state, returning the new value.
    pub fn toggle_pause(&mut self) -> bool {
        self.is_paused = !self.is_paused;
        self.is_paused
    }
}

#[cfg(test)]
mod pause_tests {

    /// `K` while a driven script is paused: the key arrives in the event pump
    /// before the frame starts, and the frame it arrives in still holds. The
    /// run is unpaused when that frame ends, so the script's own loop -- its
    /// work between two `app.step()` calls, gated on `is_paused` -- gets one
    /// turn, and the next frame counts that iteration and holds again. The
    /// frame used to take the iteration itself: the counter moved and the
    /// loop never ran.
    #[test]
    fn a_step_asked_for_is_the_next_frames_and_a_driven_loop_sees_it() {
        let now = web_time::Instant::now();
        let mut s = State::new();
        s.is_paused = true;
        s.iteration = 5;
        s.request_step();
        assert!(!s.begin_frame(now), "the frame it was asked in holds");
        s.advance();
        assert_eq!(s.iteration, 5);
        s.grant_step();
        assert!(!s.is_paused, "between the two frames, the script's loop runs its body");
        assert!(s.begin_frame(now));
        s.advance();
        assert_eq!(s.iteration, 6);
        assert!(s.is_paused, "held again after the one iteration");
        s.grant_step();
        assert!(s.is_paused, "nothing more asked for");
    }
    use super::*;

    /// The colour a selected facet's value is shown in is the one the shader
    /// draws it in: the table resampled, the value clamped to the range.
    #[test]
    fn a_value_is_coloured_as_the_shader_colours_it() {
        use crate::app::config::colormap_color;
        assert_eq!(colormap_color(&[], (0.0, 10.0), 2.5), [0.25, 0.25, 0.25], "greyscale by default");
        let red = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        let c = colormap_color(&red, (100.0, 200.0), 150.0);
        assert!((c[0] - 0.5).abs() < 1e-4 && c[1] == 0.0 && c[2] == 0.0, "{c:?}");
        assert_eq!(colormap_color(&red, (100.0, 200.0), 1e9), [1.0, 0.0, 0.0], "clamped, not wrapped");
        assert_eq!(colormap_color(&red, (100.0, 200.0), -1e9), [0.0, 0.0, 0.0]);
    }

    /// The range is pinned end by end, else fitted to the finite values.
    #[test]
    fn the_data_range_is_pinned_or_fitted_to_the_values() {
        let mut sim = Simulation::new();
        let mut config = crate::app::config::Config::default();
        assert_eq!(data_range(&config, &sim.bodies), (0.0, 1.0), "nothing to fit");
        sim.load_mesh("res/cube.obj", crate::Mat4::IDENTITY, false);
        {
            let mut mesh = sim.bodies[0].mesh.as_ref().unwrap().borrow_mut();
            let n = mesh.facets.len();
            mesh.values = (0..n).map(|i| i as crate::Float - 3.0).collect();
            mesh.values[1] = crate::Float::NAN;
        }
        let n = sim.bodies[0].mesh.as_ref().unwrap().borrow().facets.len() as f32;
        assert_eq!(data_range(&config, &sim.bodies), (-3.0, n - 4.0), "a NaN is not a bound");
        config.data.value_min = Some(0.0);
        assert_eq!(data_range(&config, &sim.bodies), (0.0, n - 4.0));
        config.data.value_max = Some(50.0);
        assert_eq!(data_range(&config, &sim.bodies), (0.0, 50.0));
    }

    /// A selection keeps the facet's own colour, to show and to put back.
    #[test]
    fn a_selection_keeps_the_facets_own_colour() {
        let mut sim = Simulation::new();
        sim.load_mesh("res/cube.obj", crate::Mat4::IDENTITY, false);
        let own = {
            let mut mesh = sim.bodies[0].mesh.as_ref().unwrap().borrow_mut();
            let slot = Simulation::facet_attr_slots(&mesh, 3).unwrap()[0];
            mesh.attrs[slot].color = crate::Vec3::new(0.2, 0.4, 0.6);
            [0.2f32, 0.4, 0.6]
        };
        sim.toggle_facet(0, 3, crate::Vec3::X);
        let kept = sim.selected_facets[0].color().unwrap();
        assert!(kept.iter().zip(own).all(|(a, b)| (a - b).abs() < 1e-6), "{kept:?}");
    }

    /// A reset leaves nothing of the last scene for the next to be drawn
    /// with: the window rebuilds every body's buffers, whatever the count,
    /// and no facet of the old bodies stays selected.
    #[test]
    fn a_reset_rebuilds_the_meshes_and_drops_the_selection() {
        let mut sim = Simulation::new();
        sim.load_mesh("res/cube.obj", crate::Mat4::IDENTITY, false);
        sim.meshes_dirty = false;
        sim.toggle_facet(0, 3, crate::Vec3::X);
        sim.reset();
        assert!(sim.meshes_dirty, "the window keeps the old meshes");
        assert!(sim.selected_facets.is_empty(), "the old bodies' facets stay selected");
    }

    /// Another script starts from a new app's renderer: its config, camera,
    /// Sun, clock and export -- the config refilled in its own cell, which
    /// the panel and a script both hold.
    #[test]
    fn renew_is_a_new_apps_renderer() {
        let mut sim = Simulation::new();
        let held = sim.config.clone();
        held.borrow_mut().wireframe.mode = 2;
        sim.camera.pos = crate::Vec3::new(9.0, 9.0, 9.0);
        sim.state.rate_limited = true;
        sim.export = true;
        sim.renew();
        let fresh = Simulation::new();
        assert_eq!(held.borrow().wireframe.mode, fresh.config.borrow().wireframe.mode, "config");
        assert_eq!(sim.camera.pos, fresh.camera.pos, "camera");
        assert!(!sim.state.rate_limited && !sim.export, "clock and export");
        assert!(crate::locked::Locked::ptr_eq(&held, &sim.config), "the same cell, refilled");
    }

    /// The cap paces the frame itself: one that comes early waits for its
    /// turn; one a little late goes at once and the schedule holds, so the
    /// next wait is shorter by the lateness; one more than a period late
    /// resyncs, banking nothing; and a paused run is not paced at all.
    #[test]
    fn rate_limit_paces_the_frames() {
        use std::time::Duration;
        use web_time::Instant;
        let mut s = State::new();
        s.rate_limited = true;
        s.rate_limit = 1.0;
        let t0 = Instant::now();

        assert_eq!(s.frame_wait(t0), None, "the first frame under a cap goes at once");
        assert_eq!(
            s.frame_wait(t0 + Duration::from_millis(10)),
            Some(Duration::from_millis(990)),
            "10 ms into a 1 s period waits out the rest of it"
        );
        assert_eq!(s.frame_wait(t0 + Duration::from_millis(2020)), None, "20 ms late: no wait");
        assert_eq!(
            s.frame_wait(t0 + Duration::from_millis(2100)),
            Some(Duration::from_millis(900)),
            "a little late, the schedule holds: the next is still due at 3 s"
        );
        assert_eq!(s.frame_wait(t0 + Duration::from_millis(5000)), None, "two seconds late: a stall");
        assert_eq!(
            s.frame_wait(t0 + Duration::from_millis(5100)),
            Some(Duration::from_millis(900)),
            "and a stall resyncs to now, banking nothing"
        );

        s.rate_limited = false;
        assert_eq!(s.frame_wait(t0 + Duration::from_millis(2601)), None, "no cap, no wait");

        s.rate_limited = true;
        s.is_paused = true;
        assert_eq!(s.frame_wait(t0 + Duration::from_secs(10)), None, "a paused run draws at full rate");
        assert!(!s.begin_frame(t0 + Duration::from_secs(10)), "and its counter holds");
        s.is_paused = false;
        assert_eq!(s.frame_wait(t0 + Duration::from_secs(10)), None, "unpausing goes at once");
    }

    /// A cap equal to the run's own rate costs nothing: frames a hair faster
    /// than it wait only the hair, scheduled forward from when the last was
    /// due, and frames slower than it wait nothing and bank nothing.
    #[test]
    fn rate_limit_at_the_natural_rate_costs_nothing_and_banks_nothing() {
        use std::time::Duration;
        use web_time::Instant;
        let mut s = State::new();
        s.rate_limited = true;
        s.rate_limit = 100.0; // 10 ms
        let t0 = Instant::now();

        // Frames every 9.9 ms: each waits at most the 0.1 ms it is early,
        // and the waits do not pile up.
        let mut t = t0;
        let mut total = Duration::ZERO;
        for _ in 0..100 {
            let w = s.frame_wait(t).unwrap_or_default();
            total += w;
            t += w + Duration::from_micros(9_900);
        }
        assert!(
            total <= Duration::from_millis(12),
            "waited {total:?} over 100 frames a hair faster than the cap"
        );

        // Frames every 20 ms: slower than the cap, none waits.
        let t1 = t + Duration::from_secs(1);
        assert!(
            (0..50).all(|k| s.frame_wait(t1 + Duration::from_millis(20 * k)).is_none()),
            "slower than the cap, no frame waits"
        );

        // Then frames a millisecond apart: the slow stretch banked at most
        // `CATCH_UP` of lateness -- five periods here -- so a handful go at
        // once and the rest are paced at the period, not let through.
        // The loop sleeps each wait out, so the clock here does too.
        let mut t = t1 + Duration::from_millis(20 * 50);
        let mut at_once = 0;
        let mut last = Duration::ZERO;
        for _ in 0..20 {
            last = s.frame_wait(t).unwrap_or_default();
            if last.is_zero() {
                at_once += 1;
            }
            t += last + Duration::from_millis(1);
        }
        assert!(at_once <= 6, "a burst after a slow stretch: {at_once} of 20 frames went at once");
        assert!(
            last >= Duration::from_millis(8) && last <= Duration::from_millis(10),
            "and then it is paced again: {last:?}"
        );
    }

    /// The pause mark used to be set and never acted on, which made Step
    /// behave as Play.
    #[test]
    fn pause_after_iteration_stops_the_counter_and_step_advances_exactly_one() {
        let mut sim = Simulation::new();
        sim.state.pause_after_iteration = Some(2);

        for _ in 0..10 {
            sim.update();
        }
        assert_eq!(sim.state.iteration, 3, "must stop once iteration 2 has run");
        assert!(sim.state.is_paused);

        // What the Step button does: one more iteration, then hold again.
        sim.state.is_paused = false;
        sim.state.hold_after_iteration = Some(sim.state.iteration);
        for _ in 0..10 {
            sim.update();
        }
        assert_eq!(sim.state.iteration, 4, "Step is one iteration, not a run");
        assert!(sim.state.is_paused);
    }

    /// A script that gives its run's length -- `tpm.py`'s few hundred spins
    /// -- is still held at iteration 0 when opened, and a Step on the way
    /// neither ends the run nor loses its length.
    #[test]
    fn a_run_length_and_the_apps_holds_keep_out_of_each_other() {
        let mut sim = Simulation::new();
        // The open: the hold, then the script's setup giving its length.
        sim.state.hold_after_iteration = Some(0);
        sim.state.pause_after_iteration = Some(9);
        for _ in 0..5 {
            sim.update();
        }
        assert_eq!(sim.state.iteration, 1, "held after iteration 0");
        assert_eq!(sim.state.hold_after_iteration, None, "a hold is spent once it fires");

        // A Step, then Play: to the end of the run and no further.
        sim.state.hold_after_iteration = Some(sim.state.iteration);
        sim.state.is_paused = false;
        sim.update();
        assert_eq!((sim.state.iteration, sim.state.is_paused), (2, true));
        sim.state.is_paused = false;
        for _ in 0..20 {
            sim.update();
        }
        assert_eq!(sim.state.iteration, 10, "paused after iteration 9, the run's last");
        assert_eq!(sim.state.pause_after_iteration, Some(9), "the length `{{nit}}` reads");

        // `None` from a script runs straight, the hold at the start with it.
        let mut sim = Simulation::new();
        sim.state.hold_after_iteration = Some(0);
        sim.state.set_pause_after_iteration(None);
        for _ in 0..5 {
            sim.update();
        }
        assert_eq!((sim.state.iteration, sim.state.is_paused), (5, false));
    }

    /// Resuming past an automatic pause must not stop on the same mark again.
    #[test]
    fn resuming_advances_past_the_mark() {
        let mut sim = Simulation::new();
        sim.state.pause_after_iteration = Some(1);
        for _ in 0..5 {
            sim.update();
        }
        assert_eq!(sim.state.iteration, 2);

        sim.state.is_paused = false;
        for _ in 0..5 {
            sim.update();
        }
        assert_eq!(sim.state.iteration, 7, "Play carries on past the mark");
        assert!(!sim.state.is_paused);
    }
}

#[cfg(test)]
mod illumination_tests {
    use super::*;

    /// Two facets, both with nothing between them and the Sun: one facing it,
    /// one facing away. The shadow map cannot tell them apart -- that is the
    /// bug this exists to fix.
    fn scene() -> Simulation {
        let mut mesh = crate::mesh::Mesh::new();
        mesh.facets = vec![
            crate::mesh::Facet {
                pos: crate::Vec3::ZERO,
                normal: crate::Vec3::Z,
                area: 1.0,
            },
            crate::mesh::Facet {
                pos: crate::Vec3::ZERO,
                normal: -crate::Vec3::Z,
                area: 1.0,
            },
        ];

        let mut sim = Simulation::new();
        sim.sun.pos = crate::Vec3::new(0.0, 0.0, 10.0);
        sim.bodies.push(crate::app::body::Body {
            mesh: Some(crate::locked::Locked::new(mesh)),
            ..Default::default()
        });
        sim
    }

    /// A body flattened by its pose -- `mat` a rotation times a scale --
    /// faces the Sun as the same body flattened in its vertices does, its
    /// normals turned by the inverse transpose as the renderer turns them.
    /// Turned by the pose itself, a flattened body's normals lean toward its
    /// equator where the surface faces its pole: asked about by a script
    /// that kept its body's shape in `mat`, to spare a large mesh the edit.
    #[test]
    fn a_body_flattened_by_its_pose_faces_the_sun_as_one_flattened_in_its_vertices() {
        let scale = crate::Vec3::new(1.0, 0.9, 0.5);
        let turn = crate::Mat4::from_rotation_y(0.7) * crate::Mat4::from_rotation_z(0.3);
        let pose = turn * crate::Mat4::from_scale(scale);
        let sun = crate::Vec3::new(3.0, -2.0, 4.0) * 1e6;

        let mut posed = Simulation::new();
        posed.load_mesh("res/ico2.obj", pose, false);
        posed.sun.pos = sun;
        let mut shaped = Simulation::new();
        shaped.load_mesh("res/ico2.obj", turn, false);
        shaped.sun.pos = sun;
        {
            let mut mesh = shaped.bodies[0].mesh.as_ref().unwrap().borrow_mut();
            for p in mesh.positions.iter_mut() {
                *p *= scale;
            }
            mesh.recompute_facets();
        }

        let (a, b) = (posed.facet_incidence(0).unwrap(), shaped.facet_incidence(0).unwrap());
        let worst = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0, crate::Float::max);
        assert!(worst < 1e-5, "the pose and the vertices disagree by {worst}");

        // The pose's own 3x3, as it was taken: off by far more.
        let mesh = posed.bodies[0].mesh.as_ref().unwrap().borrow();
        let plain = crate::Mat3::from_mat4(pose);
        let off = mesh
            .facets
            .iter()
            .zip(&b)
            .map(|(f, &right)| {
                let to_sun = (sun - pose.transform_point3(f.pos)).normalize();
                ((plain * f.normal).normalize().dot(to_sun).max(0.0) - right).abs()
            })
            .fold(0.0, crate::Float::max);
        assert!(off > 0.1, "the plain pose was as good: {off}");
    }

    /// What `facet_incidence` gives as the body turns, averaged over a
    /// spin, `facet_mean_incidence` gives at once from the pose at any
    /// moment of it -- the axis tilted 25 degrees, the body flattened by
    /// its pose.
    #[test]
    fn the_mean_over_a_spin_is_the_incidence_averaged_as_it_turns() {
        let tilt = crate::Mat4::from_rotation_y((25.0 as crate::Float).to_radians());
        let shape = crate::Mat4::from_scale(crate::Vec3::new(1.0, 0.9, 0.6));
        let mut sim = Simulation::new();
        sim.load_mesh("res/ico2.obj", tilt * crate::Mat4::from_rotation_z(1.0) * shape, false);
        sim.sun.pos = crate::Vec3::X * 1e9;
        let mean = sim.facet_mean_incidence(0, crate::Vec3::Z).unwrap();

        let steps = 720;
        let mut averaged = vec![0.0; mean.len()];
        for k in 0..steps {
            let angle = 2.0 * crate::util::PI * k as crate::Float / steps as crate::Float;
            sim.bodies[0].mat = tilt * crate::Mat4::from_rotation_z(angle) * shape;
            for (a, c) in averaged.iter_mut().zip(sim.facet_incidence(0).unwrap()) {
                *a += c / steps as crate::Float;
            }
        }
        let worst = mean.iter().zip(&averaged).map(|(m, a)| (m - a).abs()).fold(0.0, crate::Float::max);
        assert!(worst < 1e-3, "the mean and the spin's average differ by {worst}");
        assert!(mean.iter().any(|&m| m == 0.0), "no polar night, 25 degrees from the Sun");
    }

    /// The meridian's facets lie along it, pole to pole, at about the
    /// latitudes asked for and with the ones they have; a spin and a tilt in
    /// the pose change nothing, and a body flattened by its pose gets the
    /// picks one flattened in its vertices gets. Compared by latitude: an
    /// icosphere has facets mirrored about the meridian, as near as each
    /// other, and rounding in a turned pose can take the other of the two.
    #[test]
    fn the_meridian_is_picked_on_the_shape_as_posed() {
        let mut sim = Simulation::new();
        sim.load_mesh("res/ico3.obj", crate::Mat4::IDENTITY, false);
        let (facets, latitudes) = sim.meridian_facets(0, 0.0, 15.0).unwrap();
        assert_eq!(facets.len(), 13);
        for (k, (&f, &lat)) in facets.iter().zip(&latitudes).enumerate() {
            let asked = -90.0 + 15.0 * k as crate::Float;
            assert!((lat - asked).abs() < 6.0, "asked {asked}, facet {f} at {lat}");
            let pos = sim.bodies[0].mesh.as_ref().unwrap().borrow().facets[f].pos;
            if asked.abs() < 80.0 {
                assert!(pos.y.atan2(pos.x).to_degrees().abs() < 6.0, "facet {f} off the meridian");
            }
        }
        assert!(latitudes.windows(2).all(|w| w[0] < w[1]), "{latitudes:?}");

        let close = |a: &[crate::Float], b: &[crate::Float]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3);
        let turned = crate::Mat4::from_rotation_y(0.4) * crate::Mat4::from_rotation_z(2.0);
        sim.bodies[0].mat = turned;
        assert!(close(&sim.meridian_facets(0, 0.0, 15.0).unwrap().1, &latitudes), "the pose's rotation counts");

        let scale = crate::Vec3::new(1.0, 0.9, 0.5);
        sim.bodies[0].mat = turned * crate::Mat4::from_scale(scale);
        let (posed, posed_lat) = sim.meridian_facets(0, 0.0, 15.0).unwrap();
        let mut shaped = Simulation::new();
        shaped.load_mesh("res/ico3.obj", crate::Mat4::IDENTITY, false);
        {
            let mut mesh = shaped.bodies[0].mesh.as_ref().unwrap().borrow_mut();
            for p in mesh.positions.iter_mut() {
                *p *= scale;
            }
            mesh.recompute_facets();
        }
        let (flat, flat_lat) = shaped.meridian_facets(0, 0.0, 15.0).unwrap();
        assert!(close(&posed_lat, &flat_lat), "the pose and the vertices disagree: {posed_lat:?} {flat_lat:?}");
        assert_ne!(posed, facets, "flattened, other facets are nearest");
        assert_ne!(flat, facets);

        assert!(sim.meridian_facets(0, 0.0, 0.0).is_none() && sim.meridian_facets(1, 0.0, 15.0).is_none());
    }

    #[test]
    fn a_facet_facing_away_is_dark_however_unshadowed_it_is() {
        let mut sim = scene();
        sim.facet_shadow_result = vec![vec![0.0, 0.0]];

        let illum = sim.facet_illumination(0).unwrap();
        assert_eq!(illum[0], 1.0, "facing the Sun, nothing in the way");
        assert_eq!(
            illum[1], 0.0,
            "facing away -- unshadowed, and receiving nothing"
        );
    }

    #[test]
    fn occlusion_scales_it_and_shadow_alone_does_not_answer_the_question() {
        let mut sim = scene();
        sim.facet_shadow_result = vec![vec![0.25, 0.0]];

        let illum = sim.facet_illumination(0).unwrap();
        assert_eq!(illum[0], 0.75, "a quarter occluded");

        // What the old `lit` counted: not-mostly-shadowed. Both facets pass,
        // and half of them receive nothing at all.
        let shadow = sim.facet_shadow(0).unwrap();
        assert_eq!(shadow.iter().filter(|&&s| s < 0.5).count(), 2);
        assert_eq!(illum.iter().filter(|&&i| i > 0.0).count(), 1);
    }

    #[test]
    fn no_shadow_result_is_none_not_zeros() {
        let sim = scene();
        assert!(sim.facet_illumination(0).is_none());
        assert!(sim.facet_illumination(9).is_none());
    }

    /// The incidence needs no shadow and no frame: it follows the body's
    /// pose the moment it is set, as a thermophysical step wants it.
    #[test]
    fn incidence_follows_the_pose_as_set() {
        let mut sim = scene();
        assert_eq!(sim.facet_incidence(0).unwrap(), vec![1.0, 0.0]);

        // Turned a quarter about x: both facets edge-on to the Sun above.
        sim.bodies[0].mat = crate::Mat4::from_rotation_x(crate::util::PI / 2.0);
        let quarter = sim.facet_incidence(0).unwrap();
        assert!(quarter.iter().all(|c| c.abs() < 1e-6), "{quarter:?}");

        // Half a turn: the other facet faces it now.
        sim.bodies[0].mat = crate::Mat4::from_rotation_x(crate::util::PI);
        let half = sim.facet_incidence(0).unwrap();
        assert!(half[0] == 0.0 && (half[1] - 1.0).abs() < 1e-6, "{half:?}");

        assert!(sim.facet_incidence(9).is_none());
    }
}

/// One selected facet, and what it looked like before.
#[derive(Debug, Clone)]
pub struct Selection {
    pub body: usize,
    pub facet: usize,
    /// The `(color, color_mode)` of every attribute slot the selection
    /// overwrote, so deselecting restores rather than guesses -- one slot on
    /// a flat mesh, where colour is per facet, and three on a smooth one,
    /// where it is per vertex. A script that repaints the mesh while a facet
    /// is selected will have that overwritten on deselect: there is no way to
    /// tell an intervening change from the selection's own.
    previous: Vec<(crate::Vec3, u32)>,
}

impl Selection {
    /// The facet's own colour, under the selection's: what it had when it was
    /// selected -- the mean of its three vertices' on a smooth mesh.
    pub fn color(&self) -> Option<[f32; 3]> {
        let n = self.previous.len();
        (n > 0).then(|| {
            let sum = self.previous.iter().fold(crate::Vec3::ZERO, |a, (c, _)| a + *c) / n as crate::Float;
            [sum.x as f32, sum.y as f32, sum.z as f32]
        })
    }
}

/// The smallest sphere around two spheres, `(centre, radius)` each.
fn enclosing(a: (crate::Vec3, crate::Float), b: (crate::Vec3, crate::Float)) -> (crate::Vec3, crate::Float) {
    let d = (b.0 - a.0).length();
    if d + b.1 <= a.1 {
        return a;
    }
    if d + a.1 <= b.1 {
        return b;
    }
    let radius = (d + a.1 + b.1) * 0.5;
    (a.0 + (b.0 - a.0) * ((radius - a.1) / d), radius)
}

impl Simulation {
    /// The range a facet's value is coloured over, as the surface shows it:
    /// the last frame's while the data map is drawn, else the one it would be
    /// drawn with -- `data_range`, a pass over every value.
    pub fn color_range(&self) -> (f32, f32) {
        self.color_range_with(&self.config.borrow())
    }

    /// `color_range` with the config handed in: for the editor's panels,
    /// which are drawn with `self.config` borrowed mutably, so that reading
    /// it again panics.
    pub fn color_range_with(&self, config: &crate::app::config::Config) -> (f32, f32) {
        match config.shading.color_mode {
            crate::app::config::ColorMode::Data => self.value_range,
            _ => data_range(config, &self.bodies),
        }
    }

    /// A facet's own colour: what it had before it was selected, if it is,
    /// else what its attributes hold -- the mean of three vertices' on a
    /// smooth mesh.
    pub fn facet_color(&self, body: usize, facet: usize) -> Option<[f32; 3]> {
        if let Some(s) = self.selected_facets.iter().find(|s| s.body == body && s.facet == facet) {
            return s.color();
        }
        let mesh = self.bodies.get(body)?.mesh.as_ref()?.borrow();
        let slots = Self::facet_attr_slots(&mesh, facet)?;
        let n = slots.len().max(1) as crate::Float;
        let sum = slots.iter().fold(crate::Vec3::ZERO, |a, &s| a + mesh.attrs[s].color) / n;
        Some([sum.x as f32, sum.y as f32, sum.z as f32])
    }

    /// Which entries of `mesh.attrs` a facet's colour lives in: its own, on a
    /// flat mesh, and its three vertices' on a smooth one.
    fn facet_attr_slots(mesh: &crate::mesh::Mesh, facet: usize) -> Option<Vec<usize>> {
        let i = facet * 3;
        if i + 2 >= mesh.indices.len() {
            return None;
        }
        if mesh.is_flat() {
            (facet < mesh.attrs.len()).then(|| vec![facet])
        } else {
            Some(
                (0..3)
                    .map(|k| mesh.indices[i + k] as usize)
                    .filter(|&v| v < mesh.attrs.len())
                    .collect(),
            )
        }
    }

    pub fn is_selected(&self, body: usize, facet: usize) -> bool {
        self.selected_facets
            .iter()
            .any(|s| s.body == body && s.facet == facet)
    }

    /// Select a facet, or deselect it if it already is. Returns whether it is
    /// selected afterwards.
    ///
    /// On a smooth mesh colour is per vertex and the three are shared with
    /// neighbouring facets, so the colour bleeds into them. A flat mesh --
    /// the default, and what per-facet work wants anyway -- keeps colour per
    /// facet, so the selection stops at its own edges.
    pub fn toggle_facet(&mut self, body: usize, facet: usize, color: crate::Vec3) -> bool {
        if let Some(i) = self
            .selected_facets
            .iter()
            .position(|s| s.body == body && s.facet == facet)
        {
            let s = self.selected_facets.remove(i);
            if let Some(mesh) = self.bodies.get(body).and_then(|b| b.mesh.as_ref()) {
                let mut mesh = mesh.borrow_mut();
                if let Some(v) = Self::facet_attr_slots(&mesh, facet) {
                    for (slot, (c, m)) in v.into_iter().zip(s.previous) {
                        mesh.attrs[slot].color = c;
                        mesh.attrs[slot].color_mode = m;
                    }
                    mesh.colors_dirty = true;
                }
            }
            return false;
        }

        let Some(handle) = self.bodies.get(body).and_then(|b| b.mesh.as_ref()) else {
            return false;
        };
        let mut mesh = handle.borrow_mut();
        let Some(v) = Self::facet_attr_slots(&mesh, facet) else {
            return false;
        };

        let mut previous = Vec::with_capacity(v.len());
        for slot in v {
            let attr = &mut mesh.attrs[slot];
            previous.push((attr.color, attr.color_mode));
            attr.color = color;
            // The shader reads this per facet and it overrides the global
            // mode, so the rest of the body is untouched.
            attr.color_mode = 1;
        }
        mesh.colors_dirty = true;
        drop(mesh);

        self.selected_facets.push(Selection {
            body,
            facet,
            previous,
        });
        true
    }

    /// Put every selected facet back and empty the list.
    pub fn clear_selection(&mut self) {
        let selected = std::mem::take(&mut self.selected_facets);
        for s in selected {
            if let Some(mesh) = self.bodies.get(s.body).and_then(|b| b.mesh.as_ref()) {
                let mut mesh = mesh.borrow_mut();
                if let Some(v) = Self::facet_attr_slots(&mesh, s.facet) {
                    for (slot, (c, m)) in v.into_iter().zip(s.previous) {
                        mesh.attrs[slot].color = c;
                        mesh.attrs[slot].color_mode = m;
                    }
                    mesh.colors_dirty = true;
                }
            }
        }
    }

    /// The nearest facet a ray hits, across every body.
    ///
    /// Returns `(body, facet, world point, body-frame point)`. The ray is
    /// carried into each body's own frame before intersecting, so the second
    /// point is in the coordinates a shape model is defined in -- which is
    /// what a latitude and longitude have to be computed from.
    pub fn pick_facet(
        &self,
        origin: crate::Vec3,
        dir: crate::Vec3,
    ) -> Option<(usize, usize, crate::Vec3, crate::Vec3)> {
        let mut best: Option<(crate::Float, usize, usize, crate::Vec3, crate::Vec3)> = None;

        for (i, body) in self.bodies.iter().enumerate() {
            let Some(mesh) = body.mesh.as_ref() else {
                continue;
            };
            let inverse = body.mat.inverse();
            let local_origin = inverse.transform_point3(origin);
            let local_dir = inverse.transform_vector3(dir).normalize_or_zero();
            if local_dir == crate::Vec3::ZERO {
                continue;
            }

            // `exit_first: false`. True returns the first facet in *mesh
            // order*, not the first along the ray -- so clicking the rim of a
            // crater selected whichever of the two surfaces the ray crosses
            // happens to be stored first, which is not the one you can see.
            let Some((facet, local_hit)) =
                mesh.borrow().intersect(&local_origin, &local_dir, false)
            else {
                continue;
            };
            let world = body.mat.transform_point3(local_hit);
            let distance = (world - origin).length();
            if best.as_ref().is_none_or(|b| distance < b.0) {
                best = Some((distance, i, facet, world, local_hit));
            }
        }

        best.map(|(_, body, facet, world, local)| (body, facet, world, local))
    }
}

/// What one pixel of the facet-id pass came back with.
///
/// Carries the pixel and the target size as well as the id, because turning
/// the answer into a point needs the ray through that pixel, and only the
/// window knows how big the target was.
#[derive(Debug, Clone)]
pub struct FacetPick {
    /// The pixel asked for, top-left origin, as `facet_id_map` indexes.
    pub pixel: (u32, u32),
    /// `1 + offsets[body] + facet`, or `None` where nothing was drawn.
    pub id: Option<u32>,
    /// The index offset applied to each body, to decode `id` with.
    pub offsets: Vec<u32>,
    /// Render target size, for rebuilding the ray through `pixel`.
    pub size: (u32, u32),
}

/// Latitude and longitude of a point in a body's own frame, in degrees.
///
/// Planetocentric: latitude from the equator, longitude east from the prime
/// meridian, both straight out of the Cartesian coordinates. Undefined at the
/// origin, which reads as `(0, 0)`.
pub fn lat_lon(p: crate::Vec3) -> (crate::Float, crate::Float) {
    let r = p.length();
    if r <= crate::Float::EPSILON {
        return (0.0, 0.0);
    }
    (
        (p.z / r).clamp(-1.0, 1.0).asin().to_degrees(),
        p.y.atan2(p.x).to_degrees(),
    )
}

#[cfg(test)]
mod selection_tests {
    use super::*;

    fn cube() -> Simulation {
        let mut mesh = crate::mesh::Mesh::load("res/cube.obj", |v| v);
        mesh.flatten();
        let mut sim = Simulation::new();
        sim.bodies.push(crate::app::body::Body {
            mesh: Some(crate::locked::Locked::new(mesh)),
            ..Default::default()
        });
        sim
    }

    /// The GPU pick and the ray have to agree, which is what lets a click use
    /// whichever is cheaper. `resolve_facet_id` is handed the id the facet-id
    /// pass would have written for the facet the ray found, and has to come
    /// back with the same body, the same facet and the same point.
    ///
    /// No GPU needed: the id is `1 + offsets[body] + facet` by construction,
    /// so both the decode and the single-triangle test are exercised.
    #[test]
    fn resolving_a_facet_id_agrees_with_the_ray_that_found_it() {
        let sim = cube();
        let origin = crate::Vec3::new(0.0, 0.0, 10.0);
        let dir = -crate::Vec3::Z;

        let (body, facet, world, local) = sim.pick_facet(origin, dir).expect("the ray hits");

        // One body, so its offset is 0 -- the encoding the id pass writes.
        let offsets = [0u32];
        let id = 1 + offsets[body] + facet as u32;

        let (b, f, w, l) = sim
            .resolve_facet_id(id, &offsets, origin, dir)
            .expect("the id resolves");
        assert_eq!((b, f), (body, facet), "decoded a different facet");
        assert!((w - world).length() < 1e-6, "world {w:?} != {world:?}");
        assert!((l - local).length() < 1e-6, "local {l:?} != {local:?}");
    }

    /// An id past the end of the last body decodes to nothing, rather than
    /// indexing off the end of its facets.
    #[test]
    fn an_out_of_range_facet_id_resolves_to_nothing() {
        let sim = cube();
        assert!(
            sim.resolve_facet_id(9999, &[0], crate::Vec3::new(0.0, 0.0, 10.0), -crate::Vec3::Z)
                .is_none()
        );
    }

    /// The id pass draws only flattened meshes, so one indexed body makes
    /// every answer suspect -- it is missing from the target, and a body
    /// behind it would be picked straight through it. The whole scene falls
    /// back to the ray, not just that body.
    #[test]
    fn one_indexed_body_takes_the_whole_scene_off_the_gpu_path() {
        let mut sim = cube();
        assert!(sim.pickable_on_gpu(), "a flattened cube should be pickable");

        // Loaded and deliberately not flattened.
        let mesh = crate::mesh::Mesh::load("res/cube.obj", |v| v);
        sim.bodies.push(crate::app::body::Body {
            mesh: Some(crate::locked::Locked::new(mesh)),
            ..Default::default()
        });
        assert!(
            !sim.pickable_on_gpu(),
            "one indexed body disqualifies the scene"
        );
    }

    #[test]
    fn selecting_paints_the_facet_and_deselecting_puts_it_back() {
        let mut sim = cube();
        // A flat mesh is coloured per facet, so facet 1's colour is
        // `attrs[1]` -- it used to be its three corners' vertex colours.
        let before = {
            let m = sim.bodies[0].mesh.as_ref().unwrap().borrow();
            (m.attrs[1].color, m.attrs[1].color_mode)
        };

        let yellow = crate::Vec3::new(1.0, 0.85, 0.1);
        assert!(sim.toggle_facet(0, 1, yellow), "first click selects");
        {
            let m = sim.bodies[0].mesh.as_ref().unwrap().borrow();
            assert_eq!(m.attrs[1].color, yellow);
            // Mode 1 on the facet is what the shader reads to override the
            // global mode for this facet alone.
            assert_eq!(m.attrs[1].color_mode, 1);
            assert!(m.colors_dirty);
            // and nothing else moved
            assert_eq!(m.attrs[0].color_mode, before.1);
            assert_ne!(m.attrs[0].color, yellow);
        }
        assert!(sim.is_selected(0, 1));

        assert!(!sim.toggle_facet(0, 1, yellow), "second click deselects");
        let m = sim.bodies[0].mesh.as_ref().unwrap().borrow();
        assert_eq!((m.attrs[1].color, m.attrs[1].color_mode), before);
        assert!(sim.selected_facets.is_empty());
    }

    #[test]
    fn clearing_restores_every_one() {
        let mut sim = cube();
        let yellow = crate::Vec3::new(1.0, 0.85, 0.1);
        let before = sim.bodies[0].mesh.as_ref().unwrap().borrow().attrs.clone();
        for f in [0, 3, 7] {
            sim.toggle_facet(0, f, yellow);
        }
        assert_eq!(sim.selected_facets.len(), 3);

        sim.clear_selection();
        assert!(sim.selected_facets.is_empty());
        let m = sim.bodies[0].mesh.as_ref().unwrap().borrow();
        for (a, b) in m.attrs.iter().zip(&before) {
            assert_eq!((a.color, a.color_mode), (b.color, b.color_mode));
        }
    }

    /// The hit must be the **nearest** face, from either side.
    ///
    /// A ray through a cube crosses two faces, and one direction alone cannot
    /// tell a nearest-hit search from a first-in-mesh-order one: whichever
    /// face is stored first passes by luck. Both directions cannot both be
    /// lucky. This is what clicking the rim of a crater got wrong -- it
    /// selected the wall inside rather than the surface in front of it.
    #[test]
    fn picking_returns_the_nearest_facet_from_either_side() {
        let sim = cube();
        let n = sim.bodies[0].mesh.as_ref().unwrap().borrow().facets.len();

        let (body, facet, world, local) = sim
            .pick_facet(crate::Vec3::new(0.0, 0.0, 10.0), -crate::Vec3::Z)
            .expect("a ray at the cube should hit it");
        assert_eq!(body, 0);
        assert!(facet < n);
        // The unit cube about the origin: coming down, the top at z = 1.
        assert!((world.z - 1.0).abs() < 1e-5, "from above, hit {world}");
        assert_eq!(world, local, "identity transform: the two frames agree");

        let (_, _, world, _) = sim
            .pick_facet(crate::Vec3::new(0.0, 0.0, -10.0), crate::Vec3::Z)
            .expect("and from below");
        assert!((world.z + 1.0).abs() < 1e-5, "from below, hit {world}");

        assert!(
            sim.pick_facet(crate::Vec3::new(0.0, 0.0, 10.0), crate::Vec3::Z).is_none(),
            "a ray pointing away hits nothing"
        );
    }

    #[test]
    fn lat_lon_is_planetocentric_degrees() {
        assert_eq!(lat_lon(crate::Vec3::new(1.0, 0.0, 0.0)), (0.0, 0.0));
        assert_eq!(lat_lon(crate::Vec3::new(0.0, 1.0, 0.0)), (0.0, 90.0));
        assert_eq!(lat_lon(crate::Vec3::new(0.0, 0.0, 2.0)).0, 90.0);
        assert_eq!(lat_lon(crate::Vec3::ZERO), (0.0, 0.0));
    }
}

#[cfg(test)]
mod frame_all_tests {
    use super::*;

    /// Two bodies, one moved away by its matrix: the framing has to cover
    /// where they *are*, and the Sun has to end up outside and lit-side.
    #[test]
    fn frames_every_body_where_its_matrix_put_it() {
        let mut sim = Simulation::new();
        sim.load_mesh("res/cube.obj", Mat4::IDENTITY, false);
        sim.load_mesh("res/cube.obj", Mat4::from_translation(crate::Vec3::new(6.0, 0.0, 0.0)), false);
        sim.frame_all();

        let centre = sim.camera.anchor;
        assert!((centre.x - 3.0).abs() < 1e-3, "anchor between the two cubes, got {centre}");
        // Outside both cubes -- their bounding sphere is 4.24 across the
        // middle -- and not where a new app's camera stands.
        assert!((sim.camera.pos - centre).length() > 4.3, "the camera backed off");
        assert_ne!(sim.camera.pos, Simulation::new().camera.pos, "framed, not left as it was");
        assert!(sim.sun.pos.length() > 3.0, "the Sun is not inside the scene");
        assert!(
            sim.sun.dir.dot((sim.sun.anchor - sim.sun.pos).normalize()) > 0.9999,
            "the Sun looks at the scene"
        );
        assert!(sim.sun.pos.z > centre.z, "and from above, where Blender's light is");
    }

    #[test]
    fn nothing_loaded_changes_nothing() {
        let mut sim = Simulation::new();
        let (pos, sun) = (sim.camera.pos, sim.sun.pos);
        sim.frame_all();
        assert_eq!((sim.camera.pos, sim.sun.pos), (pos, sun));
    }
}

#[cfg(test)]
mod project_tests {
    use super::*;

    /// The inverse of a click: the ray through the point a visible facet's
    /// centre projects to has to pick that facet. `pick_facet` carries the
    /// ray into the body's frame by itself, so a matrix applied wrongly on
    /// either side -- or not at all -- comes back as a different facet.
    #[test]
    fn a_ray_through_a_projected_facet_centre_picks_that_facet() {
        let at = crate::Vec3::new(1.5, 0.5, -0.5);
        let mat =
            Mat4::from_translation(at) * Mat4::from_rotation_z(0.6) * Mat4::from_rotation_x(0.3);
        let mut sim = Simulation::new();
        sim.load_mesh("res/cube.obj", mat, false);
        sim.camera.pos = crate::Vec3::new(0.0, -10.0, 0.0);
        sim.camera.dir = crate::Vec3::Y;
        sim.camera.up = crate::Vec3::Z;
        let bounds = sim.scene_bounds().unwrap();
        sim.camera.fit_projection(&bounds, None, None);
        sim.image_size = (640, 480);
        let (w, h) = (640.0, 480.0);

        let facets = sim.bodies[0].mesh.as_ref().unwrap().borrow().facets.clone();
        let rotation = crate::Mat3::from_mat4(mat);
        let mut seen = 0;
        for (i, f) in facets.iter().enumerate() {
            // Turned away, a facet projects onto the ones in front of it.
            let centre = mat.transform_point3(f.pos);
            if (rotation * f.normal).dot(sim.camera.pos - centre) <= 1e-3 {
                continue;
            }
            let p = sim.project_facet(0, i).expect("in front of the camera");
            let (x, y) = (2.0 * p.x / w - 1.0, 1.0 - 2.0 * p.y / h);
            let (origin, dir) = sim.camera.ray_through_ndc(x, y, w / h).unwrap();
            let (body, facet, ..) = sim.pick_facet(origin, dir).expect("a hit");
            assert_eq!((body, facet), (0, i), "facet {i} projected to {p:?}");
            seen += 1;
        }
        assert!(seen >= 3, "only {seen} facets faced the camera");

        assert_eq!(sim.project_body(0), sim.camera.project(at, (640, 480)));
        assert_eq!(sim.project_body(1), None, "no such body");
        assert_eq!(sim.project_facet(0, facets.len()), None, "no such facet");

        sim.image_size = (0, 0);
        assert_eq!(sim.project_body(0), None, "no frame drawn yet");
    }
}

#[cfg(test)]
mod framing_tests {
    use super::*;

    /// One gizmo ball clicked at any point of a body's spin frames it the
    /// same: its sphere, the zoom and the eye do not turn with it -- where
    /// the box around the turned body, which the view was framed on, grew by
    /// a fifth between 0 and 45 degrees.
    #[test]
    fn a_spinning_body_frames_the_same_whenever_asked() {
        let mut sim = Simulation::new();
        sim.load_mesh("res/cube.obj", crate::Mat4::IDENTITY, false);
        let (mut spheres, mut boxes, mut eyes, mut framed) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for angle in [0.0, 0.4, 0.785, 1.3] {
            sim.bodies[0].mat = crate::Mat4::from_rotation_z(angle);
            let (centre, radius) = sim.scene_sphere().unwrap();
            spheres.push((centre, radius));
            boxes.push(sim.scene_bounds().unwrap().radius());
            sim.camera.view_along_sphere(crate::app::frame::Axis::Z, true, centre, radius, true);
            eyes.push(sim.camera.pos);
            sim.frame_all();
            framed.push(sim.camera.pos);
        }
        for i in 1..spheres.len() {
            assert!((spheres[i].1 - spheres[0].1).abs() < 1e-5 && (spheres[i].0 - spheres[0].0).length() < 1e-5, "{spheres:?}");
            assert!((eyes[i] - eyes[0]).length() < 1e-4, "the plane view moved: {eyes:?}");
            assert!((framed[i] - framed[0]).length() < 1e-4, "frame_all moved: {framed:?}");
        }
        assert!(boxes[2] > 1.1 * boxes[0], "what the view used to be framed on: {boxes:?}");
        assert!((spheres[0].1 - boxes[0]).abs() < 1e-5, "as loaded, the same framing as before");
    }

    /// Two bodies: one sphere around both, whichever is inside the other or
    /// apart.
    #[test]
    fn two_spheres_merge_into_the_one_around_both() {
        let v = |x: crate::Float| crate::Vec3::new(x, 0.0, 0.0);
        assert_eq!(enclosing((v(0.0), 5.0), (v(1.0), 1.0)), (v(0.0), 5.0), "inside");
        assert_eq!(enclosing((v(1.0), 1.0), (v(0.0), 5.0)), (v(0.0), 5.0), "around");
        let (c, r) = enclosing((v(0.0), 1.0), (v(10.0), 2.0));
        assert!((r - 6.5).abs() < 1e-5 && (c - v(5.5)).length() < 1e-5, "{c:?} {r}");
    }
}

/// How far a reference image has got (`config.reference`).
#[derive(Debug, Clone, Default)]
pub struct ReferenceState {
    /// Samples of each pixel summed so far.
    pub samples: u32,
    /// The 99.9th percentile of the pixels' standard error, last measured,
    /// as a share of the image's brightest value.
    pub error: Option<f32>,
    /// The sum has stopped: under `reference.error`, at its last sample, or
    /// by hand (`stopped`).
    pub done: bool,
    /// Stopped by hand before it was done: the mean as it was, to go on
    /// from when asked.
    pub stopped: bool,
    /// Asked of the sum by the UI's button, for the window to act on after
    /// the frame.
    pub ask: Option<ReferenceAsk>,
    /// The mean and each pixel's standard error, once done.
    pub image: Option<ReferenceImage>,
}

/// What the UI's button asks of a reference image's sum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceAsk {
    /// Stop where it is: the mean so far is the image, done.
    Stop,
    /// Go on from where it was stopped by hand.
    Resume,
}

/// A reference image as floats: rows from the top.
#[derive(Debug, Clone)]
pub struct ReferenceImage {
    pub width: u32,
    pub height: u32,
    /// Three channels a pixel, the values the image stores, unrounded.
    pub mean: Vec<f32>,
    /// A pixel's standard error, its largest channel's.
    pub error: Vec<f32>,
}

/// A thermal image's flux at the camera: each pixel's radiance times its solid angle, as `tpm::observe::image`
/// takes it; for an orthographic camera, times its area over `distance` squared (0 for none: the sum of radiance
/// times area, W/sr).
pub fn image_flux(pixels: &[f32], width: u32, height: u32, projection: &crate::app::frame::Projection, distance: f64) -> f64 {
    if width == 0 || height == 0 {
        return 0.0;
    }
    match projection.pixel_area(height) {
        Some(area) => {
            let sum: f64 = pixels.iter().map(|&v| v as f64).sum();
            let scale = if distance > 0.0 { 1.0 / (distance * distance) } else { 1.0 };
            sum * area as f64 * scale
        }
        None => {
            let t = (projection.half_fovy() as f64).tan();
            let aspect = width as f64 / height as f64;
            let step = 2.0 * t / height as f64;
            let mut sum = 0.0;
            for j in 0..height {
                let y = (1.0 - 2.0 * (j as f64 + 0.5) / height as f64) * t;
                for i in 0..width {
                    let v = pixels[(j * width + i) as usize] as f64;
                    if v != 0.0 {
                        let x = (2.0 * (i as f64 + 0.5) / width as f64 - 1.0) * aspect * t;
                        let cos = 1.0 / (1.0 + x * x + y * y).sqrt();
                        sum += v * step * step * cos * cos * cos;
                    }
                }
            }
            sum
        }
    }
}
