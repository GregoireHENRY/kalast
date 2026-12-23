//! What surfaces send to one another: scattered sunlight and thermal radiation, with their reflections.
//!
//! A facet in a concavity, or facing another body, receives beside the direct sunlight what the facets it sees
//! scatter and emit. With `F_ij` the view factor from facet `i` to facet `j` (the share of what leaves `i` that
//! reaches `j`; reciprocity makes it also the weight of `j` in what `i` receives), and grey surfaces that scatter
//! and emit without a preferred direction, the radiation leaving each facet, its radiosity, obeys
//!
//! ```text
//! visible:  J_i = A_i (S_i + sum_j F_ij J_j)                       S the sunlight falling on it (W/m2)
//! thermal:  J_i = e_i sigma T_i^4 + (1 - e_i) sum_j F_ij J_j       1 - e what it reflects, by Kirchhoff's law
//! ```
//!
//! Where the albedo grows with the Sun's angle of incidence (`Laws::albedo_at`), the direct sunlight is scattered
//! by the albedo at that angle, `A_i(i) S_i` in place of `A_i S_i` (`absorbed_with`): the share of it the facet
//! does not absorb. What arrives from the other facets comes from every side, and keeps the albedo `A_i`.
//!
//! and the facet absorbs `(1 - A_i) sum_j F_ij J_j` of the first and `e_i sum_j F_ij J_j` of the second. These are
//! the equations of Lagerros (1998, his 3 to 6) and of Rozitis & Green (2011, their 18 to 20) on the facets of a
//! mesh. The sums are taken over every facet of every body, so that what one body scatters to the other and back
//! is in them: the cross-body terms need no treatment of their own.
//!
//! The radiosity is found by substituting it into itself (`J = source`, then `J = source + r F J`, ...), each pass
//! one more reflection. The series converges by `r` times the largest row sum each time: at once on a convex body,
//! in a few passes in a crater, never for a closed cavity that absorbs nothing.
//!
//! The view factors are kept sparse: for two bodies of 10,000 facets, 0.3 % of the pairs see each other.

use anyhow::{Result, bail};
use ndarray::ArrayView2;

use super::view_factor::{self, Triangle};
use crate::Float;
use crate::util::STEFAN_BOLTZMANN;

/// View factors between facets, the rows the facets that receive, kept as compressed sparse rows.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewFactors {
    columns: usize,
    start: Vec<usize>,
    column: Vec<u32>,
    value: Vec<Float>,
}

impl ViewFactors {
    /// From compressed sparse rows: row `i` holds `value[start[i]..start[i + 1]]` in the columns
    /// `column[start[i]..start[i + 1]]`.
    pub fn from_csr(columns: usize, start: Vec<usize>, column: Vec<u32>, value: Vec<Float>) -> Result<Self> {
        if start.is_empty() || start[0] != 0 || *start.last().unwrap() != value.len() || column.len() != value.len() {
            bail!(
                "compressed sparse rows: {} row starts (the first 0, the last {}) for {} columns and {} values",
                start.len(),
                start.last().copied().unwrap_or(0),
                column.len(),
                value.len()
            );
        }
        if start.windows(2).any(|w| w[1] < w[0]) {
            bail!("compressed sparse rows: the row starts go down");
        }
        if let Some(c) = column.iter().find(|&&c| c as usize >= columns) {
            bail!("a view factor in column {c} of {columns}");
        }
        if let Some(v) = value.iter().find(|v| !(v.is_finite() && **v >= 0.0)) {
            bail!("a view factor of {v}: they are shares, zero or more");
        }
        Ok(Self { columns, start, column, value })
    }

    /// From a full matrix, leaving out what is at or under `threshold`.
    pub fn from_dense(matrix: ArrayView2<Float>, threshold: Float) -> Result<Self> {
        let (mut start, mut column, mut value) = (vec![0], Vec::new(), Vec::new());
        for row in matrix.rows() {
            for (j, &v) in row.iter().enumerate() {
                if v > threshold {
                    column.push(j as u32);
                    value.push(v);
                }
            }
            start.push(value.len());
        }
        Self::from_csr(matrix.ncols(), start, column, value)
    }

    /// Between every pair of triangles, exactly, with nothing looked for between them: right for surfaces that
    /// all see each other (the inside of a convex cavity), and the reference a hemicube is checked against.
    pub fn exact(triangles: &[Triangle]) -> Self {
        let (mut start, mut column, mut value) = (vec![0], Vec::new(), Vec::new());
        for (i, a) in triangles.iter().enumerate() {
            for (j, b) in triangles.iter().enumerate() {
                let f = if i == j { 0.0 } else { view_factor::exact(a, b) };
                if f > 0.0 {
                    column.push(j as u32);
                    value.push(f);
                }
            }
            start.push(value.len());
        }
        Self { columns: triangles.len(), start, column, value }
    }

    /// Between every pair of triangles that see each other, with what stands between them: the exact factor
    /// times the share of the rays between `points` points on each (1, 4 or 16, spread evenly) that no other
    /// triangle crosses, each ray weighed by the factor's integrand between its ends. A third facet of the body or of another body in the way counts, as it does for the GPU's
    /// hemicube; give every body's triangles in one frame. Factors at or under `threshold` are left out.
    ///
    /// The pairs are tested by the faces each turns to the other first, so a body that is convex everywhere costs
    /// little; then four rays between the middles of their quarters, and all of them only where those disagree,
    /// through a tree of the triangles' boxes (`rays::Bvh`), on every core. Something that hides less than about
    /// a quarter of a facet from all four is missed, as the GPU's shadows miss what their first rays do; with
    /// `probe` false all the rays are traced everywhere.
    pub fn visible(triangles: &[Triangle], points: usize, threshold: Float, probe: bool) -> Result<Self> {
        let level = match points {
            1 => 0,
            4 => 1,
            16 => 2,
            _ => bail!("{points} points a triangle for the rays between two: 1, 4 or 16"),
        };
        if !(threshold >= 0.0 && threshold.is_finite()) {
            bail!("a threshold of {threshold}: 0 or more");
        }
        let n = triangles.len();
        let wide: Vec<crate::rays::Triangle> = triangles.iter().map(|t| t.map(|p| [p.x as f64, p.y as f64, p.z as f64])).collect();
        let bvh = crate::rays::Bvh::new(&wide);
        let facets: Vec<Facet> = wide.iter().map(|t| Facet::of(t, level)).collect();
        // Each row's pairs with the facets after it: (j, F_ij, F_ji).
        let pairs = each(n, |i| {
            let a = &facets[i];
            let mut row = Vec::new();
            if !(a.area > 0.0) {
                return row;
            }
            for j in i + 1..n {
                let b = &facets[j];
                if !(b.area > 0.0) || !a.faces(b) || !b.faces(a) {
                    continue;
                }
                let f_ab = view_factor::exact(&triangles[i], &triangles[j]) as f64;
                let f_ba = f_ab * a.area / b.area;
                if f_ab.max(f_ba) <= threshold as f64 {
                    continue;
                }
                // The rays between points each in front of the other's plane (the factor counts only those
                // parts; a ray to a point behind would go through the facet's own side of the body), each weighed
                // by what the factor's integrand is between its two points, cos cos / r^2: the share seen then
                // comes to the factor's own as the points grow many.
                let (mut free, mut all) = (0.0f64, 0.0f64);
                let weight = |p: [f64; 3], q: [f64; 3]| {
                    let r = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
                    let d2 = r[0] * r[0] + r[1] * r[1] + r[2] * r[2];
                    let up = r[0] * a.normal[0] + r[1] * a.normal[1] + r[2] * a.normal[2];
                    let down = -(r[0] * b.normal[0] + r[1] * b.normal[1] + r[2] * b.normal[2]);
                    (up * down / (d2 * d2)).max(0.0)
                };
                // Four rays first, each between the middles of a quarter of each facet: where they all agree, the
                // pair sees each other wholly or not at all, as nearly every pair does, and the rest are not
                // traced. What hides less than about a quarter of a facet from the four is missed.
                let skip = [i as u32, j as u32];
                let want_probe = probe;
                let probe: Vec<bool> = if !want_probe { Vec::new() } else { a.probe.iter().zip(&b.probe).filter(|(p, q)| b.ahead(**p) && a.ahead(**q)).map(|(p, q)| bvh.blocked(*p, *q, skip, 1e-9)).collect() };
                let agreed = (want_probe && a.points.len() > 1 && probe.len() == a.probe.len()).then(|| probe.iter().all(|&h| h) || probe.iter().all(|&h| !h));
                if agreed == Some(true) {
                    all = 1.0;
                    free = (!probe[0]) as u8 as f64;
                } else {
                    for p in a.points.iter().filter(|p| b.ahead(**p)) {
                        for q in b.points.iter().filter(|q| a.ahead(**q)) {
                            let w = weight(*p, *q);
                            all += w;
                            if !bvh.blocked(*p, *q, skip, 1e-9) {
                                free += w;
                            }
                        }
                    }
                }
                if !(all > 0.0) {
                    // Each sees only a sliver of the other: one ray between the middles of the parts in front.
                    if let (Some(p), Some(q)) = (a.front_middle(b), b.front_middle(a)) {
                        all = 1.0;
                        free = (!bvh.blocked(p, q, [i as u32, j as u32], 1e-9)) as u8 as f64;
                    }
                }
                let seen = if all > 0.0 { free / all } else { 0.0 };
                if seen > 0.0 {
                    row.push((j as u32, (f_ab * seen) as Float, (f_ba * seen) as Float));
                }
            }
            row
        });
        // Rows from the pairs: row i holds its own (j > i) and those of the rows before it (j < i).
        let mut count = vec![0usize; n];
        for (i, row) in pairs.iter().enumerate() {
            for &(j, f_ij, f_ji) in row {
                count[i] += (f_ij > threshold) as usize;
                count[j as usize] += (f_ji > threshold) as usize;
            }
        }
        let mut start = vec![0usize; n + 1];
        for i in 0..n {
            start[i + 1] = start[i] + count[i];
        }
        let mut fill = start.clone();
        let (mut column, mut value) = (vec![0u32; start[n]], vec![0.0 as Float; start[n]]);
        for (i, row) in pairs.iter().enumerate() {
            for &(j, f_ij, f_ji) in row {
                if f_ij > threshold {
                    column[fill[i]] = j;
                    value[fill[i]] = f_ij;
                    fill[i] += 1;
                }
                if f_ji > threshold {
                    let k = j as usize;
                    column[fill[k]] = i as u32;
                    value[fill[k]] = f_ji;
                    fill[k] += 1;
                }
            }
        }
        // In each row the columns before it came first, in order, then its own: already sorted.
        Ok(Self { columns: n, start, column, value })
    }

