use pyo3::prelude::*;

use crate::{Float, Mat4};

#[pyclass(from_py_object, unsendable)]
#[derive(Clone)]
pub struct Simulation {
    pub inner: crate::locked::Locked<crate::app::simulation::Simulation>,
    /// Held beside the scene, not reached through the app.
    ///
    /// Settings are part of the simulation -- how it is shaded, how its
    /// shadows are sampled, what its render measures -- so they live here.
    /// `App` is the application around it: the window, the editor, the loop.
    pub config: crate::locked::Locked<crate::app::config::Config>,
}

#[pymethods]
impl Simulation {
    /// Empty the scene: bodies, HUDs, the iteration counter and any pending
    /// GPU request.
    ///
    /// What the editor calls before running a script, because `load_mesh`
    /// appends -- run a script twice without it and its meshes are loaded
    /// twice.
    ///
    /// The config survives, deliberately: it is what the script sets on its
    /// way through *and* what the panel edits by hand. Running a *different*
    /// script in the UI app starts from a new app's config, camera and Sun
    /// as well.
    fn reset(&self) {
        self.inner.borrow_mut().reset();
    }

    /// Point the camera and the Sun at everything loaded: Blender's default
    /// view and light, backed off until the whole scene fits.
    fn frame_all(&self) {
        self.inner.borrow_mut().frame_all();
    }

    #[getter]
    /// Every setting: shading, shadows, axes, colour bar, export, window.
    /// See `CONFIG.md`.
    fn config(&self) -> super::config::Config {
        super::config::Config {
            config: self.config.clone(),
            simulation: self.inner.clone(),
        }
    }

    #[getter]
    /// Iteration counter and pause state.
    fn state(&self) -> State {
        State {
            simulation: self.inner.clone(),
        }
    }

    #[getter]
    /// The loaded bodies, in load order.
    ///
    /// Set `bodies[i].mat` to place one: the 4x4 model matrix carries both
    /// orientation and position.
    fn bodies(&mut self) -> Vec<super::body::Body> {
        self.inner
            .borrow()
            .bodies
            .iter()
            .enumerate()
            .map(|(index, _)| super::body::Body {
                simulation: self.inner.clone(),
                index,
            })
            .collect()
    }

    #[getter]
    /// The camera.
    fn camera(&self) -> super::frame::Eye {
        super::frame::Eye {
            simulation: self.inner.clone(),
            field: super::frame::EyeField::Camera,
        }
    }

    #[getter]
    /// The Sun.
    ///
    /// Only `pos` matters for lighting: since per-body shadow layers, each layer
    /// aims itself from `sun.pos` at the body it covers, so `dir` and `anchor` are
    /// not consulted.
    fn sun(&self) -> super::frame::Eye {
        super::frame::Eye {
            simulation: self.inner.clone(),
            field: super::frame::EyeField::Sun,
        }
    }

