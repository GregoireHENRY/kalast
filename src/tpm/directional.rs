//! The first scattering of the sunlight between facets by a reflectance law: Lommel–Seeliger's or Hapke's in place
//! of Lambert's.
//!
//! A facet lit at `mu0 = cos i` scatters `A(mu0) E` of the sunlight `E` falling on it, with the radiance
//! `E f_r(mu0, mu)` in a direction at `mu = n . w`. Its share that reaches facet `j` is
//! `Phi_ij = int over j of f_r mu dOmega`; for Lambert `pi f_r = A` and `Phi_ij = A F_ij`, the exchange as it was.
//!
//! - Lommel–Seeliger: `pi f_r = (w/4) / (mu0 + mu)`, `w = 2 A0 / (1 - ln 2)`, whose integral over the sky is
//!   kalast's albedo law (`core::Laws::lommel_seeliger`) exactly.
//! - Hapke, isotropic scatterers with his approximate `H(x) = (1 + 2x) / (1 + 2 gamma x)`:
//!   `pi f_r ∝ H(mu0) H(mu) / (mu0 + mu)`, `gamma = (1 - A0) / (1 + 2 A0)`, scaled at each `mu0` so that its
//!   integral is kalast's Hapke albedo law: with the approximate `H` the two differ by a little.
//!
//! What a facet scatters toward another is taken along the line between their centres, `mu_ij = n_i . d_ij`. Within
//! a body, what the facet's own body catches of its scattered light comes from rays, as the forces' escape vectors
//! do: the cosine-weighted rays from four points on the facet, each counted at its height `mu` when it meets the
//! body. The share caught at `mu0` is then `sum over the caught f_r(mu0, mu) / sum over all f_r(mu0, mu)` for any
//! law. The light caught is shared among the facets of the body that the facet sees, in proportion to
//! `F_ij f_r(mu0, mu_ij)`, so that the body keeps exactly what it catches. Toward another body,
//! `Phi_ij = pi f_r(mu0, mu_ij) F_ij`.
//!
//! The first irradiance on a facet, `G1_j = sum_i F_ji E_i (Phi_ij / F_ij)` (reciprocity, as the exchange takes
//! it), is scattered again without a preferred direction with its albedo, as the exchange does:
//! `J' = A G1 + A F J'`; the facet absorbs `(1 - A)(G1 + F J')`. With Lambert's law this is the exchange as it was,
//! and `absorbed` calls it.

use anyhow::{Result, bail};
use glam::DVec3;

use super::exchange::{self, Absorbed, Bounces, ViewFactors};
use super::forces::{Facet, Triangle};
use crate::Float;

/// A reflectance law for the first scattering of the sunlight between facets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Law {
    /// Without a preferred direction, the albedo given: the exchange as it was.
    Lambert,
    /// `pi f_r = (w/4) / (mu0 + mu)`, `w = 2 A0 / (1 - ln 2)`.
    LommelSeeliger,
    /// Isotropic scatterers, `pi f_r ∝ H(mu0) H(mu) / (mu0 + mu)`, scaled to kalast's Hapke albedo law.
    Hapke,
}

impl Law {
    pub fn parse(name: &str) -> Result<Self> {
        match name.to_ascii_lowercase().replace(['_', ' '], "-").as_str() {
            "lambert" => Ok(Law::Lambert),
            "lommel-seeliger" | "lommel" => Ok(Law::LommelSeeliger),
            "hapke" => Ok(Law::Hapke),
            _ => bail!("a scattering law \"{name}\": \"lambert\", \"lommel-seeliger\" or \"hapke\""),
        }
    }

    /// What a facet of albedo `a0` at normal incidence scatters at `mu0`: kalast's albedo laws.
    pub fn albedo(self, a0: f64, mu0: f64) -> f64 {
        let mu = mu0.clamp(0.0, 1.0);
        match self {
            Law::Lambert => a0,
            Law::LommelSeeliger => {
                let r = if mu > 0.0 { 1.0 - mu * (1.0 + 1.0 / mu).ln() } else { 1.0 };
                (a0 * r / (1.0 - std::f64::consts::LN_2)).min(1.0)
            }
            Law::Hapke => {
                let gamma = (1.0 - a0) / (1.0 + 2.0 * a0);
                (a0 * (1.0 + 2.0 * gamma) / (1.0 + 2.0 * gamma * mu)).min(1.0)
            }
        }
    }
}

