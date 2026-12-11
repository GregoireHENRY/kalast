//! Roughness in the boundary condition: a random relief under each facet, and a column of layers under each of its
//! triangles. The model of Senshu et al. (2022), which Shimaki et al. (2020) fitted to Hayabusa2's images of Ryugu as
//! their TPM2, with kalast's own physics beside theirs.
//!
//! kalast has three ways of modelling roughness smaller than a facet. `roughness::Crater` corrects what a smooth
//! facet sends toward an observer by the ratio a crater at equilibrium would give; `craters::CraterColumns` puts a
//! spherical crater in the ground, its elements each with a column. Here the ground is a relief of triangles that
//! stand up as well as down, as boulders and blocks do: each triangle is lit where the relief does not shadow it,
//! receives what the others scatter and emit, and conducts heat into its own column.
//!
//! # The relief (Senshu et al. 2022, section 2.1)
//!
//! A flat patch of `32 x 32 x 2` equilateral triangles of unit side. The vertices of the coarse lattice of side
//! `2^L` are raised or lowered at random, then each triangle is cut into four and the three new vertices, each at
//! the middle of an edge, are moved from the middle of that edge likewise; `D` times, so that the smallest side is
//! `2^(L - D)`. A move is drawn from a normal law whose spread, at a level whose sides are `l` long, is `sigma l`
//! (`Spread::Deviation`, the default) or whose variance is `sigma l` (`Spread::Variance`): the papers say "the
//! variance ... times the horizontal side length", and their figures decide between the readings (the note
//! `notes/2026-12-03_relief_columns/`). The patch repeats itself across the plane (`periodic`), so that a ray that
//! leaves it on one side comes back on the other: no triangle sits at an edge. The bare patch, as the papers drew
//! it, is there to compare.
//!
//! The lattice: vertex `(i, j)` at `x = (i + j / 2) h`, `y = (sqrt 3 / 2) j h`, `h` the smallest side; the cell
//! `(i, j)` holds the triangles `(i, j), (i + 1, j), (i, j + 1)` and `(i + 1, j), (i + 1, j + 1), (i, j + 1)`. Every
//! edge lies on one of the lines `u`, `v` or `u + v` whole, in the lattice's coordinates.
//!
//! # Shadows and view
//!
//! A point of a triangle is lit when the Sun stands above its horizon in the Sun's azimuth: the steepest rise of
//! the relief seen from it that way, its own triangle's slope included. Along a straight line in the plane the
//! relief is a plane within each triangle, so the rise `(z - z_p) / s` is largest at the edges the line crosses:
//! the horizon is exact from those crossings. Each triangle's horizon is kept for a few points in it (`samples`,
//! the centroids of its quarters and so on) and a number of azimuths (`azimuths`), read between two by a straight
//! line; `lit_exact` marches the rays at the very azimuth, which is what the table is checked against. A point
//! is in view of an observer by the same test.
//!
//! # Exchange inside the relief
//!
//! `Views::rays`: from each triangle, rays over its hemisphere, as many in each solid angle as the cosine weighs
//! (a stratified grid, the same for every run), followed through the repeating relief to the triangle they meet
//! or to the sky. The share that meets `j` is the view factor `V_kj`, the rest is the sky's, `sky_k`; the factors
//! are then made to keep `A_k V_kj = A_j V_jk` (each pair's two estimates averaged) with `sky_k = 1 - sum_j V_kj`.
//! `Views::disc`: Senshu et al.'s factor between centroids where the line between them is clear,
//!
//! ```text
//! V_kj = 2 cos t_kj (1 - 1 / sqrt(1 + A_j cos t_jk / (pi d^2)))
//! ```
//!
//! `t_kj` the angle between `k`'s normal and the line to `j`, `d` their distance, the nearest copy of `j` in a
//! repeating relief. No sky: their patch takes nothing from outside.
//!
//! # A step
//!
//! `F` the sunlight at the body, `L` the facet's lit share (the shadows cast by the body and others), `s_k` the lit
//! share of triangle `k`, `mu_k` the cosine of the Sun on it, `A(mu)` the albedo by the material's law (the
//! Lommel-Seeliger law of Senshu et al. among them, `core::Laws`), `A0 = A(1)`, `e` the emissivity, `E_V` and `E_IR`
//! what other facets send to this one (W/m2 on its plane, `exchange::absorbed`'s divided by the flat facet's `1 -
//! A0` and `e`), taken as coming from the sky:
//!
//! ```text
//! D_k   = F L s_k mu_k
//! J_V   = A(mu) D + A0 (V J_V + sky E_V)               (scattered: Physics::scattered)
//! J_IR  = e sigma T^4 + (1 - e) (V J_IR + sky E_IR)    (Bounces::All; One: e sigma T^4; None: 0)
//! Q_k   = (1 - A(mu_k)) D_k + (1 - A0) (V J_V + sky E_V)_k + e (V J_IR + sky E_IR)_k
//! ```
//!
//! with the radiosities solved by iterating to `1e-7` of their size. `T` is the triangles' surfaces at the step's
//! start. What the relief sends to other facets is a flat facet's, as for the craters.
//!
//! # What an observer sees
//!
//! Per unit of the facet's area, toward a direction at the height `mu_e` above its plane, `a_k = A_k cos e_k v_k`
//! the area of triangle `k` in view, projected:
//!
//! ```text
//! relief: mu_e sum_k a_k L_k / sum_k a_k,     L_k = e B(T_k)  (+ (1 - e) (V B_IR)_k with Physics::reflected)
//! facet:  (1 - f) e B(T_flat) mu_e + f relief
//! ```
//!
//! the mean over what the observer sees of the relief, as Senshu et al. render it, times the facet's projection.
//! `B_IR` the radiosity in the band, `e B(T) + (1 - e) V B_IR`.
//!
//! # A body by its normals' latitudes (Shimaki et al. 2020)
//!
//! `ReliefProfiles` steps one relief for each of a set of latitudes, a facet of a sphere whose normal is there,
//! through the day the Sun's path gives, and keeps every triangle's surface through the last turn. A facet of any
//! shape then takes the profile of the latitude of its normal at the local time of its normal: what TPM2 does,
//! and as cheap, but without the shadows the body casts on the facet or its own history.

use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use ndarray::{Array1, Array2, ArrayView1};

use super::core::{Ground, GroundView, Laws, Thermal};
use super::craters::{for_each_facet, for_each_facet_with, frame, surfaces};
use super::roughness::planck;
use crate::Float;
use crate::util::STEFAN_BOLTZMANN;

const PI: f64 = std::f64::consts::PI;
const SQRT3_2: f64 = 0.866_025_403_784_438_6;

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let n = dot(a, a).sqrt();
    (n > 0.0 && n.is_finite()).then(|| [a[0] / n, a[1] / n, a[2] / n])
}

/// How a move's spread is read from `sigma` at a level of side `l`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spread {
    /// A standard deviation of `sigma l`.
    Deviation,
    /// A variance of `sigma l`, `l` in the unit triangle's sides.
    Variance,
}

/// A generator of numbers that is the same on every machine: SplitMix64, and Box and Muller for the normal law.
struct Draws(u64);

impl Draws {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in (0, 1].
    fn uniform(&mut self) -> f64 {
        ((self.next() >> 11) as f64 + 1.0) / (1u64 << 53) as f64
    }

    fn normal(&mut self) -> f64 {
        let (u, v) = (self.uniform(), self.uniform());
        (-2.0 * u.ln()).sqrt() * (2.0 * PI * v).cos()
    }
}

/// A triangle of the relief: its corners (indices of the lattice's vertices, unwrapped: `(i, j)`), normal, area,
/// centroid and slope.
#[derive(Clone, Copy, Debug)]
pub struct Triangle {
    pub corners: [(i64, i64); 3],
    pub normal: [f64; 3],
    pub area: f64,
    pub centroid: [f64; 3],
}

/// The view factors inside a relief, row by row: triangle `k` sees `factor[start[k]..start[k + 1]]` of what it
/// radiates land on the triangles `index[..]`, and `sky[k]` leave the relief.
#[derive(Clone, Debug, Default)]
pub struct Views {
    pub start: Vec<usize>,
    pub index: Vec<u32>,
    pub factor: Vec<f64>,
    pub sky: Vec<f64>,
}

impl Views {
    /// `out = V x`: what each triangle receives of `x`, radiated by the others.
    pub fn apply(&self, x: &[f64], out: &mut [f64]) {
        for (k, o) in out.iter_mut().enumerate() {
            let mut sum = 0.0;
            for p in self.start[k]..self.start[k + 1] {
                sum += self.factor[p] * x[self.index[p] as usize];
            }
            *o = sum;
        }
    }

    /// How many factors are kept.
    pub fn len(&self) -> usize {
        self.factor.len()
    }

    pub fn is_empty(&self) -> bool {
        self.factor.is_empty()
    }
}

/// How the view factors inside a relief are computed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMethod {
    /// Rays over each triangle's hemisphere, `rays` a triangle, made reciprocal: kalast's.
    Rays { rays: usize },
    /// Senshu et al.'s factor between centroids where the line between them is clear, no sky.
    Disc,
}

/// A relief of triangles on a lattice, repeating or bare: its geometry, the horizon of a few points of each
/// triangle in a number of azimuths, and the view factors between its triangles once computed.
#[derive(Clone, Debug)]
pub struct Relief {
    /// Vertices along each side of the lattice: its period in a repeating relief.
    n: usize,
    /// The smallest side, in the unit triangle's sides.
    h: f64,
    heights: Vec<f64>,
    periodic: bool,
    triangles: Vec<Triangle>,
    /// Points a triangle whose horizon is kept, and those points.
    samples: usize,
    points: Vec<[f64; 3]>,
    azimuths: usize,
    /// The tangent of each point's horizon in each azimuth, 0 where nothing rises above its own plane... above
    /// the facet's plane: `points * azimuths`.
    horizon: Vec<f32>,
    zmin: f64,
    zmax: f64,
    views: Option<Views>,
    view_method: Option<ViewMethod>,
}

/// What the generator of Senshu et al. takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Senshu {
    pub sigma: f64,
    /// `L`: the coarse lattice's side is `2^L`, 0 to 5.
    pub level: u32,
    /// `D`: how many times the triangles are cut into four, up to `level`.
    pub divisions: u32,
    pub seed: u64,
    pub spread: Spread,
}

impl Default for Senshu {
    /// Their reference case: `sigma` 0.4, `L = D = 2`.
    fn default() -> Self {
        Self { sigma: 0.4, level: 2, divisions: 2, seed: 0, spread: Spread::Deviation }
    }
}

/// The patch of Senshu et al. has 32 unit triangles along a side.
pub const SENSHU_SIDE: usize = 32;

impl Relief {
    /// Past this, a triangle's points are more than its shadows need.
    pub const MOST_SAMPLES: usize = 64;

    /// The relief of Senshu et al. (2022): `g`'s parameters on their patch of 32 unit triangles a side; `periodic`
    /// for a relief that repeats, `samples` points a triangle (1, 4, 16 or 64) and `azimuths` azimuths for the
    /// horizons.
    pub fn senshu(g: Senshu, periodic: bool, samples: usize, azimuths: usize) -> Result<Self> {
        if !(g.sigma >= 0.0 && g.sigma.is_finite()) {
            bail!("a roughness sigma of {}: finite, 0 or more", g.sigma);
        }
        if g.level > 5 || g.divisions > g.level {
            bail!("L = {} and D = {}: L from 0 to 5, D from 0 to L", g.level, g.divisions);
        }
        let h = (1u64 << (g.level - g.divisions)) as f64;
        let cells = SENSHU_SIDE >> (g.level - g.divisions);
        let n = if periodic { cells } else { cells + 1 };
        let at = |i: usize, j: usize| i + n * j;
        let mut z = vec![0.0; n * n];
        let mut draws = Draws(g.seed ^ 0x6B61_6C61_7374_7265);
        let spread = |side: f64| match g.spread {
            Spread::Deviation => g.sigma * side,
            Spread::Variance => (g.sigma * side).sqrt(),
        };
        // The coarse lattice, `step` vertices apart.
        let mut step = 1usize << g.divisions;
        let wrap = |i: usize| if periodic { i % n } else { i };
        let span = if periodic { n } else { n - 1 };
        let mut side = h * step as f64;
        for j in (0..=span).step_by(step) {
            for i in (0..=span).step_by(step) {
                if periodic && (i == n || j == n) {
                    continue;
                }
                z[at(i, j)] = spread(side) * draws.normal();
            }
        }
        // Each cut: the middles of the edges, from their ends.
        while step > 1 {
            let half = step / 2;
            side /= 2.0;
            for j in (0..=span).step_by(half) {
                for i in (0..=span).step_by(half) {
                    if periodic && (i == n || j == n) {
                        continue;
                    }
                    let (oi, oj) = (i % step != 0, j % step != 0);
                    let ends = match (oi, oj) {
                        (false, false) => continue,
                        (true, false) => ((i - half, j), (i + half, j)),
                        (false, true) => ((i, j - half), (i, j + half)),
                        (true, true) => ((i + half, j - half), (i - half, j + half)),
                    };
                    let ((a0, a1), (b0, b1)) = ends;
                    let mean = 0.5 * (z[at(wrap(a0), wrap(a1))] + z[at(wrap(b0), wrap(b1))]);
                    z[at(i, j)] = mean + spread(side) * draws.normal();
                }
            }
            step = half;
        }
        Self::from_heights(n, h, z, periodic, samples, azimuths)
    }

