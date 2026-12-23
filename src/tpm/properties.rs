#[cfg(feature = "python")]
use pyo3::prelude::*;

use super::core::Laws;
use crate::Float;

pub const DIDYMOS: Properties = Properties {
    albedo: 0.07,
    emissivity: 0.9,
    density: 2700.0,
    heat_capacity: 600.0,
    thermal_inertia: 320.0,
    conductivity: 0.0,
    diffusivity: 0.0,
    laws: Laws::NONE,
};

pub const DIMORPHOS: Properties = Properties {
    albedo: 0.07,
    emissivity: 0.9,
    density: 2700.0,
    heat_capacity: 600.0,
    thermal_inertia: 320.0,
    conductivity: 0.0,
    diffusivity: 0.0,
    laws: Laws::NONE,
};

pub const MOON: Properties = Properties {
    albedo: 0.12,
    emissivity: 0.95,
    density: 1500.0,
    heat_capacity: 600.0,
    thermal_inertia: 55.0,
    conductivity: 0.0,
    diffusivity: 0.0,
    laws: Laws::NONE,
};

// Wargnier2025: conductivity = 0.0683 or 0.0837)
// Willner2010
pub const PHOBOS: Properties = Properties {
    albedo: 0.0683,
    emissivity: 0.95,
    density: 1860.0,
    heat_capacity: 600.0,
    thermal_inertia: 70.0,
    conductivity: 0.0,
    diffusivity: 0.0,
    laws: Laws::NONE,
};

// Wargnier2025: thermal inertia = 20-85)
// Wargnier2025, Thomas1993, Jacobson2010
pub const DEIMOS: Properties = Properties {
    albedo: 0.068,
    emissivity: 0.95,
    density: 1490.0,
    heat_capacity: 600.0,
    thermal_inertia: 20.0,
    conductivity: 0.0,
    diffusivity: 0.0,
    laws: Laws::NONE,
};

#[cfg_attr(feature = "python", pyfunction)]
#[cfg_attr(feature = "python", pyo3(signature = (k: "float", p: "float", c: "float") -> "float"))]
pub fn thermal_inertia(k: Float, p: Float, c: Float) -> Float {
    // k: conductivity (...)
    // p: density (...)
    // c: heat conductivity (...)
    (k * p * c).sqrt()
}

#[cfg_attr(feature = "python", pyfunction)]
#[cfg_attr(feature = "python", pyo3(signature = (ti: "float", p: "float", c: "float") -> "float"))]
pub fn conductivity(ti: Float, p: Float, c: Float) -> Float {
    // ti: thermal inertia (...)
    // p: density (...)
    // c: heat conductivity (...)
    ti.powi(2) / (p * c)
}

#[cfg_attr(feature = "python", pyfunction)]
#[cfg_attr(feature = "python", pyo3(signature = (k: "float", p: "float", c: "float") -> "float"))]
pub const fn diffusivity(k: Float, p: Float, c: Float) -> Float {
    // k: conductivity (...)
    // p: density (...)
    // c: heat conductivity (...)
    k / (p * c)
}

#[cfg_attr(feature = "python", pyfunction)]
pub fn skin_depth_1(d: Float, p: Float) -> Float {
    // Depth at which the thermal wave has decayed to e^-1 of its surface
    // amplitude, and lagged it by one radian.
    //
    // d: diffusivity (m2/s)
    // p: **period** (s) -- the rotation period for a diurnal wave, the orbital
    //    one for a seasonal wave. Not the density: the comment here said
    //    "density" from the start while the formula was always the period's,
    //    which is the kind of mismatch that gets a plausible number out of a
    //    wrong argument. Pinned by `tests/test_conduction.py`.
    (d * p / crate::util::PI).sqrt()
}

#[cfg_attr(feature = "python", pyfunction)]
pub fn skin_depth_2pi(d: Float, p: Float) -> Float {
    // Depth at which the wave has decayed to e^-2pi: 2*pi skin depths, i.e. a
    // full cycle of phase lag, which is the usual choice for how deep a
    // thermophysical grid has to reach.
    //
    // d: diffusivity (m2/s)
    // p: period (s). See `skin_depth_1` -- not the density.
    (4.0 * crate::util::PI * d * p).sqrt()
}

