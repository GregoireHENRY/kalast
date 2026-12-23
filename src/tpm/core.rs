// Diffuse solar radiation
//
// Args:
//     view factor between the surface of the two bodies
//     radiation of the Sun on the surface of the other body
//     albedo of the surface of the other body
//
// Out:
//     heat flux (W/m2)
//
// The diffuse solar radiation contribution from all $N$ facets $i$ the other body onto the
// facet $j$ of the body is defined as,
//
// .. math::
// W_{i}=\sum_{\substack{j \\ j\neq i}}^{N}V_{ij}\frac{S_\odot A\cos\varsigma_j\left(t\right)}{r_H^2\left(t\right)}
//
// where $V_{ij}$ is the view factor describing the fraction of energy emitted from one facet
// $i$ towards the facet $j$, $S_\odot$ is [Solar Constant][SOLAR_CONSTANT], $A$ the albedo,
// $\varsigma_j$ the illumination angle of the facet $j$, and $r_H$ the heliocentric distance
// in [AU][ASTRONOMICAL_UNIT].
//
//
// Direct thermal heating
//
// Args:
//     view factor between the surface of the two bodies
//     temperature and emissivity of the surface of the other body
//
// Out:
//     heat flux (W/m2)
//
// Expression:
//     The direct thermal heating contribution from all $N$ facets $i$ of the other body onto the
//     facet $j$ of the body is defined as,
//
//     $$u_{j}=\sum_{i\cancel{=}j}^{N}V_{ij}\epsilon\sigma T_{i}^4$$
//
//     where $V_{ij}$ is the view factor describing the fraction of energy emitted from one facet
//     $i$ towards the facet $j$, $\epsilon$ the emissivity, $\sigma$ the
//     [Stefan-Boltzmann constant][STEFAN_BOLTZMANN], and $T_i$ the temperature of the facet $i$.
//
// units:
// - radiance: W/m2/sr
// - spectral radiance: W/m3/sr
// - irradiance (=flux density): W/m2
// - spectral irradiance: W/m3
//   W/m2/um = W/m3 * 1e-6
//
// Jansky: 1 W/m2/Hz = 1e26 Jy
// 1) convert spectral irradiance from W/m3 to W/m2/Hz
//    with: W/m3 * lamda^2 / speed_light = W/m2/Hz
// 2) Then can apply: W/m2/Hz * JANSKY
//
//
// kirchhoff_law:
//     Emissivity and albedo (directional-hemispherical reflectivity) are simply related.
//     Required to obtain thermal equilibrium and essential to derive Planck spectrum.
//     a = 1 - e

use std::cell::RefCell;

use anyhow::{Result, anyhow, bail};
use ndarray::{Array1, Array2, ArrayView1, ArrayView2, ArrayViewMut2, Zip, s};
#[cfg(feature = "python")]
use pyo3::prelude::*;

use super::properties::Properties;
use crate::Float;

#[cfg_attr(feature = "python", pyfunction)]
pub fn stability(d: Float, dt: Float, dx2: Float) -> Float {
    // Stability coefficient for conduction_1d, lower than 0.5 is converging.
    // Also called Fourier mesh number.
    //
    // d: diffusivity (...)
    // dt: time step (s)
    // dx2: depth step squared (m2)
    d * dt / dx2
}

#[cfg_attr(feature = "python", pyfunction)]
#[cfg_attr(feature = "python", pyo3(signature = (d, dx2, s=0.5)))]
pub fn stability_maxdt(d: Float, dx2: Float, s: Float) -> Float {
    // Find largest dt for conduction_1d to be stable considering depth step and diffusivity.
    // s is usually 0.5
    //
    // d: diffusivity (...)
    // dx2: depth step squared (m2)
    // s: stability coef
    s * dx2 / d
}

#[cfg_attr(feature = "python", pyfunction)]
pub fn conduction(t: Float, f: Float, k: Float, dx: Float) -> Float {
    // Update temperature from a flux over a distance.
    // Adiabatic is f=0.
    //
    // t: temperature (K)
    // f: heat flux (W/m2)
    // k: conductivity (...)
    // dx: distance (m)
    t + dx * f / k
}

/// The temperature (K) at which a surface radiates what it absorbs of the
/// Sun on average, `dau` AU away, its albedo `a` and emissivity `e`:
///
/// ```text
/// e sigma T^4 = S (1 - A) r / dau^2
/// ```
///
/// `r` the ratio of the area receiving sunlight to the area emitting, which
/// is the mean cosine of incidence: 1/4 over a whole sphere, the Sun
/// shared out over its every latitude; one latitude's over a spin,
/// `mean_incidence(lat, dec)`. A start for a thermophysical model's
/// temperatures, near where they settle.
pub fn effective_temperature(dau: Float, r: Float, a: Float, e: Float) -> Float {
    (crate::util::SOLAR_CONSTANT * r * (1.0 - a)
        / (e * crate::util::STEFAN_BOLTZMANN * dau.powi(2)))
    .powf(0.25)
}

/// The cosine of incidence averaged over a spin, counted while the Sun is
/// up: the mean sunlight on ground facing latitude `lat`, the Sun at
/// latitude `dec` -- both radians from the spin's equator, `dec` the
/// subsolar latitude, which is the obliquity at a solstice and 0 at an
/// equinox. Times the solar flux, the ground's mean insolation over a day:
///
/// ```text
/// <max(cos i, 0)> = (h0 sin(lat) sin(dec) + sin(h0) cos(lat) cos(dec)) / pi
/// cos(h0) = -tan(lat) tan(dec)
/// ```
///
/// `h0` the hour angle of sunset: `pi` where the Sun never sets, the polar
/// day, and 0 where it never rises, the polar night, which gets nothing.
/// `1/pi` on the equator with the Sun over it. Over a whole sphere, each
/// latitude weighed by its area, `1/4` whatever `dec`: the same sunlight,
/// shared out otherwise.
///
/// `lat` is where the ground faces, the latitude of its normal -- on a
/// sphere, where it lies. The rest of the body's shadow is not counted.
pub fn mean_incidence(lat: Float, dec: Float) -> Float {
    use crate::util::PI;
    let (s, c) = (lat.sin() * dec.sin(), lat.cos() * dec.cos());
    let h0 = if s >= c {
        PI // the polar day
    } else if -s >= c {
        0.0 // the polar night
    } else {
        (-s / c).acos()
    };
    ((h0 * s + h0.sin() * c) / PI).max(0.0)
}

/// Absorbed solar flux on a surface element.
///
/// `cosi` is clamped at zero: a facet tilted away from the Sun receives
/// nothing, it does not radiate *into* the Sun. Without the clamp a negative
/// cosine yields negative insolation, which in a thermophysical model does
/// not merely lose a term but actively drives night-side facets below their
/// radiative balance.
///
/// `math::cosine_incidence` already clamps, so callers going through it were
/// safe; anything computing a dot product directly -- a vectorised inner loop,
/// for instance -- was not. The invariant belongs here rather than in each
/// caller.
#[cfg_attr(feature = "python", pyfunction)]
pub fn radiation_sun(dau: Float, cosi: Float, a: Float) -> Float {
    // dau: distance of Sun is AU
    // cosi: cosine of incidence angle of local surface
    // a: albedo
    radiation_sun_with(crate::util::SOLAR_CONSTANT, dau, cosi, a)
}

/// `radiation_sun` for a solar constant `s` (W/m2 at 1 au) other than
/// `util::SOLAR_CONSTANT`: the solar cycle, read for a step from a
/// `SolarConstant`. The same expression, so that `s` the constant itself
/// gives the same bits.
#[inline(always)]
pub fn radiation_sun_with(s: Float, dau: Float, cosi: Float, a: Float) -> Float {
    s * (1.0 - a) * cosi.max(0.0) / dau.powi(2)
}

/// The solar constant (W/m2 at 1 au) through time, for a thermal model that
/// follows the solar cycle: the total solar irradiance rises by 1 to 2 W/m2
/// from a minimum to a maximum of the cycle, about 0.1 per cent (Dewitte &
/// Nevens 2016), which kalast leaves out unless given this. `at(epoch)`
/// gives the value for a step, to pass to `insolation_with`, `solar_bc_with`
/// or `GpuStepper::set_solar_constant`. Epochs in seconds, on the scale the
/// caller's steps use (ephemeris time past J2000 with SPICE kernels).
#[derive(Clone, Debug, PartialEq)]
pub enum SolarConstant {
    /// One value at every epoch: `util::SOLAR_CONSTANT` by default.
    Fixed(f64),
    /// A measured series, epochs ascending: read linearly between two epochs,
    /// held at the first and the last value beyond them.
    Series { epochs: Vec<f64>, values: Vec<f64> },
    /// A cycle, `mean - amplitude cos(2 pi (epoch - minimum) / period)`:
    /// `mean - amplitude` at the epoch `minimum` of a minimum, `mean +
    /// amplitude` half a `period` later.
    Cycle { mean: f64, amplitude: f64, period: f64, minimum: f64 },
}

impl Default for SolarConstant {
    fn default() -> Self {
        Self::Fixed(crate::util::SOLAR_CONSTANT as f64)
    }
}

impl SolarConstant {
    /// One value, finite and not negative.
    pub fn fixed(value: f64) -> Result<Self> {
        if !(value >= 0.0 && value.is_finite()) {
            bail!("the solar constant is {value} W/m2: it must be finite and not negative");
        }
        Ok(Self::Fixed(value))
    }

    /// A series: as many finite values, none negative, as epochs, the epochs
    /// finite and strictly ascending; one at least.
    pub fn series(epochs: Vec<f64>, values: Vec<f64>) -> Result<Self> {
        if epochs.is_empty() || epochs.len() != values.len() {
            bail!("{} epochs and {} values: as many of each, one at least", epochs.len(), values.len());
        }
        if let Some((k, v)) = values.iter().enumerate().find(|(_, v)| !(**v >= 0.0 && v.is_finite())) {
            bail!("value {k} is {v} W/m2: finite and not negative");
        }
        if let Some(k) = (0..epochs.len()).find(|&k| !epochs[k].is_finite() || (k > 0 && !(epochs[k] > epochs[k - 1]))) {
            bail!("epoch {k} is {}: the epochs must be finite and strictly ascending", epochs[k]);
        }
        Ok(Self::Series { epochs, values })
    }

    /// A cycle about `mean` by `amplitude`, half its range from minimum to
    /// maximum, of `period` (s), with a minimum at the epoch `minimum`: the
    /// mean finite and positive, the amplitude not negative and under the
    /// mean, the period positive.
    pub fn cycle(mean: f64, amplitude: f64, period: f64, minimum: f64) -> Result<Self> {
        if !(mean > 0.0 && mean.is_finite()) {
            bail!("the cycle's mean is {mean} W/m2: finite and positive");
        }
        if !(amplitude >= 0.0 && amplitude < mean) {
            bail!("the cycle's amplitude is {amplitude} W/m2: not negative, and under its mean {mean}");
        }
        if !(period > 0.0 && period.is_finite()) || !minimum.is_finite() {
            bail!("the cycle's period is {period} s and its minimum at {minimum}: a finite positive period, a finite epoch");
        }
        Ok(Self::Cycle { mean, amplitude, period, minimum })
    }

    /// The solar constant (W/m2 at 1 au) at `epoch` (s).
    pub fn at(&self, epoch: f64) -> f64 {
        match self {
            Self::Fixed(v) => *v,
            Self::Series { epochs, values } => {
                let k = epochs.partition_point(|&e| e <= epoch);
                if k == 0 {
                    values[0]
                } else if k == epochs.len() {
                    values[k - 1]
                } else {
                    let w = (epoch - epochs[k - 1]) / (epochs[k] - epochs[k - 1]);
                    values[k - 1] + w * (values[k] - values[k - 1])
                }
            }
            Self::Cycle { mean, amplitude, period, minimum } => mean - amplitude * (std::f64::consts::TAU * (epoch - minimum) / period).cos(),
        }
    }
}

/// Sunlight reflected off one surface element toward another.
///
/// `cosi` is clamped for the same reason as `radiation_sun`: an element
/// facing away from the Sun reflects nothing, and an unclamped negative would
/// have a shadowed facet *removing* energy from whatever it illuminates.
#[cfg_attr(feature = "python", pyfunction)]
pub fn radiation_sun_reflected(viewf: Float, a: Float, cosi: Float, dau: Float) -> Float {
    // viewf: view-factor of local surface
    // a: albedo
    // cosi: cosine of incidence angle of local surface
    // dau: distance of Sun is AU
    viewf * crate::util::SOLAR_CONSTANT * a * cosi.max(0.0) / dau.powi(2)
}

/// care with albedos
#[cfg_attr(feature = "python", pyfunction)]
pub fn radiation_sun_reflected_reuse(viewf: Float, f: Float, a: Float) -> Float {
    // viewf: view-factor of local surface
    // f: radiation from sun from another surface
    // a: albedo
    viewf * f * a / (1.0 - a)
}

#[cfg_attr(feature = "python", pyfunction)]
pub fn radiation_emitted(viewf: Float, t: Float, e: Float) -> Float {
    // viewf: view-factor of local surface
    // t: temperature (K)
    // e: emissivity
    viewf * crate::util::STEFAN_BOLTZMANN * e * t.powi(4)
}

#[cfg_attr(feature = "python", pyfunction)]
pub fn newton_method_fn(
    t: Float,
    f: Float,
    set3: Float,
    k: Float,
    subt1: Float,
    subt2: Float,
    twodx: Float,
) -> Float {
    f - set3 * t + k * (-3.0 * t + 4.0 * subt1 - subt2) / twodx
}

#[cfg_attr(feature = "python", pyfunction)]
pub fn newton_method_dfn(set3: Float, k: Float, twodx: Float) -> Float {
    -4.0 * set3 - 3.0 * k / twodx
}

pub fn newton_method(
    mut t: Float,
    f: Float,
    se: Float,
    k: Float,
    subt1: Float,
    subt2: Float,
    twodx: Float,
) -> Result<Float> {
    for _ in 0..crate::util::NEWTON_METHOD_MAX_ITERATION {
        let set3 = se * t.powi(3);
        let fn_ = newton_method_fn(t, f, set3, k, subt1, subt2, twodx);
        let dfn = newton_method_dfn(set3, k, twodx);
        let delta = -fn_ / dfn;
        t += delta;
        if delta.abs() < crate::util::NEWTON_METHOD_THRESHOLD {
            return Ok(t);
        }
    }
    Err(anyhow!("Newton method reached maximum iteration"))
}

pub fn conduction_1d(
    t: ArrayView1<'_, Float>,
    d: ArrayView1<'_, Float>,
    dtpdx2: ArrayView1<'_, Float>,
) -> Array1<Float> {
    let t_mid = t.slice(s![1..-1]);
    &t_mid + &d.slice(s![1..-1]) * &dtpdx2 * (&t.slice(s![..-2]) - 2.0 * &t_mid + &t.slice(s![2..]))
}

/// Explicit conduction step on a grid with variable spacing.
///
/// `conduction_1d` uses the equal-spacing second difference, which is only
/// second-order when every layer has the same thickness. A geometric grid --
/// the practical way to reach the seasonal skin depth without thousands of
/// nodes -- breaks that assumption badly: validated against the analytical
/// damped wave it errs by ~12 K where the uniform stencil on a uniform grid
/// errs by 0.3 K.
///
/// This applies the variable-spacing form
///
/// ```text
/// d2T/dz2 ~ 2/(h- + h+) * [ (T+ - T)/h+ - (T - T-)/h- ]
/// ```
///
/// with the two coefficients precomputed per interior node, mirroring how
/// `conduction_1d` takes `dt/dx^2`:
///
/// ```text
/// coef_lo = 2 dt / (h- (h- + h+))      coef_hi = 2 dt / (h+ (h- + h+))
/// ```
///
/// For equal spacing both collapse to `dt/h^2` and this reduces exactly to
/// `conduction_1d`.
pub fn conduction_1d_nonuniform(
    t: ArrayView1<'_, Float>,
    d: ArrayView1<'_, Float>,
    coef_lo: ArrayView1<'_, Float>,
    coef_hi: ArrayView1<'_, Float>,
) -> Array1<Float> {
    let t_lo = t.slice(s![..-2]);
    let t_mid = t.slice(s![1..-1]);
    let t_hi = t.slice(s![2..]);

    &t_mid
        + &d.slice(s![1..-1])
            * (&coef_lo * (&t_lo - &t_mid) + &coef_hi * (&t_hi - &t_mid))
}

/// Temperatures for a whole body: a column of `layers` under each of
/// `facets`, all at `t` (K), for `solar_bc`, `bottom_adiabatic` and
/// `heat_conduction` to step.
///
/// `(layers, facets)`: row 0 is the surface and the last row the bottom;
/// column `i` is the ground under facet `i`. A layer is then one contiguous
/// row across the body -- the surface colours a mesh as it is, and each step
/// below is a sweep over whole rows. The layers are equal, `dz` apart: row
/// `j` at depth `j dz`, as the three steps take them.
pub fn columns(layers: usize, facets: usize, t: Float) -> Array2<Float> {
    Array2::from_elem((layers, facets), t)
}

/// What the thermal steps read a body's properties from: one `Properties`
/// for every facet and every layer, or a `Ground` giving them facet by facet
/// and layer by layer. Either converts: `&prop`, `&ground`, `ground.view()`.
#[derive(Clone, Copy)]
pub enum Thermal<'a> {
    Body(&'a Properties),
    Ground(GroundView<'a>),
}

impl<'a> From<&'a Properties> for Thermal<'a> {
    /// One material: as it is, or, where its `laws` change it with
    /// temperature, as the ground of one material that it then is, read by
    /// its conductivity, its density and its heat capacity.
    fn from(p: &'a Properties) -> Self {
        if p.laws.is_constant() || !(p.conductivity > 0.0) {
            Self::Body(p)
        } else {
            Self::Ground(GroundView::of(p))
        }
    }
}

impl Thermal<'_> {
    /// The laws its properties follow.
    pub fn laws(&self) -> Laws {
        match self {
            Self::Body(p) => p.laws,
            Self::Ground(g) => g.laws,
        }
    }
}

impl<'a> From<&'a Ground> for Thermal<'a> {
    fn from(g: &'a Ground) -> Self {
        Self::Ground(g.view())
    }
}

impl<'a> From<GroundView<'a>> for Thermal<'a> {
    fn from(g: GroundView<'a>) -> Self {
        Self::Ground(g)
    }
}

/// How a ground's conductivity and heat capacity change with temperature.
///
/// The conduction of a regolith has a part that radiation between the grains
/// carries, which grows as `T^3` (Mitchell & de Pater 1994):
///
/// ```text
/// k(T) = k_c (1 + chi (T / 350)^3)
/// ```
///
/// with `k_c` the ground's `conductivity`, layer by layer, and `chi` the
/// `radiative` parameter here: 2.7 for the Moon (Hayne et al. 2017), 0 for a
/// conductivity that does not change. The heat capacity is a polynomial of
/// the temperature, in place of the ground's `heat_capacity`:
///
/// ```text
/// c(T) = a[0] + a[1] T + a[2] T^2 + a[3] T^3 + a[4] T^4        (J/kg/K)
/// ```
///
/// Each step reads both at the temperatures of the step before. Within a
/// step the conductivity at a boundary between two layers is the harmonic
/// mean of the two layers', each at its own temperature.
///
/// The albedo of a regolith grows with the Sun's angle of incidence `i`
/// (Keihm 1984; Vasavada et al. 2012; Hayne et al. 2017, equation A8):
///
/// ```text
/// A(i) = A0 + a (i / 45 deg)^3 + b (i / 90 deg)^8
/// ```
///
/// with `A0` the albedo at normal incidence, the ground's `albedo`, and
/// `[a, b]` the `albedo` here: 0.06 and 0.25 for the Moon. It is read where
/// the direct sunlight is computed from the Sun's direction: `solar_bc`,
/// `insolation`, and `step_sun` and `insolate` on the GPU. What facets send
/// to one another (`exchange`) and the craters of a rough surface take the
/// albedo at normal incidence.
///
/// Or, with `lommel_seeliger`, the share of the sunlight that a surface
/// scattering by the Lommel-Seeliger law sends back to the sky, its
/// directional-hemispherical reflectance, kept to `A0` at normal incidence
/// (the law of Senshu et al. 2022 for Ryugu):
///
/// ```text
/// I / J = w / (4 pi) cos i / (cos i + cos e)
/// A(i) = (w / 2) (1 - mu ln(1 + 1 / mu)) = A0 (1 - mu ln(1 + 1 / mu)) / (1 - ln 2),   mu = cos i
/// ```
///
/// which is `w = 2 A0 / (1 - ln 2)`, and `A0 / (1 - ln 2)`, 3.26 `A0`, at
/// grazing incidence. It takes the place of `[a, b]`.
///
/// Or, with `hapke`, the same share for a surface of isotropic scatterers in
/// Hapke's model, with his approximation of the H-function, `H(x) = (1 +
/// 2 x) / (1 + 2 gamma x)`, `gamma = sqrt(1 - w)` (Hapke 2012, *Theory of
/// Reflectance and Emittance Spectroscopy*, 2nd edn), kept to `A0` at
/// normal incidence:
///
/// ```text
/// r_h(mu) = 1 - gamma H(mu) = (1 - gamma) / (1 + 2 gamma mu)
/// gamma = (1 - A0) / (1 + 2 A0),   A(i) = A0 (1 + 2 gamma) / (1 + 2 gamma mu),   mu = cos i
/// ```
///
/// which is `w = 1 - gamma^2`, and `A0 (1 + 2 gamma) = 1 - gamma` at
/// grazing incidence: 2.5 `A0` for `A0 = 0.1`, 2.75 `A0` for 0.045. It
/// takes the place of `[a, b]` as well, and is not on with
/// `lommel_seeliger` (`set_hapke`, `set_lommel_seeliger`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Laws {
    /// `chi`: the radiative share of the conduction at 350 K. 0 for none.
    pub radiative: Float,
    /// The coefficients of `c(T)`, from the constant up. `None` for the
    /// ground's own `heat_capacity`.
    pub heat_capacity: Option<[Float; 5]>,
    /// `[a, b]` of the albedo's growth with the angle of incidence. `[0,
    /// 0]` for an albedo that does not change.
    pub albedo: [Float; 2],
    /// The albedo's growth with the angle of incidence by the
    /// Lommel-Seeliger law instead of `albedo`'s.
    pub lommel_seeliger: bool,
    /// The albedo's growth with the angle of incidence by Hapke's
    /// directional-hemispherical reflectance instead of `albedo`'s. Not
    /// with `lommel_seeliger`, which wins if both are set.
    pub hapke: bool,
}

impl Laws {
    /// The lunar regolith of Hayne et al. (2017, table A1): `chi` 2.7, and
    /// the heat capacity fitted to the lunar samples.
    pub const MOON: Laws = Laws {
        radiative: 2.7,
        heat_capacity: Some([-3.6125, 2.7431, 2.3616e-3, -1.2340e-5, 8.9093e-9]),
        albedo: [0.0, 0.0],
        lommel_seeliger: false,
        hapke: false,
    };

    /// Nothing changes: the default.
    pub const NONE: Laws = Laws { radiative: 0.0, heat_capacity: None, albedo: [0.0, 0.0], lommel_seeliger: false, hapke: false };

    /// `[a, b]` of the Moon's albedo with the angle of incidence (Hayne et
    /// al. 2017, table A1), for `albedo`: not in `MOON`, which is the
    /// regolith's conduction alone.
    pub const MOON_ALBEDO: [Float; 2] = [0.06, 0.25];

    /// The temperature (K) at which `radiative` is the radiative share.
    pub const REFERENCE: Float = 350.0;

    /// Whether nothing changes with temperature: the conductivity and the
    /// heat capacity, which is what a conduction step asks. The albedo's law
    /// is not one of temperature.
    pub fn is_constant(&self) -> bool {
        self.radiative == 0.0 && self.heat_capacity.is_none()
    }

    /// The albedo at the cosine of incidence `cosi`, from the albedo at
    /// normal incidence `a0`: `a0` itself without a law, to the bit.
    #[inline(always)]
    pub fn albedo_at(&self, a0: Float, cosi: Float) -> Float {
        if self.lommel_seeliger {
            return (a0 * Self::lommel_seeliger_shape(cosi)).min(1.0);
        }
        if self.hapke {
            return Self::hapke_albedo(a0, cosi).min(1.0);
        }
        if self.albedo == [0.0, 0.0] {
            return a0;
        }
        let i = cosi.clamp(0.0, 1.0).acos();
        let (x, y) = (i / crate::consts::FRAC_PI_4, i / crate::consts::FRAC_PI_2);
        let y4 = (y * y) * (y * y);
        (a0 + self.albedo[0] * x * x * x + self.albedo[1] * y4 * y4).min(1.0)
    }

    /// `A0 (1 + 2 gamma) / (1 + 2 gamma mu)`, `gamma = (1 - A0) / (1 + 2
    /// A0)`: Hapke's directional-hemispherical reflectance of isotropic
    /// scatterers at `mu = cos i`, kept to `a0` at normal incidence. `1 -
    /// gamma` at grazing; `a0` 0 and 1 stay 0 and 1.
    #[inline(always)]
    pub fn hapke_albedo(a0: Float, cosi: Float) -> Float {
        let mu = cosi.clamp(0.0, 1.0);
        let gamma = (1.0 - a0) / (1.0 + 2.0 * a0);
        a0 * (1.0 + 2.0 * gamma) / (1.0 + 2.0 * gamma * mu)
    }

    /// `lommel_seeliger` from a script: refused on while `hapke` is.
    pub fn set_lommel_seeliger(&mut self, on: bool) -> Result<()> {
        if on && self.hapke {
            bail!("the albedo follows Hapke's law already: switch albedo_hapke off before albedo_lommel_seeliger on");
        }
        self.lommel_seeliger = on;
        Ok(())
    }

