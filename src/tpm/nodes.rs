//! Columns on node depths, the grid of kalast's older thermal routines: every facet's column at the same depths `z`,
//! laid out `(facets, nodes)` row by row in double precision, the interior stepped by the variable-spacing second
//! difference
//!
//! ```text
//! D d2T/dz2 ~ D 2 / (h- + h+) [ (T+ - T) / h+ - (T - T-) / h- ]
//! ```
//!
//! rather than by the conservative balance of layers that `core` and `stepper` step. What `kalast.tpm.routine`,
//! `nonuniform`, `explicit` and `implicit` call: they keep their names and their results, and the numbers are
//! computed here, as the rule that Python only wraps asks (the user, 18 November 2026: "this should be in Rust
//! with wrapper in Python"). For new work, `stepper::Stepper` on a `core::Ground`, on the CPU or the GPU.

use anyhow::{Result, bail};

use crate::util::STEFAN_BOLTZMANN;

fn sigma() -> f64 {
    STEFAN_BOLTZMANN as f64
}

/// The depths of heat1d's column (Hayne et al. 2017): the first spacing `d / m (1 + 1/n)`, each the one before
/// times `1 + 1/n`, down past `b d`; `d` usually a skin depth.
pub fn column(d: f64, m: f64, n: f64, b: f64) -> Result<Vec<f64>> {
    if !(d > 0.0 && m > 0.0 && n > 0.0 && b > 0.0) {
        bail!("a column from d = {d}, m = {m}, n = {n}, b = {b}: all positive");
    }
    let (mut dz, mut z) = (vec![d / m], vec![0.0]);
    let deepest = d * b;
    let mut i = 0;
    while z[i] < deepest {
        i += 1;
        let h = dz[i - 1] * (1.0 + 1.0 / n);
        dz.push(h);
        z.push(z[i - 1] + dz[i]);
    }
    Ok(z)
}

fn check_depths(z: &[f64], least: usize) -> Result<()> {
    if z.len() < least {
        bail!("{} depths: {least} or more", z.len());
    }
    if z.windows(2).any(|w| !(w[1] > w[0])) {
        bail!("the depths must increase");
    }
    Ok(())
}

/// `(coef_lo, coef_hi)` a node between the first and the last: `2 dt / (h- (h- + h+))` and `2 dt / (h+ (h- + h+))`.
pub fn coefficients(z: &[f64], dt: f64) -> Result<(Vec<f64>, Vec<f64>)> {
    check_depths(z, 3)?;
    let (mut lo, mut hi) = (Vec::with_capacity(z.len() - 2), Vec::with_capacity(z.len() - 2));
    for i in 1..z.len() - 1 {
        let (h_lo, h_hi) = (z[i] - z[i - 1], z[i + 1] - z[i]);
        let total = h_lo + h_hi;
        lo.push(2.0 * dt / (h_lo * total));
        hi.push(2.0 * dt / (h_hi * total));
    }
    Ok((lo, hi))
}

/// `dt / dz^2` a node between the first and the last, the spacing below each: right on equal spacing only.
pub fn uniform_coefficients(z: &[f64], dt: f64) -> Result<Vec<f64>> {
    check_depths(z, 3)?;
    Ok((0..z.len() - 2).map(|i| {
        let h = z[i + 1] - z[i];
        dt / (h * h)
    })
    .collect())
}

/// The largest stable explicit step: `s` times the least `h- h+` over `D`.
pub fn max_dt(z: &[f64], diffusivity: f64, s: f64) -> Result<f64> {
    check_depths(z, 3)?;
    let least = (1..z.len() - 1).map(|i| (z[i] - z[i - 1]) * (z[i + 1] - z[i])).fold(f64::INFINITY, f64::min);
    Ok(s * least / diffusivity)
}

/// One value for all, or one each.
fn at(v: &[f64], i: usize) -> f64 {
    if v.len() == 1 { v[0] } else { v[i] }
}

fn one_or(v: &[f64], n: usize, name: &str) -> Result<()> {
    if v.len() != 1 && v.len() != n {
        bail!("{} values of {name} for {n} columns: one, or one a column", v.len());
    }
    Ok(())
}

fn columns_of(t: &[f64], nodes: usize) -> Result<usize> {
    if nodes < 3 || t.len() % nodes != 0 {
        bail!("{} temperatures are not columns of {nodes} nodes, three or more", t.len());
    }
    Ok(t.len() / nodes)
}

/// `x` as Python's `format(x, ".{digits}g")`, so that the messages read as they did in Python.
fn general(x: f64, digits: usize) -> String {
    if !x.is_finite() {
        return if x.is_nan() { "nan".into() } else if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let p = digits.max(1);
    let scientific = format!("{:.*e}", p - 1, x);
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let trim = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() };
    if exponent < -4 || exponent >= p as i32 {
        format!("{}e{}{:02}", trim(mantissa), if exponent < 0 { '-' } else { '+' }, exponent.abs())
    } else {
        trim(&format!("{:.*}", (p as i32 - 1 - exponent) as usize, x))
    }
}

/// The radiative surface balance `F - se T^4 + k (-3 T + 4 T1 - T2) / (2 dz) = 0` for every column of `t`
/// (`facets` rows of `nodes`), by Newton's method until no facet's correction is over `threshold` (K), in
/// `iterations` at most; `flux`, `se` and `k` one for all or one a facet.
#[allow(clippy::too_many_arguments)]
pub fn surface_newton(t: &mut [f64], nodes: usize, flux: &[f64], se: &[f64], k: &[f64], twodz: f64, iterations: usize, threshold: f64) -> Result<()> {
    let facets = columns_of(t, nodes)?;
    one_or(flux, facets, "flux")?;
    one_or(se, facets, "se")?;
    one_or(k, facets, "conductivity")?;
    let mut t0: Vec<f64> = (0..facets).map(|f| t[f * nodes]).collect();
    for _ in 0..iterations {
        let (mut most, mut nan) = (0.0f64, false);
        for f in 0..facets {
            let (t1, t2) = (t[f * nodes + 1], t[f * nodes + 2]);
            let (s, kk) = (at(se, f), at(k, f));
            let set3 = s * t0[f] * t0[f] * t0[f];
            let fn_ = at(flux, f) - set3 * t0[f] + kk * (-3.0 * t0[f] + 4.0 * t1 - t2) / twodz;
            let dfn = -4.0 * set3 - 3.0 * kk / twodz;
            let delta = fn_ / dfn;
            t0[f] -= delta;
            let d = delta.abs();
            if d.is_nan() {
                nan = true;
            } else if d > most {
                most = d;
            }
        }
        if !nan && most < threshold {
            break;
        }
    }
    for f in 0..facets {
        t[f * nodes] = t0[f];
    }
    Ok(())
}

