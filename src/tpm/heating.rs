//! What `kalast.tpm.heating` computes, for view factors kept as one body's rows over every body's columns: the
//! extra flux its facets absorb from the others (first order, with the reflections inside the body itself as an
//! option), the flux a facet emits, the screening estimate of what an extra flux moves a surface by, the period over
//! which a pair's geometry repeats, and the pairing of a body's facets with a coarser proxy's. In double precision,
//! as the Python did. The exchange between every facet of every body with the reflections to convergence is
//! `exchange::absorbed`, and `GpuExchange` on the GPU.

use anyhow::{Result, bail};

use super::exchange::ViewFactors;
use crate::util::STEFAN_BOLTZMANN;

fn sigma() -> f64 {
    STEFAN_BOLTZMANN as f64
}

fn at(v: &[f64], i: usize) -> f64 {
    if v.len() == 1 { v[0] } else { v[i] }
}

fn one_or(v: &[f64], n: usize, name: &str) -> Result<()> {
    if v.len() != 1 && v.len() != n {
        bail!("{} values of {name} for {n}: one, or one each", v.len());
    }
    Ok(())
}

/// `sum_j F_ij x_j` for every row, in double precision, `x` one value a column.
pub fn dot(f: &ViewFactors, x: &[f64]) -> Result<Vec<f64>> {
    if x.len() != f.columns() {
        bail!("{} values for {} columns", x.len(), f.columns());
    }
    Ok(f.product(x))
}

/// `J = source + reflectivity F J` by its Neumann series, stopped after `bounces`: `source` itself for one. On a
/// square block, one body's rows against its own columns, which is where light trapped in a concavity bounces.
pub fn radiosity(f: &ViewFactors, source: &[f64], reflectivity: &[f64], bounces: usize) -> Result<Vec<f64>> {
    if bounces <= 1 {
        return Ok(source.to_vec());
    }
    if f.rows() != source.len() || f.columns() != source.len() {
        bail!("the reflections need a square block, one row and one column a value: {} x {} for {}", f.rows(), f.columns(), source.len());
    }
    one_or(reflectivity, source.len(), "reflectivity")?;
    let mut j = source.to_vec();
    for _ in 0..bounces - 1 {
        let fj = f.product(&j);
        j = source.iter().zip(&fj).enumerate().map(|(i, (s, v))| s + at(reflectivity, i) * v).collect();
    }
    Ok(j)
}

/// The extra flux each row's facet absorbs (W/m2), first order:
///
/// ```text
/// eps_i     sum_j F_ij eps_j sigma T_j^4      the others' thermal emission
/// (1 - A_i) sum_j F_ij A_j S_j                the sunlight they scatter
/// ```
///
/// `emitted` and `reflected` laid out over the columns (`eps sigma T^4` and `A S`, the sunlight `S` with its shadows),
/// either left out; `emissivity` and `albedo` one for all or one a row. With `bounces` over one, what a body's own
/// facets reflect among themselves is followed that many times on its block, `own` its columns, its rows the same
/// facets.
#[allow(clippy::too_many_arguments)]
pub fn absorbed(
    f: &ViewFactors,
    emitted: Option<&[f64]>,
    reflected: Option<&[f64]>,
    emissivity: &[f64],
    albedo: &[f64],
    bounces: usize,
    own: Option<(usize, usize)>,
) -> Result<Vec<f64>> {
    let rows = f.rows();
    one_or(emissivity, rows, "emissivity")?;
    one_or(albedo, rows, "albedo")?;
    let scattered = |values: &[f64], reflectivity: &[f64]| -> Result<Vec<f64>> {
        if bounces <= 1 {
            return Ok(values.to_vec());
        }
        let Some((lo, hi)) = own else {
            bail!("bounces > 1 needs `body` -- multiple scattering is solved on that body's square self block");
        };
        if hi < lo || rows != hi - lo {
            bail!("bounces > 1 needs one row per facet of `body`");
        }
        if values.len() < hi {
            bail!("{} values for columns up to {hi}", values.len());
        }
        let block = f.block(lo, hi - lo)?;
        let mut out = values.to_vec();
        out[lo..hi].copy_from_slice(&radiosity(&block, &values[lo..hi], reflectivity, bounces)?);
        Ok(out)
    };
    let mut q = vec![0.0; rows];
    if let Some(e) = emitted {
        // A grey surface reflects 1 - eps of the thermal infrared reaching it.
        let reflectivity: Vec<f64> = emissivity.iter().map(|e| 1.0 - e).collect();
        let d = dot(f, &scattered(e, &reflectivity)?)?;
        for (i, q) in q.iter_mut().enumerate() {
            *q += at(emissivity, i) * d[i];
        }
    }
    if let Some(s) = reflected {
        let d = dot(f, &scattered(s, albedo)?)?;
        for (i, q) in q.iter_mut().enumerate() {
            *q += (1.0 - at(albedo, i)) * d[i];
        }
    }
    Ok(q)
}