    /// `hapke` from a script: refused on while `lommel_seeliger` is.
    pub fn set_hapke(&mut self, on: bool) -> Result<()> {
        if on && self.lommel_seeliger {
            bail!("the albedo follows the Lommel-Seeliger law already: switch albedo_lommel_seeliger off before albedo_hapke on");
        }
        self.hapke = on;
        Ok(())
    }

    /// `(1 - mu ln(1 + 1 / mu)) / (1 - ln 2)`: the Lommel-Seeliger law's
    /// directional-hemispherical reflectance at `mu = cos i` over its value
    /// at normal incidence. 1 at normal incidence, `1 / (1 - ln 2)` at
    /// grazing.
    #[inline(always)]
    pub fn lommel_seeliger_shape(cosi: Float) -> Float {
        let mu = cosi.clamp(0.0, 1.0);
        let r = if mu > 0.0 { 1.0 - mu * (1.0 + 1.0 / mu).ln() } else { 1.0 };
        r / (1.0 - crate::consts::LN_2)
    }

    /// `radiative` from a script: finite and not negative.
    pub fn set_radiative(&mut self, chi: Float) -> Result<()> {
        if !(chi >= 0.0 && chi.is_finite()) {
            bail!("radiative_conductivity is {chi}: it must be finite and not negative");
        }
        self.radiative = chi;
        Ok(())
    }

    /// `heat_capacity` from a script: up to five finite coefficients, from
    /// the constant up, or none.
    pub fn set_heat_capacity(&mut self, a: Option<&[Float]>) -> Result<()> {
        self.heat_capacity = match a {
            None => None,
            Some(a) if (1..=5).contains(&a.len()) && a.iter().all(|x| x.is_finite()) => {
                let mut full = [0.0; 5];
                full[..a.len()].copy_from_slice(a);
                Some(full)
            }
            Some(a) => bail!("heat_capacity_polynomial takes 1 to 5 finite coefficients, from the constant up: got {}", a.len()),
        };
        Ok(())
    }

    /// `albedo` from a script: `[a, b]`, finite and not negative, or none.
    pub fn set_albedo(&mut self, ab: Option<[Float; 2]>) -> Result<()> {
        let ab = ab.unwrap_or([0.0, 0.0]);
        if !ab.iter().all(|v| v.is_finite() && *v >= 0.0) {
            bail!("albedo_incidence is {ab:?}: two numbers, finite and not negative, or None");
        }
        self.albedo = ab;
        Ok(())
    }

    /// `k(T) / k_c`.
    #[inline(always)]
    pub fn conductivity(&self, t: Float) -> Float {
        let x = t / Self::REFERENCE;
        1.0 + self.radiative * x * x * x
    }

    /// The slope of `k(T) / k_c` with temperature (1/K).
    #[inline(always)]
    pub fn conductivity_slope(&self, t: Float) -> Float {
        let x = t / Self::REFERENCE;
        3.0 * self.radiative * x * x / Self::REFERENCE
    }

    /// `c(T)` (J/kg/K): the polynomial, or `constant` without one.
    #[inline(always)]
    pub fn heat_capacity(&self, t: Float, constant: Float) -> Float {
        match self.heat_capacity {
            Some(a) => a[0] + t * (a[1] + t * (a[2] + t * (a[3] + t * a[4]))),
            None => constant,
        }
    }

    /// The largest `k(T) / k_c` and the smallest `c(T) / constant` between
    /// two temperatures: what bounds a stable step.
    fn extremes(&self, t_min: Float, t_max: Float, constant: Float) -> (Float, Float) {
        const SAMPLES: usize = 64;
        let (mut k, mut c) = (0.0 as Float, Float::INFINITY);
        for i in 0..=SAMPLES {
            let t = t_min + (t_max - t_min) * i as Float / SAMPLES as Float;
            k = k.max(self.conductivity(t));
            c = c.min(self.heat_capacity(t, constant));
        }
        (k, c)
    }
}

/// How far Newton's method takes a surface balance: until a correction is
/// under `threshold` (K), in `iterations` at most. One iteration is the
/// balance linearised about the temperature of the step before, which the
/// semi-implicit schemes use (Schorghofer & Khatiwala 2024).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Newton {
    pub threshold: Float,
    pub iterations: usize,
}

impl Default for Newton {
    fn default() -> Self {
        Self { threshold: crate::util::NEWTON_METHOD_THRESHOLD, iterations: crate::util::NEWTON_METHOD_MAX_ITERATION }
    }
}

/// Newton's method on a surface balance in its general form,
///
/// ```text
/// f  -  se x^4  +  kq phi(x) (a x + b)  =  0
/// ```
///
/// `kq` the surface's conductivity over twice the layer thickness, `phi` the
/// conductivity's law, and `a x + b` the one-sided difference `-3 x + 4 T1 -
/// T2` with the layers under it written from `x`: `a = -3`, `b = 4 T1 - T2`
/// when they stand as they are, other values when they are solved with it.
#[allow(clippy::too_many_arguments)]
pub(super) fn newton_balance(mut x: Float, f: Float, se: Float, kq: Float, laws: &Laws, a: Float, b: Float, newton: Newton) -> Result<Float> {
    for _ in 0..newton.iterations.max(1) {
        let phi = laws.conductivity(x);
        let lin = a * x + b;
        let set3 = se * x * x * x;
        let r = f - set3 * x + kq * phi * lin;
        let dr = -4.0 * set3 + kq * (laws.conductivity_slope(x) * lin + phi * a);
        let delta = -r / dr;
        x += delta;
        // Under the threshold, or under the spacing of the temperature's own
        // float: a threshold below it (1e-5 K near 393 K in single precision,
        // where a temperature is known to 3e-5 K) could never be met, and
        // the iterations ran out between two neighbouring floats.
        if delta.abs() < newton.threshold || delta.abs() <= Float::EPSILON * x.abs() || (newton.iterations <= 1 && x.is_finite()) {
            return Ok(x);
        }
    }
    Err(anyhow!("Newton method reached maximum iteration"))
}

/// A body's thermal properties facet by facet and layer by layer, where one
/// `Properties` for the whole body is not enough: a darker patch, bare rock
/// under a crater, a fluffy layer over a denser one.
///
/// At the surface, per facet: `albedo` and `emissivity`, `(facets,)`. Below
/// it, per layer and facet, as the temperatures are laid out:
/// `conductivity`, `density` and `heat_capacity`, `(layers, facets)`. Any of
/// them may be of a shape that broadcasts to its own instead, as numpy
/// broadcasts: `(1,)` or `(1, 1)` one value for the body, `(1, facets)` the
/// same all the way down each column, `(layers, 1)` the same across the body
/// at each depth -- a property that does not vary costs a value, a row or a
/// column rather than the whole array.
///
/// `laws` says how the conductivity and the heat capacity change with
/// temperature: not at all, unless set.
///
/// It carries what its conduction steps leave over, `Remainder`, for each
/// temperature array it steps.
#[derive(Clone, Debug)]
pub struct Ground {
    pub albedo: Array1<Float>,
    pub emissivity: Array1<Float>,
    pub conductivity: Array2<Float>,
    pub density: Array2<Float>,
    pub heat_capacity: Array2<Float>,
    pub laws: Laws,
    layers: usize,
    facets: usize,
    remainder: RefCell<Remainder>,
}

/// What a `Ground` carries from one conduction step to the next: the part of
/// each node's step too small for the float holding its temperature, which
/// would otherwise be rounded away -- Kahan's compensated sum.
///
/// A thick layer of a graded column steps by millionths of a kelvin once the
/// column is near where it settles, under half the spacing of float32 at
/// 233 K (7.6e-6 K): every one of those steps was dropped, and the logo's
/// columns froze a few kelvin off their mean below 5 m
/// (`notes/2026-10-05_tpm_logo_convergence/`). Carried, the steps add up
/// as they would in float64, for a second float a node.
///
/// Only the layers that need it carry theirs (`CARRY_BELOW`): a column of
/// equal layers costs nothing more.
///
/// Kept for each temperature array, by the address of its values: a few at
/// once, for one `Ground` stepping several bodies' temperatures, the one
/// stepped longest ago dropped past `SLOTS`. An array not seen before, or
/// seen at another shape, starts from nothing.
#[derive(Clone, Debug, Default)]
pub struct Remainder {
    slots: Vec<Carried>,
}

/// One temperature array's remainders, and each layer's smallest step
/// against the differences around a node, measured every `MEASURE_EVERY`
/// steps: which layers carry theirs.
#[derive(Clone, Debug)]
struct Carried {
    key: usize,
    values: Array2<Float>,
    least: Vec<Float>,
    /// Each layer's largest step over its coldest temperature, as last
    /// measured: under `CARRY_UNDER` the layer carries, whatever its share.
    fast: Vec<Float>,
    steps: u32,
}

impl Remainder {
    const SLOTS: usize = 4;

    /// The remainders of the temperatures `t`, laid out as they are.
    fn of(&mut self, t: &ArrayViewMut2<'_, Float>) -> &mut Carried {
        let (key, dim) = (t.as_ptr() as usize, t.dim());
        let kept = self.slots.iter().position(|c| c.key == key).map(|i| self.slots.remove(i));
        let carried = match kept {
            Some(c) if c.values.dim() == dim => c,
            _ => {
                if self.slots.len() >= Self::SLOTS {
                    self.slots.remove(0);
                }
                // Every layer carries until its own step is known.
                Carried { key, values: Array2::zeros(dim), least: vec![0.0; dim.0], fast: vec![0.0; dim.0], steps: 0 }
            }
        };
        self.slots.push(carried);
        self.slots.last_mut().expect("just pushed")
    }
}

/// A layer whose step is under this share of the differences around a node
/// carries its remainder: there a step falls under the spacing of its float
/// while the column is still far from settled -- a graded column's thick
/// layers, at millionths of a share. Over it -- every layer of equal ones
/// stepped near the stable limit, where the share is near 1 -- a float drops
/// only differences under 3e-4 K, and the remainder is not read.
const CARRY_BELOW: Float = 1.0 / 16.0;

/// A layer whose largest step is under this share of its temperatures
/// carries its remainder too, whatever its share of the differences: there
/// a step is a few spacings of its float, or under one. Layers much thinner
/// than the problem asks for are so, equal ones stepped at their limit
/// among them: a smooth profile far from settled crosses each in steps of a
/// millionth of a kelvin, every one of them rounded away, and it stood
/// still (a slab of 1000 layers of 0.1 mm was 2.5 K from its solution after
/// 40 h). 128 spacings: above, a step loses under a hundredth of itself.
const CARRY_UNDER: Float = 128.0 * Float::EPSILON;

/// How often each layer's smallest step is measured again, in steps: a
/// conductivity or a `dt` changed between them is followed within as many.
/// Measured at every step, the extra comparison a node cost a tenth of the
/// step on equal layers.
const MEASURE_EVERY: u32 = 64;

/// `step_layer` for one choice of carrying and measuring.
type LayerStep = fn(
    &mut [Float],
    &[Float],
    &mut [Float],
    &mut [Float],
    (&[Float], &[Float], &[Float], &[Float]),
    &mut [Float],
    Float,
) -> (Float, Float, Float, Float, Float);

/// Facets a share of the explicit scheme holds at least, when its columns are stepped on threads: a node of it
/// costs a few times less than one of an implicit step, and a `Ground`'s shares meet at every layer.
pub(super) const EXPLICIT_SHARE_FACETS: usize = 8192;

/// `v` cut into the shares `bounds` gives, in order; an empty `v` (an array a case does not use) into empty pieces.
fn cut<'a>(mut v: &'a mut [Float], bounds: &[usize]) -> Vec<&'a mut [Float]> {
    let count = bounds.len().saturating_sub(1);
    if v.is_empty() {
        return (0..count).map(|_| <&mut [Float]>::default()).collect();
    }
    let mut out = Vec::with_capacity(count);
    for w in bounds.windows(2) {
        let (here, after) = std::mem::take(&mut v).split_at_mut(w[1] - w[0]);
        out.push(here);
        v = after;
    }
    out
}

impl Ground {
    /// Every facet and layer as `prop` has them, in full arrays to be changed
    /// where they differ. Its conductivity has to have been computed from
    /// the thermal inertia (`compute_conductivity_diffusivity`).
    pub fn new(prop: &Properties, layers: usize, facets: usize) -> Result<Self> {
        if !(prop.conductivity > 0.0) {
            bail!(
                "the conductivity is {}: compute it from the thermal inertia first, \
                 with compute_conductivity_diffusivity()",
                prop.conductivity
            );
        }
        Ok(Self {
            albedo: Array1::from_elem(facets, prop.albedo),
            emissivity: Array1::from_elem(facets, prop.emissivity),
            conductivity: Array2::from_elem((layers, facets), prop.conductivity),
            density: Array2::from_elem((layers, facets), prop.density),
            heat_capacity: Array2::from_elem((layers, facets), prop.heat_capacity),
            laws: prop.laws,
            layers,
            facets,
            remainder: RefCell::default(),
        })
    }

    /// A column graded with depth: the first three layers `dz` thick -- the
    /// surface's gradient reads them -- then each `ratio` times the one
    /// above, down past `depth` (m). Thin where a day's wave is, thick where
    /// only a year's reaches: 36 layers from 8 mm to 20 m at `ratio` 1.2,
    /// where layers all 8 mm would take 2,500.
    ///
    /// Still a `Ground` of layers `dz` apart, as `solar_bc` and
    /// `heat_conduction` take one: each layer's width `w` is carried by its
    /// properties -- the conductivity times `dz / w`, the density times
    /// `w / dz` -- which is the conservative scheme on the graded cells
    /// exactly,
    ///
    /// ```text
    /// rho c w_i dT_i/dt = k (T_{i+1} - T_i) / d_{i+1/2} - k (T_i - T_{i-1}) / d_{i-1/2}
    /// ```
    ///
    /// `d` the distance between two layers' middles, the mean of their
    /// widths: the harmonic mean of `k dz / w` over two layers is `k dz / d`.
    /// Its stable step is the thinnest layers', `stability_maxdt(dz)`.
    /// Returns it with the widths (m), top down.
    pub fn graded(prop: &Properties, facets: usize, dz: Float, depth: Float, ratio: Float) -> Result<(Self, Vec<Float>)> {
        Self::graded_with(prop, facets, dz, depth, ratio, None, None)
    }

    /// The widths (m) of a graded column's layers, top down: three of `dz`,
    /// then each `ratio` times the one above, down past `depth`.
    pub fn graded_widths(dz: Float, depth: Float, ratio: Float) -> Result<Vec<Float>> {
        if !(dz > 0.0 && ratio >= 1.0 && depth >= 3.0 * dz && depth.is_finite()) {
            bail!(
                "a graded column wants dz > 0, ratio >= 1 and depth >= 3 dz: not dz = {dz} m, \
                 ratio = {ratio}, depth = {depth} m"
            );
        }
        let mut widths = vec![dz; 3];
        while widths.iter().sum::<Float>() < depth {
            widths.push(widths[widths.len() - 1] * ratio);
        }
        Ok(widths)
    }

    /// The depths (m) of a graded column's layers, top down: the surface
    /// at 0, then each layer the distance `d` under the one above, the mean
    /// of the two widths. Where a material that changes with depth is to be
    /// read for `graded_with`.
    pub fn graded_depths(dz: Float, depth: Float, ratio: Float) -> Result<Vec<Float>> {
        let widths = Self::graded_widths(dz, depth, ratio)?;
        let mut z = vec![0.0; widths.len()];
        for i in 1..widths.len() {
            z[i] = z[i - 1] + 0.5 * (widths[i - 1] + widths[i]);
        }
        Ok(z)
    }

    /// `graded` for a material that changes with depth: `conductivity`
    /// (W/m/K) and `density` (kg/m3) one a layer, the material's own at each
    /// layer's depth (`graded_depths`), in place of `prop`'s; either may be
    /// left out. The widths are put into them here. The lunar regolith is
    /// such a ground: denser and more conductive with depth (Hayne et al.
    /// 2017).
    pub fn graded_with(
        prop: &Properties,
        facets: usize,
        dz: Float,
        depth: Float,
        ratio: Float,
        conductivity: Option<&[Float]>,
        density: Option<&[Float]>,
    ) -> Result<(Self, Vec<Float>)> {
        let widths = Self::graded_widths(dz, depth, ratio)?;
        let layers = widths.len();
        for (name, given) in [("conductivity", conductivity), ("density", density)] {
            if let Some(v) = given {
                if v.len() != layers {
                    bail!("{} values of {name} for the {layers} layers of this graded column: one a layer, at graded_depths", v.len());
                }
                if let Some((i, x)) = v.iter().enumerate().find(|(_, x)| !(**x > 0.0 && x.is_finite())) {
                    bail!("the {name} of layer {i} is {x}: it must be positive");
                }
            }
        }
        let mut ground = Self::new(prop, layers, facets)?;
        ground.conductivity = Array2::from_shape_fn((layers, 1), |(i, _)| conductivity.map_or(prop.conductivity, |k| k[i]) * dz / widths[i]);
        ground.density = Array2::from_shape_fn((layers, 1), |(i, _)| density.map_or(prop.density, |r| r[i]) * widths[i] / dz);
        ground.heat_capacity = Array2::from_elem((1, 1), prop.heat_capacity);
        Ok((ground, widths))
    }

    /// `(layers, facets)`: the temperatures' shape, which every array
    /// broadcasts to.
    pub fn dim(&self) -> (usize, usize) {
        (self.layers, self.facets)
    }

    /// A `Ground` from its arrays, each of its own shape or one that
    /// broadcasts to `(layers, facets)`, with nothing carried over yet.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_parts(
        albedo: Array1<Float>,
        emissivity: Array1<Float>,
        conductivity: Array2<Float>,
        density: Array2<Float>,
        heat_capacity: Array2<Float>,
        laws: Laws,
        layers: usize,
        facets: usize,
    ) -> Result<Self> {
        let ground = Self { albedo, emissivity, conductivity, density, heat_capacity, laws, layers, facets, remainder: RefCell::default() };
        ground.view().check(layers, facets)?;
        Ok(ground)
    }

    pub fn view(&self) -> GroundView<'_> {
        GroundView {
            albedo: self.albedo.view(),
            emissivity: self.emissivity.view(),
            conductivity: self.conductivity.view(),
            density: self.density.view(),
            heat_capacity: self.heat_capacity.view(),
            laws: self.laws,
            remainder: Some(&self.remainder),
        }
    }

    /// The largest stable time step (s) for layers `dz` (m) apart:
    /// `GroundView::stability_maxdt`.
    pub fn stability_maxdt(&self, dz: Float, s: Float) -> Result<Float> {
        self.view().stability_maxdt(self.layers, self.facets, dz, s)
    }

    /// The same for a ground whose `laws` change it with temperature, over
    /// the temperatures it will meet: `GroundView::stability_maxdt_between`.
    pub fn stability_maxdt_between(&self, dz: Float, s: Float, t_min: Float, t_max: Float) -> Result<Float> {
        self.view().stability_maxdt_between(self.layers, self.facets, dz, s, t_min, t_max)
    }
}

/// A `Ground` borrowed: what the steps read, whether it lives in Rust or in
/// the numpy arrays a script edits.
#[derive(Clone, Copy)]
pub struct GroundView<'a> {
    pub albedo: ArrayView1<'a, Float>,
    pub emissivity: ArrayView1<'a, Float>,
    pub conductivity: ArrayView2<'a, Float>,
    pub density: ArrayView2<'a, Float>,
    pub heat_capacity: ArrayView2<'a, Float>,
    /// How the conductivity and the heat capacity change with temperature.
    pub laws: Laws,
    /// Where the conduction carries what its steps leave over: the
    /// `Ground`'s own. Without one, nothing is carried past a step.
    pub remainder: Option<&'a RefCell<Remainder>>,
}

impl<'a> GroundView<'a> {
    /// One material as a ground: each of its properties one value for every
    /// facet and every layer, and its laws. Nothing is carried from a step
    /// to the next, as for the material itself.
    pub fn of(prop: &'a Properties) -> Self {
        let one = |v: &'a Float| ArrayView2::from_shape((1, 1), std::slice::from_ref(v)).expect("one value");
        Self {
            albedo: ArrayView1::from(std::slice::from_ref(&prop.albedo)),
            emissivity: ArrayView1::from(std::slice::from_ref(&prop.emissivity)),
            conductivity: one(&prop.conductivity),
            density: one(&prop.density),
            heat_capacity: one(&prop.heat_capacity),
            laws: prop.laws,
            remainder: None,
        }
    }

    /// Each array against `(layers, facets)`: its own shape, or one that
    /// broadcasts to it.
    pub fn check(&self, layers: usize, facets: usize) -> Result<()> {
        for (name, a) in [("albedo", &self.albedo), ("emissivity", &self.emissivity)] {
            if a.len() != facets && a.len() != 1 {
                bail!("{name} has {} values for {facets} facets: one a facet, or one for all", a.len());
            }
        }
        for (name, a) in [
            ("conductivity", &self.conductivity),
            ("density", &self.density),
            ("heat_capacity", &self.heat_capacity),
        ] {
            let (r, c) = a.dim();
            if !((r == layers || r == 1) && (c == facets || c == 1)) {
                bail!(
                    "{name} is ({r}, {c}), which does not broadcast to ({layers}, {facets}), \
                     layers by facets: (layers, facets), (1, facets), (layers, 1) or (1, 1)"
                );
            }
        }
        Ok(())
    }

    /// Layer `i` of a per-node array: its row, one value or one a facet --
    /// broadcast where it is read (`Zip::and_broadcast`).
    pub(super) fn layer<'b>(a: &'b ArrayView2<'a, Float>, i: usize) -> ArrayView1<'b, Float> {
        a.row(if a.nrows() == 1 { 0 } else { i })
    }

    /// The largest stable time step (s) for layers `dz` (m) apart. The
    /// explicit step is stable while, at every interior node,
    ///
    /// ```text
    /// dt (k_{i-1/2} + k_{i+1/2}) / (rho c_i dz^2)  <=  2 s
    /// ```
    ///
    /// -- `s = 1/2` its limit -- with `k` at a boundary between layers the
    /// harmonic mean of the two. For one material this is
    /// `stability_maxdt(D, dz^2, s)`.
    ///
    /// The properties as they are given: with `laws` that change them with
    /// temperature, `stability_maxdt_between`.
    pub fn stability_maxdt(&self, layers: usize, facets: usize, dz: Float, s: Float) -> Result<Float> {
        self.stability_scaled(layers, facets, dz, s, 1.0, None)
    }

    /// The largest stable time step (s) of a ground whose `laws` change it
    /// with temperature, for any temperatures between `t_min` and `t_max`
    /// (K): `stability_maxdt` with the largest conductivity and the smallest
    /// heat capacity that the laws give between the two. On the safe side:
    /// the two are not reached at one temperature.
    pub fn stability_maxdt_between(&self, layers: usize, facets: usize, dz: Float, s: Float, t_min: Float, t_max: Float) -> Result<Float> {
        if !(t_min > 0.0 && t_max >= t_min && t_max.is_finite()) {
            bail!("temperatures from {t_min} K to {t_max} K: they must be positive, the first the lower");
        }
        // The capacity's ratio is found against 1, so `c_least` is c(T) itself.
        let (k_most, c_least) = self.laws.extremes(t_min, t_max, 1.0);
        let c_least = self.laws.heat_capacity.map(|_| c_least);
        if c_least.is_some_and(|c| !(c > 0.0)) {
            bail!("the heat capacity's polynomial is not positive everywhere from {t_min} K to {t_max} K");
        }
        self.stability_scaled(layers, facets, dz, s, k_most, c_least)
    }

    /// `stability_maxdt` with every conductivity times `k_scale` and, where
    /// given, every heat capacity `c_fixed`.
    fn stability_scaled(&self, layers: usize, facets: usize, dz: Float, s: Float, k_scale: Float, c_fixed: Option<Float>) -> Result<Float> {
        self.check(layers, facets)?;
        let row = |a: &ArrayView2<'_, Float>, i: usize| -> Vec<Float> {
            let r = GroundView::layer(a, i);
            if r.len() == 1 { vec![r[0]; facets] } else { r.to_vec() }
        };
        let mut best = Float::INFINITY;
        let (mut k_up, mut k_here) = (row(&self.conductivity, 0), row(&self.conductivity, 1));
        for i in 1..layers.saturating_sub(1) {
            let k_next = row(&self.conductivity, i + 1);
            let (rho, c) = (row(&self.density, i), row(&self.heat_capacity, i));
            {
                let (k_up, k_here, k_next, rho, c) =
                    (&k_up[..facets], &k_here[..facets], &k_next[..facets], &rho[..facets], &c[..facets]);
                for f in 0..facets {
                    let flow = k_scale * (harmonic(k_up[f], k_here[f]) + harmonic(k_here[f], k_next[f]));
                    // No conduction, no limit: an infinite step, which `min`
                    // passes over.
                    best = best.min(2.0 * s * rho[f] * c_fixed.unwrap_or(c[f]) * dz * dz / flow);
                }
            }
            k_up = std::mem::replace(&mut k_here, k_next);
        }
        Ok(best)
    }
}

/// The conductivity at the boundary between two layers: the harmonic mean,
/// which is what the two in series conduct, half a layer of each -- `0` where
/// either does not conduct.
#[inline(always)]
pub(super) fn harmonic(a: Float, b: Float) -> Float {
    2.0 * a * b / (a + b).max(Float::MIN_POSITIVE)
}

