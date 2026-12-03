//! Roughness in the boundary condition: a spherical crater under each facet, and a column of layers under each of
//! its elements.
//!
//! kalast has two ways of modelling roughness smaller than a facet. `roughness::Crater` corrects what a smooth facet
//! sends toward an observer by the ratio that a crater at instantaneous equilibrium would give, and leaves the
//! temperatures those of the smooth surface. Here the crater is part of the ground: each element absorbs its own
//! sunlight, shadowed by the rim, and what the rest of the crater scatters and emits; it conducts heat into its own
//! column and cools through the night as a column does. The two agree where the first is exact, a ground without
//! thermal inertia (Lagerros 1998, his equation 18), which is the test of both.
//!
//! # The crater
//!
//! A spherical cap whose largest slope, at the rim, is `theta_m`: `gamma = 2 theta_m` is the opening angle as
//! `roughness::Crater` takes it, `pi` for a hemisphere. On the unit sphere, centred at the origin, the floor is at
//! `(0, 0, -1)` and the rim in the plane `z = -cos theta_m`, which is the facet's plane. A point of the cap is
//! `p = (sin t cos f, sin t sin f, -cos t)`, `t` up to `theta_m`, and its surface faces `-p`, toward the centre.
//!
//! Two properties of the sphere make the crater cheap (Lagerros 1998, section 2.3):
//!
//! - **Every element sees the same share of the rest.** Between two elements of a sphere the view factor is the area
//!   of the second over `4 pi R^2`, wherever the two are. So each element receives `S` times the crater's mean
//!   radiosity, `S = sin^2(gamma / 4) = (1 - cos theta_m) / 2`, and sends `1 - S` of what it radiates out through
//!   the opening. No view-factor matrix is needed: a mean over the elements at each step does it.
//! - **The rim's shadow is a plane.** With the Sun above the facet's plane, in the direction `s` at the height
//!   `mu0 = s . z`, a point is lit when `p . (z - 2 mu0 s) > -cos theta_m`: the ray toward the Sun meets the sphere
//!   again above the rim. The same test toward an observer says whether the point is in view.
//!
//! # A step
//!
//! `F` is the sunlight at the body (W/m2), `L` the facet's lit fraction (the shadows cast by the body and by
//! others), `D_k` the mean over element `k` of `max(mu, 0)` where it is lit, `mu` the cosine of the Sun on the
//! element's own surface, and `D` the mean of the `D_k` over the crater. The means of the radiosities close in one
//! line each, with the reflections to every order:
//!
//! ```text
//! <J_V>  = A (F L D + (1 - S) E_V) / (1 - A S)
//! <J_IR> = (<e sigma T^4> + (1 - e) (1 - S) E_IR) / (1 - (1 - e) S)
//! Q_k    = (1 - A) (F L D_k + (1 - S) E_V + S <J_V>)  +  e ((1 - S) E_IR + S <J_IR>)
//! ```
//!
//! `Q_k` is what element `k` absorbs, and `T` the elements' surface temperatures at the start of the step.
//! `E_V` and `E_IR` are what other facets send to this one, the sunlight they scatter and their thermal
//! radiation (W/m2 on the facet's plane): `exchange::absorbed`'s two results divided by the facet's own `1 - A`
//! and `e`. They are taken as coming from the whole sky, so that each element receives `1 - S` of them through
//! the opening. What the crater sends to other facets is left as a flat facet's: the coupling goes one way, as in
//! Rozitis & Green (2013).
//!
//! The elements have equal areas. Ring `j` holds `4 (2 j + 1)` elements and runs from `1 - cos t =
//! (1 - cos theta_m) (j / rings)^2` to `(1 - cos theta_m) ((j + 1) / rings)^2`, so there are `4 rings^2` in all.
//!
//! `D_k` is exact, whatever the number of elements: `mu = -p . s` is linear in `p`, so its integral over the lit
//! part of an element is `-s` dotted with the vector area `int p dA` of that part, which is half the integral of
//! `p x dp` around its edge (Stokes). The edge is made of circles of latitude, meridians and the circle that
//! bounds the rim's shadow, each with that integral in closed form. An element wholly in light or in shadow,
//! most of them, needs none of it: its vector area is kept. So the elements together take exactly the sunlight
//! that crosses the opening, `F mu0 (1 - S)` per unit area of the crater, and an observer sees exactly the
//! opening's projected area; what the number of elements limits is only how finely the temperatures vary.
//!
//! # What an observer sees
//!
//! Per unit of the facet's area, toward a direction at the height `mu_e` above its plane:
//!
//! ```text
//! flat:    e B(T_flat) mu_e
//! crater:  1 / (N (1 - S)) sum_k e B(T_k) V_k  +  mu_e (1 - e) S <e B(T)> / (1 - (1 - e) S)
//! facet:   (1 - f) flat + f crater
//! ```
//!
//! `V_k` is the mean over element `k` of `max(mu, 0)` where it is in view, `N` the number of elements, `f` the
//! share of the facet that craters cover, and `B` Planck's radiance at one wavelength or `sigma T^4 / pi` over all
//! of them. The second term of the crater is the thermal radiation its elements reflect (Mueller 2007): the
//! elements see each other evenly, so this light is the same everywhere in the crater, and the opening shows
//! `mu_e` of it. `roughness::Crater::crater_flux` is the same integral with the elements at equilibrium, taken by
//! another quadrature.

use anyhow::{Result, bail};
use ndarray::{Array1, Array2, ArrayView1};

use super::core::{Ground, GroundView, Thermal};
use super::roughness::planck;
use crate::Float;
use crate::util::STEFAN_BOLTZMANN;

const PI: f64 = std::f64::consts::PI;

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let n = dot(a, a).sqrt();
    (n > 0.0 && n.is_finite()).then(|| [a[0] / n, a[1] / n, a[2] / n])
}

/// The point of the cap at `u = 1 - cos t` and azimuth `phi`.
fn point(u: f64, phi: f64) -> [f64; 3] {
    let sin_t = (u * (2.0 - u)).max(0.0).sqrt();
    [sin_t * phi.cos(), sin_t * phi.sin(), u - 1.0]
}

/// A facet's frame in the body's: two directions in its plane and its normal. The first is the normal crossed
/// with `z`, or with `x` for a normal near `z`; the crater is round, so this only fixes where its azimuths start.
pub fn frame(normal: [f64; 3]) -> Option<[[f64; 3]; 3]> {
    let z = unit(normal)?;
    let a = if z[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let x = unit(cross(a, z))?;
    Some([x, cross(z, x), z])
}

/// A spherical crater under each facet of a body, cut into elements that each have a column of layers: the
/// roughness that is part of the boundary condition. See the module's text for the equations.
///
/// The elements' columns are laid out facet by facet: element `k` of facet `f` is column `f * elements + k` of
/// the temperatures that `Stepper` steps beside the facets' own.
#[derive(Clone, Debug)]
pub struct CraterColumns {
    gamma: f64,
    /// The share of a facet that craters cover, 0 to 1. It weighs what an observer sees; the elements' balance
    /// does not depend on it.
    pub density: f64,
    rings: usize,
    s: f64,
    cos_rim: f64,
    elements: Vec<Element>,
    frames: Vec<[[f64; 3]; 3]>,
}

/// Where an element lies on the cap: `u = 1 - cos t` from `u0` to `u1`, the azimuth from `phi0` over `width`.
/// Equal `(u1 - u0) width` is equal area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub u0: f64,
    pub u1: f64,
    pub phi0: f64,
    pub width: f64,
}

/// An element, and what is kept of it: its area, its vector area `int p dA`, its centre and how far from the
/// centre its edge goes (rad), which says at once whether a shadow's circle can cross it.
#[derive(Clone, Copy, Debug)]
pub struct Element {
    pub bounds: Bounds,
    pub area: f64,
    pub vector_area: [f64; 3],
    pub centre: [f64; 3],
    pub spread: f64,
}

impl CraterColumns {
    /// Past this the elements are smaller than any use asks for, and their number squared runs away.
    pub const MOST_RINGS: usize = 64;

    /// A crater of opening angle `gamma` (rad, `pi` a hemisphere) under each facet of normals `normals` (in the
    /// body's frame), covering the share `density` of it; `rings` rings of elements, `4 rings^2` in all.
    pub fn new(normals: &[[f64; 3]], gamma: f64, density: f64, rings: usize) -> Result<Self> {
        if !(gamma > 0.0 && gamma <= PI) {
            bail!("a crater's opening angle of {} degrees: more than 0, up to 180 (a hemisphere)", gamma.to_degrees());
        }
        if !(0.0..=1.0).contains(&density) {
            bail!("craters covering {density} of a facet: a share from 0 to 1");
        }
        if !(1..=Self::MOST_RINGS).contains(&rings) {
            bail!("{rings} rings of elements: 1 to {}", Self::MOST_RINGS);
        }
        if normals.is_empty() {
            bail!("craters for no facet");
        }
        let mut frames = Vec::with_capacity(normals.len());
        for (f, n) in normals.iter().enumerate() {
            match frame(*n) {
                Some(fr) => frames.push(fr),
                None => bail!("facet {f} has the normal {n:?}: it must be finite and not zero"),
            }
        }
        let cos_rim = (gamma / 2.0).cos();
        let deepest = 1.0 - cos_rim;
        let mut elements = Vec::with_capacity(4 * rings * rings);
        for j in 0..rings {
            let u0 = deepest * (j as f64 / rings as f64).powi(2);
            let u1 = deepest * ((j + 1) as f64 / rings as f64).powi(2);
            let around = 4 * (2 * j + 1);
            let width = 2.0 * PI / around as f64;
            for e in 0..around {
                elements.push(Element::new(Bounds { u0, u1, phi0: width * e as f64, width }));
            }
        }
        Ok(Self { gamma, density, rings, s: (gamma / 4.0).sin().powi(2), cos_rim, elements, frames })
    }

