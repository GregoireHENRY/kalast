use numpy::prelude::*;
use pyo3::prelude::*;
use std::sync::Arc;

/// A readback that found the GPU did not run its work (`gpu::Context::read_f32`): a `RuntimeError` saying so,
/// rather than values it never computed.
fn gpu_failed(e: anyhow::Error) -> PyErr {
    pyo3::exceptions::PyRuntimeError::new_err(format!("{e:#}"))
}

/// A GPU device shared by the compute stages.
///
/// Build one and hand it to both `GpuTpm` and `GpuRadiance` and the
/// temperatures never leave the GPU. Build them separately and each gets its
/// own device, which still works but pays a round trip through host memory.
#[pyo3::pyclass(from_py_object, name = "GpuContext", module = "kalast._rs.tpm.gpu")]
#[derive(Clone)]
pub struct GpuContext {
    pub(crate) inner: Arc<crate::gpu::Context>,
}

#[pyo3::pymethods]
impl GpuContext {
    #[new]
    fn new() -> PyResult<Self> {
        crate::gpu::Context::new()
            .map(|inner| Self { inner })
            .map_err(pyo3::exceptions::PyRuntimeError::new_err)
    }
}

/// The thermophysical model stepped on the GPU, one column per facet.
///
/// The state stays resident between steps, so a spin-up costs one upload, N
/// dispatches and one download rather than moving arrays every step.
///
/// Everything is f32: WGSL has no f64, while the numpy path is float64. The
/// difference is measured in `examples/analytical/tpm_gpu_vs_cpu.py` rather
/// than assumed away -- at most 0.00012 K on the surface, against a 0.1 K
/// Newton threshold.
#[pyo3::pyclass(name = "GpuTpm", module = "kalast._rs.tpm.gpu")]
pub struct GpuTpm {
    inner: crate::tpm::gpu::GpuTpm,
}

#[pyo3::pymethods]
impl GpuTpm {
    /// `coef_lo`/`coef_hi` are what `routine.nonuniform_coefficients` returns,
    /// `diffusivity` is per node, and the rest is the radiative surface
    /// boundary: `se = emissivity * sigma`, the conductivity, and `2 dz`.
    ///
    /// Pass `context` to share a device with `GpuRadiance`; omit it and this
    /// creates its own.
    #[new]
    #[pyo3(signature = (n_facets, coef_lo, coef_hi, diffusivity, se, conductivity,
                        twodz, newton_threshold=0.1, newton_max_iter=100,
                        context=None))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        n_facets: u32,
        coef_lo: numpy::PyReadonlyArray1<'_, f32>,
        coef_hi: numpy::PyReadonlyArray1<'_, f32>,
        diffusivity: numpy::PyReadonlyArray1<'_, f32>,
        se: f32,
        conductivity: f32,
        twodz: f32,
        newton_threshold: f32,
        newton_max_iter: u32,
        context: Option<GpuContext>,
    ) -> PyResult<Self> {
        let ctx = match context {
            Some(c) => c.inner,
            None => crate::gpu::Context::new()
                .map_err(pyo3::exceptions::PyRuntimeError::new_err)?,
        };
        crate::tpm::gpu::GpuTpm::new(
            ctx,
            n_facets,
            coef_lo.as_slice()?,
            coef_hi.as_slice()?,
            diffusivity.as_slice()?,
            se,
            conductivity,
            twodz,
            newton_threshold,
            newton_max_iter,
        )
        .map(|inner| Self { inner })
        .map_err(pyo3::exceptions::PyRuntimeError::new_err)
    }

    #[getter]
    fn n_facets(&self) -> u32 {
        self.inner.n_facets()
    }

    #[getter]
    fn n_nodes(&self) -> u32 {
        self.inner.n_nodes()
    }

    /// Which ping-pong buffer is live. `GpuRadiance.compute` needs it.
    #[getter]
    fn front(&self) -> usize {
        self.inner.front()
    }

    /// Upload the whole state, `(n_facets, n_nodes)`.
    fn upload(&mut self, state: numpy::PyReadonlyArray2<'_, f32>) -> PyResult<()> {
        let a = state.as_array();
        let owned;
        let flat = match a.as_slice() {
            Some(s) => s,
            None => {
                owned = a.iter().copied().collect::<Vec<f32>>();
                &owned
            }
        };
        self.inner
            .upload(flat)
            .map_err(pyo3::exceptions::PyValueError::new_err)
    }

    /// Facet centres and normals in the body frame, `(n_facets, 3)` each.
    ///
    /// Static, so call it once. Needed by `step_sun`, which is what keeps the
    /// boundary flux off the CPU -- the numpy path re-streamed 151 MB of these
    /// every step at 3.1M facets.
    fn set_geometry(
        &mut self,
        positions: numpy::PyReadonlyArray2<'_, f32>,
        normals: numpy::PyReadonlyArray2<'_, f32>,
    ) -> PyResult<()> {
        let flat = |a: &numpy::PyReadonlyArray2<'_, f32>| -> Vec<f32> {
            a.as_array().iter().copied().collect()
        };
        self.inner
            .set_geometry(&flat(&positions), &flat(&normals))
            .map_err(pyo3::exceptions::PyValueError::new_err)
    }

    /// A heat flow `q` (W/m2) through the base of every column, from below:
    /// the base node sits `q spacing / conductivity` above the node over it,
    /// `spacing` the distance between the two (m). Zero, the default, is the
    /// adiabatic bottom. The CPU's `kalast.tpm.core.bottom_flux`.
    fn set_bottom_flux(&mut self, q: f32, spacing: f32) -> PyResult<()> {
        self.inner
            .set_bottom_flux(q, spacing)
            .map_err(pyo3::exceptions::PyValueError::new_err)
    }

    /// Lit fraction per facet, 1 where fully lit. Only for runs with
    /// shadowing; it stays at 1 otherwise.
    fn set_lit(&mut self, lit: numpy::PyReadonlyArray1<'_, f32>) -> PyResult<()> {
        self.inner
            .set_lit(lit.as_slice()?)
            .map_err(pyo3::exceptions::PyValueError::new_err)
    }

    /// One timestep with the boundary flux computed on the GPU.
    ///
    /// `sun_pos` is the Sun in this body's frame in metres, and
    /// `absorbed_at_1au` the solar constant times `1 - albedo`. Nothing
    /// per-facet crosses the bus: a step uploads three floats.
    #[pyo3(signature = (sun_pos, absorbed_at_1au, au))]
    fn step_sun(
        &mut self,
        sun_pos: [f32; 3],
        absorbed_at_1au: f32,
        au: f32,
    ) -> PyResult<()> {
        self.inner
            .step_sun(sun_pos, absorbed_at_1au, au)
            .map_err(pyo3::exceptions::PyValueError::new_err)
    }

    /// One timestep. `flux` is absorbed flux per facet in W/m2 -- insolation
    /// and radiative heating together, whatever the boundary sees.
    ///
    /// Does not block: the dispatch is queued and the state stays on the GPU.
    fn step(&mut self, flux: numpy::PyReadonlyArray1<'_, f32>) -> PyResult<()> {
        self.inner
            .step(flux.as_slice()?)
            .map_err(pyo3::exceptions::PyValueError::new_err)
    }

    /// The whole state, `(n_facets, n_nodes)`. Blocks on a readback, so take
    /// it at snapshots rather than every step.
    fn download<'py>(
        slf: pyo3::Bound<'py, Self>,
    ) -> PyResult<pyo3::Bound<'py, numpy::PyArray2<f32>>> {
        let py = slf.py();
        let self_ = slf.borrow();
        let (n, m) = (
            self_.inner.n_facets() as usize,
            self_.inner.n_nodes() as usize,
        );
        // Reshaped from one flat array rather than built as rows: at 3.1M
        // facets `Vec<Vec<f32>>` means 3.1M allocations, and it dominated the
        // readback until it was measured.
        let flat = self_.inner.download().map_err(gpu_failed)?;
        numpy::PyArray1::from_slice(py, &flat)
            .reshape([n, m])
            .map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(e.to_string()))
    }

    /// Surface temperature per facet. Also a blocking readback.
    fn surface<'py>(slf: pyo3::Bound<'py, Self>) -> PyResult<pyo3::Bound<'py, numpy::PyArray1<f32>>> {
        let py = slf.py();
        let self_ = slf.borrow();
        Ok(numpy::PyArray1::from_slice(py, &self_.inner.surface().map_err(gpu_failed)?))
    }
}