/// One explicit step of every column's interior, in place, the base held at no gradient: with `hi` the
/// variable-spacing stencil (`coefficients`), without it the equal one (`uniform_coefficients` in `lo`);
/// `diffusivity` one for all or one a node.
pub fn conduction_step(t: &mut [f64], nodes: usize, diffusivity: &[f64], lo: &[f64], hi: Option<&[f64]>) -> Result<()> {
    columns_of(t, nodes)?;
    if lo.len() != nodes - 2 || hi.is_some_and(|h| h.len() != nodes - 2) {
        bail!("coefficients for {} nodes between the ends, the columns have {}", lo.len(), nodes - 2);
    }
    if diffusivity.len() != 1 && diffusivity.len() != nodes {
        bail!("{} diffusivities for {nodes} nodes: one, or one a node", diffusivity.len());
    }
    let mut mid = vec![0.0; nodes - 2];
    for col in t.chunks_exact_mut(nodes) {
        for i in 1..nodes - 1 {
            let d = at(diffusivity, i);
            mid[i - 1] = match hi {
                None => col[i] + d * lo[i - 1] * (col[i - 1] - 2.0 * col[i] + col[i + 1]),
                Some(hi) => col[i] + d * (lo[i - 1] * (col[i - 1] - col[i]) + hi[i - 1] * (col[i + 1] - col[i])),
            };
        }
        col[1..nodes - 1].copy_from_slice(&mid);
        col[nodes - 1] = col[nodes - 2];
    }
    Ok(())
}

