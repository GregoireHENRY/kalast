//! What an observer sees of the bodies' thermal emission, on the CPU: the image of the radiance each pixel sees,
//! and the flux of the whole disc where the observer is. The GPU's twin is the renderer's thermal image
//! (`sim.request_thermal_image`).
//!
//! Each facet sends toward the observer, per unit of its area and of solid angle, `S`: a Lambertian facet's
//! radiance `L` times the cosine of its emission angle, or what `craters::CraterColumns::radiance` gives for a rough
//! one. A pixel looking at a facet sees the radiance `S / mu`, which is `L` for a Lambertian facet, and the image
//! summed over its pixels' solid angles is the flux at the camera. Summed over the facets instead,
//!
//! ```text
//! F = sum_f S_f A_f v_f / d_f^2
//! ```
//!
//! `v_f` the share of the facet in view of the observer (its corners and centre, as the shadows take them, every
//! body hiding every other) and `d_f` its distance. The two agree to the pixels' size.
//!
//! `observed` gives each facet's radiance for the two, in a band: the band radiance of its temperature, times
//! Kuehrt's correction where the surface is rough, plus the sunlight it reflects in the band. The GPU's twin is
//! `gpu_observe::GpuObserved`.

use anyhow::{Result, bail};

use super::roughness::Crater;
use crate::rays::{Bvh, Triangle};

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let n = dot(a, a).sqrt();
    (n > 0.0 && n.is_finite()).then(|| a.map(|v| v / n))
}

/// A rough surface in what an observer sees: Kuehrt's correction of what a smooth facet sends, applied where the
/// emission angle is under `max_emission` and the incidence under `max_incidence` (rad), and left at 1 beyond,
/// where the model does not hold.
///
/// - Toward the limb the flat facet's projected area goes to nothing while the craters' walls still face the
///   observer (`Crater::valid_emission`; 75 degrees is the bound the correction was used with).
/// - Toward the terminator a flat facet at instantaneous equilibrium goes cold, while the ground of a thermal
///   model keeps its heat: the ratio, steady to 85 degrees of incidence (0.7 to 1.25), is 12 to 33 at 89.5.
///
/// The ratio is that of a crater in sunlight. A facet that something shadows, its lit share `s` from 0 to 1,
/// takes `1 + s (C - 1)` of the correction `C`: none in shadow, all of it in full light.
#[derive(Clone, Copy, Debug)]
pub struct Rough<'a> {
    pub crater: &'a Crater,
    pub max_emission: f64,
    pub max_incidence: f64,
    /// Each facet's lit share, where something shadows it: all lit without.
    pub lit: Option<&'a [f64]>,
}

impl Rough<'_> {
    /// The bounds the correction is given unless told otherwise (rad): 75 degrees of emission, 85 of incidence.
    pub const MAX_EMISSION: f64 = 75.0 * std::f64::consts::PI / 180.0;
    pub const MAX_INCIDENCE: f64 = 85.0 * std::f64::consts::PI / 180.0;
}

/// The sunlight a surface reflects in a band.
#[derive(Clone, Copy, Debug)]
pub struct Sunlight<'a> {
    /// The Sun's irradiance in the band at the body (W/m2): `Band::solar_irradiance`.
    pub irradiance: f64,
    /// Each facet's reflectance in the band, or one for all: `1 - emissivity` for a grey opaque surface.
    pub reflectance: &'a [f64],
    /// Each facet's lit share, where something shadows it: all lit without.
    pub lit: Option<&'a [f64]>,
}