/// `eps sigma T^4` (W/m2), `emissivity` one for all or one each.
pub fn emitted(temperature: &[f64], emissivity: &[f64]) -> Result<Vec<f64>> {
    one_or(emissivity, temperature.len(), "emissivity")?;
    Ok(temperature.iter().enumerate().map(|(i, &t)| at(emissivity, i) * sigma() * t * t * t * t).collect())
}

/// What an extra flux moves a radiative surface by, linearised (K): `dF / (4 eps sigma T^3)`, `T` at least 1 K. An
/// upper bound, conduction left out; one value each, or one for all.
pub fn delta_t_estimate(flux: &[f64], temperature: &[f64], emissivity: &[f64]) -> Result<Vec<f64>> {
    let n = flux.len().max(temperature.len()).max(emissivity.len());
    one_or(flux, n, "flux")?;
    one_or(temperature, n, "temperature")?;
    one_or(emissivity, n, "emissivity")?;
    Ok((0..n)
        .map(|i| {
            let t = at(temperature, i);
            let t = if t.is_nan() { t } else { t.max(1.0) };
            at(flux, i) / (4.0 * at(emissivity, i) * sigma() * t.powf(3.0))
        })
        .collect())
}

/// The period over which a pair's relative geometry repeats (s): `1 / |1 / P_a - 1 / P_b|`, the beat of the two spin
/// periods, a tidally locked secondary's spin being its orbit.
pub fn synodic_period(a: f64, b: f64) -> Result<f64> {
    let d = (1.0 / a - 1.0 / b).abs();
    if d <= 0.0 {
        bail!("the two periods are identical: no synodic beat");
    }
    Ok(1.0 / d)
}

/// A body's facets paired with the nearest of a proxy's, by their points: `index[i]` the proxy facet nearest facet
/// `i`, the lower index where two are as near, and the number of proxy facets where there is none (a point not a
/// number).
#[derive(Clone, Debug)]
pub struct FacetMap {
    pub index: Vec<i64>,
    pub proxies: usize,
}

fn distance2(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    let (x, y, z) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    x * x + y * y + z * z
}

/// `order` made an implicit k-d tree: the middle of each slice splits it on the axis of its depth.
fn build(order: &mut [u32], points: &[[f64; 3]], depth: usize) {
    if order.len() <= 1 {
        return;
    }
    let axis = depth % 3;
    let mid = order.len() / 2;
    order.select_nth_unstable_by(mid, |&a, &b| points[a as usize][axis].total_cmp(&points[b as usize][axis]));
    let (lo, rest) = order.split_at_mut(mid);
    build(lo, points, depth + 1);
    build(&mut rest[1..], points, depth + 1);
}

fn nearest(order: &[u32], points: &[[f64; 3]], q: &[f64; 3], depth: usize, best: &mut (f64, u32)) {
    if order.is_empty() {
        return;
    }
    let axis = depth % 3;
    let mid = order.len() / 2;
    let i = order[mid];
    let d = distance2(&points[i as usize], q);
    if d < best.0 || (d == best.0 && i < best.1) {
        *best = (d, i);
    }
    let side = q[axis] - points[i as usize][axis];
    let (near, far) = if side < 0.0 { (&order[..mid], &order[mid + 1..]) } else { (&order[mid + 1..], &order[..mid]) };
    nearest(near, points, q, depth + 1, best);
    // As near as the best on the other side: looked at too, for the lower index.
    if side * side <= best.0 {
        nearest(far, points, q, depth + 1, best);
    }
}