    /// Meshes load *flat* -- each facet owning its three vertices -- which is
    /// what per-facet data, the wireframe overlay and the facet index map
    /// need. `smooth=True` keeps the file's shared vertices instead, for a
    /// smooth-shaded surface. `flatten=` is the old spelling, accepted for a
    /// release with a `DeprecationWarning`.
    ///
    /// `shadow_path` optionally names a lower-resolution mesh to render into
    /// the shadow map in place of `path`. The shadow map only decides which
    /// fragments are lit, so a coarser occluder buys performance without
    /// touching per-facet science data -- unlike loading a coarser `path`,
    /// which would invalidate facet-indexed results. Omit it (the default)
    /// to shadow with the main mesh.
    ///
    /// `mat` is the body's starting pose -- its `mat` -- and leaves the
    /// vertices as the file has them: a loop that sets `bod.mat` replaces
    /// it. To reshape the body, flattened along its pole say, scale
    /// `mesh.positions` and call `mesh.recompute_facets()`.
    #[pyo3(signature = (
        path,
        mat=None,
        smooth=false,
        shadow_path=None,
        flatten=None,
    ))]
    fn load_mesh(
        &mut self,
        py: Python<'_>,
        path: &str,
        mat: Option<[[Float; 4]; 4]>,
        smooth: bool,
        shadow_path: Option<&str>,
        flatten: Option<bool>,
    ) -> PyResult<()> {
        // `flatten=` was the argument until 17 September, default off -- so
        // every script said `flatten=True`, which is the wrong default to
        // have to spell out. Accepted for a release, inverted, with a
        // warning.
        let smooth = match flatten {
            Some(flat) => {
                PyErr::warn(
                    py,
                    &py.get_type::<pyo3::exceptions::PyDeprecationWarning>(),
                    c"load_mesh(flatten=...) is deprecated: meshes load flat by default; \
                      pass smooth=True to keep the file's shared vertices",
                    // The script's line; see `warn_pause_at`.
                    1,
                )?;
                !flat
            }
            None => smooth,
        };
        // Read first, added after: the simulation is held only to add it.
        let body = crate::app::simulation::Simulation::read_body(
            path,
            mat.map(|m| Mat4::from_cols_array_2d(&m).transpose())
                .unwrap_or(Mat4::IDENTITY),
            smooth,
            shadow_path,
        );
        self.inner.borrow_mut().bodies.push(body);
        Ok(())
    }

    // This function in Python has to clone the mesh to transfer it to Simulation.
    // The rust equivalent transfer ownership without clone.
    // This is to avoid spreading Rc<RefCell<Mesh>>.
    // Can look for an upgrade later.
    #[pyo3(signature = (
        mesh,
        mat=None,
    ))]
    /// Add an already-built `Mesh`, rather than loading one from a path.
    fn add_mesh(&mut self, mesh: crate::py::mesh::Mesh, mat: Option<[[Float; 4]; 4]>) {
        self.inner.borrow_mut().add_mesh(
            mesh.inner.borrow().clone(),
            mat.map(|m| Mat4::from_cols_array_2d(&m).transpose())
                .unwrap_or(Mat4::IDENTITY),
        );
    }

    /// Take a body out of the scene, by index.
    ///
    /// The bodies after it shift down, so an index held across this call
    /// means a different body -- including `camera.anchor_body`, which is
    /// followed by index and will quietly follow its neighbour.
    ///
    /// There was no way to do this from a script at all: `bodies` hands back
    /// fresh wrappers, so removing from that list removes from a copy, and
    /// the only route was `reset()` and loading everything again.
    fn remove_body(&mut self, index: usize) -> PyResult<()> {
        let mut sim = self.inner.borrow_mut();
        if index >= sim.bodies.len() {
            return Err(pyo3::exceptions::PyIndexError::new_err(format!(
                "body index {index} out of range: {} loaded",
                sim.bodies.len()
            )));
        }
        sim.bodies.remove(index);
        // Every slot after it now means a different body, so the GPU
        // buffers cannot be reused by index.
        sim.meshes_dirty = true;
        Ok(())
    }

    /// Rebuild the GPU buffers from the meshes on the next frame.
    ///
    /// Call after changing a mesh's *shape* rather than its placement --
    /// `mesh.flatten()`, `mesh.smoothen()`, replacing its vertices. The
    /// buffers are built from the meshes once and thereafter only the
    /// transforms are re-uploaded, so without this the render goes on
    /// showing the geometry as it was, with no error to say so.
    ///
    /// Moving a body needs nothing: `body.mat` is uploaded every frame.
    /// Colours have their own, cheaper route in `mesh.update_gpu_colors()`.
    fn rebuild_meshes(&mut self) {
        self.inner.borrow_mut().meshes_dirty = true;
    }

    #[getter]
    /// Whether the shadows -- the image's and `facet_shadow`'s -- are traced
    /// with rays: `config.shadows.method` "rays" and the GPU able to trace them. False before
    /// the first frame, and on a GPU without ray queries, where the shadow
    /// maps answer instead.
    fn rays(&self) -> bool {
        self.inner.borrow().rays
    }

    #[getter]
    /// A reference image's samples of each pixel so far
    /// (`config.shadows.method = "reference"`); 0 without one.
    fn reference_samples(&self) -> u32 {
        self.inner.borrow().reference.samples
    }

    #[getter]
    /// A reference image's standard error, last measured: the 99.9th
    /// percentile of the pixels', from the spread of four independent
    /// estimates of each, as a share of the image's brightest value -- the
    /// same at any exposure. Measured every sixteen samples; `None` before.
    fn reference_error(&self) -> Option<f32> {
        self.inner.borrow().reference.error
    }

    #[getter]
    /// Whether a reference image is done: its error under
    /// `config.reference.error`, its samples at `max_samples`, or stopped by
    /// hand (`stop_reference`).
    fn reference_done(&self) -> bool {
        self.inner.borrow().reference.done
    }

    #[getter]
    /// Whether a reference image was stopped by hand before it was done
    /// (`stop_reference`, or the UI's button); `resume_reference` goes on.
    fn reference_stopped(&self) -> bool {
        self.inner.borrow().reference.stopped
    }

    #[getter]
    /// The values a stretch shows black and white (`config.stretch`), as
    /// found on the GPU and read back a frame or so after: `(low, high)`, in
    /// the image's values -- `exposure * I/F` before `srgb_mode` stores them.
    /// `None` without a stretch, or before its first read.
    fn stretch_limits(&self) -> Option<(f32, f32)> {
        self.inner.borrow().stretch_limits.map(|l| (l[0], l[1]))
    }

    /// The flux of what the camera saw, frame by frame, since the last call
    /// (`config.photometry.enabled`): `(iteration, flux, clipped)` in the
    /// order of the iterations. `flux` is the disc integral
    /// `kalast.lightcurve.flux` gives, `sum(I/F x pixel area) / pi` in the
    /// scene's units squared; `clipped`, a lit body cut by the frame's edge,
    /// its light short. Each frame's arrives a frame or two after it: at a
    /// run's end, step on until `fluxes_pending` is 0 for the last ones.
    fn fluxes(&self) -> Vec<(u64, f64, bool)> {
        self.inner.borrow_mut().take_fluxes().into_iter().map(|f| (f.iteration, f.flux, f.clipped)).collect()
    }

    #[getter]
    /// Fluxes still being read back (`fluxes`): measured, not yet arrived.
    fn fluxes_pending(&self) -> usize {
        self.inner.borrow().photometry_pending
    }

    /// Ask for a telescope's frame of the frame this step draws, written to
    /// `path` as FITS a frame or two later: the target's light the frame's
    /// own photometry (`config.photometry.enabled`), the frame made on the
    /// GPU -- the target spread along its trail and the field's `stars` by
    /// the seeing, the sky, the noise -- as `kalast.telescope.expose` makes
    /// one on the CPU. `target` is where the target is (degrees) and `rate`
    /// how it moves (arcsec/s east and north), `r` its distance from the Sun
    /// in au and `delta` from the observer in km. TRAPPIST-North, Cousins R
    /// and a dark night at Oukaimeden unless `telescope`, `band`, `sky` say
    /// otherwise; every effect unless `effects` switches some off.
    #[pyo3(signature = (path, exposure, target, rate, r, delta, stars, telescope = None, band = None, sky = None, effects = None, object = ""))]
    #[allow(clippy::too_many_arguments)]
    fn expose(
        &self,
        path: std::path::PathBuf,
        exposure: crate::telescope::Exposure,
        target: (f64, f64),
        rate: (f64, f64),
        r: f64,
        delta: f64,
        stars: Vec<crate::telescope::Source>,
        telescope: Option<crate::telescope::Telescope>,
        band: Option<crate::telescope::Band>,
        sky: Option<crate::telescope::Sky>,
        effects: Option<crate::telescope::Effects>,
        object: &str,
    ) {
        self.inner.borrow_mut().expose(crate::app::telescope::Request {
            iteration: 0,
            path,
            telescope: telescope.unwrap_or_default(),
            band: band.unwrap_or_else(|| crate::telescope::Band::named("Rc").expect("Rc is a band")),
            sky: sky.unwrap_or_default(),
            effects: effects.unwrap_or_default(),
            exposure,
            target: crate::telescope::Source { ra: target.0, dec: target.1, mag: f64::NAN, rate, comparison: false },
            r,
            delta,
            stars,
            object: object.to_string(),
        });
    }

    #[getter]
    /// Telescope frames asked and not yet written (`expose`).
    fn exposures_pending(&self) -> usize {
        self.inner.borrow().exposures_pending
    }

    /// The telescope frames written since the last call (`expose`):
    /// `(iteration, path, flux, mag)` in the order of their iterations,
    /// `flux` the target's rendered light and `mag` its magnitude above the
    /// atmosphere in the band.
    fn exposed(&self) -> Vec<(u64, std::path::PathBuf, f64, f64)> {
        self.inner.borrow_mut().take_exposed().into_iter().map(|e| (e.iteration, e.path, e.flux, e.mag)).collect()
    }

    /// Stop a reference image's sum where it is, after this frame: the mean
    /// so far is the image (`reference_image`), done -- as the UI's stop
    /// button does. Nothing once done.
    fn stop_reference(&self) {
        self.inner.borrow_mut().reference.ask = Some(crate::app::simulation::ReferenceAsk::Stop);
    }

    /// Go on summing a reference image stopped by hand, from where it was:
    /// as the UI's continue button does. Nothing unless stopped by hand.
    fn resume_reference(&self) {
        self.inner.borrow_mut().reference.ask = Some(crate::app::simulation::ReferenceAsk::Resume);
    }

    /// A reference image's mean, once done: `(height, width, 3)` floats, the
    /// values the image stores before rounding to 8 bits, rows from the top.
    /// `None` before it is done, or without one.
    fn reference_image<'py>(&self, py: Python<'py>) -> Option<Bound<'py, numpy::PyArray3<f32>>> {
        use numpy::PyArrayMethods;
        let sim = self.inner.borrow();
        let image = sim.reference.image.as_ref()?;
        let (h, w) = (image.height as usize, image.width as usize);
        numpy::PyArray1::from_slice(py, &image.mean).reshape([h, w, 3]).ok()
    }

    /// Each pixel's standard error in a done reference image: `(height,
    /// width)` floats, its largest channel's. `None` before it is done.
    fn reference_error_image<'py>(&self, py: Python<'py>) -> Option<Bound<'py, numpy::PyArray2<f32>>> {
        use numpy::PyArrayMethods;
        let sim = self.inner.borrow();
        let image = sim.reference.image.as_ref()?;
        let (h, w) = (image.height as usize, image.width as usize);
        numpy::PyArray1::from_slice(py, &image.error).reshape([h, w]).ok()
    }

    #[getter]
    /// Whether every frame is exported. Destination is `config.export_dir`.
    fn export(&self) -> bool {
        self.inner.borrow().export
    }

    #[setter]
    fn set_export(&mut self, v: bool) {
        self.inner.borrow_mut().export = v;
    }

    /// The live HUDs -- the same objects as `app.config.huds`, not copies.
    ///
    /// Edit them in `before_render`: `sim.huds[0].text = f"{i}/{n}"`. The
    /// text is a template, so `{it}`, `{fps}` and the rest still expand in
    /// whatever is written here.
    #[getter]
    fn huds(&self) -> Vec<crate::py::app::config::Hud> {
        self.inner
            .borrow()
            .huds
            .iter()
            .map(|h| crate::py::app::config::Hud { inner: h.clone() })
            .collect()
    }

    #[setter]
    fn set_huds(&mut self, v: Vec<crate::py::app::config::Hud>) {
        self.inner.borrow_mut().huds = v.into_iter().map(|h| h.inner).collect();
    }

    /// Advance the iteration counter. The app calls this once per frame; a script
    /// normally does not need it.
    fn update(&mut self) {
        self.inner.borrow_mut().update();
    }

    /// Flip continuous frame export.
    fn toggle_export(&mut self) {
        self.inner.borrow_mut().toggle_export();
    }

    /// Export the next frame only.
    fn export_once(&mut self) {
        self.inner.borrow_mut().export_once();
    }

    /// Ask for `body`'s per-facet occluded fractions, read back from the GPU
    /// shadow map after this frame renders.
    ///
    /// Request from `before_render`, read from `after_render`: the shadow map
    /// only holds this frame's geometry once it has been drawn. Reading from
    /// `before_render` instead still works but returns the *previous* frame's
    /// result.
    fn request_facet_shadow(&mut self, body: usize) {
        self.inner.borrow_mut().request_facet_shadow(body);
    }

    /// Per-facet occluded fractions for `body`, or `None` if they were not
    /// computed this frame.
    ///
    /// One entry per facet, in `Mesh.facets` order: 0.0 fully lit, 1.0 fully
    /// shadowed, the mean of its corners and centre looked up as the image's
    /// pixels are, `shadows.pcf`'s kernel included; with the Sun a disc
    /// (`light.sun_as_point = False`), the fraction of the disc they do not
    /// see, graded across a penumbra. 1.0 facing away.
    ///
    /// Set `app.config.access_shadow_map = True` to have every body computed
    /// each frame, then read this from `after_render`.
    #[pyo3(signature = (body=0))]
    fn facet_shadow<'py>(
        slf: pyo3::Bound<'py, Self>,
        body: usize,
    ) -> Option<pyo3::Bound<'py, numpy::PyArray1<f32>>> {
        let py = slf.py();
        let self_ = slf.borrow();
        let sim = self_.inner.borrow();
        let v = sim.facet_shadow(body)?;
        Some(numpy::PyArray1::from_slice(py, v))
    }

    /// The GPU the window draws with, as a `GpuContext` for the thermal model's GPU parts. Built on it, a
    /// `GpuStepper`, a `GpuExchange` or a `GpuCraterColumns` runs where the renderer's results are, and
    /// `shadows_into` feeds it the shadows without a readback. Once the window is open: after the first `step()`.
    /// In the browser, the only GPU a script has.
    fn gpu_context(&self) -> PyResult<crate::py::tpm::gpu::GpuContext> {
        self.inner
            .borrow()
            .gpu
            .clone()
            .map(|inner| crate::py::tpm::gpu::GpuContext { inner })
            .ok_or_else(|| pyo3::exceptions::PyRuntimeError::new_err("the window is not open yet: after the first step()"))
    }

    /// Write `body`'s per-facet lit fractions into `target` every frame the window draws, on the GPU, nothing
    /// read back: what `target.set_lit` would be given, 1 wholly lit, from the shadows `config.shadows.method`
    /// draws, maps or rays, with the Sun a disc as `light.sun_as_point` says. `target` is a `GpuStepper` or a
    /// `GpuCraterColumns` of that body's facets, built on `gpu_context()`; a body can feed several. `None` stops
    /// them for that body.
    ///
    /// ```python
    /// ctx = sim.gpu_context()
    /// gpu = GpuStepper(ground, layers, facets, dz, scheme="bdf2", context=ctx)
    /// sim.shadows_into(0, gpu)
    /// while app.running:
    ///     ...                                   # pose the bodies, move the Sun
    ///     app.step()                            # the frame drawn, the shadows written into gpu's
    ///     gpu.step_sun(sun_pos, au, dt)         # nothing crosses to the host
    /// ```
    #[pyo3(signature = (body, target=None))]
    fn shadows_into(&mut self, body: usize, target: Option<&Bound<'_, PyAny>>) -> PyResult<()> {
        let mut sim = self.inner.borrow_mut();
        if body >= sim.bodies.len() {
            return Err(pyo3::exceptions::PyIndexError::new_err(format!("no body {body}: {} loaded", sim.bodies.len())));
        }
        let Some(target) = target.filter(|t| !t.is_none()) else {
            sim.facet_lit_targets.retain(|(b, _)| *b != body);
            return Ok(());
        };
        let gpu = sim.gpu.clone().ok_or_else(|| pyo3::exceptions::PyRuntimeError::new_err("the window is not open yet: after the first step()"))?;
        let (ctx, buffer, facets) = if let Ok(s) = target.extract::<PyRef<'_, crate::py::tpm::gpu::GpuStepper>>() {
            (s.inner.context().clone(), s.inner.lit_buffer().clone(), s.inner.dim().1)
        } else if let Ok(c) = target.extract::<PyRef<'_, crate::py::tpm::gpu::GpuCraterColumns>>() {
            (c.inner.context().clone(), c.inner.lit_buffer().clone(), c.inner.craters().facets())
        } else {
            return Err(pyo3::exceptions::PyTypeError::new_err("the shadows go into a GpuStepper or a GpuCraterColumns"));
        };
        if !std::sync::Arc::ptr_eq(&ctx, &gpu) {
            return Err(pyo3::exceptions::PyValueError::new_err("built on another GPU: build it with context=sim.gpu_context()"));
        }
        let n = sim.bodies[body].mesh.as_ref().map_or(0, |m| m.borrow().facets.len());
        if facets != n {
            return Err(pyo3::exceptions::PyValueError::new_err(format!("{facets} facets for body {body}'s {n}")));
        }
        sim.facet_lit_targets.push((body, buffer));
        Ok(())
    }

    /// Ask for this frame's thermal image: each pixel the radiance of the facet it sees, through the camera, from
    /// the same render as `facet_id`, on the GPU. `radiance` is each facet's of every body as a pixel sees it (a
    /// Lambertian facet's `L`, W/m2/sr), one value a facet in the bodies' order, or one `GpuRadiance` a body on
    /// `gpu_context()`, `run()` beforehand, its value at `band` used: nothing then crosses to the GPU. Or one
    /// `GpuObserved` a body, `run(...)` beforehand: the same with a rough surface's correction and the sunlight
    /// the facets reflect in the band. `distance` is the observer's, for an orthographic camera's flux. Read
    /// with `thermal_image` after the step. Flat meshes only, as the facet-id pass.
    #[pyo3(signature = (radiance, band=0, distance=0.0))]
    fn request_thermal_image(&mut self, radiance: &Bound<'_, PyAny>, band: u32, distance: f64) -> PyResult<()> {
        use crate::app::simulation::{ThermalImageRequest, ThermalSource};
        let mut sim = self.inner.borrow_mut();
        let source = if let Ok(list) = radiance.extract::<Vec<PyRef<'_, crate::py::tpm::gpu::GpuRadiance>>>() {
            let gpu = sim.gpu.clone().ok_or_else(|| pyo3::exceptions::PyRuntimeError::new_err("the window is not open yet: after the first step()"))?;
            let mut parts = Vec::with_capacity(list.len());
            for r in &list {
                if !std::sync::Arc::ptr_eq(r.inner.context(), &gpu) {
                    return Err(pyo3::exceptions::PyValueError::new_err("a GpuRadiance on another GPU: build it with context=sim.gpu_context()"));
                }
                parts.push((r.inner.out_buffer().clone(), r.inner.n_facets(), r.inner.n_bands()));
            }
            ThermalSource::Gpu { parts, band }
        } else if let Ok(list) = radiance.extract::<Vec<PyRef<'_, crate::py::tpm::gpu::GpuObserved>>>() {
            let gpu = sim.gpu.clone().ok_or_else(|| pyo3::exceptions::PyRuntimeError::new_err("the window is not open yet: after the first step()"))?;
            let mut parts = Vec::with_capacity(list.len());
            for r in &list {
                if !std::sync::Arc::ptr_eq(r.inner.context(), &gpu) {
                    return Err(pyo3::exceptions::PyValueError::new_err("a GpuObserved on another GPU: build its GpuRadiance with context=sim.gpu_context()"));
                }
                parts.push((r.inner.out_buffer().clone(), r.inner.n_facets(), 1));
            }
            ThermalSource::Gpu { parts, band: 0 }
        } else {
            let v = crate::tpm::core::py::per_facet(radiance, "radiance")?;
            ThermalSource::Host(v.iter().map(|&x| x as f32).collect())
        };
        sim.thermal_image_request = Some(ThermalImageRequest { source, distance });
        Ok(())
    }

    /// `(image, flux)` from the last `request_thermal_image`, or `None`: `image` `(height, width)`, row 0 at the
    /// top, each pixel the radiance it sees (0 where nothing is drawn); `flux` the image's at the camera, each
    /// pixel's radiance times its solid angle (an orthographic camera's: times its area over `distance**2`). The CPU's
    /// twin is `kalast._rs.tpm.radiance.thermal_image`.
    #[allow(clippy::type_complexity)]
    fn thermal_image<'py>(&self, py: Python<'py>) -> PyResult<Option<(Bound<'py, numpy::PyArray2<f32>>, f64)>> {
        let sim = self.inner.borrow();
        let Some((pixels, w, h, flux)) = sim.thermal_image_result.as_ref() else {
            return Ok(None);
        };
        let a = ndarray::Array2::from_shape_vec((*h as usize, *w as usize), pixels.clone()).map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(e.to_string()))?;
        Ok(Some((numpy::IntoPyArray::into_pyarray(a, py), *flux)))
    }

    /// Milliseconds each GPU pass took, by name.
    ///
    /// `{"shadow": 0.42, "render": 3.10, "depth": 0.0, "text": 0.05,
    /// "gui": 0.0, "penumbra": 0.0, "facet_shadow": 0.0}`, plus `"span"` -- first
    /// timestamp to last -- and `"frame"`, the iteration they were measured on.
    /// `"penumbra"` is the Sun's disc's own pass, 0 with a point Sun.
    /// `"facet_shadow"` gives each facet its lit fraction for the thermal model
    /// (`shadows_into`, `facet_shadow`), by the maps or the rays; 0 when no
    /// body asks.
    ///
    /// Empty unless `config.gpu_timing` is on, and empty on an adapter
    /// without timestamp queries. **The numbers lag the current iteration**
    /// by a frame or two -- reading them back without blocking means reading
    /// what has already finished -- which is why `"frame"` is in there: quote
    /// that, not `sim.state.iteration`.
    ///
    /// **The per-pass figures overlap and must not be added.** Each is how
    /// long that pass was resident on the GPU, queue wait included, so four
    /// bodies report 4.6 ms of shadow passes inside a 3.9 ms frame. Compare
    /// `"span"` with the frame time; use the per-pass numbers for what moves
    /// when something changes, not as a budget.
    fn gpu_timings(&self) -> std::collections::HashMap<String, Float> {
        let sim = self.inner.borrow();
        let g = &sim.diagnostics.gpu;
        let mut out = std::collections::HashMap::new();
        if !g.valid {
            return out;
        }
        for scope in crate::app::gpu_timing::SCOPES {
            out.insert(scope.name().to_string(), g.get(scope) as Float);
        }
        out.insert("span".to_string(), g.span as Float);
        out.insert("frame".to_string(), g.frame as Float);
        out
    }

    /// What the last frame could see, and what it actually drew.
    ///
    /// Always `{"bodies", "visible", "clipped_near", "clipped_far",
    /// "outside_sides"}`; plus `"drawn"` and `"frame"` when
    /// `config.occlusion_queries` is on.
    ///
    /// `visible` is each body's **bounding box against the frustum**, so it
    /// says a body could be seen, not that it was: one wholly behind another
    /// still counts, and the four keys sum to `bodies`. `drawn` is the
    /// occlusion query -- how many actually put samples on screen -- and
    /// **lags the current iteration** by a frame or two, which is what
    /// `"frame"` is for. Quote that, not `sim.state.iteration`.
    fn visibility(&self) -> std::collections::HashMap<String, i64> {
        let sim = self.inner.borrow();
        let d = &sim.diagnostics;
        let mut out = std::collections::HashMap::new();
        out.insert("bodies".to_string(), d.n_bodies as i64);
        out.insert("visible".to_string(), d.n_visible as i64);
        out.insert("clipped_near".to_string(), d.out_near as i64);
        out.insert("clipped_far".to_string(), d.out_far as i64);
        out.insert("outside_sides".to_string(), d.out_side as i64);
        if d.occlusion.valid {
            out.insert("drawn".to_string(), d.occlusion.n_drawn() as i64);
            out.insert("frame".to_string(), d.occlusion.frame as i64);
        }
        out
    }

    /// The facets picked by clicking, as `(body, facet)` pairs.
    #[getter]
    fn selected_facets(&self) -> Vec<(usize, usize)> {
        self.inner
            .borrow()
            .selected_facets
            .iter()
            .map(|s| (s.body, s.facet))
            .collect()
    }

    /// Select a facet, or deselect it if it already is.
    ///
    /// Returns whether it is selected afterwards. The same call a click
    /// makes, so a script and the pointer cannot get out of step.
    ///
    /// The facet takes `config.selection.color` and colour-mode 1, which the
    /// shader honours for that facet alone; deselecting puts back whatever
    /// its vertices had. On an *indexed* mesh those vertices are shared with
    /// its neighbours and the colour bleeds -- load with `flatten=True`,
    /// which per-facet work wants anyway.
    fn toggle_facet(&mut self, body: usize, facet: usize) -> bool {
        let color = {
            let sim = self.inner.borrow();
            let c = sim.config.borrow().selection.color;
            crate::Vec3::new(c.r as Float, c.g as Float, c.b as Float)
        };
        self.inner.borrow_mut().toggle_facet(body, facet, color)
    }

    /// Put every selected facet back to the colour it had, and empty the list.
    fn clear_selection(&mut self) {
        self.inner.borrow_mut().clear_selection();
    }

    /// `(width, height)` in pixels of the image the last frame was drawn at:
    /// what `project` measures in, and what an exported frame measures.
    /// `(0, 0)` until a frame has been drawn.
    #[getter]
    fn image_size(&self) -> (u32, u32) {
        self.inner.borrow().image_size
    }

    /// `(x, y)` where a world point lands in the last frame drawn, or `None`
    /// behind the camera.
    ///
    /// Pixels from the image's top-left corner, `x` right and `y` down, so
    /// the image spans `(0, 0)` to `image_size`. Pixel `(i, j)` covers
    /// `i..i + 1` by `j..j + 1`: `int(x), int(y)` is the pixel a point falls
    /// in, indexing an exported frame and `facet_id_map` as `[int(y),
    /// int(x)]`. A point outside the field of view still gets a position,
    /// outside that range.
    ///
    /// Read after the frame is drawn -- `after_render`, or after `step()`
    /// returns -- and before moving anything: the camera and the bodies are
    /// taken as they stand.
    fn project(&self, point: [Float; 3]) -> Option<(Float, Float)> {
        let p = self.inner.borrow().project(crate::Vec3::from(point))?;
        Some((p.x, p.y))
    }

    /// `(x, y)` where `body`'s centre lands in the last frame drawn, or
    /// `None` behind the camera. See `project`.
    ///
    /// The centre is the origin of the body's own frame, which is where its
    /// `mat` puts it -- the SPICE position, for a body placed from SPICE.
    fn project_body(&self, body: usize) -> PyResult<Option<(Float, Float)>> {
        let sim = self.inner.borrow();
        if body >= sim.bodies.len() {
            return Err(pyo3::exceptions::PyIndexError::new_err(format!(
                "body index {body} out of range: {} loaded",
                sim.bodies.len()
            )));
        }
        Ok(sim.project_body(body).map(|p| (p.x, p.y)))
    }

    /// `(x, y)` where the centre of `facet` of `body` lands in the last frame
    /// drawn, or `None` behind the camera. See `project`.
    ///
    /// The centre is the mean of its three corners, where `selection.labels`
    /// writes its index. A projection, not a visibility test: a facet on the
    /// far side of the body, or behind the other one, lands on the disc that
    /// hides it. `facet_id_map` says which facets were actually drawn.
    fn project_facet(&self, body: usize, facet: usize) -> PyResult<Option<(Float, Float)>> {
        let sim = self.inner.borrow();
        let n = sim
            .bodies
            .get(body)
            .ok_or_else(|| {
                pyo3::exceptions::PyIndexError::new_err(format!(
                    "body index {body} out of range: {} loaded",
                    sim.bodies.len()
                ))
            })?
            .mesh
            .as_ref()
            .map_or(0, |m| m.borrow().facets.len());
        if facet >= n {
            return Err(pyo3::exceptions::PyIndexError::new_err(format!(
                "facet index {facet} out of range: body {body} has {n}"
            )));
        }
        Ok(sim.project_facet(body, facet).map(|p| (p.x, p.y)))
    }

    /// The nearest facet a ray hits, across every body.
    ///
    /// `(body, facet, world_point, body_point)`, or `None`. The body point is
    /// in the shape model's own frame, which is what a latitude and longitude
    /// have to come from.
    fn pick_facet(
        &self,
        origin: [Float; 3],
        direction: [Float; 3],
    ) -> Option<(usize, usize, [Float; 3], [Float; 3])> {
        let (body, facet, world, local) = self.inner.borrow().pick_facet(
            crate::Vec3::from(origin),
            crate::Vec3::from(direction).normalize_or_zero(),
        )?;
        Some((body, facet, world.to_array(), local.to_array()))
    }

    /// Per-facet direct insolation, normalised: `max(0, cos i) * (1 - occluded)`.
    ///
    /// **This, not `facet_shadow`, is what "lit" means.** The shadow map
    /// answers one question -- is anything between this facet and the Sun --
    /// and a facet with nothing in the way is still dark if it faces away.
    /// On a crater that is most of the far wall; on a convex body it is about
    /// half of it.
    ///
    /// 0 is dark, 1 is facing the Sun with nothing in the way. The cosine is
    /// clamped at zero, so a facet tilted away reads 0 rather than negative.
    ///
    /// ```python
    /// illum = sim.facet_illumination(0)
    /// lit = float((illum > 0).mean())          # fraction receiving any sun
    /// mean_insolation = float(illum.mean())    # and how much, on average
    /// ```
    ///
    /// Same availability as `facet_shadow`: `None` until a shadow result for
    /// that body has been read this frame, which `config.access_shadow_map`
    /// or `request_facet_shadow` arranges.
    fn facet_illumination<'py>(
        slf: pyo3::Bound<'py, Self>,
        body: usize,
    ) -> Option<pyo3::Bound<'py, numpy::PyArray1<f32>>> {
        let py = slf.py();
        let self_ = slf.borrow();
        let sim = self_.inner.borrow();
        let v = sim.facet_illumination(body)?;
        Some(numpy::PyArray1::from_slice(py, &v))
    }

    /// Per-facet `max(0, cos i)`: how squarely each facet of `body` faces
    /// the Sun, from its pose and the Sun's position as they stand -- the
    /// moment `mat` or `sun.pos` is set, before `step()` draws anything.
    ///
    /// Geometry alone, nothing in the way counted: right for a convex body
    /// on its own, and what `kalast.tpm.core.solar_bc` takes. A body that
    /// shadows itself or another wants `facet_illumination`, which is this
    /// times the unblocked fraction the shadow map reads back.
    ///
    /// ```python
    /// cosi = sim.facet_incidence(0)
    /// ```
    ///
    /// A pose that scales the body -- `bod.mat[:3, :3] = turn @ numpy.diag([a,
    /// b, c])`, flattened along its pole -- is taken as the renderer takes
    /// it, each normal turned to stay normal to the surface drawn: the shape
    /// can stay in `mat`, the mesh as loaded.
    ///
    /// An `IndexError` for a body that does not exist, rather than `None`:
    /// every body loaded has a mesh, so `None` was only ever a wrong index,
    /// and it made each `solar_bc(t, dau, cosi, ...)` an error in the
    /// editor, `cosi` being possibly `None`.
    fn facet_incidence<'py>(
        slf: pyo3::Bound<'py, Self>,
        body: usize,
    ) -> PyResult<pyo3::Bound<'py, numpy::PyArray1<Float>>> {
        let py = slf.py();
        let sim = slf.borrow();
        let sim = sim.inner.borrow();
        match sim.facet_incidence(body) {
            Some(v) => Ok(numpy::PyArray1::from_vec(py, v)),
            None if body >= sim.bodies.len() => Err(pyo3::exceptions::PyIndexError::new_err(format!(
                "no body {body}: {} loaded",
                sim.bodies.len()
            ))),
            None => Err(pyo3::exceptions::PyValueError::new_err(format!("body {body} has no mesh"))),
        }
    }

    /// Per-facet `max(0, cos i)` averaged over a spin about `spin_axis` --
    /// the body's own axis, in its frame, `z` unless given -- from its pose
    /// and the Sun's position as they stand: each facet's
    /// `kalast.tpm.core.mean_incidence`, of its latitude and the Sun's.
    ///
    /// What `core.effective_temperature` takes as `r` -- in place of the
    /// whole sphere's 1/4 -- to start each column at its latitude's
    /// effective temperature, 0 K in the polar night:
    ///
    /// ```python
    /// temperature = core.columns(nz, nf, core.effective_temperature(dau, sim.facet_mean_incidence(0), prop.albedo, prop.emissivity))
    /// ```
    ///
    /// The Sun's latitude is read from the pose as it stands: with the spin
    /// axis tilted, set the tilt first. A scale in the pose is taken as the
    /// renderer takes it. An `IndexError` for a body that does not exist.
    #[pyo3(signature = (body, spin_axis=None))]
    fn facet_mean_incidence<'py>(
        slf: pyo3::Bound<'py, Self>,
        body: usize,
        spin_axis: Option<[Float; 3]>,
    ) -> PyResult<pyo3::Bound<'py, numpy::PyArray1<Float>>> {
        let py = slf.py();
        let sim = slf.borrow();
        let sim = sim.inner.borrow();
        let axis = spin_axis.map(crate::Vec3::from).unwrap_or(crate::Vec3::Z);
        match sim.facet_mean_incidence(body, axis) {
            Some(v) => Ok(numpy::PyArray1::from_vec(py, v)),
            None if body >= sim.bodies.len() => Err(pyo3::exceptions::PyIndexError::new_err(format!(
                "no body {body}: {} loaded",
                sim.bodies.len()
            ))),
            None => Err(pyo3::exceptions::PyValueError::new_err(format!("body {body} has no mesh"))),
        }
    }

    /// The facets along a meridian of `body`, pole to pole, and the latitude
    /// each has (degrees), as two arrays: for each latitude from -90 to 90
    /// `step` degrees apart, the facet whose centre lies nearest it in
    /// direction from the body's centre on the meridian at `longitude` --
    /// each facet once, so a coarse mesh can give fewer.
    ///
    /// ```python
    /// meridian, latitudes = app.simulation.meridian_facets(0)
    /// surface = temperature[0, meridian]        # pole to pole
    /// ```
    ///
    /// In the body's own frame, `z` its spin axis and `x` longitude 0, and on
    /// its shape as its pose stretches it: a spin or a tilt in the pose
    /// changes nothing, a scale along the body's own axes counts -- set a
    /// scaled pose first. Any shape centred on its origin; on a concave one,
    /// the facet pointing most nearly along the direction. A `ValueError` for
    /// a `step` outside (0, 180] or a body with no mesh, an `IndexError` for
    /// a body that does not exist.
    #[pyo3(signature = (body, longitude=0.0, step=15.0))]
    fn meridian_facets<'py>(
        slf: pyo3::Bound<'py, Self>,
        body: usize,
        longitude: Float,
        step: Float,
    ) -> PyResult<(pyo3::Bound<'py, numpy::PyArray1<i64>>, pyo3::Bound<'py, numpy::PyArray1<Float>>)> {
        let py = slf.py();
        let sim = slf.borrow();
        let sim = sim.inner.borrow();
        if !(step > 0.0 && step <= 180.0) {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "a meridian's step is in (0, 180] degrees: not {step}"
            )));
        }
        match sim.meridian_facets(body, longitude, step) {
            Some((facets, latitudes)) => Ok((
                numpy::PyArray1::from_vec(py, facets.into_iter().map(|f| f as i64).collect()),
                numpy::PyArray1::from_vec(py, latitudes),
            )),
            None if body >= sim.bodies.len() => Err(pyo3::exceptions::PyIndexError::new_err(format!(
                "no body {body}: {} loaded",
                sim.bodies.len()
            ))),
            None => Err(pyo3::exceptions::PyValueError::new_err(format!("body {body} has no mesh"))),
        }
    }

    /// Ask for hemicube view factors for `facets` of `body`, this frame.
    ///
    /// Request from `before_render`, read with `hemicube` from
    /// `after_render`. This is a precompute, not a per-frame query: a full
    /// 10,000-facet matrix is minutes of GPU work and 400 MB dense. For a
    /// rigid body the self view factors are fixed in the body frame, so it is
    /// computed once per shape model and reused.
    ///
    /// `resolution` is one hemicube face; the delta form factors close to
    /// unity as `1/resolution^2`, reaching 3e-5 at 128. `batch` hemicubes are
    /// accumulated on the GPU before a readback.
    #[pyo3(signature = (body=0, facets=None, resolution=128, batch=64))]
    fn request_hemicube(
        &mut self,
        body: usize,
        facets: Option<numpy::PyReadonlyArray1<'_, u32>>,
        resolution: u32,
        batch: u32,
    ) {
        let list = match facets {
            Some(f) => f.as_slice().unwrap().to_vec(),
            None => {
                let sim = self.inner.borrow();
                let n = sim
                    .bodies
                    .get(body)
                    .and_then(|b| b.mesh.as_ref())
                    .map(|m| m.borrow().facets.len())
                    .unwrap_or(0);
                (0..n as u32).collect()
            }
        };
        self.inner
            .borrow_mut()
            .request_hemicube(body, list, resolution, batch);
    }

    /// `(view_factors, offsets)` from the last `request_hemicube`, or `None`.
    ///
    /// `view_factors` has shape `(len(facets), n_total)` over a facet index
    /// space shared by every loaded body, so one array carries self *and*
    /// mutual view factors. `offsets[b]` is where body `b` starts, so
    /// `vf[:, offsets[b]:offsets[b] + n_b]` is the block for body `b`.
    ///
    /// Rows sum to at most 1; the shortfall is the fraction radiated to
    /// space. Occlusion is included, by the other body as well as by the
    /// body's own terrain.
    fn hemicube<'py>(
        slf: pyo3::Bound<'py, Self>,
    ) -> Option<(
        pyo3::Bound<'py, numpy::PyArray2<f32>>,
        pyo3::Bound<'py, numpy::PyArray1<u32>>,
    )> {
        let py = slf.py();
        let self_ = slf.borrow();
        let sim = self_.inner.borrow();
        let (rows, n_rows, n_cols, offsets) = sim.hemicube_result()?;
        let vf = numpy::PyArray2::from_vec2(
            py,
            &rows.chunks(*n_cols).take(*n_rows).map(|r| r.to_vec()).collect::<Vec<_>>(),
        )
        .ok()?;
        Some((vf, numpy::PyArray1::from_slice(py, offsets)))
    }

    /// Ask for the facet under one pixel of the rendered image.
    ///
    /// Request from `before_render`, read with `facet_pick` from
    /// `after_render`. `(0, 0)` is the top-left, indexing the image the same
    /// way `facet_id_map` does.
    ///
    /// The same second geometry pass the ID map costs, but **one texel** comes
    /// back rather than the whole framebuffer -- ~12 MB and 2.9M texels
    /// unpadded on the CPU at a 2116x1376 target. That is what makes it a pick
    /// rather than a data product.
    fn request_facet_pick(&mut self, x: u32, y: u32) {
        self.inner.borrow_mut().request_facet_pick(x, y);
    }

    /// `(body, facet, world_point, body_point)` for the last requested pixel,
    /// or `None`.
    ///
    /// The same answer and the same shape as `pick_facet`, except the facet
    /// comes from the rasteriser rather than from a ray tested against every
    /// facet, so the cost does not grow with the mesh. The point still comes
    /// from a ray -- one triangle test against the facet the pixel named.
    ///
    /// `None` where nothing was drawn under the pixel. **Only flattened meshes
    /// are drawn**, since the facet index comes from the vertex index; use
    /// `pick_facet` for an indexed mesh, or for a ray that does not start at
    /// the camera, such as an instrument boresight.
    fn facet_pick(&self) -> Option<(usize, usize, [Float; 3], [Float; 3])> {
        let sim = self.inner.borrow();
        let pick = sim.facet_pick()?;
        let id = pick.id?;
        let (w, h) = pick.size;
        if w == 0 || h == 0 {
            return None;
        }
        // The pixel *centre*, then wgpu clip space: x and y in -1..1, y up.
        let (px, py) = pick.pixel;
        let x = 2.0 * (px as Float + 0.5) / w as Float - 1.0;
        let y = 1.0 - 2.0 * (py as Float + 0.5) / h as Float;
        let (origin, dir) = sim
            .camera
            .ray_through_ndc(x, y, w as Float / h as Float)?;
        let (body, facet, world, local) = sim.resolve_facet_id(id, &pick.offsets, origin, dir)?;
        Some((body, facet, world.to_array(), local.to_array()))
    }

    /// Ask for a facet index map from the camera's point of view this frame.
    ///
    /// Request from `before_render`, read with `facet_id_map` from
    /// `after_render`. Unlike the shadow query there is no config flag to
    /// enable it permanently: it renders the scene a second time and blocks
    /// on a readback, so it is meant for the frames a data product comes
    /// from.
    fn request_facet_id(&mut self) {
        self.inner.borrow_mut().request_facet_id();
    }

    /// `(ids, offsets)` for the last requested frame, or `None`.
    ///
    /// `ids` is `(height, width)` of `uint32`: 0 where nothing was drawn,
    /// otherwise `1 + offsets[body] + facet`. So for body `b`,
    ///
    /// ```text
    /// mask  = (ids > offsets[b]) & (ids <= offsets[b] + n_facets_b)
    /// facet = ids[mask] - offsets[b] - 1
    /// ```
    ///
    /// picks its pixels and their facet indices, in `Mesh.facets` order.
    /// Depth is resolved by the rasteriser, so a facet missing from the map
    /// is one the camera genuinely cannot see -- occluded by another body,
    /// over the limb, or outside the field of view.
    ///
    /// Only flattened meshes are drawn: the facet index comes from the vertex
    /// index, which is only meaningful when each facet owns its vertices.
    fn facet_id_map<'py>(
        slf: pyo3::Bound<'py, Self>,
    ) -> Option<(
        pyo3::Bound<'py, numpy::PyArray2<u32>>,
        pyo3::Bound<'py, numpy::PyArray1<u32>>,
    )> {
        let py = slf.py();
        let self_ = slf.borrow();
        let sim = self_.inner.borrow();
        let (pixels, offsets, w, h) = sim.facet_id_map()?;
        let arr = numpy::PyArray2::from_vec2(
            py,
            &pixels
                .chunks(*w as usize)
                .take(*h as usize)
                .map(|r| r.to_vec())
                .collect::<Vec<_>>(),
        )
        .ok()?;
        Some((arr, numpy::PyArray1::from_slice(py, offsets)))
    }

    /// A summary, not the scene: the full `Debug` carried every mesh, and
    /// printing `app.simulation` froze the UI app on a full-resolution model.
    fn __repr__(&self) -> String {
        let sim = self.inner.borrow();
        let facets: usize = sim
            .bodies
            .iter()
            .filter_map(|b| b.mesh.as_ref().map(|m| m.borrow().facets.len()))
            .sum();
        format!(
            "Simulation({} bodies, {} facets, iteration {}{})",
            sim.bodies.len(),
            facets,
            sim.state.iteration,
            if sim.state.is_paused { ", paused" } else { "" },
        )
    }
}