/// What each facet sends toward an observer in a band, as a pixel sees it (W/m2/sr):
///
/// ```text
/// L = R L_T + rho E mu0 lit / pi
/// ```
///
/// `thermal` each facet's `L_T`, the band radiance of its temperature (`Band::radiance`); `R` Kuehrt's correction
/// for the facet's incidence, emission and azimuth where `rough` is given, `1 + s (C - 1)` for a facet of lit
/// share `s`; and the sunlight a Lambertian facet of
/// reflectance `rho` sends back under the irradiance `E` at the cosine of incidence `mu0`. `normals`, `sun` and
/// `det`, the directions of the Sun and of the observer, are in one frame, of any length: one direction for a
/// body, which is the observer's from afar. The reflected sunlight is the flat facet's: the craters' own
/// shadowing of it is left out, as their part in a thermal band is small.
///
/// The result is `image`'s `radiance`, and `disc_flux`'s `seen` with `lambert`.
pub fn observed(normals: &[[f64; 3]], thermal: &[f64], sun: [f64; 3], det: [f64; 3], rough: Option<Rough<'_>>, sunlight: Option<Sunlight<'_>>) -> Result<Vec<f64>> {
    let n = normals.len();
    if thermal.len() != n {
        bail!("{} radiances for {n} facets", thermal.len());
    }
    if rough.is_none() && sunlight.is_none() {
        return Ok(thermal.to_vec());
    }
    let (Some(s), Some(d)) = (unit(sun), unit(det)) else {
        bail!("the directions of the Sun {sun:?} and of the observer {det:?} must be finite and not zero");
    };
    if let Some(r) = &rough {
        if !(r.max_emission > 0.0 && r.max_emission.is_finite() && r.max_incidence > 0.0 && r.max_incidence.is_finite()) {
            bail!("the largest emission and incidence angles are {} and {} rad: they must be positive", r.max_emission, r.max_incidence);
        }
        if let Some(lit) = r.lit {
            if lit.len() != n {
                bail!("{} lit shares for {n} facets", lit.len());
            }
            if let Some(v) = lit.iter().find(|v| !(**v >= 0.0 && **v <= 1.0)) {
                bail!("a lit share of {v}: from 0 to 1");
            }
        }
    }
    if let Some(l) = &sunlight {
        if !(l.irradiance >= 0.0 && l.irradiance.is_finite()) {
            bail!("the Sun's irradiance in the band is {} W/m2: it must be finite and not negative", l.irradiance);
        }
        if l.reflectance.len() != n && l.reflectance.len() != 1 {
            bail!("{} reflectances for {n} facets: one a facet, or one for all", l.reflectance.len());
        }
        if let Some(lit) = l.lit
            && lit.len() != n
        {
            bail!("{} lit shares for {n} facets", lit.len());
        }
    }
    Ok((0..n)
        .map(|k| {
            let (i, e, psi) = Crater::angles(normals[k], s, d);
            let ratio = match &rough {
                Some(r) if Crater::valid_emission(e, r.max_emission) && i < r.max_incidence => {
                    let c = r.crater.correction(i, e, psi).0;
                    match r.lit {
                        Some(lit) => 1.0 + lit[k] * (c - 1.0),
                        None => c,
                    }
                }
                _ => 1.0,
            };
            let reflected = sunlight.as_ref().map_or(0.0, |l| {
                let rho = if l.reflectance.len() == 1 { l.reflectance[0] } else { l.reflectance[k] };
                rho * l.irradiance * i.cos().max(0.0) * l.lit.map_or(1.0, |lit| lit[k]) / std::f64::consts::PI
            });
            ratio * thermal[k] + reflected
        })
        .collect())
}

/// How a camera maps its pixels to directions, as the renderer's does (`app::frame::Projection`).
#[derive(Clone, Copy, Debug)]
pub enum Projection {
    /// `fovy` the vertical field (rad).
    Perspective { fovy: f64 },
    /// `half_height` half the image's height in the scene's units.
    Orthographic { half_height: f64 },
}

/// A camera at `pos` looking along `dir`, `up` its image's up, `width` by `height` pixels: the renderer's (a view
/// looking along `dir`, right-handed), row 0 at the top.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub pos: [f64; 3],
    pub dir: [f64; 3],
    pub up: [f64; 3],
    pub projection: Projection,
    pub width: usize,
    pub height: usize,
}

impl Camera {
    fn basis(&self) -> Result<([f64; 3], [f64; 3], [f64; 3])> {
        let forward = unit(self.dir).ok_or_else(|| anyhow::anyhow!("the camera's direction {:?}", self.dir))?;
        let right = unit(cross(forward, self.up)).ok_or_else(|| anyhow::anyhow!("the camera's up {:?} along its direction", self.up))?;
        Ok((right, cross(right, forward), forward))
    }