    /// The opening angle (rad).
    pub fn gamma(&self) -> f64 {
        self.gamma
    }

    pub fn rings(&self) -> usize {
        self.rings
    }

    /// Elements a crater: `4 rings^2`.
    pub fn elements(&self) -> usize {
        self.elements.len()
    }

    /// The elements, ring after ring from the floor.
    pub fn element(&self, k: usize) -> &Element {
        &self.elements[k]
    }

    pub fn facets(&self) -> usize {
        self.frames.len()
    }

    /// The elements' columns: `facets * elements`.
    pub fn columns(&self) -> usize {
        self.facets() * self.elements()
    }

    /// `S`: the share of what an element radiates that the crater takes back, `sin^2(gamma / 4)`.
    pub fn self_view(&self) -> f64 {
        self.s
    }

    /// The elements' centres on the unit sphere, the crater's floor at `(0, 0, -1)`.
    pub fn centres(&self) -> Vec<[f64; 3]> {
        self.elements.iter().map(|e| e.centre).collect()
    }

    /// Each facet's frame in the body's: two directions in its plane, then its normal.
    pub fn frames(&self) -> &[[[f64; 3]; 3]] {
        &self.frames
    }

    /// `cos theta_m`: the rim's depth under the sphere's centre.
    pub fn cos_rim(&self) -> f64 {
        self.cos_rim
    }

    /// A direction of the body's frame in facet `f`'s.
    fn local(&self, f: usize, d: [f64; 3]) -> [f64; 3] {
        let fr = &self.frames[f];
        [dot(fr[0], d), dot(fr[1], d), dot(fr[2], d)]
    }

    /// For a direction `d` in a facet's frame, each element's mean of `max(mu, 0)` where the direction is not
    /// hidden by the rim, into `out`; returns their mean. For the Sun, the share of the sunlight crossing the
    /// facet's plane that falls on each element; for an observer, the area of each in view, projected. Exact: see
    /// the module's text. Where it is lit, `mu` is positive: the rim hides whatever faces away from `d`.
    fn seen_local(&self, d: [f64; 3], out: &mut [f64]) -> f64 {
        let height = d[2];
        if !(height > 0.0) {
            out.fill(0.0);
            return 0.0;
        }
        // The rim hides the points with p . a >= cos theta_m: a cap of radius theta_m about `a`. Tilted by a
        // hair, so that its circle never runs along an edge of the elements -- the rim itself with the Sun
        // overhead in a hemisphere, two meridians at 45 degrees -- where whether an edge is in it or not is a
        // matter of rounding. What it changes is 1e-10 of the sunlight.
        const TILT: [f64; 3] = [7.3e-11, 3.1e-11, -5.9e-11];
        let a = [2.0 * height * d[0] + TILT[0], 2.0 * height * d[1] + TILT[1], 2.0 * height * d[2] - 1.0 + TILT[2]];
        let shadow = Shadow::new(a, self.cos_rim);
        let mut total = 0.0;
        for (k, el) in self.elements.iter().enumerate() {
            let lit = match shadow.covers(el) {
                Some(true) => [0.0; 3],
                Some(false) => el.vector_area,
                None => {
                    let hidden = shadow.within(&el.bounds);
                    [el.vector_area[0] - hidden[0], el.vector_area[1] - hidden[1], el.vector_area[2] - hidden[2]]
                }
            };
            out[k] = (-dot(d, lit) / el.area).max(0.0);
            total += out[k];
        }
        total / out.len() as f64
    }

    /// `seen_local` for every facet, the direction given in the body's frame: `(facets * elements)` values,
    /// facet by facet.
    pub fn seen(&self, direction: [f64; 3]) -> Result<Vec<f64>> {
        let d = unit(direction).ok_or_else(|| anyhow::anyhow!("the direction {direction:?} must be finite and not zero"))?;
        let n = self.elements();
        let mut out = vec![0.0; self.columns()];
        for f in 0..self.facets() {
            self.seen_local(self.local(f, d), &mut out[f * n..(f + 1) * n]);
        }
        Ok(out)
    }

    /// Checks what a call is given against the craters' shape.
    fn check(&self, what: &[(&str, usize, usize)]) -> Result<()> {
        for &(name, given, want) in what {
            if given != want {
                bail!("{given} values of {name} for {want}");
            }
        }
        Ok(())
    }

    /// What each element absorbs (W/m2) in a step: the sunlight `flux` at the body (W/m2) from the direction `sun`
    /// (the body's frame), each facet's lit fraction `lit` (1 where `None`), the elements' surface temperatures
    /// `temperature` (one a column) and the facets' albedo and emissivity from `thermal`; `incoming`, if given, is
    /// what other facets send to each facet as `exchange::absorbed` gives it to a flat facet, `(scattered,
    /// thermal)` in W/m2. Written into `out`, one a column.
    #[allow(clippy::too_many_arguments)]
    pub fn absorbed(
        &self,
        sun: [f64; 3],
        flux: f64,
        lit: Option<ArrayView1<'_, Float>>,
        temperature: ArrayView1<'_, Float>,
        thermal: Thermal<'_>,
        incoming: Option<(ArrayView1<'_, Float>, ArrayView1<'_, Float>)>,
        out: &mut [Float],
    ) -> Result<()> {
        let (facets, n) = (self.facets(), self.elements());
        self.check(&[("element temperatures", temperature.len(), self.columns()), ("the result", out.len(), self.columns())])?;
        if let Some((t, i)) = temperature.indexed_iter().find(|(_, t)| !(t.is_finite() && **t >= 0.0)) {
            bail!("the surface of element column {t} is at {i} K: it must be finite, 0 or more");
        }
        let (sun, surface) = self.prepare(sun, flux, lit, thermal, incoming)?;
        let _ = facets;
        for_each_facet(out, n, |f, out| {
            let mut d = vec![0.0; n];
            let &Surface { albedo: a, emissivity: e, lit: l, scattered: ev, thermal: eir } = &surface[f];
            let dbar = self.seen_local(self.local(f, sun), &mut d);
            let s = self.s;
            let emitted = temperature.slice(ndarray::s![f * n..(f + 1) * n]).iter().map(|&t| (t as f64).powi(4)).sum::<f64>()
                * e
                * STEFAN_BOLTZMANN as f64
                / n as f64;
            let jv = a * (flux * l * dbar + (1.0 - s) * ev) / (1.0 - a * s);
            let jir = (emitted + (1.0 - e) * (1.0 - s) * eir) / (1.0 - (1.0 - e) * s);
            let common = (1.0 - a) * ((1.0 - s) * ev + s * jv) + e * ((1.0 - s) * eir + s * jir);
            for k in 0..n {
                out[k] = ((1.0 - a) * flux * l * d[k] + common) as Float;
            }
        });
        Ok(())
    }

    /// The temperatures without conduction: each element and each facet's flat part at the balance of what it
    /// absorbs and what it radiates, the crater's own radiation solved with it. `absorbed`'s inputs; writes the
    /// flat parts into `flat` (one a facet) and the elements into `out` (one a column).
    pub fn equilibrium(
        &self,
        sun: [f64; 3],
        flux: f64,
        lit: Option<ArrayView1<'_, Float>>,
        thermal: Thermal<'_>,
        incoming: Option<(ArrayView1<'_, Float>, ArrayView1<'_, Float>)>,
        flat: &mut [Float],
        out: &mut [Float],
    ) -> Result<()> {
        let (facets, n) = (self.facets(), self.elements());
        self.check(&[("flat temperatures", flat.len(), facets), ("the result", out.len(), self.columns())])?;
        let (sun, surface) = self.prepare(sun, flux, lit, thermal, incoming)?;
        let sigma = STEFAN_BOLTZMANN as f64;
        let _ = facets;
        for_each_facet_with(flat, out, n, |f, flat, out| {
            let mut d = vec![0.0; n];
            let &Surface { albedo: a, emissivity: e, lit: l, scattered: ev, thermal: eir } = &surface[f];
            let local = self.local(f, sun);
            let dbar = self.seen_local(local, &mut d);
            let s = self.s;
            let flat_absorbed = (1.0 - a) * (flux * l * local[2].max(0.0) + ev) + e * eir;
            *flat = (flat_absorbed / (e * sigma)).powf(0.25) as Float;
            let jv = a * (flux * l * dbar + (1.0 - s) * ev) / (1.0 - a * s);
            // The crater's mean emission M closes on itself: M = a' + e S M / (1 - (1 - e) S).
            let reflected = (1.0 - e) * (1.0 - s) * eir;
            let given = (1.0 - a) * (flux * l * dbar + (1.0 - s) * ev + s * jv) + e * (1.0 - s) * eir + e * s * reflected / (1.0 - (1.0 - e) * s);
            let emitted = given * (1.0 - (1.0 - e) * s) / (1.0 - s);
            let jir = (emitted + reflected) / (1.0 - (1.0 - e) * s);
            let common = (1.0 - a) * ((1.0 - s) * ev + s * jv) + e * ((1.0 - s) * eir + s * jir);
            for k in 0..n {
                let q = (1.0 - a) * flux * l * d[k] + common;
                out[k] = (q / (e * sigma)).powf(0.25) as Float;
            }
        });
        Ok(())
    }