    /// A relief from the heights of its lattice's vertices, `n * n` of them (`i + n j`), the triangles' sides `h`
    /// long: repeating (`periodic`, then the heights at `i = n` are those at `i = 0`), or bare.
    pub fn from_heights(n: usize, h: f64, heights: Vec<f64>, periodic: bool, samples: usize, azimuths: usize) -> Result<Self> {
        if n < 2 || heights.len() != n * n {
            bail!("{} heights for a lattice of {n} vertices a side: n * n, n of 2 or more", heights.len());
        }
        if !(h > 0.0 && h.is_finite()) {
            bail!("triangles of side {h}: positive");
        }
        if let Some(v) = heights.iter().find(|v| !v.is_finite()) {
            bail!("a height of {v}: finite");
        }
        if !matches!(samples, 1 | 4 | 16 | 64) {
            bail!("{samples} points a triangle: 1, 4, 16 or 64");
        }
        if !(8..=4096).contains(&azimuths) {
            bail!("{azimuths} azimuths for the horizons: 8 to 4096");
        }
        let cells = if periodic { n } else { n - 1 };
        let mut relief = Self {
            n,
            h,
            zmin: heights.iter().cloned().fold(f64::INFINITY, f64::min),
            zmax: heights.iter().cloned().fold(f64::NEG_INFINITY, f64::max),
            heights,
            periodic,
            triangles: Vec::with_capacity(2 * cells * cells),
            samples,
            points: Vec::new(),
            azimuths,
            horizon: Vec::new(),
            views: None,
            view_method: None,
        };
        for j in 0..cells as i64 {
            for i in 0..cells as i64 {
                for corners in [[(i, j), (i + 1, j), (i, j + 1)], [(i + 1, j), (i + 1, j + 1), (i, j + 1)]] {
                    let [a, b, c] = corners.map(|(i, j)| relief.vertex(i, j));
                    let nrm = cross(sub(b, a), sub(c, a));
                    let len = dot(nrm, nrm).sqrt();
                    let centroid = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0, (a[2] + b[2] + c[2]) / 3.0];
                    relief.triangles.push(Triangle { corners, normal: nrm.map(|v| v / len), area: 0.5 * len, centroid });
                }
            }
        }
        relief.points = relief.triangles.iter().flat_map(|t| Self::sample_points(t.corners.map(|(i, j)| relief.vertex(i, j)), samples)).collect();
        relief.horizon = relief.horizons();
        Ok(relief)
    }

    /// The `count` points of a triangle whose horizons are kept: the centroids of its pieces when cut into four,
    /// and again, as many times as `count` asks.
    fn sample_points(c: [[f64; 3]; 3], count: usize) -> Vec<[f64; 3]> {
        if count == 1 {
            return vec![[(c[0][0] + c[1][0] + c[2][0]) / 3.0, (c[0][1] + c[1][1] + c[2][1]) / 3.0, (c[0][2] + c[1][2] + c[2][2]) / 3.0]];
        }
        let mid = |a: [f64; 3], b: [f64; 3]| [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1]), 0.5 * (a[2] + b[2])];
        let (ab, bc, ca) = (mid(c[0], c[1]), mid(c[1], c[2]), mid(c[2], c[0]));
        [[c[0], ab, ca], [ab, c[1], bc], [ca, bc, c[2]], [ab, bc, ca]].into_iter().flat_map(|q| Self::sample_points(q, count / 4)).collect()
    }

    /// Vertex `(i, j)` of the lattice, unwrapped: where it is in the plane, its height from its place in the
    /// period.
    pub fn vertex(&self, i: i64, j: i64) -> [f64; 3] {
        [(i as f64 + 0.5 * j as f64) * self.h, SQRT3_2 * j as f64 * self.h, self.height(i, j)]
    }

    fn height(&self, i: i64, j: i64) -> f64 {
        let n = self.n as i64;
        let (i, j) = if self.periodic { (i.rem_euclid(n), j.rem_euclid(n)) } else { (i.clamp(0, n - 1), j.clamp(0, n - 1)) };
        self.heights[(i + n * j) as usize]
    }

    /// Whether the lattice point `(u, v)` (in its coordinates) is on the patch: always, in a repeating relief.
    fn on_patch(&self, u: f64, v: f64) -> bool {
        let last = (self.n - 1) as f64;
        self.periodic || (u >= -1e-9 && v >= -1e-9 && u <= last + 1e-9 && v <= last + 1e-9)
    }

    /// The plane's point `(x, y)` in the lattice's coordinates.
    fn lattice(&self, x: f64, y: f64) -> (f64, f64) {
        let v = y / (SQRT3_2 * self.h);
        (x / self.h - 0.5 * v, v)
    }

    /// The triangle holding the lattice point `(u, v)`, its index in `triangles`; `None` off a bare patch.
    fn triangle_at(&self, u: f64, v: f64) -> Option<usize> {
        let (i, j) = (u.floor(), v.floor());
        let up = (u - i) + (v - j) < 1.0;
        let cells = if self.periodic { self.n } else { self.n - 1 } as i64;
        let (mut i, mut j) = (i as i64, j as i64);
        if self.periodic {
            i = i.rem_euclid(cells);
            j = j.rem_euclid(cells);
        } else if i < 0 || j < 0 || i >= cells || j >= cells {
            return None;
        }
        Some(2 * (i + cells * j) as usize + if up { 0 } else { 1 })
    }

    /// Along the line from the plane's point `(x, y)` in the direction `(c, s)`, each crossing of an edge with
    /// the distance `d` to it and the relief's height there, in order, until `visit` says stop or `limit` is
    /// passed or the line leaves a bare patch.
    fn march(&self, x: f64, y: f64, c: f64, s: f64, limit: f64, mut visit: impl FnMut(f64, f64) -> bool) {
        let (u0, v0) = self.lattice(x, y);
        let dv = s / (SQRT3_2 * self.h);
        let du = c / self.h - 0.5 * dv;
        let dw = du + dv;
        // The next crossing of each family of lines, and the step between two.
        let first = |p0: f64, dp: f64| -> (f64, f64) {
            if dp > 1e-300 {
                (((p0.floor() + 1.0) - p0) / dp, 1.0 / dp)
            } else if dp < -1e-300 {
                (((p0.ceil() - 1.0) - p0) / dp, -1.0 / dp)
            } else {
                (f64::INFINITY, f64::INFINITY)
            }
        };
        let (mut su, ku) = first(u0, du);
        let (mut sv, kv) = first(v0, dv);
        let (mut sw, kw) = first(u0 + v0, dw);
        // Crossings closer than this to the start are the start's own vertex or edge: taken as they come.
        loop {
            let d = su.min(sv).min(sw);
            if !(d <= limit) {
                return;
            }
            let (u, v) = (u0 + d * du, v0 + d * dv);
            if !self.on_patch(u, v) {
                return;
            }
            let z = if d == su {
                // On the line u = U, between (U, V) and (U, V + 1).
                let uu = u.round();
                let vf = v.floor();
                let t = v - vf;
                (1.0 - t) * self.height(uu as i64, vf as i64) + t * self.height(uu as i64, vf as i64 + 1)
            } else if d == sv {
                let vv = v.round();
                let uf = u.floor();
                let t = u - uf;
                (1.0 - t) * self.height(uf as i64, vv as i64) + t * self.height(uf as i64 + 1, vv as i64)
            } else {
                // On u + v = W, between (U, W - U) and (U + 1, W - U - 1).
                let w = (u + v).round();
                let uf = u.floor();
                let t = u - uf;
                (1.0 - t) * self.height(uf as i64, (w - uf) as i64) + t * self.height(uf as i64 + 1, (w - uf) as i64 - 1)
            };
            if !visit(d, z) {
                return;
            }
            if d == su {
                su += ku;
            } else if d == sv {
                sv += kv;
            } else {
                sw += kw;
            }
        }
    }

    /// How far a horizon is looked for: four periods of a repeating relief, the patch itself when bare.
    fn reach(&self) -> f64 {
        4.0 * self.n as f64 * self.h
    }

    /// The tangent of the horizon of the point `p` in the azimuth `phi`: the steepest rise of the relief seen
    /// from it, 0 if nothing rises above its height.
    fn horizon_at(&self, p: [f64; 3], phi: f64) -> f64 {
        let rise = self.zmax - p[2];
        if !(rise > 0.0) {
            return 0.0;
        }
        let mut best = 0.0f64;
        let reach = self.reach();
        self.march(p[0], p[1], phi.cos(), phi.sin(), reach, |d, z| {
            if d > 1e-12 {
                best = best.max((z - p[2]) / d);
            }
            // Past here nothing can rise above what was found.
            best <= 0.0 || d < rise / best
        });
        best
    }

    fn horizons(&self) -> Vec<f32> {
        let a = self.azimuths;
        let mut out = vec![0.0f32; self.points.len() * a];
        for_each_facet(&mut out, a, |k, row| {
            let p = self.points[k];
            for (m, o) in row.iter_mut().enumerate() {
                *o = self.horizon_at(p, 2.0 * PI * m as f64 / a as f64) as f32;
            }
        });
        out
    }

    /// Whether the direction `d` (unit, in the relief's frame: `z` up) is above the horizon of point `q`, read
    /// from the table between two azimuths. What `lit_into` does for every point of a direction at once: kept as
    /// what the tests hold it to.
    #[cfg(test)]
    fn above(&self, q: usize, d: [f64; 3]) -> bool {
        let up = d[2];
        if !(up > 0.0) {
            return false;
        }
        let flat = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if flat < 1e-12 {
            return true;
        }
        let a = self.azimuths;
        let x = d[1].atan2(d[0]).rem_euclid(2.0 * PI) / (2.0 * PI) * a as f64;
        let m = (x.floor() as usize).min(a - 1);
        let t = x - m as f64;
        let row = &self.horizon[q * a..(q + 1) * a];
        let h = (1.0 - t) * row[m] as f64 + t * row[(m + 1) % a] as f64;
        up > h * flat
    }

    /// Each triangle's share of its points that the direction `d` (unit, the relief's frame) reaches past the
    /// relief, 0 where the triangle faces away, into `out`: from the horizons' table.
    pub fn lit_into(&self, d: [f64; 3], out: &mut [f64]) {
        let s = self.samples;
        // Where `d` falls in the horizons' table is the same for every point: found once for the direction.
        let up = d[2];
        let flat = (d[0] * d[0] + d[1] * d[1]).sqrt();
        let a = self.azimuths;
        let x = d[1].atan2(d[0]).rem_euclid(2.0 * PI) / (2.0 * PI) * a as f64;
        let m = (x.floor() as usize).min(a - 1);
        let t = x - m as f64;
        let m1 = (m + 1) % a;
        for (k, o) in out.iter_mut().enumerate() {
            if !(dot(self.triangles[k].normal, d) > 0.0) {
                *o = 0.0;
                continue;
            }
            let seen = if !(up > 0.0) {
                0
            } else if flat < 1e-12 {
                s
            } else {
                (k * s..(k + 1) * s)
                    .filter(|&q| {
                        let h = (1.0 - t) * self.horizon[q * a + m] as f64 + t * self.horizon[q * a + m1] as f64;
                        up > h * flat
                    })
                    .count()
            };
            *o = seen as f64 / s as f64;
        }
    }

    /// `lit_into`, the rays marched at the very azimuth instead of the table: what the table is checked against.
    pub fn lit_exact(&self, d: [f64; 3]) -> Vec<f64> {
        let s = self.samples;
        let flat = (d[0] * d[0] + d[1] * d[1]).sqrt();
        let phi = d[1].atan2(d[0]);
        (0..self.triangles.len())
            .map(|k| {
                if !(dot(self.triangles[k].normal, d) > 0.0 && d[2] > 0.0) {
                    return 0.0;
                }
                if flat < 1e-12 {
                    return 1.0;
                }
                let seen = (k * s..(k + 1) * s).filter(|&q| d[2] > self.horizon_at(self.points[q], phi) * flat).count();
                seen as f64 / s as f64
            })
            .collect()
    }

    /// The first triangle the ray from `o` in the direction `d` meets, and how far along the plane; `None` if
    /// it rises out of the relief (or leaves a bare patch) first. `skip` is the triangle the ray leaves.
    fn hit(&self, o: [f64; 3], d: [f64; 3], skip: usize, limit: f64) -> Option<(usize, f64)> {
        let flat = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if flat < 1e-12 {
            // Straight up: nothing hangs over a relief that is a height over the plane.
            return None;
        }
        let (c, s) = (d[0] / flat, d[1] / flat);
        let rise = d[2] / flat;
        let mut before: Option<(f64, f64)> = None;
        let mut found = None;
        self.march(o[0], o[1], c, s, limit, |dist, z| {
            let above = o[2] + rise * dist - z;
            if let Some((d0, a0)) = before {
                if a0 >= 0.0 && above < 0.0 {
                    // The ray went under between the last crossing and this one: in the triangle between.
                    let mid = 0.5 * (d0 + dist);
                    let (u, v) = self.lattice(o[0] + c * mid, o[1] + s * mid);
                    if let Some(k) = self.triangle_at(u, v)
                        && k != skip
                    {
                        found = Some((k, dist));
                        return false;
                    }
                }
            }
            before = Some((dist, above));
            // Above the highest point and climbing: out.
            !(o[2] + rise * dist > self.zmax && rise >= 0.0)
        });
        found
    }

    /// The view factors between the triangles by `method`, kept for the exchange.
    pub fn compute_views(&mut self, method: ViewMethod) -> Result<()> {
        let views = match method {
            ViewMethod::Rays { rays } => self.views_by_rays(rays)?,
            ViewMethod::Disc => self.views_by_disc(),
        };
        self.views = Some(views);
        self.view_method = Some(method);
        Ok(())
    }

    fn views_by_rays(&self, rays: usize) -> Result<Views> {
        let side = (rays as f64).sqrt().round() as usize;
        if side < 2 || side * side != rays || rays > 1 << 20 {
            bail!("{rays} rays a triangle: a square, 4 to 1,048,576");
        }
        let count = self.triangles.len();
        let limit = self.reach();
        // Each triangle's hits, counted.
        let mut rows: Vec<Vec<(u32, u32)>> = vec![Vec::new(); count];
        let mut skies = vec![0usize; count];
        let work: Vec<(Vec<(u32, u32)>, usize)> = each(count, |k| {
            let t = &self.triangles[k];
            let nrm = t.normal;
            let a = if nrm[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
            let e1 = unit(cross(a, nrm)).expect("not along the normal");
            let e2 = cross(nrm, e1);
            let pts = &self.points[k * self.samples..(k + 1) * self.samples];
            let mut hits: std::collections::BTreeMap<u32, u32> = std::collections::BTreeMap::new();
            let mut sky = 0usize;
            // A turn of the grid a triangle, so that neighbours do not shoot along the same lines.
            let turn = ((k as f64 * 0.618_033_988_749_895).fract()) * 2.0 * PI / side as f64;
            for r in 0..rays {
                let (a, b) = (r / side, r % side);
                let sin2 = (a as f64 + 0.5) / side as f64;
                let (st, ct) = (sin2.sqrt(), (1.0 - sin2).sqrt());
                let phi = 2.0 * PI * (b as f64 + 0.5) / side as f64 + turn;
                let d = [
                    st * phi.cos() * e1[0] + st * phi.sin() * e2[0] + ct * nrm[0],
                    st * phi.cos() * e1[1] + st * phi.sin() * e2[1] + ct * nrm[1],
                    st * phi.cos() * e1[2] + st * phi.sin() * e2[2] + ct * nrm[2],
                ];
                let p = pts[r % pts.len()];
                let o = [p[0] + 1e-9 * nrm[0], p[1] + 1e-9 * nrm[1], p[2] + 1e-9 * nrm[2]];
                match self.hit(o, d, k, limit) {
                    Some((j, _)) => *hits.entry(j as u32).or_insert(0) += 1,
                    None => sky += 1,
                }
            }
            (hits.into_iter().collect(), sky)
        });
        for (k, (h, s)) in work.into_iter().enumerate() {
            rows[k] = h;
            skies[k] = s;
        }
        // Reciprocity: A_k V_kj = A_j V_jk, each pair's two estimates averaged.
        let area: Vec<f64> = self.triangles.iter().map(|t| t.area).collect();
        let mut pairs: std::collections::HashMap<(u32, u32), f64> = std::collections::HashMap::new();
        for (k, row) in rows.iter().enumerate() {
            for &(j, c) in row {
                let g = area[k] * c as f64 / rays as f64;
                let key = if (k as u32) < j { (k as u32, j) } else { (j, k as u32) };
                *pairs.entry(key).or_insert(0.0) += 0.5 * g;
            }
        }
        let mut lists: Vec<Vec<(u32, f64)>> = vec![Vec::new(); count];
        for (&(a, b), &g) in &pairs {
            lists[a as usize].push((b, g / area[a as usize]));
            if a != b {
                lists[b as usize].push((a, g / area[b as usize]));
            } else {
                // A triangle that sees its own copy: both estimates were its own.
                lists[a as usize].last_mut().expect("pushed").1 *= 2.0;
            }
        }
        let mut views = Views { start: vec![0], ..Default::default() };
        for list in &mut lists {
            list.sort_by_key(|p| p.0);
            let seen: f64 = list.iter().map(|p| p.1).sum();
            for &(j, f) in list.iter() {
                views.index.push(j);
                views.factor.push(f);
            }
            views.start.push(views.index.len());
            views.sky.push((1.0 - seen).max(0.0));
        }
        let _ = skies;
        Ok(views)
    }

    /// Senshu et al.'s factors: between centroids where the line between them is clear, the nearest copy of each
    /// triangle in a repeating relief.
    fn views_by_disc(&self) -> Views {
        let count = self.triangles.len();
        let (px, py) = (self.n as f64 * self.h, self.n as f64 * self.h);
        let rows: Vec<Vec<(u32, f64)>> = each(count, |k| {
            let tk = &self.triangles[k];
            let mut row = Vec::new();
            for (j, tj) in self.triangles.iter().enumerate() {
                if j == k {
                    continue;
                }
                let mut d = sub(tj.centroid, tk.centroid);
                if self.periodic {
                    // The nearest copy: the period's two vectors, (n h, 0) and (n h / 2, n h sqrt 3 / 2).
                    let (u, v) = self.lattice(d[0], d[1]);
                    let (cu, cv) = ((u / self.n as f64).round(), (v / self.n as f64).round());
                    d[0] -= cu * px + 0.5 * cv * px;
                    d[1] -= cv * SQRT3_2 * py;
                }
                let dist2 = dot(d, d);
                let dist = dist2.sqrt();
                let ckj = dot(tk.normal, d) / dist;
                let cjk = -dot(tj.normal, d) / dist;
                if !(ckj > 0.0 && cjk > 0.0) {
                    continue;
                }
                // Clear when the first triangle on the way is `j` itself, at its distance.
                let dir = [d[0] / dist, d[1] / dist, d[2] / dist];
                let o = [tk.centroid[0] + 1e-9 * tk.normal[0], tk.centroid[1] + 1e-9 * tk.normal[1], tk.centroid[2] + 1e-9 * tk.normal[2]];
                let flat = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt();
                let along = dist * flat;
                let clear = match self.hit(o, dir, k, along * (1.0 + 1e-6) + 1e-9) {
                    None => true,
                    Some((m, s)) => m == j || s >= along * (1.0 - 1e-6) - 1e-9,
                };
                if !clear {
                    continue;
                }
                let v = 2.0 * ckj * (1.0 - 1.0 / (1.0 + tj.area * cjk / (PI * dist2)).sqrt());
                row.push((j as u32, v));
            }
            row
        });
        let mut views = Views { start: vec![0], ..Default::default() };
        for row in rows {
            for (j, f) in row {
                views.index.push(j);
                views.factor.push(f);
            }
            views.start.push(views.index.len());
            views.sky.push(0.0);
        }
        views
    }

    pub fn triangles(&self) -> &[Triangle] {
        &self.triangles
    }

    pub fn len(&self) -> usize {
        self.triangles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    pub fn heights(&self) -> &[f64] {
        &self.heights
    }

    /// Vertices a side.
    pub fn side(&self) -> usize {
        self.n
    }

    /// The smallest side, in the unit triangle's.
    pub fn spacing(&self) -> f64 {
        self.h
    }

    pub fn periodic(&self) -> bool {
        self.periodic
    }

    pub fn samples(&self) -> usize {
        self.samples
    }

    pub fn azimuths(&self) -> usize {
        self.azimuths
    }

    pub fn views(&self) -> Option<&Views> {
        self.views.as_ref()
    }

    /// The horizons' table: the tangent of each point's horizon in each azimuth, `points * azimuths`.
    pub(crate) fn horizon_table(&self) -> &[f32] {
        &self.horizon
    }

    pub fn view_method(&self) -> Option<ViewMethod> {
        self.view_method
    }

    /// Each triangle's slope (rad): the angle of its normal from the vertical.
    pub fn slopes(&self) -> Vec<f64> {
        self.triangles.iter().map(|t| t.normal[2].clamp(-1.0, 1.0).acos()).collect()
    }

    /// The rms slope (rad) as kalast quotes it for craters (`roughness::rms_slope`, Davidsson's relation): the
    /// slope angles' mean square weighted by the area each covers on the plane.
    pub fn rms_slope(&self) -> f64 {
        let (mut sum, mut weight) = (0.0, 0.0);
        for t in &self.triangles {
            let theta = t.normal[2].clamp(-1.0, 1.0).acos();
            let w = t.area * t.normal[2];
            sum += w * theta * theta;
            weight += w;
        }
        (sum / weight).sqrt()
    }

    /// The lowest and the highest vertex.
    pub fn span(&self) -> (f64, f64) {
        (self.zmin, self.zmax)
    }

    /// The share of the relief's surface over the plane's: the mean of `1 / cos(slope)`, weighted as `rms_slope`.
    pub fn area_ratio(&self) -> f64 {
        let (mut area, mut plane) = (0.0, 0.0);
        for t in &self.triangles {
            area += t.area;
            plane += t.area * t.normal[2];
        }
        area / plane
    }

    /// What the relief sends back of sunlight that comes from `sun` toward `observer` (unit directions, its frame),
    /// over what a flat surface sends, both by the Lommel-Seeliger law: `sum_k a_k s_k mu0_k / (mu0_k + mu_k) /
    /// sum_k a_k` over `mu0 / (mu0 + mu)`, `a_k` the area of triangle `k` the observer sees, projected, and `s_k`
    /// its lit share. The bulk reflectance of Senshu et al.'s appendix and figure 12, whose inverse scales the
    /// single-scattering albedo of a rough surface.
    pub fn reflectance_ratio(&self, sun: [f64; 3], observer: [f64; 3]) -> Result<f64> {
        let (Some(s), Some(o)) = (unit(sun), unit(observer)) else {
            bail!("the directions {sun:?} and {observer:?} must be finite and not zero");
        };
        if !(s[2] > 0.0 && o[2] > 0.0) {
            bail!("the Sun and the observer must be above the plane");
        }
        let count = self.triangles.len();
        let (mut lit, mut seen) = (vec![0.0; count], vec![0.0; count]);
        self.lit_into(s, &mut lit);
        self.lit_into(o, &mut seen);
        let (mut sent, mut covered) = (0.0, 0.0);
        for (k, t) in self.triangles.iter().enumerate() {
            let (mu0, mu) = (dot(t.normal, s).max(0.0), dot(t.normal, o).max(0.0));
            let a = t.area * mu * seen[k];
            if a > 0.0 {
                covered += a;
                if mu0 > 0.0 {
                    sent += a * lit[k] * mu0 / (mu0 + mu);
                }
            }
        }
        let flat = s[2] / (s[2] + o[2]);
        Ok(sent / covered / flat)
    }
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

/// How far the thermal radiation of the triangles is followed between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bounces {
    /// Not at all: each triangle takes only the sky's.
    None,
    /// What the others emit, absorbed once (Senshu et al. 2022, equation 4).
    One,
    /// With its reflections, to every order.
    All,
}

/// The physics of the exchange inside a relief: kalast's (`KALAST`) or Senshu et al.'s (`SENSHU`), or between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Physics {
    pub thermal: Bounces,
    /// Whether the sunlight the triangles scatter reaches the others, to every order.
    pub scattered: bool,
    /// Whether what the triangles reflect of the others' thermal radiation is in what an observer sees, as far
    /// as `thermal` follows it.
    pub reflected: bool,
}