/// The solar boundary condition, every facet at once: each surface
/// temperature solved for the balance of the sunlight it absorbs, what it
/// radiates, and what it conducts into the layers under it,
///
/// ```text
/// S (1 - A) max(cos i, 0) / r^2  -  e sigma T0^4  +  k (-3 T0 + 4 T1 - T2) / (2 dz)  =  0
/// ```
///
/// -- `radiation_sun` and `newton_method` on each column of `t`, laid out as
/// `columns` makes it. `dau` is the distance to the Sun (AU), `cosi` a cosine
/// of incidence per facet (`Simulation::facet_incidence`), and `dz` the
/// thickness of a layer (m).
///
/// The method: the balance is solved for `T0` by Newton's method, from the
/// facet's surface temperature the step before, to `NEWTON_METHOD_THRESHOLD`
/// (0.1 K) -- implicit in the surface, with the layers under it as they
/// stand. The gradient into the column is the second-order one-sided
/// difference above.
///
/// With a `Ground`, each facet's own albedo and emissivity, and the
/// conductivity of its top layer.
///
/// An error names the first facet whose balance did not converge. That is a
/// run already gone wrong under it -- temperatures run away or NaN from a
/// time step past `stability_maxdt` -- and nothing to continue from.
pub fn solar_bc<'a>(
    t: ArrayViewMut2<'_, Float>,
    dau: Float,
    cosi: ArrayView1<'_, Float>,
    thermal: impl Into<Thermal<'a>>,
    dz: Float,
) -> Result<()> {
    solar_bc_with(t, crate::util::SOLAR_CONSTANT, dau, cosi, thermal, dz)
}

/// `solar_bc` with the solar constant `s` (W/m2 at 1 au) in place of
/// `util::SOLAR_CONSTANT`: for the solar cycle, a value a step from
/// `SolarConstant::at`. Finite and not negative.
pub fn solar_bc_with<'a>(
    t: ArrayViewMut2<'_, Float>,
    s: Float,
    dau: Float,
    cosi: ArrayView1<'_, Float>,
    thermal: impl Into<Thermal<'a>>,
    dz: Float,
) -> Result<()> {
    if !(s >= 0.0 && s.is_finite()) {
        bail!("the solar constant is {s} W/m2: it must be finite and not negative");
    }
    let thermal = thermal.into();
    let laws = thermal.laws();
    surface_balance(t, thermal, dz, cosi.len(), "cosines of incidence", Newton::default(), true, |i, albedo| {
        radiation_sun_with(s, dau, cosi[i], laws.albedo_at(albedo, cosi[i]))
    })
}

/// Each facet's albedo for the direct sunlight, `A(i)` at its cosine of
/// incidence `cosi`: the albedo of `thermal`, with its `laws` where they make
/// it grow with the angle (`Laws::albedo_at`), the albedo itself without.
/// It is the share of the sunlight falling on a facet that the facet
/// scatters, what `insolation` leaves of it: for `exchange::absorbed_with`,
/// so that the two shares add up to one for a body of any shape.
pub fn albedo_at<'a>(cosi: ArrayView1<'_, Float>, thermal: impl Into<Thermal<'a>>) -> Result<Array1<Float>> {
    let facets = cosi.len();
    let thermal = thermal.into();
    let laws = thermal.laws();
    let albedo = match &thermal {
        Thermal::Body(p) => ArrayView1::from(std::slice::from_ref(&p.albedo)),
        Thermal::Ground(g) => g.albedo,
    };
    if albedo.len() != facets && albedo.len() != 1 {
        bail!("{} albedos for {facets} cosines of incidence", albedo.len());
    }
    Ok(Array1::from_shape_fn(facets, |i| laws.albedo_at(if albedo.len() == 1 { albedo[0] } else { albedo[i] }, cosi[i])))
}

/// What each facet absorbs of the direct sunlight (W/m2),
///
/// ```text
/// S (1 - A(i)) max(cos i, 0) lit / r^2
/// ```
///
/// `dau` the distance to the Sun (AU), `cosi` each facet's cosine of
/// incidence, `lit` its lit share where something shadows it (1 without),
/// and `A(i)` its albedo at that incidence: the albedo of `thermal`, with
/// its `laws` where they change it with the angle. What `solar_bc` balances,
/// for a step that takes a flux (`flux_bc`, `Stepper::step`), to which a
/// script adds what the surface receives from others. The GPU's twin is
/// `GpuStepper::insolate`.
pub fn insolation<'a>(dau: Float, cosi: ArrayView1<'_, Float>, lit: Option<ArrayView1<'_, Float>>, thermal: impl Into<Thermal<'a>>) -> Result<Array1<Float>> {
    insolation_with(crate::util::SOLAR_CONSTANT, dau, cosi, lit, thermal)
}

/// `insolation` with the solar constant `s` (W/m2 at 1 au) in place of
/// `util::SOLAR_CONSTANT`: for the solar cycle, a value a step from
/// `SolarConstant::at`. Finite and not negative. The GPU's twin is
/// `GpuStepper::set_solar_constant` before `insolate` or `step_sun`.
pub fn insolation_with<'a>(s: Float, dau: Float, cosi: ArrayView1<'_, Float>, lit: Option<ArrayView1<'_, Float>>, thermal: impl Into<Thermal<'a>>) -> Result<Array1<Float>> {
    let facets = cosi.len();
    if !(s >= 0.0 && s.is_finite()) {
        bail!("the solar constant is {s} W/m2: it must be finite and not negative");
    }
    if !(dau > 0.0 && dau.is_finite()) {
        bail!("the distance to the Sun is {dau} au: it must be positive");
    }
    if let Some(l) = &lit {
        if l.len() != facets {
            bail!("{} lit shares for {facets} cosines of incidence", l.len());
        }
        if let Some((i, v)) = l.indexed_iter().find(|(_, v)| !(**v >= 0.0 && **v <= 1.0)) {
            bail!("the lit share of facet {i} is {v}: from 0 to 1");
        }
    }
    let thermal = thermal.into();
    let laws = thermal.laws();
    let albedo = match &thermal {
        Thermal::Body(p) => ArrayView1::from(std::slice::from_ref(&p.albedo)),
        Thermal::Ground(g) => g.albedo,
    };
    if albedo.len() != facets && albedo.len() != 1 {
        bail!("{} albedos for {facets} cosines of incidence", albedo.len());
    }
    Ok(Array1::from_shape_fn(facets, |i| {
        let a0 = if albedo.len() == 1 { albedo[0] } else { albedo[i] };
        let flux = radiation_sun_with(s, dau, cosi[i], laws.albedo_at(a0, cosi[i]));
        match &lit {
            Some(l) => flux * l[i],
            None => flux,
        }
    }))
}

/// The surface boundary condition from an absorbed flux, every facet at once:
/// each surface temperature solved for the balance of what the facet absorbs,
/// what it radiates, and what it conducts into the layers under it,
///
/// ```text
/// Q  -  e sigma T0^4  +  k (-3 T0 + 4 T1 - T2) / (2 dz)  =  0
/// ```
///
/// `flux` is `Q`, the power each facet absorbs per unit area (W/m2): the
/// direct sunlight, and with it whatever else the surface absorbs -- the
/// sunlight that other surfaces scatter to it, their thermal radiation.
/// `solar_bc` is this with `Q = S (1 - A) max(cos i, 0) / r^2`, and the method
/// is the same: Newton's, from the surface temperature the step before, with
/// the layers under it as they stand. `t` is laid out as `columns` makes it
/// and `dz` is the thickness of a layer (m).
///
/// With a `Ground`, each facet's own emissivity and the conductivity of its
/// top layer, at the surface's temperature where its `laws` change it; the
/// albedo is not read, since `flux` is already what is absorbed.
///
/// A flux that is negative or not finite is an error, and so is a balance
/// that does not converge, as in `solar_bc`.
pub fn flux_bc<'a>(
    t: ArrayViewMut2<'_, Float>,
    flux: ArrayView1<'_, Float>,
    thermal: impl Into<Thermal<'a>>,
    dz: Float,
) -> Result<()> {
    flux_bc_with(t, flux, thermal.into(), dz, Newton::default(), true)
}

/// `flux_bc` with Newton's method taken as far as `newton` says.
pub(super) fn flux_bc_with(
    t: ArrayViewMut2<'_, Float>,
    flux: ArrayView1<'_, Float>,
    thermal: Thermal<'_>,
    dz: Float,
    newton: Newton,
    parallel: bool,
) -> Result<()> {
    check_flux(flux)?;
    surface_balance(t, thermal, dz, flux.len(), "absorbed fluxes", newton, parallel, |i, _| flux[i])
}

/// A flux that a surface can absorb: finite and not negative.
pub(super) fn check_flux(flux: ArrayView1<'_, Float>) -> Result<()> {
    if let Some((i, f)) = flux.indexed_iter().find(|(_, f)| !(f.is_finite() && **f >= 0.0)) {
        bail!("the absorbed flux of facet {i} is {f} W/m2: it must be finite and not negative");
    }
    Ok(())
}

/// What `solar_bc` and `flux_bc` share: the balance of every facet, with
/// `absorbed(facet, albedo)` the flux it absorbs (W/m2), `given` of them of
/// the kind `what` names in an error.
#[allow(clippy::too_many_arguments)]
fn surface_balance(
    mut t: ArrayViewMut2<'_, Float>,
    thermal: Thermal<'_>,
    dz: Float,
    given: usize,
    what: &str,
    newton: Newton,
    parallel: bool,
    absorbed: impl Fn(usize, Float) -> Float + Sync,
) -> Result<()> {
    let (layers, facets) = t.dim();
    if layers < 3 {
        bail!("the surface balance needs 3 layers or more, got {layers}");
    }
    if given != facets {
        bail!("{given} {what} for {facets} facets");
    }
    let twodz = 2.0 * dz;
    // Many facets: in shares, on threads.
    let bounds = super::stepper::shares_of(facets, parallel, EXPLICIT_SHARE_FACETS);
    if bounds.len() > 2 && t.is_standard_layout() {
        let flat = t.as_slice_mut().expect("in order");
        return surface_on_shares(flat, layers, facets, thermal, twodz, newton, &absorbed, &bounds);
    }
    let (mut surface, below) = t.multi_slice_mut((s![0, ..], s![1..3, ..]));
    let mut failed = None;
    // The balance as it always was, to the bit, unless Newton's method is
    // taken another way or the conductivity follows a law.
    let plain = newton == Newton::default();
    let none = Laws::default();
    let solve = |t0: Float, f: Float, se: Float, k: Float, t1: Float, t2: Float, laws: &Laws| {
        if plain && laws.radiative == 0.0 {
            newton_method(t0, f, se, k, t1, t2, twodz)
        } else {
            newton_balance(t0, f, se, k / twodz, laws, -3.0, 4.0 * t1 - t2, newton)
        }
    };
    match thermal {
        Thermal::Body(prop) => {
            let se = crate::util::STEFAN_BOLTZMANN * prop.emissivity;
            Zip::indexed(&mut surface)
                .and(below.row(0))
                .and(below.row(1))
                .for_each(|i, t0, &t1, &t2| {
                    let f = absorbed(i, prop.albedo);
                    match solve(*t0, f, se, prop.conductivity, t1, t2, &none) {
                        Ok(t) => *t0 = t,
                        Err(_) => {
                            failed.get_or_insert((i, *t0, t1));
                        }
                    }
                });
        }
        Thermal::Ground(g) => {
            g.check(layers, facets)?;
            let albedo = g.albedo.broadcast(facets).expect("checked");
            let emissivity = g.emissivity.broadcast(facets).expect("checked");
            let mut k = Array1::zeros(facets);
            k.assign(&GroundView::layer(&g.conductivity, 0));
            for i in 0..facets {
                let (t1, t2) = (below[[0, i]], below[[1, i]]);
                let f = absorbed(i, albedo[i]);
                let se = crate::util::STEFAN_BOLTZMANN * emissivity[i];
                match solve(surface[i], f, se, k[i], t1, t2, &g.laws) {
                    Ok(t) => surface[i] = t,
                    Err(_) => {
                        failed = Some((i, surface[i], t1));
                        break;
                    }
                }
            }
        }
    }
    match failed {
        Some((i, t0, t1)) => bail!(
            "the surface balance of facet {i} did not converge (T0 = {t0} K, T1 = {t1} K): \
             the temperatures under it have run away, a time step past stability_maxdt?"
        ),
        None => Ok(()),
    }
}

/// `surface_balance` with the facets in shares that threads solve side by side: each facet's balance as the loop
/// there solves it, to the bit, and the same facet named where one does not converge, the first; with a `Ground`,
/// as there, the facets after it left as they were.
#[allow(clippy::too_many_arguments)]
fn surface_on_shares(
    flat: &mut [Float],
    layers: usize,
    facets: usize,
    thermal: Thermal<'_>,
    twodz: Float,
    newton: Newton,
    absorbed: &(impl Fn(usize, Float) -> Float + Sync),
    bounds: &[usize],
) -> Result<()> {
    let plain = newton == Newton::default();
    let solve = move |t0: Float, f: Float, se: Float, k: Float, t1: Float, t2: Float, laws: &Laws| {
        if plain && laws.radiative == 0.0 {
            newton_method(t0, f, se, k, t1, t2, twodz)
        } else {
            newton_balance(t0, f, se, k / twodz, laws, -3.0, 4.0 * t1 - t2, newton)
        }
    };
    let (surface, below) = flat.split_at_mut(facets);
    let (row1, row2) = (&below[..facets], &below[facets..2 * facets]);
    let failed = match thermal {
        Thermal::Body(prop) => {
            let none = Laws::default();
            let se = crate::util::STEFAN_BOLTZMANN * prop.emissivity;
            let (albedo, k) = (prop.albedo, prop.conductivity);
            let mut jobs: Vec<(usize, &mut [Float])> = bounds.iter().copied().zip(cut(&mut *surface, bounds)).collect();
            let found = super::stepper::on_threads(&mut jobs, |(f0, s)| {
                let mut failed = None;
                for (j, t0) in s.iter_mut().enumerate() {
                    let i = *f0 + j;
                    match solve(*t0, absorbed(i, albedo), se, k, row1[i], row2[i], &none) {
                        Ok(t) => *t0 = t,
                        Err(_) => {
                            failed.get_or_insert((i, *t0, row1[i]));
                        }
                    }
                }
                failed
            });
            found.into_iter().flatten().min_by_key(|f| f.0)
        }
        Thermal::Ground(g) => {
            g.check(layers, facets)?;
            let albedo = g.albedo.broadcast(facets).expect("checked");
            let emissivity = g.emissivity.broadcast(facets).expect("checked");
            let k_layer = GroundView::layer(&g.conductivity, 0);
            let k = k_layer.broadcast(facets).expect("checked");
            let laws = g.laws;
            let before = surface.to_vec();
            let found = {
                let mut jobs: Vec<(usize, &mut [Float])> = bounds.iter().copied().zip(cut(&mut *surface, bounds)).collect();
                super::stepper::on_threads(&mut jobs, |(f0, s)| {
                    for (j, t0) in s.iter_mut().enumerate() {
                        let i = *f0 + j;
                        let se = crate::util::STEFAN_BOLTZMANN * emissivity[i];
                        match solve(*t0, absorbed(i, albedo[i]), se, k[i], row1[i], row2[i], &laws) {
                            Ok(t) => *t0 = t,
                            Err(_) => return Some((i, *t0, row1[i])),
                        }
                    }
                    None
                })
            };
            let first = found.into_iter().flatten().min_by_key(|f| f.0);
            // The loop there stops at it: the facets after it as they were.
            if let Some((i, _, _)) = first {
                surface[i + 1..].copy_from_slice(&before[i + 1..]);
            }
            first
        }
    };
    match failed {
        Some((i, t0, t1)) => bail!(
            "the surface balance of facet {i} did not converge (T0 = {t0} K, T1 = {t1} K): \
             the temperatures under it have run away, a time step past stability_maxdt?"
        ),
        None => Ok(()),
    }
}

/// The adiabatic bottom, every facet at once: no heat through the base of a
/// column, its last layer at the temperature of the one above --
/// `T[-1] = T[-2]`, the first-order form of `dT/dz = 0` there.
///
/// Right for a column deep enough that the thermal wave has died out before
/// the base -- `skin_depth_2pi` for the wave of the rotation leaves 0.2 % of
/// the surface's swing -- so there is nothing left to cross it.
pub fn bottom_adiabatic(mut t: ArrayViewMut2<'_, Float>) {
    let layers = t.nrows();
    if layers < 2 {
        return;
    }
    let (mut bottom, above) = t.multi_slice_mut((s![layers - 1, ..], s![layers - 2, ..]));
    bottom.assign(&above);
}

/// The bottom with a heat flow, every facet at once: `q` (W/m2) enters the
/// base of each column from below, `k dT/dz = q` there with depth counted
/// downward -- the first-order form `T[-1] = T[-2] + q dz / k`, `k` the
/// conductivity between the last two layers (their harmonic mean for a
/// `Ground`, each at its temperature where its `laws` change it). `q = 0` is
/// `bottom_adiabatic`, to the bit.
///
/// For a body with a heat flow of its own: the Moon's is 0.018 W/m2 (Hayne
/// et al. 2017). Asteroids have none to speak of.
pub fn bottom_flux<'a>(t: ArrayViewMut2<'_, Float>, q: Float, thermal: impl Into<Thermal<'a>>, dz: Float) -> Result<()> {
    bottom_flux_with(t, q, thermal.into(), dz, true)
}

/// `bottom_flux`, a `Ground`'s rises found in shares of the facets on threads where `parallel` and they are many.
pub(super) fn bottom_flux_with(mut t: ArrayViewMut2<'_, Float>, q: Float, thermal: Thermal<'_>, dz: Float, parallel: bool) -> Result<()> {
    if !q.is_finite() {
        bail!("the heat flow at the bottom is {q} W/m2: it must be finite");
    }
    let (layers, facets) = t.dim();
    if layers < 2 {
        return Ok(());
    }
    if let Thermal::Ground(g) = &thermal {
        g.check(layers, facets)?;
    }
    // What the base sits above the layer over it, per facet (K): found
    // before anything is written, so that an error changes nothing.
    let mut rise = vec![0.0; facets];
    if q != 0.0 {
        match thermal {
            Thermal::Body(p) => {
                if !(p.conductivity > 0.0) {
                    bail!("a heat flow at the bottom needs a ground that conducts: its conductivity is {}", p.conductivity);
                }
                rise.fill(q * dz / p.conductivity);
            }
            Thermal::Ground(g) => {
                let (k_above, k_last) =
                    (GroundView::layer(&g.conductivity, layers - 2), GroundView::layer(&g.conductivity, layers - 1));
                let at = |r: &ArrayView1<'_, Float>, f: usize| if r.len() == 1 { r[0] } else { r[f] };
                let laws = g.laws;
                let (t_above, t_last) = (t.row(layers - 2), t.row(layers - 1));
                // The rises of the facets from `f0`, as many as `out` holds; the first facet whose last layers do
                // not conduct, if one does not.
                let rises = |f0: usize, out: &mut [Float]| -> Option<usize> {
                    for (j, rise) in out.iter_mut().enumerate() {
                        let f = f0 + j;
                        let k = if laws.radiative != 0.0 {
                            let (above, last) = (laws.conductivity(t_above[f]), laws.conductivity(t_last[f]));
                            harmonic(at(&k_above, f) * above, at(&k_last, f) * last)
                        } else {
                            harmonic(at(&k_above, f), at(&k_last, f))
                        };
                        if !(k > 0.0) {
                            return Some(f);
                        }
                        *rise = q * dz / k;
                    }
                    None
                };
                let bounds = super::stepper::shares_of(facets, parallel, EXPLICIT_SHARE_FACETS);
                let bad = if bounds.len() > 2 {
                    let mut jobs: Vec<(usize, &mut [Float])> = bounds.iter().copied().zip(cut(&mut rise[..], &bounds)).collect();
                    super::stepper::on_threads(&mut jobs, |(f0, out)| rises(*f0, out)).into_iter().flatten().min()
                } else {
                    rises(0, &mut rise[..])
                };
                if let Some(f) = bad {
                    bail!("a heat flow at the bottom needs a ground that conducts: facet {f}'s last layers do not");
                }
            }
        }
    }
    let (mut bottom, above) = t.multi_slice_mut((s![layers - 1, ..], s![layers - 2, ..]));
    bottom.assign(&above);
    if q != 0.0 {
        for (b, r) in bottom.iter_mut().zip(&rise) {
            *b += r;
        }
    }
    Ok(())
}

/// Heat conduction, every facet at once: one step of `dt` (s) of the heat
/// equation `dT/dt = D d2T/dz2` through the interior of each column, its
/// layers `dz` (m) apart.
///
/// The method: explicit finite differences, forward in time and centred in
/// depth (FTCS) -- a forward Euler step of the second difference,
///
/// ```text
/// T_i  +=  D dt / dz^2  (T_{i-1} - 2 T_i + T_{i+1})
/// ```
///
/// on equal layers and at a fixed step: first-order accurate in time,
/// second-order in depth, every layer stepped from the temperatures of the
/// step before. `conduction_1d` on each column of `t`. The surface and the
/// bottom layer are the boundary conditions', `solar_bc` and
/// `bottom_adiabatic`.
///
/// With a `Ground`, conductivity `k`, density `rho` and heat capacity `c` a
/// layer and a facet each, the same scheme in the form that keeps the heat
/// flow continuous where the material changes -- the balance of what crosses
/// the boundary above a layer and the one below it,
///
/// ```text
/// rho c_i (T_i' - T_i) / dt  =  [ k_{i+1/2} (T_{i+1} - T_i) - k_{i-1/2} (T_i - T_{i-1}) ] / dz^2
/// ```
///
/// with `k` at a boundary the harmonic mean of the two layers, what two
/// half-layers conduct in series. A diffusivity per layer in the stencil
/// above would not do: it drops the change of `k` with depth, and with it
/// the flow across a boundary between two materials. The part of a node's
/// step too small for its float is carried to the next step by the
/// `Ground` (`Remainder`), so a graded column's thick layers, stepping by
/// millionths of a kelvin, settle as they would in float64.
///
/// Refused past the scheme's stability, `D dt / dz^2 > 1/2`, where it does
/// not lose accuracy so much as grow without bound; `stability_maxdt` gives
/// the largest `dt` -- `Ground::stability_maxdt` for a `Ground`, whose
/// check runs as the layers are stepped: the step stops at the first layer
/// past it, the ones above it already stepped. Refused too with no
/// diffusivity -- a `Properties` whose `compute_conductivity_diffusivity`
/// was never called -- where nothing would conduct and nothing would say so.
pub fn heat_conduction<'a>(
    t: ArrayViewMut2<'_, Float>,
    thermal: impl Into<Thermal<'a>>,
    dt: Float,
    dz: Float,
) -> Result<()> {
    match thermal.into() {
        Thermal::Body(prop) => conduction_body(t, prop, dt, dz),
        Thermal::Ground(g) => conduction_ground_with(t, g, dt, dz, true),
    }
}

/// `heat_conduction` with one material: `D dt / dz^2` for every node.
fn conduction_body(mut t: ArrayViewMut2<'_, Float>, prop: &Properties, dt: Float, dz: Float) -> Result<()> {
    let d = prop.diffusivity;
    if !(d > 0.0) {
        bail!(
            "the diffusivity is {d}: compute it from the thermal inertia first, \
             with compute_conductivity_diffusivity()"
        );
    }
    let r = stability(d, dt, dz * dz);
    // A few ulps over 1/2 are the rounding of a `dt` taken at the limit.
    if r > 0.5 * (1.0 + 8.0 * Float::EPSILON) {
        bail!(
            "unstable: D dt / dz^2 = {r} > 0.5; dt can be {} s at most (stability_maxdt)",
            stability_maxdt(d, dz * dz, 0.5)
        );
    }
    let layers = t.nrows();
    if layers < 3 {
        return Ok(());
    }
    // Each layer is stepped from the old values only: the one above as it
    // was before it was stepped itself.
    let mut above = t.row(0).to_owned();
    for i in 1..layers - 1 {
        let (mut layer, below) = t.multi_slice_mut((s![i, ..], s![i + 1, ..]));
        Zip::from(&mut layer)
            .and(&below)
            .and(&mut above)
            .for_each(|t, &below, above| {
                let old = *t;
                *t = old + r * (*above - 2.0 * old + below);
                *above = old;
            });
    }
    Ok(())
}