impl FacetMap {
    pub fn new(points: &[[f64; 3]], proxies: &[[f64; 3]]) -> Result<Self> {
        if proxies.len() > u32::MAX as usize {
            bail!("{} proxy facets", proxies.len());
        }
        let mut order: Vec<u32> = (0..proxies.len() as u32).collect();
        build(&mut order, proxies, 0);
        let index = points
            .iter()
            .map(|p| {
                let mut best = (f64::INFINITY, u32::MAX);
                nearest(&order, proxies, p, 0, &mut best);
                if best.1 == u32::MAX { proxies.len() as i64 } else { best.1 as i64 }
            })
            .collect();
        Ok(Self { index, proxies: proxies.len() })
    }

    /// The area-weighted mean of `values` over the facets behind each proxy facet, 0 behind none.
    pub fn aggregate(&self, values: &[f64], areas: &[f64]) -> Result<Vec<f64>> {
        if values.len() != self.index.len() || areas.len() != self.index.len() {
            bail!("{} values and {} areas for {} facets", values.len(), areas.len(), self.index.len());
        }
        let (mut num, mut den) = (vec![0.0; self.proxies], vec![0.0; self.proxies]);
        for ((&i, &v), &a) in self.index.iter().zip(values).zip(areas) {
            if let Some(n) = num.get_mut(i as usize) {
                *n += v * a;
                den[i as usize] += a;
            }
        }
        Ok(num.iter().zip(&den).map(|(n, d)| if *d > 0.0 { n / d } else { 0.0 }).collect())
    }

    /// The facets behind each proxy facet.
    pub fn counts(&self) -> Vec<i64> {
        let mut c = vec![0; self.proxies];
        for &i in &self.index {
            if let Some(c) = c.get_mut(i as usize) {
                *c += 1;
            }
        }
        c
    }
}

#[cfg(feature = "python")]
pub(crate) mod py {
    use numpy::{IntoPyArray, PyArray1, PyReadonlyArray2};
    use pyo3::prelude::*;

    use super::super::core::py::value_error;
    use super::super::exchange::py::ViewFactors;
    use super::super::nodes::py::floats;

    fn points(a: &PyReadonlyArray2<'_, f64>, name: &str) -> PyResult<Vec<[f64; 3]>> {
        let a = a.as_array();
        if a.ncols() != 3 {
            return Err(pyo3::exceptions::PyValueError::new_err(format!("{name} are (n, 3), got {:?}", a.dim())));
        }
        Ok(a.rows().into_iter().map(|r| [r[0], r[1], r[2]]).collect())
    }