/// The thermal columns stepped on the GPU by the scheme of one's choice:
/// the GPU twin of `kalast.tpm.core.Stepper`, with what it takes -- one
/// material or a `Ground`, layered, graded, changing with temperature; a
/// heat flow at the base; the same five schemes.
///
/// ```python
/// gpu = GpuStepper(ground, layers, facets, dz, scheme="bdf2")
/// gpu.upload(t)                       # (layers, facets), as core.columns makes them
/// for _ in range(steps):
///     gpu.step(flux, dt)              # flux: W/m2 absorbed, one a facet, float32
/// t = gpu.download()                  # a readback: for a result, not every step
/// ```
///
/// The temperatures stay on the GPU between steps. The two differ in how
/// fast they run and in rounding: on a graded ground with the Moon's laws
/// the GPU is within 0.003 K of the CPU by every scheme.
///
/// A step past what the explicit scheme or RKC reaches is refused from the
/// ground's properties as given; with `radiative_conductivity` or
/// `heat_capacity_polynomial` set, the limit is the script's to keep
/// (`ground.stability_maxdt(dz, temperatures=...)`): the GPU cannot refuse
/// a step.
///
/// Pass `context` to share a device with `GpuRadiance`.
#[pyo3::pyclass(name = "GpuStepper", module = "kalast._rs.tpm.gpu")]
pub struct GpuStepper {
    pub(crate) inner: crate::tpm::gpu_stepper::GpuStepper,
}

/// `prop` as the core reads it, for the length of `with`: a `Ground`'s
/// arrays borrowed, or the body's `Properties`.
fn with_thermal<R>(
    prop: &Bound<'_, PyAny>,
    with: impl FnOnce(crate::tpm::core::Thermal<'_>) -> anyhow::Result<R>,
) -> PyResult<R> {
    use crate::tpm::core::py::{Ground, body, value_error};
    if let Ok(g) = prop.extract::<PyRef<'_, Ground>>() {
        let arrays = g.readonly(prop.py())?;
        return with(arrays.view().into()).map_err(value_error);
    }
    let prop = body(prop)?;
    let inner = prop.inner.borrow();
    with((&*inner).into()).map_err(value_error)
}

#[pyo3::pymethods]
impl GpuStepper {
    /// The columns of a body of `facets` facets, `layers` deep and `dz` (m)
    /// apart, with the properties of `prop`, stepped by `scheme` (`stages`
    /// for `"rkc"`). `upload` gives them their temperatures.
    #[new]
    #[pyo3(signature = (prop: "Properties | Ground", layers, facets, dz, scheme="explicit", stages=1,
                        newton_threshold=None, newton_iterations=None, context=None))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        prop: &Bound<'_, PyAny>,
        layers: usize,
        facets: usize,
        dz: crate::Float,
        scheme: &str,
        stages: usize,
        newton_threshold: Option<crate::Float>,
        newton_iterations: Option<usize>,
        context: Option<GpuContext>,
    ) -> PyResult<Self> {
        use crate::tpm::core::Newton;
        let value_error = crate::tpm::core::py::value_error;
        let scheme = crate::tpm::stepper::Scheme::named(scheme, stages).map_err(value_error)?;
        let default = Newton::default();
        // A thread of the GPU iterates alone: a hundred is past any balance
        // that converges.
        let newton = Newton {
            threshold: newton_threshold.unwrap_or(default.threshold),
            iterations: newton_iterations.unwrap_or(100),
        };
        let ctx = match context {
            Some(c) => c.inner,
            None => crate::gpu::Context::new().map_err(pyo3::exceptions::PyRuntimeError::new_err)?,
        };
        with_thermal(prop, |thermal| crate::tpm::gpu_stepper::GpuStepper::new(ctx, layers, facets, dz, thermal, scheme, newton))
            .map(|inner| Self { inner })
    }

    /// The scheme's name.
    #[getter]
    fn scheme(&self) -> &'static str {
        self.inner.scheme().name()
    }

    /// The stages of a step: those of `"rkc"`, 1 for any other scheme.
    #[getter]
    fn stages(&self) -> usize {
        match self.inner.scheme() {
            crate::tpm::stepper::Scheme::Rkc { stages } => stages,
            _ => 1,
        }
    }

    #[getter]
    fn layers(&self) -> usize {
        self.inner.dim().0
    }

    #[getter]
    fn facets(&self) -> usize {
        self.inner.dim().1
    }

    /// The ground's properties sent again, after they were changed: a
    /// `Properties` or a `Ground` of the same columns.
    #[pyo3(signature = (prop: "Properties | Ground"))]
    fn set_properties(&mut self, prop: &Bound<'_, PyAny>) -> PyResult<()> {
        with_thermal(prop, |thermal| self.inner.set_properties(thermal))
    }

    /// The heat flow that enters the base of every column from below
    /// (W/m2): 0, the default, for none. The Moon's is 0.018.
    fn set_bottom_flux(&mut self, q: crate::Float) -> PyResult<()> {
        self.inner.set_bottom_flux(q).map_err(crate::tpm::core::py::value_error)
    }

    /// The temperatures, `(layers, facets)` as `core.columns` makes them.
    /// What the steps before left over is forgotten.
    fn upload(&mut self, t: numpy::PyReadonlyArray2<'_, crate::Float>) -> PyResult<()> {
        self.inner.upload(t.as_array()).map_err(crate::tpm::core::py::value_error)
    }

    /// The temperatures, `(layers, facets)`. Blocks on a readback: for a
    /// result, not for every step.
    fn download<'py>(&self, py: Python<'py>) -> PyResult<pyo3::Bound<'py, numpy::PyArray2<crate::Float>>> {
        Ok(self.inner.download().map_err(gpu_failed)?.into_pyarray(py))
    }

    /// The surface temperatures, one a facet. Also a blocking readback.
    fn surface<'py>(&self, py: Python<'py>) -> PyResult<pyo3::Bound<'py, numpy::PyArray1<crate::Float>>> {
        Ok(numpy::PyArray1::from_vec(py, self.inner.surface().map_err(gpu_failed)?))
    }

    /// Facet centres and normals in the body's own frame, `(facets, 3)`
    /// each, for `step_sun`. Once: they do not change.
    fn set_geometry(&mut self, positions: numpy::PyReadonlyArray2<'_, f32>, normals: numpy::PyReadonlyArray2<'_, f32>) -> PyResult<()> {
        let flat = |a: &numpy::PyReadonlyArray2<'_, f32>| -> Vec<f32> { a.as_array().iter().copied().collect() };
        self.inner.set_geometry(&flat(&positions), &flat(&normals)).map_err(crate::tpm::core::py::value_error)
    }

    /// The lit fraction of each facet, 1 where fully lit, for `step_sun`.
    fn set_lit(&mut self, lit: numpy::PyReadonlyArray1<'_, f32>) -> PyResult<()> {
        self.inner.set_lit(lit.as_slice()?).map_err(crate::tpm::core::py::value_error)
    }

    /// One step of `dt` (s): each surface from the `flux` it absorbs
    /// (W/m2, one a facet), the layers, the base. Does not block.
    fn step(&mut self, flux: numpy::PyReadonlyArray1<'_, f32>, dt: crate::Float) -> PyResult<()> {
        self.inner.step(flux.as_slice()?, dt).map_err(crate::tpm::core::py::value_error)
    }

    /// `step` with each surface's `temperature` (K) given in place of a
    /// flux: for a test against a closed form.
    fn step_surface(&mut self, temperature: numpy::PyReadonlyArray1<'_, f32>, dt: crate::Float) -> PyResult<()> {
        self.inner.step_surface(temperature.as_slice()?, dt).map_err(crate::tpm::core::py::value_error)
    }

    /// One step of `dt` (s) with the sunlight each facet absorbs computed
    /// on the GPU, `S (1 - A) cos(i) lit / r**2`: `sun_pos` is the Sun in
    /// the body's own frame (m) and `au` the astronomical unit (m). Each
    /// facet's albedo is the ground's. Needs `set_geometry`; nothing a
    /// facet crosses to the GPU at a step.
    fn step_sun(&mut self, sun_pos: [f32; 3], au: f32, dt: crate::Float) -> PyResult<()> {
        self.inner.step_sun(sun_pos, au, dt).map_err(crate::tpm::core::py::value_error)
    }

    /// The sunlight each facet absorbs, `S (1 - A) cos(i) lit / r**2`, written where a step reads it, without
    /// the step: `step_sun`'s first half, for `GpuExchange.exchange` to add to before `step_flux`.
    fn insolate(&mut self, sun_pos: [f32; 3], au: f32) -> PyResult<()> {
        self.inner.insolate(sun_pos, au).map_err(crate::tpm::core::py::value_error)
    }

    /// The solar constant `S` (W/m2 at 1 au) of the sunlight `step_sun` and `insolate` compute:
    /// `util.SOLAR_CONSTANT` until set. Set it each step from `core.SolarConstant.at(epoch)` to follow the
    /// solar cycle, as `core.insolation(..., solar_constant=)` does on the CPU. Finite and not negative.
    #[getter]
    fn solar_constant(&self) -> crate::Float {
        self.inner.solar_constant()
    }

    #[setter]
    fn set_solar_constant(&mut self, s: crate::Float) -> PyResult<()> {
        self.inner.set_solar_constant(s).map_err(crate::tpm::core::py::value_error)
    }

    /// One step of `dt` (s) from the fluxes already on the GPU: those `insolate` wrote, with what
    /// `GpuExchange.exchange` added. Does not block.
    fn step_flux(&mut self, dt: crate::Float) -> PyResult<()> {
        self.inner.step_flux(dt).map_err(crate::tpm::core::py::value_error)
    }

    /// Forget the steps before: BDF2 starts again with a backward-Euler
    /// step. `upload` does it.
    fn reset(&mut self) {
        self.inner.reset();
    }

    fn __repr__(&self) -> String {
        let (layers, facets) = self.inner.dim();
        format!("GpuStepper('{}', {layers} layers, {facets} facets)", self.inner.scheme().name())
    }
}