    /// What `absorbed` and `equilibrium` share: the Sun's direction made a unit vector, and for each facet its
    /// albedo, emissivity, lit fraction and the light other facets send it (W/m2 on its plane).
    fn prepare(
        &self,
        sun: [f64; 3],
        flux: f64,
        lit: Option<ArrayView1<'_, Float>>,
        thermal: Thermal<'_>,
        incoming: Option<(ArrayView1<'_, Float>, ArrayView1<'_, Float>)>,
    ) -> Result<([f64; 3], Vec<Surface>)> {
        let facets = self.facets();
        let sun = unit(sun).ok_or_else(|| anyhow::anyhow!("the Sun's direction {sun:?} must be finite and not zero"))?;
        if !(flux >= 0.0 && flux.is_finite()) {
            bail!("sunlight of {flux} W/m2: it must be finite, 0 or more");
        }
        if let Some(l) = &lit {
            self.check(&[("lit fractions", l.len(), facets)])?;
            if let Some(v) = l.iter().find(|v| !(**v >= 0.0 && **v <= 1.0)) {
                bail!("a lit fraction of {v}: from 0 to 1");
            }
        }
        if let Some((sc, th)) = &incoming {
            self.check(&[("scattered light", sc.len(), facets), ("thermal radiation", th.len(), facets)])?;
            if let Some(v) = sc.iter().chain(th.iter()).find(|v| !(v.is_finite() && **v >= 0.0)) {
                bail!("light of {v} W/m2 from other facets: finite, 0 or more");
            }
        }
        let (albedo, emissivity) = surfaces(thermal, facets)?;
        let each = (0..facets)
            .map(|f| {
                let a = if albedo.len() == 1 { albedo[0] } else { albedo[f] } as f64;
                let e = if emissivity.len() == 1 { emissivity[0] } else { emissivity[f] } as f64;
                let (scattered, thermal) = match &incoming {
                    Some((sc, th)) => (sc[f] as f64 / (1.0 - a), th[f] as f64 / e),
                    None => (0.0, 0.0),
                };
                Surface { albedo: a, emissivity: e, lit: lit.as_ref().map_or(1.0, |v| v[f] as f64), scattered, thermal }
            })
            .collect();
        Ok((sun, each))
    }

    /// What each facet sends toward an observer in the direction `observer` (the body's frame), per unit of its
    /// area: the radiance of its flat part and of its crater, each times the area in view projected, at the
    /// `wavelength` (m; W/m2/m/sr) or over all of them for `None` (W/m2/sr). `surface` the flat parts' temperatures
    /// (one a facet), `temperature` the elements' (one a column), the emissivity from `thermal`. Into `out`, one a
    /// facet; zero for a facet that faces away.
    ///
    /// For a flat facet this is `e B(T) mu_e`, the emitted radiance times the cosine: a disc's flux is its sum
    /// times each facet's area over the distance squared.
    pub fn radiance(
        &self,
        observer: [f64; 3],
        surface: ArrayView1<'_, Float>,
        temperature: ArrayView1<'_, Float>,
        thermal: Thermal<'_>,
        wavelength: Option<f64>,
        out: &mut [Float],
    ) -> Result<()> {
        let (facets, n) = (self.facets(), self.elements());
        self.check(&[
            ("flat temperatures", surface.len(), facets),
            ("element temperatures", temperature.len(), self.columns()),
            ("the result", out.len(), facets),
        ])?;
        if let Some(w) = wavelength
            && !(w > 0.0 && w.is_finite())
        {
            bail!("a wavelength of {w} m: it must be positive");
        }
        let observer = unit(observer).ok_or_else(|| anyhow::anyhow!("the observer's direction {observer:?} must be finite and not zero"))?;
        let (_, emissivity) = surfaces(thermal, facets)?;
        let b = |t: f64| match wavelength {
            Some(w) => planck(t, w),
            None => STEFAN_BOLTZMANN as f64 * t.powi(4) / PI,
        };
        let s = self.s;
        for_each_facet(out, 1, |f, out| {
            let out = &mut out[0];
            let mut v = vec![0.0; n];
            let local = self.local(f, observer);
            let mu_e = local[2];
            if !(mu_e > 0.0) {
                *out = 0.0;
                return;
            }
            self.seen_local(local, &mut v);
            let e = if emissivity.len() == 1 { emissivity[0] } else { emissivity[f] } as f64;
            let (mut shown, mut all) = (0.0, 0.0);
            for k in 0..n {
                let eb = e * b(temperature[f * n + k] as f64);
                shown += eb * v[k];
                all += eb;
            }
            let crater = shown / (n as f64 * (1.0 - s)) + mu_e * (1.0 - e) * s * (all / n as f64) / (1.0 - (1.0 - e) * s);
            let flat = e * b(surface[f] as f64) * mu_e;
            *out = ((1.0 - self.density) * flat + self.density * crater) as Float;
        });
        Ok(())
    }

    /// The ground of the elements' columns: each facet's column of `ground` (`layers` deep) for each of its
    /// elements, an array that is one value for the body, or the same across it, kept so.
    pub fn ground(&self, ground: GroundView<'_>, layers: usize) -> Result<Ground> {
        let facets = self.facets();
        ground.check(layers, facets)?;
        let n = self.elements();
        let repeat1 = |a: &ArrayView1<'_, Float>| if a.len() == 1 { a.to_owned() } else { Array1::from_shape_fn(facets * n, |c| a[c / n]) };
        let repeat2 = |a: &ndarray::ArrayView2<'_, Float>| {
            if a.ncols() == 1 { a.to_owned() } else { Array2::from_shape_fn((a.nrows(), facets * n), |(i, c)| a[[i, c / n]]) }
        };
        Ground::from_parts(
            repeat1(&ground.albedo),
            repeat1(&ground.emissivity),
            repeat2(&ground.conductivity),
            repeat2(&ground.density),
            repeat2(&ground.heat_capacity),
            ground.laws,
            layers,
            facets * n,
        )
    }
}

/// `job(f, piece)` for each facet's `width` values of `out`, on threads where there are any. Each facet's
/// arithmetic is its own, so the result is the same as one facet after another, to the bit.
pub(crate) fn for_each_facet<T: Send>(out: &mut [T], width: usize, job: impl Fn(usize, &mut [T]) + Sync + Send) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        out.par_chunks_mut(width).enumerate().with_min_len(16).for_each(|(f, o)| job(f, o));
    }
    #[cfg(target_arch = "wasm32")]
    out.chunks_mut(width).enumerate().for_each(|(f, o)| job(f, o));
}

/// `for_each_facet` with one value a facet beside its `width`.
pub(crate) fn for_each_facet_with<T: Send>(one: &mut [T], out: &mut [T], width: usize, job: impl Fn(usize, &mut T, &mut [T]) + Sync + Send) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        one.par_iter_mut().zip(out.par_chunks_mut(width)).enumerate().with_min_len(16).for_each(|(f, (a, o))| job(f, a, o));
    }
    #[cfg(target_arch = "wasm32")]
    one.iter_mut().zip(out.chunks_mut(width)).enumerate().for_each(|(f, (a, o))| job(f, a, o));
}

fn accumulate(v: &mut [f64; 3], w: [f64; 3]) {
    v[0] += w[0];
    v[1] += w[1];
    v[2] += w[2];
}

impl Element {
    fn new(bounds: Bounds) -> Self {
        let Bounds { u0, u1, phi0, width } = bounds;
        let phi1 = phi0 + width;
        let (t0, t1) = ((1.0 - u0).clamp(-1.0, 1.0).acos(), (1.0 - u1).clamp(-1.0, 1.0).acos());
        // int sin(t)^2 dt, for int rho du with u = 1 - cos t.
        let side = 0.5 * ((t1 - t0) - (t1.sin() * t1.cos() - t0.sin() * t0.cos()));
        let vector_area = [
            (phi1.sin() - phi0.sin()) * side,
            (phi0.cos() - phi1.cos()) * side,
            0.5 * width * ((u1 - 1.0).powi(2) - (u0 - 1.0).powi(2)),
        ];
        let centre = point(0.5 * (u0 + u1), phi0 + 0.5 * width);
        // The farthest of the corners and the edges' middles, with a margin: the edges bow out between them.
        let spread = [(u0, phi0), (u0, phi1), (u1, phi0), (u1, phi1), (u0, phi0 + 0.5 * width), (u1, phi0 + 0.5 * width), (0.5 * (u0 + u1), phi0), (0.5 * (u0 + u1), phi1)]
            .iter()
            .map(|&(u, f)| dot(centre, point(u, f)).clamp(-1.0, 1.0).acos())
            .fold(0.0, f64::max)
            * 1.05
            + 1e-9;
        Self { bounds, area: (u1 - u0) * width, vector_area, centre, spread }
    }
}

/// A cap of the unit sphere, `p . a >= c`, `a` a unit vector: the points of a crater that the rim hides from a
/// direction. Its circle is `p = c a + s (cos psi e1 + sin psi e2)`, `s = sqrt(1 - c^2)`, `e1 x e2 = a`.
struct Shadow {
    a: [f64; 3],
    c: f64,
    s: f64,
    radius: f64,
    e1: [f64; 3],
    e2: [f64; 3],
}