    pub fn rows(&self) -> usize {
        self.start.len() - 1
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    pub fn nonzeros(&self) -> usize {
        self.value.len()
    }

    /// The row starts, the columns and the values.
    pub fn csr(&self) -> (&[usize], &[u32], &[Float]) {
        (&self.start, &self.column, &self.value)
    }

    /// The share of what each facet sends that reaches another facet; the rest goes to space.
    pub fn row_sums(&self) -> Vec<Float> {
        self.start.windows(2).map(|w| self.value[w[0]..w[1]].iter().map(|&v| v as f64).sum::<f64>() as Float).collect()
    }

    /// `sum_j F_ij x_j` for every row.
    pub fn dot(&self, x: &[Float]) -> Result<Vec<Float>> {
        if x.len() != self.columns {
            bail!("{} values for {} columns", x.len(), self.columns);
        }
        let wide: Vec<f64> = x.iter().map(|&v| v as f64).collect();
        Ok(self.product(&wide).into_iter().map(|v| v as Float).collect())
    }

    /// The columns `first..first + count`, numbered from 0: one body's block of a matrix over every body's facets.
    pub fn block(&self, first: usize, count: usize) -> Result<Self> {
        if first + count > self.columns {
            bail!("columns {first} to {} of {}", first + count, self.columns);
        }
        let (mut start, mut column, mut value) = (vec![0], Vec::new(), Vec::new());
        for w in self.start.windows(2) {
            for k in w[0]..w[1] {
                let c = self.column[k] as usize;
                if c >= first && c < first + count {
                    column.push((c - first) as u32);
                    value.push(self.value[k]);
                }
            }
            start.push(value.len());
        }
        Ok(Self { columns: count, start, column, value })
    }

    /// Side by side: the same rows, the columns of each in turn.
    pub fn hstack(parts: &[&Self]) -> Result<Self> {
        let Some(first) = parts.first() else {
            bail!("nothing to put side by side");
        };
        let rows = first.rows();
        if let Some(p) = parts.iter().find(|p| p.rows() != rows) {
            bail!("side by side, {} rows and {rows}", p.rows());
        }
        let columns: usize = parts.iter().map(|p| p.columns).sum();
        if columns > u32::MAX as usize {
            bail!("{columns} columns");
        }
        let nonzeros = parts.iter().map(|p| p.nonzeros()).sum();
        let (mut start, mut column, mut value) = (Vec::with_capacity(rows + 1), Vec::with_capacity(nonzeros), Vec::with_capacity(nonzeros));
        start.push(0);
        for r in 0..rows {
            let mut offset = 0u32;
            for p in parts {
                for k in p.start[r]..p.start[r + 1] {
                    column.push(p.column[k] + offset);
                    value.push(p.value[k]);
                }
                offset += p.columns as u32;
            }
            start.push(value.len());
        }
        Ok(Self { columns, start, column, value })
    }

    /// One under the other: the rows of each in turn, the same columns.
    pub fn vstack(parts: &[&Self]) -> Result<Self> {
        let Some(first) = parts.first() else {
            bail!("nothing to stack");
        };
        let columns = first.columns;
        if let Some(p) = parts.iter().find(|p| p.columns != columns) {
            bail!("stacked, {} columns and {columns}", p.columns);
        }
        let (mut start, mut column, mut value) = (vec![0], Vec::new(), Vec::new());
        for p in parts {
            let base = value.len();
            start.extend(p.start[1..].iter().map(|s| s + base));
            column.extend_from_slice(&p.column);
            value.extend_from_slice(&p.value);
        }
        Ok(Self { columns, start, column, value })
    }

    /// `sum_j F_ij x_j` for every row in double precision, `x` one value a column.
    pub(crate) fn product(&self, x: &[f64]) -> Vec<f64> {
        self.start
            .windows(2)
            .map(|w| (w[0]..w[1]).map(|k| self.value[k] as f64 * x[self.column[k] as usize]).sum())
            .collect()
    }
}

/// A triangle as `ViewFactors::visible` tests it: its plane, its area, its size, and the points its rays leave from.
struct Facet {
    corners: crate::rays::Triangle,
    centre: [f64; 3],
    normal: [f64; 3],
    area: f64,
    size: f64,
    points: Vec<[f64; 3]>,
    /// The middles of its four quarters, the rays tried first.
    probe: Vec<[f64; 3]>,
}

impl Facet {
    /// `level` times cut into four by its sides' middles, the centres of the pieces: 1, 4 or 16 points.
    fn of(t: &crate::rays::Triangle, level: u32) -> Self {
        let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let (e1, e2) = (sub(t[1], t[0]), sub(t[2], t[0]));
        let c = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
        let twice = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
        let normal = if twice > 0.0 { c.map(|v| v / twice) } else { [0.0; 3] };
        let quarters = |p: &crate::rays::Triangle| {
            let mid = |a: [f64; 3], b: [f64; 3]| [0, 1, 2].map(|i| 0.5 * (a[i] + b[i]));
            let (m01, m12, m20) = (mid(p[0], p[1]), mid(p[1], p[2]), mid(p[2], p[0]));
            [[p[0], m01, m20], [m01, p[1], m12], [m20, m12, p[2]], [m01, m12, m20]]
        };
        let mut pieces = vec![*t];
        for _ in 0..level {
            pieces = pieces
                .iter()
                .flat_map(|p| {
                    let mid = |a: [f64; 3], b: [f64; 3]| [0, 1, 2].map(|i| 0.5 * (a[i] + b[i]));
                    let (m01, m12, m20) = (mid(p[0], p[1]), mid(p[1], p[2]), mid(p[2], p[0]));
                    [[p[0], m01, m20], [m01, p[1], m12], [m20, m12, p[2]], [m01, m12, m20]]
                })
                .collect();
        }
        let centre_of = |p: &crate::rays::Triangle| [0, 1, 2].map(|i| (p[0][i] + p[1][i] + p[2][i]) / 3.0);
        let size = [sub(t[1], t[0]), sub(t[2], t[1]), sub(t[0], t[2])].iter().map(|e| (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt()).fold(0.0, f64::max);
        let probe = quarters(t).iter().map(centre_of).collect();
        Self { corners: *t, centre: centre_of(t), normal, area: 0.5 * twice, size, points: pieces.iter().map(centre_of).collect(), probe }
    }

    /// Whether the point is in front of this facet's plane.
    fn ahead(&self, p: [f64; 3]) -> bool {
        let d = [p[0] - self.centre[0], p[1] - self.centre[1], p[2] - self.centre[2]];
        d[0] * self.normal[0] + d[1] * self.normal[1] + d[2] * self.normal[2] > 1e-12 * self.size
    }

    /// The middle (the mean of its corners) of the part of this facet in front of `other`'s plane, if any.
    fn front_middle(&self, other: &Facet) -> Option<[f64; 3]> {
        let height = |p: [f64; 3]| (0..3).map(|i| (p[i] - other.centre[i]) * other.normal[i]).sum::<f64>();
        let mut kept: Vec<[f64; 3]> = Vec::with_capacity(4);
        for k in 0..3 {
            let (p, q) = (self.corners[k], self.corners[(k + 1) % 3]);
            let (hp, hq) = (height(p), height(q));
            if hp > 0.0 {
                kept.push(p);
            }
            if (hp > 0.0) != (hq > 0.0) {
                let t = hp / (hp - hq);
                kept.push([0, 1, 2].map(|i| p[i] + t * (q[i] - p[i])));
            }
        }
        (!kept.is_empty()).then(|| [0, 1, 2].map(|i| kept.iter().map(|p| p[i]).sum::<f64>() / kept.len() as f64))
    }

    /// Whether some corner of `other` is in front of this one's plane.
    fn faces(&self, other: &Facet) -> bool {
        let reach = 1e-12 * self.size.max(other.size);
        other.corners.iter().any(|p| {
            let d = [p[0] - self.centre[0], p[1] - self.centre[1], p[2] - self.centre[2]];
            d[0] * self.normal[0] + d[1] * self.normal[1] + d[2] * self.normal[2] > reach
        })
    }
}

/// `f` for each of `0..n`, on every core where there are threads to have.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn each<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync + Send) -> Vec<T> {
    use rayon::prelude::*;
    (0..n).into_par_iter().map(f).collect()
}

#[cfg(target_arch = "wasm32")]
pub(super) fn each<T>(n: usize, f: impl Fn(usize) -> T) -> Vec<T> {
    (0..n).map(f).collect()
}

/// How far the reflections are followed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounces {
    /// 1: what the other facets send directly. `n`: with `n - 1` reflections more. 0: until a pass changes no
    /// radiosity by more than `tolerance` times the largest source.
    pub most: usize,
    pub tolerance: Float,
}