/// Roughness in the boundary condition on the GPU: the twin of `kalast.tpm.roughness.CraterColumns`.
///
/// ```python
/// craters = roughness.CraterColumns(normals, gamma_deg=180.0, density=0.5, rings=4)
/// ctx = GpuContext()
/// flat = GpuStepper(ground, layers, facets, dz, scheme="bdf2", context=ctx)        # the facets' flat parts
/// gpu = GpuCraterColumns(craters, ground, layers, dz, scheme="bdf2", context=ctx)  # their craters' elements
/// gpu.upload(core.columns(layers, craters.columns, t0))
/// for _ in range(steps):
///     flat.step_sun(sun_pos, au, dt)
///     gpu.step_sun(sun, flux, dt)          # sun: the direction (body frame), flux: W/m2 at the body
/// seen = gpu.radiance(observer, flat, wavelength=10e-6)
/// ```
///
/// Before each step a pass reads the elements' surfaces where the stepper keeps them and writes what each
/// element absorbs where it reads it: nothing crosses to the host. Within 3e-5 of the CPU's `absorbed`, and
/// 0.002 K of the CPU's columns after a turn, by every scheme.
#[pyo3::pyclass(unsendable, name = "GpuCraterColumns", module = "kalast._rs.tpm.gpu")]
pub struct GpuCraterColumns {
    pub(crate) inner: crate::tpm::gpu_craters::GpuCraterColumns,
}

#[pyo3::pymethods]
impl GpuCraterColumns {
    /// The columns of `craters`' elements, `layers` deep and `dz` (m) apart, each with its facet's column of
    /// `prop` (`Properties`, or a `Ground` of the facets), stepped by `scheme`.
    #[new]
    #[pyo3(signature = (craters, prop: "Properties | Ground", layers, dz, scheme="explicit", stages=1,
                        newton_threshold=None, newton_iterations=None, context=None))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        craters: PyRef<'_, crate::tpm::craters::py::CraterColumns>,
        prop: &Bound<'_, PyAny>,
        layers: usize,
        dz: crate::Float,
        scheme: &str,
        stages: usize,
        newton_threshold: Option<crate::Float>,
        newton_iterations: Option<usize>,
        context: Option<GpuContext>,
    ) -> PyResult<Self> {
        use crate::tpm::core::Newton;
        let value_error = crate::tpm::core::py::value_error;
        let scheme = crate::tpm::stepper::Scheme::named(scheme, stages).map_err(value_error)?;
        let newton = Newton { threshold: newton_threshold.unwrap_or(Newton::default().threshold), iterations: newton_iterations.unwrap_or(100) };
        let ctx = match context {
            Some(c) => c.inner,
            None => crate::gpu::Context::new().map_err(pyo3::exceptions::PyRuntimeError::new_err)?,
        };
        with_thermal(prop, |thermal| crate::tpm::gpu_craters::GpuCraterColumns::new(ctx, &craters.inner, layers, dz, thermal, scheme, newton))
            .map(|inner| Self { inner })
    }

    /// The elements' columns, `facets * elements`.
    #[getter]
    fn columns(&self) -> usize {
        self.inner.craters().columns()
    }

    /// The elements' temperatures, `(layers, columns)` as `core.columns` makes them.
    fn upload(&mut self, t: numpy::PyReadonlyArray2<'_, crate::Float>) -> PyResult<()> {
        self.inner.upload(t.as_array()).map_err(crate::tpm::core::py::value_error)
    }

    /// The elements' temperatures, `(layers, columns)`. Blocks on a readback.
    fn download<'py>(&self, py: Python<'py>) -> PyResult<pyo3::Bound<'py, numpy::PyArray2<crate::Float>>> {
        Ok(self.inner.download().map_err(gpu_failed)?.into_pyarray(py))
    }

    /// The heat flow that enters the base of every column from below (W/m2).
    fn set_bottom_flux(&mut self, q: crate::Float) -> PyResult<()> {
        self.inner.stepper().set_bottom_flux(q).map_err(crate::tpm::core::py::value_error)
    }

    /// Each facet's lit fraction: the shadows cast on it by the body and by others. 1 by default.
    fn set_lit(&mut self, lit: numpy::PyReadonlyArray1<'_, f32>) -> PyResult<()> {
        self.inner.set_lit(lit.as_slice()?).map_err(crate::tpm::core::py::value_error)
    }

    /// What other facets send to each facet, as `exchange.absorbed` gives it to a flat facet (W/m2): both
    /// arrays, or neither to send nothing.
    #[pyo3(signature = (scattered=None, thermal=None))]
    fn set_incoming(&mut self, scattered: Option<numpy::PyReadonlyArray1<'_, f32>>, thermal: Option<numpy::PyReadonlyArray1<'_, f32>>) -> PyResult<()> {
        let value_error = crate::tpm::core::py::value_error;
        match (scattered, thermal) {
            (None, None) => self.inner.set_incoming(None).map_err(value_error),
            (Some(s), Some(t)) => self.inner.set_incoming(Some((s.as_slice()?, t.as_slice()?))).map_err(value_error),
            _ => Err(pyo3::exceptions::PyValueError::new_err("both of scattered and thermal, or neither")),
        }
    }

    /// One step of `dt` (s): what each element absorbs from the sunlight `flux` (W/m2 at the body) in the
    /// direction `sun` (the body's frame) and from its crater, then the columns. Does not block.
    fn step_sun(&mut self, sun: [f32; 3], flux: f32, dt: crate::Float) -> PyResult<()> {
        self.inner.step_sun(sun, flux, dt).map_err(crate::tpm::core::py::value_error)
    }

    /// What each element absorbs (W/m2), `(columns,)`, for the surfaces as they stand: for a comparison with
    /// `CraterColumns.absorbed`. Blocks on a readback.
    fn absorbed<'py>(&mut self, py: Python<'py>, sun: [f32; 3], flux: f32) -> PyResult<pyo3::Bound<'py, numpy::PyArray1<f32>>> {
        let out = self.inner.absorbed(sun, flux).map_err(crate::tpm::core::py::value_error)?;
        Ok(numpy::PyArray1::from_vec(py, out))
    }

    /// What each facet sends toward the observer in the direction `observer` (the body's frame), per unit of
    /// its area, `(facets,)`: `CraterColumns.radiance`, the flat parts read from `flat`, a `GpuStepper` of the
    /// facets on the same context. At `wavelength` (m), or over all wavelengths for `None`. Blocks.
    #[pyo3(signature = (observer, flat, wavelength=None))]
    fn radiance<'py>(&self, py: Python<'py>, observer: [f32; 3], flat: PyRef<'_, GpuStepper>, wavelength: Option<f32>) -> PyResult<pyo3::Bound<'py, numpy::PyArray1<f32>>> {
        let out = self.inner.radiance(observer, &flat.inner, wavelength).map_err(crate::tpm::core::py::value_error)?;
        Ok(numpy::PyArray1::from_vec(py, out))
    }

    /// Forget the steps before: BDF2 starts again with a backward-Euler step.
    fn reset(&mut self) {
        self.inner.stepper().reset();
    }

    fn __repr__(&self) -> String {
        let c = self.inner.craters();
        format!("GpuCraterColumns({} facets, {} elements a crater)", c.facets(), c.elements())
    }
}