impl Shadow {
    fn new(a: [f64; 3], c: f64) -> Self {
        let a = unit(a).unwrap_or([0.0, 0.0, -1.0]);
        let k = if a[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let e1 = unit(cross(a, k)).expect("k is not along a");
        let e2 = cross(a, e1);
        Self { a, c, s: (1.0 - c * c).max(0.0).sqrt(), radius: c.clamp(-1.0, 1.0).acos(), e1, e2 }
    }

    /// Whether the cap holds the whole element (`Some(true)`), none of it (`Some(false)`), or the circle may cross
    /// it (`None`).
    fn covers(&self, el: &Element) -> Option<bool> {
        let apart = dot(el.centre, self.a).clamp(-1.0, 1.0).acos();
        if apart + el.spread < self.radius {
            Some(true)
        } else if apart - el.spread > self.radius {
            Some(false)
        } else {
            None
        }
    }

    fn inside(&self, p: [f64; 3]) -> bool {
        dot(p, self.a) > self.c
    }

    fn on_circle(&self, psi: f64) -> [f64; 3] {
        let (c, s) = (self.c, self.s * psi.cos());
        let t = self.s * psi.sin();
        [c * self.a[0] + s * self.e1[0] + t * self.e2[0], c * self.a[1] + s * self.e1[1] + t * self.e2[1], c * self.a[2] + s * self.e1[2] + t * self.e2[2]]
    }

    fn angle_of(&self, p: [f64; 3]) -> f64 {
        dot(p, self.e2).atan2(dot(p, self.e1))
    }

    /// Half of `int p x dp` along the circle from `psi0` to `psi1`, the cap on the left.
    fn arc(&self, psi0: f64, psi1: f64) -> [f64; 3] {
        let (ds, dc) = (psi1.sin() - psi0.sin(), psi1.cos() - psi0.cos());
        let (cs, ss) = (self.c * self.s, self.s * self.s * (psi1 - psi0));
        [0, 1, 2].map(|i| 0.5 * (-cs * (self.e1[i] * ds - self.e2[i] * dc) + ss * self.a[i]))
    }

    /// `int p dA` over the part of the element inside the cap: the two edges each inside the other, the
    /// element's run in its own sense and the circle's with the cap on its left, both as `arc` takes them.
    fn within(&self, b: &Bounds) -> [f64; 3] {
        let Bounds { u0, u1, phi0, width } = *b;
        let phi1 = phi0 + width;
        let (t0, t1) = ((1.0 - u0).clamp(-1.0, 1.0).acos(), (1.0 - u1).clamp(-1.0, 1.0).acos());
        let mut v = [0.0; 3];
        let mut crossings: [f64; 16] = [0.0; 16];
        let mut n = 0;
        // A crossing at a corner ends one run and starts the next: taken on both, within a rounding, since a
        // point too many only splits the circle once more where nothing changes, and one missed puts a whole arc
        // on the wrong side.
        const NEAR: f64 = 1e-9;
        // The element's edge, in order: along u0 from phi0 to phi1, up phi1 from t0 to t1, back along u1, down
        // phi0. Each run is cut where it crosses the circle, and what lies in the cap is kept.
        for edge in 0..4 {
            let mut cuts: [f64; 2] = [0.0; 2];
            let mut m = 0;
            match edge {
                0 | 2 => {
                    let (u, from, to) = if edge == 0 { (u0, phi0, phi1) } else { (u1, phi1, phi0) };
                    let (rho, z) = ((u * (2.0 - u)).max(0.0).sqrt(), u - 1.0);
                    let side = (self.a[0] * self.a[0] + self.a[1] * self.a[1]).sqrt() * rho;
                    if side > 1e-15 {
                        let q = (self.c - z * self.a[2]) / side;
                        if q.abs() < 1.0 {
                            let toward = self.a[1].atan2(self.a[0]);
                            for phi in [toward + q.acos(), toward - q.acos()] {
                                let mut t = if to > from { (phi - from).rem_euclid(2.0 * PI) / (to - from) } else { (from - phi).rem_euclid(2.0 * PI) / (from - to) };
                                // Just short of the run's start comes back as nearly a whole turn.
                                if t * (to - from).abs() > 2.0 * PI - NEAR {
                                    t = 0.0;
                                }
                                if t > NEAR && t < 1.0 - NEAR {
                                    cuts[m] = t;
                                    m += 1;
                                } else if t <= 1.0 + NEAR && n < crossings.len() {
                                    crossings[n] = self.angle_of(point(u, from + t.min(1.0) * (to - from)));
                                    n += 1;
                                }
                            }
                        }
                    }
                    cuts[..m].sort_by(f64::total_cmp);
                    let mut last = 0.0;
                    for &t in cuts[..m].iter().chain(std::iter::once(&1.0)) {
                        let (fa, fb) = (from + last * (to - from), from + t * (to - from));
                        let mid = point(u, 0.5 * (fa + fb));
                        if self.inside(mid) {
                            accumulate(&mut v, [-0.5 * z * rho * (fb.sin() - fa.sin()), 0.5 * z * rho * (fb.cos() - fa.cos()), 0.5 * rho * rho * (fb - fa)]);
                        }
                        if t < 1.0 && n < crossings.len() {
                            crossings[n] = self.angle_of(point(u, fb));
                            n += 1;
                        }
                        last = t;
                    }
                }
                _ => {
                    let (phi, from, to) = if edge == 1 { (phi1, t0, t1) } else { (phi0, t1, t0) };
                    let p = self.a[0] * phi.cos() + self.a[1] * phi.sin();
                    let q = -self.a[2];
                    let size = (p * p + q * q).sqrt();
                    if size > 1e-15 && (self.c / size).abs() < 1.0 {
                        let toward = p.atan2(q);
                        for t in [toward + (self.c / size).acos(), toward - (self.c / size).acos()] {
                            let t = (t + PI).rem_euclid(2.0 * PI) - PI;
                            let along = (t - from) / (to - from);
                            if along > NEAR && along < 1.0 - NEAR {
                                cuts[m] = along;
                                m += 1;
                            } else if along >= -NEAR && along <= 1.0 + NEAR && n < crossings.len() {
                                let t = from + along.clamp(0.0, 1.0) * (to - from);
                                crossings[n] = self.angle_of([t.sin() * phi.cos(), t.sin() * phi.sin(), -t.cos()]);
                                n += 1;
                            }
                        }
                    }
                    cuts[..m].sort_by(f64::total_cmp);
                    let meridian = |t: f64| [t.sin() * phi.cos(), t.sin() * phi.sin(), -t.cos()];
                    let mut last = 0.0;
                    for &c in cuts[..m].iter().chain(std::iter::once(&1.0)) {
                        let (ta, tb) = (from + last * (to - from), from + c * (to - from));
                        if self.inside(meridian(0.5 * (ta + tb))) {
                            accumulate(&mut v, [0.5 * phi.sin() * (tb - ta), -0.5 * phi.cos() * (tb - ta), 0.0]);
                        }
                        if c < 1.0 && n < crossings.len() {
                            crossings[n] = self.angle_of(meridian(tb));
                            n += 1;
                        }
                        last = c;
                    }
                }
            }
        }
        // The circle's runs inside the element.
        let holds = |p: [f64; 3]| {
            let u = 1.0 + p[2];
            u >= u0 && u <= u1 && (p[1].atan2(p[0]) - phi0).rem_euclid(2.0 * PI) <= width
        };
        if n == 0 {
            if holds(self.on_circle(0.0)) {
                accumulate(&mut v, self.arc(0.0, 2.0 * PI));
            }
        } else {
            let psi = &mut crossings[..n];
            psi.sort_by(f64::total_cmp);
            for i in 0..n {
                let (a, b) = (psi[i], if i + 1 < n { psi[i + 1] } else { psi[0] + 2.0 * PI });
                if holds(self.on_circle(0.5 * (a + b))) {
                    accumulate(&mut v, self.arc(a, b));
                }
            }
        }
        v
    }
}

/// What a facet's crater takes from the facet: its surface, its lit fraction, and the light other facets send it,
/// sunlight they scatter and their thermal radiation, as irradiances on its plane (W/m2).
struct Surface {
    albedo: f64,
    emissivity: f64,
    lit: f64,
    scattered: f64,
    thermal: f64,
}

/// Each facet's albedo and emissivity from what the thermal steps read: one value, or one a facet.
pub(crate) fn surfaces(thermal: Thermal<'_>, facets: usize) -> Result<(Array1<Float>, Array1<Float>)> {
    let (a, e) = match thermal {
        Thermal::Body(p) => (Array1::from_elem(1, p.albedo), Array1::from_elem(1, p.emissivity)),
        Thermal::Ground(g) => {
            for (name, v) in [("albedo", &g.albedo), ("emissivity", &g.emissivity)] {
                if v.len() != facets && v.len() != 1 {
                    bail!("{name} has {} values for {facets} facets: one a facet, or one for all", v.len());
                }
            }
            (g.albedo.to_owned(), g.emissivity.to_owned())
        }
    };
    if let Some(v) = a.iter().find(|v| !(**v >= 0.0 && **v < 1.0)) {
        bail!("an albedo of {v}: from 0 up to, not including, 1");
    }
    if let Some(v) = e.iter().find(|v| !(**v > 0.0 && **v <= 1.0)) {
        bail!("an emissivity of {v}: more than 0, up to 1");
    }
    Ok((a, e))
}

#[cfg(feature = "python")]
pub(crate) mod py {
    use numpy::{IntoPyArray, PyArray1, PyArray2, PyArray3};
    use pyo3::prelude::*;