/// `heat_conduction` with one material, for a caller that keeps what a step
/// cannot add to a temperature (`Stepper`'s explicit scheme): `rest`, laid
/// out as `t`, and for each layer its largest step over its coldest
/// temperature as last measured (`fast`, measured again where `measure`).
/// A layer whose steps are large against its temperatures is stepped as
/// `conduction_body` steps it, to the bit; one whose steps are a few
/// spacings of its float or less (`CARRY_UNDER`, or a share of the
/// differences under `CARRY_BELOW`) adds what the steps before left over
/// and keeps what this one leaves.
pub(super) fn conduction_body_kept(
    mut t: ArrayViewMut2<'_, Float>,
    prop: &Properties,
    dt: Float,
    dz: Float,
    rest: &mut [Float],
    fast: &mut [Float],
    measure: bool,
    parallel: bool,
) -> Result<()> {
    let (layers, facets) = t.dim();
    if rest.len() != layers * facets || fast.len() != layers || t.as_slice_mut().is_none() {
        // No remainder laid out as these temperatures: stepped without.
        return conduction_body(t, prop, dt, dz);
    }
    let d = prop.diffusivity;
    if !(d > 0.0) {
        bail!(
            "the diffusivity is {d}: compute it from the thermal inertia first, \
             with compute_conductivity_diffusivity()"
        );
    }
    let r = stability(d, dt, dz * dz);
    // A few ulps over 1/2 are the rounding of a `dt` taken at the limit.
    if r > 0.5 * (1.0 + 8.0 * Float::EPSILON) {
        bail!(
            "unstable: D dt / dz^2 = {r} > 0.5; dt can be {} s at most (stability_maxdt)",
            stability_maxdt(d, dz * dz, 0.5)
        );
    }
    if layers < 3 {
        return Ok(());
    }
    let flat = t.as_slice_mut().expect("checked above");
    // Many columns: in shares, on threads.
    let bounds = super::stepper::shares_of(facets, parallel, EXPLICIT_SHARE_FACETS);
    if bounds.len() > 2 {
        body_on_shares(flat, rest, fast, layers, facets, r, measure, &bounds);
        return Ok(());
    }
    // Each layer is stepped from the old values only: the one above as it
    // was before it was stepped itself.
    let mut above: Vec<Float> = flat[..facets].to_vec();
    for i in 1..layers - 1 {
        let (head, tail) = flat.split_at_mut((i + 1) * facets);
        let (layer, below) = (&mut head[i * facets..], &tail[..facets]);
        let rest = &mut rest[i * facets..(i + 1) * facets];
        let carry = 2.0 * r < CARRY_BELOW || fast[i] < CARRY_UNDER;
        let measured = match (carry, measure) {
            (true, true) => body_layer::<true, true>(layer, below, &mut above, rest, r),
            (true, false) => body_layer::<true, false>(layer, below, &mut above, rest, r),
            (false, true) => body_layer::<false, true>(layer, below, &mut above, rest, r),
            (false, false) => body_layer::<false, false>(layer, below, &mut above, rest, r),
        };
        if measure {
            fast[i] = measured.0 / measured.1.max(Float::MIN_POSITIVE);
        }
    }
    Ok(())
}

/// `conduction_body_kept`'s layers with the columns in shares that threads step side by side, each share all its
/// layers: each node as the loop there steps it, to the bit, the layers that carry decided from the same measures,
/// and each layer's measure from the shares' largest step and coldest temperature.
#[allow(clippy::too_many_arguments)]
fn body_on_shares(flat: &mut [Float], rest: &mut [Float], fast: &mut [Float], layers: usize, facets: usize, r: Float, measure: bool, bounds: &[usize]) {
    let carry: Vec<bool> = (0..layers).map(|i| 2.0 * r < CARRY_BELOW || fast[i] < CARRY_UNDER).collect();
    let mut jobs: Vec<(Vec<&mut [Float]>, Vec<&mut [Float]>)> =
        super::stepper::pieces(flat, facets, bounds).into_iter().zip(super::stepper::pieces(rest, facets, bounds)).collect();
    let measured = super::stepper::on_threads(&mut jobs, |(t, rest)| {
        let mut above: Vec<Float> = t[0].to_vec();
        let mut out = vec![(0.0 as Float, Float::INFINITY); layers];
        for i in 1..layers - 1 {
            let (head, tail) = t.split_at_mut(i + 1);
            let (layer, below) = (&mut *head[i], &*tail[0]);
            let rest = &mut *rest[i];
            out[i] = match (carry[i], measure) {
                (true, true) => body_layer::<true, true>(layer, below, &mut above, rest, r),
                (true, false) => body_layer::<true, false>(layer, below, &mut above, rest, r),
                (false, true) => body_layer::<false, true>(layer, below, &mut above, rest, r),
                (false, false) => body_layer::<false, false>(layer, below, &mut above, rest, r),
            };
        }
        out
    });
    if measure {
        for i in 1..layers - 1 {
            let (big, cold) = measured.iter().fold((0.0 as Float, Float::INFINITY), |(b, c), m| (b.max(m[i].0), c.min(m[i].1)));
            fast[i] = big / cold.max(Float::MIN_POSITIVE);
        }
    }
}

/// One layer of one material stepped, `conduction_body`'s own expression:
/// with, where `CARRY`, what the steps before could not add put back and
/// what this one cannot kept in `rest`. Gives, where `MEASURE`, the layer's
/// largest step and its coldest temperature, whose ratio is the layer's measure.
#[inline(always)]
fn body_layer<const CARRY: bool, const MEASURE: bool>(layer: &mut [Float], below: &[Float], above: &mut [Float], rest: &mut [Float], r: Float) -> (Float, Float) {
    let n = layer.len();
    let (below, above, rest) = (&below[..n], &mut above[..n], &mut rest[..n]);
    let (mut big, mut cold) = (0.0 as Float, Float::INFINITY);
    for f in 0..n {
        let old = layer[f];
        let step = r * (above[f] - 2.0 * old + below[f]);
        if MEASURE {
            big = big.max(step.abs());
            cold = cold.min(old.abs());
        }
        layer[f] = if CARRY {
            let step = step + rest[f];
            let next = old + step;
            rest[f] = step - (next - old);
            next
        } else {
            old + step
        };
        above[f] = old;
    }
    (big, cold)
}

/// `heat_conduction` with a `Ground`: the conservative stencil, a layer at a
/// time across the facets, from the old temperatures only.
///
/// One pass a layer, fused: the boundary's conductivity, the layer's rate and
/// the step, each node read once, from the arrays themselves where a row is
/// contiguous and from a row filled out where it is broadcast -- straight
/// loops over slices cut to `facets`, which the compiler vectorises. Through
/// `Zip`, with the facet index and a pass per coefficient, this took twelve
/// times the uniform step at 5120 facets by 51 layers. The stability is kept
/// as a max and a min, reductions that vectorise too, and checked after each
/// layer: a step past it stops there, with the layers down to it stepped.
/// The layers whose steps are small carry their remainder (`Remainder`),
/// through the same loop with it in (`step_layer`).
pub(super) fn conduction_ground_with(mut t: ArrayViewMut2<'_, Float>, g: GroundView<'_>, dt: Float, dz: Float, parallel: bool) -> Result<()> {
    let (layers, facets) = t.dim();
    g.check(layers, facets)?;
    if layers < 3 {
        return Ok(());
    }
    // What the steps before left over at each node, to add to this one's:
    // the `Ground`'s, or, from a view without one, kept for this step only.
    let mut kept = g.remainder.and_then(|r| r.try_borrow_mut().ok());
    let mut alone = Remainder::default();
    let carried = match kept.as_deref_mut() {
        Some(r) => r,
        None => &mut alone,
    }
    .of(&t);
    let measure = carried.steps % MEASURE_EVERY == 0;
    carried.steps = carried.steps.wrapping_add(1);
    let dtdz2 = dt / (dz * dz);
    // A few ulps over the limit are the rounding of a `dt` taken at it.
    let limit = 1.0 + 16.0 * Float::EPSILON;
    // Many facets: each layer in shares, on threads.
    let bounds = super::stepper::shares_of(facets, parallel, EXPLICIT_SHARE_FACETS);
    if bounds.len() > 2 && t.is_standard_layout() {
        let flat = t.as_slice_mut().expect("in order");
        return ground_on_shares(flat, layers, facets, &g, carried, measure, dtdz2, limit, &bounds);
    }
    let zeros = || vec![0.0 as Float; facets];
    // Buffers for broadcast rows only; a full row is read in place.
    let (mut b_here, mut b_next, mut b_rho, mut b_c) = (RowBuf::new(facets), RowBuf::new(facets), RowBuf::new(facets), RowBuf::new(facets));
    // The layer above as it was, and the conductivity of the boundary above
    // the layer being stepped, `k_{i-1/2}`.
    let mut above: Vec<Float> = t.row(0).iter().copied().collect();
    let mut k_up = zeros();
    // With laws that change the ground with temperature: each layer's
    // conductivity over its `k_c`, at the temperature it has before the
    // step -- this layer's and the next one's, the next becoming this one
    // as the layers are gone down -- and the conductivities and the heat
    // capacity that come of them.
    let laws = g.laws;
    let (radiative, capacity) = (laws.radiative != 0.0, laws.heat_capacity.is_some());
    let (mut phi_here, mut phi_next) = if radiative { (zeros(), zeros()) } else { (Vec::new(), Vec::new()) };
    let (mut lk_here, mut lk_next) = if radiative { (zeros(), zeros()) } else { (Vec::new(), Vec::new()) };
    let mut lc = if capacity { zeros() } else { Vec::new() };
    let factors = |row: ndarray::ArrayView1<'_, Float>, out: &mut [Float]| {
        for (o, &v) in out.iter_mut().zip(row.iter()) {
            *o = laws.conductivity(v);
        }
    };
    {
        let (k0, k1) = (row_of(&g.conductivity, 0, facets, &mut b_here), row_of(&g.conductivity, 1, facets, &mut b_next));
        if radiative {
            factors(t.row(0), &mut phi_here);
            factors(t.row(1), &mut phi_next);
            for f in 0..facets {
                k_up[f] = harmonic(k0[f] * phi_here[f], k1[f] * phi_next[f]);
            }
        } else {
            for ((o, &a), &b) in k_up.iter_mut().zip(k0).zip(k1) {
                *o = harmonic(a, b);
            }
        }
    }
    for i in 1..layers - 1 {
        let k_here = row_of(&g.conductivity, i, facets, &mut b_here);
        let k_next = row_of(&g.conductivity, i + 1, facets, &mut b_next);
        let rho = row_of(&g.density, i, facets, &mut b_rho);
        let c = row_of(&g.heat_capacity, i, facets, &mut b_c);
        let (k_here, k_next) = if radiative {
            std::mem::swap(&mut phi_here, &mut phi_next);
            factors(t.row(i + 1), &mut phi_next);
            for f in 0..facets {
                lk_here[f] = k_here[f] * phi_here[f];
                lk_next[f] = k_next[f] * phi_next[f];
            }
            (&lk_here[..], &lk_next[..])
        } else {
            (k_here, k_next)
        };
        let c = if capacity {
            for ((o, &v), &constant) in lc.iter_mut().zip(t.row(i).iter()).zip(c) {
                *o = laws.heat_capacity(v, constant);
            }
            &lc[..]
        } else {
            c
        };
        let (mut layer, below) = t.multi_slice_mut((s![i, ..], s![i + 1, ..]));
        let mut rest = carried.values.row_mut(i);
        let rest = rest.as_slice_mut().expect("an array of its own, in order");
        let (worst, least, lowest, fast) = match (layer.as_slice_mut(), below.as_slice()) {
            (Some(layer), Some(below)) => {
                let carry = carried.least[i] < CARRY_BELOW || carried.fast[i] < CARRY_UNDER;
                let step: LayerStep = match (carry, measure) {
                    (true, true) => step_layer::<true, true>,
                    (true, false) => step_layer::<true, false>,
                    (false, true) => step_layer::<false, true>,
                    (false, false) => step_layer::<false, false>,
                };
                let (worst, least, lowest, big, cold) = step(&mut layer[..facets], below, &mut above, &mut k_up, (k_here, k_next, rho, c), rest, dtdz2);
                (worst, least, lowest, big / cold.max(Float::MIN_POSITIVE))
            }
            // A view with gaps between its values: the same, value by value,
            // the remainder always carried.
            _ => {
                let (mut worst, mut least, mut lowest) = (0.0 as Float, Float::INFINITY, 0.0 as Float);
                for f in 0..facets {
                    let kd = harmonic(k_here[f], k_next[f]);
                    let r = dtdz2 / (rho[f] * c[f]);
                    let share = r * (k_up[f] + kd);
                    worst = worst.max(share);
                    least = least.min(share);
                    lowest = lowest.min(r.min(kd));
                    let v = layer[f];
                    let step = r * (kd * (below[f] - v) - k_up[f] * (v - above[f])) + rest[f];
                    let next = v + step;
                    rest[f] = step - (next - v);
                    layer[f] = next;
                    above[f] = v;
                    k_up[f] = kd;
                }
                (worst, least, lowest, 0.0)
            }
        };
        if measure {
            carried.least[i] = least;
            carried.fast[i] = fast;
        }
        if worst > limit || lowest < 0.0 {
            return Err(ground_unstable(i, worst, &laws));
        }
    }
    Ok(())
}

/// The error of a `Ground`'s explicit step past its stability, at layer `i`.
fn ground_unstable(i: usize, worst: Float, laws: &Laws) -> anyhow::Error {
    anyhow::anyhow!(
        "unstable at layer {i}: D dt / dz^2 reaches {} of the 1/2 its layers allow \
         (ground.stability_maxdt gives the largest dt{}); the layers down to it are stepped",
        worst / 2.0,
        if laws.is_constant() { "" } else { ", stability_maxdt_between with the ground's laws" }
    )
}

/// A per-node array's layer for the shares of `ground_on_shares`: the array's own row where it is contiguous and
/// full; else the `RowBuf`, which each share fills, its piece, where the value it holds changed, as `row_of`.
#[derive(Clone, Copy)]
enum RowSource<'s> {
    Own(&'s [Float]),
    Fill(Float),
    Held,
}

impl<'s> RowSource<'s> {
    fn of(a: &'s ArrayView2<'_, Float>, i: usize, facets: usize, buf: &mut RowBuf) -> Self {
        let r = GroundView::layer(a, i);
        if r.len() == facets {
            if let Some(values) = r.to_slice() {
                return RowSource::Own(values);
            }
            buf.values.iter_mut().zip(r.iter()).for_each(|(o, &v)| *o = v);
            buf.holds = None;
            RowSource::Held
        } else if buf.holds != Some(r[0]) {
            buf.holds = Some(r[0]);
            RowSource::Fill(r[0])
        } else {
            RowSource::Held
        }
    }

    /// A share's piece of the layer, from facet `f0`, as long as `buf`, its piece of the `RowBuf`.
    fn piece<'p>(self, buf: &'p mut [Float], f0: usize) -> &'p [Float]
    where
        's: 'p,
    {
        match self {
            RowSource::Own(row) => &row[f0..f0 + buf.len()],
            RowSource::Fill(v) => {
                buf.fill(v);
                buf
            }
            RowSource::Held => buf,
        }
    }
}

/// A share of a layer's facets for `ground_on_shares`, from facet `f0`: its pieces of every array the layer's step
/// reads or writes.
struct GroundShare<'a> {
    f0: usize,
    layer: &'a mut [Float],
    below: &'a [Float],
    above: &'a mut [Float],
    k_up: &'a mut [Float],
    rest: &'a mut [Float],
    phi_here: &'a [Float],
    phi_next: &'a mut [Float],
    lk_here: &'a mut [Float],
    lk_next: &'a mut [Float],
    lc: &'a mut [Float],
    bufs: [&'a mut [Float]; 4],
}

/// `conduction_ground_with` with each layer's facets in shares that threads step side by side, the shares meeting
/// at every layer: each node as the loop there steps it, to the bit -- the same rows, laws and remainders -- and
/// after each layer the same checks on the shares' largest and smallest values, so that a step past the stability
/// stops at the same layer with the same layers stepped.
#[allow(clippy::too_many_arguments)]
fn ground_on_shares(
    t: &mut [Float],
    layers: usize,
    facets: usize,
    g: &GroundView<'_>,
    carried: &mut Carried,
    measure: bool,
    dtdz2: Float,
    limit: Float,
    bounds: &[usize],
) -> Result<()> {
    use super::stepper::on_threads;
    let laws = g.laws;
    let (radiative, capacity) = (laws.radiative != 0.0, laws.heat_capacity.is_some());
    let zeros = || vec![0.0 as Float; facets];
    let mut bufs = [RowBuf::new(facets), RowBuf::new(facets), RowBuf::new(facets), RowBuf::new(facets)];
    let mut above: Vec<Float> = t[..facets].to_vec();
    let mut k_up = zeros();
    let (mut phi_here, mut phi_next) = if radiative { (zeros(), zeros()) } else { (Vec::new(), Vec::new()) };
    let (mut lk_here, mut lk_next) = if radiative { (zeros(), zeros()) } else { (Vec::new(), Vec::new()) };
    let mut lc = if capacity { zeros() } else { Vec::new() };
    // The boundary above layer 1, `k_{1/2}`, as the loop there makes it.
    {
        let k0 = RowSource::of(&g.conductivity, 0, facets, &mut bufs[0]);
        let k1 = RowSource::of(&g.conductivity, 1, facets, &mut bufs[1]);
        let (t0, t1) = (&t[..facets], &t[facets..2 * facets]);
        let [b0, b1, _, _] = &mut bufs;
        let mut jobs: Vec<_> = bounds
            .iter()
            .copied()
            .zip(cut(&mut k_up, bounds))
            .zip(cut(&mut phi_here, bounds))
            .zip(cut(&mut phi_next, bounds))
            .zip(cut(&mut b0.values, bounds))
            .zip(cut(&mut b1.values, bounds))
            .map(|(((((f0, k_up), ph), pn), c0), c1)| (f0, k_up, ph, pn, c0, c1))
            .collect();
        on_threads(&mut jobs, |(f0, k_up, ph, pn, c0, c1)| {
            let n = k_up.len();
            let (a, b) = (k0.piece(std::mem::take(c0), *f0), k1.piece(std::mem::take(c1), *f0));
            if radiative {
                for (o, &v) in ph.iter_mut().zip(&t0[*f0..*f0 + n]) {
                    *o = laws.conductivity(v);
                }
                for (o, &v) in pn.iter_mut().zip(&t1[*f0..*f0 + n]) {
                    *o = laws.conductivity(v);
                }
                for f in 0..n {
                    k_up[f] = harmonic(a[f] * ph[f], b[f] * pn[f]);
                }
            } else {
                for ((o, &x), &y) in k_up.iter_mut().zip(a).zip(b) {
                    *o = harmonic(x, y);
                }
            }
        });
    }
    for i in 1..layers - 1 {
        let src = [
            RowSource::of(&g.conductivity, i, facets, &mut bufs[0]),
            RowSource::of(&g.conductivity, i + 1, facets, &mut bufs[1]),
            RowSource::of(&g.density, i, facets, &mut bufs[2]),
            RowSource::of(&g.heat_capacity, i, facets, &mut bufs[3]),
        ];
        if radiative {
            std::mem::swap(&mut phi_here, &mut phi_next);
        }
        let carry = carried.least[i] < CARRY_BELOW || carried.fast[i] < CARRY_UNDER;
        let step: LayerStep = match (carry, measure) {
            (true, true) => step_layer::<true, true>,
            (true, false) => step_layer::<true, false>,
            (false, true) => step_layer::<false, true>,
            (false, false) => step_layer::<false, false>,
        };
        let (head, tail) = t.split_at_mut((i + 1) * facets);
        let (layer, below) = (&mut head[i * facets..], &tail[..facets]);
        let mut rest_row = carried.values.row_mut(i);
        let rest = rest_row.as_slice_mut().expect("an array of its own, in order");
        let [b0, b1, b2, b3] = &mut bufs;
        let mut jobs: Vec<GroundShare<'_>> = {
            let mut layer = cut(layer, bounds).into_iter();
            let mut above_ = cut(&mut above, bounds).into_iter();
            let mut k_up_ = cut(&mut k_up, bounds).into_iter();
            let mut rest_ = cut(rest, bounds).into_iter();
            let mut phi_next_ = cut(&mut phi_next, bounds).into_iter();
            let mut lk_here_ = cut(&mut lk_here, bounds).into_iter();
            let mut lk_next_ = cut(&mut lk_next, bounds).into_iter();
            let mut lc_ = cut(&mut lc, bounds).into_iter();
            let mut b0_ = cut(&mut b0.values, bounds).into_iter();
            let mut b1_ = cut(&mut b1.values, bounds).into_iter();
            let mut b2_ = cut(&mut b2.values, bounds).into_iter();
            let mut b3_ = cut(&mut b3.values, bounds).into_iter();
            let phi_here = &phi_here;
            fn next<'a>(it: &mut std::vec::IntoIter<&'a mut [Float]>) -> &'a mut [Float] {
                it.next().expect("a piece a share")
            }
            bounds
                .windows(2)
                .map(|w| GroundShare {
                    f0: w[0],
                    layer: next(&mut layer),
                    below: &below[w[0]..w[1]],
                    above: next(&mut above_),
                    k_up: next(&mut k_up_),
                    rest: next(&mut rest_),
                    phi_here: if radiative { &phi_here[w[0]..w[1]] } else { &[] },
                    phi_next: next(&mut phi_next_),
                    lk_here: next(&mut lk_here_),
                    lk_next: next(&mut lk_next_),
                    lc: next(&mut lc_),
                    bufs: [next(&mut b0_), next(&mut b1_), next(&mut b2_), next(&mut b3_)],
                })
                .collect()
        };
        let stats = on_threads(&mut jobs, |s| {
            let n = s.layer.len();
            let k_here = src[0].piece(std::mem::take(&mut s.bufs[0]), s.f0);
            let k_next = src[1].piece(std::mem::take(&mut s.bufs[1]), s.f0);
            let rho = src[2].piece(std::mem::take(&mut s.bufs[2]), s.f0);
            let c = src[3].piece(std::mem::take(&mut s.bufs[3]), s.f0);
            let (k_here, k_next) = if radiative {
                for (o, &v) in s.phi_next.iter_mut().zip(s.below.iter()) {
                    *o = laws.conductivity(v);
                }
                for f in 0..n {
                    s.lk_here[f] = k_here[f] * s.phi_here[f];
                    s.lk_next[f] = k_next[f] * s.phi_next[f];
                }
                (&*s.lk_here, &*s.lk_next)
            } else {
                (k_here, k_next)
            };
            let c = if capacity {
                for ((o, &v), &constant) in s.lc.iter_mut().zip(s.layer.iter()).zip(c) {
                    *o = laws.heat_capacity(v, constant);
                }
                &*s.lc
            } else {
                c
            };
            step(&mut *s.layer, s.below, &mut *s.above, &mut *s.k_up, (k_here, k_next, rho, c), &mut *s.rest, dtdz2)
        });
        drop(jobs);
        let (mut worst, mut least, mut lowest, mut big, mut cold) = (0.0 as Float, Float::INFINITY, 0.0 as Float, 0.0 as Float, Float::INFINITY);
        for &(w, l, lo, b, c) in &stats {
            worst = worst.max(w);
            least = least.min(l);
            lowest = lowest.min(lo);
            big = big.max(b);
            cold = cold.min(c);
        }
        if measure {
            carried.least[i] = least;
            carried.fast[i] = big / cold.max(Float::MIN_POSITIVE);
        }
        if worst > limit || lowest < 0.0 {
            return Err(ground_unstable(i, worst, &laws));
        }
    }
    Ok(())
}

/// One layer's nodes stepped, from slices as long as `layer`: each node's
/// step, with, where `CARRY`, what the steps before could not add put back
/// and what this one cannot kept in `rest` -- `next - v` is what the float
/// took of it. Gives the largest share of the differences around a node
/// that a step takes and, where `MEASURE`, the smallest, the smallest rate
/// or conductivity, for the checks, and, where `MEASURE`, the layer's
/// largest step and its coldest temperature, whose ratio is its measure.
#[inline(always)]
fn step_layer<const CARRY: bool, const MEASURE: bool>(
    layer: &mut [Float],
    below: &[Float],
    above: &mut [Float],
    k_up: &mut [Float],
    (k_here, k_next, rho, c): (&[Float], &[Float], &[Float], &[Float]),
    rest: &mut [Float],
    dtdz2: Float,
) -> (Float, Float, Float, Float, Float) {
    let n = layer.len();
    let (below, above, k_up, rest) = (&below[..n], &mut above[..n], &mut k_up[..n], &mut rest[..n]);
    let (k_here, k_next, rho, c) = (&k_here[..n], &k_next[..n], &rho[..n], &c[..n]);
    let (mut worst, mut least, mut lowest) = (0.0 as Float, Float::INFINITY, 0.0 as Float);
    let (mut big, mut cold) = (0.0 as Float, Float::INFINITY);
    for f in 0..n {
        let kd = harmonic(k_here[f], k_next[f]);
        let r = dtdz2 / (rho[f] * c[f]);
        let share = r * (k_up[f] + kd);
        worst = worst.max(share);
        if MEASURE {
            least = least.min(share);
        }
        lowest = lowest.min(r.min(kd));
        let v = layer[f];
        let step = r * (kd * (below[f] - v) - k_up[f] * (v - above[f]));
        if MEASURE {
            big = big.max(step.abs());
            cold = cold.min(v.abs());
        }
        layer[f] = if CARRY {
            let step = step + rest[f];
            let next = v + step;
            rest[f] = step - (next - v);
            next
        } else {
            v + step
        };
        above[f] = v;
        k_up[f] = kd;
    }
    (worst, least, lowest, big, cold)
}

/// A row filled out from a broadcast one, remembering the value it holds,
/// so that one value for the whole body is written once a step, not once a
/// layer.
pub(super) struct RowBuf {
    values: Vec<Float>,
    holds: Option<Float>,
}

impl RowBuf {
    pub(super) fn new(facets: usize) -> Self {
        Self { values: vec![0.0; facets], holds: None }
    }
}

/// Layer `i` of a per-node array, as a slice of `facets` values: the array's
/// own row where it is contiguous and full, else `buf` filled from it -- one
/// value broadcast, or a row with gaps.
pub(super) fn row_of<'s>(a: &'s ArrayView2<'_, Float>, i: usize, facets: usize, buf: &'s mut RowBuf) -> &'s [Float] {
    let r = GroundView::layer(a, i);
    if r.len() == facets {
        if let Some(values) = r.to_slice() {
            return values;
        }
        buf.values.iter_mut().zip(r.iter()).for_each(|(o, &v)| *o = v);
        buf.holds = None;
    } else if buf.holds != Some(r[0]) {
        buf.values.fill(r[0]);
        buf.holds = Some(r[0]);
    }
    &buf.values
}

