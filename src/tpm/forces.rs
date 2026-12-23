//! The forces and the torques of the radiation a body sends out: what drives the Yarkovsky and YORP effects.
//!
//! A facet of area `a` and unit normal `n` sends out `W` (W/m2: what it emits and what it scatters and reflects, its
//! radiosities). Sent out without a preferred direction (Lambert), this carries `W a / c` of momentum a second, and
//! `(2/3) n` of it along the normal: a facet open to the whole sky takes the recoil `-(2/3) W a n / c`.
//!
//! What a facet sends to another facet of the same body pushes the body twice, at the two ends of the same line, and
//! the two cancel in the force and in the torque alike, the line passing through both points. So a body is pushed
//! by what escapes it: the facet's recoil is `-W a v / c`, with its escape vector
//!
//! ```text
//! v = (1/pi) integral of cos(theta) w dOmega over the directions w in which the facet does not see its own body
//! ```
//!
//! `(2/3) n` for a facet open to the sky, 0 inside a closed cavity: the YORP effect with self-heating as Rozitis &
//! Green (2012) count it. `v` is found by rays against the body's own triangles, from four points on each facet, evenly
//! spread over the sky in pairs about the normal, each standing for its share of the light, so that a facet that sees
//! nothing of its body gets `(2/3) n` exactly; the torque takes each point's share about the body's centre.
//!
//! What a facet sends to another body, `F_ij` of it (the view factor from `i` to `j`), gives that body its momentum,
//! `W_i a_i F_ij d_ij / c` at `r_j`, with `d_ij` the unit vector between the facets' centres, as the view factors
//! take it: a binary's two bodies are far apart against their facets. Only these factors, between bodies, are used.
//!
//! The sunlight that arrives is left out: absorbed, it has no secular effect (Vokrouhlický et al. 2015, the
//! Asteroids IV review).
//!
//! Everything is linear in `W`, so `Recoil` keeps, for each facet and each body, the push of one W/m2 sent out by the
//! facet, worked out once from the geometry and the view factors; a step is then one sum over the facets.

use anyhow::{Result, bail};
use glam::DVec3;

use super::exchange::ViewFactors;
use crate::util::SPEED_LIGHT;
use crate::{Float, Vec3};

/// A triangle's corners, counter-clockwise seen from the side its normal points to.
pub type Triangle = [Vec3; 3];

fn wide(v: Vec3) -> DVec3 {
    DVec3::new(v.x as f64, v.y as f64, v.z as f64)
}

/// A facet's centre, unit normal and area, in double precision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facet {
    pub centre: DVec3,
    pub normal: DVec3,
    pub area: f64,
}

impl Facet {
    pub fn of(t: &Triangle) -> Self {
        let (a, b, c) = (wide(t[0]), wide(t[1]), wide(t[2]));
        let cross = (b - a).cross(c - a);
        let twice = cross.length();
        let normal = if twice > 0.0 { cross / twice } else { DVec3::ZERO };
        Self { centre: (a + b + c) / 3.0, normal, area: 0.5 * twice }
    }
}

/// The volume, the mass, the centre of mass and the inertia of a closed mesh of uniform density.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mass {
    /// m3.
    pub volume: f64,
    /// kg, the density times the volume.
    pub mass: f64,
    pub centre: DVec3,
    /// The inertia tensor about the centre of mass, in the mesh's axes (kg m2).
    pub inertia: [[f64; 3]; 3],
}

/// The volume, the centre of mass and the inertia tensor of a closed mesh whose triangles turn outward, of uniform
/// density (kg/m3), by the divergence theorem: the sum of the tetrahedra between each triangle and a point.
pub fn mass(triangles: &[Triangle], density: f64) -> Result<Mass> {
    if triangles.is_empty() {
        bail!("no triangles");
    }
    if !(density > 0.0 && density.is_finite()) {
        bail!("a density of {density}");
    }
    // The point the tetrahedra share: the mean corner, so that the sums stay of the body's size.
    let o = triangles.iter().map(|t| wide(t[0]) + wide(t[1]) + wide(t[2])).sum::<DVec3>() / (3.0 * triangles.len() as f64);
    let mut volume = 0.0;
    let mut first = DVec3::ZERO;
    let mut second = [[0.0_f64; 3]; 3];
    for t in triangles {
        let (a, b, c) = (wide(t[0]) - o, wide(t[1]) - o, wide(t[2]) - o);
        let v = a.dot(b.cross(c)) / 6.0;
        let s = a + b + c;
        volume += v;
        first += s * (v / 4.0);
        // The second moment of a tetrahedron with a corner at the origin: V/20 (a a' + b b' + c c' + s s').
        let (a, b, c, s) = (a.to_array(), b.to_array(), c.to_array(), s.to_array());
        for p in 0..3 {
            for q in 0..3 {
                second[p][q] += v / 20.0 * (a[p] * a[q] + b[p] * b[q] + c[p] * c[q] + s[p] * s[q]);
            }
        }
    }
    if !(volume > 0.0) {
        bail!("a volume of {volume}: the mesh is not closed, or its triangles do not turn outward");
    }
    let g = (first / volume).to_array();
    let mut about = [[0.0_f64; 3]; 3];
    for p in 0..3 {
        for q in 0..3 {
            about[p][q] = second[p][q] - volume * g[p] * g[q];
        }
    }
    let trace = about[0][0] + about[1][1] + about[2][2];
    let mut inertia = [[0.0_f64; 3]; 3];
    for p in 0..3 {
        for q in 0..3 {
            inertia[p][q] = density * (if p == q { trace } else { 0.0 } - about[p][q]);
        }
    }
    Ok(Mass { volume, mass: density * volume, centre: o + DVec3::from_array(g), inertia })
}

/// A body among the facets: `count` facets from `first`, and the point its torque is taken about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub first: usize,
    pub count: usize,
    pub centre: DVec3,
}

/// A force (N) and a torque (N m).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Push {
    pub force: DVec3,
    pub torque: DVec3,
}

impl std::ops::AddAssign for Push {
    fn add_assign(&mut self, other: Self) {
        self.force += other.force;
        self.torque += other.torque;
    }
}

impl std::ops::Mul<Push> for f64 {
    type Output = Push;
    fn mul(self, p: Push) -> Push {
        Push { force: self * p.force, torque: self * p.torque }
    }
}

/// For each facet and each body, the push that one W/m2 sent out by the facet gives the body.
#[derive(Clone, Debug)]
pub struct Recoil {
    bodies: Vec<Body>,
    facets: usize,
    /// `per[i * bodies + b]`: the push on body `b` of one W/m2 sent out by facet `i`.
    per: Vec<Push>,
}

