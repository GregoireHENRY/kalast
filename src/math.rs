use glam::Vec3Swizzles;
use ndarray::ArrayView1;

use crate::{Float, Vec3};

pub fn cosine_angle_vectors(u: &Vec3, v: &Vec3) -> Float {
    u.dot(*v)
}

pub fn cosine_incidence(sundir: &Vec3, normal: &Vec3) -> Float {
    cosine_angle_vectors(sundir, normal).max(0.0)
}

pub fn flattening_radius(radii: &Vec3) -> Float {
    (radii.x - radii.z) / radii.x
}

pub fn cart2sph(v: &Vec3) -> Vec3 {
    let r = v.length();
    let theta = v.y.atan2(v.x);
    let phi = v.z.atan2(v.xy().length());

    Vec3::new(r, theta, phi)
}

pub fn sph2cart(v: &Vec3) -> Vec3 {
    let x = v.x * v.z.cos() * v.y.cos();
    let y = v.x * v.z.cos() * v.y.sin();
    let z = v.x * v.z.sin();

    Vec3::new(x, y, z)
}

/// The trapezoidal rule over the points given, whatever their spacing. Fewer
/// than two points span nothing: 0.
pub fn trapez(y: ArrayView1<Float>, x: ArrayView1<Float>) -> Float {
    panels(y, x, 0, x.len().min(y.len()).saturating_sub(1), 1)
}

/// Simpson's 1/3 rule over the points given, two intervals at a time, each
/// pair taken as equally spaced. An odd number of intervals ends with the 3/8
/// rule over the last three, which keeps the order; one interval alone is a
/// trapezium.
pub fn simpson_1_3(y: ArrayView1<Float>, x: ArrayView1<Float>) -> Float {
    let m = x.len().min(y.len()).saturating_sub(1);
    let tail = match m {
        1 => 1,
        _ if m % 2 == 1 => 3,
        _ => 0,
    };
    panels(y, x, 0, m - tail, 2) + rest(y, x, m - tail, tail)
}

/// Simpson's 3/8 rule over the points given, three intervals at a time, each
/// three taken as equally spaced. What is left of the intervals ends with the
/// 1/3 rule: over the last two, or over the last four as two pairs; one
/// interval alone is a trapezium.
pub fn simpson_3_8(y: ArrayView1<Float>, x: ArrayView1<Float>) -> Float {
    let m = x.len().min(y.len()).saturating_sub(1);
    let tail = match (m, m % 3) {
        (1, _) => 1,
        (_, 1) => 4,
        (_, r) => r,
    };
    panels(y, x, 0, m - tail, 3) + rest(y, x, m - tail, tail)
}

/// Boole's rule over the points given, four intervals at a time, each four
/// taken as equally spaced. What is left of the intervals ends with Simpson's
/// rules: 1/3 over two, 3/8 over three, both over five; one interval alone is
/// a trapezium.
pub fn boole(y: ArrayView1<Float>, x: ArrayView1<Float>) -> Float {
    let m = x.len().min(y.len()).saturating_sub(1);
    let tail = match (m, m % 4) {
        (1, _) => 1,
        (_, 1) => 5,
        (_, r) => r,
    };
    panels(y, x, 0, m - tail, 4) + rest(y, x, m - tail, tail)
}

/// `count` intervals from point `from`, `k` at a time by the closed
/// Newton-Cotes rule of `k` intervals: 1 the trapezium, 2 Simpson's 1/3,
/// 3 Simpson's 3/8, 4 Boole's. `count` is a multiple of `k`.
fn panels(y: ArrayView1<Float>, x: ArrayView1<Float>, from: usize, count: usize, k: usize) -> Float {
    let mut r = 0.0;
    for ii in (from..from + count).step_by(k) {
        let h = x[ii + k] - x[ii];
        r += match k {
            1 => (y[ii] + y[ii + 1]) * h / 2.0,
            2 => (y[ii] + 4.0 * y[ii + 1] + y[ii + 2]) * h / 6.0,
            3 => (y[ii] + 3.0 * y[ii + 1] + 3.0 * y[ii + 2] + y[ii + 3]) * h / 8.0,
            _ => (7.0 * y[ii] + 32.0 * y[ii + 1] + 12.0 * y[ii + 2] + 32.0 * y[ii + 3] + 7.0 * y[ii + 4]) * h / 90.0,
        };
    }
    r
}