/// Roughness in the boundary condition on the GPU: the twin of `kalast.tpm.roughness.ReliefColumns`, the random
/// relief of Senshu et al. (2022) under each facet.
///
/// ```python
/// relief = roughness.Relief(sigma=0.4); relief.compute_views()
/// rough = roughness.ReliefColumns(normals, relief)
/// ctx = GpuContext()
/// flat = GpuStepper(prop, layers, facets, dz, scheme="crank-nicolson", context=ctx)     # the facets' flat parts
/// gpu = GpuReliefColumns(rough, prop, layers, dz, scheme="crank-nicolson", context=ctx) # their reliefs' triangles
/// gpu.upload(core.columns(layers, rough.columns, t0))
/// for _ in range(steps):
///     gpu.step_sun(sun, flux, dt)          # sun: the direction (body frame), flux: W/m2 at the body
/// seen = gpu.radiance(observer, flat, wavelength=10e-6)
/// ```
///
/// Before each step the relief's passes read the triangles' surfaces where the stepper keeps them and write what
/// each absorbs where it reads it, the exchange inside the relief followed by a fixed number of bounces: nothing
/// crosses to the host.
#[pyo3::pyclass(unsendable, name = "GpuReliefColumns", module = "kalast._rs.tpm.gpu")]
pub struct GpuReliefColumns {
    pub(crate) inner: crate::tpm::gpu_relief::GpuReliefColumns,
}

#[pyo3::pymethods]
impl GpuReliefColumns {
    /// The columns of `relief`'s triangles (a `ReliefColumns`), `layers` deep and `dz` (m) apart, each with its
    /// facet's column of `prop` (`Properties`, or a `Ground` of the facets), stepped by `scheme`.
    #[new]
    #[pyo3(signature = (relief, prop: "Properties | Ground", layers, dz, scheme="crank-nicolson", stages=1,
                        newton_threshold=None, newton_iterations=None, context=None))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        relief: PyRef<'_, crate::tpm::relief::py::ReliefColumns>,
        prop: &Bound<'_, PyAny>,
        layers: usize,
        dz: crate::Float,
        scheme: &str,
        stages: usize,
        newton_threshold: Option<crate::Float>,
        newton_iterations: Option<usize>,
        context: Option<GpuContext>,
    ) -> PyResult<Self> {
        use crate::tpm::core::Newton;
        let value_error = crate::tpm::core::py::value_error;
        let scheme = crate::tpm::stepper::Scheme::named(scheme, stages).map_err(value_error)?;
        let newton = Newton { threshold: newton_threshold.unwrap_or(Newton::default().threshold), iterations: newton_iterations.unwrap_or(100) };
        let ctx = match context {
            Some(c) => c.inner,
            None => crate::gpu::Context::new().map_err(pyo3::exceptions::PyRuntimeError::new_err)?,
        };
        with_thermal(prop, |thermal| crate::tpm::gpu_relief::GpuReliefColumns::new(ctx, &relief.inner, layers, dz, thermal, scheme, newton)).map(|inner| Self { inner })
    }

    /// The triangles' columns, `facets * elements`.
    #[getter]
    fn columns(&self) -> usize {
        self.inner.columns().columns()
    }

    /// Bounces of the radiosities in a step: what leaves them within 1e-7 of their sum to every order.
    #[getter]
    fn rounds(&self) -> usize {
        self.inner.rounds()
    }

    /// The triangles' temperatures, `(layers, columns)` as `core.columns` makes them.
    fn upload(&mut self, t: numpy::PyReadonlyArray2<'_, crate::Float>) -> PyResult<()> {
        self.inner.upload(t.as_array()).map_err(crate::tpm::core::py::value_error)
    }

    /// The triangles' temperatures, `(layers, columns)`. Blocks on a readback.
    fn download<'py>(&self, py: Python<'py>) -> PyResult<pyo3::Bound<'py, numpy::PyArray2<crate::Float>>> {
        Ok(self.inner.download().map_err(gpu_failed)?.into_pyarray(py))
    }

    /// The heat flow that enters the base of every column from below (W/m2).
    fn set_bottom_flux(&mut self, q: crate::Float) -> PyResult<()> {
        self.inner.stepper().set_bottom_flux(q).map_err(crate::tpm::core::py::value_error)
    }

    /// Each facet's lit fraction: the shadows cast on it by the body and by others. 1 by default.
    fn set_lit(&mut self, lit: numpy::PyReadonlyArray1<'_, f32>) -> PyResult<()> {
        self.inner.set_lit(lit.as_slice()?).map_err(crate::tpm::core::py::value_error)
    }

    /// What other facets send to each facet, as `exchange.absorbed` gives it to a flat facet (W/m2): both
    /// arrays, or neither to send nothing.
    #[pyo3(signature = (scattered=None, thermal=None))]
    fn set_incoming(&mut self, scattered: Option<numpy::PyReadonlyArray1<'_, f32>>, thermal: Option<numpy::PyReadonlyArray1<'_, f32>>) -> PyResult<()> {
        let value_error = crate::tpm::core::py::value_error;
        match (scattered, thermal) {
            (None, None) => self.inner.set_incoming(None).map_err(value_error),
            (Some(s), Some(t)) => self.inner.set_incoming(Some((s.as_slice()?, t.as_slice()?))).map_err(value_error),
            _ => Err(pyo3::exceptions::PyValueError::new_err("both of scattered and thermal, or neither")),
        }
    }

    /// One step of `dt` (s): what each triangle absorbs from the sunlight `flux` (W/m2 at the body) in the
    /// direction `sun` (the body's frame) and from its relief, then the columns. Does not block.
    fn step_sun(&mut self, sun: [f32; 3], flux: f32, dt: crate::Float) -> PyResult<()> {
        self.inner.step_sun(sun, flux, dt).map_err(crate::tpm::core::py::value_error)
    }

    /// What each triangle absorbs (W/m2), `(columns,)`, for the surfaces as they stand: for a comparison with
    /// `ReliefColumns.absorbed`. Blocks on a readback.
    fn absorbed<'py>(&mut self, py: Python<'py>, sun: [f32; 3], flux: f32) -> PyResult<pyo3::Bound<'py, numpy::PyArray1<f32>>> {
        let out = self.inner.absorbed(sun, flux).map_err(crate::tpm::core::py::value_error)?;
        Ok(numpy::PyArray1::from_vec(py, out))
    }

    /// What each facet sends toward the observer in the direction `observer` (the body's frame), per unit of
    /// its area, `(facets,)`: `ReliefColumns.radiance`, the flat parts read from `flat`, a `GpuStepper` of the
    /// facets on the same context. At `wavelength` (m), or over all wavelengths for `None`. Blocks.
    #[pyo3(signature = (observer, flat, wavelength=None))]
    fn radiance<'py>(&self, py: Python<'py>, observer: [f32; 3], flat: PyRef<'_, GpuStepper>, wavelength: Option<f32>) -> PyResult<pyo3::Bound<'py, numpy::PyArray1<f32>>> {
        let out = self.inner.radiance(observer, &flat.inner, wavelength).map_err(crate::tpm::core::py::value_error)?;
        Ok(numpy::PyArray1::from_vec(py, out))
    }

    /// Forget the steps before: BDF2 starts again with a backward-Euler step.
    fn reset(&mut self) {
        self.inner.stepper().reset();
    }

    fn __repr__(&self) -> String {
        let c = self.inner.columns();
        format!("GpuReliefColumns({} facets, {} triangles a relief, {} bounces a step)", c.facets(), c.elements(), self.inner.rounds())
    }
}