/// `row_of` for the facets `range` alone: the values of those facets, from
/// the array's own row where it can, else from `buf`.
pub(super) fn row_part<'s>(a: &'s ArrayView2<'_, Float>, i: usize, range: std::ops::Range<usize>, buf: &'s mut RowBuf) -> &'s [Float] {
    let r = GroundView::layer(a, i);
    let m = range.len();
    if buf.values.len() != m {
        buf.values.clear();
        buf.values.resize(m, 0.0);
        buf.holds = None;
    }
    if r.len() == 1 {
        if buf.holds != Some(r[0]) {
            buf.values.fill(r[0]);
            buf.holds = Some(r[0]);
        }
        return &buf.values;
    }
    let part = r.slice_move(ndarray::s![range]);
    if let Some(values) = part.to_slice() {
        return values;
    }
    buf.values.iter_mut().zip(part.iter()).for_each(|(o, &v)| *o = v);
    buf.holds = None;
    &buf.values
}

#[cfg(feature = "python")]
pub(crate) mod py {
    use numpy::{IntoPyArray, PyArray1, PyArray2, PyArrayMethods, PyReadonlyArray1, ToPyArray};
    #[cfg(feature = "python")]
use pyo3::prelude::*;

    use super::Float;

    #[cfg_attr(feature = "python", pyfunction)]
    pub fn newton_method(
        t: Float,
        f: Float,
        se: Float,
        k: Float,
        subt1: Float,
        subt2: Float,
        twodx: Float,
    ) -> PyResult<Float> {
        Ok(super::newton_method(t, f, se, k, subt1, subt2, twodx).unwrap())
    }