/// A facet's law at its incidence, `pi f_r(mu0, mu)` as a function of `mu`.
#[derive(Clone, Copy, Debug)]
pub struct Brdf {
    law: Law,
    mu0: f64,
    gamma: f64,
    k: f64,
    albedo: f64,
}

/// Gauss–Legendre nodes and weights on [0, 1], 16 of them.
const GAUSS: [(f64, f64); 8] = [
    (0.0950125098376374, 0.1894506104550685),
    (0.2816035507792589, 0.1826034150449236),
    (0.4580167776572274, 0.1691565193950025),
    (0.6178762444026438, 0.1495959888165767),
    (0.7554044083550030, 0.1246289712555339),
    (0.8656312023878318, 0.0951585116824928),
    (0.9445750230732326, 0.0622535239386479),
    (0.9894009349916499, 0.0271524594117541),
];

impl Brdf {
    pub fn new(law: Law, a0: f64, mu0: f64) -> Self {
        let mu0 = mu0.clamp(1e-9, 1.0);
        let albedo = law.albedo(a0, mu0);
        let gamma = (1.0 - a0) / (1.0 + 2.0 * a0);
        let k = match law {
            Law::Lambert => albedo,
            Law::LommelSeeliger => a0 / (2.0 * (1.0 - std::f64::consts::LN_2)),
            Law::Hapke => {
                // k so that 2 int_0^1 k H(mu) mu / (mu0 + mu) dmu = A(mu0).
                let h = |x: f64| (1.0 + 2.0 * x) / (1.0 + 2.0 * gamma * x);
                let mut sum = 0.0;
                for &(t, w) in &GAUSS {
                    for x in [0.5 * (1.0 - t), 0.5 * (1.0 + t)] {
                        sum += 0.5 * w * h(x) * x / (mu0 + x);
                    }
                }
                albedo / (2.0 * sum)
            }
        };
        Self { law, mu0, gamma, k, albedo }
    }

    /// What the facet scatters in all, `A(mu0)`.
    pub fn albedo(&self) -> f64 {
        self.albedo
    }

    /// `pi f_r(mu0, mu)`: the radiance toward `mu` over the irradiance, times pi. 0 below the horizon.
    pub fn at(&self, mu: f64) -> f64 {
        if mu <= 0.0 {
            return 0.0;
        }
        match self.law {
            Law::Lambert => self.k,
            Law::LommelSeeliger => self.k / (self.mu0 + mu),
            Law::Hapke => self.k * (1.0 + 2.0 * mu) / (1.0 + 2.0 * self.gamma * mu) / (self.mu0 + mu),
        }
    }
}

/// Scattering by a law between the facets of one body or more: their geometry, and what each facet's own body
/// catches of what it scatters, counted by rays at each height of their pattern.
#[derive(Clone, Debug)]
pub struct Scattering {
    law: Law,
    facets: Vec<Facet>,
    owner: Vec<u32>,
    /// The pattern's heights `mu`, one a pair of its directions.
    heights: Vec<f64>,
    /// `[i * heights + h]`: of the 8 rays at height `h` from facet `i` (4 points, a pair each), those meeting its
    /// own body.
    caught: Vec<u8>,
}