impl Bounces {
    /// The passes after which a series that has not settled is given up.
    pub const LIMIT: usize = 10_000;
}

impl Default for Bounces {
    fn default() -> Self {
        Self { most: 0, tolerance: 1.0e-6 }
    }
}

/// What every facet absorbs from the others, in W/m2, and the passes each series took.
#[derive(Clone, Debug, PartialEq)]
pub struct Absorbed {
    /// Sunlight scattered by the other facets: `(1 - A_i) sum_j F_ij J_j`.
    pub scattered: Vec<Float>,
    /// Their thermal radiation: `e_i sum_j F_ij J_j`.
    pub thermal: Vec<Float>,
    pub scattered_bounces: usize,
    pub thermal_bounces: usize,
}

/// What every facet absorbs from the others.
///
/// `factors` has a row and a column for each facet of every body. `incident` is the sunlight falling on each facet
/// (W/m2, before its albedo, with the shadows in it); `temperature` each facet's surface temperature (K). Either
/// may be left out, and its part is then zero.
pub fn absorbed(
    factors: &ViewFactors,
    albedo: &[Float],
    emissivity: &[Float],
    incident: Option<&[Float]>,
    temperature: Option<&[Float]>,
    bounces: Bounces,
) -> Result<Absorbed> {
    absorbed_with(factors, albedo, emissivity, incident, None, temperature, bounces)
}

/// `absorbed`, with each facet's albedo for the direct sunlight given apart, `incident_albedo`: where the albedo
/// grows with the Sun's angle of incidence (`core::albedo_at`), a facet scatters `A(i)` of the sunlight falling on
/// it, which is what it does not absorb of it (`core::insolation`), and `albedo` of what the other facets send,
/// which comes from every side. So the sunlight a facet receives is absorbed or scattered, whatever the body's
/// shape. Left out, it is `albedo`.
pub fn absorbed_with(
    factors: &ViewFactors,
    albedo: &[Float],
    emissivity: &[Float],
    incident: Option<&[Float]>,
    incident_albedo: Option<&[Float]>,
    temperature: Option<&[Float]>,
    bounces: Bounces,
) -> Result<Absorbed> {
    let n = factors.rows();
    check(factors, albedo, emissivity, incident, temperature, bounces)?;
    check_incident_albedo(incident_albedo, n)?;

    let part = |source: Option<Vec<f64>>, reflects: Vec<f64>, absorbs: Vec<f64>, name: &str| -> Result<(Vec<Float>, usize)> {
        let Some(source) = source else { return Ok((vec![0.0; n], 0)) };
        let (radiosity, passes) = radiosity(factors, &source, &reflects, bounces, name)?;
        let arriving = factors.product(&radiosity);
        Ok((arriving.iter().zip(&absorbs).map(|(e, a)| (e * a) as Float).collect(), passes))
    };
    let wide = |v: &[Float]| v.iter().map(|&x| x as f64).collect::<Vec<f64>>();
    let (a, e) = (wide(albedo), wide(emissivity));
    let direct = incident_albedo.map(wide).unwrap_or_else(|| a.clone());
    let (scattered, scattered_bounces) = part(
        incident.map(|s| s.iter().zip(&direct).map(|(&s, a)| a * s as f64).collect()),
        a.clone(),
        a.iter().map(|a| 1.0 - a).collect(),
        "scattered sunlight",
    )?;
    let (thermal, thermal_bounces) = part(
        temperature.map(|t| t.iter().zip(&e).map(|(&t, e)| e * STEFAN_BOLTZMANN as f64 * (t as f64).powi(4)).collect()),
        e.iter().map(|e| 1.0 - e).collect(),
        e.clone(),
        "thermal radiation",
    )?;
    Ok(Absorbed { scattered, thermal, scattered_bounces, thermal_bounces })
}

/// What every facet sends out, in W/m2, and the passes each series took: its radiosities.
#[derive(Clone, Debug, PartialEq)]
pub struct Leaving {
    /// The sunlight it scatters, what falls on it directly and what the other facets send it: `J_i` in sunlight.
    pub scattered: Vec<Float>,
    /// Its thermal radiation, what it emits and what it reflects of the others': `J_i` in the thermal range.
    pub thermal: Vec<Float>,
    pub scattered_bounces: usize,
    pub thermal_bounces: usize,
}