impl Physics {
    pub const KALAST: Physics = Physics { thermal: Bounces::All, scattered: true, reflected: true };
    pub const SENSHU: Physics = Physics { thermal: Bounces::One, scattered: false, reflected: false };
}

/// What an observer measures of the thermal emission: over all wavelengths (W/m2/sr), at one (W/m2/m/sr), or in
/// a band whose radiance a `radiance::Band` gives, its emissivity in it.
#[derive(Clone, Copy, Debug)]
pub enum Emission<'a> {
    Total,
    Wavelength(f64),
    Band(&'a super::radiance::Band),
}

impl Emission<'_> {
    /// The radiance a surface of emissivity `e` sends at `t` (K).
    fn of(&self, e: f64, t: f64) -> f64 {
        match self {
            Emission::Total => e * STEFAN_BOLTZMANN as f64 * t.powi(4) / PI,
            Emission::Wavelength(w) => e * planck(t, *w),
            Emission::Band(b) => b.radiance(t),
        }
    }

    fn check(&self) -> Result<()> {
        if let Emission::Wavelength(w) = self
            && !(*w > 0.0 && w.is_finite())
        {
            bail!("a wavelength of {w} m: it must be positive");
        }
        Ok(())
    }
}

/// What a facet's relief takes from the facet: its surface, its lit share, and the light other facets send it, the
/// sunlight they scatter and their thermal radiation, as irradiances on its plane (W/m2).
#[derive(Clone, Copy, Debug)]
struct Side {
    albedo: f64,
    emissivity: f64,
    lit: f64,
    scattered: f64,
    thermal: f64,
}

/// `x = x0 + c V x`, iterated from `x0` to `1e-7` of its size (60 rounds at most): a radiosity to every order.
fn radiosity(v: &Views, x0: &[f64], c: f64, out: &mut Vec<f64>) {
    let n = x0.len();
    out.clear();
    out.extend_from_slice(x0);
    if c == 0.0 {
        return;
    }
    let mut vx = vec![0.0; n];
    for _ in 0..60 {
        v.apply(out, &mut vx);
        let (mut change, mut size) = (0.0f64, 0.0f64);
        for k in 0..n {
            let next = x0[k] + c * vx[k];
            change = change.max((next - out[k]).abs());
            size = size.max(next.abs());
            out[k] = next;
        }
        if change <= 1e-7 * size {
            break;
        }
    }
}

/// A relief under each facet of a body, its triangles each with a column of layers: the roughness of Senshu et al.
/// (2022) in the boundary condition. See the module's text for the equations.
///
/// The triangles' columns are laid out facet by facet: triangle `k` of facet `f` is column `f * elements + k` of
/// the temperatures that a `Stepper` steps beside the facets' own.
#[derive(Clone, Debug)]
pub struct ReliefColumns {
    relief: Arc<Relief>,
    frames: Vec<[[f64; 3]; 3]>,
    /// The share of a facet the relief covers, 0 to 1: it weighs what an observer sees.
    pub density: f64,
    pub physics: Physics,
}

impl ReliefColumns {
    /// `relief` under each facet of normals `normals` (the body's frame), covering `density` of it, exchanging by
    /// `physics`. The relief's view factors must have been computed (`Relief::compute_views`).
    pub fn new(normals: &[[f64; 3]], relief: Arc<Relief>, density: f64, physics: Physics) -> Result<Self> {
        if !(0.0..=1.0).contains(&density) {
            bail!("a relief covering {density} of a facet: a share from 0 to 1");
        }
        if normals.is_empty() {
            bail!("a relief for no facet");
        }
        if relief.views.is_none() {
            bail!("the relief's view factors are not computed: compute_views first");
        }
        let mut frames = Vec::with_capacity(normals.len());
        for (f, n) in normals.iter().enumerate() {
            match frame(*n) {
                Some(fr) => frames.push(fr),
                None => bail!("facet {f} has the normal {n:?}: it must be finite and not zero"),
            }
        }
        Ok(Self { relief, frames, density, physics })
    }

    pub fn relief(&self) -> &Arc<Relief> {
        &self.relief
    }

    /// Triangles a relief.
    pub fn elements(&self) -> usize {
        self.relief.len()
    }

    pub fn facets(&self) -> usize {
        self.frames.len()
    }

    /// The triangles' columns: `facets * elements`.
    pub fn columns(&self) -> usize {
        self.facets() * self.elements()
    }

    /// Each facet's frame in the body's: two directions in its plane, then its normal.
    pub fn frames(&self) -> &[[[f64; 3]; 3]] {
        &self.frames
    }

    fn local(&self, f: usize, d: [f64; 3]) -> [f64; 3] {
        let fr = &self.frames[f];
        [dot(fr[0], d), dot(fr[1], d), dot(fr[2], d)]
    }

    fn check(&self, what: &[(&str, usize, usize)]) -> Result<()> {
        for &(name, given, want) in what {
            if given != want {
                bail!("{given} values of {name} for {want}");
            }
        }
        Ok(())
    }

    fn views(&self) -> &Views {
        self.relief.views.as_ref().expect("checked when built")
    }