impl Scattering {
    /// Every body's triangles in one frame, the bodies they make (`(first, count)`, following each other from facet
    /// 0), the law, and the rays a point (even, 2 or more) that count what each facet's own body catches.
    pub fn new(triangles: &[Triangle], bodies: &[(usize, usize)], law: Law, directions: usize) -> Result<Self> {
        let n = triangles.len();
        let mut next = 0;
        for (b, &(first, count)) in bodies.iter().enumerate() {
            if first != next || count == 0 {
                bail!("body {b}: facets {first} to {}, where the bodies are to follow each other from facet 0", first + count);
            }
            next += count;
        }
        if next != n || bodies.is_empty() {
            bail!("the bodies hold {next} facets of {n}");
        }
        if directions < 2 || directions % 2 == 1 {
            bail!("{directions} directions a point: an even number, 2 or more");
        }
        let facets: Vec<Facet> = triangles.iter().map(Facet::of).collect();
        let mut owner = vec![0_u32; n];
        for (b, &(first, count)) in bodies.iter().enumerate() {
            owner[first..first + count].fill(b as u32);
        }
        let pattern = super::forces::pattern(directions);
        let heights: Vec<f64> = pattern.iter().step_by(2).map(|d| d.z).collect();
        let nh = heights.len();
        let mut caught = vec![0_u8; n * nh];
        for &(first, count) in bodies {
            let own = &triangles[first..first + count];
            let wide: Vec<crate::rays::Triangle> = own.iter().map(|t| t.map(|p| [p.x as f64, p.y as f64, p.z as f64])).collect();
            let bvh = crate::rays::Bvh::new(&wide);
            let (lo, hi) = wide.iter().flatten().fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(lo, hi), p| {
                let p = DVec3::from_array(*p);
                (lo.min(p), hi.max(p))
            });
            let reach = 2.0 * (hi - lo).length() + 1.0;
            let rows = exchange::each(count, |k| {
                let f = &facets[first + k];
                let mut row = vec![0_u8; nh];
                if !(f.area > 0.0) {
                    return row;
                }
                let [a, b, c] = wide[k].map(DVec3::from_array);
                let (ab, bc, ca) = ((a + b) / 2.0, (b + c) / 2.0, (c + a) / 2.0);
                let points = [(a + ab + ca) / 3.0, (ab + b + bc) / 3.0, (ca + bc + c) / 3.0, (ab + bc + ca) / 3.0];
                let t1 = f.normal.any_orthonormal_vector();
                let t2 = f.normal.cross(t1);
                for (p, point) in points.iter().enumerate() {
                    let (s, co) = (p as f64 * std::f64::consts::FRAC_PI_4).sin_cos();
                    for (m, d) in pattern.iter().enumerate() {
                        let (x, y) = (co * d.x - s * d.y, s * d.x + co * d.y);
                        let w = t1 * x + t2 * y + f.normal * d.z;
                        if bvh.blocked_ray(point.to_array(), w.to_array(), reach, [k as u32, k as u32]) {
                            row[m / 2] += 1;
                        }
                    }
                }
                row
            });
            for (k, row) in rows.into_iter().enumerate() {
                caught[(first + k) * nh..(first + k + 1) * nh].copy_from_slice(&row);
            }
        }
        Ok(Self { law, facets, owner, heights, caught })
    }

    pub fn law(&self) -> Law {
        self.law
    }

    pub fn facets(&self) -> usize {
        self.facets.len()
    }

    /// The share of what facet `i` scatters by `brdf` that its own body catches.
    pub fn caught_share(&self, i: usize, brdf: &Brdf) -> f64 {
        let nh = self.heights.len();
        let (mut caught, mut all) = (0.0, 0.0);
        for (h, &mu) in self.heights.iter().enumerate() {
            let f = brdf.at(mu);
            caught += self.caught[i * nh + h] as f64 * f;
            all += 8.0 * f;
        }
        if all > 0.0 { caught / all } else { 0.0 }
    }

    /// Facet `i`'s centre, normal and area, and its body.
    pub(crate) fn facet(&self, i: usize) -> (&Facet, u32) {
        (&self.facets[i], self.owner[i])
    }

    /// The pattern's heights, and the counts of the rays meeting each facet's own body at each (of 8).
    pub(crate) fn counts(&self) -> (&[f64], &[u8]) {
        (&self.heights, &self.caught)
    }

    /// `n_i . d_ij`: how high facet `j` is seen over facet `i`, from centre to centre.
    fn height(&self, i: usize, j: usize) -> f64 {
        let d = self.facets[j].centre - self.facets[i].centre;
        let length = d.length();
        if length > 0.0 { self.facets[i].normal.dot(d) / length } else { 0.0 }
    }
}