/// TPM2's relief on the GPU (Shimaki et al. 2020): the twin of `kalast.tpm.roughness.ReliefProfiles`, the same
/// arguments and the same results to a float's rounding, and `context`.
///
/// ```python
/// profiles = GpuReliefProfiles(relief, latitudes_deg, prop, suns, flux, period, rotations=10, layers=100, dz=dz,
///                              physics="senshu", context=GpuContext())
/// seen = profiles.radiance(normals, sun, observer, band=band)     # per unit area, (facets,)
/// ```
///
/// The relief is stepped at each latitude on the GPU and the last turn stays there. `radiance` makes the radiance
/// of each triangle at each latitude and step on its first call with an emission and keeps it for the next with
/// the same, then sums each facet's relief on the GPU. `temperatures` can also be given: the CPU's profiles, or
/// ones kept from before, for their images on the GPU.
#[pyo3::pyclass(unsendable, name = "GpuReliefProfiles", module = "kalast._rs.tpm.gpu")]
pub struct GpuReliefProfiles {
    pub(crate) inner: crate::tpm::gpu_relief_profiles::GpuReliefProfiles,
}

#[pyo3::pymethods]
impl GpuReliefProfiles {
    #[new]
    #[pyo3(signature = (relief, latitudes_deg, prop, suns, flux, period, rotations=10, layers=100, dz=0.001, scheme="crank-nicolson", physics="kalast", thermal=None, scattered=None, reflected=None, t0=200.0, context=None))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        py: Python<'_>,
        relief: PyRef<'_, crate::tpm::relief::py::Relief>,
        latitudes_deg: Vec<f64>,
        prop: &Bound<'_, PyAny>,
        suns: &Bound<'_, PyAny>,
        flux: f64,
        period: f64,
        rotations: usize,
        layers: usize,
        dz: crate::Float,
        scheme: &str,
        physics: &str,
        thermal: Option<&str>,
        scattered: Option<bool>,
        reflected: Option<bool>,
        t0: crate::Float,
        context: Option<GpuContext>,
    ) -> PyResult<Self> {
        let value_error = crate::tpm::core::py::value_error;
        let physics = crate::tpm::relief::py::physics_of(physics, thermal, scattered, reflected)?;
        let suns = crate::tpm::craters::py::rows_of(suns, "suns")?;
        let lats: Vec<f64> = latitudes_deg.iter().map(|v| v.to_radians()).collect();
        let scheme = crate::tpm::stepper::Scheme::named(scheme, 0).map_err(value_error)?;
        let material = crate::tpm::core::py::body(prop)?.inner.borrow().clone();
        let relief = relief.inner.clone();
        let ctx = match context {
            Some(c) => c.inner,
            None => crate::gpu::Context::new().map_err(pyo3::exceptions::PyRuntimeError::new_err)?,
        };
        // `ReliefProfiles`' stepper's Newton, so that the two take the same steps.
        let newton = crate::tpm::core::Newton::default();
        py.detach(|| crate::tpm::gpu_relief_profiles::GpuReliefProfiles::run(ctx, relief, physics, &lats, &material, &suns, flux, period, rotations, layers, dz, scheme, newton, t0))
            .map(|inner| Self { inner })
            .map_err(value_error)
    }

    /// The latitudes (degrees).
    #[getter]
    fn latitudes_deg(&self) -> Vec<f64> {
        self.inner.latitudes().iter().map(|v| v.to_degrees()).collect()
    }

    /// Steps kept, a turn.
    #[getter]
    fn steps(&self) -> usize {
        self.inner.steps()
    }

    /// Triangles a relief.
    #[getter]
    fn elements(&self) -> usize {
        self.inner.elements()
    }

    /// Passes run again because the GPU had not finished them: 0 as a rule. macOS can cut short a pass of a process
    /// that keeps the GPU from the screen; each pass's threads are counted, and a pass that fell short is run again.
    #[getter]
    fn redone(&self) -> usize {
        self.inner.redone()
    }

    /// The triangles' surfaces through the last turn (K), `(latitudes, steps, triangles)`. Blocks on a readback.
    #[getter]
    fn temperatures<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, numpy::PyArray3<crate::Float>>> {
        let shape = (self.inner.latitudes().len(), self.inner.steps(), self.inner.elements());
        let t = self.inner.temperatures().map_err(gpu_failed)?;
        Ok(ndarray::Array3::from_shape_vec(shape, t).expect("a value a triangle, step and latitude").into_pyarray(py))
    }

    /// The surfaces the images read, `(latitudes, steps, triangles)`, in place of the ones stepped.
    #[setter]
    fn set_temperatures(&mut self, t: numpy::PyArrayLike3<'_, crate::Float, numpy::AllowTypeChange>) -> PyResult<()> {
        let shape = (self.inner.latitudes().len(), self.inner.steps(), self.inner.elements());
        let t = t.as_array();
        if t.dim() != shape {
            return Err(pyo3::exceptions::PyValueError::new_err(format!("temperatures of shape {:?} for {:?}, latitudes by steps by triangles", t.dim(), shape)));
        }
        let flat: Vec<crate::Float> = t.iter().copied().collect();
        self.inner.set_temperatures(&flat).map_err(crate::tpm::core::py::value_error)
    }

    /// What each facet of normal `normals` (the body's frame) sends toward `observer` per unit of its area,
    /// `(facets,)`, the Sun in the direction `sun` (the body's frame): the relief of its normal's latitude at its
    /// normal's local time. `observer` one direction, or one a facet `(facets, 3)` for an observer near the body.
    /// At `wavelength` (m), in a `radiance.Band` (`band`), or over all wavelengths. Blocks on a readback.
    #[pyo3(signature = (normals, sun, observer, wavelength=None, band=None))]
    fn radiance<'py>(
        &self,
        py: Python<'py>,
        normals: &Bound<'py, PyAny>,
        sun: &Bound<'py, PyAny>,
        observer: &Bound<'py, PyAny>,
        wavelength: Option<f64>,
        band: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, numpy::PyArray1<crate::Float>>> {
        use crate::tpm::relief::py::{as_direction, with_emission};
        let rows_of = crate::tpm::craters::py::rows_of;
        let normals = rows_of(normals, "normals")?;
        let sun = as_direction(sun, "sun")?;
        let observers = match as_direction(observer, "observer") {
            Ok(o) => vec![o],
            Err(_) => rows_of(observer, "observer")?,
        };
        let out = with_emission(wavelength, band, |emission| self.inner.radiance(&normals, sun, &observers, emission).map_err(crate::tpm::core::py::value_error))?;
        Ok(out.into_pyarray(py))
    }

    fn __repr__(&self) -> String {
        format!("GpuReliefProfiles({} latitudes, {} steps a turn, {} triangles a relief)", self.inner.latitudes().len(), self.inner.steps(), self.inner.elements())
    }
}

/// Kuehrt's roughness correction on the GPU: the twin of `kalast.tpm.roughness.Crater`, the same quadrature.
///
/// ```python
/// gpu = GpuCrater(Crater(gamma_deg=180.0, density=0.5, wavelength=10.27e-6))
/// r = gpu.corrections(normals, sun, det)       # one a facet, as Crater.corrections
/// ```
///
/// Within 1e-4 of the CPU's correction, incidence to 85 degrees and emission to 75, but where a node of the
/// quadrature lies on the rim's shadow to within the rounding: lit on one side and dark on the other, it moves the
/// correction by its share of the integral, up to a thousandth at 32 by 32 nodes.
#[pyo3::pyclass(unsendable, name = "GpuCrater", module = "kalast._rs.tpm.gpu")]
pub struct GpuCrater {
    inner: crate::tpm::gpu_roughness::GpuCrater,
}

#[pyo3::pymethods]
impl GpuCrater {
    #[new]
    #[pyo3(signature = (crater, context=None))]
    fn new(crater: PyRef<'_, super::roughness::Crater>, context: Option<GpuContext>) -> PyResult<Self> {
        let ctx = match context {
            Some(c) => c.inner,
            None => crate::gpu::Context::new().map_err(pyo3::exceptions::PyRuntimeError::new_err)?,
        };
        crate::tpm::gpu_roughness::GpuCrater::new(ctx, crater.inner).map(|inner| Self { inner }).map_err(crate::tpm::core::py::value_error)
    }