#[pyclass(unsendable)]
pub struct State {
    pub simulation: crate::locked::Locked<crate::app::simulation::Simulation>,
}

/// `state.pause_at` became `pause_after_iteration`, one less, on 25 September.
fn warn_pause_at(py: Python<'_>) -> PyResult<()> {
    PyErr::warn(
        py,
        &py.get_type::<pyo3::exceptions::PyDeprecationWarning>(),
        c"state.pause_at is deprecated: use state.pause_after_iteration, which is one less",
        // The script's line: a Rust call has no frame of its own, so 2 is the
        // caller's caller -- `<sys>` for a script's top level, which the
        // default filters then hide.
        1,
    )
}

#[pymethods]
impl State {
    #[getter]
    fn iteration(&self) -> usize {
        self.simulation.borrow().state.iteration
    }

    #[setter]
    fn set_iteration(&mut self, iteration: usize) {
        self.simulation.borrow_mut().state.iteration = iteration;
    }

    #[getter]
    fn is_paused(&self) -> bool {
        self.simulation.borrow().state.is_paused
    }

    #[setter]
    fn set_is_paused(&mut self, is_paused: bool) {
        self.simulation.borrow_mut().state.is_paused = is_paused;
    }

    /// Pause once this iteration has run -- the run's length, which plus
    /// one is what `{nit}` in a HUD reads -- or `None` to run on, the UI
    /// app's hold at the start included: `0` holds the run after its first.
    ///
    /// The app's own steps stop apart from it: Step, `K`, and the one
    /// iteration an opened script shows neither end a run early nor lose its
    /// length.
    #[getter]
    fn pause_after_iteration(&self) -> Option<usize> {
        self.simulation.borrow().state.pause_after_iteration
    }