/// What every facet sends out: the radiosities that `absorbed_with` solves for, with the same arguments. Their
/// momentum is what pushes a body (`forces::Recoil`). With no view factors to speak of (a convex body), they are
/// `A(i) S` and `e sigma T^4`.
pub fn leaving_with(
    factors: &ViewFactors,
    albedo: &[Float],
    emissivity: &[Float],
    incident: Option<&[Float]>,
    incident_albedo: Option<&[Float]>,
    temperature: Option<&[Float]>,
    bounces: Bounces,
) -> Result<Leaving> {
    let n = factors.rows();
    check(factors, albedo, emissivity, incident, temperature, bounces)?;
    check_incident_albedo(incident_albedo, n)?;

    let part = |source: Option<Vec<f64>>, reflects: &[f64], name: &str| -> Result<(Vec<Float>, usize)> {
        let Some(source) = source else { return Ok((vec![0.0; n], 0)) };
        let (radiosity, passes) = radiosity(factors, &source, reflects, bounces, name)?;
        Ok((radiosity.iter().map(|&j| j as Float).collect(), passes))
    };
    let wide = |v: &[Float]| v.iter().map(|&x| x as f64).collect::<Vec<f64>>();
    let (a, e) = (wide(albedo), wide(emissivity));
    let direct = incident_albedo.map(wide).unwrap_or_else(|| a.clone());
    let (scattered, scattered_bounces) =
        part(incident.map(|s| s.iter().zip(&direct).map(|(&s, a)| a * s as f64).collect()), &a, "scattered sunlight")?;
    let reflects: Vec<f64> = e.iter().map(|e| 1.0 - e).collect();
    let (thermal, thermal_bounces) = part(
        temperature.map(|t| t.iter().zip(&e).map(|(&t, e)| e * STEFAN_BOLTZMANN as f64 * (t as f64).powi(4)).collect()),
        &reflects,
        "thermal radiation",
    )?;
    Ok(Leaving { scattered, thermal, scattered_bounces, thermal_bounces })
}

/// An albedo for the direct sunlight: one a facet, from 0 to 1.
pub(super) fn check_incident_albedo(incident_albedo: Option<&[Float]>, n: usize) -> Result<()> {
    let Some(v) = incident_albedo else { return Ok(()) };
    if v.len() != n {
        bail!("{} albedos for the direct sunlight for {n} facets", v.len());
    }
    match v.iter().position(|x| !(0.0..=1.0).contains(x)) {
        Some(i) => bail!("facet {i}: an albedo for the direct sunlight of {}", v[i]),
        None => Ok(()),
    }
}

/// What `absorbed` refuses, on the CPU and on the GPU alike.
pub(super) fn check(
    factors: &ViewFactors,
    albedo: &[Float],
    emissivity: &[Float],
    incident: Option<&[Float]>,
    temperature: Option<&[Float]>,
    bounces: Bounces,
) -> Result<()> {
    let n = factors.rows();
    if factors.columns() != n {
        bail!("{n} rows of view factors for {} columns: the exchange takes a row and a column for every facet", factors.columns());
    }
    let share = |v: &[Float], name: &str| -> Result<()> {
        if v.len() != n {
            bail!("{} values of {name} for {n} facets", v.len());
        }
        match v.iter().position(|x| !(0.0..=1.0).contains(x)) {
            Some(i) => bail!("facet {i}: a {name} of {}", v[i]),
            None => Ok(()),
        }
    };
    share(albedo, "albedo")?;
    share(emissivity, "emissivity")?;
    if !(bounces.tolerance > 0.0 && bounces.tolerance.is_finite()) {
        bail!("a tolerance of {} on the radiosity", bounces.tolerance);
    }
    let given = |v: Option<&[Float]>, name: &str| -> Result<()> {
        let Some(v) = v else { return Ok(()) };
        if v.len() != n {
            bail!("{} values of {name} for {n} facets", v.len());
        }
        match v.iter().position(|x| !(x.is_finite() && *x >= 0.0)) {
            Some(i) => bail!("facet {i}: {name} of {}", v[i]),
            None => Ok(()),
        }
    };
    given(incident, "sunlight")?;
    given(temperature, "temperature")
}

/// `J = source + reflects F J`, by substitution, and the passes it took (1 for the source alone).
pub(super) fn radiosity(factors: &ViewFactors, source: &[f64], reflects: &[f64], bounces: Bounces, name: &str) -> Result<(Vec<f64>, usize)> {
    let scale = source.iter().fold(0.0_f64, |m, &s| m.max(s));
    let mut j = source.to_vec();
    let mut passes = 1;
    if scale == 0.0 {
        return Ok((j, passes));
    }
    let most = if bounces.most == 0 { Bounces::LIMIT } else { bounces.most };
    while passes < most {
        let arriving = factors.product(&j);
        let mut change = 0.0_f64;
        for i in 0..j.len() {
            let next = source[i] + reflects[i] * arriving[i];
            change = change.max((next - j[i]).abs());
            j[i] = next;
        }
        passes += 1;
        if change <= bounces.tolerance as f64 * scale {
            return Ok((j, passes));
        }
    }
    if bounces.most == 0 {
        bail!(
            "the {name} did not settle to {} of its largest source in {} reflections: a cavity that absorbs nothing?",
            bounces.tolerance,
            Bounces::LIMIT
        );
    }
    Ok((j, passes))
}

#[cfg(feature = "python")]
pub(crate) mod py {
    use numpy::{PyArray1, PyReadonlyArray2, PyReadonlyArray3, ToPyArray};
    use pyo3::prelude::*;

    use super::super::core::py::{per_facet, value_error};
    use super::Bounces;
    use crate::Float;

    /// View factors between facets, kept sparse: row `i`, column `j` is the
    /// share of what leaves facet `i` that reaches facet `j`.
    ///
    /// ```python
    /// from kalast.tpm import exchange
    /// vf = exchange.ViewFactors.from_csr(m.data, m.indices, m.indptr, m.shape[1])   # a scipy.sparse.csr_matrix
    /// vf = exchange.ViewFactors.from_dense(rows)                                     # what sim.hemicube() returns
    /// vf = exchange.ViewFactors.exact(triangles)                                     # (n, 3, 3): every pair, exactly
    /// ```
    ///
    /// `exact` looks for nothing between two triangles: it is for surfaces
    /// that all see each other, and the reference for a hemicube.
    #[pyclass(module = "kalast._rs.tpm.exchange")]
    pub struct ViewFactors {
        pub(crate) inner: super::ViewFactors,
    }

