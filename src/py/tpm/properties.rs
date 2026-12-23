use std::{cell::RefCell, rc::Rc};

use pyo3::prelude::*;

use crate::{Float, tpm::properties::Properties as RsProperties};

#[pyclass(from_py_object, unsendable, dict)]
#[derive(Clone)]
pub struct Properties {
    pub inner: Rc<RefCell<RsProperties>>,
}

impl Properties {
    pub(crate) fn from_raw(p: RsProperties) -> Self {
        Self {
            inner: Rc::new(RefCell::new(p)),
        }
    }
}

#[pymethods]
impl Properties {
    #[new]
    #[pyo3(signature = (albedo=0.0, emissivity=1.0, density=0.0, heat_capacity=0.0, thermal_inertia=0.0, conductivity=0.0, diffusivity=0.0))]
    fn new(
        albedo: Float,
        emissivity: Float,
        density: Float,
        heat_capacity: Float,
        thermal_inertia: Float,
        conductivity: Float,
        diffusivity: Float,
    ) -> Self {
        Self {
            inner: Rc::new(RefCell::new(RsProperties {
                albedo,
                emissivity,
                density,
                heat_capacity,
                thermal_inertia,
                conductivity,
                diffusivity,
                laws: Default::default(),
            })),
        }
    }

    /// `chi` in `k(T) = k_c (1 + chi (T / 350)**3)`, the conductivity of a
    /// regolith with the part that radiation between its grains carries:
    /// `k_c` is `conductivity`. 2.7 for the Moon (Hayne et al. 2017); 0, the
    /// default, for a conductivity that does not change with temperature.
    /// As `Ground.radiative_conductivity`, for a body of one material.
    #[getter]
    fn radiative_conductivity(&self) -> Float {
        self.inner.borrow().laws.radiative
    }

    #[setter]
    fn set_radiative_conductivity(&self, chi: Float) -> PyResult<()> {
        self.inner.borrow_mut().laws.set_radiative(chi).map_err(crate::tpm::core::py::value_error)
    }

    /// The heat capacity as a polynomial of the temperature, `c(T) = a[0] +
    /// a[1] T + ... + a[4] T**4` (J/kg/K), in place of `heat_capacity`: up
    /// to five coefficients, from the constant up. `None`, the default, for
    /// `heat_capacity` as it is. As `Ground.heat_capacity_polynomial`.
    #[getter]
    fn heat_capacity_polynomial(&self) -> Option<Vec<Float>> {
        self.inner.borrow().laws.heat_capacity.map(|a| a.to_vec())
    }

    /// :pytype: Sequence[float] | None
    #[setter]
    fn set_heat_capacity_polynomial(&self, v: Option<Vec<Float>>) -> PyResult<()> {
        self.inner.borrow_mut().laws.set_heat_capacity(v.as_deref()).map_err(crate::tpm::core::py::value_error)
    }

    /// `(a, b)` of an albedo that grows with the Sun's angle of incidence
    /// `i`, `A(i) = albedo + a (i / 45 deg)**3 + b (i / 90 deg)**8`: `(0.06,
    /// 0.25)` for the Moon (Hayne et al. 2017, equation A8). `None`, the
    /// default, for an albedo that does not change. As
    /// `Ground.albedo_incidence`.
    #[getter]
    fn albedo_incidence(&self) -> Option<(Float, Float)> {
        let laws = self.inner.borrow().laws;
        (laws.albedo != [0.0, 0.0]).then_some((laws.albedo[0], laws.albedo[1]))
    }

    /// :pytype: tuple[float, float] | None
    #[setter]
    fn set_albedo_incidence(&self, v: Option<(Float, Float)>) -> PyResult<()> {
        self.inner.borrow_mut().laws.set_albedo(v.map(|(a, b)| [a, b])).map_err(crate::tpm::core::py::value_error)
    }

    /// Whether the albedo grows with the angle of incidence `i` as the share
    /// of the sunlight a Lommel-Seeliger surface sends back to the sky:
    /// `A(i) = albedo (1 - mu ln(1 + 1 / mu)) / (1 - ln 2)`, `mu = cos i`, so
    /// `albedo` at normal incidence and 3.26 times it at grazing (Senshu et
    /// al. 2022, for Ryugu). In place of `albedo_incidence`; `False`, the
    /// default, for none. As `Ground.albedo_lommel_seeliger`.
    #[getter]
    fn albedo_lommel_seeliger(&self) -> bool {
        self.inner.borrow().laws.lommel_seeliger
    }