impl Recoil {
    /// From every body's triangles in one frame, the bodies they make (contiguous, in order, covering every
    /// facet), and the view factors between all the facets, if any, of which those between two bodies are used.
    /// `directions` rays from each of four points on a facet find where it escapes its own body (even, 2 or more);
    /// 0 takes every facet as open to the sky, which is right on a convex body. The YORP torque, which nearly cancels
    /// over a body, was within 3 per cent with 64 of them and 0.3 per cent with 1024 on two asteroids' shapes.
    pub fn new(triangles: &[Triangle], bodies: &[Body], factors: Option<&ViewFactors>, directions: usize) -> Result<Self> {
        let n = triangles.len();
        check_bodies(bodies, n)?;
        if let Some(f) = factors {
            if f.rows() != n || f.columns() != n {
                bail!("{} by {} view factors for {n} facets", f.rows(), f.columns());
            }
        }
        if directions % 2 == 1 {
            bail!("{directions} directions a point: an even number, in pairs about the normal (0 for none)");
        }
        let facets: Vec<Facet> = triangles.iter().map(Facet::of).collect();
        let mut owner = vec![0_usize; n];
        for (b, body) in bodies.iter().enumerate() {
            owner[body.first..body.first + body.count].fill(b);
        }
        let nb = bodies.len();
        let light = SPEED_LIGHT as f64;
        let mut per = vec![Push::default(); n * nb];
        for (b, body) in bodies.iter().enumerate() {
            let own = &triangles[body.first..body.first + body.count];
            let pushes = escapes(own, body.centre, directions);
            for (k, push) in pushes.into_iter().enumerate() {
                per[(body.first + k) * nb + b] += (1.0 / light) * push;
            }
        }
        if let Some(factors) = factors {
            let (start, column, value) = factors.csr();
            for (i, f) in facets.iter().enumerate() {
                for k in start[i]..start[i + 1] {
                    let j = column[k] as usize;
                    let b = owner[j];
                    if b == owner[i] || value[k] == 0.0 {
                        continue;
                    }
                    let d = facets[j].centre - f.centre;
                    let length = d.length();
                    if length == 0.0 {
                        continue;
                    }
                    let push = d * (f.area * value[k] as f64 / (light * length));
                    per[i * nb + b] += Push { force: push, torque: (facets[j].centre - bodies[b].centre).cross(push) };
                }
            }
        }
        Ok(Self { bodies: bodies.to_vec(), facets: n, per })
    }

    /// The push on every body of what each facet sends out (W/m2).
    pub fn apply(&self, sent: &[Float]) -> Result<Vec<Push>> {
        if sent.len() != self.facets {
            bail!("{} values sent out for {} facets", sent.len(), self.facets);
        }
        let nb = self.bodies.len();
        let mut out = vec![Push::default(); nb];
        for (i, &w) in sent.iter().enumerate() {
            if !w.is_finite() {
                bail!("facet {i}: {w} W/m2 sent out");
            }
            if w == 0.0 {
                continue;
            }
            for (b, o) in out.iter_mut().enumerate() {
                *o += w as f64 * self.per[i * nb + b];
            }
        }
        Ok(out)
    }

    pub fn bodies(&self) -> &[Body] {
        &self.bodies
    }

    pub fn facets(&self) -> usize {
        self.facets
    }

    /// `[i * bodies + b]`: the push on body `b` of one W/m2 sent out by facet `i`.
    pub fn per_facet(&self) -> &[Push] {
        &self.per
    }
}

/// What a torque does to a spin, averaged over the samples given (rad/s2 and rad/s).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpinChange {
    /// `d omega / dt`: the torque along the spin axis over the moment of inertia about it.
    pub rate: f64,
    /// `d gamma / dt`: the obliquity, the angle between the spin axis and the orbit's pole.
    pub obliquity: f64,
    /// `d psi / dt`: the spin axis turning about the orbit's pole, the sense of `pole x axis`.
    pub precession: f64,
}

/// The YORP effect from torques (N m) taken at even times over whole rotations (and whole orbits, for the secular
/// change), in a frame that does not turn: with `L = C omega s` the spin and `dL/dt = T`,
///
/// ```text
/// d omega / dt = <T . s> / C      d gamma / dt = <T . e_gamma> / (C omega)      d psi / dt = <T . e_psi> / (C omega sin gamma)
/// e_gamma = (s cos gamma - N) / sin gamma      e_psi = N x s / sin gamma
/// ```
///
/// `axis` is the spin axis `s`, `pole` the orbit's pole `N` (unit vectors, or made so), `rate` `omega` (rad/s) and
/// `moment` `C`, the moment of inertia about the axis (kg m2). With the axis on the pole (`sin gamma` under
/// 1e-9), the obliquity grows by the torque across the axis and the precession is not defined (0).
pub fn spin_change(torques: &[DVec3], axis: DVec3, pole: DVec3, rate: f64, moment: f64) -> Result<SpinChange> {
    if torques.is_empty() {
        bail!("no torques");
    }
    if !(rate > 0.0 && rate.is_finite() && moment > 0.0 && moment.is_finite()) {
        bail!("a spin rate of {rate} rad/s and a moment of inertia of {moment} kg m2");
    }
    let (s, n) = (axis.normalize_or_zero(), pole.normalize_or_zero());
    if s == DVec3::ZERO || n == DVec3::ZERO {
        bail!("a spin axis {axis} and a pole {pole}: two directions");
    }
    if let Some(i) = torques.iter().position(|t| !t.is_finite()) {
        bail!("torque {i}: {}", torques[i]);
    }
    let mean = torques.iter().sum::<DVec3>() / torques.len() as f64;
    let (cos, sin) = (s.dot(n), s.cross(n).length());
    let across = mean - s * mean.dot(s);
    let (obliquity, precession) = if sin < 1e-9 {
        (across.length() / (moment * rate), 0.0)
    } else {
        let e_gamma = (s * cos - n) / sin;
        let e_psi = n.cross(s) / sin;
        (mean.dot(e_gamma) / (moment * rate), mean.dot(e_psi) / (moment * rate * sin))
    };
    Ok(SpinChange { rate: mean.dot(s) / moment, obliquity, precession })
}

/// The drift of an orbit's semimajor axis (m/s) under accelerations (m/s2: a force over the mass, or for the mutual
/// orbit of a binary the difference `F2 / m2 - F1 / m1`), taken with the orbital velocity (m/s) at even times over
/// whole orbits: from the orbit's energy, `da/dt = 2 a^2 <v . f> / mu`, for an orbit of semimajor axis `a` (m)
/// about `mu = G M` (m3/s2). Gauss's equation averaged gives the same.
pub fn drift(accelerations: &[DVec3], velocities: &[DVec3], a: f64, mu: f64) -> Result<f64> {
    if accelerations.is_empty() || accelerations.len() != velocities.len() {
        bail!("{} accelerations and {} velocities", accelerations.len(), velocities.len());
    }
    if !(a > 0.0 && a.is_finite() && mu > 0.0 && mu.is_finite()) {
        bail!("a semimajor axis of {a} m about mu = {mu} m3/s2");
    }
    if let Some(i) = (0..accelerations.len()).find(|&i| !(accelerations[i].is_finite() && velocities[i].is_finite())) {
        bail!("sample {i}: an acceleration {} and a velocity {}", accelerations[i], velocities[i]);
    }
    let power = accelerations.iter().zip(velocities).map(|(f, v)| f.dot(*v)).sum::<f64>() / accelerations.len() as f64;
    Ok(2.0 * a * a * power / mu)
}