    /// What `absorbed` and `equilibrium` share: the Sun's direction made a unit vector, each facet's surface, lit
    /// share and incoming light, and the material's laws.
    fn prepare(
        &self,
        sun: [f64; 3],
        flux: f64,
        lit: Option<ArrayView1<'_, Float>>,
        thermal: Thermal<'_>,
        incoming: Option<(ArrayView1<'_, Float>, ArrayView1<'_, Float>)>,
    ) -> Result<([f64; 3], Vec<Side>, Laws)> {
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
        let laws = match &thermal {
            Thermal::Body(p) => p.laws,
            Thermal::Ground(g) => g.laws,
        };
        let (albedo, emissivity) = surfaces(thermal, facets)?;
        let sides = (0..facets)
            .map(|f| {
                let a = if albedo.len() == 1 { albedo[0] } else { albedo[f] } as f64;
                let e = if emissivity.len() == 1 { emissivity[0] } else { emissivity[f] } as f64;
                let (scattered, thermal) = match &incoming {
                    Some((sc, th)) => (sc[f] as f64 / (1.0 - a), th[f] as f64 / e),
                    None => (0.0, 0.0),
                };
                Side { albedo: a, emissivity: e, lit: lit.as_ref().map_or(1.0, |v| v[f] as f64), scattered, thermal }
            })
            .collect();
        Ok((sun, sides, laws))
    }

    /// What each triangle of facet `f` absorbs from the sunlight and what the relief scatters, before the
    /// thermal radiation: `(1 - A(mu_k)) D_k + (1 - A0) (V J_V + sky E_V)_k`, into `out`.
    fn sunlit(&self, local: [f64; 3], flux: f64, side: &Side, laws: &Laws, out: &mut [f64]) {
        let r = &*self.relief;
        let n = r.len();
        let v = self.views();
        let (a0, mut lit) = (side.albedo, vec![0.0; n]);
        if local[2] > 0.0 && flux > 0.0 && side.lit > 0.0 {
            r.lit_into(local, &mut lit);
        }
        let mut direct = vec![0.0; n];
        let mut scattered_first = vec![0.0; n];
        for k in 0..n {
            let mu = dot(r.triangles[k].normal, local).max(0.0);
            direct[k] = flux * side.lit * lit[k] * mu;
            let a = laws.albedo_at(a0 as Float, mu as Float) as f64;
            out[k] = (1.0 - a) * direct[k];
            scattered_first[k] = a * direct[k] + a0 * v.sky[k] * side.scattered;
        }
        let mut received = vec![0.0; n];
        if self.physics.scattered && a0 > 0.0 {
            let mut j = Vec::new();
            radiosity(v, &scattered_first, a0, &mut j);
            v.apply(&j, &mut received);
        }
        for k in 0..n {
            out[k] += (1.0 - a0) * (received[k] + v.sky[k] * side.scattered);
        }
    }

    /// What each triangle of a facet absorbs of the thermal radiation, its triangles at `t`: `e (V J_IR + sky
    /// E_IR)_k`, added into `out`.
    fn warmed(&self, t: &[f64], side: &Side, out: &mut [f64]) {
        let v = self.views();
        let n = t.len();
        let e = side.emissivity;
        let sigma = STEFAN_BOLTZMANN as f64;
        let emitted: Vec<f64> = t.iter().map(|&t| e * sigma * t.powi(4)).collect();
        let mut received = vec![0.0; n];
        match self.physics.thermal {
            Bounces::None => {}
            Bounces::One => v.apply(&emitted, &mut received),
            Bounces::All => {
                let x0: Vec<f64> = (0..n).map(|k| emitted[k] + (1.0 - e) * v.sky[k] * side.thermal).collect();
                let mut j = Vec::new();
                radiosity(v, &x0, 1.0 - e, &mut j);
                v.apply(&j, &mut received);
            }
        }
        for k in 0..n {
            out[k] += e * (received[k] + v.sky[k] * side.thermal);
        }
    }

    /// What each triangle absorbs (W/m2) in a step: the sunlight `flux` at the body from the direction `sun` (the
    /// body's frame), each facet's lit fraction `lit` (1 where `None`), the triangles' surface temperatures
    /// `temperature` (one a column), the facets' albedo, emissivity and albedo's law from `thermal`; `incoming`,
    /// if given, what other facets send to each facet as `exchange::absorbed` gives it to a flat facet,
    /// `(scattered, thermal)` in W/m2. Into `out`, one a column.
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
        let n = self.elements();
        self.check(&[("element temperatures", temperature.len(), self.columns()), ("the result", out.len(), self.columns())])?;
        if let Some((t, i)) = temperature.indexed_iter().find(|(_, t)| !(t.is_finite() && **t >= 0.0)) {
            bail!("the surface of element column {t} is at {i} K: it must be finite, 0 or more");
        }
        let (sun, sides, laws) = self.prepare(sun, flux, lit, thermal, incoming)?;
        for_each_facet(out, n, |f, out| {
            let mut q = vec![0.0; n];
            self.sunlit(self.local(f, sun), flux, &sides[f], &laws, &mut q);
            let t: Vec<f64> = (0..n).map(|k| temperature[f * n + k] as f64).collect();
            self.warmed(&t, &sides[f], &mut q);
            for k in 0..n {
                out[k] = q[k] as Float;
            }
        });
        Ok(())
    }

    /// The temperatures without conduction: each triangle at the balance of what it absorbs and what it radiates,
    /// the relief's own radiation solved with it, and each facet's flat part likewise. `absorbed`'s inputs;
    /// writes the flat parts into `flat` (one a facet) and the triangles into `out` (one a column).
    #[allow(clippy::too_many_arguments)]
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
        let (sun, sides, laws) = self.prepare(sun, flux, lit, thermal, incoming)?;
        let sigma = STEFAN_BOLTZMANN as f64;
        for_each_facet_with(flat, out, n, |f, flat, out| {
            let side = &sides[f];
            let local = self.local(f, sun);
            let e = side.emissivity;
            let mu = local[2].max(0.0);
            let a = laws.albedo_at(side.albedo as Float, mu as Float) as f64;
            let flat_absorbed = (1.0 - a) * flux * side.lit * mu + (1.0 - side.albedo) * side.scattered + e * side.thermal;
            *flat = (flat_absorbed / (e * sigma)).powf(0.25) as Float;
            let mut base = vec![0.0; n];
            self.sunlit(local, flux, side, &laws, &mut base);
            // The thermal radiation closes on the temperatures: a fixed point, from the sunlight alone.
            let mut t: Vec<f64> = base.iter().map(|&q| (q / (e * sigma)).max(0.0).powf(0.25)).collect();
            for _ in 0..200 {
                let mut q = base.clone();
                self.warmed(&t, side, &mut q);
                let mut change = 0.0f64;
                for k in 0..n {
                    let next = (q[k] / (e * sigma)).max(0.0).powf(0.25);
                    change = change.max((next - t[k]).abs());
                    t[k] = next;
                }
                if change < 1e-9 * 300.0 {
                    break;
                }
            }
            for k in 0..n {
                out[k] = t[k] as Float;
            }
        });
        Ok(())
    }

    /// What a facet's relief sends toward an observer in its frame, `local`, per unit of the facet's area: the
    /// mean radiance of what is seen, times the facet's projection. `l` the triangles' radiances (the emitted, or
    /// the radiosity in the band with what they reflect).
    fn shown(&self, local: [f64; 3], l: &[f64]) -> f64 {
        let r = &*self.relief;
        let mu_e = local[2];
        if !(mu_e > 0.0) {
            return 0.0;
        }
        let mut seen = vec![0.0; r.len()];
        r.lit_into(local, &mut seen);
        let (mut sent, mut covered) = (0.0, 0.0);
        for (k, t) in r.triangles.iter().enumerate() {
            let a = t.area * dot(t.normal, local).max(0.0) * seen[k];
            sent += a * l[k];
            covered += a;
        }
        if covered > 0.0 { mu_e * sent / covered } else { 0.0 }
    }

    /// `shown` of two sets of radiances from the same direction, the relief looked at once: what
    /// `ReliefProfiles` reads at a facet's two nearest steps.
    fn shown_two(&self, local: [f64; 3], l0: &[f64], l1: &[f64]) -> (f64, f64) {
        let r = &*self.relief;
        let mu_e = local[2];
        if !(mu_e > 0.0) {
            return (0.0, 0.0);
        }
        let mut seen = vec![0.0; r.len()];
        r.lit_into(local, &mut seen);
        let (mut sent0, mut sent1, mut covered) = (0.0, 0.0, 0.0);
        for (k, t) in r.triangles.iter().enumerate() {
            let a = t.area * dot(t.normal, local).max(0.0) * seen[k];
            sent0 += a * l0[k];
            sent1 += a * l1[k];
            covered += a;
        }
        if covered > 0.0 { (mu_e * sent0 / covered, mu_e * sent1 / covered) } else { (0.0, 0.0) }
    }

    /// The radiance each triangle sends, `L_k`: `e B(T_k)`, plus what it reflects of the others' as far as
    /// `physics` follows it.
    fn radiances(&self, t: &[f64], e: f64, emission: &Emission<'_>) -> Vec<f64> {
        let emitted: Vec<f64> = t.iter().map(|&t| emission.of(e, t)).collect();
        if !self.physics.reflected || e >= 1.0 {
            return emitted;
        }
        let v = self.views();
        match self.physics.thermal {
            Bounces::None => emitted,
            Bounces::One => {
                let mut vb = vec![0.0; t.len()];
                v.apply(&emitted, &mut vb);
                emitted.iter().zip(&vb).map(|(b, r)| b + (1.0 - e) * r).collect()
            }
            Bounces::All => {
                let mut j = Vec::new();
                radiosity(v, &emitted, 1.0 - e, &mut j);
                j
            }
        }
    }

    /// What each facet sends toward the observer in the direction `observer` (the body's frame), per unit of its
    /// area: `(1 - density)` of its flat part's `e B(T) cos(e)` and `density` of its relief's, what the relief
    /// shows of itself. `surface` the flat parts' temperatures (one a facet), `temperature` the triangles' (one a
    /// column), the emissivity from `thermal`. Into `out`, one a facet; zero for a facet that faces away.
    pub fn radiance(
        &self,
        observer: [f64; 3],
        surface: ArrayView1<'_, Float>,
        temperature: ArrayView1<'_, Float>,
        thermal: Thermal<'_>,
        emission: Emission<'_>,
        out: &mut [Float],
    ) -> Result<()> {
        let (facets, n) = (self.facets(), self.elements());
        self.check(&[
            ("flat temperatures", surface.len(), facets),
            ("element temperatures", temperature.len(), self.columns()),
            ("the result", out.len(), facets),
        ])?;
        emission.check()?;
        let observer = unit(observer).ok_or_else(|| anyhow::anyhow!("the observer's direction {observer:?} must be finite and not zero"))?;
        let (_, emissivity) = surfaces(thermal, facets)?;
        for_each_facet(out, 1, |f, out| {
            let local = self.local(f, observer);
            let mu_e = local[2];
            if !(mu_e > 0.0) {
                out[0] = 0.0;
                return;
            }
            let e = if emissivity.len() == 1 { emissivity[0] } else { emissivity[f] } as f64;
            let t: Vec<f64> = (0..n).map(|k| temperature[f * n + k] as f64).collect();
            let relief = self.shown(local, &self.radiances(&t, e, &emission));
            let flat = emission.of(e, surface[f] as f64) * mu_e;
            out[0] = ((1.0 - self.density) * flat + self.density * relief) as Float;
        });
        Ok(())
    }

    /// The ground of the triangles' columns: each facet's column of `ground` (`layers` deep) for each of its
    /// triangles, an array that is one value for the body, or the same across it, kept so.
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

/// A relief stepped through a day at each of a set of latitudes, and what a facet of any shape shows by the
/// latitude and the local time of its normal: the way Shimaki et al. (2020) used Senshu et al.'s model as TPM2.
#[derive(Clone, Debug)]
pub struct ReliefProfiles {
    columns: ReliefColumns,
    /// The latitudes (rad), increasing.
    latitudes: Vec<f64>,
    /// The Sun's direction in the body's frame at each kept step of the last turn.
    suns: Vec<[f64; 3]>,
    /// The Sun's hour angle at the first kept step, and its change from a step to the next (rad).
    hour0: f64,
    dhour: f64,
    /// The triangles' surfaces through the last turn: `latitude, step, triangle`.
    temperatures: Vec<Float>,
    emissivity: f64,
    /// The triangles' radiances at the latitudes and steps that `radiance` has read, for the emission it was last
    /// asked: they do not depend on the Sun, the observer or the facet, and with the thermal radiation followed
    /// between the triangles each is a radiosity to solve.
    kept: Arc<Mutex<Option<Kept>>>,
}

/// The radiances `ReliefProfiles` keeps: the emission they are of, and one set a latitude and step read so far.
#[derive(Debug)]
struct Kept {
    emission: (u8, u64),
    radiances: Vec<Option<Arc<[f64]>>>,
}

/// Above this, the radiances are made again at each call rather than kept between calls (bytes).
const KEPT_BYTES: usize = 1 << 31;

impl Emission<'_> {
    /// What tells one emission from another: its kind, and its wavelength's or its band's table's bits.
    pub(crate) fn key(&self) -> (u8, u64) {
        match self {
            Emission::Total => (0, 0),
            Emission::Wavelength(w) => (1, w.to_bits()),
            Emission::Band(b) => (2, b.fingerprint()),
        }
    }
}