    #[setter]
    fn set_albedo_lommel_seeliger(&self, v: bool) -> PyResult<()> {
        self.inner.borrow_mut().laws.set_lommel_seeliger(v).map_err(crate::tpm::core::py::value_error)
    }

    /// Whether the albedo grows with the angle of incidence `i` as the share
    /// of the sunlight a surface of isotropic scatterers sends back to the
    /// sky in Hapke's model: `A(i) = albedo (1 + 2 g) / (1 + 2 g mu)`, `g =
    /// (1 - albedo) / (1 + 2 albedo)`, `mu = cos i`, so `albedo` at normal
    /// incidence and `1 - g` at grazing, 2.5 times it for 0.1 (Hapke 2012).
    /// In place of `albedo_incidence`, and not with
    /// `albedo_lommel_seeliger`; `False`, the default, for none. As
    /// `Ground.albedo_hapke`.
    #[getter]
    fn albedo_hapke(&self) -> bool {
        self.inner.borrow().laws.hapke
    }

    #[setter]
    fn set_albedo_hapke(&self, v: bool) -> PyResult<()> {
        self.inner.borrow_mut().laws.set_hapke(v).map_err(crate::tpm::core::py::value_error)
    }

    /// The largest stable time step (s) of the explicit scheme for layers
    /// `dz` (m) apart, `s = 1/2` its limit. For a material that changes
    /// with temperature (`radiative_conductivity`,
    /// `heat_capacity_polynomial`), give the `temperatures` it will meet,
    /// `(lowest, highest)` in K: the step is then the one that holds at any
    /// of them. As `Ground.stability_maxdt`.
    #[pyo3(signature = (dz, s=0.5, temperatures=None))]
    fn stability_maxdt(&self, dz: Float, s: Float, temperatures: Option<(Float, Float)>) -> PyResult<Float> {
        self.inner.borrow().stability_maxdt(dz, s, temperatures).map_err(crate::tpm::core::py::value_error)
    }

    #[getter]
    fn albedo(&self) -> Float {
        self.inner.borrow().albedo
    }

    #[setter]
    fn set_albedo(&self, v: Float) {
        self.inner.borrow_mut().albedo = v;
    }

    #[getter]
    fn emissivity(&self) -> Float {
        self.inner.borrow().emissivity
    }

    #[setter]
    fn set_emissivity(&self, v: Float) {
        self.inner.borrow_mut().emissivity = v;
    }

    #[getter]
    fn density(&self) -> Float {
        self.inner.borrow().density
    }

    #[setter]
    fn set_density(&self, v: Float) {
        self.inner.borrow_mut().density = v;
    }

    #[getter]
    fn heat_capacity(&self) -> Float {
        self.inner.borrow().heat_capacity
    }

    #[setter]
    fn set_heat_capacity(&self, v: Float) {
        self.inner.borrow_mut().heat_capacity = v;
    }

    #[getter]
    fn thermal_inertia(&self) -> Float {
        self.inner.borrow().thermal_inertia
    }

    #[setter]
    fn set_thermal_inertia(&self, v: Float) {
        self.inner.borrow_mut().thermal_inertia = v;
    }

    #[getter]
    fn conductivity(&self) -> Float {
        self.inner.borrow().conductivity
    }

    #[setter]
    fn set_conductivity(&self, v: Float) {
        self.inner.borrow_mut().conductivity = v;
    }

    #[getter]
    fn diffusivity(&self) -> Float {
        self.inner.borrow().diffusivity
    }

    #[setter]
    fn set_diffusivity(&self, v: Float) {
        self.inner.borrow_mut().diffusivity = v;
    }

    pub fn compute_thermal_inertia(&mut self) {
        self.inner.borrow_mut().compute_thermal_inertia();
    }

    pub fn compute_conductivity(&mut self) {
        self.inner.borrow_mut().compute_conductivity();
    }

    pub fn compute_diffusivity(&mut self) {
        self.inner.borrow_mut().compute_diffusivity();
    }

    pub fn compute_conductivity_diffusivity(&mut self) {
        self.inner.borrow_mut().compute_conductivity_diffusivity();
    }

    pub fn __repr__(&self) -> String {
        format!("{:?}", self.inner.borrow())
    }
}

impl std::fmt::Debug for Properties {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.inner.borrow())
    }
}