/// What every facet absorbs from the others, as `exchange::absorbed_with`, the sunlight's first scattering by
/// `scattering`'s law. `sun` is the direction of the Sun in the triangles' frame; `incident` the sunlight falling on
/// each facet (W/m2, its lit share in it); `albedo` each facet's albedo at normal incidence, its law's `A0`. With
/// `Law::Lambert` this is `absorbed_with`, `incident_albedo` its albedo for the direct sunlight.
#[allow(clippy::too_many_arguments)]
pub fn absorbed(
    factors: &ViewFactors,
    albedo: &[Float],
    emissivity: &[Float],
    incident: Option<&[Float]>,
    incident_albedo: Option<&[Float]>,
    temperature: Option<&[Float]>,
    sun: DVec3,
    scattering: &Scattering,
    bounces: Bounces,
) -> Result<Absorbed> {
    let n = factors.rows();
    if scattering.facets() != n {
        bail!("a scattering law for {} facets and view factors for {n}", scattering.facets());
    }
    if scattering.law == Law::Lambert {
        return exchange::absorbed_with(factors, albedo, emissivity, incident, incident_albedo, temperature, bounces);
    }
    exchange::check(factors, albedo, emissivity, incident, temperature, bounces)?;
    let sun = sun.normalize_or_zero();
    if !sun.is_finite() || sun == DVec3::ZERO {
        bail!("the direction of the Sun is {sun}");
    }
    let thermal = exchange::absorbed_with(factors, albedo, emissivity, None, None, temperature, bounces)?;
    let Some(incident) = incident else {
        return Ok(Absorbed { scattered: vec![0.0; n], ..thermal });
    };
    let (start, column, value) = factors.csr();
    let law = scattering.law;
    let brdfs: Vec<Option<Brdf>> = (0..n)
        .map(|i| {
            let mu0 = scattering.facets[i].normal.dot(sun);
            (incident[i] > 0.0 && mu0 > 0.0).then(|| Brdf::new(law, albedo[i] as f64, mu0))
        })
        .collect();
    // What sends a facet's caught light to the facets of its own body, in proportion to F_ij f_r(mu_ij).
    let kappa: Vec<f64> = exchange::each(n, |i| {
        let Some(b) = brdfs[i] else { return 0.0 };
        let caught = scattering.caught_share(i, &b);
        if caught == 0.0 {
            return 0.0;
        }
        let mut sum = 0.0;
        for k in start[i]..start[i + 1] {
            let j = column[k] as usize;
            if j != i && scattering.owner[j] == scattering.owner[i] {
                sum += value[k] as f64 * b.at(scattering.height(i, j));
            }
        }
        if sum > 0.0 { b.albedo() * caught / sum } else { 0.0 }
    });
    // The first irradiance on each facet, gathered over its row: F_ji E_i (Phi_ij / F_ij).
    let first: Vec<f64> = exchange::each(n, |j| {
        let mut sum = 0.0;
        for k in start[j]..start[j + 1] {
            let i = column[k] as usize;
            let Some(b) = brdfs[i] else { continue };
            if i == j {
                continue;
            }
            let f = b.at(scattering.height(i, j));
            let psi = if scattering.owner[i] == scattering.owner[j] { kappa[i] * f } else { f };
            sum += value[k] as f64 * incident[i] as f64 * psi;
        }
        sum
    });
    // The scatterings after it, without a preferred direction, as the exchange follows them: `bounces.most` counts
    // this first one too.
    let a: Vec<f64> = albedo.iter().map(|&x| x as f64).collect();
    let (more, passes) = if bounces.most == 1 {
        (vec![0.0; n], 1)
    } else {
        let source: Vec<f64> = first.iter().zip(&a).map(|(g, a)| g * a).collect();
        let rest = Bounces { most: bounces.most.saturating_sub(1), ..bounces };
        let (j, passes) = exchange::radiosity(factors, &source, &a, rest, "scattered sunlight")?;
        (factors.product(&j), passes + 1)
    };
    let scattered = (0..n).map(|i| ((1.0 - a[i]) * (first[i] + more[i])) as Float).collect();
    Ok(Absorbed { scattered, scattered_bounces: passes, ..thermal })
}

#[cfg(feature = "python")]
pub(crate) mod py {
    use numpy::PyReadonlyArray3;
    use pyo3::prelude::*;

    use super::super::core::py::value_error;
    use super::{Law, Triangle};
    use crate::Float;

    /// The sunlight's first scattering between facets by a reflectance law,
    /// for `exchange.absorbed(..., scattering=sc, sun=s)`: Lommel–Seeliger's
    /// or Hapke's in place of Lambert's.
    ///
    /// ```python
    /// sc = exchange.Scattering(triangles, "lommel-seeliger")          # (n, 3, 3), every body's in one frame
    /// sc = exchange.Scattering(triangles, "hapke", bodies=[(0, n1), (n1, n2)], directions=64)
    /// ```
    ///
    /// `law` is "lommel-seeliger", "hapke" or "lambert" (the exchange as it
    /// is), as kalast's albedo laws (`albedo_lommel_seeliger`,
    /// `albedo_hapke`) have them, its albedo at normal incidence the
    /// exchange's `albedo`. What each facet's own body catches of what it
    /// scatters is counted by `directions` rays from each of four points on
    /// it, at their heights over the facet; what one body sends the other is
    /// taken along the line between the facets' centres.
    #[pyclass(module = "kalast._rs.tpm.exchange", frozen)]
    pub struct Scattering {
        pub(crate) inner: super::Scattering,
    }