impl ReliefProfiles {
    /// `columns`' relief stepped at each of `latitudes` (rad; a facet of a sphere whose normal is there, at the
    /// longitude 0, spin about `z`), the Sun from `suns` (its direction in the body's frame at equal steps over
    /// one turn) at `flux` W/m2, `rotations` turns of `period` seconds by `stepper`, through `layers` layers `dz`
    /// apart of `prop` from `t0` K. What the last turn leaves is kept.
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        relief: Arc<Relief>,
        physics: Physics,
        latitudes: &[f64],
        prop: &super::properties::Properties,
        suns: &[[f64; 3]],
        flux: f64,
        period: f64,
        rotations: usize,
        layers: usize,
        dz: Float,
        stepper: &mut super::stepper::Stepper,
        t0: Float,
    ) -> Result<Self> {
        if latitudes.is_empty() || latitudes.windows(2).any(|w| !(w[1] > w[0])) || latitudes.iter().any(|b| !(b.abs() <= PI / 2.0)) {
            bail!("latitudes from -90 to 90 degrees, increasing, one or more");
        }
        if suns.len() < 8 {
            bail!("{} directions of the Sun for a turn: 8 or more", suns.len());
        }
        if !(period > 0.0 && period.is_finite()) || rotations == 0 {
            bail!("{rotations} turns of {period} s: one or more, of a positive length");
        }
        let normals: Vec<[f64; 3]> = latitudes.iter().map(|b| [b.cos(), 0.0, b.sin()]).collect();
        let columns = ReliefColumns::new(&normals, relief, 1.0, physics)?;
        let n = columns.elements();
        let steps = suns.len();
        let dt = (period / steps as f64) as Float;
        let mut t = super::core::columns(layers, columns.columns(), t0);
        let mut flux_in = vec![0.0 as Float; columns.columns()];
        let mut kept = vec![0.0 as Float; latitudes.len() * steps * n];
        for turn in 0..rotations {
            for (m, sun) in suns.iter().enumerate() {
                columns.absorbed(*sun, flux, None, t.row(0), Thermal::Body(prop), None, &mut flux_in)?;
                stepper.step(t.view_mut(), super::stepper::Surface::Flux(ArrayView1::from(&flux_in)), prop, dt, dz, 0.0)?;
                if turn == rotations - 1 {
                    for (l, _) in latitudes.iter().enumerate() {
                        for k in 0..n {
                            kept[(l * steps + m) * n + k] = t[[0, l * n + k]];
                        }
                    }
                }
            }
        }
        let hour = |s: &[f64; 3]| s[1].atan2(s[0]);
        let hour0 = hour(&suns[0]);
        let mut dhour = (hour(&suns[1]) - hour0 + PI).rem_euclid(2.0 * PI) - PI;
        if dhour.abs() < 1e-12 {
            bail!("the Sun does not turn about the body's z axis from a step to the next");
        }
        // One turn in `steps` steps, whatever way the body spins.
        dhour = dhour.signum() * 2.0 * PI / steps as f64;
        Ok(Self {
            columns,
            latitudes: latitudes.to_vec(),
            suns: suns.to_vec(),
            hour0,
            dhour,
            temperatures: kept,
            emissivity: prop.emissivity as f64,
            kept: Arc::new(Mutex::new(None)),
        })
    }

    pub fn latitudes(&self) -> &[f64] {
        &self.latitudes
    }

    pub fn steps(&self) -> usize {
        self.suns.len()
    }

    pub fn elements(&self) -> usize {
        self.columns.elements()
    }

    /// The triangles' surfaces through the last turn, `latitude, step, triangle`.
    pub fn temperatures(&self) -> &[Float] {
        &self.temperatures
    }

    /// The triangles' radiances at latitude `l`, kept step `m`.
    fn radiances_at(&self, l: usize, m: usize, emission: &Emission<'_>) -> Vec<f64> {
        let n = self.elements();
        let start = (l * self.steps() + m) * n;
        let t: Vec<f64> = self.temperatures[start..start + n].iter().map(|&v| v as f64).collect();
        self.columns.radiances(&t, self.emissivity, emission)
    }

    /// What the relief at latitude `l`, kept step `m`, sends toward `local` (its facet's frame), per unit area:
    /// one facet's reading alone, which the tests hold `radiance` to.
    #[cfg(test)]
    fn shown_at(&self, l: usize, m: usize, local: [f64; 3], emission: &Emission<'_>) -> f64 {
        self.columns.shown(local, &self.radiances_at(l, m, emission))
    }

    /// The radiances of the latitudes and steps marked in `needed` (`latitude * steps + step`), each made once:
    /// those `radiance` made before for the same emission are taken as they are.
    fn radiances_of(&self, needed: &[bool], emission: &Emission<'_>) -> Vec<Option<Arc<[f64]>>> {
        let steps = self.steps();
        let key = emission.key();
        let mut have: Vec<Option<Arc<[f64]>>> = match &*self.kept.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(k) if k.emission == key && k.radiances.len() == needed.len() => k.radiances.clone(),
            _ => vec![None; needed.len()],
        };
        let todo: Vec<usize> = (0..needed.len()).filter(|&i| needed[i] && have[i].is_none()).collect();
        let made: Vec<Arc<[f64]>> = each(todo.len(), |j| Arc::from(self.radiances_at(todo[j] / steps, todo[j] % steps, emission)));
        for (i, r) in todo.iter().zip(made) {
            have[*i] = Some(r);
        }
        if needed.len() * self.elements() * std::mem::size_of::<f64>() <= KEPT_BYTES {
            *self.kept.lock().unwrap_or_else(|e| e.into_inner()) = Some(Kept { emission: key, radiances: have.clone() });
        }
        have
    }

    /// What each facet of normal `normals` (the body's frame, spin about `z`) sends toward `observers` per unit of
    /// its area when the Sun is in the direction `sun` (the body's frame): the relief of its normal's latitude at
    /// its normal's local time, read between the two nearest latitudes and the two nearest steps. `observers` one
    /// direction for all, or one a facet (an observer near the body). Facets beyond the latitudes run take the
    /// nearest.
    pub fn radiance(&self, normals: &[[f64; 3]], sun: [f64; 3], observers: &[[f64; 3]], emission: Emission<'_>) -> Result<Vec<Float>> {
        emission.check()?;
        if observers.len() != 1 && observers.len() != normals.len() {
            bail!("{} observers' directions for {} facets: one, or one a facet", observers.len(), normals.len());
        }
        let observers: Vec<[f64; 3]> = observers
            .iter()
            .map(|o| unit(*o).ok_or_else(|| anyhow::anyhow!("the observer's direction {o:?} must be finite and not zero")))
            .collect::<Result<_>>()?;
        let sun = unit(sun).ok_or_else(|| anyhow::anyhow!("the Sun's direction {sun:?} must be finite and not zero"))?;
        let steps = self.steps();
        let lats = &self.latitudes;
        let frames: Vec<[[f64; 3]; 3]> = self.columns.frames().to_vec();
        // Where each facet reads: its two nearest steps, its two nearest latitudes, and its observer.
        struct Reading {
            m0: usize,
            m1: usize,
            tm: f64,
            l0: usize,
            l1: usize,
            tl: f64,
            o: [f64; 3],
        }
        let local = |l: usize, o: [f64; 3]| {
            let fr = &frames[l];
            [dot(fr[0], o), dot(fr[1], o), dot(fr[2], o)]
        };
        let readings: Vec<Option<Reading>> = each(normals.len(), |f| {
            let nrm = unit(normals[f])?;
            let beta = nrm[2].clamp(-1.0, 1.0).asin();
            let lambda = nrm[1].atan2(nrm[0]);
            // The Sun's hour angle from the facet's meridian, found among the kept steps of the reference's.
            let h = sun[1].atan2(sun[0]) - lambda;
            let x = ((h - self.hour0) / self.dhour).rem_euclid(steps as f64);
            let m0 = (x.floor() as usize).min(steps - 1);
            let (m1, tm) = ((m0 + 1) % steps, x - m0 as f64);
            // The observer turned with the facet back to the reference's meridian.
            let observer = if observers.len() == 1 { observers[0] } else { observers[f] };
            let (c, s) = (lambda.cos(), lambda.sin());
            let o = [c * observer[0] + s * observer[1], -s * observer[0] + c * observer[1], observer[2]];
            let (l0, l1, tl) = match lats.iter().position(|&b| b >= beta) {
                Some(0) => (0, 0, 0.0),
                None => (lats.len() - 1, lats.len() - 1, 0.0),
                Some(i) => (i - 1, i, (beta - lats[i - 1]) / (lats[i] - lats[i - 1])),
            };
            Some(Reading { m0, m1, tm, l0, l1, tl, o })
        });
        // The radiances of a latitude at a step are the same for every facet that reads them: each made once.
        let mut needed = vec![false; lats.len() * steps];
        for r in readings.iter().flatten() {
            for l in [r.l0, r.l1] {
                if local(l, r.o)[2] > 0.0 {
                    needed[l * steps + r.m0] = true;
                    needed[l * steps + r.m1] = true;
                }
            }
        }
        let radiances = self.radiances_of(&needed, &emission);
        let out = each(normals.len(), |f| {
            let Some(r) = &readings[f] else { return 0.0 };
            let row = |l: usize| {
                let local = local(l, r.o);
                if !(local[2] > 0.0) {
                    return 0.0;
                }
                let (a, b) = (radiances[l * steps + r.m0].as_ref(), radiances[l * steps + r.m1].as_ref());
                let (v0, v1) = self.columns.shown_two(local, a.expect("marked above"), b.expect("marked above"));
                (1.0 - r.tm) * v0 + r.tm * v1
            };
            let v = if r.l0 == r.l1 { row(r.l0) } else { (1.0 - r.tl) * row(r.l0) + r.tl * row(r.l1) };
            v as Float
        });
        Ok(out)
    }
}

#[cfg(feature = "python")]
pub(crate) mod py {
    use std::sync::Arc;

    use numpy::{IntoPyArray, PyArray1, PyArray2, PyArray3};
    use pyo3::prelude::*;

    use super::super::core::GroundView;
    use super::super::core::py::{Ground, body, per_facet, value_error};
    use super::{Bounces, Emission, Physics, Spread, Thermal, ViewMethod};
    use crate::Float;

    pub(crate) fn as_direction(v: &Bound<'_, PyAny>, name: &str) -> PyResult<[f64; 3]> {
        v.extract::<[f64; 3]>().map_err(|_| pyo3::exceptions::PyTypeError::new_err(format!("{name} must be three numbers, a direction")))
    }