    /// The correction for each geometry, the three arrays of angles (rad) elementwise: `Crater.correction_many`.
    fn correction_many<'py>(
        &self,
        py: Python<'py>,
        sun: numpy::PyArrayLike1<'_, f64, numpy::AllowTypeChange>,
        det: numpy::PyArrayLike1<'_, f64, numpy::AllowTypeChange>,
        psi: numpy::PyArrayLike1<'_, f64, numpy::AllowTypeChange>,
    ) -> PyResult<pyo3::Bound<'py, numpy::PyArray1<f32>>> {
        let (s, d, p) = (sun.as_slice()?, det.as_slice()?, psi.as_slice()?);
        if s.len() != d.len() || s.len() != p.len() {
            return Err(pyo3::exceptions::PyValueError::new_err("sun, det and psi must be the same length"));
        }
        let angles: Vec<[f32; 3]> = (0..s.len()).map(|i| [s[i] as f32, d[i] as f32, p[i] as f32]).collect();
        let out = self.inner.correction_of_angles(&angles).map_err(crate::tpm::core::py::value_error)?;
        Ok(numpy::PyArray1::from_vec(py, out))
    }

    /// The correction for each facet of `normals` (`(facets, 3)`), the Sun and the detector in the directions
    /// `sun` and `det` of the normals' frame: `Crater.corrections`.
    fn corrections<'py>(&self, py: Python<'py>, normals: &Bound<'py, PyAny>, sun: [f32; 3], det: [f32; 3]) -> PyResult<pyo3::Bound<'py, numpy::PyArray1<f32>>> {
        let normals: Vec<[f32; 3]> = crate::tpm::craters::py::rows_of(normals, "normals")?.into_iter().map(|r| r.map(|v| v as f32)).collect();
        let out = self.inner.corrections(&normals, sun, det).map_err(crate::tpm::core::py::value_error)?;
        Ok(numpy::PyArray1::from_vec(py, out))
    }
}

/// Band-integrated radiance from facet temperatures, on the GPU.
///
/// Independent of where the temperatures came from, which is the point: the
/// model's two stages each run on the CPU or the GPU as the caller likes.
///
/// ```text
/// CPU TPM -> GPU radiance :  set_temperatures(t)
/// GPU TPM -> GPU radiance :  bind_tpm(tpm)      # nothing moves
/// GPU TPM -> CPU radiance :  bands[f](tpm.surface())
/// CPU TPM -> CPU radiance :  bands[f](t)
/// ```
#[pyo3::pyclass(name = "GpuRadiance", module = "kalast._rs.tpm.gpu")]
pub struct GpuRadiance {
    pub(crate) inner: crate::tpm::radiance::GpuRadiance,
}

#[pyo3::pymethods]
impl GpuRadiance {
    /// `tables` is `(n_bands, n_table)` of band-integrated radiance over
    /// temperatures `t_min .. t_max` -- `BandRadiance.l_table` per filter.
    #[new]
    #[pyo3(signature = (n_facets, tables, t_min, t_max, context=None))]
    fn new(
        n_facets: u32,
        tables: numpy::PyReadonlyArray2<'_, f32>,
        t_min: f32,
        t_max: f32,
        context: Option<GpuContext>,
    ) -> PyResult<Self> {
        let ctx = match context {
            Some(c) => c.inner,
            None => crate::gpu::Context::new()
                .map_err(pyo3::exceptions::PyRuntimeError::new_err)?,
        };
        let a = tables.as_array();
        let n_bands = a.shape()[0] as u32;
        let flat: Vec<f32> = a.iter().copied().collect();
        crate::tpm::radiance::GpuRadiance::new(ctx, n_facets, n_bands, &flat, t_min, t_max)
            .map(|inner| Self { inner })
            .map_err(pyo3::exceptions::PyRuntimeError::new_err)
    }

    #[getter]
    fn n_facets(&self) -> u32 {
        self.inner.n_facets()
    }

    #[getter]
    fn n_bands(&self) -> u32 {
        self.inner.n_bands()
    }

    /// Read temperatures straight out of a `GpuTpm` built on the same
    /// context. Zero copy: nothing crosses to host memory.
    fn bind_tpm(&mut self, tpm: PyRef<'_, GpuTpm>) -> PyResult<()> {
        self.inner
            .bind_tpm(&tpm.inner)
            .map_err(pyo3::exceptions::PyValueError::new_err)
    }

    /// Read the surfaces straight out of a `GpuStepper` built on the same context. Nothing crosses to the host;
    /// `compute`'s `front` is then ignored.
    fn bind_stepper(&mut self, stepper: PyRef<'_, GpuStepper>) -> PyResult<()> {
        self.inner.bind_stepper(&stepper.inner).map_err(pyo3::exceptions::PyValueError::new_err)
    }

    /// Upload surface temperatures, one per facet. For a CPU-stepped model.
    fn set_temperatures(&mut self, t: numpy::PyReadonlyArray1<'_, f32>) -> PyResult<()> {
        self.inner
            .set_temperatures(t.as_slice()?)
            .map_err(pyo3::exceptions::PyValueError::new_err)
    }

    /// The radiance computed where it stays, on the GPU, for the thermal image (`sim.request_thermal_image`):
    /// `compute` without the readback. Does not block.
    #[pyo3(signature = (front=0))]
    fn run(&self, front: usize) {
        self.inner.run(front);
    }

    /// Radiance per facet and band, `(n_facets, n_bands)`.
    ///
    /// `front` is `tpm.front` when bound to a TPM, and ignored otherwise.
    #[pyo3(signature = (front=0))]
    fn compute<'py>(
        slf: pyo3::Bound<'py, Self>,
        front: usize,
    ) -> PyResult<pyo3::Bound<'py, numpy::PyArray2<f32>>> {
        let py = slf.py();
        let self_ = slf.borrow();
        let nb = self_.inner.n_bands() as usize;
        let nf = self_.inner.n_facets() as usize;
        let flat = self_.inner.compute(front).map_err(gpu_failed)?;
        numpy::PyArray1::from_slice(py, &flat)
            .reshape([nf, nb])
            .map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(e.to_string()))
    }
}

/// What each facet sends toward an observer in a band, on the GPU: the twin of `kalast.tpm.radiance.observed`.
/// The band radiance of each facet's temperature, read where a `GpuRadiance` leaves it, times Kuehrt's correction
/// where the surface is rough, plus the sunlight the facet reflects in the band. It stays on the GPU for the
/// thermal image: with the radiance bound to a `GpuStepper`, nothing crosses to the host from the temperatures
/// to the image.
///
/// ```python
/// rad = GpuRadiance(facets, band.l_table[None].astype("f4"), 30.0, 500.0, context=ctx)
/// rad.bind_stepper(stepper)
/// seen = GpuObserved(rad, normals)                    # normals (facets, 3), in the frame of sun and det
/// seen.bind_stepper(stepper)                          # its lit shares, as sim.shadows_into writes them
/// seen.set_reflectance(1 - emissivity)
/// rad.run()
/// seen.run(sun, det, crater=Crater(...), irradiance=band.solar_irradiance(dau))
/// sim.request_thermal_image([seen])
/// ```
#[pyo3::pyclass(unsendable, name = "GpuObserved", module = "kalast._rs.tpm.gpu")]
pub struct GpuObserved {
    pub(crate) inner: crate::tpm::gpu_observe::GpuObserved,
}

#[pyo3::pymethods]
impl GpuObserved {
    /// For the facets of `normals`, `(facets, 3)`, reading band `band` of `radiance`, on its context.
    #[new]
    #[pyo3(signature = (radiance, normals, band=0))]
    fn new(radiance: PyRef<'_, GpuRadiance>, normals: &Bound<'_, PyAny>, band: u32) -> PyResult<Self> {
        let normals: Vec<[f32; 3]> = crate::tpm::craters::py::rows_of(normals, "normals")?.into_iter().map(|r| r.map(|v| v as f32)).collect();
        crate::tpm::gpu_observe::GpuObserved::new(&radiance.inner, band, &normals).map(|inner| Self { inner }).map_err(crate::tpm::core::py::value_error)
    }

    #[getter]
    fn n_facets(&self) -> u32 {
        self.inner.n_facets()
    }

    /// Each facet's lit share, from the host: 1 where fully lit. Without it, and without `bind_stepper`, every
    /// facet is lit.
    fn set_lit(&mut self, lit: &Bound<'_, PyAny>) -> PyResult<()> {
        let lit = crate::tpm::core::py::per_facet(lit, "lit")?;
        let lit: Vec<f32> = lit.iter().map(|&v| v as f32).collect();
        self.inner.set_lit(&lit).map_err(crate::tpm::core::py::value_error)
    }