    use super::super::core::GroundView;
    use super::super::core::py::{Ground, body, per_facet, value_error};
    use super::Thermal;
    use crate::Float;

    /// Roughness in the boundary condition: a spherical crater under each facet, cut into elements that each
    /// have a column of layers.
    ///
    /// ```python
    /// from kalast.tpm import core, roughness
    ///
    /// craters = roughness.CraterColumns(normals, gamma_deg=180.0, density=0.5, rings=4)
    /// t = core.columns(layers, facets, t0)                    # the facets' flat parts
    /// tc = core.columns(layers, craters.columns, t0)          # the craters' elements
    /// ground_c = craters.ground(ground)                       # their ground, a column each
    /// for _ in range(steps):
    ///     stepper.step(t, (1 - albedo) * flux * cosi * lit, ground, dt, dz)
    ///     stepper_c.step(tc, craters.absorbed(sun, flux, tc[0], ground, lit=lit), ground_c, dt, dz)
    /// seen = craters.radiance(observer, t[0], tc[0], ground, wavelength=10e-6)
    /// ```
    ///
    /// `gamma_deg` is the opening angle as `Crater` takes it (180 a hemisphere), `density` the share of each facet
    /// that craters cover, `rings` the rings of elements (`4 rings**2` elements, of equal area). Element `k` of
    /// facet `f` is column `f * elements + k`.
    ///
    /// Each element absorbs the sunlight that reaches it past the rim, the sunlight the crater scatters and the
    /// thermal radiation of the crater, with their reflections to every order: the crater is a sphere, in which
    /// every element sees the same share of every other. The rim's shadow and view are integrated exactly over
    /// each element, so the crater takes the sunlight through its opening whatever the number of elements.
    /// Without thermal inertia it is the crater of Lagerros (1998, equation 18), which `Crater` corrects a flat
    /// facet by.
    #[pyclass(unsendable, name = "CraterColumns", module = "kalast._rs.tpm.roughness")]
    pub struct CraterColumns {
        pub(crate) inner: super::CraterColumns,
    }