    #[cfg_attr(feature = "python", pyfunction)]
    pub fn conduction_1d_nonuniform<'py>(
        py: Python<'py>,
        t: PyReadonlyArray1<'py, Float>,
        d: PyReadonlyArray1<'py, Float>,
        coef_lo: PyReadonlyArray1<'_, Float>,
        coef_hi: PyReadonlyArray1<'_, Float>,
    ) -> Bound<'py, PyArray1<Float>> {
        super::conduction_1d_nonuniform(
            t.as_array(),
            d.as_array(),
            coef_lo.as_array(),
            coef_hi.as_array(),
        )
        .to_pyarray(py)
    }

    #[cfg_attr(feature = "python", pyfunction)]
    pub fn conduction_1d<'py>(
        py: Python<'py>,
        t: PyReadonlyArray1<'py, Float>,
        d: PyReadonlyArray1<'py, Float>,
        dtpdx2: PyReadonlyArray1<'_, Float>,
    ) -> Bound<'py, PyArray1<Float>> {
        super::conduction_1d(t.as_array(), d.as_array(), dtpdx2.as_array()).to_pyarray(py)
    }

    /// Temperatures for a whole body: a column of `layers` under each of
    /// `facets`, starting at `t` (K), for `solar_bc`, `bottom_adiabatic` and
    /// `heat_conduction` to step in place.
    ///
    /// `(layers, facets)`: `t[0]` is the surface, one temperature per facet,
    /// ready for `mesh.values`; `t[-1]` the bottom; `t[:, i]` the ground under
    /// facet `i`. The layers are equal, `dz` apart: `t[j]` at depth `j dz`.
    /// Made here rather than with `numpy.full` so that it has the float type
    /// kalast was built with.
    ///
    /// `t` one temperature for the whole body, or one a facet, each column
    /// starting at its own -- any shape that broadcasts to `(layers,
    /// facets)`, as numpy broadcasts.
    #[cfg_attr(feature = "python", pyfunction)]
    #[cfg_attr(feature = "python", pyo3(signature = (layers, facets, t: "numpy.ndarray | Sequence[float] | float")))]
    pub fn columns<'py>(
        py: Python<'py>,
        layers: usize,
        facets: usize,
        t: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyArray2<Float>>> {
        let t = floats(t)?;
        let shape = node_shape(t.shape(), layers, facets, "t")?;
        let t = t.into_shape_with_order(shape).expect("the same number of values");
        Ok(t.broadcast((layers, facets)).expect("a shape that broadcasts").to_owned().into_pyarray(py))
    }

    /// The temperature (K) at which a surface radiates what it absorbs of
    /// the Sun on average, `dau` AU away, its albedo `a` and emissivity `e`:
    ///
    /// ```text
    /// e sigma T^4 = S (1 - A) r / dau^2
    /// ```
    ///
    /// `r` the ratio of the area receiving sunlight to the area emitting,
    /// which is the mean cosine of incidence: 1/4 over a whole sphere; one
    /// latitude's over a spin, `mean_incidence(lat, dec)`. A start for a
    /// thermophysical model's temperatures, near where they settle.
    ///
    /// `r`, `a` and `e` each a number or an array -- one a facet, say -- as
    /// numpy broadcasts them, and the temperatures come back in their
    /// shape: a start for `columns`, each column at its own.
    /// :pytype: float | numpy.ndarray
    #[cfg_attr(feature = "python", pyfunction)]
    #[cfg_attr(feature = "python", pyo3(signature = (
        dau,
        r: "numpy.ndarray | Sequence[float] | float",
        a: "numpy.ndarray | Sequence[float] | float",
        e: "numpy.ndarray | Sequence[float] | float",
    )))]
    pub fn effective_temperature(
        py: Python<'_>,
        dau: Float,
        r: &Bound<'_, PyAny>,
        a: &Bound<'_, PyAny>,
        e: &Bound<'_, PyAny>,
    ) -> PyResult<Py<PyAny>> {
        let given = [("r", floats(r)?), ("a", floats(a)?), ("e", floats(e)?)];
        let [r, a, e] = broadcast(&given)?;
        let t = ndarray::Zip::from(&r)
            .and(&a)
            .and(&e)
            .map_collect(|&r, &a, &e| super::effective_temperature(dau, r, a, e));
        number_or_array(py, t)
    }

    /// The cosine of incidence averaged over a spin, counted while the Sun
    /// is up: the mean sunlight on ground facing latitude `lat`, the Sun at
    /// latitude `dec` -- both radians from the spin's equator, `dec` the
    /// subsolar latitude, which is the obliquity at a solstice and 0 at an
    /// equinox. Times the solar flux, the ground's mean insolation over a
    /// day:
    ///
    /// ```text
    /// <max(cos i, 0)> = (h0 sin(lat) sin(dec) + sin(h0) cos(lat) cos(dec)) / pi
    /// cos(h0) = -tan(lat) tan(dec)
    /// ```
    ///
    /// `h0` the hour angle of sunset: `pi` where the Sun never sets, the
    /// polar day, and 0 where it never rises, the polar night, which gets
    /// nothing. `1/pi` on the equator with the Sun over it. Over a whole
    /// sphere, each latitude weighed by its area, `1/4` whatever `dec`.
    ///
    /// `lat` is where the ground faces, the latitude of its normal -- on a
    /// sphere, where it lies: each facet's, `numpy.arcsin(normals @
    /// spin_axis)`. The rest of the body's shadow is not counted. `lat` and
    /// `dec` each a number or an array, as numpy broadcasts them, and the
    /// means come back in their shape -- for `effective_temperature`'s `r`.
    /// :pytype: float | numpy.ndarray
    #[cfg_attr(feature = "python", pyfunction)]
    #[cfg_attr(feature = "python", pyo3(signature = (
        lat: "numpy.ndarray | Sequence[float] | float",
        dec: "numpy.ndarray | Sequence[float] | float",
    )))]
    pub fn mean_incidence(py: Python<'_>, lat: &Bound<'_, PyAny>, dec: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        let given = [("lat", floats(lat)?), ("dec", floats(dec)?)];
        let [lat, dec] = broadcast(&given)?;
        let r = ndarray::Zip::from(&lat).and(&dec).map_collect(|&lat, &dec| super::mean_incidence(lat, dec));
        number_or_array(py, r)
    }

    /// The solar boundary condition, every facet at once: each surface
    /// temperature, `t[0]`, solved for the balance of the sunlight it
    /// absorbs, what it radiates, and what it conducts into the layers under
    /// it,
    ///
    /// ```text
    /// S (1 - A) max(cos i, 0) / r^2  -  e sigma T0^4  +  k (-3 T0 + 4 T1 - T2) / (2 dz)  =  0
    /// ```
    ///
    /// The method: `T0` solved by Newton's method, from the facet's surface
    /// temperature the step before, to 0.1 K -- implicit in the surface, the
    /// layers under it as they stand -- with the gradient into the column
    /// the second-order one-sided difference above.
    ///
    /// `t` is what `columns` made, changed in place; `dau` the distance to
    /// the Sun (AU); `cosi` a cosine of incidence per facet, as
    /// `sim.facet_incidence` gives them; `prop` the body's `Properties`, or a
    /// `Ground` for each facet's own albedo, emissivity and top-layer
    /// conductivity; `dz` the thickness of a layer (m); `solar_constant`
    /// (W/m2 at 1 au) the step's, as `SolarConstant.at` gives it through the
    /// solar cycle, or `None` for `util.SOLAR_CONSTANT`.
    #[cfg_attr(feature = "python", pyfunction)]
    #[cfg_attr(feature = "python", pyo3(signature = (t: "numpy.ndarray", dau, cosi: "numpy.ndarray", prop: "Properties | Ground", dz, solar_constant: "float | None" = None)))]
    pub fn solar_bc(
        t: &Bound<'_, PyAny>,
        dau: Float,
        cosi: &Bound<'_, PyAny>,
        prop: &Bound<'_, PyAny>,
        dz: Float,
        solar_constant: Option<Float>,
    ) -> PyResult<()> {
        let s = solar_constant.unwrap_or(crate::util::SOLAR_CONSTANT);
        let mut t = temperatures(t)?;
        let cosi = per_facet(cosi, "cosi")?;
        if let Ok(g) = prop.extract::<PyRef<'_, Ground>>() {
            let arrays = g.readonly(prop.py())?;
            return super::solar_bc_with(t.as_array_mut(), s, dau, cosi.view(), arrays.view(), dz).map_err(value_error);
        }
        let prop = body(prop)?;
        super::solar_bc_with(t.as_array_mut(), s, dau, cosi.view(), &*prop.inner.borrow(), dz).map_err(value_error)
    }

    /// The surface boundary condition from an absorbed flux, every facet at
    /// once: each surface temperature, `t[0]`, solved for the balance of what
    /// the facet absorbs, what it radiates, and what it conducts into the
    /// layers under it,
    ///
    /// ```text
    /// Q  -  e sigma T0^4  +  k (-3 T0 + 4 T1 - T2) / (2 dz)  =  0
    /// ```
    ///
    /// `flux` is `Q`, the power each facet absorbs per unit area (W/m2): the
    /// direct sunlight, and with it whatever else the surface absorbs -- the
    /// sunlight that other surfaces scatter to it, their thermal radiation.
    /// `solar_bc` is this with `Q = S (1 - A) max(cos i, 0) / dau^2`, solved
    /// the same way.
    ///
    /// `t` is what `columns` made, changed in place; `prop` the body's
    /// `Properties`, or a `Ground` for each facet's own emissivity and
    /// top-layer conductivity (the albedo is not read: `flux` is already what
    /// is absorbed); `dz` the thickness of a layer (m). A flux that is
    /// negative or not finite is an error.
    #[cfg_attr(feature = "python", pyfunction)]
    #[cfg_attr(feature = "python", pyo3(signature = (t: "numpy.ndarray", flux: "numpy.ndarray", prop: "Properties | Ground", dz)))]
    pub fn flux_bc(
        t: &Bound<'_, PyAny>,
        flux: &Bound<'_, PyAny>,
        prop: &Bound<'_, PyAny>,
        dz: Float,
    ) -> PyResult<()> {
        let mut t = temperatures(t)?;
        let flux = per_facet(flux, "flux")?;
        if let Ok(g) = prop.extract::<PyRef<'_, Ground>>() {
            let arrays = g.readonly(prop.py())?;
            return super::flux_bc(t.as_array_mut(), flux.view(), arrays.view(), dz).map_err(value_error);
        }
        let prop = body(prop)?;
        super::flux_bc(t.as_array_mut(), flux.view(), &*prop.inner.borrow(), dz).map_err(value_error)
    }

    /// What each facet absorbs of the direct sunlight (W/m2), `S (1 - A(i))
    /// max(cos i, 0) lit / dau**2`: `dau` the distance to the Sun (AU),
    /// `cosi` each facet's cosine of incidence, `lit` its lit share where
    /// something shadows it, and `A(i)` the albedo of `prop` (the body's
    /// `Properties`, or a `Ground` for each facet's own) at that incidence,
    /// where `albedo_incidence` makes it change. What `solar_bc` balances,
    /// for a step that takes a flux: add to it what the surface receives
    /// from others, then `flux_bc` or `Stepper.step`. `solar_constant` (W/m2
    /// at 1 au) is the step's `S`, as `SolarConstant.at` gives it through
    /// the solar cycle, or `None` for `util.SOLAR_CONSTANT`.
    #[cfg_attr(feature = "python", pyfunction)]
    #[cfg_attr(feature = "python", pyo3(signature = (dau, cosi: "numpy.ndarray", prop: "Properties | Ground", lit: "numpy.ndarray | None" = None, solar_constant: "float | None" = None) -> "numpy.ndarray"))]
    pub fn insolation<'py>(py: Python<'py>, dau: Float, cosi: &Bound<'py, PyAny>, prop: &Bound<'py, PyAny>, lit: Option<&Bound<'py, PyAny>>, solar_constant: Option<Float>) -> PyResult<Bound<'py, PyArray1<Float>>> {
        let s = solar_constant.unwrap_or(crate::util::SOLAR_CONSTANT);
        let cosi = per_facet(cosi, "cosi")?;
        let lit = lit.map(|l| per_facet(l, "lit")).transpose()?;
        let lit = lit.as_ref().map(|l| l.view());
        let flux = if let Ok(g) = prop.extract::<PyRef<'_, Ground>>() {
            let arrays = g.readonly(py)?;
            super::insolation_with(s, dau, cosi.view(), lit, arrays.view())
        } else {
            let prop = body(prop)?;
            super::insolation_with(s, dau, cosi.view(), lit, &*prop.inner.borrow())
        };
        Ok(flux.map_err(value_error)?.into_pyarray(py))
    }

    /// The solar constant (W/m2 at 1 au) through time, for a run that
    /// follows the solar cycle: the total solar irradiance rises by 1 to 2
    /// W/m2 from a minimum of the cycle to a maximum, about 0.1 per cent
    /// (Dewitte & Nevens 2016), which kalast leaves out unless given this.
    /// `at(epoch)` gives a step's value, for `insolation(...,
    /// solar_constant=)`, `solar_bc(..., solar_constant=)` and
    /// `GpuStepper.solar_constant`. Epochs in seconds, on the scale of the
    /// run's steps (ephemeris time past J2000 with SPICE kernels).
    ///
    /// ```python
    /// sc = core.SolarConstant.series(epochs, values)          # a measured series, read linearly
    /// sc = core.SolarConstant.cycle(1361.4, 0.6, 11 * YEAR, et_minimum)
    /// gpu.solar_constant = sc.at(et)                          # each step
    /// ```
    #[pyclass(frozen)]
    pub struct SolarConstant {
        inner: super::SolarConstant,
    }

    #[pymethods]
    impl SolarConstant {
        /// One value at every epoch, finite and not negative:
        /// `util.SOLAR_CONSTANT` without one.
        #[staticmethod]
        #[pyo3(signature = (value=None))]
        fn fixed(value: Option<f64>) -> PyResult<Self> {
            let inner = match value {
                Some(v) => super::SolarConstant::fixed(v).map_err(value_error)?,
                None => super::SolarConstant::default(),
            };
            Ok(Self { inner })
        }

        /// A measured series: `values` (W/m2) at `epochs` (s), ascending, read
        /// linearly between two epochs and held at the ends beyond them.
        #[staticmethod]
        fn series(epochs: Vec<f64>, values: Vec<f64>) -> PyResult<Self> {
            Ok(Self { inner: super::SolarConstant::series(epochs, values).map_err(value_error)? })
        }

        /// A cycle, `mean - amplitude cos(2 pi (epoch - minimum) / period)`:
        /// `mean - amplitude` at the epoch `minimum` of a minimum, `mean +
        /// amplitude` half a `period` (s) later.
        #[staticmethod]
        fn cycle(mean: f64, amplitude: f64, period: f64, minimum: f64) -> PyResult<Self> {
            Ok(Self { inner: super::SolarConstant::cycle(mean, amplitude, period, minimum).map_err(value_error)? })
        }

        /// The solar constant (W/m2 at 1 au) at `epoch` (s), or at each of an
        /// array of epochs.
        /// :pytype: float | numpy.ndarray
        #[pyo3(signature = (epoch: "float | numpy.ndarray"))]
        fn at<'py>(&self, py: Python<'py>, epoch: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
            if let Ok(e) = epoch.extract::<f64>() {
                return Ok(self.inner.at(e).into_pyobject(py)?.into_any());
            }
            let e: numpy::PyReadonlyArrayDyn<'py, f64> = epoch.extract()?;
            Ok(e.as_array().mapv(|t| self.inner.at(t)).into_pyarray(py).into_any())
        }

        fn __repr__(&self) -> String {
            match &self.inner {
                super::SolarConstant::Fixed(v) => format!("SolarConstant.fixed({v})"),
                super::SolarConstant::Series { epochs, .. } => format!("SolarConstant.series({} epochs)", epochs.len()),
                super::SolarConstant::Cycle { mean, amplitude, period, minimum } => format!("SolarConstant.cycle({mean}, {amplitude}, {period}, {minimum})"),
            }
        }
    }

    /// Each facet's albedo for the direct sunlight, at its cosine of
    /// incidence `cosi`: the albedo of `prop` (one `Properties`, or a
    /// `Ground` for each facet's own), grown with the angle where
    /// `albedo_incidence` is set, the albedo itself where it is not. The
    /// share of the sunlight falling on a facet that the facet scatters to
    /// the others: `exchange.absorbed(..., incident_albedo=albedo_at(cosi,
    /// prop))`, beside `insolation`, which gives what it absorbs of it.
    #[cfg_attr(feature = "python", pyfunction)]
    #[cfg_attr(feature = "python", pyo3(signature = (cosi: "numpy.ndarray", prop: "Properties | Ground") -> "numpy.ndarray"))]
    pub fn albedo_at<'py>(py: Python<'py>, cosi: &Bound<'py, PyAny>, prop: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyArray1<Float>>> {
        let cosi = per_facet(cosi, "cosi")?;
        let albedo = if let Ok(g) = prop.extract::<PyRef<'_, Ground>>() {
            let arrays = g.readonly(py)?;
            super::albedo_at(cosi.view(), arrays.view())
        } else {
            let prop = body(prop)?;
            super::albedo_at(cosi.view(), &*prop.inner.borrow())
        };
        Ok(albedo.map_err(value_error)?.into_pyarray(py))
    }

    /// The adiabatic bottom, every facet at once: no heat through the base
    /// of a column, its last layer, `t[-1]`, at the temperature of the one
    /// above -- `t[-1] = t[-2]`, the first-order form of `dT/dz = 0` there.
    /// `t` is what `columns` made, changed in place.
    #[cfg_attr(feature = "python", pyfunction)]
    pub fn bottom_adiabatic(t: &Bound<'_, PyAny>) -> PyResult<()> {
        super::bottom_adiabatic(temperatures(t)?.as_array_mut());
        Ok(())
    }

    /// The bottom with a heat flow, every facet at once: `q` (W/m2) enters
    /// the base of each column from below -- `t[-1] = t[-2] + q dz / k`, the
    /// first-order form of `k dT/dz = q` there, `k` the conductivity between
    /// the last two layers. `q = 0` is `bottom_adiabatic`. The Moon's heat
    /// flow is 0.018 W/m2 (Hayne et al. 2017). `t` is changed in place.
    #[cfg_attr(feature = "python", pyfunction)]
    #[cfg_attr(feature = "python", pyo3(signature = (t: "numpy.ndarray", q, prop: "Properties | Ground", dz)))]
    pub fn bottom_flux(t: &Bound<'_, PyAny>, q: Float, prop: &Bound<'_, PyAny>, dz: Float) -> PyResult<()> {
        let mut t = temperatures(t)?;
        if let Ok(g) = prop.extract::<PyRef<'_, Ground>>() {
            let arrays = g.readonly(prop.py())?;
            return super::bottom_flux(t.as_array_mut(), q, arrays.view(), dz).map_err(value_error);
        }
        let prop = body(prop)?;
        super::bottom_flux(t.as_array_mut(), q, &*prop.inner.borrow(), dz).map_err(value_error)
    }

    /// Heat conduction, every facet at once: one step of `dt` (s) of the heat
    /// equation `dT/dt = D d2T/dz2` through the interior of each column, its
    /// layers `dz` (m) apart.
    ///
    /// The method: explicit finite differences, forward in time and centred
    /// in depth (FTCS) -- a forward Euler step of the second difference,
    ///
    /// ```text
    /// T_i  +=  D dt / dz^2  (T_{i-1} - 2 T_i + T_{i+1})
    /// ```
    ///
    /// on equal layers and at a fixed step: first-order accurate in time,
    /// second-order in depth, every layer stepped from the temperatures of
    /// the step before. Stable while `D dt / dz^2 <= 1/2`, and refused past
    /// it: `stability_maxdt(D, dz**2, 0.5)` gives the largest `dt`.
    ///
    /// With a `Ground` -- conductivity `k`, density `rho` and heat capacity
    /// `c` a layer and a facet each -- the same scheme in the form that keeps
    /// the heat flow continuous where the material changes,
    ///
    /// ```text
    /// rho c_i (T_i' - T_i) / dt  =  [ k_{i+1/2} (T_{i+1} - T_i) - k_{i-1/2} (T_i - T_{i-1}) ] / dz^2
    /// ```
    ///
    /// `k` at a boundary the harmonic mean of the two layers. Its limit is
    /// `ground.stability_maxdt(dz)`. The `Ground` carries the part of each
    /// node's step too small for float32 into the next one, so a graded
    /// column's thick layers, stepping by millionths of a kelvin, still
    /// settle -- kept for each temperature array it steps, four at most.
    ///
    /// `t` is what `columns` made, changed in place, and `prop` the body's
    /// `Properties` -- `D` their diffusivity -- or a `Ground`. The surface
    /// and the bottom layer are the boundary conditions', `solar_bc` and
    /// `bottom_adiabatic`.
    #[cfg_attr(feature = "python", pyfunction)]
    #[cfg_attr(feature = "python", pyo3(signature = (t: "numpy.ndarray", prop: "Properties | Ground", dt, dz)))]
    pub fn heat_conduction(
        t: &Bound<'_, PyAny>,
        prop: &Bound<'_, PyAny>,
        dt: Float,
        dz: Float,
    ) -> PyResult<()> {
        let mut t = temperatures(t)?;
        if let Ok(g) = prop.extract::<PyRef<'_, Ground>>() {
            let arrays = g.readonly(prop.py())?;
            let view = super::GroundView { remainder: Some(&g.remainder), ..arrays.view() };
            return super::heat_conduction(t.as_array_mut(), view, dt, dz).map_err(value_error);
        }
        let prop = body(prop)?;
        super::heat_conduction(t.as_array_mut(), &*prop.inner.borrow(), dt, dz).map_err(value_error)
    }

    pub(crate) fn value_error(e: anyhow::Error) -> PyErr {
        pyo3::exceptions::PyValueError::new_err(e.to_string())
    }

    /// A body's `Properties`, or a message saying what else would do.
    pub(crate) fn body(prop: &Bound<'_, PyAny>) -> PyResult<crate::py::tpm::properties::Properties> {
        prop.extract().map_err(|_| {
            pyo3::exceptions::PyTypeError::new_err(
                "prop must be the body's Properties, or a Ground for them facet by facet and layer by layer",
            )
        })
    }

    /// A body's thermal properties facet by facet and layer by layer, where
    /// one `Properties` for the body is not enough: a darker patch, bare rock
    /// under a crater, a fluffy layer over a denser one.
    ///
    /// ```python
    /// ground = core.Ground(prop, layers, facets)   # all as prop has them
    /// ground.albedo[dark] = 0.05                   # per facet
    /// ground.conductivity[:6] = 0.002              # the top 6 layers, every facet
    /// ground.conductivity[:, rock] = 0.5           # every layer under some facets
    /// dt = ground.stability_maxdt(dz)             # once: a pass over every node
    /// core.solar_bc(t, dau, cosi, ground, dz)
    /// core.heat_conduction(t, ground, dt, dz)
    /// ```
    ///
    /// Numpy arrays, changed in place: `albedo` and `emissivity` one a facet,
    /// `conductivity`, `density` and `heat_capacity` one a layer and a facet,
    /// `(layers, facets)` as the temperatures are. Assigned, any shape that
    /// broadcasts to that is kept as it is -- a number for the whole body,
    /// `(facets,)` the same all the way down, `(layers, 1)` the same across
    /// the body at each depth -- which on a large mesh saves the memory a
    /// full array takes; to change one in place again, give it its full
    /// shape back.
    #[pyclass(unsendable)]
    pub struct Ground {
        layers: usize,
        facets: usize,
        albedo: Py<PyArray1<Float>>,
        emissivity: Py<PyArray1<Float>>,
        conductivity: Py<PyArray2<Float>>,
        density: Py<PyArray2<Float>>,
        heat_capacity: Py<PyArray2<Float>>,
        /// How the conductivity and the heat capacity change with
        /// temperature: `super::Laws`.
        laws: super::Laws,
        /// What its conduction steps leave over: `super::Remainder`.
        pub(crate) remainder: std::cell::RefCell<super::Remainder>,
    }

    /// The arrays borrowed for one call, read as the core reads a `Ground`.
    pub(crate) struct GroundArrays<'py> {
        albedo: numpy::PyReadonlyArray1<'py, Float>,
        emissivity: numpy::PyReadonlyArray1<'py, Float>,
        conductivity: numpy::PyReadonlyArray2<'py, Float>,
        density: numpy::PyReadonlyArray2<'py, Float>,
        heat_capacity: numpy::PyReadonlyArray2<'py, Float>,
        laws: super::Laws,
    }

    impl GroundArrays<'_> {
        pub(crate) fn view(&self) -> super::GroundView<'_> {
            super::GroundView {
                albedo: self.albedo.as_array(),
                emissivity: self.emissivity.as_array(),
                conductivity: self.conductivity.as_array(),
                density: self.density.as_array(),
                heat_capacity: self.heat_capacity.as_array(),
                laws: self.laws,
                remainder: None,
            }
        }
    }

    impl Ground {
        /// `(layers, facets)`.
        pub(crate) fn dim(&self) -> (usize, usize) {
            (self.layers, self.facets)
        }

        /// A core `Ground`'s arrays, handed to numpy.
        pub(crate) fn from_core(py: Python<'_>, g: super::Ground) -> Self {
            let (layers, facets) = g.dim();
            Self {
                layers,
                facets,
                albedo: g.albedo.into_pyarray(py).unbind(),
                emissivity: g.emissivity.into_pyarray(py).unbind(),
                conductivity: g.conductivity.into_pyarray(py).unbind(),
                density: g.density.into_pyarray(py).unbind(),
                heat_capacity: g.heat_capacity.into_pyarray(py).unbind(),
                laws: g.laws,
                remainder: g.remainder,
            }
        }

        pub(crate) fn readonly<'py>(&self, py: Python<'py>) -> PyResult<GroundArrays<'py>> {
            let busy = |_| pyo3::exceptions::PyValueError::new_err("a Ground's array is being written elsewhere");
            Ok(GroundArrays {
                albedo: self.albedo.bind(py).try_readonly().map_err(busy)?,
                emissivity: self.emissivity.bind(py).try_readonly().map_err(busy)?,
                conductivity: self.conductivity.bind(py).try_readonly().map_err(busy)?,
                density: self.density.bind(py).try_readonly().map_err(busy)?,
                heat_capacity: self.heat_capacity.bind(py).try_readonly().map_err(busy)?,
                laws: self.laws,
            })
        }
    }

    #[pymethods]
    impl Ground {
        /// Every facet and layer as `prop` has them, in full arrays to change
        /// where they differ. `prop`'s conductivity has to have been computed
        /// (`compute_conductivity_diffusivity`).
        #[new]
        fn new(py: Python<'_>, prop: crate::py::tpm::properties::Properties, layers: usize, facets: usize) -> PyResult<Self> {
            let g = super::Ground::new(&prop.inner.borrow(), layers, facets).map_err(value_error)?;
            Ok(Self::from_core(py, g))
        }

        /// A column graded with depth, for a day's wave and a year's in one:
        /// the first three layers `dz` thick, then each `ratio` times the one
        /// above, down past `depth` (m) -- 36 layers from 8 mm to 20 m at 1.2,
        /// where layers all 8 mm would take 2,500.
        ///
        /// ```python
        /// dz = properties.skin_depth_1(prop.diffusivity, day) / 4           # the top layers
        /// ground = core.Ground.graded(prop, facets, dz, properties.skin_depth_2pi(prop.diffusivity, year))
        /// t = core.columns(ground.layers, facets, 0.0)
        /// dt = ground.stability_maxdt(dz)                                # the thinnest layers'
        /// core.solar_bc(t, dau, cosi, ground, dz)
        /// core.heat_conduction(t, ground, dt, dz)
        /// ```
        ///
        /// A `Ground` of layers `dz` apart as the steps take one, each
        /// layer's width `w` carried by its properties -- the conductivity
        /// times `dz / w`, the density times `w / dz` -- which is the
        /// conservative scheme on the graded layers exactly. Change them as
        /// for any `Ground`, but as widths: a value set whole is that of a
        /// `dz` layer.
        ///
        /// For a material that changes with depth, `conductivity` (W/m/K)
        /// and `density` (kg/m3) one a layer, the material's own at each
        /// layer's depth (`graded_depths`), in place of `prop`'s: the widths
        /// are put into them here.
        #[staticmethod]
        #[pyo3(signature = (prop, facets, dz, depth, ratio=1.2, conductivity=None, density=None))]
        #[allow(clippy::too_many_arguments)]
        fn graded(
            py: Python<'_>,
            prop: crate::py::tpm::properties::Properties,
            facets: usize,
            dz: Float,
            depth: Float,
            ratio: Float,
            conductivity: Option<&Bound<'_, PyAny>>,
            density: Option<&Bound<'_, PyAny>>,
        ) -> PyResult<Self> {
            let per_layer = |v: Option<&Bound<'_, PyAny>>, name: &str| -> PyResult<Option<Vec<Float>>> {
                v.filter(|v| !v.is_none()).map(|v| per_facet(v, name).map(|a| a.to_vec())).transpose()
            };
            let (k, rho) = (per_layer(conductivity, "conductivity")?, per_layer(density, "density")?);
            let (g, _) = super::Ground::graded_with(&prop.inner.borrow(), facets, dz, depth, ratio, k.as_deref(), rho.as_deref()).map_err(value_error)?;
            Ok(Self::from_core(py, g))
        }

        /// The depths (m) of a graded column's layers, top down, the surface
        /// at 0: where a material that changes with depth is to be read, for
        /// `graded`'s `conductivity` and `density`.
        ///
        /// ```python
        /// z = core.Ground.graded_depths(dz, 2.0)
        /// rho = 1800.0 - 700.0 * numpy.exp(-z / 0.06)                # the Moon's (Hayne et al. 2017)
        /// k = 3.4e-3 - (3.4e-3 - 7.4e-4) * (1800.0 - rho) / 700.0
        /// ground = core.Ground.graded(prop, facets, dz, 2.0, conductivity=k, density=rho)
        /// ```
        #[staticmethod]
        #[pyo3(signature = (dz, depth, ratio=1.2))]
        fn graded_depths<'py>(py: Python<'py>, dz: Float, depth: Float, ratio: Float) -> PyResult<Bound<'py, PyArray1<Float>>> {
            Ok(super::Ground::graded_depths(dz, depth, ratio).map_err(value_error)?.into_pyarray(py))
        }

        /// The temperatures' layers, the first axis of every per-layer array.
        #[getter]
        fn layers(&self) -> usize {
            self.layers
        }

        #[getter]
        fn facets(&self) -> usize {
            self.facets
        }

        /// One a facet, `(facets,)`: its share of sunlight reflected.
        #[getter]
        fn albedo(&self, py: Python<'_>) -> Py<PyArray1<Float>> {
            self.albedo.clone_ref(py)
        }

        /// :pytype: numpy.ndarray | Sequence[float] | float
        #[setter]
        fn set_albedo(&mut self, v: &Bound<'_, PyAny>) -> PyResult<()> {
            self.albedo = per_facet_property(v, self.facets, "albedo")?;
            Ok(())
        }

        /// One a facet, `(facets,)`: bolometric, for what the surface radiates.
        #[getter]
        fn emissivity(&self, py: Python<'_>) -> Py<PyArray1<Float>> {
            self.emissivity.clone_ref(py)
        }

        /// :pytype: numpy.ndarray | Sequence[float] | float
        #[setter]
        fn set_emissivity(&mut self, v: &Bound<'_, PyAny>) -> PyResult<()> {
            self.emissivity = per_facet_property(v, self.facets, "emissivity")?;
            Ok(())
        }

        /// One a layer and a facet, `(layers, facets)`, W/m/K.
        #[getter]
        fn conductivity(&self, py: Python<'_>) -> Py<PyArray2<Float>> {
            self.conductivity.clone_ref(py)
        }

        /// :pytype: numpy.ndarray | Sequence[float] | float
        #[setter]
        fn set_conductivity(&mut self, v: &Bound<'_, PyAny>) -> PyResult<()> {
            self.conductivity = per_node_property(v, self.layers, self.facets, "conductivity")?;
            Ok(())
        }

        /// One a layer and a facet, `(layers, facets)`, kg/m3.
        #[getter]
        fn density(&self, py: Python<'_>) -> Py<PyArray2<Float>> {
            self.density.clone_ref(py)
        }

        /// :pytype: numpy.ndarray | Sequence[float] | float
        #[setter]
        fn set_density(&mut self, v: &Bound<'_, PyAny>) -> PyResult<()> {
            self.density = per_node_property(v, self.layers, self.facets, "density")?;
            Ok(())
        }

        /// One a layer and a facet, `(layers, facets)`, J/kg/K.
        #[getter]
        fn heat_capacity(&self, py: Python<'_>) -> Py<PyArray2<Float>> {
            self.heat_capacity.clone_ref(py)
        }

        /// :pytype: numpy.ndarray | Sequence[float] | float
        #[setter]
        fn set_heat_capacity(&mut self, v: &Bound<'_, PyAny>) -> PyResult<()> {
            self.heat_capacity = per_node_property(v, self.layers, self.facets, "heat_capacity")?;
            Ok(())
        }

        /// `chi` in `k(T) = k_c (1 + chi (T / 350)**3)`, the conductivity of
        /// a regolith with the part that radiation between its grains
        /// carries: `k_c` is `conductivity`, layer by layer. 2.7 for the Moon
        /// (Hayne et al. 2017); 0, the default, for a conductivity that does
        /// not change with temperature.
        ///
        /// ```python
        /// ground.radiative_conductivity = 2.7
        /// ground.heat_capacity_polynomial = [-3.6125, 2.7431, 2.3616e-3, -1.2340e-5, 8.9093e-9]
        /// dt = ground.stability_maxdt(dz, temperatures=(40.0, 400.0))
        /// ```
        #[getter]
        fn radiative_conductivity(&self) -> Float {
            self.laws.radiative
        }

        #[setter]
        fn set_radiative_conductivity(&mut self, chi: Float) -> PyResult<()> {
            self.laws.set_radiative(chi).map_err(value_error)
        }

        /// The heat capacity as a polynomial of the temperature, `c(T) =
        /// a[0] + a[1] T + ... + a[4] T**4` (J/kg/K), in place of
        /// `heat_capacity`: up to five coefficients, from the constant up.
        /// `None`, the default, for `heat_capacity` as it is. The Moon's
        /// (Hayne et al. 2017): `[-3.6125, 2.7431, 2.3616e-3, -1.2340e-5,
        /// 8.9093e-9]`.
        #[getter]
        fn heat_capacity_polynomial(&self) -> Option<Vec<Float>> {
            self.laws.heat_capacity.map(|a| a.to_vec())
        }

        /// :pytype: Sequence[float] | None
        #[setter]
        fn set_heat_capacity_polynomial(&mut self, v: Option<Vec<Float>>) -> PyResult<()> {
            self.laws.set_heat_capacity(v.as_deref()).map_err(value_error)
        }

        /// `(a, b)` of an albedo that grows with the Sun's angle of incidence
        /// `i`, `A(i) = A0 + a (i / 45 deg)**3 + b (i / 90 deg)**8`, `A0`
        /// being `albedo`, the albedo at normal incidence: `(0.06, 0.25)` for
        /// the Moon (Hayne et al. 2017, equation A8). `None`, the default,
        /// for an albedo that does not change. Read where the sunlight is
        /// computed from the Sun's direction: `solar_bc`, `insolation`, and
        /// `GpuStepper.step_sun` and `insolate`.
        #[getter]
        fn albedo_incidence(&self) -> Option<(Float, Float)> {
            (self.laws.albedo != [0.0, 0.0]).then_some((self.laws.albedo[0], self.laws.albedo[1]))
        }

        /// :pytype: tuple[float, float] | None
        #[setter]
        fn set_albedo_incidence(&mut self, v: Option<(Float, Float)>) -> PyResult<()> {
            self.laws.set_albedo(v.map(|(a, b)| [a, b])).map_err(value_error)
        }

        /// Whether the albedo grows with the angle of incidence `i` as the
        /// share of the sunlight a Lommel-Seeliger surface sends back to the
        /// sky: `A(i) = A0 (1 - mu ln(1 + 1 / mu)) / (1 - ln 2)`, `mu = cos i`,
        /// `A0` being `albedo` (Senshu et al. 2022). In place of
        /// `albedo_incidence`; `False`, the default, for none.
        #[getter]
        fn albedo_lommel_seeliger(&self) -> bool {
            self.laws.lommel_seeliger
        }

        #[setter]
        fn set_albedo_lommel_seeliger(&mut self, v: bool) -> PyResult<()> {
            self.laws.set_lommel_seeliger(v).map_err(value_error)
        }

        /// Whether the albedo grows with the angle of incidence `i` as the
        /// share of the sunlight a surface of isotropic scatterers sends back
        /// to the sky in Hapke's model: `A(i) = A0 (1 + 2 g) / (1 + 2 g mu)`,
        /// `g = (1 - A0) / (1 + 2 A0)`, `mu = cos i`, `A0` being `albedo`
        /// (Hapke 2012). In place of `albedo_incidence`, and not with
        /// `albedo_lommel_seeliger`; `False`, the default, for none.
        #[getter]
        fn albedo_hapke(&self) -> bool {
            self.laws.hapke
        }

        #[setter]
        fn set_albedo_hapke(&mut self, v: bool) -> PyResult<()> {
            self.laws.set_hapke(v).map_err(value_error)
        }

        /// The largest stable time step (s) for layers `dz` (m) apart, over
        /// every interior node: `dt (k_{i-1/2} + k_{i+1/2}) / (rho c_i dz^2)
        /// <= 2 s`, `s = 1/2` the limit itself. For one material,
        /// `stability_maxdt(D, dz**2, s)`.
        ///
        /// For a ground that changes with temperature
        /// (`radiative_conductivity`, `heat_capacity_polynomial`), give the
        /// `temperatures` it will meet, `(lowest, highest)` in K: the step
        /// is then the one that holds at any of them.
        #[pyo3(signature = (dz, s=0.5, temperatures=None))]
        fn stability_maxdt(&self, py: Python<'_>, dz: Float, s: Float, temperatures: Option<(Float, Float)>) -> PyResult<Float> {
            let arrays = self.readonly(py)?;
            match temperatures {
                Some((lo, hi)) => arrays.view().stability_maxdt_between(self.layers, self.facets, dz, s, lo, hi),
                None => arrays.view().stability_maxdt(self.layers, self.facets, dz, s),
            }
            .map_err(value_error)
        }

        fn __repr__(&self) -> String {
            format!("Ground({} layers, {} facets)", self.layers, self.facets)
        }
    }

    /// Numbers from Python: a number, a list, or an array of either float
    /// width, any shape.
    fn floats(v: &Bound<'_, PyAny>) -> PyResult<ndarray::ArrayD<Float>> {
        if let Ok(x) = v.extract::<f64>() {
            return Ok(ndarray::ArrayD::from_elem(ndarray::IxDyn(&[]), x as Float));
        }
        if let Ok(a) = v.extract::<numpy::PyReadonlyArrayDyn<'_, f64>>() {
            return Ok(a.as_array().mapv(|x| x as Float));
        }
        if let Ok(a) = v.extract::<numpy::PyReadonlyArrayDyn<'_, f32>>() {
            return Ok(a.as_array().mapv(|x| x as Float));
        }
        let a = v.py().import("numpy")?.call_method1("asarray", (v, "float64"))?;
        let a = a.extract::<numpy::PyReadonlyArrayDyn<'_, f64>>()?;
        Ok(a.as_array().mapv(|x| x as Float))
    }

    /// A property one a facet: `(facets,)`, or one value for all.
    fn per_facet_property(v: &Bound<'_, PyAny>, facets: usize, name: &str) -> PyResult<Py<PyArray1<Float>>> {
        let a = floats(v)?;
        let a = match (a.ndim(), a.len()) {
            (0, _) | (1, 1) => ndarray::Array1::from_elem(1, a.iter().copied().next().unwrap_or_default()),
            (1, n) if n == facets => a.into_dimensionality::<ndarray::Ix1>().expect("one axis"),
            _ => {
                return Err(pyo3::exceptions::PyValueError::new_err(format!(
                    "{name} is one value a facet, {facets} of them, or one for all: not {:?}",
                    a.shape()
                )));
            }
        };
        Ok(a.into_pyarray(v.py()).unbind())
    }

    /// A property one a layer and a facet: any shape that broadcasts to
    /// `(layers, facets)` as numpy broadcasts, kept at that shape.
    fn per_node_property(v: &Bound<'_, PyAny>, layers: usize, facets: usize, name: &str) -> PyResult<Py<PyArray2<Float>>> {
        let a = floats(v)?;
        let shape = node_shape(a.shape(), layers, facets, name)?;
        let a = a.into_shape_with_order(shape).expect("the same number of values");
        Ok(a.into_pyarray(v.py()).unbind())
    }

    /// Values of `shape` as two axes that broadcast to `(layers, facets)`
    /// as numpy broadcasts -- a number `(1, 1)`, one a facet `(1, facets)`
    /// -- or a message saying why they do not.
    fn node_shape(shape: &[usize], layers: usize, facets: usize, name: &str) -> PyResult<(usize, usize)> {
        let (r, c) = match shape {
            [] => (1, 1),
            [n] => (1, *n),
            [r, c] => (*r, *c),
            _ => (0, 0),
        };
        if (r == layers || r == 1) && (c == facets || c == 1) {
            return Ok((r, c));
        }
        let hint = if shape.len() == 1 && shape[0] == layers {
            " -- one value a layer is (layers, 1): values[:, None]"
        } else {
            ""
        };
        Err(pyo3::exceptions::PyValueError::new_err(format!(
            "{name} of shape {shape:?} does not broadcast to ({layers}, {facets}), layers by facets{hint}"
        )))
    }

    /// Numbers given together, broadcast as numpy broadcasts them, or a
    /// message naming the one that does not fit.
    fn broadcast<'a, const N: usize>(
        given: &'a [(&str, ndarray::ArrayD<Float>); N],
    ) -> PyResult<[ndarray::ArrayViewD<'a, Float>; N]> {
        let ndim = given.iter().map(|(_, a)| a.ndim()).max().unwrap_or(0);
        let mut shape = vec![1; ndim];
        for (name, a) in given {
            for (axis, &n) in shape.iter_mut().rev().zip(a.shape().iter().rev()) {
                if *axis == 1 {
                    *axis = n;
                } else if n != 1 && n != *axis {
                    return Err(pyo3::exceptions::PyValueError::new_err(format!(
                        "{name} of shape {:?} does not broadcast with the rest, {shape:?}",
                        a.shape()
                    )));
                }
            }
        }
        Ok(given.each_ref().map(|(_, a)| a.broadcast(shape.as_slice()).expect("a shape that broadcasts")))
    }

    /// Back to Python as it came: a number for numbers, an array for arrays.
    fn number_or_array(py: Python<'_>, a: ndarray::ArrayD<Float>) -> PyResult<Py<PyAny>> {
        if a.ndim() == 0 {
            let x = a.into_iter().next().unwrap_or_default();
            return Ok(x.into_pyobject(py)?.into_any().unbind());
        }
        Ok(a.into_pyarray(py).into_any().unbind())
    }

    /// The temperatures, to change in place, so of kalast's own float type
    /// already: there would be nothing to write back into otherwise. Checked
    /// here for a message that says so -- a float64 array's is otherwise
    /// "'ndarray' object is not an instance of 'ndarray'".
    pub(crate) fn temperatures<'py>(
        t: &Bound<'py, PyAny>,
    ) -> PyResult<numpy::PyReadwriteArray2<'py, Float>> {
        t.extract().map_err(|_| {
            let dtype = if std::mem::size_of::<Float>() == 8 { "float64" } else { "float32" };
            pyo3::exceptions::PyTypeError::new_err(format!(
                "t must be a writable {dtype} array of (layers, facets), \
                 as kalast.tpm.core.columns makes it"
            ))
        })
    }

    /// One value per facet, from an array of either float width or a list.
    pub(crate) fn per_facet(v: &Bound<'_, PyAny>, name: &str) -> PyResult<ndarray::Array1<Float>> {
        if let Ok(a) = v.extract::<PyReadonlyArray1<'_, f64>>() {
            return Ok(a.as_array().mapv(|x| x as Float));
        }
        if let Ok(a) = v.extract::<PyReadonlyArray1<'_, f32>>() {
            return Ok(a.as_array().mapv(|x| x as Float));
        }
        v.extract::<Vec<Float>>().map(ndarray::Array1::from).map_err(|_| {
            pyo3::exceptions::PyTypeError::new_err(format!(
                "{name} must be one number per facet: a 1-D array or a list"
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A facet tilted away from the Sun absorbs nothing. Negative insolation
    /// would drive night-side temperatures below the radiative balance rather
    /// than simply leaving them unforced.
    #[test]
    fn insolation_is_never_negative() {
        for cosi in [-1.0, -0.5, -1e-9] {
            assert_eq!(radiation_sun(1.0, cosi, 0.07), 0.0, "cosi={cosi}");
            assert_eq!(
                radiation_sun_reflected(0.5, 0.07, cosi, 1.0),
                0.0,
                "cosi={cosi}"
            );
        }
    }

    /// The clamp must not disturb the lit case.
    #[test]
    fn insolation_unchanged_when_lit() {
        let expected = crate::util::SOLAR_CONSTANT * (1.0 - 0.07) * 0.5 / 4.0;
        assert!((radiation_sun(2.0, 0.5, 0.07) - expected).abs() < 1e-6);
        assert!(radiation_sun(1.0, 1.0, 0.07) > 0.0);
    }

    fn surface(ti: Float) -> Properties {
        let mut p = Properties {
            albedo: 0.1,
            emissivity: 0.9,
            density: 2000.0,
            heat_capacity: 600.0,
            thermal_inertia: ti,
            ..Default::default()
        };
        p.compute_conductivity_diffusivity();
        p
    }

    /// A graded column of a material that changes with depth: the layers'
    /// depths, and the conductivity and density given at them, with the
    /// widths put in as `graded` puts them.
    #[test]
    fn a_graded_ground_takes_its_material_by_depth() {
        let prop = surface(100.0);
        let (dz, depth, ratio) = (2e-3, 0.5, 1.2);
        let (plain, widths) = Ground::graded(&prop, 2, dz, depth, ratio).unwrap();
        assert_eq!(widths, Ground::graded_widths(dz, depth, ratio).unwrap());
        let z = Ground::graded_depths(dz, depth, ratio).unwrap();
        assert_eq!((z[0], z.len()), (0.0, widths.len()));
        assert!((z[1] - dz).abs() < 1e-9 && (z[2] - 2.0 * dz).abs() < 1e-9, "the three top layers are dz apart");
        for i in 1..z.len() {
            assert!((z[i] - z[i - 1] - 0.5 * (widths[i - 1] + widths[i])).abs() < 1e-6 * z[i]);
        }
        assert!(z[z.len() - 1] > 0.8 * depth && widths.iter().sum::<Float>() >= depth);
        // The material's own values at each depth give `graded`'s arrays.
        let k = vec![prop.conductivity; z.len()];
        let rho = vec![prop.density; z.len()];
        let (same, _) = Ground::graded_with(&prop, 2, dz, depth, ratio, Some(&k), Some(&rho)).unwrap();
        assert_eq!((same.conductivity.clone(), same.density.clone()), (plain.conductivity.clone(), plain.density.clone()));
        // Denser and more conductive with depth: the widths are in them.
        let deep: Vec<Float> = z.iter().map(|z| prop.conductivity * (1.0 + 10.0 * z)).collect();
        let (g, _) = Ground::graded_with(&prop, 2, dz, depth, ratio, Some(&deep), None).unwrap();
        let last = z.len() - 1;
        assert!((g.conductivity[[last, 0]] / (deep[last] * dz / widths[last]) - 1.0).abs() < 1e-6);
        assert_eq!(g.density, plain.density);
        assert!(Ground::graded_with(&prop, 2, dz, depth, ratio, Some(&deep[1..]), None).is_err());
        assert!(Ground::graded_with(&prop, 2, dz, depth, ratio, None, Some(&vec![0.0; z.len()])).is_err());
        assert!(Ground::graded_depths(dz, dz, ratio).is_err());
    }

    /// An albedo that grows with the angle of incidence: the Moon's law at
    /// the angles where its formula is plain, the sunlight absorbed with
    /// it, and nothing changed without it.
    /// A threshold under the spacing of the temperature's own float cannot
    /// be met: the iterations ran out between two neighbouring floats and
    /// the balance was refused. It stops at the spacing now, on the root.
    #[test]
    fn newtons_method_stops_at_a_floats_spacing() {
        let se = 0.9 * crate::util::STEFAN_BOLTZMANN;
        let flux: Float = 1220.0;
        let exact = (flux as f64 / se as f64).powf(0.25);
        for threshold in [1e-1, 1e-4, 1e-6, 0.0] {
            let newton = Newton { threshold, iterations: 40 };
            let x = newton_balance(300.0, flux, se, 0.0, &Laws::NONE, 0.0, 0.0, newton).unwrap();
            let budget = if threshold > 1e-2 { 0.05 } else { 4.0 * (Float::EPSILON as f64) * exact };
            assert!((x as f64 - exact).abs() <= budget, "threshold {threshold}: {x} K for {exact} K");
        }
    }

    /// The Lommel-Seeliger law's albedo is the share of the sunlight such a surface sends back to the sky, its
    /// directional-hemispherical reflectance, `A0` at normal incidence: against the integral of the law over the
    /// sky, and its two ends.
    #[test]
    fn the_lommel_seeliger_albedo_is_what_the_law_sends_back() {
        let laws = Laws { lommel_seeliger: true, ..Laws::NONE };
        let a0 = 0.066 as Float;
        assert!((laws.albedo_at(a0, 1.0) - a0).abs() <= 2.0 * Float::EPSILON * a0);
        let grazing = laws.albedo_at(a0, 0.0) as f64;
        assert!((grazing - a0 as f64 / (1.0 - std::f64::consts::LN_2)).abs() < 1e-5, "{grazing}");
        // w = 2 A0 / (1 - ln 2); the sky's integral of (w / 4 pi) mu0 / (mu0 + mu) mu dOmega over mu0.
        let w = 2.0 * a0 as f64 / (1.0 - std::f64::consts::LN_2);
        for mu0 in [0.05f64, 0.3, 0.7, 0.95] {
            let n = 20000;
            let integral: f64 = (0..n).map(|k| {
                let mu = (k as f64 + 0.5) / n as f64;
                mu / (mu0 + mu)
            }).sum::<f64>() / n as f64;
            let want = w / 2.0 * integral;
            let got = laws.albedo_at(a0, mu0 as Float) as f64;
            assert!((got - want).abs() < 2e-5 * want, "cos i {mu0}: {got} for {want}");
        }
        // It takes the place of the Moon's law.
        let both = Laws { albedo: Laws::MOON_ALBEDO, lommel_seeliger: true, ..Laws::NONE };
        assert_eq!(both.albedo_at(a0, 0.5), laws.albedo_at(a0, 0.5));
    }

    /// The solar constant given for a step: kalast's own gives the same bits as before; another changes what a
    /// facet absorbs by its ratio, and the balanced surface with it; a series and a cycle give what they say.
    #[test]
    fn a_solar_constant_given_for_a_step() {
        let mut prop = surface(100.0);
        prop.albedo = 0.12;
        prop.laws.albedo = Laws::MOON_ALBEDO;
        let cosi = ndarray::array![1.0, 0.5, 0.1, -0.4];
        let s = crate::util::SOLAR_CONSTANT;
        let plain = insolation(1.2, cosi.view(), None, &prop).unwrap();
        assert_eq!(plain, insolation_with(s, 1.2, cosi.view(), None, &prop).unwrap());
        assert_eq!(insolation_with(2.0 * s, 1.2, cosi.view(), None, &prop).unwrap(), plain.mapv(|f| 2.0 * f));
        let cycle = insolation_with(s + 1.5, 1.2, cosi.view(), None, &prop).unwrap();
        for i in 0..3 {
            assert!((cycle[i] / plain[i] - (s + 1.5) / s).abs() < 1e-6, "{} for {}", cycle[i] / plain[i], (s + 1.5) / s);
        }
        assert!(insolation_with(-1.0, 1.2, cosi.view(), None, &prop).is_err() && insolation_with(Float::NAN, 1.2, cosi.view(), None, &prop).is_err());
        let dz = 1e-3;
        let (mut a, mut b, mut c) = (columns(10, 4, 250.0), columns(10, 4, 250.0), columns(10, 4, 250.0));
        solar_bc(a.view_mut(), 1.2, cosi.view(), &prop, dz).unwrap();
        solar_bc_with(b.view_mut(), s, 1.2, cosi.view(), &prop, dz).unwrap();
        solar_bc_with(c.view_mut(), s + 2.0, 1.2, cosi.view(), &prop, dz).unwrap();
        assert_eq!(a, b);
        assert!(c[[0, 0]] > a[[0, 0]] && c[[0, 3]] == a[[0, 3]], "{:?} against {:?}", c.row(0), a.row(0));

        // The solar constant through time.
        assert_eq!(SolarConstant::default().at(1e9), crate::util::SOLAR_CONSTANT as f64);
        let series = SolarConstant::series(vec![0.0, 10.0, 30.0], vec![1360.0, 1362.0, 1361.0]).unwrap();
        assert_eq!((series.at(-5.0), series.at(0.0), series.at(10.0), series.at(30.0), series.at(99.0)), (1360.0, 1360.0, 1362.0, 1361.0, 1361.0));
        assert!((series.at(5.0) - 1361.0).abs() < 1e-12 && (series.at(20.0) - 1361.5).abs() < 1e-12);
        assert!(SolarConstant::series(vec![0.0, 0.0], vec![1.0, 1.0]).is_err() && SolarConstant::series(vec![0.0], vec![]).is_err());
        assert!(SolarConstant::series(vec![], vec![]).is_err() && SolarConstant::series(vec![0.0], vec![-1.0]).is_err());
        let year = 365.25 * 86400.0;
        let cycle = SolarConstant::cycle(1361.4, 0.6, 11.0 * year, 5.0 * year).unwrap();
        assert!((cycle.at(5.0 * year) - 1360.8).abs() < 1e-9 && (cycle.at(10.5 * year) - 1362.0).abs() < 1e-9);
        assert!((cycle.at(7.75 * year) - 1361.4).abs() < 1e-9 && (cycle.at(-6.0 * year) - 1360.8).abs() < 1e-9);
        assert!(SolarConstant::cycle(1361.0, 1361.0, year, 0.0).is_err() && SolarConstant::cycle(1361.0, 0.5, 0.0, 0.0).is_err());
        assert!(SolarConstant::fixed(-1.0).is_err() && SolarConstant::fixed(1362.0).unwrap().at(0.0) == 1362.0);
    }

    /// Hapke's law: `A0` at normal incidence, `1 - gamma` at grazing, `1 - gamma H(mu)` with his approximate
    /// H-function between, growing with the angle; in place of the Moon's law; not with Lommel-Seeliger's.
    #[test]
    fn the_hapke_albedo_is_one_minus_gamma_h() {
        let laws = Laws { hapke: true, ..Laws::NONE };
        for a0 in [0.045 as Float, 0.1, 0.3] {
            assert!((laws.albedo_at(a0, 1.0) - a0).abs() <= 2.0 * Float::EPSILON * a0, "{a0}");
            let g = (1.0 - a0 as f64) / (1.0 + 2.0 * a0 as f64);
            let h = |x: f64| (1.0 + 2.0 * x) / (1.0 + 2.0 * g * x);
            let mut before = Float::INFINITY;
            for mu in [0.0f64, 0.05, 0.3, 0.7, 0.95, 1.0] {
                let got = laws.albedo_at(a0, mu as Float);
                let want = 1.0 - g * h(mu);
                assert!((got as f64 - want).abs() < 1e-6 * want.max(1e-3), "A0 {a0}, cos i {mu}: {got} for {want}");
                assert!(got < before, "A0 {a0}: not falling toward normal incidence at cos i {mu}");
                before = got;
            }
            assert!((laws.albedo_at(a0, 0.0) as f64 - (1.0 - g)).abs() < 1e-6, "{a0}");
        }
        assert!((laws.albedo_at(0.1, 0.0) - 0.25).abs() < 1e-6);
        assert_eq!(laws.albedo_at(0.0, 0.3), 0.0);
        assert_eq!(laws.albedo_at(1.0, 0.3), 1.0);
        // It takes the place of the Moon's law.
        let both = Laws { albedo: Laws::MOON_ALBEDO, hapke: true, ..Laws::NONE };
        assert_eq!(both.albedo_at(0.1, 0.5), laws.albedo_at(0.1, 0.5));
        // Not both laws at once.
        let mut l = Laws::NONE;
        assert!(l.set_hapke(true).is_ok() && l.set_lommel_seeliger(true).is_err() && l.hapke && !l.lommel_seeliger);
        assert!(l.set_hapke(false).is_ok() && l.set_lommel_seeliger(true).is_ok() && l.set_hapke(true).is_err() && !l.hapke);
    }

    #[test]
    fn the_albedo_follows_the_angle_of_incidence() {
        let mut laws = Laws::NONE;
        assert_eq!(laws.albedo_at(0.12, 0.3), 0.12);
        laws.albedo = Laws::MOON_ALBEDO;
        let at = |deg: Float| laws.albedo_at(0.12, deg.to_radians().cos());
        assert!((at(0.0) - 0.12).abs() < 1e-6);
        assert!((at(45.0) - (0.12 + 0.06 + 0.25 / 256.0)).abs() < 1e-5, "{}", at(45.0));
        assert!((at(90.0) - (0.12 + 0.06 * 8.0 + 0.25)).abs() < 1e-5, "{}", at(90.0));
        assert!(laws.set_albedo(Some([-0.1, 0.0])).is_err() && laws.set_albedo(None).is_ok());
        assert_eq!(laws, Laws::NONE);

        // The sunlight a facet absorbs: `radiation_sun` without a law, to the bit.
        let mut prop = surface(100.0);
        prop.albedo = 0.12;
        let cosi = ndarray::array![1.0, 0.5, 0.0, -0.4];
        let lit = ndarray::array![1.0, 0.5, 1.0, 1.0];
        let plain = insolation(1.2, cosi.view(), None, &prop).unwrap();
        for i in 0..4 {
            assert_eq!(plain[i], radiation_sun(1.2, cosi[i], 0.12));
        }
        prop.laws.albedo = Laws::MOON_ALBEDO;
        let lawful = insolation(1.2, cosi.view(), Some(lit.view()), &prop).unwrap();
        assert_eq!(lawful[0], plain[0], "at normal incidence the albedo is the one given");
        let a60: Float = 0.12 + 0.06 * (60.0 as Float / 45.0).powi(3) + 0.25 * (60.0 as Float / 90.0).powi(8);
        assert!((lawful[1] / (0.5 * radiation_sun(1.2, 0.5, a60)) - 1.0).abs() < 1e-5, "{}", lawful[1]);
        assert!(lawful[1] < 0.5 * plain[1], "a higher albedo at 60 degrees, and half the facet in shadow");
        assert_eq!((lawful[2], lawful[3]), (0.0, 0.0));

        // `solar_bc` balances that flux, for one material and for a ground with each facet's own albedo.
        let (layers, dz) = (8, 2e-3);
        let (mut a, mut b) = (columns(layers, 4, 220.0), columns(layers, 4, 220.0));
        solar_bc(a.view_mut(), 1.2, cosi.view(), &prop, dz).unwrap();
        flux_bc(b.view_mut(), insolation(1.2, cosi.view(), None, &prop).unwrap().view(), &prop, dz).unwrap();
        assert_eq!(a, b);
        let mut ground = Ground::new(&prop, layers, 4).unwrap();
        assert_eq!(ground.laws.albedo, Laws::MOON_ALBEDO, "a ground made from a material has its laws");
        ground.albedo = ndarray::array![0.05, 0.12, 0.2, 0.3];
        let per_facet = insolation(1.2, cosi.view(), None, &ground).unwrap();
        assert!(per_facet[0] > plain[0] && (per_facet[1] / lawful[1] - 2.0).abs() < 1e-5);
        let (mut a, mut b) = (columns(layers, 4, 220.0), columns(layers, 4, 220.0));
        solar_bc(a.view_mut(), 1.2, cosi.view(), &ground, dz).unwrap();
        flux_bc(b.view_mut(), per_facet.view(), &ground, dz).unwrap();
        assert_eq!(a, b);

        assert!(insolation(0.0, cosi.view(), None, &prop).is_err());
        assert!(insolation(1.0, cosi.view(), Some(ndarray::array![1.0].view()), &prop).is_err());
        assert!(insolation(1.0, cosi.view(), Some(ndarray::array![1.0, 1.5, 0.0, 0.0].view()), &prop).is_err());
    }

    /// Every facet at once is each column on its own: the same Newton
    /// balance at the surface, the same stencil below, to the bit.
    #[test]
    fn every_facet_at_once_is_each_column_alone() {
        let prop = surface(200.0);
        let (layers, facets, dz, dt) = (12, 5, 2e-3, 30.0);
        let mut t = columns(layers, facets, 0.0);
        for ((z, i), v) in t.indexed_iter_mut() {
            *v = 150.0 + 20.0 * i as Float + 3.0 * z as Float;
        }
        let cosi = ndarray::array![1.0, 0.5, 0.0, -0.3, 0.9];
        let before = t.clone();

        solar_bc(t.view_mut(), 1.2, cosi.view(), &prop, dz).unwrap();
        bottom_adiabatic(t.view_mut());
        heat_conduction(t.view_mut(), &prop, dt, dz).unwrap();

        let se = crate::util::STEFAN_BOLTZMANN * prop.emissivity;
        let r = stability(prop.diffusivity, dt, dz * dz);
        for i in 0..facets {
            let mut c = before.column(i).to_owned();
            let f = radiation_sun(1.2, cosi[i], prop.albedo);
            c[0] = newton_method(c[0], f, se, prop.conductivity, c[1], c[2], 2.0 * dz).unwrap();
            c[layers - 1] = c[layers - 2];
            let d = Array1::from_elem(layers, prop.diffusivity);
            let inner = conduction_1d(c.view(), d.view(), Array1::from_elem(layers - 2, r / prop.diffusivity).view());
            c.slice_mut(s![1..-1]).assign(&inner);
            for z in 0..layers {
                assert!((t[[z, i]] - c[z]).abs() <= 1e-4 * c[z], "facet {i} layer {z}: {} against {}", t[[z, i]], c[z]);
            }
        }
    }

    /// In sunlight that never changes, a column settles where the surface
    /// radiates what it absorbs, the same temperature all the way down: the
    /// adiabatic bottom lets nothing out.
    #[test]
    fn a_column_in_constant_sunlight_settles_at_radiative_balance() {
        let prop = surface(50.0);
        let (layers, dz) = (16, 1e-3);
        let dt = stability_maxdt(prop.diffusivity, dz * dz, 0.5);
        let balance = (radiation_sun(1.0, 1.0, prop.albedo)
            / (prop.emissivity * crate::util::STEFAN_BOLTZMANN))
            .powf(0.25);
        let mut t = columns(layers, 1, 200.0);
        let cosi = ndarray::array![1.0];
        for _ in 0..20_000 {
            solar_bc(t.view_mut(), 1.0, cosi.view(), &prop, dz).unwrap();
            bottom_adiabatic(t.view_mut());
            heat_conduction(t.view_mut(), &prop, dt, dz).unwrap();
        }
        for z in 0..layers {
            assert!((t[[z, 0]] - balance).abs() < 0.05, "layer {z}: {} K, balance {balance} K", t[[z, 0]]);
        }
    }

    /// A column on a spinning body's equator, spun up: over a rotation it
    /// radiates what it absorbed -- 0.0002 % apart -- the day's heat given
    /// back at night, and its bottom stirs only as much as the wave that
    /// reaches it.
    #[test]
    fn a_spinning_column_gives_back_what_it_absorbs() {
        let prop = surface(200.0);
        let period = 6.0 * 3600.0;
        let ls = super::super::properties::skin_depth_1(prop.diffusivity, period);
        let dz = ls / 8.0;
        let layers = (super::super::properties::skin_depth_2pi(prop.diffusivity, period) / dz).round() as usize + 1;
        let steps = (period / stability_maxdt(prop.diffusivity, dz * dz, 0.5)).ceil() as usize;
        let dt = period / steps as Float;

        let mut t = columns(layers, 1, 280.0);
        let mut cosi = ndarray::array![0.0];
        let (mut absorbed, mut emitted) = (0.0, 0.0);
        let (mut bottom_min, mut bottom_max) = (Float::MAX, Float::MIN);
        let (mut surf_min, mut surf_max) = (Float::MAX, Float::MIN);
        let spins = 40;
        for it in 0..spins * steps {
            cosi[0] = (2.0 * crate::util::PI * (it % steps) as Float / steps as Float).cos();
            solar_bc(t.view_mut(), 1.0, cosi.view(), &prop, dz).unwrap();
            bottom_adiabatic(t.view_mut());
            heat_conduction(t.view_mut(), &prop, dt, dz).unwrap();
            if it >= (spins - 1) * steps {
                surf_min = surf_min.min(t[[0, 0]]);
                surf_max = surf_max.max(t[[0, 0]]);
                absorbed += radiation_sun(1.0, cosi[0], prop.albedo);
                emitted += prop.emissivity * crate::util::STEFAN_BOLTZMANN * t[[0, 0]].powi(4);
                bottom_min = bottom_min.min(t[[layers - 1, 0]]);
                bottom_max = bottom_max.max(t[[layers - 1, 0]]);
            }
        }
        let gap = (emitted - absorbed) / absorbed;
        assert!(gap.abs() < 0.01, "emitted {emitted}, absorbed {absorbed}: {:.3} %", 100.0 * gap);
        // The wave arrives at the bottom e^-2pi of the surface's, and the wall
        // doubles it: 0.58 K of a 156 K day, where 0.64 K is measured.
        let (surface, bottom) = (surf_max - surf_min, bottom_max - bottom_min);
        let wave = 2.0 * (-2.0 * crate::util::PI).exp() * surface;
        assert!(bottom < 1.25 * wave, "the bottom swings {bottom} K, {wave} K expected of a {surface} K day");
    }

    /// A diurnal column of `surface(ti)`: its layer thickness, layer count
    /// and the steps of one rotation at the stable limit.
    fn diurnal(prop: &Properties, period: Float) -> (Float, usize) {
        let ls = super::super::properties::skin_depth_1(prop.diffusivity, period);
        let dz = ls / 8.0;
        let layers = (super::super::properties::skin_depth_2pi(prop.diffusivity, period) / dz).round() as usize + 1;
        (dz, layers)
    }

    /// The closed form against the day it averages: the incidence on ground
    /// at latitude `lat`, the Sun at `dec`, summed hour by hour over a spin
    /// while the Sun is up -- through the polar day and night, near their
    /// edges, and at the equator.
    #[test]
    fn a_latitude_gets_the_mean_of_its_day() {
        let hours = 20_000;
        for lat in [-90.0, -75.0, -65.5, -40.0, -10.0, 0.0, 10.0, 40.0, 64.0, 66.0, 80.0, 90.0_f64] {
            for dec in [-25.0, 0.0, 10.0, 25.0, 60.0_f64] {
                let (phi, delta) = (lat.to_radians(), dec.to_radians());
                let day = (0..hours)
                    .map(|k| {
                        let h = std::f64::consts::PI * (2.0 * (k as f64 + 0.5) / hours as f64 - 1.0);
                        (phi.sin() * delta.sin() + phi.cos() * delta.cos() * h.cos()).max(0.0)
                    })
                    .sum::<f64>()
                    / hours as f64;
                let mean = mean_incidence(phi as Float, delta as Float) as f64;
                assert!((mean - day).abs() < 1e-5, "lat {lat} dec {dec}: {mean} against {day}");
            }
        }
        // The equator at an equinox, and a pole in its day and in its night.
        let (pi, dec) = (crate::util::PI, (25.0 as Float).to_radians());
        assert!((mean_incidence(0.0, 0.0) - 1.0 / pi).abs() < 1e-6);
        assert!((mean_incidence(pi / 2.0, dec) - dec.sin()).abs() < 1e-6);
        assert_eq!(mean_incidence(-pi / 2.0, dec), 0.0);
    }

    /// Over a whole sphere, each latitude weighed by its area, a quarter of
    /// the sunlight whatever the tilt: the obliquity shares it out otherwise
    /// and loses none. 1/4 is the ratio a whole sphere's effective
    /// temperature takes.
    #[test]
    fn a_sphere_gets_a_quarter_whatever_the_tilt() {
        let bands = 20_000;
        let dlat = crate::util::PI / bands as Float;
        for dec in [0.0, 10.0, 25.0, 45.0, 80.0 as Float] {
            let dec = dec.to_radians();
            let sphere = (0..bands)
                .map(|k| {
                    let lat = -crate::util::PI / 2.0 + (k as Float + 0.5) * dlat;
                    (mean_incidence(lat, dec) * lat.cos() * dlat) as f64
                })
                .sum::<f64>()
                / 2.0;
            assert!((sphere - 0.25).abs() < 1e-5, "dec {}: {sphere}", dec.to_degrees());
        }
    }

    /// A column at latitude 60, the Sun 25 degrees north of the equator,
    /// spun until its days repeat, radiates on average what its latitude's
    /// mean sunlight brings: as a surface at the effective temperature
    /// `mean_incidence` gives it, 309.00 K against 308.99, a thousandth of
    /// a kelvin apart -- the start a script gives each column.
    #[test]
    fn a_latitude_radiates_its_mean_sunlight() {
        let prop = surface(200.0);
        let period = 6.0 * 3600.0;
        let (dz, layers) = diurnal(&prop, period);
        let steps = (period / stability_maxdt(prop.diffusivity, dz * dz, 0.5)).ceil() as usize;
        let dt = period / steps as Float;
        let (lat, dec) = ((60.0 as Float).to_radians(), (25.0 as Float).to_radians());
        let start = effective_temperature(1.0, mean_incidence(lat, dec), prop.albedo, prop.emissivity);

        let mut t = columns(layers, 1, start);
        let mut cosi = ndarray::array![0.0];
        let mut emitted = 0.0;
        let spins = 40;
        for it in 0..spins * steps {
            let h = 2.0 * crate::util::PI * (it % steps) as Float / steps as Float;
            cosi[0] = lat.sin() * dec.sin() + lat.cos() * dec.cos() * h.cos();
            solar_bc(t.view_mut(), 1.0, cosi.view(), &prop, dz).unwrap();
            bottom_adiabatic(t.view_mut());
            heat_conduction(t.view_mut(), &prop, dt, dz).unwrap();
            if it >= (spins - 1) * steps {
                emitted += prop.emissivity * crate::util::STEFAN_BOLTZMANN * t[[0, 0]].powi(4) / steps as Float;
            }
        }
        let radiates = (emitted / (prop.emissivity * crate::util::STEFAN_BOLTZMANN)).powf(0.25);
        assert!(
            (radiates - start).abs() < 1e-3 * start,
            "radiates as {radiates} K, its latitude's effective temperature {start} K"
        );
    }

    /// One material in a `Ground` steps as its `Properties` do: the
    /// conservative stencil and the surface per facet reduce to the uniform
    /// ones, to the rounding of a float.
    #[test]
    fn a_ground_of_one_material_steps_as_its_properties() {
        let prop = surface(200.0);
        let (dz, layers) = diurnal(&prop, 6.0 * 3600.0);
        let facets = 4;
        let ground = Ground::new(&prop, layers, facets).unwrap();
        let dt = stability_maxdt(prop.diffusivity, dz * dz, 0.5);
        let limit = ground.stability_maxdt(dz, 0.5).unwrap();
        assert!((limit - dt).abs() <= 1e-4 * dt, "{limit} against {dt}");

        let mut a = columns(layers, facets, 260.0);
        let mut b = a.clone();
        for step in 0..500 {
            let phase = step as Float * 0.05;
            let cosi = ndarray::Array1::from_iter((0..facets).map(|f| (phase + f as Float).cos()));
            solar_bc(a.view_mut(), 1.0, cosi.view(), &prop, dz).unwrap();
            bottom_adiabatic(a.view_mut());
            heat_conduction(a.view_mut(), &prop, dt, dz).unwrap();
            solar_bc(b.view_mut(), 1.0, cosi.view(), &ground, dz).unwrap();
            bottom_adiabatic(b.view_mut());
            heat_conduction(b.view_mut(), &ground, dt, dz).unwrap();
        }
        let worst = (&a - &b).mapv(Float::abs).fold(0.0 as Float, |m, &x| m.max(x));
        assert!(worst < 1e-2, "{worst} K apart after 500 steps");
    }

    /// Each facet takes its own albedo and emissivity: a column in a
    /// `Ground` is the one its facet's `Properties` would give.
    #[test]
    fn each_facet_takes_its_own_surface() {
        let prop = surface(200.0);
        let (dz, layers) = diurnal(&prop, 6.0 * 3600.0);
        let dt = stability_maxdt(prop.diffusivity, dz * dz, 0.5);
        let mut ground = Ground::new(&prop, layers, 2).unwrap();
        ground.albedo = ndarray::array![0.05, 0.3];
        ground.emissivity = ndarray::array![0.95, 0.95];
        let mut t = columns(layers, 2, 270.0);
        let cosi = ndarray::array![0.9, 0.9];
        let mut alone: Vec<_> = (0..2).map(|_| columns(layers, 1, 270.0)).collect();
        let own: Vec<_> = (0..2)
            .map(|f| Properties { albedo: ground.albedo[f], emissivity: ground.emissivity[f], ..prop.clone() })
            .collect();
        for _ in 0..300 {
            solar_bc(t.view_mut(), 1.0, cosi.view(), &ground, dz).unwrap();
            heat_conduction(t.view_mut(), &ground, dt, dz).unwrap();
            for f in 0..2 {
                solar_bc(alone[f].view_mut(), 1.0, cosi.slice(s![f..f + 1]), &own[f], dz).unwrap();
                heat_conduction(alone[f].view_mut(), &own[f], dt, dz).unwrap();
            }
        }
        for f in 0..2 {
            let d = (&t.column(f) - &alone[f].column(0)).mapv(Float::abs).fold(0.0 as Float, |m, &x| m.max(x));
            assert!(d < 1e-2, "facet {f}: {d} K from its own Properties");
        }
        assert!(t[[0, 0]] > t[[0, 1]] + 10.0, "the darker facet is warmer: {} {}", t[[0, 0]], t[[0, 1]]);
    }

    /// A pseudo-random ground of three materials a layer, different under
    /// every facet.
    fn mixed(layers: usize, facets: usize) -> Ground {
        let prop = surface(200.0);
        let mut g = Ground::new(&prop, layers, facets).unwrap();
        let r = |i: usize, f: usize, k: usize| (((i * 7 + f * 13 + k * 3) % 11) as Float) / 10.0;
        for ((i, f), v) in g.conductivity.indexed_iter_mut() {
            *v *= 0.1 + 2.0 * r(i, f, 1);
        }
        for ((i, f), v) in g.density.indexed_iter_mut() {
            *v *= 0.5 + r(i, f, 2);
        }
        for ((i, f), v) in g.heat_capacity.indexed_iter_mut() {
            *v *= 0.5 + r(i, f, 3);
        }
        g
    }

    /// The conservative form: over a step, the heat the interior of a column
    /// gains is what crosses its top boundary less what crosses its bottom
    /// one -- whatever the materials between, none of it made or lost where
    /// they change.
    #[test]
    fn the_interior_gains_what_crosses_its_ends() {
        let (layers, facets, dz) = (12, 3, 2e-3);
        let g = mixed(layers, facets);
        let dt = 0.9 * g.stability_maxdt(dz, 0.5).unwrap();
        let mut t = columns(layers, facets, 0.0);
        for ((i, f), v) in t.indexed_iter_mut() {
            *v = 200.0 + 60.0 * ((i * 5 + f) as Float * 0.7).sin();
        }
        let before = t.clone();
        heat_conduction(t.view_mut(), &g, dt, dz).unwrap();
        let k = |i: usize, f: usize| harmonic(g.conductivity[[i, f]], g.conductivity[[i + 1, f]]);
        for f in 0..facets {
            let gain: Float = (1..layers - 1)
                .map(|i| g.density[[i, f]] * g.heat_capacity[[i, f]] * (t[[i, f]] - before[[i, f]]) * dz)
                .sum();
            let (n, b) = (layers - 1, &before);
            let across = dt * (k(0, f) * (b[[0, f]] - b[[1, f]]) - k(n - 1, f) * (b[[n - 1, f]] - b[[n, f]])) / dz;
            let scale: Float = (1..layers - 1)
                .map(|i| (g.density[[i, f]] * g.heat_capacity[[i, f]] * (t[[i, f]] - before[[i, f]]) * dz).abs())
                .sum();
            assert!((gain - across).abs() <= 1e-4 * scale, "facet {f}: gained {gain}, {across} crossed");
        }
    }

    /// Two materials in series, the column's ends held: it settles with one
    /// heat flow through both, `dT / sum(dz / k)` -- continuous across the
    /// boundary where a diffusivity per layer would break it.
    #[test]
    fn two_materials_in_series_carry_one_flux() {
        let prop = surface(200.0);
        let (layers, dz) = (21, 1e-3);
        let mut g = Ground::new(&prop, layers, 1).unwrap();
        g.conductivity.slice_mut(s![..10, ..]).fill(prop.conductivity);
        g.conductivity.slice_mut(s![10.., ..]).fill(10.0 * prop.conductivity);
        let dt = g.stability_maxdt(dz, 0.5).unwrap();
        let mut t = columns(layers, 1, 250.0);
        for _ in 0..200_000 {
            t[[0, 0]] = 300.0;
            t[[layers - 1, 0]] = 200.0;
            heat_conduction(t.view_mut(), &g, dt, dz).unwrap();
        }
        let k = |i: usize| harmonic(g.conductivity[[i, 0]], g.conductivity[[i + 1, 0]]);
        let flow: Vec<Float> = (0..layers - 1).map(|i| k(i) * (t[[i, 0]] - t[[i + 1, 0]]) / dz).collect();
        let series = 100.0 / (0..layers - 1).map(|i| dz / k(i)).sum::<Float>();
        for (i, q) in flow.iter().enumerate() {
            assert!((q - series).abs() <= 1e-3 * series, "boundary {i}: {q} W/m2 where the series carries {series}");
        }
        // A layer of the fluffy half drops ten times what one of the other
        // does: ten times the resistance, the same flow.
        let ratio = (t[[0, 0]] - t[[1, 0]]) / (t[[layers - 2, 0]] - t[[layers - 1, 0]]);
        assert!((ratio - 10.0).abs() < 0.01, "{ratio}: {:?}", t.column(0));
    }

    /// A property given once, or a row or a column, steps as the full array
    /// holding the same values does -- to the bit.
    #[test]
    fn a_property_given_once_steps_as_one_given_everywhere() {
        let prop = surface(200.0);
        let (layers, facets, dz) = (10, 3, 2e-3);
        let profile = ndarray::Array2::from_shape_fn((layers, 1), |(i, _)| prop.conductivity * (1.0 + i as Float));
        let across = ndarray::Array2::from_shape_fn((1, facets), |(_, f)| prop.density * (1.0 + 0.1 * f as Float));
        let compact = Ground {
            albedo: ndarray::array![0.2],
            emissivity: ndarray::array![0.9, 0.8, 0.7],
            conductivity: profile.clone(),
            density: across.clone(),
            heat_capacity: ndarray::array![[prop.heat_capacity]],
            ..Ground::new(&prop, layers, facets).unwrap()
        };
        let mut full = Ground::new(&prop, layers, facets).unwrap();
        full.albedo.fill(0.2);
        full.emissivity = ndarray::array![0.9, 0.8, 0.7];
        full.conductivity.assign(&profile);
        full.density.assign(&across);
        let dt = full.stability_maxdt(dz, 0.5).unwrap();
        assert_eq!(compact.stability_maxdt(dz, 0.5).unwrap(), dt);
        let mut a = columns(layers, facets, 280.0);
        let mut b = a.clone();
        let cosi = ndarray::array![1.0, 0.6, 0.2];
        for _ in 0..50 {
            solar_bc(a.view_mut(), 1.0, cosi.view(), &full, dz).unwrap();
            heat_conduction(a.view_mut(), &full, dt, dz).unwrap();
            solar_bc(b.view_mut(), 1.0, cosi.view(), &compact, dz).unwrap();
            heat_conduction(b.view_mut(), &compact, dt, dz).unwrap();
        }
        assert_eq!(a, b);
    }

    /// A column under a fluffy top layer, spun up on the equator: over a
    /// rotation it still radiates what it absorbs.
    #[test]
    fn a_layered_spinning_column_gives_back_what_it_absorbs() {
        let prop = surface(200.0);
        let period = 6.0 * 3600.0;
        let (dz, layers) = diurnal(&prop, period);
        let mut g = Ground::new(&prop, layers, 1).unwrap();
        g.conductivity.slice_mut(s![..6, ..]).mapv_inplace(|k| k / 10.0);
        let steps = (period / g.stability_maxdt(dz, 0.5).unwrap()).ceil() as usize;
        let dt = period / steps as Float;
        let mut t = columns(layers, 1, 280.0);
        let mut cosi = ndarray::array![0.0];
        let (mut absorbed, mut emitted) = (0.0, 0.0);
        let spins = 40;
        for it in 0..spins * steps {
            cosi[0] = (2.0 * crate::util::PI * (it % steps) as Float / steps as Float).cos();
            solar_bc(t.view_mut(), 1.0, cosi.view(), &g, dz).unwrap();
            bottom_adiabatic(t.view_mut());
            heat_conduction(t.view_mut(), &g, dt, dz).unwrap();
            if it >= (spins - 1) * steps {
                absorbed += radiation_sun(1.0, cosi[0], prop.albedo);
                emitted += prop.emissivity * crate::util::STEFAN_BOLTZMANN * t[[0, 0]].powi(4);
            }
        }
        let gap = (emitted - absorbed) / absorbed;
        assert!(gap.abs() < 0.01, "emitted {emitted}, absorbed {absorbed}: {:.3} %", 100.0 * gap);
    }

    /// A graded column -- 8 mm at the top, each layer 20 % thicker, down to
    /// 2 pi yearly skin depths -- follows a spinning surface as a fine column
    /// of equal layers does: the last day's curve within half a kelvin, in
    /// 36 layers where equal ones 8 mm thick would take 2,500 to reach the
    /// same depth. Asked for as the logo's seasons with the body spinning,
    /// the day and the year in one column.
    #[test]
    fn a_graded_column_follows_the_day_as_a_fine_one() {
        let prop = surface(800.0);
        let (day, year) = (8136.0, 769.0 * 86400.0);
        let dz = super::super::properties::skin_depth_1(prop.diffusivity, day) / 4.0;
        let depth = super::super::properties::skin_depth_2pi(prop.diffusivity, year);
        let (graded, widths) = Ground::graded(&prop, 1, dz, depth, 1.2).unwrap();
        assert_eq!(&widths[..3], &[dz; 3], "the top three even, for the surface's gradient");
        assert!(widths.len() < 40 && widths.iter().sum::<Float>() >= depth, "{} layers", widths.len());

        // The day's curve at the surface, the last of 20, `n` points.
        let last_day = |steps: usize, mut step: Box<dyn FnMut(&mut Array2<Float>, &Array1<Float>)>, layers: usize| {
            let mut t = columns(layers, 1, 180.0);
            let mut curve = Vec::new();
            for k in 0..20 * steps {
                let cosi = ndarray::array![(2.0 * crate::util::PI * (k % steps) as Float / steps as Float).cos()];
                step(&mut t, &cosi);
                if k >= 19 * steps {
                    curve.push(t[[0, 0]]);
                }
            }
            curve
        };
        let steps = (day / graded.stability_maxdt(dz, 0.5).unwrap()).ceil() as usize;
        let dt = day / steps as Float;
        let got = last_day(
            steps,
            Box::new(|t, cosi| {
                solar_bc(t.view_mut(), 1.6, cosi.view(), &graded, dz).unwrap();
                bottom_adiabatic(t.view_mut());
                heat_conduction(t.view_mut(), &graded, dt, dz).unwrap();
            }),
            widths.len(),
        );
        let fine_dz = dz / 2.0;
        let fine_steps = (day / stability_maxdt(prop.diffusivity, fine_dz * fine_dz, 0.5)).ceil() as usize;
        let fine_dt = day / fine_steps as Float;
        let fine = last_day(
            fine_steps,
            Box::new(|t, cosi| {
                solar_bc(t.view_mut(), 1.6, cosi.view(), &prop, fine_dz).unwrap();
                bottom_adiabatic(t.view_mut());
                heat_conduction(t.view_mut(), &prop, fine_dt, fine_dz).unwrap();
            }),
            (1.0 / fine_dz).round() as usize + 1,
        );
        let at = |curve: &[Float], x: Float| curve[((x * curve.len() as Float) as usize).min(curve.len() - 1)];
        let worst = (0..100)
            .map(|i| (at(&got, i as Float / 100.0) - at(&fine, i as Float / 100.0)).abs())
            .fold(0.0, Float::max);
        assert!(worst < 0.5, "the day's surface {worst} K from the fine column's");
    }

    /// At ratio 1 a graded column is equal layers, and steps as the uniform
    /// `Ground` of the same properties does.
    #[test]
    fn a_graded_column_at_ratio_one_is_the_uniform_one() {
        let prop = surface(200.0);
        let (dz, layers) = diurnal(&prop, 6.0 * 3600.0);
        let (graded, widths) = Ground::graded(&prop, 2, dz, dz * (layers as Float - 0.5), 1.0).unwrap();
        assert_eq!(widths.len(), layers);
        let uniform = Ground::new(&prop, layers, 2).unwrap();
        let dt = uniform.stability_maxdt(dz, 0.5).unwrap();
        let (mut a, mut b) = (columns(layers, 2, 250.0), columns(layers, 2, 250.0));
        let cosi = ndarray::array![1.0, 0.3];
        for _ in 0..200 {
            for (t, g) in [(&mut a, &graded), (&mut b, &uniform)] {
                solar_bc(t.view_mut(), 1.0, cosi.view(), g, dz).unwrap();
                bottom_adiabatic(t.view_mut());
                heat_conduction(t.view_mut(), g, dt, dz).unwrap();
            }
        }
        let worst = (&a - &b).iter().fold(0.0 as Float, |m, d| m.max(d.abs()));
        assert!(worst < 1e-3, "{worst} K apart");
    }

    /// What cannot be graded is refused: no thickness, layers thinning with
    /// depth, a column shallower than its three even top layers.
    #[test]
    fn a_graded_column_refuses_what_it_cannot_grade() {
        let prop = surface(200.0);
        for (dz, depth, ratio) in [(0.0, 1.0, 1.2), (0.01, 1.0, 0.9), (0.01, 0.02, 1.2), (0.01, Float::INFINITY, 1.2)] {
            assert!(Ground::graded(&prop, 1, dz, depth, ratio).is_err(), "dz {dz} depth {depth} ratio {ratio}");
        }
    }

    #[test]
    fn a_ground_refuses_what_would_blow_up_or_does_not_fit() {
        let prop = surface(200.0);
        let (layers, facets, dz) = (8, 3, 1e-3);
        let mut g = Ground::new(&prop, layers, facets).unwrap();
        let mut t = columns(layers, facets, 250.0);
        let limit = g.stability_maxdt(dz, 0.5).unwrap();
        assert!(heat_conduction(t.view_mut(), &g, limit, dz).is_ok(), "at the limit");
        let err = heat_conduction(t.view_mut(), &g, 1.01 * limit, dz).unwrap_err();
        assert!(err.to_string().contains("stability_maxdt"), "{err}");

        g.conductivity = ndarray::Array2::from_elem((layers + 1, facets), prop.conductivity);
        let err = heat_conduction(t.view_mut(), &g, limit, dz).unwrap_err();
        assert!(err.to_string().contains("does not broadcast"), "{err}");
        g.conductivity = ndarray::Array2::from_elem((1, 1), prop.conductivity);
        g.albedo = ndarray::Array1::zeros(facets + 1);
        let err = solar_bc(t.view_mut(), 1.0, ndarray::Array1::zeros(facets).view(), &g, dz).unwrap_err();
        assert!(err.to_string().contains("albedo"), "{err}");

        let raw = Properties { conductivity: 0.0, ..prop };
        assert!(Ground::new(&raw, layers, facets).unwrap_err().to_string().contains("compute_conductivity_diffusivity"));
    }

    #[test]
    fn conduction_refuses_what_would_blow_up_or_do_nothing() {
        let prop = surface(200.0);
        let dz = 1e-3;
        let limit = stability_maxdt(prop.diffusivity, dz * dz, 0.5);
        let mut t = columns(8, 3, 250.0);
        assert!(heat_conduction(t.view_mut(), &prop, limit, dz).is_ok(), "at the limit");
        let err = heat_conduction(t.view_mut(), &prop, 1.01 * limit, dz).unwrap_err();
        assert!(err.to_string().contains("stability_maxdt"), "{err}");

        let raw = Properties { thermal_inertia: 200.0, ..surface(200.0) };
        let raw = Properties { diffusivity: 0.0, ..raw };
        let err = heat_conduction(t.view_mut(), &raw, 1.0, dz).unwrap_err();
        assert!(err.to_string().contains("compute_conductivity_diffusivity"), "{err}");

        let err = solar_bc(t.view_mut(), 1.0, ndarray::array![1.0, 0.0].view(), &prop, dz).unwrap_err();
        assert!(err.to_string().contains("2 cosines of incidence for 3 facets"), "{err}");
    }

    /// The bottom of a graded column a third of a kelvin warmer than the
    /// layers above, its surface held: the thick layers step by millionths
    /// of a kelvin, under half the spacing of float32 at 234 K. With the
    /// `Ground`'s remainder they settle as the same column does in float64;
    /// in float32 without it nothing moves at all -- the logo's columns,
    /// frozen below 5 m.
    #[test]
    fn a_graded_columns_thick_layers_settle_as_in_float64() {
        let prop = surface(200.0);
        let dz = 2e-3;
        let (ground, widths) = Ground::graded(&prop, 1, dz, 1000.0 * dz, 2.0).unwrap();
        let layers = widths.len();
        let dt = ground.stability_maxdt(dz, 0.5).unwrap();
        let start = |l: usize| if l >= layers - 2 { 234.0 } else { 233.7 };
        let mut t = Array2::from_shape_fn((layers, 1), |(l, _)| start(l) as Float);
        let mut plain = t.clone();
        // The same conservative step in float64, from the ground's own
        // coefficients.
        let mut reference: Vec<f64> = (0..layers).map(start).collect();
        let k: Vec<f64> = (0..layers).map(|l| ground.conductivity[[l, 0]] as f64).collect();
        let rhoc: Vec<f64> = (0..layers).map(|l| (ground.density[[l, 0]] * ground.heat_capacity[[0, 0]]) as f64).collect();
        let harmonic64 = |a: f64, b: f64| 2.0 * a * b / (a + b);
        let dtdz2 = dt as f64 / (dz as f64 * dz as f64);
        for _ in 0..40_000 {
            heat_conduction(t.view_mut(), &ground, dt, dz).unwrap();
            bottom_adiabatic(t.view_mut());
            heat_conduction(plain.view_mut(), GroundView { remainder: None, ..ground.view() }, dt, dz).unwrap();
            bottom_adiabatic(plain.view_mut());
            let old = reference.clone();
            for l in 1..layers - 1 {
                let up = harmonic64(k[l - 1], k[l]) * (old[l - 1] - old[l]);
                let down = harmonic64(k[l], k[l + 1]) * (old[l + 1] - old[l]);
                reference[l] = old[l] + dtdz2 / rhoc[l] * (up + down);
            }
            reference[layers - 1] = reference[layers - 2];
        }
        let deepest = layers - 2;
        let moved = 234.0 - reference[deepest];
        assert!(moved > 0.03, "float64 moved it {moved} K: nothing to carry");
        // The thin layers, stepping by a sixteenth or more of the
        // differences around them, keep float32's own rounding.
        for l in 0..layers {
            let off = (t[[l, 0]] as f64 - reference[l]).abs();
            assert!(off < 1e-3, "layer {l}: {} K where float64 has {} K", t[[l, 0]], reference[l]);
        }
        if std::mem::size_of::<Float>() == 4 {
            assert_eq!(plain[[deepest, 0]], 234.0, "float32 alone moved it: no freeze to show");
        }
    }

    /// One `Ground` stepping two bodies' temperatures carries each one's
    /// remainder apart: the same, to the bit, as a `Ground` each.
    #[test]
    fn a_ground_carries_each_arrays_remainder_apart() {
        let prop = surface(200.0);
        let dz = 2e-3;
        let (shared, _) = Ground::graded(&prop, 2, dz, 1000.0 * dz, 2.0).unwrap();
        let (own_a, own_b) = (shared.clone(), shared.clone());
        let dt = shared.stability_maxdt(dz, 0.5).unwrap();
        let layers = shared.dim().0;
        let start = |warm: Float| {
            Array2::from_shape_fn((layers, 2), |(l, f)| 233.7 + if l >= layers - 2 { warm + 0.1 * f as Float } else { 0.0 })
        };
        let (mut a, mut b) = (start(0.3), start(-0.2));
        let (mut a_own, mut b_own) = (a.clone(), b.clone());
        for _ in 0..5_000 {
            for (t, g) in [(&mut a, &shared), (&mut b, &shared), (&mut a_own, &own_a), (&mut b_own, &own_b)] {
                heat_conduction(t.view_mut(), g, dt, dz).unwrap();
                bottom_adiabatic(t.view_mut());
            }
        }
        assert_eq!(a, a_own);
        assert_eq!(b, b_own);
        assert!(a != start(0.3), "nothing moved: no remainder to keep apart");
    }

    /// `flux_bc` given the sunlight that `solar_bc` computes is `solar_bc`,
    /// to the bit: for a body's properties and for a `Ground` with each
    /// facet's own albedo and emissivity.
    #[test]
    fn flux_bc_given_the_sunlight_is_solar_bc() {
        let prop = surface(200.0);
        let (layers, facets, dz, dau) = (8, 5, 2e-3, 1.3);
        let mut start = columns(layers, facets, 0.0);
        for ((z, i), v) in start.indexed_iter_mut() {
            *v = 180.0 + 25.0 * i as Float - 2.0 * z as Float;
        }
        let cosi = ndarray::array![1.0, 0.5, 0.0, -0.3, 0.9];

        let flux = cosi.mapv(|c| radiation_sun(dau, c, prop.albedo));
        let (mut a, mut b) = (start.clone(), start.clone());
        solar_bc(a.view_mut(), dau, cosi.view(), &prop, dz).unwrap();
        flux_bc(b.view_mut(), flux.view(), &prop, dz).unwrap();
        assert_eq!(a, b);
        assert!(a != start, "the surfaces moved");

        let mut g = Ground::new(&prop, layers, facets).unwrap();
        g.albedo = ndarray::array![0.05, 0.1, 0.2, 0.3, 0.4];
        g.emissivity = ndarray::array![0.8, 0.85, 0.9, 0.95, 1.0];
        let flux = Zip::from(&cosi).and(&g.albedo).map_collect(|&c, &albedo| radiation_sun(dau, c, albedo));
        let (mut a, mut b) = (start.clone(), start.clone());
        solar_bc(a.view_mut(), dau, cosi.view(), &g, dz).unwrap();
        flux_bc(b.view_mut(), flux.view(), &g, dz).unwrap();
        assert_eq!(a, b);
    }

    /// The balance holds for the flux given: what is absorbed is radiated or
    /// conducted, within what Newton's threshold leaves; more flux is a
    /// warmer surface; and only the surfaces change.
    #[test]
    fn flux_bc_balances_the_flux_it_is_given() {
        let prop = surface(200.0);
        let (layers, facets, dz) = (6, 3, 2e-3);
        let start = columns(layers, facets, 250.0);
        let flux = ndarray::array![0.0, 400.0, 1200.0];
        let mut t = start.clone();
        flux_bc(t.view_mut(), flux.view(), &prop, dz).unwrap();

        let se = crate::util::STEFAN_BOLTZMANN * prop.emissivity;
        for i in 0..facets {
            let (t0, t1, t2) = (t[[0, i]], t[[1, i]], t[[2, i]]);
            let set3 = se * t0.powi(3);
            let residual = newton_method_fn(t0, flux[i], set3, prop.conductivity, t1, t2, 2.0 * dz);
            let slope = newton_method_dfn(set3, prop.conductivity, 2.0 * dz).abs();
            assert!(
                residual.abs() <= slope * crate::util::NEWTON_METHOD_THRESHOLD,
                "facet {i}: {residual} W/m2 left over"
            );
        }
        assert!(t[[0, 0]] < t[[0, 1]] && t[[0, 1]] < t[[0, 2]], "{:?}", t.row(0));
        assert_eq!(t.slice(s![1.., ..]), start.slice(s![1.., ..]));
    }

    #[test]
    fn flux_bc_refuses_a_flux_that_cannot_be() {
        let prop = surface(200.0);
        let dz = 1e-3;
        let mut t = columns(8, 3, 250.0);
        let err = flux_bc(t.view_mut(), ndarray::array![1.0, 0.0].view(), &prop, dz).unwrap_err();
        assert!(err.to_string().contains("2 absorbed fluxes for 3 facets"), "{err}");
        let err = flux_bc(t.view_mut(), ndarray::array![1.0, -2.0, 0.0].view(), &prop, dz).unwrap_err();
        assert!(err.to_string().contains("facet 1"), "{err}");
        let err = flux_bc(t.view_mut(), ndarray::array![1.0, 2.0, Float::NAN].view(), &prop, dz).unwrap_err();
        assert!(err.to_string().contains("facet 2"), "{err}");
        assert_eq!(t, columns(8, 3, 250.0), "an error changes nothing");
    }
    /// No heat flow at the bottom is the adiabatic bottom, to the bit; and a
    /// column in the steady state of a heat flow `q`, `T = T0 + q z / k`,
    /// stays there under conduction and `bottom_flux`.
    #[test]
    fn bottom_flux_holds_the_gradient_of_its_heat_flow() {
        let prop = surface(200.0);
        let (layers, facets, dz, q) = (12, 3, 2e-3, 0.018);
        let mut a = columns(layers, facets, 0.0);
        for ((z, i), v) in a.indexed_iter_mut() {
            *v = 200.0 + 10.0 * i as Float + 3.0 * z as Float;
        }
        let mut b = a.clone();
        bottom_adiabatic(a.view_mut());
        bottom_flux(b.view_mut(), 0.0, &prop, dz).unwrap();
        assert_eq!(a, b);

        let slope = q * dz / prop.conductivity;
        let mut t = columns(layers, facets, 0.0);
        for ((z, i), v) in t.indexed_iter_mut() {
            *v = 250.0 + 5.0 * i as Float + slope * z as Float;
        }
        let start = t.clone();
        let dt = stability_maxdt(prop.diffusivity, dz * dz, 0.2);
        for _ in 0..200 {
            heat_conduction(t.view_mut(), &prop, dt, dz).unwrap();
            bottom_flux(t.view_mut(), q, &prop, dz).unwrap();
        }
        let worst = (&t - &start).mapv(Float::abs).fold(0.0, |m: Float, v| m.max(*v));
        assert!(worst < 1e-9, "the steady profile moved by {worst} K");
        assert!((t[[layers - 1, 0]] - t[[layers - 2, 0]] - slope).abs() < 8.0 * 300.0 * Float::EPSILON);

        // A `Ground` of the same material gives the same base.
        let ground = Ground::new(&prop, layers, facets).unwrap();
        let mut g = start.clone();
        bottom_flux(g.view_mut(), q, &ground, dz).unwrap();
        let mut p = start.clone();
        bottom_flux(p.view_mut(), q, &prop, dz).unwrap();
        let worst = (&g - &p).mapv(Float::abs).fold(0.0, |m: Float, v| m.max(*v));
        assert!(worst < 8.0 * 300.0 * Float::EPSILON, "{worst}");
    }

    #[test]
    fn bottom_flux_refuses_what_cannot_be() {
        let prop = surface(200.0);
        let mut t = columns(8, 3, 250.0);
        let err = bottom_flux(t.view_mut(), Float::NAN, &prop, 1e-3).unwrap_err();
        assert!(err.to_string().contains("must be finite"), "{err}");
        let raw = Properties { conductivity: 0.0, ..prop };
        let err = bottom_flux(t.view_mut(), 0.018, &raw, 1e-3).unwrap_err();
        assert!(err.to_string().contains("conducts"), "{err}");
        assert_eq!(t, columns(8, 3, 250.0), "an error changes nothing");
    }
}