    /// The pixel's middle in the image's plane: `x` right, `y` up, from -1 to 1 across the height.
    fn plane(&self, i: usize, j: usize) -> (f64, f64) {
        let aspect = self.width as f64 / self.height as f64;
        let x = (2.0 * (i as f64 + 0.5) / self.width as f64 - 1.0) * aspect;
        let y = 1.0 - 2.0 * (j as f64 + 0.5) / self.height as f64;
        (x, y)
    }

    /// The ray through pixel `(i, j)` (column, row from the top), and the pixel's size: its solid angle (sr) for a
    /// perspective camera, its area (the scene's units squared) for an orthographic one.
    fn ray(&self, basis: &([f64; 3], [f64; 3], [f64; 3]), i: usize, j: usize) -> ([f64; 3], [f64; 3], f64) {
        let (right, up, forward) = *basis;
        let (x, y) = self.plane(i, j);
        match self.projection {
            Projection::Perspective { fovy } => {
                let t = (0.5 * fovy).tan();
                let (vx, vy) = (x * t, y * t);
                let d = [0, 1, 2].map(|k| vx * right[k] + vy * up[k] + forward[k]);
                let cos = 1.0 / (1.0 + vx * vx + vy * vy).sqrt();
                let step = 2.0 * t / self.height as f64;
                (self.pos, d, step * step * cos * cos * cos)
            }
            Projection::Orthographic { half_height } => {
                let o = [0, 1, 2].map(|k| self.pos[k] + x * half_height * right[k] + y * half_height * up[k]);
                let step = 2.0 * half_height / self.height as f64;
                (o, forward, step * step)
            }
        }
    }
}

/// The image of the radiance each pixel sees, `height` rows of `width`, row 0 at the top (W/m2/sr, or per metre
/// of wavelength as `radiance` is), with the facet each pixel sees (-1 for none): `radiance` is each facet's as a
/// pixel sees it, `S / mu`. And the image's flux at the camera: each pixel's radiance times its solid angle, or, for
/// an orthographic camera, times its area over `distance` squared.
pub fn image(triangles: &[Triangle], radiance: &[f64], camera: &Camera, distance: f64) -> Result<(Vec<f64>, Vec<i64>, f64)> {
    if radiance.len() != triangles.len() {
        bail!("{} radiances for {} facets", radiance.len(), triangles.len());
    }
    if camera.width == 0 || camera.height == 0 {
        bail!("an image of {} by {} pixels", camera.width, camera.height);
    }
    let basis = camera.basis()?;
    let bvh = Bvh::new(triangles);
    let rows = each(camera.height, |j| {
        let mut values = Vec::with_capacity(camera.width);
        let mut facets = Vec::with_capacity(camera.width);
        let mut flux = 0.0;
        for i in 0..camera.width {
            let (o, d, size) = camera.ray(&basis, i, j);
            match bvh.nearest(o, d) {
                Some((k, _)) => {
                    let l = radiance[k as usize];
                    values.push(l);
                    facets.push(k as i64);
                    flux += l * size;
                }
                None => {
                    values.push(0.0);
                    facets.push(-1);
                }
            }
        }
        (values, facets, flux)
    });
    let scale = match camera.projection {
        Projection::Perspective { .. } => 1.0,
        Projection::Orthographic { .. } => {
            if !(distance > 0.0) {
                bail!("an orthographic camera's flux needs the observer's distance, not {distance}");
            }
            1.0 / (distance * distance)
        }
    };
    let (mut values, mut facets, mut flux) = (Vec::new(), Vec::new(), 0.0);
    for (v, f, s) in rows {
        values.extend(v);
        facets.extend(f);
        flux += s;
    }
    Ok((values, facets, flux * scale))
}