    #[setter]
    fn set_pause_after_iteration(&mut self, iteration: Option<usize>) {
        self.simulation.borrow_mut().state.set_pause_after_iteration(iteration);
    }

    /// The old spelling, one more: `pause_at = n` is `pause_after_iteration
    /// = n - 1`. Accepted for a release with a `DeprecationWarning`.
    #[getter]
    fn pause_at(&self, py: Python<'_>) -> PyResult<Option<usize>> {
        warn_pause_at(py)?;
        Ok(self.simulation.borrow().state.pause_after_iteration.map(|n| n + 1))
    }

    #[setter]
    fn set_pause_at(&mut self, py: Python<'_>, pause_at: Option<usize>) -> PyResult<()> {
        warn_pause_at(py)?;
        // `pause_at = 0` never fired: the counter had left 0 before it was
        // compared.
        self.simulation
            .borrow_mut()
            .state
            .set_pause_after_iteration(pause_at.and_then(|n| n.checked_sub(1)));
        Ok(())
    }

    /// Cap the frame rate at `rate_limit`; off runs as fast as it can. The
    /// frame waits for its turn, `app.step()` with it, and one step being one
    /// frame, the iteration rate is the same number.
    #[getter]
    fn rate_limited(&self) -> bool {
        self.simulation.borrow().state.rate_limited
    }

    #[setter]
    fn set_rate_limited(&mut self, on: bool) {
        self.simulation.borrow_mut().state.rate_limited = on;
    }

    /// Frames per second while `rate_limited`. Kept while the cap is off.
    #[getter]
    fn rate_limit(&self) -> Float {
        self.simulation.borrow().state.rate_limit
    }

    #[setter]
    fn set_rate_limit(&mut self, rate: Float) {
        self.simulation.borrow_mut().state.rate_limit = rate;
    }

    /// Flip the pause state, returning the new value.
    pub fn toggle_pause(&mut self) -> bool {
        self.simulation.borrow_mut().state.toggle_pause()
    }

    fn __repr__(&self) -> String {
        format!("{:?}", self.simulation.borrow().state)
    }
}