/// What sets the surface at a step: its temperature, or the radiative balance.
#[derive(Clone, Copy)]
pub enum Boundary<'a> {
    /// One for all or one a facet (K).
    Given(&'a [f64]),
    /// The absorbed flux (W/m2), `e sigma` and the conductivity, each one for all or one a facet, and Newton's
    /// tolerance (K) and iterations.
    Radiative { flux: &'a [f64], se: &'a [f64], conductivity: &'a [f64], threshold: f64, iterations: usize },
}

/// The damped first-order Runge-Kutta-Chebyshev stages: `(first, mu, nu, tilde)` as `explicit.rkc_coefficients`.
pub fn rkc_coefficients(stages: usize, damping: f64) -> Result<(f64, Vec<f64>, Vec<f64>, Vec<f64>)> {
    if stages < 1 {
        bail!("s must be at least 1");
    }
    let s = stages;
    let w0 = 1.0 + damping / (s * s) as f64;
    let (mut t, mut d) = (vec![1.0; s + 1], vec![0.0; s + 1]);
    if s >= 1 {
        t[1] = w0;
        d[1] = 1.0;
    }
    for j in 2..=s {
        t[j] = 2.0 * w0 * t[j - 1] - t[j - 2];
        d[j] = 2.0 * t[j - 1] + 2.0 * w0 * d[j - 1] - d[j - 2];
    }
    let w1 = t[s] / d[s];
    let (mut mu, mut nu, mut tilde) = (vec![0.0; s + 1], vec![0.0; s + 1], vec![0.0; s + 1]);
    for j in 2..=s {
        mu[j] = 2.0 * w0 * t[j - 1] / t[j];
        nu[j] = -t[j - 2] / t[j];
        tilde[j] = 2.0 * w1 * t[j - 1] / t[j];
    }
    Ok((w1 / w0, mu, nu, tilde))
}

/// How far down the negative real axis `stages` stages stay stable: scanned, then bisected to `tol`, the first
/// crossing taken.
pub fn rkc_stability_boundary(stages: usize, damping: f64, tol: f64) -> Result<f64> {
    let (first, mu, nu, tilde) = rkc_coefficients(stages, damping)?;
    let amplification = |z: f64| {
        let (mut before, mut last) = (1.0, 1.0 + first * z);
        for j in 2..=stages {
            let y = mu[j] * last + nu[j] * before + tilde[j] * z * last;
            before = last;
            last = y;
        }
        last
    };
    let s = stages as f64;
    let reach = 2.5 * s * s + 4.0;
    let count = (400 * stages).max(20000);
    // As numpy's linspace places them: `i` steps of `reach / (count - 1)`, the last `reach` itself.
    let step = reach / (count - 1) as f64;
    let zs: Vec<f64> = (0..count).map(|i| if i == count - 1 { reach } else { i as f64 * step }).collect();
    let first_unstable = zs.iter().enumerate().skip(1).find(|(_, z)| amplification(-**z).abs() > 1.0).map(|(i, _)| i);
    let Some(i) = first_unstable else {
        bail!("no stability boundary found for s={stages} below {}; the Chebyshev recursion has probably lost precision at this many stages -- use fewer stages, or the implicit solver", general(reach, 4));
    };
    let (mut lo, mut hi) = (zs[i - 1], zs[i]);
    while hi - lo > tol {
        let mid = 0.5 * (lo + hi);
        if amplification(-mid).abs() > 1.0 {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Ok(lo)
}

/// The fewest stages whose step is `speedup` times forward Euler's.
pub fn rkc_stages_for(speedup: f64, damping: f64) -> Result<usize> {
    let mut s = 1;
    while rkc_stability_boundary(s, damping, 1e-6)? / 2.0 < speedup {
        s += 1;
        if s > 200 {
            bail!("speedup too large to reach with RKC");
        }
    }
    Ok(s)
}

/// Forward Euler or RKC on node depths: `explicit.Solver`.
#[derive(Clone, Debug)]
pub struct Explicit {
    pub dt: f64,
    pub rkc: bool,
    a: Vec<f64>,
    c: Vec<f64>,
    pub spectral_radius: f64,
    pub max_dt_forward_euler: f64,
    pub stages: usize,
    pub beta: f64,
    pub speedup: f64,
    coefs: Option<(f64, Vec<f64>, Vec<f64>, Vec<f64>)>,
    twodz: f64,
    nodes: usize,
}

impl Explicit {
    pub fn new(z: &[f64], diffusivity: &[f64], dt: f64, rkc: bool, stages: Option<usize>, damping: f64) -> Result<Self> {
        check_depths(z, 4)?;
        let n = z.len();
        if diffusivity.len() != 1 && diffusivity.len() != n {
            bail!("{} diffusivities for {n} nodes", diffusivity.len());
        }
        let (mut a, mut c) = (Vec::with_capacity(n - 2), Vec::with_capacity(n - 2));
        for i in 1..n - 1 {
            let (h_lo, h_hi) = (z[i] - z[i - 1], z[i + 1] - z[i]);
            let total = h_lo + h_hi;
            a.push(at(diffusivity, i) * 2.0 / (h_lo * total));
            c.push(at(diffusivity, i) * 2.0 / (h_hi * total));
        }
        let spectral_radius = 2.0 * a.iter().zip(&c).map(|(a, c)| a + c).fold(0.0, f64::max);
        let max_dt_forward_euler = 2.0 / spectral_radius;
        let (stages, beta, speedup, coefs) = if rkc {
            let stages = match stages {
                Some(s) => s,
                None => rkc_stages_for(dt / max_dt_forward_euler, damping)?,
            };
            let beta = rkc_stability_boundary(stages, damping, 1e-6)?;
            if dt > beta / spectral_radius {
                bail!("dt={}s needs more than {stages} RKC stages (stable to {}s); raise stages or lower dt", general(dt, 3), general(beta / spectral_radius, 3));
            }
            (stages, beta, beta / 2.0 / stages as f64, Some(rkc_coefficients(stages, damping)?))
        } else {
            if dt > max_dt_forward_euler {
                bail!("dt={}s exceeds the forward-Euler stability limit {}s; use scheme='rkc' or kalast.tpm.implicit", general(dt, 3), general(max_dt_forward_euler, 3));
            }
            (1, 2.0, 1.0, None)
        };
        Ok(Self { dt, rkc, a, c, spectral_radius, max_dt_forward_euler, stages, beta, speedup, coefs, twodz: 2.0 * (z[1] - z[0]), nodes: n })
    }

    fn laplacian(&self, t: &[f64], out: &mut [f64]) {
        let n = self.nodes;
        for (col, o) in t.chunks_exact(n).zip(out.chunks_exact_mut(n - 2)) {
            for i in 1..n - 1 {
                o[i - 1] = self.a[i - 1] * (col[i - 1] - col[i]) + self.c[i - 1] * (col[i + 1] - col[i]);
            }
        }
    }

    /// The weights of the interior's stencil, the diffusivity in them: `D 2 / (h- (h- + h+))` and
    /// `D 2 / (h+ (h- + h+))`, a node between the first and the last each.
    pub fn stencil(&self) -> (&[f64], &[f64]) {
        (&self.a, &self.c)
    }

    fn boundaries(&self, t: &mut [f64], boundary: Boundary<'_>) -> Result<()> {
        let n = self.nodes;
        match boundary {
            Boundary::Given(v) => {
                for (f, col) in t.chunks_exact_mut(n).enumerate() {
                    col[0] = at(v, f);
                }
            }
            Boundary::Radiative { flux, se, conductivity, threshold, iterations } => {
                surface_newton(t, n, flux, se, conductivity, self.twodz, iterations, threshold)?;
            }
        }
        for col in t.chunks_exact_mut(n) {
            col[n - 1] = col[n - 2];
        }
        Ok(())
    }

    /// One step of `t` (`facets` rows of the nodes): a new array.
    pub fn step(&self, t: &[f64], boundary: Boundary<'_>) -> Result<Vec<f64>> {
        let n = self.nodes;
        let facets = columns_of(t, n)?;
        if let Boundary::Given(v) = boundary {
            one_or(v, facets, "surface temperature")?;
        }
        let mut out = t.to_vec();
        self.boundaries(&mut out, boundary)?;
        let mut lap = vec![0.0; facets * (n - 2)];
        let add = |y: &mut [f64], lap: &[f64], w: f64| {
            for (col, l) in y.chunks_exact_mut(n).zip(lap.chunks_exact(n - 2)) {
                for i in 1..n - 1 {
                    col[i] += w * l[i - 1];
                }
            }
        };
        let Some((first, mu, nu, tilde)) = &self.coefs else {
            self.laplacian(&out, &mut lap);
            add(&mut out, &lap, self.dt);
            self.boundaries(&mut out, boundary)?;
            return Ok(out);
        };
        // RKC: the boundary imposed again at every stage, the surface being algebraic, quasi-steady against the
        // flux, rather than something the stages integrate.
        let y0 = out;
        let mut before = y0.clone();
        let mut last = y0.clone();
        self.laplacian(&y0, &mut lap);
        add(&mut last, &lap, first * self.dt);
        self.boundaries(&mut last, boundary)?;
        for j in 2..=self.stages {
            let mut y: Vec<f64> = last.iter().zip(&before).map(|(l, b)| mu[j] * l + nu[j] * b).collect();
            self.laplacian(&last, &mut lap);
            add(&mut y, &lap, tilde[j] * self.dt);
            self.boundaries(&mut y, boundary)?;
            before = std::mem::replace(&mut last, y);
        }
        Ok(last)
    }
}

/// Backward Euler, Crank-Nicolson or BDF2 on node depths: `implicit.Solver`, the surface eliminated and the
/// interior a tridiagonal system over nodes 1 to the last, solved by elimination for every facet.
#[derive(Clone, Debug)]
pub struct Implicit {
    pub dt: f64,
    pub scheme: ImplicitScheme,
    pub theta: f64,
    a: Vec<f64>,
    c: Vec<f64>,
    w_old: f64,
    /// The interior's tridiagonal matrix after elimination: each row's divided pivot and upper coefficient.
    pivot: Vec<f64>,
    upper: Vec<f64>,
    lower: Vec<f64>,
    v: Vec<f64>,
    twodz: f64,
    nodes: usize,
    prev: Option<Vec<f64>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImplicitScheme {
    BackwardEuler,
    CrankNicolson,
    Bdf2,
}

impl Implicit {
    pub fn new(z: &[f64], diffusivity: &[f64], dt: f64, scheme: ImplicitScheme) -> Result<Self> {
        check_depths(z, 4)?;
        let n = z.len();
        if diffusivity.len() != 1 && diffusivity.len() != n {
            bail!("{} diffusivities for {n} nodes", diffusivity.len());
        }
        let theta = match scheme {
            ImplicitScheme::BackwardEuler => 1.0,
            ImplicitScheme::CrankNicolson => 0.5,
            ImplicitScheme::Bdf2 => 2.0 / 3.0,
        };
        let (mut a, mut c) = (vec![0.0; n], vec![0.0; n]);
        for i in 1..n - 1 {
            let (h_lo, h_hi) = (z[i] - z[i - 1], z[i + 1] - z[i]);
            let total = h_lo + h_hi;
            a[i] = 2.0 * at(diffusivity, i) / (h_lo * total);
            c[i] = 2.0 * at(diffusivity, i) / (h_hi * total);
        }
        let alpha = theta * dt;
        let w_old = if scheme == ImplicitScheme::CrankNicolson { (1.0 - theta) * dt } else { 0.0 };
        // Unknowns T_1 .. T_{n-1}, row k for node k + 1; the last row the adiabatic base T_{n-1} - T_{n-2} = 0.
        let m = n - 1;
        let (mut diag, mut upper, mut lower) = (vec![0.0; m], vec![0.0; m], vec![0.0; m]);
        for k in 0..m - 1 {
            diag[k] = 1.0 + alpha * a[k + 1] + alpha * c[k + 1];
            upper[k] = -alpha * c[k + 1];
            if k >= 1 {
                lower[k] = -alpha * a[k + 1];
            }
        }
        diag[m - 1] = 1.0;
        lower[m - 1] = -1.0;
        // Thomas's elimination once, for every right-hand side to come.
        let mut pivot = vec![0.0; m];
        let mut up = vec![0.0; m];
        pivot[0] = diag[0];
        for k in 1..m {
            up[k - 1] = upper[k - 1] / pivot[k - 1];
            pivot[k] = diag[k] - lower[k] * up[k - 1];
        }
        let mut solver = Self { dt, scheme, theta, a, c, w_old, pivot, upper: up, lower, v: Vec::new(), twodz: 2.0 * (z[1] - z[0]), nodes: n, prev: None };
        let mut unit = vec![0.0; m];
        unit[0] = alpha * solver.a[1];
        solver.solve(&mut unit);
        solver.v = unit;
        Ok(solver)
    }

    /// `x` overwritten with the interior system's solution for the right-hand side it holds.
    fn solve(&self, x: &mut [f64]) {
        let m = x.len();
        x[0] /= self.pivot[0];
        for k in 1..m {
            x[k] = (x[k] - self.lower[k] * x[k - 1]) / self.pivot[k];
        }
        for k in (0..m - 1).rev() {
            x[k] -= self.upper[k] * x[k + 1];
        }
    }

    /// `U` in `interior = U + T0 v`, for one column, into `known` (the nodes after the first).
    fn interior(&self, col: &[f64], prev: Option<&[f64]>, known: &mut [f64]) {
        let n = self.nodes;
        match (self.scheme, prev) {
            (ImplicitScheme::Bdf2, Some(p)) => {
                for i in 1..n {
                    known[i - 1] = (4.0 * col[i] - p[i]) / 3.0;
                }
            }
            _ => known.copy_from_slice(&col[1..]),
        }
        if self.w_old != 0.0 {
            for i in 1..n - 1 {
                known[i - 1] += self.w_old * (self.a[i] * (col[i - 1] - col[i]) + self.c[i] * (col[i + 1] - col[i]));
            }
        }
        known[n - 2] = 0.0;
        self.solve(known);
    }

    /// One step of `t` (`facets` rows of the nodes): a new array.
    pub fn step(&mut self, t: &[f64], boundary: Boundary<'_>) -> Result<Vec<f64>> {
        let n = self.nodes;
        let facets = columns_of(t, n)?;
        let prev = self.prev.as_deref();
        if let Some(p) = prev
            && p.len() != t.len()
            && p.len() != n
        {
            bail!("the step before had {} columns, this one {facets}: reset() between runs of different sizes", p.len() / n);
        }
        let column_before = |f: usize| prev.map(|p| if p.len() == n { p } else { &p[f * n..(f + 1) * n] });
        let m = n - 1;
        let mut u = vec![0.0; facets * m];
        for f in 0..facets {
            self.interior(&t[f * n..(f + 1) * n], column_before(f), &mut u[f * m..(f + 1) * m]);
        }
        let t0: Vec<f64> = match boundary {
            Boundary::Given(v) => {
                one_or(v, facets, "surface temperature")?;
                (0..facets).map(|f| at(v, f)).collect()
            }
            Boundary::Radiative { flux, se, conductivity, threshold, iterations } => {
                one_or(flux, facets, "flux")?;
                one_or(se, facets, "se")?;
                one_or(conductivity, facets, "conductivity")?;
                let mut t0: Vec<f64> = (0..facets).map(|f| t[f * n]).collect();
                // R(T0) = F + H - se T0^4 + G T0, with T1 = U1 + T0 v1 and T2 = U2 + T0 v2.
                let g: Vec<f64> = (0..facets).map(|f| at(conductivity, f) * (-3.0 + 4.0 * self.v[0] - self.v[1]) / self.twodz).collect();
                let constant: Vec<f64> = (0..facets).map(|f| at(flux, f) + at(conductivity, f) * (4.0 * u[f * m] - u[f * m + 1]) / self.twodz).collect();
                for _ in 0..iterations {
                    let (mut most, mut nan) = (0.0f64, false);
                    for f in 0..facets {
                        let set3 = at(se, f) * t0[f] * t0[f] * t0[f];
                        let fn_ = constant[f] - set3 * t0[f] + g[f] * t0[f];
                        let dfn = -4.0 * set3 + g[f];
                        let delta = fn_ / dfn;
                        t0[f] -= delta;
                        let d = delta.abs();
                        if d.is_nan() {
                            nan = true;
                        } else if d > most {
                            most = d;
                        }
                    }
                    if !nan && most < threshold {
                        break;
                    }
                }
                t0
            }
        };
        let mut out = vec![0.0; t.len()];
        for f in 0..facets {
            out[f * n] = t0[f];
            for k in 0..m {
                out[f * n + 1 + k] = u[f * m + k] + self.v[k] * t0[f];
            }
        }
        if self.scheme == ImplicitScheme::Bdf2 {
            self.prev = Some(t.to_vec());
        }
        Ok(out)
    }

    /// The weights of the interior's stencil, every node (none at the first and the last): `D 2 / (h- (h- + h+))`
    /// and `D 2 / (h+ (h- + h+))`.
    pub fn stencil(&self) -> (&[f64], &[f64]) {
        (&self.a, &self.c)
    }

    /// Forget the BDF2 history.
    pub fn reset(&mut self) {
        self.prev = None;
    }

    /// The temperatures of the step before, for BDF2: given, or `None` to forget them.
    pub fn set_history(&mut self, t: Option<Vec<f64>>) {
        self.prev = t;
    }

    pub fn history(&self) -> Option<&[f64]> {
        self.prev.as_deref()
    }

    /// The interior's response to a unit surface temperature.
    pub fn response(&self) -> &[f64] {
        &self.v
    }
}

/// heat1d's change of a property with depth between two layers: `p2 - (p2 - p1) exp(-z / H)`.
pub fn transition_layers(p1: f64, p2: f64, h: f64, z: f64) -> f64 {
    p2 - (p2 - p1) * (-z / h).exp()
}

/// `k (1 + r T^3)`, the conductivity with its radiative part (Mitchell & de Pater 1994, heat1d).
pub fn conductivity_law(k: f64, t: f64, r: f64) -> f64 {
    k * (1.0 + r * t.powf(3.0))
}

/// The polynomial `c` of `t`, highest power first (as numpy's `polyval`).
pub fn polynomial(c: &[f64], t: f64) -> f64 {
    c.iter().fold(0.0, |acc, &v| acc * t + v)
}

/// heat1d's explicit step of one column's interior from `alpha`, `beta` and `rho c`.
pub fn heat1d_step(t: &[f64], rho: &[f64], cap: &[f64], a: &[f64], b: &[f64], dt: f64) -> Result<Vec<f64>> {
    let n = t.len();
    if n < 3 || rho.len() != n || cap.len() != n || a.len() != n - 2 || b.len() != n - 2 {
        bail!("a column of {n} temperatures wants {n} densities and heat capacities and {} alphas and betas", n.saturating_sub(2));
    }
    Ok((1..n - 1).map(|i| t[i] + dt / (rho[i] * cap[i]) * (a[i - 1] * t[i - 1] - (a[i - 1] + b[i - 1]) * t[i] + b[i - 1] * t[i + 1])).collect())
}

/// The surface balance with `k(T)`, `F - sigma e T^4 + k(T) (-T2 + 4 T1 - 3 T) / (2 dx)`, and its derivative.
pub fn newton_law_fn(t: f64, f: f64, e: f64, k: f64, t1: f64, t2: f64, r: f64, dx: f64) -> f64 {
    f - sigma() * e * t.powf(4.0) + conductivity_law(k, t, r) * (-t2 + 4.0 * t1 - 3.0 * t) / (2.0 * dx)
}

pub fn newton_law_dfn(t: f64, e: f64, k: f64, t1: f64, t2: f64, r: f64, dx: f64) -> f64 {
    -4.0 * sigma() * e * t.powf(3.0) + 3.0 * k * r * (t * t) * (-t2 + 4.0 * t1 - 3.0 * t) / (2.0 * dx) - 3.0 * conductivity_law(k, t, r) / (2.0 * dx)
}

#[cfg(feature = "python")]
pub(crate) mod py {
    use numpy::{IntoPyArray, PyArray1, PyArrayMethods, PyReadonlyArray1, PyReadwriteArray2, PyUntypedArrayMethods};
    use pyo3::prelude::*;

    use super::super::core::py::value_error;
    use super::{Boundary, ImplicitScheme};

    pub(crate) fn floats(v: &Bound<'_, PyAny>) -> PyResult<Vec<f64>> {
        if let Ok(x) = v.extract::<f64>() {
            return Ok(vec![x]);
        }
        let a = v.py().import("numpy")?.call_method1("ascontiguousarray", (v, "float64"))?;
        let a = a.call_method0("ravel")?;
        Ok(a.extract::<numpy::PyReadonlyArray1<'_, f64>>()?.as_slice()?.to_vec())
    }

    /// A `(facets, nodes)` array as a flat copy in double precision, and its shape.
    fn grid(v: &Bound<'_, PyAny>) -> PyResult<(Vec<f64>, usize, usize, bool)> {
        let np = v.py().import("numpy")?;
        let a = np.call_method1("asarray", (v, "float64"))?;
        let ndim: usize = a.getattr("ndim")?.extract()?;
        let shape: Vec<usize> = a.getattr("shape")?.extract()?;
        let (facets, nodes, single) = match ndim {
            1 => (1, shape[0], true),
            2 => (shape[0], shape[1], false),
            _ => return Err(pyo3::exceptions::PyValueError::new_err("temperatures are (nodes,) or (facets, nodes)")),
        };
        let flat = np.call_method1("ascontiguousarray", (a.call_method0("ravel")?, "float64"))?;
        Ok((flat.extract::<numpy::PyReadonlyArray1<'_, f64>>()?.as_slice()?.to_vec(), facets, nodes, single))
    }

    fn back<'py>(py: Python<'py>, flat: Vec<f64>, facets: usize, nodes: usize, single: bool) -> PyResult<Bound<'py, PyAny>> {
        let a = PyArray1::from_vec(py, flat);
        if single { Ok(a.into_any()) } else { Ok(a.reshape([facets, nodes])?.into_any()) }
    }

    #[pyfunction]
    #[pyo3(signature = (d, m=10.0, n=5.0, b=20.0))]
    pub fn column<'py>(py: Python<'py>, d: f64, m: f64, n: f64, b: f64) -> PyResult<Bound<'py, PyArray1<f64>>> {
        Ok(super::column(d, m, n, b).map_err(value_error)?.into_pyarray(py))
    }

    #[pyfunction]
    pub fn coefficients<'py>(py: Python<'py>, z: PyReadonlyArray1<'_, f64>, dt: f64) -> PyResult<(Bound<'py, PyArray1<f64>>, Bound<'py, PyArray1<f64>>)> {
        let (lo, hi) = super::coefficients(z.as_slice()?, dt).map_err(value_error)?;
        Ok((lo.into_pyarray(py), hi.into_pyarray(py)))
    }

    #[pyfunction]
    pub fn uniform_coefficients<'py>(py: Python<'py>, z: PyReadonlyArray1<'_, f64>, dt: f64) -> PyResult<Bound<'py, PyArray1<f64>>> {
        Ok(super::uniform_coefficients(z.as_slice()?, dt).map_err(value_error)?.into_pyarray(py))
    }

    #[pyfunction]
    #[pyo3(signature = (z, diffusivity, s=0.5))]
    pub fn max_dt(z: PyReadonlyArray1<'_, f64>, diffusivity: f64, s: f64) -> PyResult<f64> {
        super::max_dt(z.as_slice()?, diffusivity, s).map_err(value_error)
    }

    /// The radiative surface balance for every facet, in place in column 0 of `temperature`, `(facets, nodes)`:
    /// on the array itself when it is contiguous double precision, through a copy otherwise.
    #[pyfunction]
    #[pyo3(signature = (temperature, flux, se, conductivity, twodz, max_iter=100, threshold=0.1))]
    #[allow(clippy::too_many_arguments)]
    pub fn surface_newton(temperature: &Bound<'_, PyAny>, flux: &Bound<'_, PyAny>, se: &Bound<'_, PyAny>, conductivity: &Bound<'_, PyAny>, twodz: f64, max_iter: usize, threshold: f64) -> PyResult<()> {
        let (flux, se, k) = (floats(flux)?, floats(se)?, floats(conductivity)?);
        // In place only when C-ordered: rust-numpy's slice takes a Fortran-ordered array too, in its memory's order,
        // which read as rows of `nodes` scrambles the columns (a DataFrame's `to_numpy()` is one). Else a copy.
        if let Ok(mut a) = temperature.extract::<PyReadwriteArray2<'_, f64>>()
            && a.is_c_contiguous()
        {
            let nodes = a.shape()[1];
            if let Ok(t) = a.as_slice_mut() {
                return super::surface_newton(t, nodes, &flux, &se, &k, twodz, max_iter, threshold).map_err(value_error);
            }
        }
        let (mut t, _, nodes, _) = grid(temperature)?;
        super::surface_newton(&mut t, nodes, &flux, &se, &k, twodz, max_iter, threshold).map_err(value_error)?;
        write_column0(temperature, &t, nodes)
    }

    fn write_column0(temperature: &Bound<'_, PyAny>, t: &[f64], nodes: usize) -> PyResult<()> {
        let py = temperature.py();
        let first: Vec<f64> = t.chunks_exact(nodes).map(|c| c[0]).collect();
        let column = PyArray1::from_vec(py, first);
        temperature.set_item((pyo3::types::PySlice::full(py), 0), column)
    }

    /// One explicit step of every column's interior, in place, `temperature` `(facets, nodes)`: on the array itself
    /// when it is contiguous double precision, through a copy otherwise.
    #[pyfunction]
    #[pyo3(signature = (temperature, diffusivity, lo, hi=None))]
    pub fn conduction_step(temperature: &Bound<'_, PyAny>, diffusivity: &Bound<'_, PyAny>, lo: &Bound<'_, PyAny>, hi: Option<&Bound<'_, PyAny>>) -> PyResult<()> {
        let (d, lo) = (floats(diffusivity)?, floats(lo)?);
        let hi = hi.map(floats).transpose()?;
        // In place only when C-ordered: rust-numpy's slice takes a Fortran-ordered array too, in its memory's order,
        // which read as rows of `nodes` scrambles the columns (a DataFrame's `to_numpy()` is one). Else a copy.
        if let Ok(mut a) = temperature.extract::<PyReadwriteArray2<'_, f64>>()
            && a.is_c_contiguous()
        {
            let nodes = a.shape()[1];
            if let Ok(t) = a.as_slice_mut() {
                return super::conduction_step(t, nodes, &d, &lo, hi.as_deref()).map_err(value_error);
            }
        }
        let (mut t, _, nodes, _) = grid(temperature)?;
        super::conduction_step(&mut t, nodes, &d, &lo, hi.as_deref()).map_err(value_error)?;
        let np = temperature.py().import("numpy")?;
        let shaped = np.call_method1("reshape", (PyArray1::from_vec(temperature.py(), t), temperature.getattr("shape")?))?;
        temperature.set_item(pyo3::types::PySlice::full(temperature.py()), shaped)
    }

    #[pyfunction]
    #[pyo3(signature = (s, damping=2.0/13.0))]
    #[allow(clippy::type_complexity)]
    pub fn rkc_coefficients<'py>(py: Python<'py>, s: usize, damping: f64) -> PyResult<(f64, Bound<'py, PyArray1<f64>>, Bound<'py, PyArray1<f64>>, Bound<'py, PyArray1<f64>>)> {
        let (first, mu, nu, tilde) = super::rkc_coefficients(s, damping).map_err(value_error)?;
        Ok((first, mu.into_pyarray(py), nu.into_pyarray(py), tilde.into_pyarray(py)))
    }

    #[pyfunction]
    #[pyo3(signature = (s, damping=2.0/13.0, tol=1e-6))]
    pub fn rkc_stability_boundary(s: usize, damping: f64, tol: f64) -> PyResult<f64> {
        super::rkc_stability_boundary(s, damping, tol).map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(e.to_string()))
    }

    #[pyfunction]
    #[pyo3(signature = (speedup, damping=2.0/13.0))]
    pub fn rkc_stages_for(speedup: f64, damping: f64) -> PyResult<usize> {
        super::rkc_stages_for(speedup, damping).map_err(|e| {
            let text = e.to_string();
            if text.starts_with("no stability boundary") { pyo3::exceptions::PyRuntimeError::new_err(text) } else { value_error(e) }
        })
    }

    fn boundary_values(surface: Option<&Bound<'_, PyAny>>, flux: Option<&Bound<'_, PyAny>>, se: Option<&Bound<'_, PyAny>>, conductivity: Option<&Bound<'_, PyAny>>) -> PyResult<(Vec<f64>, Vec<f64>, Vec<f64>, bool)> {
        match surface {
            Some(s) => Ok((floats(s)?, Vec::new(), Vec::new(), true)),
            None => {
                let need = |v: Option<&Bound<'_, PyAny>>, name: &str| v.map(floats).transpose()?.ok_or_else(|| pyo3::exceptions::PyValueError::new_err(format!("{name} is needed for the radiative balance")));
                Ok((need(flux, "flux")?, need(se, "se")?, need(conductivity, "conductivity")?, false))
            }
        }
    }

    /// Forward Euler or RKC on node depths, every facet's column at once: what `kalast.tpm.explicit.Solver` runs.
    #[pyclass(module = "kalast._rs.tpm.nodes")]
    pub struct Explicit {
        inner: super::Explicit,
    }

    #[pymethods]
    impl Explicit {
        #[new]
        #[pyo3(signature = (z, diffusivity, dt, rkc=false, stages=None, damping=2.0/13.0))]
        fn new(z: PyReadonlyArray1<'_, f64>, diffusivity: &Bound<'_, PyAny>, dt: f64, rkc: bool, stages: Option<usize>, damping: f64) -> PyResult<Self> {
            super::Explicit::new(z.as_slice()?, &floats(diffusivity)?, dt, rkc, stages, damping).map(|inner| Self { inner }).map_err(value_error)
        }

        #[getter]
        fn spectral_radius(&self) -> f64 {
            self.inner.spectral_radius
        }
        #[getter]
        fn max_dt_forward_euler(&self) -> f64 {
            self.inner.max_dt_forward_euler
        }
        #[getter]
        fn stages(&self) -> usize {
            self.inner.stages
        }
        #[getter]
        fn beta(&self) -> f64 {
            self.inner.beta
        }
        #[getter]
        fn speedup(&self) -> f64 {
            self.inner.speedup
        }

        /// One step: the surface `surface` (K) given, or the radiative balance from `flux`, `se`, `conductivity`.
        #[pyo3(signature = (temperature, surface=None, flux=None, se=None, conductivity=None, threshold=0.1))]
        #[allow(clippy::too_many_arguments)]
        fn step<'py>(&self, py: Python<'py>, temperature: &Bound<'py, PyAny>, surface: Option<&Bound<'py, PyAny>>, flux: Option<&Bound<'py, PyAny>>, se: Option<&Bound<'py, PyAny>>, conductivity: Option<&Bound<'py, PyAny>>, threshold: f64) -> PyResult<Bound<'py, PyAny>> {
            let (t, facets, nodes, single) = grid(temperature)?;
            let (a, b, c, given) = boundary_values(surface, flux, se, conductivity)?;
            let boundary = if given { Boundary::Given(&a) } else { Boundary::Radiative { flux: &a, se: &b, conductivity: &c, threshold, iterations: 100 } };
            back(py, self.inner.step(&t, boundary).map_err(value_error)?, facets, nodes, single)
        }

        /// `D 2 / (h- (h- + h+))` a node between the first and the last.
        #[getter]
        fn a<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray1<f64>> {
            self.inner.stencil().0.to_vec().into_pyarray(py)
        }

        /// `D 2 / (h+ (h- + h+))` a node between the first and the last.
        #[getter]
        fn c<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray1<f64>> {
            self.inner.stencil().1.to_vec().into_pyarray(py)
        }
    }

    /// Backward Euler, Crank-Nicolson or BDF2 on node depths, every facet's column at once: what
    /// `kalast.tpm.implicit.Solver` runs.
    #[pyclass(module = "kalast._rs.tpm.nodes")]
    pub struct Implicit {
        inner: super::Implicit,
    }

    #[pymethods]
    impl Implicit {
        #[new]
        #[pyo3(signature = (z, diffusivity, dt, scheme="backward-euler"))]
        fn new(z: PyReadonlyArray1<'_, f64>, diffusivity: &Bound<'_, PyAny>, dt: f64, scheme: &str) -> PyResult<Self> {
            let s = match scheme {
                "backward-euler" => ImplicitScheme::BackwardEuler,
                "crank-nicolson" => ImplicitScheme::CrankNicolson,
                "bdf2" => ImplicitScheme::Bdf2,
                _ => return Err(pyo3::exceptions::PyValueError::new_err(format!("scheme must be one of ('backward-euler', 'crank-nicolson', 'bdf2'), got {scheme:?}"))),
            };
            super::Implicit::new(z.as_slice()?, &floats(diffusivity)?, dt, s).map(|inner| Self { inner }).map_err(value_error)
        }

        #[getter]
        fn theta(&self) -> f64 {
            self.inner.theta
        }

        /// The interior's response to a unit surface temperature.
        #[getter]
        fn v<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray1<f64>> {
            self.inner.response().to_vec().into_pyarray(py)
        }

        /// One step: the surface `surface` (K) given, or the radiative balance from `flux`, `se`, `conductivity`.
        #[pyo3(signature = (temperature, surface=None, flux=None, se=None, conductivity=None, threshold=0.1, max_iter=100))]
        #[allow(clippy::too_many_arguments)]
        fn step<'py>(&mut self, py: Python<'py>, temperature: &Bound<'py, PyAny>, surface: Option<&Bound<'py, PyAny>>, flux: Option<&Bound<'py, PyAny>>, se: Option<&Bound<'py, PyAny>>, conductivity: Option<&Bound<'py, PyAny>>, threshold: f64, max_iter: usize) -> PyResult<Bound<'py, PyAny>> {
            let (t, facets, nodes, single) = grid(temperature)?;
            let (a, b, c, given) = boundary_values(surface, flux, se, conductivity)?;
            let boundary = if given { Boundary::Given(&a) } else { Boundary::Radiative { flux: &a, se: &b, conductivity: &c, threshold, iterations: max_iter } };
            back(py, self.inner.step(&t, boundary).map_err(value_error)?, facets, nodes, single)
        }

        /// `D 2 / (h- (h- + h+))` every node, 0 at the first and the last.
        #[getter]
        fn a<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray1<f64>> {
            self.inner.stencil().0.to_vec().into_pyarray(py)
        }

        /// `D 2 / (h+ (h- + h+))` every node, 0 at the first and the last.
        #[getter]
        fn c<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray1<f64>> {
            self.inner.stencil().1.to_vec().into_pyarray(py)
        }

        fn reset(&mut self) {
            self.inner.reset();
        }

        /// The temperatures of the step before, for BDF2, `(facets, nodes)` flat, or `None`.
        #[getter]
        fn history<'py>(&self, py: Python<'py>) -> Option<Bound<'py, PyArray1<f64>>> {
            self.inner.history().map(|h| h.to_vec().into_pyarray(py))
        }

        /// Give the step before, for BDF2; `None` to forget it.
        fn set_history(&mut self, t: Option<&Bound<'_, PyAny>>) -> PyResult<()> {
            let t = t.filter(|t| !t.is_none()).map(|t| grid(t).map(|g| g.0)).transpose()?;
            self.inner.set_history(t);
            Ok(())
        }
    }

    /// The common length of arguments that are each one value or one each.
    fn common(args: &[&[f64]]) -> PyResult<usize> {
        let n = args.iter().map(|a| a.len()).max().unwrap_or(0);
        if args.iter().any(|a| a.len() != 1 && a.len() != n) {
            return Err(pyo3::exceptions::PyValueError::new_err(format!("arguments of {:?} values: one, or {n} each", args.iter().map(|a| a.len()).collect::<Vec<_>>())));
        }
        Ok(n)
    }

    fn one(v: &[f64], i: usize) -> f64 {
        if v.len() == 1 { v[0] } else { v[i] }
    }

    /// `p2 - (p2 - p1) exp(-z / H)`, each argument one value or one each.
    #[pyfunction]
    pub fn transition_layers<'py>(py: Python<'py>, p1: &Bound<'_, PyAny>, p2: &Bound<'_, PyAny>, h: &Bound<'_, PyAny>, z: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyArray1<f64>>> {
        let (p1, p2, h, z) = (floats(p1)?, floats(p2)?, floats(h)?, floats(z)?);
        let n = common(&[&p1, &p2, &h, &z])?;
        Ok((0..n).map(|i| super::transition_layers(one(&p1, i), one(&p2, i), one(&h, i), one(&z, i))).collect::<Vec<_>>().into_pyarray(py))
    }

    /// `k (1 + r T^3)`, each argument one value or one each.
    #[pyfunction]
    pub fn conductivity_law<'py>(py: Python<'py>, k: &Bound<'_, PyAny>, t: &Bound<'_, PyAny>, r: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyArray1<f64>>> {
        let (k, t, r) = (floats(k)?, floats(t)?, floats(r)?);
        let n = common(&[&k, &t, &r])?;
        Ok((0..n).map(|i| super::conductivity_law(one(&k, i), one(&t, i), one(&r, i))).collect::<Vec<_>>().into_pyarray(py))
    }

    /// The polynomial `c` (highest power first) at each temperature.
    #[pyfunction]
    pub fn polynomial<'py>(py: Python<'py>, c: PyReadonlyArray1<'_, f64>, t: PyReadonlyArray1<'_, f64>) -> PyResult<Bound<'py, PyArray1<f64>>> {
        let c = c.as_slice()?;
        Ok(t.as_slice()?.iter().map(|&t| super::polynomial(c, t)).collect::<Vec<_>>().into_pyarray(py))
    }

    #[pyfunction]
    #[allow(clippy::too_many_arguments)]
    pub fn heat1d_step<'py>(py: Python<'py>, t: PyReadonlyArray1<'_, f64>, rho: PyReadonlyArray1<'_, f64>, cap: PyReadonlyArray1<'_, f64>, a: PyReadonlyArray1<'_, f64>, b: PyReadonlyArray1<'_, f64>, dt: f64) -> PyResult<Bound<'py, PyArray1<f64>>> {
        Ok(super::heat1d_step(t.as_slice()?, rho.as_slice()?, cap.as_slice()?, a.as_slice()?, b.as_slice()?, dt).map_err(value_error)?.into_pyarray(py))
    }

    /// heat1d's surface balance with `k(T)`, each argument one value or one each.
    #[pyfunction]
    #[allow(clippy::too_many_arguments)]
    pub fn newton_law_fn<'py>(py: Python<'py>, t: &Bound<'_, PyAny>, f: &Bound<'_, PyAny>, e: &Bound<'_, PyAny>, k: &Bound<'_, PyAny>, t1: &Bound<'_, PyAny>, t2: &Bound<'_, PyAny>, r: &Bound<'_, PyAny>, dx: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyArray1<f64>>> {
        let v: Vec<Vec<f64>> = [t, f, e, k, t1, t2, r, dx].iter().map(|a| floats(a)).collect::<PyResult<_>>()?;
        let n = common(&v.iter().map(|a| a.as_slice()).collect::<Vec<_>>())?;
        let x = |j: usize, i: usize| one(&v[j], i);
        Ok((0..n).map(|i| super::newton_law_fn(x(0, i), x(1, i), x(2, i), x(3, i), x(4, i), x(5, i), x(6, i), x(7, i))).collect::<Vec<_>>().into_pyarray(py))
    }

    /// Its derivative in `T`, each argument one value or one each.
    #[pyfunction]
    #[allow(clippy::too_many_arguments)]
    pub fn newton_law_dfn<'py>(py: Python<'py>, t: &Bound<'_, PyAny>, e: &Bound<'_, PyAny>, k: &Bound<'_, PyAny>, t1: &Bound<'_, PyAny>, t2: &Bound<'_, PyAny>, r: &Bound<'_, PyAny>, dx: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyArray1<f64>>> {
        let v: Vec<Vec<f64>> = [t, e, k, t1, t2, r, dx].iter().map(|a| floats(a)).collect::<PyResult<_>>()?;
        let n = common(&v.iter().map(|a| a.as_slice()).collect::<Vec<_>>())?;
        let x = |j: usize, i: usize| one(&v[j], i);
        Ok((0..n).map(|i| super::newton_law_dfn(x(0, i), x(1, i), x(2, i), x(3, i), x(4, i), x(5, i), x(6, i))).collect::<Vec<_>>().into_pyarray(py))
    }

    #[allow(unused_imports)]
    use PyArrayMethods as _;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_implicit_solve_is_the_tridiagonal_system() {
        // A column whose exact one-step answer is known: the steady linear profile stays put under any scheme.
        let z: Vec<f64> = (0..12).map(|i| 0.01 * (i as f64).powf(1.3)).collect();
        for scheme in [ImplicitScheme::BackwardEuler, ImplicitScheme::CrankNicolson, ImplicitScheme::Bdf2] {
            let mut s = Implicit::new(&z, &[1e-6], 100.0, scheme).unwrap();
            let t = vec![250.0; 12];
            let out = s.step(&t, Boundary::Given(&[250.0])).unwrap();
            assert!(out.iter().all(|v| (v - 250.0).abs() < 1e-10), "{scheme:?}: {out:?}");
        }
    }

    #[test]
    fn rkc_stages_reach_as_far_as_they_should() {
        // About 2 s^2 for damped first-order RKC: 2 for one stage.
        assert!((rkc_stability_boundary(1, 2.0 / 13.0, 1e-9).unwrap() - 2.0).abs() < 1e-6);
        for s in [2, 5, 10] {
            let beta = rkc_stability_boundary(s, 2.0 / 13.0, 1e-6).unwrap();
            assert!(beta > 1.8 * (s * s) as f64 && beta < 2.0 * (s * s) as f64, "{s}: {beta}");
        }
    }

    #[test]
    fn heat1d_s_column_starts_where_it_should() {
        let z = column(0.1, 10.0, 5.0, 20.0).unwrap();
        assert_eq!(z[0], 0.0);
        assert!((z[1] - 0.01 * 1.2).abs() < 1e-15);
        assert!(*z.last().unwrap() >= 2.0);
    }
}