/// BYORP's coefficient `B` of a synchronous secondary (McMahon & Scheeres 2010; Sorli et al. 2025, their
/// equation 7): the force on it along its motion about the primary, over the solar radiation pressure at that
/// moment, averaged over the samples (even in the Sun's longitude over a whole mutual orbit), over the square of
/// `radius`, the radius of the sphere of its volume:
///
/// ```text
/// B = < F . t / P > / R^2        P = (solar flux at the system) / c
/// ```
///
/// `forces` (N), `along` the direction of the secondary's motion `t` at each sample, `pressure` `P` (N/m2). `B > 0`
/// widens the mutual orbit: for a circular one, Gauss's equation with the pressure averaged over the heliocentric
/// orbit, `H = F_sun / (c a_sun^2 sqrt(1 - e_sun^2))`, gives `da/dt = 2 B R^2 H / (n m2)`, which is Jacobson &
/// Scheeres's (2011) `3 H B a^1.5 / (2 pi rho R sqrt(G M))` (Sorli et al.'s equation 10). `drift` gives the same
/// from the forces themselves, with the primary's.
pub fn byorp(forces: &[DVec3], along: &[DVec3], pressure: &[f64], radius: f64) -> Result<f64> {
    if forces.is_empty() || forces.len() != along.len() || forces.len() != pressure.len() {
        bail!("{} forces, {} directions of motion and {} pressures", forces.len(), along.len(), pressure.len());
    }
    if !(radius > 0.0 && radius.is_finite()) {
        bail!("a radius of {radius} m");
    }
    let mut sum = 0.0;
    for (i, ((f, t), &p)) in forces.iter().zip(along).zip(pressure).enumerate() {
        let t = t.normalize_or_zero();
        if !(f.is_finite() && t != DVec3::ZERO && p > 0.0 && p.is_finite()) {
            bail!("sample {i}: a force {f}, a direction of motion {t} and a pressure of {p} N/m2");
        }
        sum += f.dot(t) / p;
    }
    Ok(sum / forces.len() as f64 / (radius * radius))
}

/// The directions of the escape's rays in a facet's frame, `z` along its normal: cosine-weighted (points spread
/// evenly over the unit disc, raised to the hemisphere), in pairs opposite in azimuth so that their sideways parts
/// cancel. `directions` of them, even.
pub(super) fn pattern(directions: usize) -> Vec<DVec3> {
    let half = directions / 2;
    let golden = 0.5 * (5.0_f64.sqrt() - 1.0);
    let mut out = Vec::with_capacity(directions);
    for m in 0..half {
        let u = (m as f64 + 0.5) / half as f64;
        let phi = 2.0 * std::f64::consts::PI * (m as f64 * golden).fract();
        let (r, z) = (u.sqrt(), (1.0 - u).sqrt());
        out.push(DVec3::new(r * phi.cos(), r * phi.sin(), z));
        out.push(DVec3::new(-r * phi.cos(), -r * phi.sin(), z));
    }
    out
}

/// How many patterns the points of a body share.
const PATTERNS: usize = 16;

/// The directions of the escape's rays in a point's frame, `z` along the normal, each with its share of the light sent
/// out: evenly spread over the hemisphere's solid angle, so that the share, `2 z` over their number, is small near the
/// horizon. A low relief hides only those, and one ray more or less there changes little. In pairs opposite in azimuth,
/// so that their sideways parts cancel, and with the shares scaled so that the recoil of a point open to the sky,
/// `2/3` along the normal in the limit, is `2/3` exactly. `shift` (0 to 1) is where in its ring each direction lies.
fn hemisphere(directions: usize, shift: f64) -> Vec<(DVec3, f64)> {
    let half = directions / 2;
    let golden = 0.5 * (5.0_f64.sqrt() - 1.0);
    let mut out = Vec::with_capacity(directions);
    for m in 0..half {
        let z = (m as f64 + shift) / half as f64;
        let phi = 2.0 * std::f64::consts::PI * (m as f64 * golden).fract();
        let r = (1.0 - z * z).sqrt();
        out.push((DVec3::new(r * phi.cos(), r * phi.sin(), z), z));
        out.push((DVec3::new(-r * phi.cos(), -r * phi.sin(), z), z));
    }
    let scale = 2.0 / 3.0 / out.iter().map(|(d, w)| d.z * w).sum::<f64>();
    for (_, w) in &mut out {
        *w *= scale;
    }
    out
}

/// Each facet's push per W/m2 sent out, times `c`, from what escapes its own body: `-a v`, at four points on it,
/// the torque about `centre`. With no directions, every facet is open to the sky.
fn escapes(triangles: &[Triangle], centre: DVec3, directions: usize) -> Vec<Push> {
    let wide: Vec<crate::rays::Triangle> = triangles.iter().map(|t| t.map(|p| [p.x as f64, p.y as f64, p.z as f64])).collect();
    let open = |f: &Facet| {
        let force = f.normal * (-2.0 / 3.0 * f.area);
        Push { force, torque: (f.centre - centre).cross(force) }
    };
    if directions == 0 {
        return triangles.iter().map(|t| open(&Facet::of(t))).collect();
    }
    let bvh = crate::rays::Bvh::new(&wide);
    let (lo, hi) = wide.iter().flatten().fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(lo, hi), p| {
        let p = DVec3::from_array(*p);
        (lo.min(p), hi.max(p))
    });
    let reach = 2.0 * (hi - lo).length() + 1.0;
    // Directions at the same heights over every facet would all miss, or all count, the same low relief: an error of one
    // sign over the whole body, which shows in a torque that nearly cancels (YORP). So there are several patterns, and
    // every point takes one of them, turned by its own angle.
    let patterns: Vec<_> = (0..PATTERNS).map(|i| hemisphere(directions, (i as f64 + 0.5) / PATTERNS as f64)).collect();
    super::exchange::each(triangles.len(), |k| {
        let f = Facet::of(&triangles[k]);
        if !(f.area > 0.0) {
            return Push::default();
        }
        let [a, b, c] = wide[k].map(DVec3::from_array);
        let (ab, bc, ca) = ((a + b) / 2.0, (b + c) / 2.0, (c + a) / 2.0);
        let points = [(a + ab + ca) / 3.0, (ab + b + bc) / 3.0, (ca + bc + c) / 3.0, (ab + bc + ca) / 3.0];
        let t1 = f.normal.any_orthonormal_vector();
        let t2 = f.normal.cross(t1);
        let mut push = Push::default();
        for (p, point) in points.iter().enumerate() {
            // The pattern and the angle from a sequence that fills the square evenly (Roberts's R2), over the points
            // of a facet and over the facets that follow one another.
            let q = (4 * k + p) as f64;
            let pattern = &patterns[((q * 0.754_877_666_246_692_7).fract() * PATTERNS as f64) as usize];
            let (s, co) = (2.0 * std::f64::consts::PI * (q * 0.569_840_290_998_053_2).fract()).sin_cos();
            let mut v = DVec3::ZERO;
            for (d, share) in pattern {
                let (x, y) = (co * d.x - s * d.y, s * d.x + co * d.y);
                let w = t1 * x + t2 * y + f.normal * d.z;
                if !bvh.blocked_ray(point.to_array(), w.to_array(), reach, [k as u32, k as u32]) {
                    v += w * *share;
                }
            }
            let force = v * (-f.area / 4.0);
            push += Push { force, torque: (*point - centre).cross(force) };
        }
        push
    })
}