    #[pymethods]
    impl ViewFactors {
        #[staticmethod]
        fn from_csr(data: &Bound<'_, PyAny>, indices: &Bound<'_, PyAny>, indptr: &Bound<'_, PyAny>, columns: usize) -> PyResult<Self> {
            let whole = |v: &Bound<'_, PyAny>, name: &str| -> PyResult<Vec<usize>> {
                // NumPy's index arrays read directly; anything else through a list.
                if let Ok(a) = v.extract::<numpy::PyReadonlyArray1<'_, i32>>() {
                    if a.as_array().iter().all(|&i| i >= 0) {
                        return Ok(a.as_array().iter().map(|&i| i as usize).collect());
                    }
                }
                if let Ok(a) = v.extract::<numpy::PyReadonlyArray1<'_, i64>>() {
                    if a.as_array().iter().all(|&i| i >= 0) {
                        return Ok(a.as_array().iter().map(|&i| i as usize).collect());
                    }
                }
                if let Ok(a) = v.extract::<numpy::PyReadonlyArray1<'_, u32>>() {
                    return Ok(a.as_array().iter().map(|&i| i as usize).collect());
                }
                if let Ok(a) = v.extract::<numpy::PyReadonlyArray1<'_, u64>>() {
                    return Ok(a.as_array().iter().map(|&i| i as usize).collect());
                }
                v.call_method0("tolist")
                    .and_then(|l| l.extract::<Vec<usize>>())
                    .or_else(|_| v.extract::<Vec<usize>>())
                    .map_err(|_| pyo3::exceptions::PyTypeError::new_err(format!("{name} must be whole numbers, zero or more")))
            };
            let value = per_facet(data, "data")?.to_vec();
            let column: Vec<u32> = whole(indices, "indices")?.into_iter().map(|c| c.min(u32::MAX as usize) as u32).collect();
            let inner = super::ViewFactors::from_csr(columns, whole(indptr, "indptr")?, column, value).map_err(value_error)?;
            Ok(Self { inner })
        }

        #[staticmethod]
        #[pyo3(signature = (matrix, threshold=1.0e-7))]
        fn from_dense(matrix: &Bound<'_, PyAny>, threshold: Float) -> PyResult<Self> {
            if let Ok(m) = matrix.extract::<PyReadonlyArray2<'_, Float>>() {
                return Ok(Self { inner: super::ViewFactors::from_dense(m.as_array(), threshold).map_err(value_error)? });
            }
            // In another precision, or not an array: converted first.
            let np = matrix.py().import("numpy")?;
            let m = np.call_method1("ascontiguousarray", (matrix, numpy::dtype::<Float>(matrix.py())))?;
            let m = m.extract::<PyReadonlyArray2<'_, Float>>()?;
            Ok(Self { inner: super::ViewFactors::from_dense(m.as_array(), threshold).map_err(value_error)? })
        }

        /// Side by side: the same rows, the columns of each in turn.
        #[staticmethod]
        fn hstack(parts: Vec<PyRef<'_, ViewFactors>>) -> PyResult<Self> {
            let parts: Vec<&super::ViewFactors> = parts.iter().map(|p| &p.inner).collect();
            Ok(Self { inner: super::ViewFactors::hstack(&parts).map_err(value_error)? })
        }

        /// One under the other: the rows of each in turn, the same columns.
        #[staticmethod]
        fn vstack(parts: Vec<PyRef<'_, ViewFactors>>) -> PyResult<Self> {
            let parts: Vec<&super::ViewFactors> = parts.iter().map(|p| &p.inner).collect();
            Ok(Self { inner: super::ViewFactors::vstack(&parts).map_err(value_error)? })
        }

        /// The columns `first` to `first + count`, numbered from 0: one body's block of the factors over every
        /// body's facets.
        fn block(&self, first: usize, count: usize) -> PyResult<Self> {
            Ok(Self { inner: self.inner.block(first, count).map_err(value_error)? })
        }

        #[staticmethod]
        fn exact(triangles: PyReadonlyArray3<'_, Float>) -> PyResult<Self> {
            let t = triangles.as_array();
            if t.dim().1 != 3 || t.dim().2 != 3 {
                return Err(pyo3::exceptions::PyValueError::new_err(format!("triangles are an (n, 3, 3) array of vertices, got {:?}", t.dim())));
            }
            let corner = |i: usize, k: usize| crate::Vec3::new(t[[i, k, 0]], t[[i, k, 1]], t[[i, k, 2]]);
            let list: Vec<super::Triangle> = (0..t.dim().0).map(|i| [corner(i, 0), corner(i, 1), corner(i, 2)]).collect();
            Ok(Self { inner: super::ViewFactors::exact(&list) })
        }

        /// Between every pair of triangles that see each other, with what stands between them: the exact factor
        /// times the share of the rays between `points` points on each (1, 4 or 16) that no other triangle
        /// crosses. Give every body's triangles in one frame, `(n, 3, 3)`; factors at or under `threshold` are
        /// left out. With `probe`, four rays between the middles of the facets' quarters first, the rest only
        /// where they disagree: what hides less than about a quarter of a facet from all four is missed. The
        /// CPU's twin of the GPU's hemicube.
        #[staticmethod]
        #[pyo3(signature = (triangles, points=4, threshold=1.0e-7, probe=true))]
        fn visible(py: Python<'_>, triangles: PyReadonlyArray3<'_, Float>, points: usize, threshold: Float, probe: bool) -> PyResult<Self> {
            let t = triangles.as_array();
            if t.dim().1 != 3 || t.dim().2 != 3 {
                return Err(pyo3::exceptions::PyValueError::new_err(format!("triangles are an (n, 3, 3) array of vertices, got {:?}", t.dim())));
            }
            let corner = |i: usize, k: usize| crate::Vec3::new(t[[i, k, 0]], t[[i, k, 1]], t[[i, k, 2]]);
            let list: Vec<super::Triangle> = (0..t.dim().0).map(|i| [corner(i, 0), corner(i, 1), corner(i, 2)]).collect();
            let inner = py.detach(|| super::ViewFactors::visible(&list, points, threshold, probe)).map_err(value_error)?;
            Ok(Self { inner })
        }

        /// `(rows, columns)`.
        #[getter]
        fn shape(&self) -> (usize, usize) {
            (self.inner.rows(), self.inner.columns())
        }

        /// The view factors kept.
        #[getter]
        fn nnz(&self) -> usize {
            self.inner.nonzeros()
        }

        /// `(data, indices, indptr)`, as `scipy.sparse.csr_matrix` takes them.
        fn csr<'py>(&self, py: Python<'py>) -> (Bound<'py, PyArray1<Float>>, Bound<'py, PyArray1<u32>>, Bound<'py, PyArray1<u64>>) {
            let (start, column, value) = self.inner.csr();
            let start: Vec<u64> = start.iter().map(|&s| s as u64).collect();
            (value.to_pyarray(py), column.to_pyarray(py), start.to_pyarray(py))
        }

        /// The share of what each facet sends that reaches another facet.
        fn row_sums<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray1<Float>> {
            self.inner.row_sums().to_pyarray(py)
        }

        /// `sum_j F_ij x_j` for every row.
        fn dot<'py>(&self, py: Python<'py>, x: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyArray1<Float>>> {
            let x = per_facet(x, "x")?;
            Ok(self.inner.dot(x.as_slice().unwrap()).map_err(value_error)?.to_pyarray(py))
        }

        fn __repr__(&self) -> String {
            format!("ViewFactors({} x {}, {} kept)", self.inner.rows(), self.inner.columns(), self.inner.nonzeros())
        }
    }

    /// One value a facet from a number or from an array.
    pub(crate) fn spread(v: &Bound<'_, PyAny>, n: usize, name: &str) -> PyResult<Vec<Float>> {
        if let Ok(x) = v.extract::<Float>() {
            return Ok(vec![x; n]);
        }
        Ok(per_facet(v, name)?.to_vec())
    }

    /// What every facet absorbs from the others (W/m2): the sunlight they
    /// scatter and their thermal radiation, with the reflections.
    ///
    /// ```python
    /// scattered, thermal = exchange.absorbed(vf, albedo, emissivity, incident=sunlight, temperature=t[0])
    /// core.flux_bc(t, (1 - albedo) * sunlight + scattered + thermal, prop, dz)
    /// ```
    ///
    /// `vf` has a row and a column for each facet of every body, so that
    /// what two bodies send to each other and back is in it. `incident` is
    /// the sunlight falling on each facet (before its albedo, with the
    /// shadows in it), `temperature` each facet's surface temperature;
    /// either may be left out. `albedo` and `emissivity` are a number or one
    /// a facet.
    ///
    /// `bounces=1` keeps what the other facets send directly, `bounces=n`
    /// `n - 1` reflections more, and `bounces=0` follows them until a pass
    /// changes no radiosity by more than `tolerance` times the largest
    /// source.
    ///
    /// `incident_albedo`: each facet's albedo for the direct sunlight, where
    /// it is not `albedo`: with an albedo that grows with the Sun's angle of
    /// incidence (`albedo_incidence`), `core.albedo_at(cosi, prop)`. The
    /// facet then scatters to the others what `core.insolation` says it
    /// does not absorb, and the two add up to the sunlight it receives.
    ///
    /// `scattering`, an `exchange.Scattering`: the sunlight's first
    /// scattering by its law (Lommel–Seeliger's or Hapke's in place of
    /// Lambert's), `sun` then the direction of the Sun in the triangles'
    /// frame and `albedo` the law's albedo at normal incidence. The later
    /// scatterings are Lambertian, as without it.
    #[pyfunction]
    #[pyo3(signature = (factors, albedo, emissivity, incident=None, temperature=None, bounces=0, tolerance=1.0e-6, incident_albedo=None, scattering=None, sun=None))]
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub fn absorbed<'py>(
        py: Python<'py>,
        factors: PyRef<'py, ViewFactors>,
        albedo: &Bound<'py, PyAny>,
        emissivity: &Bound<'py, PyAny>,
        incident: Option<&Bound<'py, PyAny>>,
        temperature: Option<&Bound<'py, PyAny>>,
        bounces: usize,
        tolerance: Float,
        incident_albedo: Option<&Bound<'py, PyAny>>,
        scattering: Option<PyRef<'py, super::super::directional::py::Scattering>>,
        sun: Option<[f64; 3]>,
    ) -> PyResult<(Bound<'py, PyArray1<Float>>, Bound<'py, PyArray1<Float>>)> {
        let n = factors.inner.rows();
        let albedo = spread(albedo, n, "albedo")?;
        let emissivity = spread(emissivity, n, "emissivity")?;
        let incident = incident.map(|v| per_facet(v, "incident")).transpose()?;
        let incident_albedo = incident_albedo.map(|v| spread(v, n, "incident_albedo")).transpose()?;
        let temperature = temperature.map(|v| per_facet(v, "temperature")).transpose()?;
        let bounces = Bounces { most: bounces, tolerance };
        let got = match scattering {
            Some(sc) => {
                let Some(sun) = sun else {
                    return Err(pyo3::exceptions::PyValueError::new_err("a scattering law needs the direction of the Sun: sun=(x, y, z)"));
                };
                super::super::directional::absorbed(
                    &factors.inner,
                    &albedo,
                    &emissivity,
                    incident.as_ref().map(|v| v.as_slice().unwrap()),
                    incident_albedo.as_deref(),
                    temperature.as_ref().map(|v| v.as_slice().unwrap()),
                    glam::DVec3::from_array(sun),
                    &sc.inner,
                    bounces,
                )
            }
            None => super::absorbed_with(
                &factors.inner,
                &albedo,
                &emissivity,
                incident.as_ref().map(|v| v.as_slice().unwrap()),
                incident_albedo.as_deref(),
                temperature.as_ref().map(|v| v.as_slice().unwrap()),
                bounces,
            ),
        }
        .map_err(value_error)?;
        Ok((got.scattered.to_pyarray(py), got.thermal.to_pyarray(py)))
    }

    /// What every facet sends out, in W/m2: the sunlight it scatters and its
    /// thermal radiation, emitted and reflected (its radiosities), with the
    /// arguments of `absorbed`. These are what pushes the body:
    ///
    /// ```python
    /// scattered, thermal = exchange.leaving(vf, albedo, emissivity, incident=s, temperature=t)
    /// force, torque = recoil.apply(scattered + thermal)
    /// ```
    #[pyfunction]
    #[pyo3(signature = (factors, albedo, emissivity, incident=None, temperature=None, bounces=0, tolerance=1.0e-6, incident_albedo=None))]
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub fn leaving<'py>(
        py: Python<'py>,
        factors: PyRef<'py, ViewFactors>,
        albedo: &Bound<'py, PyAny>,
        emissivity: &Bound<'py, PyAny>,
        incident: Option<&Bound<'py, PyAny>>,
        temperature: Option<&Bound<'py, PyAny>>,
        bounces: usize,
        tolerance: Float,
        incident_albedo: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<(Bound<'py, PyArray1<Float>>, Bound<'py, PyArray1<Float>>)> {
        let n = factors.inner.rows();
        let albedo = spread(albedo, n, "albedo")?;
        let emissivity = spread(emissivity, n, "emissivity")?;
        let incident = incident.map(|v| per_facet(v, "incident")).transpose()?;
        let incident_albedo = incident_albedo.map(|v| spread(v, n, "incident_albedo")).transpose()?;
        let temperature = temperature.map(|v| per_facet(v, "temperature")).transpose()?;
        let got = super::leaving_with(
            &factors.inner,
            &albedo,
            &emissivity,
            incident.as_ref().map(|v| v.as_slice().unwrap()),
            incident_albedo.as_deref(),
            temperature.as_ref().map(|v| v.as_slice().unwrap()),
            Bounces { most: bounces, tolerance },
        )
        .map_err(value_error)?;
        Ok((got.scattered.to_pyarray(py), got.thermal.to_pyarray(py)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Vec3;

    fn measured() -> bool {
        std::env::var_os("KALAST_MEASURE").is_some()
    }

    /// A box looking inward, as twelve triangles, and their areas.
    fn closed_box() -> (Vec<Triangle>, Vec<f64>) {
        let (x, y, z) = (Vec3::X * 1.3, Vec3::Y * 0.8, Vec3::Z * 2.1);
        let o = Vec3::new(-0.4, 0.2, 0.1);
        let face = |origin: Vec3, e1: Vec3, e2: Vec3| [[origin, origin + e1, origin + e1 + e2], [origin, origin + e1 + e2, origin + e2]];
        let faces = [face(o, x, y), face(o + z, y, x), face(o, z, x), face(o + y, x, z), face(o, y, z), face(o + x, z, y)];
        let all: Vec<Triangle> = faces.iter().flatten().copied().collect();
        let area = all.iter().map(|t| 0.5 * (t[1] - t[0]).cross(t[2] - t[0]).length() as f64).collect();
        (all, area)
    }

    /// The twelve triangles of a box from `o` along `x`, `y` and `z`, facing in or out.
    fn a_box(o: Vec3, x: Vec3, y: Vec3, z: Vec3, inward: bool) -> Vec<Triangle> {
        let face = |origin: Vec3, e1: Vec3, e2: Vec3| {
            if inward {
                [[origin, origin + e1, origin + e1 + e2], [origin, origin + e1 + e2, origin + e2]]
            } else {
                [[origin, origin + e1 + e2, origin + e1], [origin, origin + e2, origin + e1 + e2]]
            }
        };
        let faces = [face(o, x, y), face(o + z, y, x), face(o, z, x), face(o + y, x, z), face(o, y, z), face(o + x, z, y)];
        faces.iter().flatten().copied().collect()
    }

    fn dense(vf: &ViewFactors) -> Vec<Vec<f64>> {
        let (start, column, value) = vf.csr();
        let mut m = vec![vec![0.0; vf.columns()]; vf.rows()];
        for i in 0..vf.rows() {
            for k in start[i]..start[i + 1] {
                m[i][column[k] as usize] = value[k] as f64;
            }
        }
        m
    }

    #[test]
    fn inside_a_closed_box_the_visible_factors_are_the_exact_ones() {
        // Nothing stands between two walls of a box seen from inside: the rays change nothing.
        let (tris, _) = closed_box();
        let exact = dense(&ViewFactors::exact(&tris));
        for points in [1, 4, 16] {
            let seen = ViewFactors::visible(&tris, points, 0.0, true).unwrap();
            let got = dense(&seen);
            let worst = (0..tris.len()).flat_map(|i| (0..tris.len()).map(move |j| (i, j))).map(|(i, j)| (got[i][j] - exact[i][j]).abs()).fold(0.0, f64::max);
            assert!(worst < 1e-6, "{points} points: {worst}");
            assert!(seen.row_sums().iter().all(|s| (*s as f64 - 1.0).abs() < 1e-5));
        }
    }

    #[test]
    fn a_body_in_the_way_hides_what_is_behind_it() {
        // A box inside a box, facing out: it hides parts of the outer walls from each other. Every facet still
        // sends all it radiates to some facet: exactly from the inner box, which nothing hides from the walls; to
        // the rays' sampling from the walls, partly hidden from each other.
        let outer = a_box(Vec3::ZERO, Vec3::X * 4.0, Vec3::Y * 4.0, Vec3::Z * 4.0, true);
        let inner = a_box(Vec3::splat(1.5), Vec3::X, Vec3::Y, Vec3::Z, false);
        let all: Vec<Triangle> = outer.iter().chain(&inner).copied().collect();
        let mut worst = Vec::new();
        for points in [1, 4, 16] {
            let vf = ViewFactors::visible(&all, points, 0.0, false).unwrap();
            let sums = vf.row_sums();
            let walls = sums[..12].iter().map(|s| (*s as f64 - 1.0).abs()).fold(0.0, f64::max);
            let body = sums[12..].iter().map(|s| (*s as f64 - 1.0).abs()).fold(0.0, f64::max);
            assert!(body < 1e-5, "{points} points: the inner box's rows {body} from 1");
            if measured() {
                println!("{points:2} points a triangle: the walls' rows within {walls:.4} of 1");
            }
            worst.push(walls);
        }
        assert!(worst[2] < 0.012 && worst[2] < worst[1] && worst[1] < worst[0], "{worst:?}");
        // With the four rays tried first, a facet this large against the box hidden in part by it is sometimes
        // taken as wholly seen: a few per cent here, where a facet is 8 m2 and the box 1 m wide.
        let probed = ViewFactors::visible(&all, 16, 0.0, true).unwrap().row_sums();
        let off = probed[..12].iter().map(|s| (*s as f64 - 1.0).abs()).fold(0.0, f64::max);
        if measured() {
            println!("16 points, the four rays tried first: the walls' rows within {off:.4} of 1");
        }
        assert!(off < 0.05, "{off}");
        // The floor sees less of the ceiling with the box between them, and that much more of the box.
        let alone = dense(&ViewFactors::visible(&outer, 16, 0.0, false).unwrap());
        let hidden = dense(&ViewFactors::visible(&all, 16, 0.0, false).unwrap());
        let (before, after) = (alone[0][2] + alone[0][3], hidden[0][2] + hidden[0][3]);
        if measured() {
            println!("the floor's first triangle sees {before:.4} of the ceiling alone, {after:.4} with the box between");
        }
        assert!(after < 0.95 * before, "{before} then {after}");
    }

    #[test]
    fn nothing_is_seen_through_a_wall() {
        // Two squares facing each other, a wider wall between them.
        let square = |z: f64, up: bool| {
            let (a, b, c, d) = (Vec3::new(0.0, 0.0, z as Float), Vec3::new(1.0, 0.0, z as Float), Vec3::new(1.0, 1.0, z as Float), Vec3::new(0.0, 1.0, z as Float));
            if up { vec![[a, b, c], [a, c, d]] } else { vec![[a, c, b], [a, d, c]] }
        };
        let wall = vec![
            [Vec3::new(-2.0, -2.0, 0.5), Vec3::new(3.0, -2.0, 0.5), Vec3::new(3.0, 3.0, 0.5)],
            [Vec3::new(-2.0, -2.0, 0.5), Vec3::new(3.0, 3.0, 0.5), Vec3::new(-2.0, 3.0, 0.5)],
        ];
        let open: Vec<Triangle> = square(0.0, true).into_iter().chain(square(1.0, false)).collect();
        let shut: Vec<Triangle> = open.iter().copied().chain(wall).collect();
        let seen = dense(&ViewFactors::visible(&open, 4, 0.0, true).unwrap());
        assert!(seen[0][2] + seen[0][3] > 0.1);
        let none = dense(&ViewFactors::visible(&shut, 4, 0.0, true).unwrap());
        for i in 0..2 {
            for j in 2..4 {
                assert_eq!(none[i][j], 0.0, "{i} sees {j} through the wall");
            }
        }
    }

    #[test]
    fn two_facets_have_their_closed_form() {
        // two facets that see each other and nothing else: a 2 by 2 system
        let (f12, f21) = (0.3, 0.12);
        let factors = ViewFactors::from_csr(2, vec![0, 1, 2], vec![1, 0], vec![f12, f21]).unwrap();
        let (albedo, emissivity) = ([0.4, 0.25], [0.9, 0.7]);
        let (sun, temperature) = ([1000.0, 0.0], [300.0, 250.0]);
        let got = absorbed(&factors, &albedo, &emissivity, Some(&sun), Some(&temperature), Bounces::default()).unwrap();

        let (a1, a2, s1) = (0.4_f64, 0.25_f64, 1000.0_f64);
        let (f12, f21) = (f12 as f64, f21 as f64);
        let j1 = a1 * s1 / (1.0 - a1 * a2 * f12 * f21);
        let j2 = a2 * f21 * j1;
        let scattered = [(1.0 - a1) * f12 * j2, (1.0 - a2) * f21 * j1];
        let (e1, e2) = (0.9_f64, 0.7_f64);
        let sigma = STEFAN_BOLTZMANN as f64;
        let (b1, b2) = (e1 * sigma * 300.0_f64.powi(4), e2 * sigma * 250.0_f64.powi(4));
        let (r1, r2) = (1.0 - e1, 1.0 - e2);
        // J1 = b1 + r1 f12 J2 and J2 = b2 + r2 f21 J1
        let t1 = (b1 + r1 * f12 * b2) / (1.0 - r1 * r2 * f12 * f21);
        let t2 = b2 + r2 * f21 * t1;
        let thermal = [e1 * f12 * t2, e2 * f21 * t1];
        for i in 0..2 {
            assert!((got.scattered[i] as f64 - scattered[i]).abs() < 1.0e-4 * (1.0 + scattered[i]), "{:?} against {scattered:?}", got.scattered);
            assert!((got.thermal[i] as f64 - thermal[i]).abs() < 1.0e-4 * thermal[i], "{:?} against {thermal:?}", got.thermal);
        }

        // one bounce is what the other sends directly
        let direct = absorbed(&factors, &albedo, &emissivity, Some(&sun), Some(&temperature), Bounces { most: 1, ..Default::default() }).unwrap();
        assert_eq!((direct.scattered_bounces, direct.thermal_bounces), (1, 1));
        assert_eq!(direct.scattered[0], 0.0);
        assert!((direct.scattered[1] as f64 - (1.0 - a2) * f21 * a1 * s1).abs() < 1.0e-3);
        assert!((direct.thermal[0] as f64 - e1 * f12 * b2).abs() < 1.0e-4 * b2);
        // and each bounce more brings the sum nearer
        let mut before = f64::INFINITY;
        for most in 1..6 {
            let part = absorbed(&factors, &albedo, &emissivity, Some(&sun), None, Bounces { most, ..Default::default() }).unwrap();
            let miss = (part.scattered[0] as f64 - scattered[0]).abs() + (part.scattered[1] as f64 - scattered[1]).abs();
            assert!(miss <= before + 1.0e-9, "{most} bounces: {miss} after {before}");
            before = miss;
        }
        if measured() {
            println!("two facets: scattered {:?} thermal {:?} in {} and {} passes", got.scattered, got.thermal, got.scattered_bounces, got.thermal_bounces);
        }
    }

    #[test]
    fn an_isothermal_closed_box_absorbs_what_it_emits() {
        // inside a closed cavity at one temperature the radiation is the black body's, whatever the emissivity:
        // each facet absorbs e sigma T^4, which is what it emits
        let (triangles, _) = closed_box();
        let factors = ViewFactors::exact(&triangles);
        let n = triangles.len();
        for sum in factors.row_sums() {
            assert!((sum - 1.0).abs() < 2.0e-6, "a row sum of {sum}");
        }
        let temperature = vec![280.0; n];
        let black = STEFAN_BOLTZMANN as f64 * 280.0_f64.powi(4);
        let mut worst = 0.0_f64;
        for e in [1.0, 0.9, 0.5, 0.2] {
            let got = absorbed(&factors, &vec![0.1; n], &vec![e; n], None, Some(&temperature), Bounces { most: 0, tolerance: 1.0e-9 }).unwrap();
            for v in &got.thermal {
                worst = worst.max((*v as f64 / (e as f64 * black) - 1.0).abs());
            }
            assert!(got.scattered.iter().all(|&v| v == 0.0));
            // followed one bounce only, it is short by what the walls reflect: e^2 sigma T^4
            let direct = absorbed(&factors, &vec![0.1; n], &vec![e; n], None, Some(&temperature), Bounces { most: 1, ..Default::default() }).unwrap();
            assert!((direct.thermal[0] as f64 / (e as f64 * e as f64 * black) - 1.0).abs() < 1.0e-5);
        }
        if measured() {
            println!("isothermal box: absorbed within {worst:.1e} of e sigma T^4 at emissivities 1, 0.9, 0.5 and 0.2");
        }
        assert!(worst < 1.0e-5, "off by {worst}");
    }

    #[test]
    fn light_let_into_a_closed_box_is_all_absorbed() {
        // sunlight put on two of the twelve facets: with no way out, the facets absorb all of it between them
        let (triangles, area) = closed_box();
        let factors = ViewFactors::exact(&triangles);
        let n = triangles.len();
        let mut sun = vec![0.0; n];
        sun[0] = 900.0;
        sun[5] = 300.0;
        for a in [0.1 as Float, 0.6, 0.95] {
            let albedo = vec![a; n];
            let got = absorbed(&factors, &albedo, &vec![0.9; n], Some(&sun), None, Bounces { most: 0, tolerance: 1.0e-10 }).unwrap();
            let entered: f64 = (0..n).map(|i| area[i] * sun[i] as f64).sum();
            let kept: f64 = (0..n).map(|i| area[i] * ((1.0 - a as f64) * sun[i] as f64 + got.scattered[i] as f64)).sum();
            if measured() {
                println!("closed box, albedo {a}: {kept:.4} W absorbed of {entered:.4} W, {} passes", got.scattered_bounces);
            }
            assert!((kept / entered - 1.0).abs() < 2.0e-5, "albedo {a}: {kept} of {entered}");
        }
        // With an albedo that grows with the Sun's angle of incidence, a facet scatters of the direct sunlight
        // what it does not absorb of it, its albedo at that angle, and of what the others send its albedo at
        // normal incidence: all of the light is still absorbed. Scattered by the albedo at normal incidence,
        // as before, the box would lose what the two albedos differ by.
        use crate::tpm::core::Laws;
        let laws = Laws { albedo: Laws::MOON_ALBEDO, ..Laws::NONE };
        let a0: Float = 0.12;
        let cosi: Vec<Float> = (0..n).map(|i| [1.0, 0.6, 0.3, 0.1][i % 4]).collect();
        let direct: Vec<Float> = cosi.iter().map(|&c| laws.albedo_at(a0, c)).collect();
        assert!(direct[0] == a0 && direct[3] > 2.0 * a0, "{direct:?}");
        let mut sun = vec![0.0; n];
        (sun[0], sun[5], sun[7]) = (900.0, 300.0, 120.0);
        let albedo = vec![a0; n];
        let entered: f64 = (0..n).map(|i| area[i] * sun[i] as f64).sum();
        let kept = |scattered: &[Float]| -> f64 { (0..n).map(|i| area[i] * ((1.0 - direct[i] as f64) * sun[i] as f64 + scattered[i] as f64)).sum() };
        let with = absorbed_with(&factors, &albedo, &vec![0.9; n], Some(&sun), Some(&direct), None, Bounces { most: 0, tolerance: 1.0e-10 }).unwrap();
        let without = absorbed(&factors, &albedo, &vec![0.9; n], Some(&sun), None, Bounces { most: 0, tolerance: 1.0e-10 }).unwrap();
        if measured() {
            println!("closed box with the albedo's law: {:.4} W absorbed of {entered:.4} W; scattered by the albedo at normal incidence {:.4} W", kept(&with.scattered), kept(&without.scattered));
        }
        assert!((kept(&with.scattered) / entered - 1.0).abs() < 2.0e-5, "{} of {entered}", kept(&with.scattered));
        assert!(kept(&without.scattered) / entered < 0.99, "the test tells the two apart: {}", kept(&without.scattered) / entered);
        // its own albedo given as the direct one is the same as none given
        let same = absorbed_with(&factors, &albedo, &vec![0.9; n], Some(&sun), Some(&albedo), None, Bounces { most: 0, tolerance: 1.0e-10 }).unwrap();
        assert_eq!(same, without);
        assert!(absorbed_with(&factors, &albedo, &vec![0.9; n], Some(&sun), Some(&direct[..3]), None, Bounces::default()).is_err());
        assert!(absorbed_with(&factors, &albedo, &vec![0.9; n], Some(&sun), Some(&vec![1.2; n]), None, Bounces::default()).is_err());

        // a cavity that absorbs nothing never settles, and says so
        let err = absorbed(&factors, &vec![1.0; n], &vec![0.9; n], Some(&sun), None, Bounces::default()).unwrap_err();
        assert!(err.to_string().contains("did not settle"), "{err}");
    }

    #[test]
    fn the_sparse_rows_are_the_matrix() {
        let dense = ndarray::arr2(&[[0.0, 0.2, 0.0, 1.0e-9], [0.3, 0.0, 0.1, 0.0], [0.0, 0.0, 0.0, 0.0]]);
        let factors = ViewFactors::from_dense(dense.view(), 1.0e-7).unwrap();
        assert_eq!((factors.rows(), factors.columns(), factors.nonzeros()), (3, 4, 3));
        assert_eq!(factors.csr(), (&[0, 1, 3, 3][..], &[1, 0, 2][..], &[0.2, 0.3, 0.1][..]));
        let x = [1.0, 10.0, 100.0, 1000.0];
        let got = factors.dot(&x).unwrap();
        assert!((got[0] - 2.0).abs() < 1.0e-6 && (got[1] - 10.3).abs() < 1.0e-5 && got[2] == 0.0, "{got:?}");
        let sums = factors.row_sums();
        assert!((sums[0] - 0.2).abs() < 1.0e-7 && (sums[1] - 0.4).abs() < 1.0e-7 && sums[2] == 0.0);
        assert!(factors.dot(&x[..3]).is_err());
    }

    #[test]
    fn what_makes_no_sense_is_refused() {
        let square = ViewFactors::from_csr(2, vec![0, 1, 2], vec![1, 0], vec![0.3, 0.1]).unwrap();
        let ok = |a: &[Float], e: &[Float], s: Option<&[Float]>, t: Option<&[Float]>| absorbed(&square, a, e, s, t, Bounces::default());
        assert!(ok(&[0.1, 0.1], &[0.9, 0.9], Some(&[1.0, 2.0]), Some(&[200.0, 300.0])).is_ok());
        // nothing given: nothing absorbed
        let none = ok(&[0.1, 0.1], &[0.9, 0.9], None, None).unwrap();
        assert!(none.scattered == vec![0.0, 0.0] && none.thermal == vec![0.0, 0.0]);
        for err in [
            ok(&[0.1], &[0.9, 0.9], None, None),
            ok(&[0.1, 1.5], &[0.9, 0.9], None, None),
            ok(&[0.1, 0.1], &[0.9, -0.1], None, None),
            ok(&[0.1, 0.1], &[0.9, 0.9], Some(&[1.0, -2.0]), None),
            ok(&[0.1, 0.1], &[0.9, 0.9], Some(&[1.0]), None),
            ok(&[0.1, 0.1], &[0.9, 0.9], None, Some(&[200.0, Float::NAN])),
            absorbed(&square, &[0.1, 0.1], &[0.9, 0.9], None, None, Bounces { most: 0, tolerance: 0.0 }),
        ] {
            assert!(err.is_err());
        }
        // rows of one body over the columns of two are not what the exchange takes
        let wide = ViewFactors::from_csr(3, vec![0, 1, 2], vec![1, 2], vec![0.3, 0.1]).unwrap();
        let err = absorbed(&wide, &[0.1, 0.1], &[0.9, 0.9], None, None, Bounces::default()).unwrap_err();
        assert!(err.to_string().contains("a row and a column for every facet"), "{err}");
        // and rows that are not rows
        assert!(ViewFactors::from_csr(2, vec![0, 2, 1], vec![0, 1], vec![0.1, 0.1]).is_err());
        assert!(ViewFactors::from_csr(2, vec![0, 1, 2], vec![0, 2], vec![0.1, 0.1]).is_err());
        assert!(ViewFactors::from_csr(2, vec![0, 1, 2], vec![0, 1], vec![0.1, -0.1]).is_err());
        assert!(ViewFactors::from_csr(2, vec![1, 1, 2], vec![0, 1], vec![0.1, 0.1]).is_err());
    }
}