/// One material for a whole body: its albedo and emissivity at the surface,
/// and what its ground is made of. `laws` says how its conductivity and its
/// heat capacity change with temperature, and its albedo with the Sun's angle
/// of incidence: not at all, unless set. With laws of temperature the steps
/// read the material by its `conductivity`, `density` and `heat_capacity`,
/// as they read a `Ground`.
#[derive(Clone, Default)]
pub struct Properties {
    pub albedo: Float,
    pub emissivity: Float,
    pub density: Float,
    pub heat_capacity: Float,
    pub thermal_inertia: Float,
    pub conductivity: Float,
    pub diffusivity: Float,
    pub laws: Laws,
}

impl Properties {
    pub fn new(
        albedo: Float,
        emissivity: Float,
        density: Float,
        heat_capacity: Float,
        thermal_inertia: Float,
        conductivity: Float,
        diffusivity: Float,
    ) -> Self {
        Self {
            albedo,
            emissivity,
            density,
            heat_capacity,
            thermal_inertia,
            conductivity,
            diffusivity,
            laws: Laws::NONE,
        }
    }

    /// The largest stable time step (s) of the explicit scheme for layers
    /// `dz` (m) apart, `s = 1/2` its limit: `stability_maxdt(D, dz^2, s)`,
    /// or, for a material whose `laws` change it with temperature, the step
    /// that holds at any of the `temperatures` it will meet, `(lowest,
    /// highest)` in K (`GroundView::stability_maxdt_between`).
    pub fn stability_maxdt(&self, dz: Float, s: Float, temperatures: Option<(Float, Float)>) -> anyhow::Result<Float> {
        if !(self.conductivity > 0.0 && self.density > 0.0 && self.heat_capacity > 0.0) {
            anyhow::bail!(
                "the conductivity is {}, the density {} and the heat capacity {}: compute the conductivity from the \
                 thermal inertia first, with compute_conductivity_diffusivity()",
                self.conductivity,
                self.density,
                self.heat_capacity
            );
        }
        let ground = super::core::GroundView::of(self);
        match temperatures {
            Some((lo, hi)) => ground.stability_maxdt_between(3, 1, dz, s, lo, hi),
            None => ground.stability_maxdt(3, 1, dz, s),
        }
    }

    pub fn compute_thermal_inertia(&mut self) {
        self.thermal_inertia = thermal_inertia(self.conductivity, self.density, self.heat_capacity);
    }

    pub fn compute_conductivity(&mut self) {
        self.conductivity = conductivity(self.thermal_inertia, self.density, self.heat_capacity);
    }

    pub fn compute_diffusivity(&mut self) {
        self.diffusivity = diffusivity(self.conductivity, self.density, self.heat_capacity);
    }

    pub fn compute_conductivity_diffusivity(&mut self) {
        self.compute_conductivity();
        self.compute_diffusivity();
    }
}

impl std::fmt::Debug for Properties {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Properties(albedo={}, emissivity={}, density={}, heat_capacity={}, thermal_inertia={}, conductivity={}, diffusivity={}",
            self.albedo,
            self.emissivity,
            self.density,
            self.heat_capacity,
            self.thermal_inertia,
            self.conductivity,
            self.diffusivity
        )?;
        if self.laws.radiative != 0.0 {
            write!(f, ", radiative_conductivity={}", self.laws.radiative)?;
        }
        if let Some(c) = self.laws.heat_capacity {
            write!(f, ", heat_capacity_polynomial={c:?}")?;
        }
        if self.laws.lommel_seeliger {
            write!(f, ", albedo_lommel_seeliger=True")?;
        }
        if self.laws.hapke {
            write!(f, ", albedo_hapke=True")?;
        }
        if self.laws.albedo != [0.0, 0.0] {
            write!(f, ", albedo_incidence=({}, {})", self.laws.albedo[0], self.laws.albedo[1])?;
        }
        write!(f, ")")
    }
}