    /// `sum_j F_ij x_j` for every row, in double precision.
    #[pyfunction]
    pub fn dot<'py>(py: Python<'py>, factors: PyRef<'_, ViewFactors>, x: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyArray1<f64>>> {
        Ok(super::dot(&factors.inner, &floats(x)?).map_err(value_error)?.into_pyarray(py))
    }

    /// `J = source + reflectivity F J`, `bounces` terms, on a square block.
    #[pyfunction]
    pub fn radiosity<'py>(py: Python<'py>, factors: PyRef<'_, ViewFactors>, source: &Bound<'_, PyAny>, reflectivity: &Bound<'_, PyAny>, bounces: i64) -> PyResult<Bound<'py, PyArray1<f64>>> {
        let n = bounces.max(1) as usize;
        Ok(super::radiosity(&factors.inner, &floats(source)?, &floats(reflectivity)?, n).map_err(value_error)?.into_pyarray(py))
    }

    /// The extra flux each row's facet absorbs from the others, first order: what `kalast.tpm.heating.absorbed` runs.
    /// Not `absorbed`: that is `exchange`'s, and the stubs know a function by its name.
    #[pyfunction]
    #[pyo3(signature = (factors, emitted, reflected, emissivity, albedo, bounces=1, own=None))]
    #[allow(clippy::too_many_arguments)]
    pub fn absorbed_rows<'py>(
        py: Python<'py>,
        factors: PyRef<'_, ViewFactors>,
        emitted: Option<&Bound<'_, PyAny>>,
        reflected: Option<&Bound<'_, PyAny>>,
        emissivity: &Bound<'_, PyAny>,
        albedo: &Bound<'_, PyAny>,
        bounces: i64,
        own: Option<(usize, usize)>,
    ) -> PyResult<Bound<'py, PyArray1<f64>>> {
        let emitted = emitted.filter(|v| !v.is_none()).map(floats).transpose()?;
        let reflected = reflected.filter(|v| !v.is_none()).map(floats).transpose()?;
        let q = super::absorbed(&factors.inner, emitted.as_deref(), reflected.as_deref(), &floats(emissivity)?, &floats(albedo)?, bounces.max(0) as usize, own)
            .map_err(value_error)?;
        Ok(q.into_pyarray(py))
    }

    /// `eps sigma T^4` for each temperature.
    #[pyfunction]
    pub fn emitted<'py>(py: Python<'py>, temperature: &Bound<'_, PyAny>, emissivity: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyArray1<f64>>> {
        Ok(super::emitted(&floats(temperature)?, &floats(emissivity)?).map_err(value_error)?.into_pyarray(py))
    }

    /// `dF / (4 eps sigma max(T, 1)^3)` for each.
    #[pyfunction]
    pub fn delta_t_estimate<'py>(py: Python<'py>, flux: &Bound<'_, PyAny>, temperature: &Bound<'_, PyAny>, emissivity: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyArray1<f64>>> {
        Ok(super::delta_t_estimate(&floats(flux)?, &floats(temperature)?, &floats(emissivity)?).map_err(value_error)?.into_pyarray(py))
    }

    #[pyfunction]
    pub fn synodic_period(a: f64, b: f64) -> PyResult<f64> {
        super::synodic_period(a, b).map_err(value_error)
    }

    /// A body's facets paired with the nearest of a proxy's: what `kalast.tpm.heating.FacetMap` runs.
    #[pyclass(module = "kalast._rs.tpm.heating")]
    pub struct FacetMap {
        inner: super::FacetMap,
    }

    #[pymethods]
    impl FacetMap {
        #[new]
        fn new(positions: PyReadonlyArray2<'_, f64>, proxy_positions: PyReadonlyArray2<'_, f64>) -> PyResult<Self> {
            let inner = super::FacetMap::new(&points(&positions, "positions")?, &points(&proxy_positions, "proxy positions")?).map_err(value_error)?;
            Ok(Self { inner })
        }

        /// The proxy facet nearest each facet.
        #[getter]
        fn index<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray1<i64>> {
            self.inner.index.clone().into_pyarray(py)
        }

        #[getter]
        fn n_proxy(&self) -> usize {
            self.inner.proxies
        }

        /// The area-weighted mean of `values` over the facets behind each proxy facet.
        fn aggregate<'py>(&self, py: Python<'py>, values: &Bound<'_, PyAny>, areas: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyArray1<f64>>> {
            Ok(self.inner.aggregate(&floats(values)?, &floats(areas)?).map_err(value_error)?.into_pyarray(py))
        }

        /// The facets behind each proxy facet.
        fn counts<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray1<i64>> {
            self.inner.counts().into_pyarray(py)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_k_d_tree_finds_what_looking_at_all_finds() {
        // A cloud and its queries from a fixed sequence: the tree against the brute force, ties to the lower index.
        let mut s = 12345u64;
        let mut next = || {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 11) as f64 / (1u64 << 53) as f64
        };
        let proxies: Vec<[f64; 3]> = (0..500).map(|_| [next(), next(), next()]).collect();
        let mut points: Vec<[f64; 3]> = (0..2000).map(|_| [next(), next(), next()]).collect();
        points.extend(proxies.iter().take(20));
        let map = FacetMap::new(&points, &proxies).unwrap();
        for (p, &i) in points.iter().zip(&map.index) {
            let best = (0..proxies.len()).min_by(|&a, &b| distance2(&proxies[a], p).total_cmp(&distance2(&proxies[b], p)).then(a.cmp(&b))).unwrap();
            assert_eq!(i as usize, best);
        }
        assert_eq!(map.counts().iter().sum::<i64>() as usize, points.len());
    }

    #[test]
    fn stacking_blocks_gives_the_matrix_back() {
        let f = ViewFactors::from_csr(5, vec![0, 2, 3, 5], vec![0, 3, 4, 1, 2], vec![0.1, 0.2, 0.3, 0.4, 0.5]).unwrap();
        let (a, b) = (f.block(0, 2).unwrap(), f.block(2, 3).unwrap());
        let back = ViewFactors::hstack(&[&a, &b]).unwrap();
        assert_eq!(back.csr(), f.csr());
        let twice = ViewFactors::vstack(&[&f, &f]).unwrap();
        assert_eq!(twice.rows(), 6);
        assert_eq!(dot(&twice, &[1.0, 2.0, 3.0, 4.0, 5.0]).unwrap()[3..], dot(&f, &[1.0, 2.0, 3.0, 4.0, 5.0]).unwrap()[..]);
    }
}