    /// Each facet's lit share read where `stepper` holds it (`set_lit`'s, or the renderer's shadows written by
    /// `sim.shadows_into`), on the same context: nothing crosses to the host.
    fn bind_stepper(&mut self, stepper: PyRef<'_, GpuStepper>) -> PyResult<()> {
        self.inner.bind_stepper(&stepper.inner).map_err(crate::tpm::core::py::value_error)
    }

    /// The facets' reflectance in the band, for the sunlight they send back: a number, or one a facet. `1 -
    /// emissivity` for a grey opaque surface.
    fn set_reflectance(&mut self, reflectance: &Bound<'_, PyAny>) -> PyResult<()> {
        let r: Vec<f32> = match reflectance.extract::<f64>() {
            Ok(x) => vec![x as f32],
            Err(_) => crate::tpm::core::py::per_facet(reflectance, "reflectance")?.iter().map(|&v| v as f32).collect(),
        };
        self.inner.set_reflectance(&r).map_err(crate::tpm::core::py::value_error)
    }

    /// What each facet sends toward the observer, left on the GPU for the thermal image: `sun` and `det` the
    /// directions of the Sun and of the observer in the normals' frame; `crater` a rough surface, whose
    /// correction is applied where the emission angle is under `max_emission_deg` and the incidence under
    /// `max_incidence_deg`; `irradiance` the Sun's in the band at the body (W/m2,
    /// `BandRadiance.solar_irradiance(dau)`), 0 for no reflected sunlight. Does not block.
    #[pyo3(signature = (sun, det, crater=None, irradiance=0.0, max_emission_deg=75.0, max_incidence_deg=85.0))]
    fn run(&self, sun: [f32; 3], det: [f32; 3], crater: Option<PyRef<'_, super::roughness::Crater>>, irradiance: f32, max_emission_deg: f32, max_incidence_deg: f32) -> PyResult<()> {
        let crater = crater.map(|c| c.inner);
        self.inner.run(sun, det, crater.as_ref(), irradiance, (max_emission_deg.to_radians(), max_incidence_deg.to_radians())).map_err(crate::tpm::core::py::value_error)
    }

    /// `run`, read back: one value a facet (W/m2/sr), as `kalast.tpm.radiance.observed` gives them.
    #[pyo3(signature = (sun, det, crater=None, irradiance=0.0, max_emission_deg=75.0, max_incidence_deg=85.0))]
    #[allow(clippy::too_many_arguments)]
    fn compute<'py>(
        &self,
        py: Python<'py>,
        sun: [f32; 3],
        det: [f32; 3],
        crater: Option<PyRef<'_, super::roughness::Crater>>,
        irradiance: f32,
        max_emission_deg: f32,
        max_incidence_deg: f32,
    ) -> PyResult<pyo3::Bound<'py, numpy::PyArray1<f32>>> {
        let crater = crater.map(|c| c.inner);
        let out = self
            .inner
            .compute(sun, det, crater.as_ref(), irradiance, (max_emission_deg.to_radians(), max_incidence_deg.to_radians()))
            .map_err(crate::tpm::core::py::value_error)?;
        Ok(numpy::PyArray1::from_vec(py, out))
    }
}

/// What facets send to one another, on the GPU: the twin of
/// `kalast.tpm.exchange.absorbed`, for one set of view factors and surfaces.
///
/// ```python
/// gpu = GpuExchange(vf, albedo, emissivity)
/// scattered, thermal = gpu.absorbed(incident=sunlight, temperature=surface)
/// ```
///
/// `vf` is a `kalast.tpm.exchange.ViewFactors` with a row and a column for
/// each facet of every body; `albedo` and `emissivity` are a number or one a
/// facet. `absorbed` takes what the CPU's takes and gives the same two arrays
/// (W/m2), to the rounding of single precision.
///
/// A thread cannot tell that the reflections have settled, so with
/// `bounces=0` the passes are counted beforehand from the view factors and
/// the surfaces (`passes`), enough to bring what is left under `tolerance`.
///
/// Pass `context` to share a device with `GpuStepper`.
#[pyo3::pyclass(unsendable, name = "GpuExchange", module = "kalast._rs.tpm.gpu")]
pub struct GpuExchange {
    inner: crate::tpm::gpu_exchange::GpuExchange,
}

#[pyo3::pymethods]
impl GpuExchange {
    #[new]
    #[pyo3(signature = (factors, albedo, emissivity, context=None))]
    fn new(
        factors: PyRef<'_, crate::tpm::exchange::py::ViewFactors>,
        albedo: &Bound<'_, PyAny>,
        emissivity: &Bound<'_, PyAny>,
        context: Option<GpuContext>,
    ) -> PyResult<Self> {
        let value_error = crate::tpm::core::py::value_error;
        let n = factors.inner.rows();
        let albedo = crate::tpm::exchange::py::spread(albedo, n, "albedo")?;
        let emissivity = crate::tpm::exchange::py::spread(emissivity, n, "emissivity")?;
        let ctx = match context {
            Some(c) => c.inner,
            None => crate::gpu::Context::new().map_err(pyo3::exceptions::PyRuntimeError::new_err)?,
        };
        crate::tpm::gpu_exchange::GpuExchange::new(ctx, &factors.inner, &albedo, &emissivity).map(|inner| Self { inner }).map_err(value_error)
    }

    /// `(scattered, thermal)`: what every facet absorbs of the sunlight the
    /// others scatter and of their thermal radiation (W/m2). Blocking.
    /// `incident_albedo`, one a facet: its albedo for the direct sunlight
    /// where it is not its albedo (`core.albedo_at(cosi, prop)` with an
    /// albedo that grows with the Sun's angle of incidence), as
    /// `kalast.tpm.exchange.absorbed` takes it.
    #[pyo3(signature = (incident=None, temperature=None, bounces=0, tolerance=1.0e-6, incident_albedo=None))]
    #[allow(clippy::type_complexity, clippy::too_many_arguments)]
    fn absorbed<'py>(
        &self,
        py: Python<'py>,
        incident: Option<&Bound<'py, PyAny>>,
        temperature: Option<&Bound<'py, PyAny>>,
        bounces: usize,
        tolerance: crate::Float,
        incident_albedo: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<(pyo3::Bound<'py, numpy::PyArray1<crate::Float>>, pyo3::Bound<'py, numpy::PyArray1<crate::Float>>)> {
        use crate::tpm::core::py::{per_facet, value_error};
        let incident = incident.map(|v| per_facet(v, "incident")).transpose()?;
        let incident_albedo = incident_albedo.map(|v| per_facet(v, "incident_albedo")).transpose()?;
        let temperature = temperature.map(|v| per_facet(v, "temperature")).transpose()?;
        let got = self
            .inner
            .absorbed_with(
                incident.as_ref().map(|v| v.as_slice().unwrap()),
                incident_albedo.as_ref().map(|v| v.as_slice().unwrap()),
                temperature.as_ref().map(|v| v.as_slice().unwrap()),
                crate::tpm::exchange::Bounces { most: bounces, tolerance },
            )
            .map_err(value_error)?;
        Ok((numpy::PyArray1::from_vec(py, got.scattered), numpy::PyArray1::from_vec(py, got.thermal)))
    }