    fn with_thermal<R>(prop: &Bound<'_, PyAny>, run: impl FnOnce(Thermal<'_>) -> anyhow::Result<R>) -> PyResult<R> {
        if let Ok(g) = prop.extract::<PyRef<'_, Ground>>() {
            let arrays = g.readonly(prop.py())?;
            return run(Thermal::Ground(arrays.view())).map_err(value_error);
        }
        let prop = body(prop)?;
        let p = prop.inner.borrow();
        run((&*p).into()).map_err(value_error)
    }

    fn optional(v: Option<&Bound<'_, PyAny>>, name: &str) -> PyResult<Option<ndarray::Array1<Float>>> {
        v.filter(|v| !v.is_none()).map(|v| per_facet(v, name)).transpose()
    }

    #[allow(clippy::type_complexity)]
    fn incoming(scattered: Option<&Bound<'_, PyAny>>, thermal: Option<&Bound<'_, PyAny>>) -> PyResult<(Option<ndarray::Array1<Float>>, Option<ndarray::Array1<Float>>)> {
        match (optional(scattered, "scattered")?, optional(thermal, "thermal")?) {
            (Some(s), None) => {
                let zeros = ndarray::Array1::zeros(s.len());
                Ok((Some(s), Some(zeros)))
            }
            (None, Some(t)) => Ok((Some(ndarray::Array1::zeros(t.len())), Some(t))),
            both => Ok(both),
        }
    }

    /// `physics` by name, `"kalast"` or `"senshu"`, with what `thermal`, `scattered` and `reflected` change.
    pub(crate) fn physics_of(physics: &str, thermal: Option<&str>, scattered: Option<bool>, reflected: Option<bool>) -> PyResult<Physics> {
        let mut p = match physics {
            "kalast" => Physics::KALAST,
            "senshu" => Physics::SENSHU,
            other => return Err(pyo3::exceptions::PyValueError::new_err(format!("physics {other:?}: \"kalast\" or \"senshu\""))),
        };
        if let Some(t) = thermal {
            p.thermal = match t {
                "all" => Bounces::All,
                "one" => Bounces::One,
                "none" => Bounces::None,
                other => return Err(pyo3::exceptions::PyValueError::new_err(format!("thermal {other:?}: \"all\", \"one\" or \"none\""))),
            };
        }
        if let Some(s) = scattered {
            p.scattered = s;
        }
        if let Some(r) = reflected {
            p.reflected = r;
        }
        Ok(p)
    }

    fn bounces_name(b: Bounces) -> &'static str {
        match b {
            Bounces::All => "all",
            Bounces::One => "one",
            Bounces::None => "none",
        }
    }

    /// What an observer measures: a `radiance.Band`, one wavelength (m), or over all of them.
    pub(crate) fn with_emission<R>(wavelength: Option<f64>, band: Option<&Bound<'_, PyAny>>, run: impl FnOnce(Emission<'_>) -> PyResult<R>) -> PyResult<R> {
        match (wavelength, band.filter(|b| !b.is_none())) {
            (Some(_), Some(_)) => Err(pyo3::exceptions::PyValueError::new_err("a wavelength or a band, not both")),
            (Some(w), None) => run(Emission::Wavelength(w)),
            (None, Some(b)) => {
                let b = b.extract::<PyRef<'_, crate::tpm::radiance::py::Band>>()?;
                run(Emission::Band(&b.inner))
            }
            (None, None) => run(Emission::Total),
        }
    }

    /// A random relief of triangles: the rough surface of Senshu et al. (2022), which Shimaki et al. (2020)
    /// fitted to Ryugu as their TPM2.
    ///
    /// ```python
    /// from kalast.tpm import roughness
    ///
    /// relief = roughness.Relief(sigma=0.4, level=2, divisions=2, seed=0)   # their reference case
    /// relief.compute_views()                       # the view factors between its triangles, by rays
    /// relief.rms_slope_deg                         # its rms slope, as kalast quotes it for craters
    /// ```
    ///
    /// A flat patch of 32 x 32 x 2 equilateral triangles of unit side: the vertices of the lattice of side
    /// `2**level` are moved up or down at random, then each triangle is cut into four and the middles of its
    /// edges moved from the middle of their ends likewise, `divisions` times. A move's spread at a level of side
    /// `l` is `sigma l` (`spread="deviation"`), or its variance `sigma l` (`spread="variance"`). The relief
    /// repeats itself across the plane (`periodic`), or is the bare patch as the papers drew it. The horizons
    /// of `samples` points of each triangle (1, 4, 16 or 64) are kept in `azimuths` azimuths, for its shadows
    /// and what an observer sees of it.
    #[pyclass(unsendable, name = "Relief", module = "kalast._rs.tpm.roughness")]
    pub struct Relief {
        pub(crate) inner: Arc<super::Relief>,
    }

    #[pymethods]
    impl Relief {
        #[new]
        #[pyo3(signature = (sigma=0.4, level=2, divisions=2, seed=0, spread="deviation", periodic=true, samples=4, azimuths=720))]
        #[allow(clippy::too_many_arguments)]
        fn new(sigma: f64, level: u32, divisions: u32, seed: u64, spread: &str, periodic: bool, samples: usize, azimuths: usize) -> PyResult<Self> {
            let spread = match spread {
                "deviation" => Spread::Deviation,
                "variance" => Spread::Variance,
                other => return Err(pyo3::exceptions::PyValueError::new_err(format!("spread {other:?}: \"deviation\" or \"variance\""))),
            };
            let g = super::Senshu { sigma, level, divisions, seed, spread };
            super::Relief::senshu(g, periodic, samples, azimuths).map(|r| Self { inner: Arc::new(r) }).map_err(value_error)
        }

        /// A relief from the heights of its lattice's vertices, `(n, n)`, `heights[j, i]` at `x = (i + j / 2)
        /// spacing`, `y = (sqrt(3) / 2) j spacing`; repeating (`periodic`) or bare.
        #[staticmethod]
        #[pyo3(signature = (heights, spacing=1.0, periodic=true, samples=4, azimuths=720))]
        fn from_heights(heights: numpy::PyReadonlyArray2<'_, f64>, spacing: f64, periodic: bool, samples: usize, azimuths: usize) -> PyResult<Self> {
            let a = heights.as_array();
            if a.nrows() != a.ncols() {
                return Err(pyo3::exceptions::PyValueError::new_err(format!("heights of shape {:?}: square, (n, n)", a.dim())));
            }
            let n = a.nrows();
            let flat: Vec<f64> = (0..n * n).map(|k| a[[k / n, k % n]]).collect();
            super::Relief::from_heights(n, spacing, flat, periodic, samples, azimuths).map(|r| Self { inner: Arc::new(r) }).map_err(value_error)
        }

        /// How many triangles.
        #[getter]
        fn triangles(&self) -> usize {
            self.inner.len()
        }

        /// Vertices along a side of the lattice.
        #[getter]
        fn side(&self) -> usize {
            self.inner.side()
        }

        /// The triangles' side, in the unit triangle's.
        #[getter]
        fn spacing(&self) -> f64 {
            self.inner.spacing()
        }

        #[getter]
        fn periodic(&self) -> bool {
            self.inner.periodic()
        }

        #[getter]
        fn samples(&self) -> usize {
            self.inner.samples()
        }

        #[getter]
        fn azimuths(&self) -> usize {
            self.inner.azimuths()
        }

        /// The vertices' heights, `(n, n)`, `[j, i]`.
        #[getter]
        fn heights<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray2<f64>> {
            let n = self.inner.side();
            let h = self.inner.heights();
            ndarray::Array2::from_shape_fn((n, n), |(j, i)| h[i + n * j]).into_pyarray(py)
        }

        /// The triangles' corners, `(triangles, 3, 3)`, in the plane and up.
        #[getter]
        fn corners<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray3<f64>> {
            let t = self.inner.triangles();
            ndarray::Array3::from_shape_fn((t.len(), 3, 3), |(k, c, x)| {
                let (i, j) = t[k].corners[c];
                self.inner.vertex(i, j)[x]
            })
            .into_pyarray(py)
        }

        /// The triangles' normals, `(triangles, 3)`.
        #[getter]
        fn normals<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray2<f64>> {
            let t = self.inner.triangles();
            ndarray::Array2::from_shape_fn((t.len(), 3), |(k, x)| t[k].normal[x]).into_pyarray(py)
        }

        /// The triangles' areas.
        #[getter]
        fn areas<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray1<f64>> {
            self.inner.triangles().iter().map(|t| t.area).collect::<Vec<_>>().into_pyarray(py)
        }

        /// The triangles' centroids, `(triangles, 3)`.
        #[getter]
        fn centroids<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray2<f64>> {
            let t = self.inner.triangles();
            ndarray::Array2::from_shape_fn((t.len(), 3), |(k, x)| t[k].centroid[x]).into_pyarray(py)
        }

        /// Each triangle's slope (degrees).
        #[getter]
        fn slopes_deg<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray1<f64>> {
            self.inner.slopes().into_iter().map(f64::to_degrees).collect::<Vec<_>>().into_pyarray(py)
        }

        /// The rms slope (degrees) as kalast quotes it for craters (`rms_slope_deg`): the slope angles' mean
        /// square, each triangle weighted by the area it covers on the plane.
        #[getter]
        fn rms_slope_deg(&self) -> f64 {
            self.inner.rms_slope().to_degrees()
        }

        /// The relief's surface over the plane's.
        #[getter]
        fn area_ratio(&self) -> f64 {
            self.inner.area_ratio()
        }

        /// The view factors between the triangles: by rays over each triangle's hemisphere, `rays` a triangle
        /// (`method="rays"`, made reciprocal, the rest to the sky), or by Senshu et al.'s factor between
        /// centroids where the line between them is clear (`method="disc"`, no sky).
        #[pyo3(signature = (method="rays", rays=1024))]
        fn compute_views(&mut self, py: Python<'_>, method: &str, rays: usize) -> PyResult<()> {
            let m = match method {
                "rays" => ViewMethod::Rays { rays },
                "disc" => ViewMethod::Disc,
                other => return Err(pyo3::exceptions::PyValueError::new_err(format!("method {other:?}: \"rays\" or \"disc\""))),
            };
            let r = Arc::make_mut(&mut self.inner);
            py.detach(|| r.compute_views(m)).map_err(value_error)
        }

        /// The view factors, row by row: `(start, index, factor, sky)`, triangle `k` sending `factor[start[k]:
        /// start[k + 1]]` of what it radiates to the triangles `index[...]` and `sky[k]` out. `None` before
        /// `compute_views`.
        #[allow(clippy::type_complexity)]
        fn view_factors<'py>(
            &self,
            py: Python<'py>,
        ) -> Option<(Bound<'py, PyArray1<u64>>, Bound<'py, PyArray1<u32>>, Bound<'py, PyArray1<f64>>, Bound<'py, PyArray1<f64>>)> {
            self.inner.views().map(|v| {
                (
                    v.start.iter().map(|&s| s as u64).collect::<Vec<_>>().into_pyarray(py),
                    v.index.clone().into_pyarray(py),
                    v.factor.clone().into_pyarray(py),
                    v.sky.clone().into_pyarray(py),
                )
            })
        }

        /// Each triangle's share of its points that the direction (the relief's frame, `z` up) reaches past the
        /// relief: lit by the Sun there, or in view of an observer. From the horizons' table, or by rays
        /// marched at the very azimuth (`exact`).
        #[pyo3(signature = (direction, exact=false))]
        fn lit<'py>(&self, py: Python<'py>, direction: &Bound<'py, PyAny>, exact: bool) -> PyResult<Bound<'py, PyArray1<f64>>> {
            let d = as_direction(direction, "direction")?;
            let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if !(n > 0.0 && n.is_finite()) {
                return Err(pyo3::exceptions::PyValueError::new_err("the direction must be finite and not zero"));
            }
            let d = d.map(|v| v / n);
            let out = if exact {
                self.inner.lit_exact(d)
            } else {
                let mut out = vec![0.0; self.inner.len()];
                self.inner.lit_into(d, &mut out);
                out
            };
            Ok(out.into_pyarray(py))
        }

        /// What the relief sends back of sunlight from `sun` toward `observer` (its frame), over a flat
        /// surface's, both by the Lommel-Seeliger law: Senshu et al.'s bulk reflectance (their figure 12).
        fn reflectance_ratio(&self, sun: &Bound<'_, PyAny>, observer: &Bound<'_, PyAny>) -> PyResult<f64> {
            self.inner.reflectance_ratio(as_direction(sun, "sun")?, as_direction(observer, "observer")?).map_err(value_error)
        }

        fn __repr__(&self) -> String {
            format!(
                "Relief({} triangles, rms slope {:.1} deg, {}, views {})",
                self.inner.len(),
                self.inner.rms_slope().to_degrees(),
                if self.inner.periodic() { "repeating" } else { "bare" },
                match self.inner.view_method() {
                    None => "not computed".to_string(),
                    Some(ViewMethod::Rays { rays }) => format!("by {rays} rays"),
                    Some(ViewMethod::Disc) => "by Senshu's discs".to_string(),
                }
            )
        }
    }

    /// Roughness in the boundary condition: a `Relief` under each facet, its triangles each with a column of
    /// layers (Senshu et al. 2022).
    ///
    /// ```python
    /// from kalast.tpm import core, roughness
    ///
    /// relief = roughness.Relief(sigma=0.4)
    /// relief.compute_views()
    /// rough = roughness.ReliefColumns(normals, relief, density=1.0)            # kalast's physics
    /// t = core.columns(layers, facets, t0)                                     # the facets' flat parts
    /// tr = core.columns(layers, rough.columns, t0)                             # the reliefs' triangles
    /// for _ in range(steps):
    ///     stepper.step(t, (1 - albedo) * flux * cosi * lit, prop, dt, dz)
    ///     stepper_r.step(tr, rough.absorbed(sun, flux, tr[0], prop, lit=lit), rough.ground(prop), dt, dz)
    /// seen = rough.radiance(observer, t[0], tr[0], prop, wavelength=10e-6)
    /// ```
    ///
    /// `physics="kalast"`: the thermal radiation between the triangles to every order, the sunlight they
    /// scatter, and what they reflect in what an observer sees. `physics="senshu"`: theirs, what the others emit
    /// absorbed once and nothing scattered (with `relief.compute_views(method="disc")` and the material's
    /// `albedo_lommel_seeliger`, their model whole). `thermal` (`"all"`, `"one"`, `"none"`), `scattered` and
    /// `reflected` change one of them. Triangle `k` of facet `f` is column `f * elements + k`.
    #[pyclass(unsendable, name = "ReliefColumns", module = "kalast._rs.tpm.roughness")]
    pub struct ReliefColumns {
        pub(crate) inner: super::ReliefColumns,
    }

    #[pymethods]
    impl ReliefColumns {
        #[new]
        #[pyo3(signature = (normals, relief, density=1.0, physics="kalast", thermal=None, scattered=None, reflected=None))]
        #[allow(clippy::too_many_arguments)]
        fn new(
            normals: &Bound<'_, PyAny>,
            relief: PyRef<'_, Relief>,
            density: f64,
            physics: &str,
            thermal: Option<&str>,
            scattered: Option<bool>,
            reflected: Option<bool>,
        ) -> PyResult<Self> {
            let normals = crate::tpm::craters::py::rows_of(normals, "normals")?;
            let p = physics_of(physics, thermal, scattered, reflected)?;
            super::ReliefColumns::new(&normals, relief.inner.clone(), density, p).map(|inner| Self { inner }).map_err(value_error)
        }

        /// Triangles a relief.
        #[getter]
        fn elements(&self) -> usize {
            self.inner.elements()
        }

        #[getter]
        fn facets(&self) -> usize {
            self.inner.facets()
        }

        /// The triangles' columns, `facets * elements`.
        #[getter]
        fn columns(&self) -> usize {
            self.inner.columns()
        }

        /// The share of each facet the relief covers: it weighs what an observer sees.
        #[getter]
        fn density(&self) -> f64 {
            self.inner.density
        }

        #[setter]
        fn set_density(&mut self, v: f64) -> PyResult<()> {
            if !(0.0..=1.0).contains(&v) {
                return Err(pyo3::exceptions::PyValueError::new_err(format!("a relief covering {v} of a facet: a share from 0 to 1")));
            }
            self.inner.density = v;
            Ok(())
        }

        /// How far the thermal radiation is followed between the triangles: `"all"`, `"one"` or `"none"`.
        #[getter]
        fn thermal(&self) -> &'static str {
            bounces_name(self.inner.physics.thermal)
        }

        /// Whether the sunlight the triangles scatter reaches the others.
        #[getter]
        fn scattered(&self) -> bool {
            self.inner.physics.scattered
        }

        /// Whether what the triangles reflect is in what an observer sees.
        #[getter]
        fn reflected(&self) -> bool {
            self.inner.physics.reflected
        }

        /// Each facet's frame in the body's, `(facets, 3, 3)`: two directions in its plane, then its normal.
        #[getter]
        fn frames<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray3<f64>> {
            let fr = self.inner.frames();
            ndarray::Array3::from_shape_fn((fr.len(), 3, 3), |(f, i, j)| fr[f][i][j]).into_pyarray(py)
        }

        /// The ground of the triangles' columns, from the facets': a `Ground` of `columns` columns, each facet's
        /// column for each of its triangles, or `prop` itself for one `Properties`.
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

        /// What each triangle absorbs (W/m2), `(columns,)`: the sunlight `flux` (W/m2 at the body) from the
        /// direction `sun` (the body's frame) where the relief does not shadow it, by the material's albedo and
        /// its law, and what the relief scatters and emits; `temperature` the triangles' surface temperatures (K,
        /// `(columns,)`); `lit` each facet's lit fraction; `scattered` and `thermal` what other facets send to
        /// each facet, as `exchange.absorbed` gives it.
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
        /// each triangle `(columns,)` at the balance of what it absorbs and radiates. `absorbed`'s inputs.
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
        /// its area, `(facets,)`: `(1 - density)` of its flat part's `e B(T) cos(e)` and `density` of its
        /// relief's, the mean radiance of what is seen of the relief times the facet's projection. At
        /// `wavelength` (m), in a `radiance.Band` (`band`), or over all wavelengths. `surface` the flat parts'
        /// temperatures (K, `(facets,)`), `temperature` the triangles' (`(columns,)`).
        #[pyo3(signature = (observer, surface, temperature, prop: "Properties | Ground", wavelength=None, band=None))]
        #[allow(clippy::too_many_arguments)]
        fn radiance<'py>(
            &self,
            py: Python<'py>,
            observer: &Bound<'py, PyAny>,
            surface: &Bound<'py, PyAny>,
            temperature: &Bound<'py, PyAny>,
            prop: &Bound<'py, PyAny>,
            wavelength: Option<f64>,
            band: Option<&Bound<'py, PyAny>>,
        ) -> PyResult<Bound<'py, PyArray1<Float>>> {
            let observer = as_direction(observer, "observer")?;
            let surface = per_facet(surface, "surface")?;
            let temperature = per_facet(temperature, "temperature")?;
            let mut out = vec![0.0 as Float; self.inner.facets()];
            with_emission(wavelength, band, |emission| {
                with_thermal(prop, |th| self.inner.radiance(observer, surface.view(), temperature.view(), th, emission, &mut out))
            })?;
            Ok(out.into_pyarray(py))
        }

        fn __repr__(&self) -> String {
            format!(
                "ReliefColumns({} facets, {} triangles a relief, density {}, thermal {}, scattered {}, reflected {})",
                self.inner.facets(),
                self.inner.elements(),
                self.inner.density,
                bounces_name(self.inner.physics.thermal),
                self.inner.physics.scattered,
                self.inner.physics.reflected
            )
        }
    }

    /// A `Relief` stepped through a day at each of a set of latitudes, and what a facet of any shape shows by
    /// the latitude and the local time of its normal: the way Shimaki et al. (2020) used Senshu et al.'s model
    /// on Ryugu (TPM2).
    ///
    /// ```python
    /// profiles = roughness.ReliefProfiles(relief, latitudes_deg, prop, suns, flux, period,
    ///                                     rotations=10, layers=100, dz=dz, physics="senshu")
    /// seen = profiles.radiance(normals, sun, observer, band=band)     # per unit area, (facets,)
    /// ```
    ///
    /// The relief covers each reference facet, a facet of a sphere at that latitude and the longitude 0, the
    /// spin about the body's `z`; `suns` the Sun's direction in the body's frame at equal steps over one turn
    /// of `period` seconds, at `flux` W/m2; `rotations` turns by `scheme` through `layers` layers `dz` apart of
    /// one material `prop`, from `t0` K. The last turn is kept. A facet's normal gives its latitude and its
    /// local time; the shadows the body casts on it, and its own history, are not in it.
    #[pyclass(unsendable, name = "ReliefProfiles", module = "kalast._rs.tpm.roughness")]
    pub struct ReliefProfiles {
        pub(crate) inner: super::ReliefProfiles,
    }

    #[pymethods]
    impl ReliefProfiles {
        #[new]
        #[pyo3(signature = (relief, latitudes_deg, prop, suns, flux, period, rotations=10, layers=100, dz=0.001, scheme="crank-nicolson", physics="kalast", thermal=None, scattered=None, reflected=None, t0=200.0))]
        #[allow(clippy::too_many_arguments)]
        fn new(
            py: Python<'_>,
            relief: PyRef<'_, Relief>,
            latitudes_deg: Vec<f64>,
            prop: &Bound<'_, PyAny>,
            suns: &Bound<'_, PyAny>,
            flux: f64,
            period: f64,
            rotations: usize,
            layers: usize,
            dz: Float,
            scheme: &str,
            physics: &str,
            thermal: Option<&str>,
            scattered: Option<bool>,
            reflected: Option<bool>,
            t0: Float,
        ) -> PyResult<Self> {
            let p = physics_of(physics, thermal, scattered, reflected)?;
            let suns = crate::tpm::craters::py::rows_of(suns, "suns")?;
            let lats: Vec<f64> = latitudes_deg.iter().map(|v| v.to_radians()).collect();
            let mut stepper = super::super::stepper::Stepper::new(super::super::stepper::Scheme::named(scheme, 0).map_err(value_error)?);
            let prop = body(prop)?;
            let material = prop.inner.borrow().clone();
            let relief = relief.inner.clone();
            py.detach(|| super::ReliefProfiles::run(relief, p, &lats, &material, &suns, flux, period, rotations, layers, dz, &mut stepper, t0))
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

        /// The triangles' surfaces through the last turn (K), `(latitudes, steps, triangles)`.
        #[getter]
        fn temperatures<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray3<Float>> {
            let (l, m, n) = (self.inner.latitudes().len(), self.inner.steps(), self.inner.elements());
            let t = self.inner.temperatures();
            ndarray::Array3::from_shape_fn((l, m, n), |(a, b, c)| t[(a * m + b) * n + c]).into_pyarray(py)
        }

        /// What each facet of normal `normals` (the body's frame) sends toward `observer` per unit of its area,
        /// `(facets,)`, the Sun in the direction `sun` (the body's frame): the relief of its normal's latitude at
        /// its normal's local time. `observer` one direction, or one a facet `(facets, 3)` for an observer near
        /// the body. At `wavelength` (m), in a `radiance.Band` (`band`), or over all wavelengths.
        #[pyo3(signature = (normals, sun, observer, wavelength=None, band=None))]
        fn radiance<'py>(
            &self,
            py: Python<'py>,
            normals: &Bound<'py, PyAny>,
            sun: &Bound<'py, PyAny>,
            observer: &Bound<'py, PyAny>,
            wavelength: Option<f64>,
            band: Option<&Bound<'py, PyAny>>,
        ) -> PyResult<Bound<'py, PyArray1<Float>>> {
            let normals = crate::tpm::craters::py::rows_of(normals, "normals")?;
            let sun = as_direction(sun, "sun")?;
            let observers = match as_direction(observer, "observer") {
                Ok(o) => vec![o],
                Err(_) => crate::tpm::craters::py::rows_of(observer, "observer")?,
            };
            let out = with_emission(wavelength, band, |emission| self.inner.radiance(&normals, sun, &observers, emission).map_err(value_error))?;
            Ok(out.into_pyarray(py))
        }

        fn __repr__(&self) -> String {
            format!("ReliefProfiles({} latitudes, {} steps a turn, {} triangles a relief)", self.inner.latitudes().len(), self.inner.steps(), self.inner.elements())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::properties::Properties;
    use super::*;

    fn measured() -> bool {
        std::env::var("KALAST_MEASURE").is_ok()
    }

    fn material(albedo: Float, emissivity: Float) -> Properties {
        let mut p = Properties { albedo, emissivity, density: 1500.0, heat_capacity: 600.0, thermal_inertia: 200.0, ..Default::default() };
        p.compute_conductivity_diffusivity();
        p
    }

    /// Directions above the plane, spread by the golden angle, from `low` to `high` degrees of elevation.
    fn directions(count: usize, low: f64, high: f64) -> Vec<[f64; 3]> {
        (0..count)
            .map(|k| {
                let el = (low + (high - low) * (k as f64 + 0.5) / count as f64).to_radians();
                let az = 2.399_963_229_728_653 * k as f64;
                [el.cos() * az.cos(), el.cos() * az.sin(), el.sin()]
            })
            .collect()
    }

    #[test]
    fn the_relief_is_senshus_lattice() {
        let r = Relief::senshu(Senshu::default(), true, 1, 64).unwrap();
        assert_eq!((r.len(), r.side(), r.spacing()), (2048, 32, 1.0));
        let bare = Relief::senshu(Senshu::default(), false, 1, 64).unwrap();
        assert_eq!((bare.len(), bare.side()), (2048, 33));
        let coarser = Relief::senshu(Senshu { divisions: 1, ..Default::default() }, true, 1, 64).unwrap();
        assert_eq!((coarser.len(), coarser.spacing()), (512, 2.0));
        let flat = Relief::senshu(Senshu { sigma: 0.0, ..Default::default() }, true, 1, 64).unwrap();
        assert_eq!(flat.rms_slope(), 0.0);
        assert_eq!(r.heights(), Relief::senshu(Senshu::default(), true, 1, 64).unwrap().heights(), "a seed makes one relief");
        assert_ne!(r.heights(), Relief::senshu(Senshu { seed: 1, ..Default::default() }, true, 1, 64).unwrap().heights());
        // The triangles' shadows on the plane tile the patch, and every normal points up.
        let plane: f64 = r.triangles().iter().map(|t| t.area * t.normal[2]).sum();
        assert!((plane - 32.0 * 32.0 * SQRT3_2).abs() < 1e-9 * plane, "{plane}");
        assert!(r.triangles().iter().all(|t| t.normal[2] > 0.0));
        // More roughness, more slope.
        let rougher = Relief::senshu(Senshu { sigma: 0.5, ..Default::default() }, true, 1, 64).unwrap();
        assert!(rougher.rms_slope() > r.rms_slope() && r.rms_slope() > 0.0);
        assert!(Relief::senshu(Senshu { level: 6, ..Default::default() }, true, 1, 64).is_err());
        assert!(Relief::senshu(Senshu { divisions: 3, level: 2, ..Default::default() }, true, 1, 64).is_err());
        assert!(Relief::senshu(Senshu::default(), true, 3, 64).is_err());
    }

    #[test]
    fn the_horizons_table_is_the_rays_marched() {
        // Between two azimuths of the table the horizon is read on a straight line: a point whose horizon is
        // within that reading's error of the Sun's height can come out either side. Finer azimuths, fewer.
        let mut shares = Vec::new();
        for azimuths in [180, 720, 2880] {
            let r = Relief::senshu(Senshu::default(), true, 4, azimuths).unwrap();
            let (mut differ, mut total) = (0usize, 0usize);
            let mut out = vec![0.0; r.len()];
            for d in directions(24, 5.0, 85.0) {
                let exact = r.lit_exact(d);
                r.lit_into(d, &mut out);
                differ += exact.iter().zip(&out).filter(|(a, b)| (*a - *b).abs() > 1e-12).count();
                total += exact.len();
            }
            shares.push(differ as f64 / total as f64);
        }
        if measured() {
            println!("triangles read otherwise from the table than by the rays: {shares:?} at 180, 720, 2880 azimuths");
        }
        assert!(shares[1] < 0.01 && shares[2] < shares[0], "{shares:?}");
    }

    #[test]
    fn a_flat_relief_is_a_flat_facet() {
        let mut r = Relief::senshu(Senshu { sigma: 0.0, ..Default::default() }, true, 4, 180).unwrap();
        r.compute_views(ViewMethod::Rays { rays: 64 }).unwrap();
        let v = r.views().unwrap();
        assert!(v.is_empty() && v.sky.iter().all(|&s| s == 1.0));
        let c = ReliefColumns::new(&[[0.0, 0.0, 1.0]], Arc::new(r), 1.0, Physics::KALAST).unwrap();
        let prop = material(0.1, 0.9);
        let sun = [0.5, 0.2, 0.84];
        let mu = sun[2] / dot(sun, sun).sqrt();
        let t = vec![250.0 as Float; c.columns()];
        let mut q = vec![0.0 as Float; c.columns()];
        c.absorbed(sun, 1000.0, None, ArrayView1::from(&t), Thermal::Body(&prop), None, &mut q).unwrap();
        let want = (1.0 - 0.1) * 1000.0 * mu;
        assert!(q.iter().all(|&v| (v as f64 - want).abs() < 1e-4 * want), "{} for {want}", q[0]);
        let mut seen = vec![0.0 as Float; 1];
        let observer = [-0.3, 0.1, 0.95];
        let mu_e = observer[2] / dot(observer, observer).sqrt();
        c.radiance(observer, ArrayView1::from(&[250.0 as Float][..]), ArrayView1::from(&t), Thermal::Body(&prop), Emission::Wavelength(10e-6), &mut seen).unwrap();
        let want = 0.9 * planck(250.0, 10e-6) * mu_e;
        assert!((seen[0] as f64 - want).abs() < 1e-5 * want, "{} for {want}", seen[0]);
    }

    #[test]
    fn the_view_factors_are_reciprocal_and_close() {
        let mut r = Relief::senshu(Senshu::default(), true, 4, 180).unwrap();
        r.compute_views(ViewMethod::Rays { rays: 1024 }).unwrap();
        let v = r.views().unwrap();
        let area: Vec<f64> = r.triangles().iter().map(|t| t.area).collect();
        let mut kept = std::collections::HashMap::new();
        for k in 0..r.len() {
            let row: f64 = v.factor[v.start[k]..v.start[k + 1]].iter().sum();
            assert!((row + v.sky[k] - 1.0).abs() < 1e-12 || (row > 1.0 && v.sky[k] == 0.0), "triangle {k}: {row} + {}", v.sky[k]);
            for p in v.start[k]..v.start[k + 1] {
                kept.insert((k, v.index[p] as usize), v.factor[p]);
            }
        }
        for (&(k, j), &f) in &kept {
            let back = kept.get(&(j, k)).copied().unwrap_or(0.0);
            assert!((area[k] * f - area[j] * back).abs() <= 1e-12 * area[k] * f.max(1e-300), "{k} -> {j}: {f} and back {back}");
        }
        let mean_sky = v.sky.iter().sum::<f64>() / v.sky.len() as f64;
        if measured() {
            println!("sigma 0.4: the triangles see {:.3} of their sky on the mean, {} factors kept", mean_sky, v.len());
        }
        assert!(mean_sky > 0.5 && mean_sky < 0.99, "{mean_sky}");
    }

    #[test]
    fn the_disc_factor_is_the_point_formula_far_off() {
        let mut r = Relief::senshu(Senshu::default(), true, 1, 180).unwrap();
        r.compute_views(ViewMethod::Disc).unwrap();
        let v = r.views().unwrap();
        let t = r.triangles();
        let mut checked = 0;
        for k in 0..r.len() {
            for p in v.start[k]..v.start[k + 1] {
                let j = v.index[p] as usize;
                let mut d = sub(t[j].centroid, t[k].centroid);
                let (u, w) = r.lattice(d[0], d[1]);
                let (cu, cw) = ((u / 32.0).round(), (w / 32.0).round());
                d[0] -= cu * 32.0 + 0.5 * cw * 32.0;
                d[1] -= cw * SQRT3_2 * 32.0;
                let d2 = dot(d, d);
                if d2 < 64.0 {
                    continue;
                }
                let point = dot(t[k].normal, d) * -dot(t[j].normal, d) / d2 * t[j].area / (PI * d2);
                assert!((v.factor[p] - point).abs() < 0.01 * point, "{} for {point}", v.factor[p]);
                checked += 1;
            }
        }
        assert!(checked > 100, "{checked} pairs far apart");
    }

    /// `(J_V, J_IR)`: the radiosities of facet 0's relief for its triangles at `t`, as `absorbed` solves them.
    fn radiosities(c: &ReliefColumns, sun: [f64; 3], flux: f64, a0: f64, e: f64, t: &[f64]) -> (Vec<f64>, Vec<f64>) {
        let r = c.relief();
        let v = r.views().unwrap();
        let n = r.len();
        let mut lit = vec![0.0; n];
        r.lit_into(sun, &mut lit);
        let first: Vec<f64> = (0..n).map(|k| a0 * flux * lit[k] * dot(r.triangles()[k].normal, sun).max(0.0)).collect();
        let (mut jv, mut jir) = (Vec::new(), Vec::new());
        radiosity(v, &first, a0, &mut jv);
        let emitted: Vec<f64> = t.iter().map(|&t| e * STEFAN_BOLTZMANN as f64 * t.powi(4)).collect();
        radiosity(v, &emitted, 1.0 - e, &mut jir);
        (jv, jir)
    }

    #[test]
    fn at_equilibrium_the_relief_sends_out_the_sunlight_it_takes() {
        // Without conduction the relief sends back to the sky, scattered and emitted, what the Sun gives it.
        let mut r = Relief::senshu(Senshu::default(), true, 4, 720).unwrap();
        r.compute_views(ViewMethod::Rays { rays: 1024 }).unwrap();
        let c = ReliefColumns::new(&[[0.0, 0.0, 1.0]], Arc::new(r), 1.0, Physics::KALAST).unwrap();
        let (a0, e) = (0.1, 0.9);
        let prop = material(a0 as Float, e as Float);
        let sun = [0.5, 0.0, 0.75f64.sqrt()];
        let (mut flat, mut t) = (vec![0.0 as Float; 1], vec![0.0 as Float; c.columns()]);
        c.equilibrium(sun, 1000.0, None, Thermal::Body(&prop), None, &mut flat, &mut t).unwrap();
        let t: Vec<f64> = t.iter().map(|&v| v as f64).collect();
        // The Sun in the facet's frame, the relief's.
        let sun = c.local(0, sun);
        let r = c.relief();
        let v = r.views().unwrap();
        let mut lit = vec![0.0; r.len()];
        r.lit_into(sun, &mut lit);
        let (jv, jir) = radiosities(&c, sun, 1000.0, a0, e, &t);
        let (mut came, mut left) = (0.0, 0.0);
        for (k, tri) in r.triangles().iter().enumerate() {
            came += tri.area * 1000.0 * lit[k] * dot(tri.normal, sun).max(0.0);
            left += tri.area * v.sky[k] * (jv[k] + jir[k]);
        }
        let plane: f64 = r.triangles().iter().map(|t| t.area * t.normal[2]).sum();
        let crossing = 1000.0 * sun[2] * plane;
        if measured() {
            println!("out / in = {:.6}; the sunlight the triangles take over what crosses the plane: {:.4}", left / came, came / crossing);
        }
        assert!((left / came - 1.0).abs() < 1e-5, "out / in = {}", left / came);
        assert!((came / crossing - 1.0).abs() < 0.02, "{}", came / crossing);
    }

    #[test]
    fn senshus_physics_is_one_bounce_and_no_scattering() {
        let mut r = Relief::senshu(Senshu::default(), true, 1, 180).unwrap();
        r.compute_views(ViewMethod::Disc).unwrap();
        let c = ReliefColumns::new(&[[0.0, 0.0, 1.0]], Arc::new(r), 1.0, Physics::SENSHU).unwrap();
        let mut prop = material(0.06, 0.9);
        prop.laws.lommel_seeliger = true;
        let sun = [0.3, 0.4, 0.866];
        let s = c.local(0, unit(sun).unwrap());
        let t: Vec<Float> = (0..c.columns()).map(|k| 200.0 + (k % 37) as Float * 3.0).collect();
        let mut q = vec![0.0 as Float; c.columns()];
        c.absorbed(sun, 900.0, None, ArrayView1::from(&t), Thermal::Body(&prop), None, &mut q).unwrap();
        let r = c.relief();
        let v = r.views().unwrap();
        let mut lit = vec![0.0; r.len()];
        r.lit_into(s, &mut lit);
        let emitted: Vec<f64> = t.iter().map(|&t| 0.9 * STEFAN_BOLTZMANN as f64 * (t as f64).powi(4)).collect();
        let mut back = vec![0.0; r.len()];
        v.apply(&emitted, &mut back);
        for (k, tri) in r.triangles().iter().enumerate() {
            let mu = dot(tri.normal, s).max(0.0);
            let a = prop.laws.albedo_at(0.06, mu as Float) as f64;
            let want = (1.0 - a) * 900.0 * lit[k] * mu + 0.9 * back[k];
            assert!((q[k] as f64 - want).abs() < 1e-4 * want.max(1.0), "triangle {k}: {} for {want}", q[k]);
        }
    }

    #[test]
    fn the_facets_on_threads_are_each_facet_alone() {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
        let mut r = Relief::senshu(Senshu { divisions: 1, ..Default::default() }, true, 4, 180).unwrap();
        r.compute_views(ViewMethod::Rays { rays: 256 }).unwrap();
        let r = Arc::new(r);
        let normals: Vec<[f64; 3]> = directions(40, -60.0, 85.0);
        let c = ReliefColumns::new(&normals, r.clone(), 0.8, Physics::KALAST).unwrap();
        let n = c.elements();
        let prop = material(0.1, 0.9);
        let t: Vec<Float> = (0..c.columns()).map(|k| 150.0 + 200.0 * ((k * 37 % 101) as Float / 101.0)).collect();
        let surface: Vec<Float> = (0..c.facets()).map(|f| 180.0 + 150.0 * ((f * 13 % 31) as Float / 31.0)).collect();
        let (sun, observer) = ([0.3, -0.5, 0.81], [-0.2, 0.4, 0.89]);
        let (mut q, mut seen) = (vec![0.0 as Float; c.columns()], vec![0.0 as Float; c.facets()]);
        pool.install(|| {
            c.absorbed(sun, 1300.0, None, ArrayView1::from(&t), Thermal::Body(&prop), None, &mut q).unwrap();
            c.radiance(observer, ArrayView1::from(&surface), ArrayView1::from(&t), Thermal::Body(&prop), Emission::Wavelength(10e-6), &mut seen).unwrap();
        });
        for f in 0..c.facets() {
            let one = ReliefColumns::new(&normals[f..f + 1], r.clone(), 0.8, Physics::KALAST).unwrap();
            let (mut a, mut b) = (vec![0.0 as Float; n], vec![0.0 as Float; 1]);
            one.absorbed(sun, 1300.0, None, ArrayView1::from(&t[f * n..(f + 1) * n]), Thermal::Body(&prop), None, &mut a).unwrap();
            one.radiance(observer, ArrayView1::from(&surface[f..f + 1]), ArrayView1::from(&t[f * n..(f + 1) * n]), Thermal::Body(&prop), Emission::Wavelength(10e-6), &mut b)
                .unwrap();
            assert!(a.iter().zip(&q[f * n..(f + 1) * n]).all(|(x, y)| x.to_bits() == y.to_bits()), "facet {f}");
            assert_eq!(b[0].to_bits(), seen[f].to_bits(), "facet {f}");
        }
    }

    #[test]
    fn a_facet_by_its_normal_takes_its_latitudes_profile() {
        let mut r = Relief::senshu(Senshu { divisions: 1, ..Default::default() }, true, 1, 180).unwrap();
        r.compute_views(ViewMethod::Rays { rays: 64 }).unwrap();
        let r = Arc::new(r);
        let steps = 48;
        // The Sun over the equator, the body turning one way: its hour angle falls a step at a time.
        let suns: Vec<[f64; 3]> = (0..steps).map(|m| {
            let h = -2.0 * PI * m as f64 / steps as f64;
            [h.cos(), h.sin(), 0.0]
        }).collect();
        let prop = material(0.1, 0.9);
        let mut stepper = super::super::stepper::Stepper::new(super::super::stepper::Scheme::CrankNicolson);
        let lats = [-0.5, 0.0, 0.5];
        let p = ReliefProfiles::run(r, Physics::KALAST, &lats, &prop, &suns, 1000.0, 6.0 * 3600.0, 2, 12, 0.005, &mut stepper, 200.0).unwrap();
        // A facet on the equator, 5 steps of longitude east, at step 20: the reference at step 15... by the hour.
        let lambda = 2.0 * PI * 5.0 / steps as f64;
        let normal = [lambda.cos(), lambda.sin(), 0.0];
        let observer = [0.6, 0.2, 0.77];
        let got = p.radiance(&[normal], suns[20], &[observer], Emission::Wavelength(10e-6)).unwrap()[0] as f64;
        let (c, s) = (lambda.cos(), lambda.sin());
        let turned = unit([c * observer[0] + s * observer[1], -s * observer[0] + c * observer[1], observer[2]]).unwrap();
        let fr = p.columns.frames()[1];
        let local = [dot(fr[0], turned), dot(fr[1], turned), dot(fr[2], turned)];
        // Its hour from its own meridian is the reference's at step 25.
        let want = p.shown_at(1, 25, local, &Emission::Wavelength(10e-6));
        assert!((got - want).abs() <= 1e-6 * want.abs(), "{got} for {want}");
        assert!(want > 0.0);
    }

    #[test]
    fn the_horizons_table_read_once_for_a_direction_is_each_points_reading() {
        let r = Relief::senshu(Senshu { divisions: 1, ..Default::default() }, true, 4, 180).unwrap();
        let mut ways = directions(200, -20.0, 89.9);
        ways.extend([[0.0, 0.0, 1.0], [1e-13, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 1e-9], [0.6, 0.0, 0.8], [-0.6, 0.0, 0.8]]);
        let s = r.samples();
        let mut got = vec![0.0; r.len()];
        for d in ways {
            r.lit_into(d, &mut got);
            for (k, g) in got.iter().enumerate() {
                let want = if dot(r.triangles()[k].normal, d) > 0.0 { (k * s..(k + 1) * s).filter(|&q| r.above(q, d)).count() as f64 / s as f64 } else { 0.0 };
                assert_eq!(g.to_bits(), want.to_bits(), "triangle {k} toward {d:?}");
            }
        }
    }

    /// `ReliefProfiles::radiance` as it was written first: each facet alone, its four readings made for it.
    fn each_facet_alone(p: &ReliefProfiles, normals: &[[f64; 3]], sun: [f64; 3], observers: &[[f64; 3]], emission: &Emission<'_>) -> Vec<Float> {
        let sun = unit(sun).unwrap();
        let steps = p.steps();
        let lats = p.latitudes();
        normals
            .iter()
            .enumerate()
            .map(|(f, normal)| {
                let Some(nrm) = unit(*normal) else { return 0.0 };
                let beta = nrm[2].clamp(-1.0, 1.0).asin();
                let lambda = nrm[1].atan2(nrm[0]);
                let h = sun[1].atan2(sun[0]) - lambda;
                let x = ((h - p.hour0) / p.dhour).rem_euclid(steps as f64);
                let m0 = (x.floor() as usize).min(steps - 1);
                let (m1, tm) = ((m0 + 1) % steps, x - m0 as f64);
                let observer = unit(if observers.len() == 1 { observers[0] } else { observers[f] }).unwrap();
                let (c, s) = (lambda.cos(), lambda.sin());
                let o = [c * observer[0] + s * observer[1], -s * observer[0] + c * observer[1], observer[2]];
                let (l0, l1, tl) = match lats.iter().position(|&b| b >= beta) {
                    Some(0) => (0, 0, 0.0),
                    None => (lats.len() - 1, lats.len() - 1, 0.0),
                    Some(i) => (i - 1, i, (beta - lats[i - 1]) / (lats[i] - lats[i - 1])),
                };
                let at = |l: usize, m: usize| {
                    let fr = &p.columns.frames()[l];
                    p.shown_at(l, m, [dot(fr[0], o), dot(fr[1], o), dot(fr[2], o)], emission)
                };
                let row = |l: usize| (1.0 - tm) * at(l, m0) + tm * at(l, m1);
                (if l0 == l1 { row(l0) } else { (1.0 - tl) * row(l0) + tl * row(l1) }) as Float
            })
            .collect()
    }

    #[test]
    fn the_radiances_made_once_are_each_facets_own() {
        for physics in [Physics::KALAST, Physics::SENSHU] {
            let mut r = Relief::senshu(Senshu { divisions: 1, ..Default::default() }, true, 4, 180).unwrap();
            r.compute_views(ViewMethod::Rays { rays: 64 }).unwrap();
            let steps = 48;
            let suns: Vec<[f64; 3]> = (0..steps)
                .map(|m| {
                    let h = -2.0 * PI * m as f64 / steps as f64;
                    [0.97 * h.cos(), 0.97 * h.sin(), -0.2431]
                })
                .collect();
            let prop = material(0.1, 0.9);
            let mut stepper = super::super::stepper::Stepper::new(super::super::stepper::Scheme::CrankNicolson);
            let lats = [-1.2, -0.5, 0.0, 0.5, 1.2];
            let p = ReliefProfiles::run(Arc::new(r), physics, &lats, &prop, &suns, 1000.0, 6.0 * 3600.0, 2, 12, 0.005, &mut stepper, 200.0).unwrap();
            // Facets all round the body, the poles and beyond the latitudes run among them; one that has no normal.
            let mut normals = directions(300, -89.0, 89.0);
            normals.extend([[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]);
            let near: Vec<[f64; 3]> = normals.iter().enumerate().map(|(f, n)| [2.0 + n[0] + 0.01 * f as f64, -1.0 + n[1], 0.7 + n[2]]).collect();
            let band = super::super::radiance::Band::new(&[8e-6, 10e-6, 12e-6], &[0.5, 1.0, 0.5], 0.9, 30.0, 500.0, 2000).unwrap();
            let asked: [(Emission<'_>, [f64; 3], &[[f64; 3]]); 6] = [
                (Emission::Wavelength(10e-6), suns[7], &[[0.6, 0.2, 0.77]]),
                (Emission::Wavelength(10e-6), [0.3, -0.9, 0.1], &near),
                (Emission::Band(&band), suns[30], &near),
                (Emission::Band(&band), [-0.5, 0.5, 0.2], &[[-0.1, -0.7, 0.3]]),
                (Emission::Total, suns[3], &near),
                (Emission::Wavelength(10e-6), suns[7], &[[0.6, 0.2, 0.77]]),
            ];
            for (emission, sun, observers) in asked {
                let got = p.radiance(&normals, sun, observers, emission).unwrap();
                let want = each_facet_alone(&p, &normals, sun, observers, &emission);
                assert!(got.iter().any(|v| *v > 0.0));
                for (f, (g, w)) in got.iter().zip(&want).enumerate() {
                    assert_eq!(g.to_bits(), w.to_bits(), "facet {f}: {g} for {w}");
                }
            }
        }
    }
}