/// The last `count` intervals, from point `from`, that a rule's panels leave
/// over: by the best rule that fits them.
fn rest(y: ArrayView1<Float>, x: ArrayView1<Float>, from: usize, count: usize) -> Float {
    match count {
        0 => 0.0,
        1 | 2 | 3 => panels(y, x, from, count, count),
        4 => panels(y, x, from, 4, 2),
        _ => panels(y, x, from, 3, 3) + panels(y, x, from + 3, 2, 2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ndarray::Array1;

    /// The rules read past the end of their arrays for any points at all (the
    /// loops ran to the last point and looked two, three and four beyond),
    /// so `kalast.tpm.emit.radiance` could not be called. Any number of
    /// points now, and each rule exact where it should be.
    #[test]
    fn the_rules_stay_within_their_points_and_are_exact_for_what_they_should_be() {
        for n in 0..=14usize {
            let x: Array1<Float> = (0..n).map(|i| 0.5 + 0.25 * i as Float).collect();
            let of = |f: &dyn Fn(Float) -> Float| -> Array1<Float> { x.iter().map(|&v| f(v)).collect() };
            let (a, b) = if n == 0 { (0.0, 0.0) } else { (x[0], x[n - 1]) };
            // A straight line: every rule, any number of points.
            let line = of(&|v| 2.0 * v + 1.0);
            let exact = (b * b + b) - (a * a + a);
            for (name, got) in [
                ("trapez", trapez(line.view(), x.view())),
                ("simpson 1/3", simpson_1_3(line.view(), x.view())),
                ("simpson 3/8", simpson_3_8(line.view(), x.view())),
                ("boole", boole(line.view(), x.view())),
            ] {
                assert!((got - exact).abs() <= 1e-4 * exact.abs().max(1.0), "{name}, {n} points, a line: {got} for {exact}");
            }
            // A cubic: Simpson's and Boole's rules, from three points on.
            if n >= 3 {
                let cubic = of(&|v| v * v * v - v);
                let exact = (b.powi(4) / 4.0 - b * b / 2.0) - (a.powi(4) / 4.0 - a * a / 2.0);
                for (name, got) in [
                    ("simpson 1/3", simpson_1_3(cubic.view(), x.view())),
                    ("simpson 3/8", simpson_3_8(cubic.view(), x.view())),
                    ("boole", boole(cubic.view(), x.view())),
                ] {
                    assert!((got - exact).abs() <= 2e-4 * exact.abs().max(1.0), "{name}, {n} points, a cubic: {got} for {exact}");
                }
            }
        }
        // Boole's own order, where its panels fit: a quintic over 9 points.
        let x: Array1<Float> = (0..9).map(|i| 0.125 * i as Float).collect();
        let y: Array1<Float> = x.iter().map(|&v| v.powi(5)).collect();
        assert!((boole(y.view(), x.view()) - 1.0 / 6.0).abs() < 1e-6);
        // Arrays of two lengths: the points both have.
        let short = Array1::<Float>::ones(3);
        assert!((trapez(short.view(), x.view()) - 0.25).abs() < 1e-6);
    }
}

#[cfg(feature = "python")]
pub(crate) mod py {
    use numpy::{PyReadonlyArray1, ToPyArray};
    #[cfg(feature = "python")]
use pyo3::prelude::*;

    use crate::{Float, Vec3};

    type Array<'py> = numpy::PyReadonlyArray1<'py, Float>;

    /// `y` against `x`: a value a point.
    fn same_length(y: &Array<'_>, x: &Array<'_>) -> PyResult<()> {
        let (ny, nx) = (y.as_array().len(), x.as_array().len());
        if ny == nx {
            Ok(())
        } else {
            Err(pyo3::exceptions::PyValueError::new_err(format!("y has {ny} values and x {nx}: one a point")))
        }
    }

    #[cfg(feature = "python")]
    #[cfg_attr(feature = "python", pyfunction)]
    pub fn cosine_angle_vectors(u: Array<'_>, v: Array<'_>) -> PyResult<Float> {
        Ok(super::cosine_angle_vectors(
            &Vec3::from_slice(u.as_slice().unwrap()),
            &Vec3::from_slice(v.as_slice().unwrap()),
        ))
    }

    #[cfg(feature = "python")]
    #[cfg_attr(feature = "python", pyfunction)]
    pub fn cosine_incidence(sundir: Array<'_>, normal: Array<'_>) -> PyResult<Float> {
        Ok(super::cosine_incidence(
            &Vec3::from_slice(sundir.as_slice().unwrap()),
            &Vec3::from_slice(normal.as_slice().unwrap()),
        ))
    }

    #[cfg(feature = "python")]
    #[cfg_attr(feature = "python", pyfunction)]
    pub fn flattening_radius(radii: Array<'_>) -> PyResult<Float> {
        Ok(super::flattening_radius(&Vec3::from_slice(
            radii.as_slice().unwrap(),
        )))
    }

    #[cfg_attr(feature = "python", pyfunction)]
    pub fn cart2sph<'py>(
        v: [Float; 3],
        py: Python<'py>,
    ) -> pyo3::Bound<'py, numpy::PyArray1<Float>> {
        super::cart2sph(&v.into()).to_array().to_pyarray(py)
    }

    #[cfg_attr(feature = "python", pyfunction)]
    pub fn sph2cart<'py>(
        v: [Float; 3],
        py: Python<'py>,
    ) -> pyo3::Bound<'py, numpy::PyArray1<Float>> {
        super::sph2cart(&v.into()).to_array().to_pyarray(py)
    }

    #[cfg_attr(feature = "python", pyfunction)]
    pub fn trapez(
        y: PyReadonlyArray1<'_, Float>,
        x: PyReadonlyArray1<'_, Float>,
    ) -> PyResult<Float> {
        same_length(&y, &x)?;
        Ok(super::trapez(y.as_array(), x.as_array()))
    }

    #[cfg_attr(feature = "python", pyfunction)]
    pub fn simpson_1_3(
        y: PyReadonlyArray1<'_, Float>,
        x: PyReadonlyArray1<'_, Float>,
    ) -> PyResult<Float> {
        same_length(&y, &x)?;
        Ok(super::simpson_1_3(y.as_array(), x.as_array()))
    }

    #[cfg_attr(feature = "python", pyfunction)]
    pub fn simpson_3_8(
        y: PyReadonlyArray1<'_, Float>,
        x: PyReadonlyArray1<'_, Float>,
    ) -> PyResult<Float> {
        same_length(&y, &x)?;
        Ok(super::simpson_3_8(y.as_array(), x.as_array()))
    }

    #[cfg_attr(feature = "python", pyfunction)]
    pub fn boole(
        y: PyReadonlyArray1<'_, Float>,
        x: PyReadonlyArray1<'_, Float>,
    ) -> PyResult<Float> {
        same_length(&y, &x)?;
        Ok(super::boole(y.as_array(), x.as_array()))
    }
}