fn check_bodies(bodies: &[Body], n: usize) -> Result<()> {
    if bodies.is_empty() {
        bail!("no bodies");
    }
    let mut next = 0;
    for (b, body) in bodies.iter().enumerate() {
        if body.first != next || body.count == 0 {
            bail!("body {b}: facets {} to {}, where the bodies are to follow each other from facet 0", body.first, body.first + body.count);
        }
        if !body.centre.is_finite() {
            bail!("body {b}: a centre at {}", body.centre);
        }
        next += body.count;
    }
    if next != n {
        bail!("the bodies hold {next} facets of {n}");
    }
    Ok(())
}

#[cfg(feature = "python")]
pub(crate) mod py {
    use numpy::{PyArray2, PyReadonlyArray2, PyReadonlyArray3, ToPyArray};
    use pyo3::prelude::*;

    use super::super::core::py::{per_facet, value_error};
    use super::super::exchange::py::ViewFactors;
    use super::{Body, Triangle};
    use crate::Float;

    fn triangles(t: &PyReadonlyArray3<'_, Float>) -> PyResult<Vec<Triangle>> {
        let t = t.as_array();
        if t.dim().1 != 3 || t.dim().2 != 3 {
            return Err(pyo3::exceptions::PyValueError::new_err(format!("triangles are an (n, 3, 3) array of vertices, got {:?}", t.dim())));
        }
        let corner = |i: usize, k: usize| crate::Vec3::new(t[[i, k, 0]], t[[i, k, 1]], t[[i, k, 2]]);
        Ok((0..t.dim().0).map(|i| [corner(i, 0), corner(i, 1), corner(i, 2)]).collect())
    }

    /// The volume, the mass, the centre of mass and the inertia tensor of a
    /// closed mesh of uniform density, its triangles turned outward.
    ///
    /// ```python
    /// m = forces.mass(triangles, density=2170.0)   # (n, 3, 3), metres; kg/m3
    /// m.volume, m.mass, m.centre, m.inertia        # m3, kg, (3,), (3, 3) kg m2 about the centre
    /// ```
    #[pyclass(module = "kalast._rs.tpm.forces", frozen)]
    pub struct Mass {
        inner: super::Mass,
    }

    #[pymethods]
    impl Mass {
        /// m3.
        #[getter]
        fn volume(&self) -> f64 {
            self.inner.volume
        }

        /// kg.
        #[getter]
        fn mass(&self) -> f64 {
            self.inner.mass
        }