/// The flux at `observer` of what the facets send toward it: `sum_f S_f A_f v_f / d_f^2`, `seen` each facet's `S`
/// (W/m2/sr, or per metre), the visibility `v_f` from the facet's corners and centre with every triangle hiding
/// every other (`shadowing::lit_fractions_disc`, the observer a point). With `lambert`, `seen` is each facet's
/// radiance `L` and `S = L mu`.
pub fn disc_flux(triangles: &[Triangle], seen: &[f64], observer: [f64; 3], lambert: bool) -> Result<f64> {
    if seen.len() != triangles.len() {
        bail!("{} values for {} facets", seen.len(), triangles.len());
    }
    let disc = crate::shadowing::Disc { centre: observer, radius: 0.0, samples: 1, probe: 0 };
    let visible = crate::shadowing::lit_fractions_disc(triangles, disc, 0..triangles.len());
    let mut flux = 0.0;
    for (k, t) in triangles.iter().enumerate() {
        if visible[k] == 0.0 {
            continue;
        }
        let c = [0, 1, 2].map(|i| (t[0][i] + t[1][i] + t[2][i]) / 3.0);
        let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
        let area = 0.5 * dot(n, n).sqrt();
        let to = sub(observer, c);
        let d2 = dot(to, to);
        let s = if lambert {
            let mu = dot(n, to) / (2.0 * area * d2.sqrt());
            seen[k] * mu.max(0.0)
        } else {
            seen[k]
        };
        flux += s * area * visible[k] / d2;
    }
    Ok(flux)
}

/// `f` for each of `0..n`, on every core where there are threads to have.
#[cfg(not(target_arch = "wasm32"))]
fn each<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync + Send) -> Vec<T> {
    use rayon::prelude::*;
    (0..n).into_par_iter().map(f).collect()
}

#[cfg(target_arch = "wasm32")]
fn each<T>(n: usize, f: impl Fn(usize) -> T) -> Vec<T> {
    (0..n).map(f).collect()
}

#[cfg(feature = "python")]
pub(crate) mod py {
    use numpy::{IntoPyArray, PyArray1, PyArray2, PyReadonlyArray1};
    use pyo3::prelude::*;

    use super::super::core::py::value_error;
    use super::{Camera, Projection};

    fn triangles(vertices: &Bound<'_, PyAny>, indices: &Bound<'_, PyAny>) -> PyResult<Vec<crate::rays::Triangle>> {
        let v = crate::tpm::craters::py::rows_of(vertices, "vertices")?;
        let idx: Vec<usize> = indices
            .call_method0("ravel")
            .and_then(|r| r.call_method0("tolist"))
            .and_then(|l| l.extract::<Vec<usize>>())
            .or_else(|_| indices.extract::<Vec<usize>>())
            .map_err(|_| pyo3::exceptions::PyTypeError::new_err("indices must be whole numbers, three a facet"))?;
        if idx.len() % 3 != 0 {
            return Err(pyo3::exceptions::PyValueError::new_err("indices must be three a facet"));
        }
        idx.chunks_exact(3)
            .map(|c| {
                let at = |i: usize| v.get(i).copied().ok_or_else(|| pyo3::exceptions::PyIndexError::new_err(format!("vertex {i} of {}", v.len())));
                Ok([at(c[0])?, at(c[1])?, at(c[2])?])
            })
            .collect()
    }