    #[pymethods]
    impl Scattering {
        #[new]
        #[pyo3(signature = (triangles, law, bodies=None, directions=64))]
        fn new(py: Python<'_>, triangles: PyReadonlyArray3<'_, Float>, law: &str, bodies: Option<Vec<(usize, usize)>>, directions: usize) -> PyResult<Self> {
            let t = triangles.as_array();
            if t.dim().1 != 3 || t.dim().2 != 3 {
                return Err(pyo3::exceptions::PyValueError::new_err(format!("triangles are an (n, 3, 3) array of vertices, got {:?}", t.dim())));
            }
            let corner = |i: usize, k: usize| crate::Vec3::new(t[[i, k, 0]], t[[i, k, 1]], t[[i, k, 2]]);
            let list: Vec<Triangle> = (0..t.dim().0).map(|i| [corner(i, 0), corner(i, 1), corner(i, 2)]).collect();
            let law = Law::parse(law).map_err(value_error)?;
            let bodies = bodies.unwrap_or_else(|| vec![(0, list.len())]);
            let inner = py.detach(|| super::Scattering::new(&list, &bodies, law, directions)).map_err(value_error)?;
            Ok(Self { inner })
        }

        /// "lambert", "lommel-seeliger" or "hapke".
        #[getter]
        fn law(&self) -> &'static str {
            match self.inner.law() {
                Law::Lambert => "lambert",
                Law::LommelSeeliger => "lommel-seeliger",
                Law::Hapke => "hapke",
            }
        }