    /// The exchange inside the GPU's stepping loop, nothing crossing to the host: each body's sunlight (what
    /// its stepper's `insolate` wrote) and surface temperatures gathered, the reflections followed, and what each
    /// facet absorbs added to its stepper's flux, for `step_flux`. `steppers` are the bodies' `GpuStepper`s in
    /// the order of the exchange's facets, all on its context; `craters`, as long, a body's
    /// `GpuCraterColumns` or `None`, which are given it as what other facets send.
    ///
    /// ```python
    /// for gpu, sun in zip(steppers, suns):
    ///     gpu.insolate(sun, au)
    /// exchange.exchange(steppers)
    /// for gpu in steppers:
    ///     gpu.step_flux(dt)
    /// ```
    #[pyo3(signature = (steppers, craters=None, bounces=0, tolerance=1.0e-6))]
    fn exchange(&self, steppers: Vec<Bound<'_, GpuStepper>>, craters: Option<Vec<Option<Bound<'_, GpuCraterColumns>>>>, bounces: usize, tolerance: crate::Float) -> PyResult<()> {
        let craters = craters.unwrap_or_else(|| steppers.iter().map(|_| None).collect());
        if craters.len() != steppers.len() {
            return Err(pyo3::exceptions::PyValueError::new_err(format!("{} craters for {} steppers: one or None a body", craters.len(), steppers.len())));
        }
        let mut s: Vec<PyRefMut<'_, GpuStepper>> = steppers.iter().map(|b| b.try_borrow_mut()).collect::<Result<_, _>>()?;
        let mut c: Vec<Option<PyRefMut<'_, GpuCraterColumns>>> = craters.iter().map(|b| b.as_ref().map(|b| b.try_borrow_mut()).transpose()).collect::<Result<_, _>>()?;
        let mut bodies: Vec<crate::tpm::gpu_exchange::Body<'_>> = s
            .iter_mut()
            .zip(c.iter_mut())
            .map(|(s, c)| crate::tpm::gpu_exchange::Body { stepper: &mut s.inner, craters: c.as_mut().map(|c| &mut c.inner) })
            .collect();
        self.inner.exchange(&mut bodies, crate::tpm::exchange::Bounces { most: bounces, tolerance }).map_err(crate::tpm::core::py::value_error)
    }

    /// The sunlight's first scattering by `scattering`'s law from now on (an
    /// `exchange.Scattering` of the same facets): Lommel–Seeliger's or
    /// Hapke's; a Lambert one takes the exchange back as it was. Give the
    /// direction of the Sun with `set_sun` before each run; inside the loop
    /// (`exchange`), each body's sunlight must come from its `insolate`.
    fn set_scattering(&mut self, scattering: PyRef<'_, crate::tpm::directional::py::Scattering>) -> PyResult<()> {
        self.inner.set_scattering(&scattering.inner).map_err(crate::tpm::core::py::value_error)
    }

    /// The direction of the Sun in the facets' frame, for a scattering law.
    fn set_sun(&self, sun: [f64; 3]) -> PyResult<()> {
        self.inner.set_sun(glam::DVec3::from_array(sun)).map_err(crate::tpm::core::py::value_error)
    }

    /// The passes `absorbed` takes for these `bounces` and `tolerance`.
    #[pyo3(signature = (bounces=0, tolerance=1.0e-6))]
    fn passes(&self, bounces: usize, tolerance: crate::Float) -> PyResult<usize> {
        self.inner.passes(crate::tpm::exchange::Bounces { most: bounces, tolerance }).map_err(crate::tpm::core::py::value_error)
    }

    /// The facets.
    #[getter]
    fn facets(&self) -> usize {
        self.inner.facets()
    }
}

/// The force and the torque of what the facets send out, on the GPU: the
/// twin of `kalast.tpm.forces.Recoil.apply`, each step's into a slot, the
/// slots read back together.
///
/// ```python
/// r = forces.Recoil(triangles, bodies=[(0, n1), (n1, n2)], factors=vf)
/// gpu = GpuRecoil(r, slots=360, context=ctx)
/// for step in range(360):
///     ...                                     # the steppers stepped, the exchange run
///     gpu.push_exchange(exchange)             # or push_steppers(steppers, albedo, emissivity), or push(sent)
/// force, torque = gpu.read()                  # (steps, bodies, 3) each, N and N m
/// ```
///
/// What each facet sends out comes from the host (`push`), from the bodies'
/// steppers (`push_steppers`: `e sigma T^4` of each surface and the direct
/// sunlight it scatters, from the stepper's sunlight pass, whose flux has to
/// be that sunlight alone), or from an exchange's radiosities, with their
/// reflections (`push_exchange`). Each step is summed on the GPU in single
/// precision, pairwise.
#[pyo3::pyclass(unsendable, name = "GpuRecoil", module = "kalast._rs.tpm.gpu")]
pub struct GpuRecoil {
    inner: crate::tpm::gpu_forces::GpuRecoil,
}

#[pyo3::pymethods]
impl GpuRecoil {
    #[new]
    #[pyo3(signature = (recoil, slots=1024, context=None))]
    fn new(recoil: PyRef<'_, crate::tpm::forces::py::Recoil>, slots: usize, context: Option<GpuContext>) -> PyResult<Self> {
        let ctx = match context {
            Some(c) => c.inner,
            None => crate::gpu::Context::new().map_err(pyo3::exceptions::PyRuntimeError::new_err)?,
        };
        crate::tpm::gpu_forces::GpuRecoil::new(ctx, &recoil.inner, slots).map(|inner| Self { inner }).map_err(crate::tpm::core::py::value_error)
    }

    /// What each facet sends out (W/m2, one a facet), added up into the next slot.
    fn push(&mut self, sent: &Bound<'_, PyAny>) -> PyResult<()> {
        let sent = crate::tpm::core::py::per_facet(sent, "sent")?;
        let w: Vec<f32> = sent.iter().map(|&v| v as f32).collect();
        self.inner.push(&w).map_err(crate::tpm::core::py::value_error)
    }

    /// What each facet sends out made from the bodies' `GpuStepper`s, in the
    /// order of the facets, added up into the next slot: `albedo` and
    /// `emissivity` one a body, each a number or one a facet.
    fn push_steppers(&mut self, steppers: Vec<Bound<'_, GpuStepper>>, albedo: Vec<Bound<'_, PyAny>>, emissivity: Vec<Bound<'_, PyAny>>) -> PyResult<()> {
        if albedo.len() != steppers.len() || emissivity.len() != steppers.len() {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "{} albedos and {} emissivities for {} steppers: one a body",
                albedo.len(),
                emissivity.len(),
                steppers.len()
            )));
        }
        let s: Vec<PyRef<'_, GpuStepper>> = steppers.iter().map(|b| b.try_borrow()).collect::<Result<_, _>>()?;
        let spread = |v: &Bound<'_, PyAny>, n: usize, name: &str| -> PyResult<Vec<f32>> {
            Ok(crate::tpm::exchange::py::spread(v, n, name)?.into_iter().map(|x| x as f32).collect())
        };
        let mut a = Vec::with_capacity(s.len());
        let mut e = Vec::with_capacity(s.len());
        for (k, stepper) in s.iter().enumerate() {
            let n = stepper.inner.dim().1;
            a.push(spread(&albedo[k], n, "albedo")?);
            e.push(spread(&emissivity[k], n, "emissivity")?);
        }
        let bodies: Vec<crate::tpm::gpu_forces::StepperBody<'_>> =
            s.iter().zip(a.iter().zip(&e)).map(|(s, (a, e))| crate::tpm::gpu_forces::StepperBody { stepper: &s.inner, albedo: a, emissivity: e }).collect();
        self.inner.push_steppers(&bodies).map_err(crate::tpm::core::py::value_error)
    }

    /// What each facet sends out read where `exchange`'s last run left its
    /// radiosities (`exchange` or `absorbed`), added up into the next slot.
    fn push_exchange(&mut self, exchange: PyRef<'_, GpuExchange>) -> PyResult<()> {
        self.inner.push_exchange(&exchange.inner).map_err(crate::tpm::core::py::value_error)
    }

    /// `(force, torque)`: the steps added since the last `read`, `(steps,
    /// bodies, 3)` each (N, N m). The slots are then free.
    #[allow(clippy::type_complexity)]
    fn read<'py>(&mut self, py: Python<'py>) -> PyResult<(Bound<'py, numpy::PyArray3<f64>>, Bound<'py, numpy::PyArray3<f64>>)> {
        let got = self.inner.read().map_err(crate::tpm::core::py::value_error)?;
        let (steps, bodies) = (got.len(), self.inner.bodies());
        let force = ndarray::Array3::from_shape_fn((steps, bodies, 3), |(s, b, k)| got[s][b].force[k]);
        let torque = ndarray::Array3::from_shape_fn((steps, bodies, 3), |(s, b, k)| got[s][b].torque[k]);
        Ok((force.into_pyarray(py), torque.into_pyarray(py)))
    }

    /// The slots holding a step not read back yet.
    #[getter]
    fn used(&self) -> usize {
        self.inner.used()
    }

    #[getter]
    fn slots(&self) -> usize {
        self.inner.slots()
    }

    #[getter]
    fn facets(&self) -> usize {
        self.inner.facets()
    }

    #[getter]
    fn bodies(&self) -> usize {
        self.inner.bodies()
    }
}