    /// The image of the radiance each pixel sees on the CPU, `(image, facets, flux)`: `image` `(height, width)`,
    /// row 0 at the top (the units of `radiance`), `facets` the facet each pixel sees (-1 for none), `flux` the
    /// image's at the camera (each pixel's radiance times its solid angle, or for an orthographic camera its area
    /// over `distance` squared). `radiance` is each facet's as a pixel sees it: a Lambertian facet's `L`. The
    /// camera is the renderer's: `fovy` (rad, vertical) for a perspective one, `half_height` for an orthographic
    /// one. The GPU's twin is `sim.request_thermal_image`.
    #[pyfunction]
    #[pyo3(signature = (vertices, indices, radiance, pos, dir, up, width, height, fovy=None, half_height=None, distance=0.0))]
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub fn thermal_image<'py>(
        py: Python<'py>,
        vertices: &Bound<'py, PyAny>,
        indices: &Bound<'py, PyAny>,
        radiance: numpy::PyArrayLike1<'py, f64, numpy::AllowTypeChange>,
        pos: [f64; 3],
        dir: [f64; 3],
        up: [f64; 3],
        width: usize,
        height: usize,
        fovy: Option<f64>,
        half_height: Option<f64>,
        distance: f64,
    ) -> PyResult<(Bound<'py, PyArray2<f64>>, Bound<'py, PyArray2<i64>>, f64)> {
        let tris = triangles(vertices, indices)?;
        let projection = match (fovy, half_height) {
            (Some(f), None) => Projection::Perspective { fovy: f },
            (None, Some(h)) => Projection::Orthographic { half_height: h },
            _ => return Err(pyo3::exceptions::PyValueError::new_err("one of fovy (perspective) or half_height (orthographic)")),
        };
        let camera = Camera { pos, dir, up, projection, width, height };
        let r = radiance.as_slice()?.to_vec();
        let (values, facets, flux) = py.detach(|| super::image(&tris, &r, &camera, distance)).map_err(value_error)?;
        let shape = |v: Vec<f64>| ndarray::Array2::from_shape_vec((height, width), v).expect("height by width");
        let shape_i = |v: Vec<i64>| ndarray::Array2::from_shape_vec((height, width), v).expect("height by width");
        Ok((shape(values).into_pyarray(py), shape_i(facets).into_pyarray(py), flux))
    }

    /// The flux at `observer` of what the facets send toward it, summed over them: `sum_f S_f A_f v_f / d_f**2`,
    /// `seen` each facet's `S`, `v_f` its share in view of the observer (corners and centre, every facet hiding
    /// every other). With `lambert`, `seen` is each facet's radiance `L` and `S = L cos(e)`; without, it is what
    /// `CraterColumns.radiance` gives.
    #[pyfunction]
    #[pyo3(signature = (vertices, indices, seen, observer, lambert=true))]
    pub fn disc_flux(py: Python<'_>, vertices: &Bound<'_, PyAny>, indices: &Bound<'_, PyAny>, seen: numpy::PyArrayLike1<'_, f64, numpy::AllowTypeChange>, observer: [f64; 3], lambert: bool) -> PyResult<f64> {
        let tris = triangles(vertices, indices)?;
        let s = seen.as_slice()?.to_vec();
        py.detach(|| super::disc_flux(&tris, &s, observer, lambert)).map_err(value_error)
    }

    /// What each facet sends toward an observer in a band, as a pixel sees it (W/m2/sr): `R L_T + rho E cos(i)
    /// lit / pi`. `thermal` is each facet's band radiance from its temperature (`BandRadiance(t)`); `normals`
    /// `(facets, 3)`, with `sun` and `det`, the directions of the Sun and of the observer, in one frame. With a
    /// `crater`, Kuehrt's correction `R` of a rough surface where the emission angle is under `max_emission_deg`
    /// and the incidence under `max_incidence_deg` (1 beyond: the model does not hold near the limb, nor near
    /// the terminator, where its flat facet at equilibrium goes cold and the ratio runs away). With
    /// `irradiance`, the Sun's in the band at the body
    /// (`BandRadiance.solar_irradiance(dau)`, W/m2), the sunlight a Lambertian facet sends back: `reflectance`
    /// one number or one a facet (`1 - emissivity` for a grey surface). `lit`, each facet's lit share, weighs the
    /// sunlight it sends back and the correction, `1 + lit (R - 1)`: none for a facet in shadow. The result
    /// goes to `thermal_image`, `disc_flux` (with `lambert`) or `sim.request_thermal_image`; the GPU's twin is
    /// `GpuObserved`.
    #[pyfunction]
    #[pyo3(signature = (normals, thermal, sun, det, crater=None, irradiance=0.0, reflectance=None, lit=None, max_emission_deg=75.0, max_incidence_deg=85.0))]
    #[allow(clippy::too_many_arguments)]
    pub fn observed<'py>(
        py: Python<'py>,
        normals: &Bound<'py, PyAny>,
        thermal: numpy::PyArrayLike1<'py, f64, numpy::AllowTypeChange>,
        sun: [f64; 3],
        det: [f64; 3],
        crater: Option<PyRef<'py, crate::py::tpm::roughness::Crater>>,
        irradiance: f64,
        reflectance: Option<&Bound<'py, PyAny>>,
        lit: Option<numpy::PyArrayLike1<'py, f64, numpy::AllowTypeChange>>,
        max_emission_deg: f64,
        max_incidence_deg: f64,
    ) -> PyResult<Bound<'py, PyArray1<f64>>> {
        let normals = crate::tpm::craters::py::rows_of(normals, "normals")?;
        let thermal = thermal.as_slice()?.to_vec();
        let crater = crater.map(|c| c.inner);
        let lit = lit.as_ref().map(|l| l.as_slice()).transpose()?;
        let rough = crater.as_ref().map(|crater| super::Rough { crater, max_emission: max_emission_deg.to_radians(), max_incidence: max_incidence_deg.to_radians(), lit });
        let reflectance: Vec<f64> = match reflectance {
            None => Vec::new(),
            Some(r) => match r.extract::<f64>() {
                Ok(x) => vec![x],
                Err(_) => r
                    .extract::<PyReadonlyArray1<'_, f64>>()
                    .map(|a| a.as_array().to_vec())
                    .or_else(|_| r.extract::<Vec<f64>>())
                    .map_err(|_| pyo3::exceptions::PyTypeError::new_err("reflectance must be a number, or one a facet"))?,
            },
        };
        let sunlight = if irradiance != 0.0 {
            if reflectance.is_empty() {
                return Err(pyo3::exceptions::PyValueError::new_err("irradiance needs the surface's reflectance in the band: 1 - emissivity for a grey surface"));
            }
            Some(super::Sunlight { irradiance, reflectance: &reflectance, lit })
        } else {
            None
        };
        let out = super::observed(&normals, &thermal, sun, det, rough, sunlight).map_err(value_error)?;
        Ok(out.into_pyarray(py))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An icosphere of radius `r` at `c`, `level` times subdivided.
    pub(crate) fn sphere(r: f64, c: [f64; 3], level: usize) -> Vec<Triangle> {
        let t = (1.0 + 5f64.sqrt()) / 2.0;
        let mut v: Vec<[f64; 3]> = vec![[-1.0, t, 0.0], [1.0, t, 0.0], [-1.0, -t, 0.0], [1.0, -t, 0.0], [0.0, -1.0, t], [0.0, 1.0, t], [0.0, -1.0, -t], [0.0, 1.0, -t], [t, 0.0, -1.0], [t, 0.0, 1.0], [-t, 0.0, -1.0], [-t, 0.0, 1.0]];
        let mut f: Vec<[usize; 3]> = vec![[0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8], [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1]];
        for p in v.iter_mut() {
            *p = unit(*p).unwrap();
        }
        for _ in 0..level {
            let mut next = Vec::new();
            let mut mid = std::collections::HashMap::new();
            let mut middle = |a: usize, b: usize, v: &mut Vec<[f64; 3]>| -> usize {
                *mid.entry((a.min(b), a.max(b))).or_insert_with(|| {
                    v.push(unit([0, 1, 2].map(|i| v[a][i] + v[b][i])).unwrap());
                    v.len() - 1
                })
            };
            for [a, b, c] in f {
                let (ab, bc, ca) = (middle(a, b, &mut v), middle(b, c, &mut v), middle(c, a, &mut v));
                next.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
            }
            f = next;
        }
        f.iter().map(|t| t.map(|k| [0, 1, 2].map(|i| c[i] + r * v[k][i]))).collect()
    }

    #[test]
    fn a_lambertian_sphere_sends_its_radiance_times_its_disc() {
        // A sphere of uniform radiance L seen from D: F = L pi R^2 / D^2, the disc's solid angle, both ways.
        let tris = sphere(1.0, [0.0; 3], 4);
        let l = vec![3.0; tris.len()];
        let d = 20.0;
        let want = 3.0 * std::f64::consts::PI / (d * d);
        let by_facets = disc_flux(&tris, &l, [0.0, 0.0, d], true).unwrap();
        let camera = Camera { pos: [0.0, 0.0, d], dir: [0.0, 0.0, -1.0], up: [0.0, 1.0, 0.0], projection: Projection::Perspective { fovy: 0.12 }, width: 400, height: 400 };
        let (_, facets, by_pixels) = image(&tris, &l, &camera, 0.0).unwrap();
        let ortho = Camera { projection: Projection::Orthographic { half_height: 1.2 }, ..camera };
        let (_, _, by_ortho) = image(&tris, &l, &ortho, d).unwrap();
        // The icosphere's disc is a polygon a little inside the circle: its own area, not pi R^2.
        let seen: f64 = tris.iter().map(|t| {
            let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
            0.5 * n[2].max(0.0)
        }).sum();
        let polygon = 3.0 * seen / (d * d);
        assert!((by_facets / polygon - 1.0).abs() < 3e-3, "{by_facets} against {polygon}");
        assert!((by_pixels / polygon - 1.0).abs() < 1e-2, "{by_pixels} against {polygon}");
        assert!((by_ortho / polygon - 1.0).abs() < 1e-2, "{by_ortho} against {polygon}");
        assert!((polygon / want - 1.0).abs() < 0.01);
        assert!(facets.iter().any(|&f| f >= 0) && facets.iter().any(|&f| f < 0));
    }

    #[test]
    fn what_is_observed_is_the_emission_corrected_and_the_sunlight_sent_back() {
        use std::f64::consts::PI;
        let normals = vec![[0.0, 0.0, 1.0], [0.6, 0.0, 0.8], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]];
        let thermal = vec![10.0, 8.0, 3.0, 1.0];
        let (sun, det) = ([0.0, 0.0, 2.0], [0.3, 0.1, 1.0]);
        // Nothing asked: the thermal radiance itself.
        assert_eq!(observed(&normals, &thermal, sun, det, None, None).unwrap(), thermal);

        // The sunlight a Lambertian facet sends back: rho E mu0 lit / pi.
        let light = Sunlight { irradiance: 40.0, reflectance: &[0.1], lit: Some(&[1.0, 0.5, 1.0, 1.0]) };
        let got = observed(&normals, &thermal, sun, det, None, Some(light)).unwrap();
        assert!((got[0] - (10.0 + 0.1 * 40.0 / PI)).abs() < 1e-12);
        assert!((got[1] - (8.0 + 0.1 * 40.0 * 0.8 * 0.5 / PI)).abs() < 1e-12);
        assert!((got[2] - 3.0).abs() < 1e-12, "the Sun on a facet's horizon");
        assert_eq!(got[3], 1.0, "a facet turned away");
        let each = observed(&normals, &thermal, sun, det, None, Some(Sunlight { reflectance: &[0.1, 0.2, 0.3, 0.4], ..light })).unwrap();
        assert!((each[1] - (8.0 + 0.2 * 40.0 * 0.8 * 0.5 / PI)).abs() < 1e-12);

        // A rough surface: Kuehrt's correction where the emission is under the bound, 1 beyond.
        let crater = Crater { density: 0.5, ..Crater::default() };
        let ratios = crater.corrections(&normals, sun, det);
        for (bound, sunward) in [(Rough::MAX_EMISSION, Rough::MAX_INCIDENCE), (0.5, Rough::MAX_INCIDENCE), (Rough::MAX_EMISSION, 0.3)] {
            let got = observed(&normals, &thermal, sun, det, Some(Rough { crater: &crater, max_emission: bound, max_incidence: sunward, lit: None }), None).unwrap();
            for k in 0..4 {
                let (i, e, _) = Crater::angles(normals[k], sun, det);
                let want = if e < bound && i < sunward { ratios[k] } else { 1.0 } * thermal[k];
                assert!((got[k] - want).abs() < 1e-12, "facet {k} under bounds of {bound} and {sunward}: {} against {want}", got[k]);
            }
        }
        // Near the terminator the ratio runs away, and is not applied.
        let grazing = [[(89.5f64).to_radians().sin(), 0.0, (89.5f64).to_radians().cos()]];
        let away = crater.corrections(&grazing, sun, [0.3, 0.1, 1.0])[0];
        assert!(away > 3.0, "{away}");
        let kept = observed(&grazing, &[5.0], sun, [0.3, 0.1, 1.0], Some(Rough { crater: &crater, max_emission: Rough::MAX_EMISSION, max_incidence: Rough::MAX_INCIDENCE, lit: None }), None).unwrap();
        assert_eq!(kept, vec![5.0]);
        assert!((ratios[0] - 1.0).abs() > 1e-3, "the correction does something at this geometry: {}", ratios[0]);

        // Both at once add up.
        let both = observed(&normals, &thermal, sun, det, Some(Rough { crater: &crater, max_emission: 1.3, max_incidence: 1.4, lit: None }), Some(light)).unwrap();
        assert!((both[0] - (ratios[0] * 10.0 + 0.1 * 40.0 / PI)).abs() < 1e-12);
        // A facet in shadow takes none of the correction, one half lit half of it: `1 + s (C - 1)`.
        let shares = [0.0, 0.5, 1.0, 0.25];
        let shaded = observed(&normals, &thermal, sun, det, Some(Rough { crater: &crater, max_emission: 1.3, max_incidence: 1.4, lit: Some(&shares) }), None).unwrap();
        let plain = observed(&normals, &thermal, sun, det, Some(Rough { crater: &crater, max_emission: 1.3, max_incidence: 1.4, lit: None }), None).unwrap();
        for k in 0..normals.len() {
            let c = plain[k] / thermal[k];
            let want = (1.0 + shares[k] * (c - 1.0)) * thermal[k];
            assert!((shaded[k] - want).abs() < 1e-12 * thermal[k], "facet {k}: {} for {want}", shaded[k]);
        }
        assert_eq!(shaded[0], thermal[0], "in shadow, no correction");
        assert!(observed(&normals, &thermal, sun, det, Some(Rough { crater: &crater, max_emission: 1.3, max_incidence: 1.4, lit: Some(&[1.0, 2.0, 0.0, 0.5]) }), None).is_err());
        assert!(observed(&normals, &thermal, sun, det, Some(Rough { crater: &crater, max_emission: 1.3, max_incidence: 1.4, lit: Some(&[1.0]) }), None).is_err());

        assert!(observed(&normals, &thermal[..3], sun, det, None, None).is_err());
        assert!(observed(&normals, &thermal, [0.0; 3], det, None, Some(light)).is_err());
        assert!(observed(&normals, &thermal, sun, det, None, Some(Sunlight { reflectance: &[0.1, 0.2], ..light })).is_err());
        assert!(observed(&normals, &thermal, sun, det, None, Some(Sunlight { irradiance: -1.0, ..light })).is_err());
    }

    #[test]
    fn a_body_in_front_hides_what_is_behind_it() {
        // Two spheres, the far one half behind the near one: what of it is hidden is not seen, either way.
        let mut tris = sphere(1.0, [0.0, 0.0, 0.0], 3);
        let behind = sphere(1.0, [1.2, 0.0, -5.0], 3);
        let n = tris.len();
        tris.extend(behind);
        let mut l = vec![1.0; tris.len()];
        for v in l[n..].iter_mut() {
            *v = 10.0;
        }
        let alone = disc_flux(&tris[..n], &l[..n], [0.0, 0.0, 50.0], true).unwrap();
        let far = disc_flux(&tris[n..], &l[n..], [0.0, 0.0, 50.0], true).unwrap();
        let both = disc_flux(&tris, &l, [0.0, 0.0, 50.0], true).unwrap();
        // Part of the far sphere shows beside the near one, part does not.
        assert!(both > alone + 0.2 * far && both < alone + 0.8 * far, "{alone} and {far}, then {both}");
        let camera = Camera { pos: [0.0, 0.0, 50.0], dir: [0.0, 0.0, -1.0], up: [0.0, 1.0, 0.0], projection: Projection::Perspective { fovy: 0.14 }, width: 400, height: 400 };
        let (_, facets, by_pixels) = image(&tris, &l, &camera, 0.0).unwrap();
        assert!(facets.iter().filter(|&&f| f >= n as i64).count() > 0, "the far sphere's rim shows");
        assert!((by_pixels / both - 1.0).abs() < 0.03, "{by_pixels} against {both}");
    }
}