        #[getter]
        fn facets(&self) -> usize {
            self.inner.facets()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Vec3;

    fn closed_box() -> Vec<Triangle> {
        let (x, y, z) = (Vec3::X * 1.3, Vec3::Y * 0.8, Vec3::Z * 2.1);
        let o = Vec3::new(-0.4, 0.2, 0.1);
        let face = |origin: Vec3, e1: Vec3, e2: Vec3| [[origin, origin + e1, origin + e1 + e2], [origin, origin + e1 + e2, origin + e2]];
        let faces = [face(o, x, y), face(o + z, y, x), face(o, z, x), face(o + y, x, z), face(o, y, z), face(o + x, z, y)];
        faces.iter().flatten().copied().collect()
    }

    #[test]
    fn each_law_scatters_its_albedo_in_all() {
        for law in [Law::LommelSeeliger, Law::Hapke] {
            for a0 in [0.03, 0.1, 0.3] {
                for mu0 in [0.05, 0.3, 0.7, 1.0] {
                    let b = Brdf::new(law, a0, mu0);
                    // 2 int_0^1 pi f_r mu dmu, finely.
                    let m = 200_000;
                    let total: f64 = (0..m).map(|k| (k as f64 + 0.5) / m as f64).map(|mu| 2.0 * b.at(mu) * mu / m as f64).sum();
                    assert!((total / law.albedo(a0, mu0) - 1.0).abs() < 1e-6, "{law:?} A0 {a0} mu0 {mu0}: {total} against {}", law.albedo(a0, mu0));
                }
            }
        }
        // Lommel–Seeliger's albedo at normal incidence is A0, 3.26 A0 at grazing.
        assert!((Law::LommelSeeliger.albedo(0.1, 1.0) - 0.1).abs() < 1e-12);
        assert!((Law::LommelSeeliger.albedo(0.1, 1e-12) / 0.1 - 1.0 / (1.0 - std::f64::consts::LN_2)).abs() < 1e-6);
    }

    #[test]
    fn lambert_is_the_exchange_as_it_was() {
        let t = closed_box();
        let n = t.len();
        let factors = ViewFactors::exact(&t);
        let sc = Scattering::new(&t, &[(0, n)], Law::Lambert, 16).unwrap();
        let (albedo, emissivity) = (vec![0.2 as Float; n], vec![0.9 as Float; n]);
        let incident: Vec<Float> = (0..n).map(|i| (100.0 * (i % 3) as f64) as Float).collect();
        let b = Bounces::default();
        let got = absorbed(&factors, &albedo, &emissivity, Some(&incident), None, None, DVec3::Z, &sc, b).unwrap();
        let was = exchange::absorbed_with(&factors, &albedo, &emissivity, Some(&incident), None, None, b).unwrap();
        assert_eq!(got, was);
    }

    #[test]
    fn a_closed_box_keeps_all_the_sunlight_whatever_the_law() {
        // Inside a closed box looking inward, every facet facing the "Sun" lit: what is not absorbed at once is
        // scattered, all of it caught, and absorbed at the end.
        let t = closed_box();
        let n = t.len();
        let factors = ViewFactors::exact(&t);
        let sun = DVec3::new(0.3, -0.5, 0.81).normalize();
        let a0 = 0.15;
        for law in [Law::LommelSeeliger, Law::Hapke] {
            let sc = Scattering::new(&t, &[(0, n)], law, 32).unwrap();
            let facets: Vec<Facet> = t.iter().map(Facet::of).collect();
            let incident: Vec<Float> = facets.iter().map(|f| (1000.0 * f.normal.dot(sun).max(0.0)) as Float).collect();
            for i in 0..n {
                let b = Brdf::new(law, a0, facets[i].normal.dot(sun).max(1e-9));
                if incident[i] > 0.0 {
                    assert!((sc.caught_share(i, &b) - 1.0).abs() < 1e-12, "{law:?} facet {i}: {}", sc.caught_share(i, &b));
                }
            }
            let got = absorbed(&factors, &vec![a0 as Float; n], &vec![0.9; n], Some(&incident), None, None, sun, &sc, Bounces::default()).unwrap();
            let (mut came, mut kept) = (0.0, 0.0);
            for i in 0..n {
                let mu0 = facets[i].normal.dot(sun).max(0.0);
                let direct = (1.0 - law.albedo(a0, mu0)) * incident[i] as f64;
                came += facets[i].area * incident[i] as f64;
                kept += facets[i].area * (direct + got.scattered[i] as f64);
            }
            assert!((kept / came - 1.0).abs() < 1e-5, "{law:?}: {kept} of {came}");
        }
    }

    #[test]
    fn two_small_facets_far_apart_are_a_point_source() {
        // A facet of 1 m2 lit at mu0 = 0.6, and one 50 m away seen at mu = 0.5 from it, facing it at cos 0.8: the
        // second receives E a1 (pi f_r / pi) mu cos / d^2, and absorbs (1 - A0) of it (one scattering).
        let tri = |c: DVec3, n: DVec3| -> [Triangle; 2] {
            let u = n.any_orthonormal_vector();
            let v = n.cross(u);
            let p = |s: f64, t: f64| {
                let q = c + u * s + v * t;
                Vec3::new(q.x as Float, q.y as Float, q.z as Float)
            };
            [[p(-0.5, -0.5), p(0.5, -0.5), p(0.5, 0.5)], [p(-0.5, -0.5), p(0.5, 0.5), p(-0.5, 0.5)]]
        };
        let d = 50.0;
        let (mu, cosj) = (0.5_f64, 0.8_f64);
        let ni = DVec3::Z;
        let dir = DVec3::new((1.0 - mu * mu).sqrt(), 0.0, mu);
        let cj = dir * d;
        // Facet j's normal at cosj to the way back, -dir, turned about the y axis.
        let back = -dir;
        let side = DVec3::Y.cross(back).normalize();
        let nj = back * cosj + side * (1.0 - cosj * cosj).sqrt();
        let t: Vec<Triangle> = tri(DVec3::ZERO, ni).iter().chain(tri(cj, nj).iter()).copied().collect();
        let factors = ViewFactors::exact(&t);
        let sun = DVec3::new(0.0, (1.0 - 0.36_f64).sqrt(), 0.6);
        let a0 = 0.12;
        for law in [Law::LommelSeeliger, Law::Hapke] {
            let sc = Scattering::new(&t, &[(0, 2), (2, 2)], law, 16).unwrap();
            let e = 1000.0;
            let incident = [e as Float, e as Float, 0.0, 0.0];
            let got = absorbed(&factors, &[a0 as Float; 4], &[0.9; 4], Some(&incident), None, None, sun, &sc, Bounces { most: 1, tolerance: 1e-6 }).unwrap();
            let b = Brdf::new(law, a0, 0.6);
            let expect = (1.0 - a0) * e * 1.0 * (b.at(mu) / std::f64::consts::PI) * mu * cosj / (d * d);
            // Each triangle's centre is 0.17 m off the plate's, at 50 m: 1/d^2 differs by some 0.4 % from one to the
            // other. Their mean, the plate's, is the point source's.
            let mean = (got.scattered[2] as f64 + got.scattered[3] as f64) / 2.0;
            assert!((mean / expect - 1.0).abs() < 2e-4, "{law:?}: {mean} against {expect}");
        }
    }
}