    /// `(n, 3)` numbers of either float width, or a list of triples, as rows: normals, directions.
    pub(crate) fn rows_of(v: &Bound<'_, PyAny>, name: &str) -> PyResult<Vec<[f64; 3]>> {
        let rows = if let Ok(a) = v.extract::<numpy::PyReadonlyArray2<'_, f64>>() {
            let a = a.as_array();
            (a.ncols() == 3).then(|| a.rows().into_iter().map(|r| [r[0], r[1], r[2]]).collect())
        } else if let Ok(a) = v.extract::<numpy::PyReadonlyArray2<'_, f32>>() {
            let a = a.as_array();
            (a.ncols() == 3).then(|| a.rows().into_iter().map(|r| [r[0] as f64, r[1] as f64, r[2] as f64]).collect())
        } else {
            v.extract::<Vec<[f64; 3]>>().ok()
        };
        rows.ok_or_else(|| pyo3::exceptions::PyTypeError::new_err(format!("{name} must be (n, 3) numbers: an array or a list of triples")))
    }

    /// Three numbers as a direction.
    fn as_direction(v: &Bound<'_, PyAny>, name: &str) -> PyResult<[f64; 3]> {
        v.extract::<[f64; 3]>().map_err(|_| pyo3::exceptions::PyTypeError::new_err(format!("{name} must be three numbers, a direction")))
    }

    /// The facets' albedo and emissivity (and the rest) from a `Properties` or a `Ground`, for one call.
    fn with_thermal<R>(prop: &Bound<'_, PyAny>, run: impl FnOnce(Thermal<'_>) -> anyhow::Result<R>) -> PyResult<R> {
        if let Ok(g) = prop.extract::<PyRef<'_, Ground>>() {
            let arrays = g.readonly(prop.py())?;
            return run(Thermal::Ground(arrays.view())).map_err(value_error);
        }
        let prop = body(prop)?;
        let p = prop.inner.borrow();
        run((&*p).into()).map_err(value_error)
    }

    /// Optional per-facet arrays.
    fn optional(v: Option<&Bound<'_, PyAny>>, name: &str) -> PyResult<Option<ndarray::Array1<Float>>> {
        v.filter(|v| !v.is_none()).map(|v| per_facet(v, name)).transpose()
    }

    #[pymethods]
    impl CraterColumns {
        #[new]
        #[pyo3(signature = (normals, gamma_deg=180.0, density=0.25, rings=4))]
        fn new(normals: &Bound<'_, PyAny>, gamma_deg: f64, density: f64, rings: usize) -> PyResult<Self> {
            let normals = rows_of(normals, "normals")?;
            super::CraterColumns::new(&normals, gamma_deg.to_radians(), density, rings).map(|inner| Self { inner }).map_err(value_error)
        }

        /// The opening angle (degrees): 180 a hemisphere.
        #[getter]
        fn gamma_deg(&self) -> f64 {
            self.inner.gamma().to_degrees()
        }

        /// The share of each facet that craters cover: it weighs what an observer sees.
        #[getter]
        fn density(&self) -> f64 {
            self.inner.density
        }

        #[setter]
        fn set_density(&mut self, v: f64) -> PyResult<()> {
            if !(0.0..=1.0).contains(&v) {
                return Err(pyo3::exceptions::PyValueError::new_err(format!("craters covering {v} of a facet: a share from 0 to 1")));
            }
            self.inner.density = v;
            Ok(())
        }

        #[getter]
        fn rings(&self) -> usize {
            self.inner.rings()
        }

        /// Elements a crater, `4 rings**2`.
        #[getter]
        fn elements(&self) -> usize {
            self.inner.elements()
        }

        #[getter]
        fn facets(&self) -> usize {
            self.inner.facets()
        }

        /// The elements' columns, `facets * elements`.
        #[getter]
        fn columns(&self) -> usize {
            self.inner.columns()
        }

        /// The share of what an element radiates that the crater takes back, `sin(gamma / 4)**2`: 0.5 for a
        /// hemisphere.
        #[getter]
        fn self_view(&self) -> f64 {
            self.inner.self_view()
        }

        /// The elements' centres on the unit sphere, `(elements, 3)`, the crater's floor at `(0, 0, -1)` and its rim
        /// at `z = -cos(gamma / 2)`.
        #[getter]
        fn centres<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray2<f64>> {
            let c = self.inner.centres();
            ndarray::Array2::from_shape_fn((c.len(), 3), |(i, j)| c[i][j]).into_pyarray(py)
        }

        /// Each facet's frame in the body's, `(facets, 3, 3)`: two directions in its plane, then its normal.
        #[getter]
        fn frames<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray3<f64>> {
            let fr = self.inner.frames();
            ndarray::Array3::from_shape_fn((fr.len(), 3, 3), |(f, i, j)| fr[f][i][j]).into_pyarray(py)
        }

        /// The ground of the elements' columns, from the facets': a `Ground` of `columns` columns, each facet's
        /// column for each of its elements, or `prop` itself for one `Properties`.
        #[pyo3(signature = (prop: "Properties | Ground"))]
        fn ground<'py>(&self, prop: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
            let py = prop.py();
            if let Ok(g) = prop.extract::<PyRef<'_, Ground>>() {
                let arrays = g.readonly(py)?;
                let view = GroundView { remainder: None, ..arrays.view() };
                let made = self.inner.ground(view, g.dim().0).map_err(value_error)?;
                return Ok(Bound::new(py, Ground::from_core(py, made))?.into_any());
            }
            body(prop)?;
            Ok(prop.clone())
        }

        /// For a direction in the body's frame, each element's mean of `max(cos, 0)` where the rim does not hide
        /// it, `(columns,)`: for the Sun, the share of the sunlight crossing the facet's plane that falls on the
        /// element; for an observer, its area in view, projected.
        fn seen<'py>(&self, py: Python<'py>, direction: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyArray1<f64>>> {
            let d = as_direction(direction, "direction")?;
            Ok(self.inner.seen(d).map_err(value_error)?.into_pyarray(py))
        }

        /// What each element absorbs (W/m2), `(columns,)`: the sunlight `flux` (W/m2 at the body) from the
        /// direction `sun` (the body's frame), past the rim, and what the crater scatters and emits; `temperature`
        /// the elements' surface temperatures (K, `(columns,)`); `lit` each facet's lit fraction; `scattered` and
        /// `thermal` what other facets send to each facet, as `exchange.absorbed` gives it.
        #[pyo3(signature = (sun, flux, temperature, prop: "Properties | Ground", lit=None, scattered=None, thermal=None))]
        #[allow(clippy::too_many_arguments)]
        fn absorbed<'py>(
            &self,
            py: Python<'py>,
            sun: &Bound<'py, PyAny>,
            flux: f64,
            temperature: &Bound<'py, PyAny>,
            prop: &Bound<'py, PyAny>,
            lit: Option<&Bound<'py, PyAny>>,
            scattered: Option<&Bound<'py, PyAny>>,
            thermal: Option<&Bound<'py, PyAny>>,
        ) -> PyResult<Bound<'py, PyArray1<Float>>> {
            let sun = as_direction(sun, "sun")?;
            let temperature = per_facet(temperature, "temperature")?;
            let lit = optional(lit, "lit")?;
            let (scattered, thermal) = incoming(scattered, thermal)?;
            let mut out = vec![0.0 as Float; self.inner.columns()];
            with_thermal(prop, |th| {
                let inc = scattered.as_ref().zip(thermal.as_ref()).map(|(a, b)| (a.view(), b.view()));
                self.inner.absorbed(sun, flux, lit.as_ref().map(|l| l.view()), temperature.view(), th, inc, &mut out)
            })?;
            Ok(out.into_pyarray(py))
        }

        /// The temperatures without conduction (K): `(flat, elements)`, each facet's flat part `(facets,)` and
        /// each element `(columns,)` at the balance of what it absorbs and radiates. `absorbed`'s inputs.
        #[pyo3(signature = (sun, flux, prop: "Properties | Ground", lit=None, scattered=None, thermal=None))]
        #[allow(clippy::type_complexity)]
        fn equilibrium<'py>(
            &self,
            py: Python<'py>,
            sun: &Bound<'py, PyAny>,
            flux: f64,
            prop: &Bound<'py, PyAny>,
            lit: Option<&Bound<'py, PyAny>>,
            scattered: Option<&Bound<'py, PyAny>>,
            thermal: Option<&Bound<'py, PyAny>>,
        ) -> PyResult<(Bound<'py, PyArray1<Float>>, Bound<'py, PyArray1<Float>>)> {
            let sun = as_direction(sun, "sun")?;
            let lit = optional(lit, "lit")?;
            let (scattered, thermal) = incoming(scattered, thermal)?;
            let mut flat = vec![0.0 as Float; self.inner.facets()];
            let mut out = vec![0.0 as Float; self.inner.columns()];
            with_thermal(prop, |th| {
                let inc = scattered.as_ref().zip(thermal.as_ref()).map(|(a, b)| (a.view(), b.view()));
                self.inner.equilibrium(sun, flux, lit.as_ref().map(|l| l.view()), th, inc, &mut flat, &mut out)
            })?;
            Ok((flat.into_pyarray(py), out.into_pyarray(py)))
        }

        /// What each facet sends toward the observer in the direction `observer` (the body's frame), per unit of
        /// its area, `(facets,)`: `(1 - density)` of its flat part's `e B(T) cos(e)` and `density` of its crater's,
        /// with what the crater reflects. At `wavelength` (m, W/m2/m/sr) or over all wavelengths for `None`
        /// (W/m2/sr). `surface` the flat parts' temperatures (K, `(facets,)`), `temperature` the elements'
        /// (`(columns,)`). Zero for a facet that faces away. A disc's flux is the sum of this times each facet's
        /// area, over the distance squared.
        #[pyo3(signature = (observer, surface, temperature, prop: "Properties | Ground", wavelength=None))]
        fn radiance<'py>(
            &self,
            py: Python<'py>,
            observer: &Bound<'py, PyAny>,
            surface: &Bound<'py, PyAny>,
            temperature: &Bound<'py, PyAny>,
            prop: &Bound<'py, PyAny>,
            wavelength: Option<f64>,
        ) -> PyResult<Bound<'py, PyArray1<Float>>> {
            let observer = as_direction(observer, "observer")?;
            let surface = per_facet(surface, "surface")?;
            let temperature = per_facet(temperature, "temperature")?;
            let mut out = vec![0.0 as Float; self.inner.facets()];
            with_thermal(prop, |th| self.inner.radiance(observer, surface.view(), temperature.view(), th, wavelength, &mut out))?;
            Ok(out.into_pyarray(py))
        }

        fn __repr__(&self) -> String {
            format!(
                "CraterColumns({} facets, opening {} deg, density {}, {} elements a crater)",
                self.inner.facets(),
                self.inner.gamma().to_degrees(),
                self.inner.density,
                self.inner.elements()
            )
        }
    }

    /// Both of what other facets send, or neither.
    #[allow(clippy::type_complexity)]
    fn incoming(
        scattered: Option<&Bound<'_, PyAny>>,
        thermal: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<(Option<ndarray::Array1<Float>>, Option<ndarray::Array1<Float>>)> {
        match (optional(scattered, "scattered")?, optional(thermal, "thermal")?) {
            (Some(s), None) => {
                let zeros = ndarray::Array1::zeros(s.len());
                Ok((Some(s), Some(zeros)))
            }
            (None, Some(t)) => Ok((Some(ndarray::Array1::zeros(t.len())), Some(t))),
            both => Ok(both),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::properties::Properties;
    use super::super::roughness::Crater;
    use super::*;

    fn measured() -> bool {
        std::env::var("KALAST_MEASURE").is_ok()
    }

    fn up(n: usize) -> Vec<[f64; 3]> {
        vec![[0.0, 0.0, 1.0]; n]
    }

    /// The direction at `incidence` from the normal and `azimuth` about it, in the frame of a facet facing `z`.
    fn toward(incidence: f64, azimuth: f64, fr: &[[f64; 3]; 3]) -> [f64; 3] {
        let (s, c) = (incidence.sin(), incidence.cos());
        let l = [s * azimuth.cos(), s * azimuth.sin(), c];
        [0, 1, 2].map(|i| fr[0][i] * l[0] + fr[1][i] * l[1] + fr[2][i] * l[2])
    }

    fn material(albedo: Float, emissivity: Float) -> Properties {
        Properties { albedo, emissivity, density: 1500.0, heat_capacity: 600.0, thermal_inertia: 200.0, conductivity: 0.04, diffusivity: 4.4e-8, ..Default::default() }
    }

    #[test]
    fn the_elements_share_the_cap_evenly() {
        for gamma in [0.6, 1.5, 2.4, PI] {
            let c = CraterColumns::new(&up(1), gamma, 1.0, 6).unwrap();
            assert_eq!(c.elements(), 4 * 36);
            // Equal areas that tile the cap, 2 pi (1 - cos theta_m), centres under the rim.
            let cap = 2.0 * PI * (1.0 - c.cos_rim());
            let areas: Vec<f64> = (0..c.elements()).map(|k| c.element(k).area).collect();
            assert!((areas.iter().sum::<f64>() - cap).abs() < 1e-12 * cap);
            assert!(areas.iter().all(|a| (a - cap / c.elements() as f64).abs() < 1e-12 * cap));
            for p in c.centres() {
                assert!((dot(p, p) - 1.0).abs() < 1e-12);
                assert!(p[2] <= -c.cos_rim() + 1e-12, "{p:?} above the rim");
            }
            // The Sun overhead lights the whole cap: the mean cosine is (1 + cos theta_m) / 2 = 1 - S.
            let mut d = vec![0.0; c.elements()];
            let mean = c.seen_local([0.0, 0.0, 1.0], &mut d);
            assert!((mean - (1.0 - c.self_view())).abs() < 1e-12, "gamma {gamma}: {mean} against {}", 1.0 - c.self_view());
        }
    }

    #[test]
    fn each_elements_vector_area_is_the_integral_round_its_edge() {
        // A cap that holds the whole sphere keeps every run of the edge: Stokes then gives back the closed form.
        let everything = Shadow::new([0.0, 0.0, -1.0], -1.0);
        for gamma in [0.8, 2.0, PI] {
            let c = CraterColumns::new(&up(1), gamma, 1.0, 5).unwrap();
            for k in 0..c.elements() {
                let el = c.element(k);
                let v = everything.within(&el.bounds);
                for i in 0..3 {
                    assert!((v[i] - el.vector_area[i]).abs() < 1e-13, "element {k}: {v:?} against {:?}", el.vector_area);
                }
            }
        }
    }

    #[test]
    fn the_sunlight_on_the_elements_is_what_crosses_the_opening() {
        // Whatever the rim's shadow and however few the elements: mu0 (1 - S) on average over the crater.
        let mut worst = 0.0f64;
        for rings in [1, 2, 3, 5, 8] {
            for gamma in [0.5, 1.2, 2.0, 2.8, PI] {
                let c = CraterColumns::new(&up(1), gamma, 1.0, rings).unwrap();
                let mut d = vec![0.0; c.elements()];
                for deg in [0.0, 10.0, 33.0, 45.0, 60.0, 75.0, 85.0, 89.0, 89.9] {
                    for az in [0.0, 0.3, 1.9, 4.0] {
                        let inc = (deg as f64).to_radians();
                        let mean = c.seen_local([inc.sin() * (az as f64).cos(), inc.sin() * (az as f64).sin(), inc.cos()], &mut d);
                        let want = inc.cos() * (1.0 - c.self_view());
                        worst = worst.max((mean - want).abs() / want);
                    }
                }
            }
        }
        if measured() {
            println!("largest relative error of the crater's sunlight: {worst:.1e}");
        }
        assert!(worst < 1e-7, "{worst}");
    }

    #[test]
    fn each_elements_share_is_its_integral() {
        // Against the plain sum over a fine grid of the element: mu where the ray toward d leaves past the rim.
        let c = CraterColumns::new(&up(1), 2.6, 1.0, 3).unwrap();
        let mut d = vec![0.0; c.elements()];
        let fine = 400;
        let mut worst = 0.0f64;
        for (deg, az) in [(20.0f64, 0.4f64), (55.0, 2.0), (80.0, 5.1), (88.0, 1.0)] {
            let dir = [deg.to_radians().sin() * az.cos(), deg.to_radians().sin() * az.sin(), deg.to_radians().cos()];
            c.seen_local(dir, &mut d);
            let r = [-2.0 * dir[2] * dir[0], -2.0 * dir[2] * dir[1], 1.0 - 2.0 * dir[2] * dir[2]];
            for k in 0..c.elements() {
                let b = c.element(k).bounds;
                let mut sum = 0.0;
                for i in 0..fine {
                    let u = b.u0 + (i as f64 + 0.5) / fine as f64 * (b.u1 - b.u0);
                    for j in 0..fine {
                        let p = point(u, b.phi0 + (j as f64 + 0.5) / fine as f64 * b.width);
                        let mu = -dot(p, dir);
                        if mu > 0.0 && dot(p, r) > -c.cos_rim() {
                            sum += mu;
                        }
                    }
                }
                worst = worst.max((sum / (fine * fine) as f64 - d[k]).abs());
            }
        }
        if measured() {
            println!("largest difference to a {fine} by {fine} grid an element: {worst:.1e}");
        }
        assert!(worst < 3e-3, "{worst}");
    }

    #[test]
    fn at_equilibrium_each_element_is_lagerros_equation_18() {
        // e sigma T^4 = (1 - A) F [m0 + S mu0 (A (1 - S) + e) / (1 - A S)]: with the crater's mean sunlight D,
        // which is mu0 (1 - S) exactly, in its place.
        let c = CraterColumns::new(&up(1), 2.4, 1.0, 6).unwrap();
        let fr = c.frames()[0];
        for (a, e) in [(0.0, 1.0), (0.1, 0.9), (0.4, 0.7)] {
            let prop = material(a as Float, e as Float);
            for deg in [0.0, 30.0, 70.0] {
                let sun = toward((deg as f64).to_radians(), 0.7, &fr);
                let (mut flat, mut out) = (vec![0.0; 1], vec![0.0; c.columns()]);
                c.equilibrium(sun, 1361.0, None, Thermal::Body(&prop), None, &mut flat, &mut out).unwrap();
                let d = c.seen(sun).unwrap();
                let dbar = d.iter().sum::<f64>() / d.len() as f64;
                let s = c.self_view();
                let sigma = STEFAN_BOLTZMANN as f64;
                for k in 0..c.elements() {
                    let want = ((1.0 - a) * 1361.0 * (d[k] + s * (a * (1.0 - s) + e) * dbar / ((1.0 - a * s) * (1.0 - s))) / (e * sigma)).powf(0.25);
                    let got = out[k] as f64;
                    assert!((got - want).abs() < 1e-5 * want, "A {a} e {e} at {deg} deg, element {k}: {got} K against {want} K");
                }
            }
        }
    }

    #[test]
    fn what_leaves_through_the_opening_is_what_came_in() {
        // At equilibrium the crater sends out through the opening, scattered and emitted, what entered it.
        let c = CraterColumns::new(&up(1), PI, 1.0, 6).unwrap();
        let fr = c.frames()[0];
        let sigma = STEFAN_BOLTZMANN as f64;
        for (a, e) in [(0.05, 0.95), (0.3, 0.6)] {
            let prop = material(a as Float, e as Float);
            let sun = toward(0.9, 2.0, &fr);
            let (mut flat, mut out) = (vec![0.0; 1], vec![0.0; c.columns()]);
            c.equilibrium(sun, 1000.0, None, Thermal::Body(&prop), None, &mut flat, &mut out).unwrap();
            let d = c.seen(sun).unwrap();
            let dbar = d.iter().sum::<f64>() / d.len() as f64;
            let s = c.self_view();
            let emitted = out.iter().map(|&t| e * sigma * (t as f64).powi(4)).sum::<f64>() / out.len() as f64;
            let jir = emitted / (1.0 - (1.0 - e) * s);
            let jv = a * 1000.0 * dbar / (1.0 - a * s);
            // Per unit area of the cap: what escapes is (1 - S) of the radiosities, what came in is F D.
            let out_ = (1.0 - s) * (jir + jv);
            assert!((out_ - 1000.0 * dbar).abs() < 1e-5 * 1000.0 * dbar, "A {a} e {e}: {out_} out, {} in", 1000.0 * dbar);
        }
    }

    /// What `Crater::correction` returns, from the columns at equilibrium: what the facet sends toward the
    /// observer over what a flat facet at its own equilibrium would.
    fn columns_correction(c: &CraterColumns, prop: &Properties, flux: f64, inc: f64, det: f64, psi: f64, lambda: f64) -> f64 {
        let fr = c.frames()[0];
        let (mut flat, mut elements) = (vec![0.0; 1], vec![0.0; c.columns()]);
        c.equilibrium(toward(inc, 0.0, &fr), flux, None, Thermal::Body(prop), None, &mut flat, &mut elements).unwrap();
        let mut seen = vec![0.0; 1];
        c.radiance(toward(det, psi, &fr), ArrayView1::from(&flat), ArrayView1::from(&elements), Thermal::Body(prop), Some(lambda), &mut seen).unwrap();
        seen[0] as f64 / (prop.emissivity as f64 * planck(flat[0] as f64, lambda) * det.cos())
    }

    #[test]
    fn the_observed_flux_is_kuehrts() {
        // Without conduction the crater's radiance seen through the opening is the integral Crater takes by its
        // own quadrature, converged at 512 nodes a side. The columns give it with one temperature an element, so
        // they come to it as the elements shrink, at first order: an element that the shadow's edge crosses is
        // part lit and part dark, and its one temperature is neither.
        let mut worst = 0.0f64;
        for &(gamma, density, a, e, lambda) in &[(PI, 0.5, 0.05, 0.95, 10e-6), (2.0, 0.8, 0.12, 0.9, 8e-6), (PI, 1.0, 0.3, 0.7, 20e-6)] {
            let kuehrt = Crater { gamma, density, emissivity: e, albedo: a, rh: 1.3, wavelength: lambda, ntheta: 512, nphi: 512, solar_constant: 1361.0 };
            let prop = material(a as Float, e as Float);
            let (coarse, fine) = (CraterColumns::new(&up(1), gamma, density, 8).unwrap(), CraterColumns::new(&up(1), gamma, density, 32).unwrap());
            for &(sun_deg, det_deg, psi_deg) in &[(0.0, 0.0, 0.0), (30.0, 30.0, 0.0), (60.0, 20.0, 30.0), (45.0, 60.0, 150.0), (70.0, 50.0, 90.0)] {
                let (inc, det, psi) = ((sun_deg as f64).to_radians(), (det_deg as f64).to_radians(), (psi_deg as f64).to_radians());
                let (r, _, _) = kuehrt.correction(inc, det, psi);
                let flux = 1361.0 / (1.3 * 1.3);
                let (r8, r32) = (columns_correction(&coarse, &prop, flux, inc, det, psi, lambda), columns_correction(&fine, &prop, flux, inc, det, psi, lambda));
                let (e8, e32) = ((r8 - r).abs() / r, (r32 - r).abs() / r);
                worst = worst.max(e32);
                if measured() {
                    println!(
                        "gamma {:5.1} f {density} A {a} e {e} {:4.1} um, sun {sun_deg} det {det_deg} psi {psi_deg}: Kuehrt {r:.5}, columns {r8:.5} (8 rings, {e8:.1e}), {r32:.5} (32 rings, {e32:.1e})",
                        gamma.to_degrees(),
                        lambda * 1e6
                    );
                }
                assert!(e32 <= (0.6 * e8).max(3e-4), "no nearer with smaller elements: {e8} then {e32}");
            }
        }
        assert!(worst < 3e-3, "largest difference at 32 rings: {worst}");
    }

    /// A facet on the equator of a body turning in `period` (s), its crater's columns stepped through `days`
    /// turns by Crank-Nicolson; the elements' surfaces at each step of the last turn, with the sunlight's mean
    /// share on the crater, `D`, at each.
    #[allow(clippy::type_complexity)]
    fn turned(prop: &Properties, gamma: f64, rings: usize, period: f64, days: usize, steps: usize, scheme: super::super::stepper::Scheme) -> (CraterColumns, Vec<Vec<Float>>, Vec<f64>) {
        use super::super::stepper::{Stepper, Surface};
        let c = CraterColumns::new(&up(1), gamma, 1.0, rings).unwrap();
        let skin = (prop.diffusivity as f64 * period / PI).sqrt();
        let (dz, layers) = ((skin / 8.0) as Float, 6 * 8);
        let dt = (period / steps as f64) as Float;
        let mut t = Array2::from_elem((layers, c.columns()), 250.0 as Float);
        let mut stepper = Stepper::new(scheme);
        stepper.newton.threshold = 1e-4;
        let mut flux = vec![0.0 as Float; c.columns()];
        let (mut surfaces, mut shares) = (Vec::new(), Vec::new());
        let mut d = vec![0.0; c.elements()];
        for step in 0..days * steps {
            let w = 2.0 * PI * (step as f64 + 0.5) / steps as f64;
            let sun = [w.sin(), 0.0, w.cos()];
            c.absorbed(sun, 1361.0, None, t.row(0), Thermal::Body(prop), None, &mut flux).unwrap();
            if step >= (days - 1) * steps {
                shares.push(c.seen_local(sun, &mut d));
            }
            stepper.step(t.view_mut(), Surface::Flux(ArrayView1::from(&flux)), prop, dt, dz, 0.0).unwrap();
            if step >= (days - 1) * steps {
                surfaces.push(t.row(0).to_vec());
            }
        }
        (c, surfaces, shares)
    }

    fn regolith(albedo: Float, emissivity: Float, inertia: Float) -> Properties {
        let (density, heat_capacity) = (1500.0, 600.0);
        let conductivity = inertia * inertia / (density * heat_capacity);
        Properties { albedo, emissivity, density, heat_capacity, thermal_inertia: inertia, conductivity, diffusivity: conductivity / (density * heat_capacity), ..Default::default() }
    }

    #[test]
    fn over_a_turn_the_crater_sends_out_what_it_takes() {
        // With conduction the heat a day stores comes back at night: over a settled turn, what leaves through
        // the opening, scattered and emitted, is what came in (the E_CONS of Rozitis & Green 2011, their 35).
        let (a, e) = (0.1, 0.9);
        let prop = regolith(a as Float, e as Float, 200.0);
        let (c, surfaces, shares) = turned(&prop, PI, 4, 6.0 * 3600.0, 60, 400, super::super::stepper::Scheme::CrankNicolson);
        let s = c.self_view();
        let sigma = STEFAN_BOLTZMANN as f64;
        let (mut came, mut left) = (0.0, 0.0);
        for (t, dbar) in surfaces.iter().zip(&shares) {
            let emitted = t.iter().map(|&t| e * sigma * (t as f64).powi(4)).sum::<f64>() / t.len() as f64;
            came += 1361.0 * dbar;
            left += (1.0 - s) * (a * 1361.0 * dbar / (1.0 - a * s) + emitted / (1.0 - (1.0 - e) * s));
        }
        let ratio = left / came;
        if measured() {
            println!("over the last of 60 turns, out / in = {ratio:.6}");
        }
        assert!((ratio - 1.0).abs() < 2e-3, "out / in = {ratio}");
    }

    #[test]
    fn without_inertia_the_columns_are_at_equilibrium() {
        // A ground that holds almost no heat follows the sunlight: its columns are the crater's equilibrium, to
        // what the steps leave. With the Sun overhead nothing changes from a step to the next; 45 degrees down
        // the crater's own radiation, taken from the step before, lags by a step as the shadow moves: first order
        // in the step, 1.4 K at most at 400 steps a turn on the elements at the shadow's edge, beside the 0.3 K
        // that the ground's own inertia keeps.
        let prop = regolith(0.1, 0.9, 0.5);
        let mut lag = Vec::new();
        for steps in [400, 800, 1600] {
            let (c, surfaces, _) = turned(&prop, 2.4, 3, 6.0 * 3600.0, 2, steps, super::super::stepper::Scheme::Bdf2);
            for (k, step) in [0, steps / 8].into_iter().enumerate() {
                let w = 2.0 * PI * (step as f64 + 0.5) / steps as f64;
                let (mut flat, mut want) = (vec![0.0; 1], vec![0.0; c.columns()]);
                c.equilibrium([w.sin(), 0.0, w.cos()], 1361.0, None, Thermal::Body(&prop), None, &mut flat, &mut want).unwrap();
                let worst = surfaces[step].iter().zip(&want).map(|(g, w)| (g - w).abs()).fold(0.0 as Float, Float::max);
                if measured() {
                    println!("{steps} steps a turn, {:.0} degrees from noon: {worst:.3} K at most from the equilibrium", w.to_degrees());
                }
                if k == 0 {
                    assert!(worst < 0.3, "{worst} K at noon");
                } else {
                    lag.push(worst);
                }
            }
        }
        // A part that is the ground's own lag, and one of first order in the step: a + b / steps.
        let (d1, d2) = (lag[0] - lag[1], lag[1] - lag[2]);
        assert!(d1 > 0.0 && d2 > 0.0 && (1.6..2.5).contains(&(d1 / d2)), "{lag:?}");
    }

    #[test]
    fn the_elements_ground_is_each_facets_column() {
        let c = CraterColumns::new(&up(3), PI, 0.5, 1).unwrap();
        let prop = material(0.1, 0.9);
        let mut g = Ground::new(&prop, 5, 3).unwrap();
        g.albedo[1] = 0.3;
        g.conductivity[[2, 2]] = 0.5;
        let e = c.ground(g.view(), 5).unwrap();
        assert_eq!(e.dim(), (5, 12));
        for col in 0..12 {
            assert_eq!(e.albedo[col], g.albedo[col / 4]);
            for i in 0..5 {
                assert_eq!(e.conductivity[[i, col]], g.conductivity[[i, col / 4]]);
            }
        }
        // What is one value for the body stays one.
        let (graded, _) = Ground::graded(&prop, 3, 0.01, 0.2, 1.2).unwrap();
        let e = c.ground(graded.view(), graded.dim().0).unwrap();
        assert_eq!(e.conductivity.ncols(), 1);
        assert_eq!(e.dim().1, 12);
    }

    /// Every facet on threads is that facet alone: what each element absorbs, the equilibrium and what an
    /// observer sees, to the bit.
    #[test]
    fn the_facets_on_threads_are_each_facet_alone() {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
        let normals: Vec<[f64; 3]> = (0..300)
            .map(|k| {
                let (u, v) = ((k as f64 * 0.618034).fract(), (k as f64 * 0.414214).fract());
                let z = 2.0 * u - 1.0;
                let r = (1.0 - z * z).sqrt();
                [r * (2.0 * PI * v).cos(), r * (2.0 * PI * v).sin(), z]
            })
            .collect();
        let c = CraterColumns::new(&normals, 2.6, 0.6, 3).unwrap();
        let n = c.elements();
        let prop = material(0.12, 0.9);
        let temperature: Vec<Float> = (0..c.columns()).map(|k| 150.0 + 200.0 * ((k * 37 % 101) as Float / 101.0)).collect();
        let surface: Vec<Float> = (0..c.facets()).map(|f| 180.0 + 150.0 * ((f * 13 % 31) as Float / 31.0)).collect();
        let lit: Vec<Float> = (0..c.facets()).map(|f| if f % 7 == 0 { 0.4 } else { 1.0 }).collect();
        let (sc, th): (Vec<Float>, Vec<Float>) = (0..c.facets()).map(|f| (3.0 * (f % 5) as Float, 20.0 * (f % 3) as Float)).unzip();
        let sun = [0.3, -0.5, 0.81];
        let observer = [-0.2, 0.4, 0.89];
        let (mut absorbed, mut flat, mut equilibrium, mut seen) = (vec![0.0; c.columns()], vec![0.0; c.facets()], vec![0.0; c.columns()], vec![0.0; c.facets()]);
        pool.install(|| {
            let inc = Some((ArrayView1::from(&sc), ArrayView1::from(&th)));
            c.absorbed(sun, 1300.0, Some(ArrayView1::from(&lit)), ArrayView1::from(&temperature), Thermal::Body(&prop), inc, &mut absorbed).unwrap();
            c.equilibrium(sun, 1300.0, Some(ArrayView1::from(&lit)), Thermal::Body(&prop), inc, &mut flat, &mut equilibrium).unwrap();
            c.radiance(observer, ArrayView1::from(&surface), ArrayView1::from(&temperature), Thermal::Body(&prop), Some(10e-6), &mut seen).unwrap();
        });
        for f in 0..c.facets() {
            let one = CraterColumns::new(&normals[f..f + 1], 2.6, 0.6, 3).unwrap();
            let t = &temperature[f * n..(f + 1) * n];
            let inc = Some((ArrayView1::from(&sc[f..f + 1]), ArrayView1::from(&th[f..f + 1])));
            let (mut a, mut fl, mut e, mut r) = (vec![0.0; n], vec![0.0; 1], vec![0.0; n], vec![0.0; 1]);
            one.absorbed(sun, 1300.0, Some(ArrayView1::from(&lit[f..f + 1])), ArrayView1::from(t), Thermal::Body(&prop), inc, &mut a).unwrap();
            one.equilibrium(sun, 1300.0, Some(ArrayView1::from(&lit[f..f + 1])), Thermal::Body(&prop), inc, &mut fl, &mut e).unwrap();
            one.radiance(observer, ArrayView1::from(&surface[f..f + 1]), ArrayView1::from(t), Thermal::Body(&prop), Some(10e-6), &mut r).unwrap();
            let same = |x: &[Float], y: &[Float]| x.iter().zip(y).all(|(p, q)| p.to_bits() == q.to_bits());
            assert!(same(&absorbed[f * n..(f + 1) * n], &a), "facet {f}: absorbed");
            assert!(same(&equilibrium[f * n..(f + 1) * n], &e) && flat[f].to_bits() == fl[0].to_bits(), "facet {f}: equilibrium");
            assert!(seen[f].to_bits() == r[0].to_bits(), "facet {f}: radiance");
        }
    }

    #[test]
    fn what_makes_no_sense_is_refused() {
        assert!(CraterColumns::new(&up(1), 0.0, 0.5, 4).is_err());
        assert!(CraterColumns::new(&up(1), 3.5, 0.5, 4).is_err());
        assert!(CraterColumns::new(&up(1), PI, 1.5, 4).is_err());
        assert!(CraterColumns::new(&up(1), PI, 0.5, 0).is_err());
        assert!(CraterColumns::new(&[[0.0, 0.0, 0.0]], PI, 0.5, 4).is_err());
        let c = CraterColumns::new(&up(2), PI, 0.5, 2).unwrap();
        let prop = material(0.1, 0.9);
        let t = vec![200.0 as Float; c.columns()];
        let mut out = vec![0.0; c.columns()];
        assert!(c.absorbed([0.0, 0.0, 1.0], -1.0, None, ArrayView1::from(&t), Thermal::Body(&prop), None, &mut out).is_err());
        assert!(c.absorbed([0.0, 0.0, 0.0], 1.0, None, ArrayView1::from(&t), Thermal::Body(&prop), None, &mut out).is_err());
        assert!(c.absorbed([0.0, 0.0, 1.0], 1.0, None, ArrayView1::from(&t[1..]), Thermal::Body(&prop), None, &mut out).is_err());
    }
}