        /// The centre of mass, `(3,)`.
        #[getter]
        fn centre<'py>(&self, py: Python<'py>) -> Bound<'py, numpy::PyArray1<f64>> {
            self.inner.centre.to_array().to_pyarray(py)
        }

        /// The inertia tensor about the centre of mass, `(3, 3)`, kg m2.
        #[getter]
        fn inertia<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray2<f64>> {
            ndarray::Array2::from_shape_fn((3, 3), |(p, q)| self.inner.inertia[p][q]).to_pyarray(py)
        }

        fn __repr__(&self) -> String {
            format!("Mass(volume={:.6e} m3, mass={:.6e} kg, centre={:?})", self.inner.volume, self.inner.mass, self.inner.centre.to_array())
        }
    }

    fn vectors(v: &PyReadonlyArray2<'_, f64>, name: &str) -> PyResult<Vec<glam::DVec3>> {
        let v = v.as_array();
        if v.dim().1 != 3 {
            return Err(pyo3::exceptions::PyValueError::new_err(format!("{name} are an (n, 3) array, got {:?}", v.dim())));
        }
        Ok((0..v.dim().0).map(|i| glam::DVec3::new(v[[i, 0]], v[[i, 1]], v[[i, 2]])).collect())
    }

    /// The YORP effect from torques: `(d omega/dt, d gamma/dt, d psi/dt)`,
    /// in rad/s2, rad/s and rad/s.
    ///
    /// ```python
    /// m = forces.mass(triangles, density)
    /// C = axis @ m.inertia @ axis
    /// domega, dgamma, dpsi = forces.spin_change(torques, axis, pole, rate=2 * pi / period, moment=C)
    /// ```
    ///
    /// `torques` (N m, `(n, 3)`) taken at even times over whole rotations, and
    /// whole orbits for the secular change, in a frame that does not turn;
    /// `axis` the spin axis, `pole` the orbit's pole, `rate` the spin rate
    /// (rad/s), `moment` the moment of inertia about the axis (kg m2). The
    /// obliquity's change is the torque along `(axis cos g - pole) / sin g`
    /// over `C omega`; the precession, the axis turning about the pole in the
    /// sense of `pole x axis`, is 0 with the axis on the pole.
    #[pyfunction]
    pub fn spin_change(torques: PyReadonlyArray2<'_, f64>, axis: [f64; 3], pole: [f64; 3], rate: f64, moment: f64) -> PyResult<(f64, f64, f64)> {
        let torques = vectors(&torques, "torques")?;
        let got = super::spin_change(&torques, glam::DVec3::from_array(axis), glam::DVec3::from_array(pole), rate, moment)
            .map_err(value_error)?;
        Ok((got.rate, got.obliquity, got.precession))
    }

    /// The drift of an orbit's semimajor axis, m/s, `2 a^2 <v . f> / mu`:
    /// `accelerations` (m/s2, `(n, 3)`, a force over the mass; for a binary's
    /// mutual orbit `F2 / m2 - F1 / m1`) and the orbital `velocities` (m/s) at
    /// even times over whole orbits, the orbit's semimajor axis `a` (m) and
    /// `mu = G M` (m3/s2). The Yarkovsky effect for the orbit about the Sun.
    #[pyfunction]
    pub fn drift(accelerations: PyReadonlyArray2<'_, f64>, velocities: PyReadonlyArray2<'_, f64>, a: f64, mu: f64) -> PyResult<f64> {
        let f = vectors(&accelerations, "accelerations")?;
        let v = vectors(&velocities, "velocities")?;
        super::drift(&f, &v, a, mu).map_err(value_error)
    }

    /// BYORP's coefficient `B` of a synchronous secondary, `<F . t / P> / R^2`
    /// (McMahon & Scheeres 2010; Sorli et al. 2025, their equation 7):
    /// `forces` on it (N, `(n, 3)`) and the direction of its motion about the
    /// primary `along` (`(n, 3)`) at even steps of the Sun's longitude over a
    /// mutual orbit, `pressure` the solar flux over `c` at each (N/m2, `(n,)`),
    /// `radius` that of the sphere of its volume (m). `B > 0` widens the orbit.
    #[pyfunction]
    pub fn byorp(forces: PyReadonlyArray2<'_, f64>, along: PyReadonlyArray2<'_, f64>, pressure: Vec<f64>, radius: f64) -> PyResult<f64> {
        let f = vectors(&forces, "forces")?;
        let t = vectors(&along, "along")?;
        super::byorp(&f, &t, &pressure, radius).map_err(value_error)
    }

    /// The volume, the mass, the centre of mass and the inertia of a closed
    /// mesh of uniform density (kg/m3), its triangles turned outward.
    #[pyfunction]
    #[pyo3(signature = (triangles, density=1.0))]
    pub fn mass(triangles: PyReadonlyArray3<'_, Float>, density: f64) -> PyResult<Mass> {
        let list = self::triangles(&triangles)?;
        Ok(Mass { inner: super::mass(&list, density).map_err(value_error)? })
    }

    /// The force and the torque on each body of the radiation its facets
    /// send out: a body is pushed by what escapes it, and by what the other
    /// body sends it.
    ///
    /// ```python
    /// r = forces.Recoil(triangles)                                  # one body, the torque about its centre of mass
    /// r = forces.Recoil(triangles, bodies=[(0, n1), (n1, n2)], factors=vf, centres=c)
    /// force, torque = r.apply(sent)        # sent: W/m2 a facet; (bodies, 3) in N and N m
    /// ```
    ///
    /// `triangles` are every body's, in one frame, `(n, 3, 3)`; `bodies` the
    /// facets of each, `(first, count)`, following each other from facet 0
    /// (one body by default). Where a facet escapes its own body is found by
    /// `directions` rays from each of four points on it (even; 0 takes every
    /// facet as open to the sky, right for a convex body): on two asteroids'
    /// shapes 64 gave the YORP torque within 3 %, 1024 within 0.3 %. `factors`, the view
    /// factors between all the facets (`exchange.ViewFactors`), give what one
    /// body sends the other; those within a body are not used. `centres` are
    /// the points the torques are taken about, `(bodies, 3)`; by default each
    /// body's centre of mass at a uniform density, which needs its mesh
    /// closed. What a facet sends out, `sent`, is what it emits and what it
    /// scatters and reflects: `exchange.leaving`'s two radiosities added,
    /// or, without an exchange, `e sigma T^4` and the sunlight it scatters.
    #[pyclass(module = "kalast._rs.tpm.forces", frozen)]
    pub struct Recoil {
        pub(crate) inner: super::Recoil,
    }

    #[pymethods]
    impl Recoil {
        #[new]
        #[pyo3(signature = (triangles, bodies=None, factors=None, centres=None, directions=64))]
        fn new(
            py: Python<'_>,
            triangles: PyReadonlyArray3<'_, Float>,
            bodies: Option<Vec<(usize, usize)>>,
            factors: Option<PyRef<'_, ViewFactors>>,
            centres: Option<PyReadonlyArray2<'_, f64>>,
            directions: usize,
        ) -> PyResult<Self> {
            let list = self::triangles(&triangles)?;
            let ranges = bodies.unwrap_or_else(|| vec![(0, list.len())]);
            let centres: Vec<glam::DVec3> = match centres {
                Some(c) => {
                    let c = c.as_array();
                    if c.dim() != (ranges.len(), 3) {
                        return Err(pyo3::exceptions::PyValueError::new_err(format!(
                            "centres are a ({}, 3) array, one a body, got {:?}",
                            ranges.len(),
                            c.dim()
                        )));
                    }
                    (0..ranges.len()).map(|b| glam::DVec3::new(c[[b, 0]], c[[b, 1]], c[[b, 2]])).collect()
                }
                None => ranges
                    .iter()
                    .enumerate()
                    .map(|(b, &(first, count))| {
                        let part = list.get(first..first + count).ok_or_else(|| {
                            pyo3::exceptions::PyValueError::new_err(format!("body {b}: facets {first} to {} of {}", first + count, list.len()))
                        })?;
                        super::mass(part, 1.0).map(|m| m.centre).map_err(|e| {
                            value_error(e.context(format!("body {b}'s centre of mass (give `centres` for a mesh that is not closed)")))
                        })
                    })
                    .collect::<PyResult<_>>()?,
            };
            let bodies: Vec<Body> =
                ranges.iter().zip(&centres).map(|(&(first, count), &centre)| Body { first, count, centre }).collect();
            let factors: Option<&super::ViewFactors> = factors.as_ref().map(|f| &f.inner);
            let inner = py.detach(|| super::Recoil::new(&list, &bodies, factors, directions)).map_err(value_error)?;
            Ok(Self { inner })
        }

        /// The force and the torque on each body, `(bodies, 3)` each (N, N m), of
        /// what each facet sends out (W/m2).
        fn apply<'py>(&self, py: Python<'py>, sent: &Bound<'py, PyAny>) -> PyResult<(Bound<'py, PyArray2<f64>>, Bound<'py, PyArray2<f64>>)> {
            let sent = per_facet(sent, "sent")?;
            let got = self.inner.apply(sent.as_slice().unwrap()).map_err(value_error)?;
            let nb = got.len();
            let force = ndarray::Array2::from_shape_fn((nb, 3), |(b, k)| got[b].force[k]);
            let torque = ndarray::Array2::from_shape_fn((nb, 3), |(b, k)| got[b].torque[k]);
            Ok((force.to_pyarray(py), torque.to_pyarray(py)))
        }

        /// The points the torques are taken about, `(bodies, 3)`.
        #[getter]
        fn centres<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray2<f64>> {
            let b = self.inner.bodies();
            ndarray::Array2::from_shape_fn((b.len(), 3), |(i, k)| b[i].centre[k]).to_pyarray(py)
        }

        /// The facets of each body, `(first, count)`.
        #[getter]
        fn bodies(&self) -> Vec<(usize, usize)> {
            self.inner.bodies().iter().map(|b| (b.first, b.count)).collect()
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

    fn icosphere(level: usize, radius: f64) -> Vec<Triangle> {
        let t = (1.0 + 5.0_f64.sqrt()) / 2.0;
        let mut v: Vec<DVec3> = [
            (-1.0, t, 0.0),
            (1.0, t, 0.0),
            (-1.0, -t, 0.0),
            (1.0, -t, 0.0),
            (0.0, -1.0, t),
            (0.0, 1.0, t),
            (0.0, -1.0, -t),
            (0.0, 1.0, -t),
            (t, 0.0, -1.0),
            (t, 0.0, 1.0),
            (-t, 0.0, -1.0),
            (-t, 0.0, 1.0),
        ]
        .iter()
        .map(|&(x, y, z)| DVec3::new(x, y, z).normalize())
        .collect();
        let mut f: Vec<[usize; 3]> = vec![
            [0, 11, 5],
            [0, 5, 1],
            [0, 1, 7],
            [0, 7, 10],
            [0, 10, 11],
            [1, 5, 9],
            [5, 11, 4],
            [11, 10, 2],
            [10, 7, 6],
            [7, 1, 8],
            [3, 9, 4],
            [3, 4, 2],
            [3, 2, 6],
            [3, 6, 8],
            [3, 8, 9],
            [4, 9, 5],
            [2, 4, 11],
            [6, 2, 10],
            [8, 6, 7],
            [9, 8, 1],
        ];
        for _ in 0..level {
            let mut cache = std::collections::HashMap::new();
            let mut mid = |a: usize, b: usize, v: &mut Vec<DVec3>| -> usize {
                *cache.entry((a.min(b), a.max(b))).or_insert_with(|| {
                    v.push(((v[a] + v[b]) / 2.0).normalize());
                    v.len() - 1
                })
            };
            let mut next = Vec::with_capacity(f.len() * 4);
            for &[a, b, c] in &f {
                let (ab, bc, ca) = (mid(a, b, &mut v), mid(b, c, &mut v), mid(c, a, &mut v));
                next.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
            }
            f = next;
        }
        let p = |i: usize| {
            let x = v[i] * radius;
            Vec3::new(x.x as Float, x.y as Float, x.z as Float)
        };
        f.iter().map(|&[a, b, c]| [p(a), p(b), p(c)]).collect()
    }

    fn cube(side: f64, o: DVec3) -> Vec<Triangle> {
        let p = |x: f64, y: f64, z: f64| {
            let q = o + DVec3::new(x, y, z) * side;
            Vec3::new(q.x as Float, q.y as Float, q.z as Float)
        };
        let quad = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| [[a, b, c], [a, c, d]];
        let mut t = Vec::new();
        // Each face counter-clockwise seen from outside.
        t.extend(quad(p(0., 0., 0.), p(0., 1., 0.), p(1., 1., 0.), p(1., 0., 0.))); // z = 0, normal -z
        t.extend(quad(p(0., 0., 1.), p(1., 0., 1.), p(1., 1., 1.), p(0., 1., 1.))); // z = 1, normal +z
        t.extend(quad(p(0., 0., 0.), p(1., 0., 0.), p(1., 0., 1.), p(0., 0., 1.))); // y = 0, normal -y
        t.extend(quad(p(0., 1., 0.), p(0., 1., 1.), p(1., 1., 1.), p(1., 1., 0.))); // y = 1, normal +y
        t.extend(quad(p(0., 0., 0.), p(0., 0., 1.), p(0., 1., 1.), p(0., 1., 0.))); // x = 0, normal -x
        t.extend(quad(p(1., 0., 0.), p(1., 1., 0.), p(1., 1., 1.), p(1., 0., 1.))); // x = 1, normal +x
        t
    }

    fn one(t: &[Triangle], centre: DVec3) -> Vec<Body> {
        vec![Body { first: 0, count: t.len(), centre }]
    }

    #[test]
    fn a_cube_has_the_mass_and_the_inertia_of_a_cube() {
        let o = DVec3::new(2.0, -1.0, 0.5);
        let m = mass(&cube(2.0, o), 3.0).unwrap();
        assert!((m.volume - 8.0).abs() < 1e-5, "{m:?}");
        assert!((m.mass - 24.0).abs() < 1e-4, "{m:?}");
        assert!((m.centre - (o + DVec3::ONE)).length() < 1e-5, "{m:?}");
        // A cube of side s and mass M: M s^2 / 6 about each axis through its centre, nothing off the diagonal.
        for p in 0..3 {
            for q in 0..3 {
                let expect = if p == q { 24.0 * 4.0 / 6.0 } else { 0.0 };
                assert!((m.inertia[p][q] - expect).abs() < 1e-3, "{p} {q}: {} against {expect}", m.inertia[p][q]);
            }
        }
        // Turned inward, it is refused.
        let inward: Vec<Triangle> = cube(1.0, o).iter().map(|t| [t[0], t[2], t[1]]).collect();
        assert!(mass(&inward, 1.0).is_err());
    }

    #[test]
    fn a_sphere_has_the_volume_and_the_inertia_of_a_sphere() {
        let t = icosphere(5, 1.0);
        let m = mass(&t, 1.0).unwrap();
        let v = 4.0 / 3.0 * std::f64::consts::PI;
        assert!((m.volume / v - 1.0).abs() < 2e-3, "{m:?}");
        assert!(m.centre.length() < 1e-5, "{m:?}");
        let i = 0.4 * m.mass;
        for p in 0..3 {
            assert!((m.inertia[p][p] / i - 1.0).abs() < 5e-3, "{p}: {} against {i}", m.inertia[p][p]);
        }
    }

    #[test]
    fn a_plate_recoils_by_two_thirds_of_what_it_sends_out() {
        // A square of side 2 in the plane z = 0, its normal +z, sending out 1000 W/m2.
        let p = |x: f64, y: f64| Vec3::new(x as Float, y as Float, 0.0);
        let t = vec![[p(-1., -1.), p(1., -1.), p(1., 1.)], [p(-1., -1.), p(1., 1.), p(-1., 1.)]];
        // Open to the sky: the rays find nothing of the plate, and give what no rays give.
        for directions in [0, 64] {
            let r = Recoil::new(&t, &one(&t, DVec3::new(0.0, 0.0, -1.0)), None, directions).unwrap();
            let got = r.apply(&[1000.0, 1000.0]).unwrap()[0];
            let expect = -2.0 / 3.0 * 1000.0 * 4.0 / SPEED_LIGHT as f64;
            assert!((got.force - DVec3::new(0.0, 0.0, expect)).length() < 1e-12 * expect.abs(), "{directions}: {got:?}");
            // About a point under its middle, the recoil has no lever arm.
            assert!(got.torque.length() < 1e-12 * expect.abs(), "{directions}: {got:?}");
            // Sent out by one triangle only, the one whose centre is at (1/3, -1/3), the plate turns about (1, 1, 0).
            let half = r.apply(&[1000.0, 0.0]).unwrap()[0];
            assert!(
                half.torque.x > 0.0 && (half.torque.x - half.torque.y).abs() < 1e-9 * half.torque.x && half.torque.z.abs() < 1e-9 * half.torque.x,
                "{directions}: {half:?}"
            );
        }
    }

    #[test]
    fn the_bottom_of_a_bowl_escapes_through_its_opening() {
        // A hemispherical bowl of radius 1, looking inward: its bottom sees the sky through the opening's circle,
        // a cone of 45 degrees, and its escape vector is (1/pi) int cos(t) w dOmega over the cone,
        // (2/3) (1 - cos^3 45) n.
        let sphere = icosphere(5, 1.0);
        let bowl: Vec<Triangle> = sphere
            .iter()
            .filter(|t| t.iter().all(|p| p.z <= 1e-6))
            .map(|t| [t[0], t[2], t[1]])
            .collect();
        let bottom = (0..bowl.len()).min_by(|&a, &b| Facet::of(&bowl[a]).centre.z.total_cmp(&Facet::of(&bowl[b]).centre.z)).unwrap();
        let r = Recoil::new(&bowl, &one(&bowl, DVec3::ZERO), None, 512).unwrap();
        let f = Facet::of(&bowl[bottom]);
        let mut sent = vec![0.0; bowl.len()];
        sent[bottom] = 1.0;
        let got = r.apply(&sent).unwrap()[0];
        let v = got.force * (-(SPEED_LIGHT as f64) / f.area);
        let expect = 2.0 / 3.0 * (1.0 - std::f64::consts::FRAC_1_SQRT_2.powi(3));
        assert!((v.dot(f.normal) / expect - 1.0).abs() < 0.03, "{v:?} against {expect} along {:?}", f.normal);
        assert!((v - f.normal * v.dot(f.normal)).length() < 0.02 * expect, "{v:?}");
    }

    /// Small facets of a plain beside a long wall of height 1, 4 to 40 away from it: the wall hides the directions between the
    /// plain and the plane through its top edge, at the angle `a = atan(1 / d)`, so the escape leans away from it by
    /// `(2 / (3 pi)) sin^2 a` exactly. Within 0.5 per cent with 64 directions. Directions that all stood for the same share
    /// of the light, the lowest at 7 degrees and the same over every facet, found 73 per cent of it.
    #[test]
    fn a_low_wall_is_seen_with_few_directions() {
        let (long, e) = (1e4, 0.02);
        let v = |x: f64, y: f64, z: f64| Vec3::new(x as Float, y as Float, z as Float);
        let mut t: Vec<Triangle> = vec![[v(0.0, -long, 0.0), v(0.0, long, 0.0), v(0.0, long, 1.0)], [v(0.0, -long, 0.0), v(0.0, long, 1.0), v(0.0, -long, 1.0)]];
        let mut lean = 0.0;
        for i in 0..256 {
            let d = 4.0 * 10.0_f64.powf((i as f64 + 0.5) / 256.0);
            t.push([v(-d - e, 0.0, 0.0), v(-d + e, 0.0, 0.0), v(-d - e, 2.0 * e, 0.0)]);
            let centre = d + e / 3.0;
            lean += 2.0 * e * e * 2.0 / (3.0 * std::f64::consts::PI) / (1.0 + centre * centre);
        }
        let sent: Vec<Float> = (0..t.len()).map(|k| if k < 2 { 0.0 } else { 1.0 }).collect();
        let force = Recoil::new(&t, &one(&t, DVec3::ZERO), None, 64).unwrap().apply(&sent).unwrap()[0].force;
        let ratio = force.x * SPEED_LIGHT as f64 / lean;
        assert!((ratio - 1.0).abs() < 0.02, "{ratio}");
    }

    #[test]
    fn a_closed_body_at_one_temperature_is_not_pushed() {
        for t in [icosphere(3, 500.0), cube(300.0, DVec3::new(-150.0, -150.0, -150.0))] {
            let r = Recoil::new(&t, &one(&t, DVec3::ZERO), None, 16).unwrap();
            let got = r.apply(&vec![400.0; t.len()]).unwrap()[0];
            let scale = 400.0 * t.iter().map(|t| Facet::of(t).area).sum::<f64>() / SPEED_LIGHT as f64;
            assert!(got.force.length() < 1e-6 * scale && got.torque.length() < 1e-6 * scale * 500.0, "{got:?}");
        }
    }

    #[test]
    fn a_sphere_lit_at_zero_thermal_inertia_is_pushed_by_four_ninths() {
        // Emission W0 max(cos s, 0) from a sphere of radius R lit along +x: the force is
        // -(2/3) (W0 / c) int cos s n dA over the day side = -(4 pi / 9) R^2 W0 / c along +x.
        let (radius, w0) = (100.0, 1000.0);
        let t = icosphere(5, radius);
        let sun = DVec3::X;
        let sent: Vec<Float> = t.iter().map(|t| (w0 * Facet::of(t).normal.dot(sun).max(0.0)) as Float).collect();
        let got = Recoil::new(&t, &one(&t, DVec3::ZERO), None, 0).unwrap().apply(&sent).unwrap()[0];
        let expect = -4.0 * std::f64::consts::PI / 9.0 * radius * radius * w0 / SPEED_LIGHT as f64;
        assert!((got.force.x / expect - 1.0).abs() < 3e-3, "{got:?} against {expect}");
        assert!(got.force.y.abs() + got.force.z.abs() < 1e-3 * expect.abs(), "{got:?}");
        // By symmetry about the x axis, no torque.
        assert!(got.torque.length() < 1e-6 * expect.abs() * radius, "{got:?}");
    }

    #[test]
    fn a_closed_box_that_keeps_its_radiation_is_not_pushed() {
        // A cube looking inward, every facet sending out a different amount: all of it stays in, and the box is
        // pushed neither way nor turned. Taken as open to the sky (no rays), the same box would be.
        let outward = cube(2.0, DVec3::new(-1.0, -1.0, -1.0));
        let t: Vec<Triangle> = outward.iter().map(|t| [t[0], t[2], t[1]]).collect();
        let sent: Vec<Float> = (0..t.len()).map(|i| (100.0 + 37.0 * i as f64) as Float).collect();
        let centre = DVec3::new(0.3, -0.2, 0.1);
        let got = Recoil::new(&t, &one(&t, centre), None, 64).unwrap().apply(&sent).unwrap()[0];
        let open = Recoil::new(&t, &one(&t, centre), None, 0).unwrap().apply(&sent).unwrap()[0];
        assert!(open.force.length() > 1e-9, "{open:?}");
        assert!(got.force.length() == 0.0 && got.torque.length() == 0.0, "{got:?} against {open:?} taken as open");
    }

    #[test]
    fn a_torque_along_the_axis_spins_and_one_across_it_tilts() {
        let (rate, moment) = (2.0 * std::f64::consts::PI / 8136.0, 3.0e17);
        // Obliquity 30 degrees: the axis in the x-z plane, the pole along z.
        let g = 30.0_f64.to_radians();
        let (axis, pole) = (DVec3::new(g.sin(), 0.0, g.cos()), DVec3::Z);
        let spin = spin_change(&[axis * 2.0e3, axis * 4.0e3], axis, pole, rate, moment).unwrap();
        assert!((spin.rate - 3.0e3 / moment).abs() < 1e-12 * spin.rate.abs(), "{spin:?}");
        assert!(spin.obliquity.abs() < 1e-12 * spin.rate.abs() && spin.precession.abs() < 1e-12 * spin.rate.abs(), "{spin:?}");
        // Along e_gamma, away from the pole: the obliquity grows.
        let e_gamma = (axis * g.cos() - pole) / g.sin();
        let tilt = spin_change(&[e_gamma * 5.0e3], axis, pole, rate, moment).unwrap();
        assert!((tilt.obliquity - 5.0e3 / (moment * rate)).abs() < 1e-9 * tilt.obliquity, "{tilt:?}");
        assert!(tilt.rate.abs() < 1e-12 * tilt.obliquity && tilt.precession.abs() < 1e-9 * tilt.obliquity, "{tilt:?}");
        // Along pole x axis: the axis turns about the pole.
        let turn = spin_change(&[pole.cross(axis).normalize() * 5.0e3], axis, pole, rate, moment).unwrap();
        assert!((turn.precession - 5.0e3 / (moment * rate * g.sin())).abs() < 1e-9 * turn.precession, "{turn:?}");
    }

    #[test]
    fn a_steady_push_along_the_motion_widens_the_orbit_as_gauss_says() {
        // A circular orbit at 1.5 au, a constant acceleration f along the motion: da/dt = 2 f / n.
        let mu = 1.32712440018e20;
        let a = 1.5 * crate::util::AU as f64;
        let n = (mu / (a * a * a)).sqrt();
        let f = 1.0e-12;
        let samples = 360;
        let (mut acc, mut vel) = (Vec::new(), Vec::new());
        for k in 0..samples {
            let m = 2.0 * std::f64::consts::PI * k as f64 / samples as f64;
            let v = DVec3::new(-m.sin(), m.cos(), 0.0) * (n * a);
            acc.push(v.normalize() * f);
            vel.push(v);
        }
        let got = drift(&acc, &vel, a, mu).unwrap();
        assert!((got / (2.0 * f / n) - 1.0).abs() < 1e-12, "{got} against {}", 2.0 * f / n);
    }

    #[test]
    fn byorp_is_the_push_along_the_motion_over_the_pressure_and_the_radius_squared() {
        // A push along the motion of 0.01 R^2 P at every pressure, the motion turning about z: B = 0.01.
        let (radius, samples) = (75.0, 64);
        let (mut f, mut t, mut p) = (Vec::new(), Vec::new(), Vec::new());
        for k in 0..samples {
            let l = 2.0 * std::f64::consts::PI * k as f64 / samples as f64;
            let along = DVec3::new(-l.sin(), l.cos(), 0.0);
            let pressure = 4.5e-6 * (1.0 + 0.3 * l.cos());
            f.push(along * (0.01 * radius * radius * pressure) + DVec3::new(l.cos(), l.sin(), 0.7) * 1e-3);
            t.push(along);
            p.push(pressure);
        }
        let b = byorp(&f, &t, &p, radius).unwrap();
        assert!((b - 0.01).abs() < 1e-12, "{b}");
    }

    #[test]
    fn a_spheroid_spinning_about_its_axis_has_no_yorp() {
        // An ellipsoid of revolution about z: each point's lever arm and normal lie in its meridian plane, so no
        // emission turns it about z, whatever the temperatures (Breiter et al. 2007's case). Faceted, the residue
        // is the facets'.
        let t: Vec<Triangle> = icosphere(4, 1.0)
            .iter()
            .map(|t| t.map(|p| Vec3::new(p.x * 600.0, p.y * 600.0, p.z * 400.0)))
            .collect();
        let r = Recoil::new(&t, &one(&t, DVec3::ZERO), None, 0).unwrap();
        let sun = DVec3::new(0.8, 0.3, 0.52).normalize();
        let sent: Vec<Float> = t.iter().map(|t| (900.0 * Facet::of(t).normal.dot(sun).max(0.0) + 50.0) as Float).collect();
        let got = r.apply(&sent).unwrap()[0];
        let scale = t.iter().zip(&sent).map(|(t, &w)| w as f64 * Facet::of(t).area * 600.0).sum::<f64>() / SPEED_LIGHT as f64;
        // 1.7e-6 of the scale at 5,120 facets in single precision: the facets' and the floats' residue.
        assert!(got.torque.z.abs() < 1e-5 * scale, "{} against {scale}", got.torque.z);
        // About the other axes it turns: the torque there is not small.
        assert!(got.torque.truncate().length() > 1e-3 * scale, "{got:?}");
    }

    #[test]
    fn what_one_body_sends_the_other_pushes_the_other() {
        // Two plates face to face, 1 m apart: what the lower one sends up, F_12 of it, pushes the upper one up.
        let p = |x: f64, y: f64, z: f64| Vec3::new(x as Float, y as Float, z as Float);
        let lower = vec![[p(-1., -1., 0.), p(1., -1., 0.), p(1., 1., 0.)], [p(-1., -1., 0.), p(1., 1., 0.), p(-1., 1., 0.)]];
        let upper = vec![[p(-1., -1., 1.), p(1., 1., 1.), p(1., -1., 1.)], [p(-1., -1., 1.), p(-1., 1., 1.), p(1., 1., 1.)]];
        let t: Vec<Triangle> = lower.iter().chain(&upper).copied().collect();
        let factors = ViewFactors::exact(&t);
        let bodies = [Body { first: 0, count: 2, centre: DVec3::ZERO }, Body { first: 2, count: 2, centre: DVec3::Z }];
        let r = Recoil::new(&t, &bodies, Some(&factors), 64).unwrap();
        let got = r.apply(&[1000.0, 1000.0, 0.0, 0.0]).unwrap();
        // The lower plate recoils down by (2/3) W A / c; the upper one takes about F_12 W A / c up, the factor
        // between two squares of side 2 at 1 apart being 0.4152 (the closed form for parallel squares,
        // X = Y = 2: (2 / pi X Y) [ln sqrt(25/9) + 2 X sqrt(5) atan(X / sqrt 5) - 2 X atan X]).
        let light = SPEED_LIGHT as f64;
        let (w, area) = (1000.0, 4.0);
        assert!((got[0].force.z / (-2.0 / 3.0 * w * area / light) - 1.0).abs() < 1e-9, "{:?}", got[0]);
        let f12 = (0..2).map(|i| factors.row_sums()[i] as f64).sum::<f64>() / 2.0;
        assert!((f12 - 0.4152).abs() < 1e-3, "F_12 = {f12}");
        // Along the line between centres, not straight up: the push is a little under F_12 W A / c.
        assert!(got[1].force.z > 0.85 * f12 * w * area / light && got[1].force.z < f12 * w * area / light, "{:?}", got[1]);
        // The system: what reached the upper plate is not lost, only what escaped pushes the pair.
        let total = got[0].force.z + got[1].force.z;
        assert!(total < 0.0 && total > -2.0 / 3.0 * w * area / light, "{total}");
    }
}
