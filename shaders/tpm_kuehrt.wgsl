// Kuehrt's roughness correction on the GPU: what `tpm::roughness::Crater::correction` computes, one thread an
// item, in single precision. A facet with spherical craters at instantaneous equilibrium, against a flat one: the
// ratio of what each sends toward the detector. `src/tpm/roughness.rs` has the model and its lineage.
//
// An item is three angles (incidence, emission, the angle between the two directions' projections on the facet)
// when `from_normals` is 0, or a facet's normal with the Sun's and the detector's directions in `p` when it is 1.
//
// A second entry, `observed`, gives what each facet sends toward an observer in a band, as a pixel sees it
// (`tpm::observe::observed` on the CPU): the band radiance of its temperature, times the correction where the
// surface is rough and the emission under its bound, weighted by the facet's lit share, plus the sunlight it
// reflects.

struct Params {
    sun: vec3<f32>,
    gamma: f32,
    det: vec3<f32>,
    density: f32,
    emissivity: f32,
    albedo: f32,
    // The sunlight absorbed at the body, (1 - A) S / rh^2 (W/m2).
    absorbed: f32,
    wavelength: f32,
    n_items: u32,
    stride: u32,
    ntheta: u32,
    nphi: u32,
    from_normals: u32,
    sigma: f32,
    // `observed` alone, from here. Whether the surface is rough: 0 for no correction.
    rough: u32,
    // Whether `lit` is read: 0 for every facet lit.
    lit_on: u32,
    // Values a facet in `thermal`, and the one read.
    band_stride: u32,
    band: u32,
    // 0 for one reflectance for all, 1 for one a facet.
    refl_stride: u32,
    // The Sun's irradiance in the band at the body (W/m2): 0 for no reflected sunlight.
    irradiance: f32,
    // The cosines of the largest emission and incidence angles the correction is applied at.
    cos_max_emission: f32,
    cos_max_incidence: f32,
    _pad0: f32,
    _pad1: f32,
};

@group(0) @binding(0) var<uniform> p: Params;
// Three an item: the angles, or a normal.
@group(0) @binding(1) var<storage, read> items: array<f32>;
// The correction, one an item; or, from `observed`, the radiance a pixel sees of each facet.
@group(0) @binding(2) var<storage, read_write> out: array<f32>;
// `observed` alone. Each facet's band radiance from its temperature, `band_stride` values a facet.
@group(0) @binding(3) var<storage, read> thermal: array<f32>;
// Each facet's lit share.
@group(0) @binding(4) var<storage, read> lit: array<f32>;
// Each facet's reflectance in the band, or one for all.
@group(0) @binding(5) var<storage, read> reflectance: array<f32>;
// The threads that ran to their end, a count a block of 1024 (`gpu::Tally`), counted by workgroup: each thread that
// ran to its end adds itself to `tally_here`, and the workgroup's first adds the workgroup's count after a barrier,
// so that a pass the system cut short is told by its count.
@group(0) @binding(6) var<storage, read_write> tally: array<atomic<u32>>;
var<workgroup> tally_here: atomic<u32>;

const PI: f32 = 3.14159265358979;

// Planck's radiance (W/m2/m/sr); zero where the exponent runs past what a float holds.
fn planck(t: f32) -> f32 {
    if (t <= 0.0) {
        return 0.0;
    }
    let x = 1.438769e-2 / (p.wavelength * t);
    if (x >= 80.0) {
        return 0.0;
    }
    let l2 = p.wavelength * p.wavelength;
    return 1.191e-16 / (l2 * l2 * p.wavelength) / (exp(x) - 1.0);
}

fn cos_between(a: vec3<f32>, b: vec3<f32>) -> f32 {
    let n = length(a) * length(b);
    if (n == 0.0) {
        return 1.0;
    }
    return clamp(dot(a, b) / n, -1.0, 1.0);
}

fn flat_flux(sun: f32, det: f32) -> f32 {
    let t = pow(p.absorbed * max(cos(sun), 0.0) / (p.emissivity * p.sigma), 0.25);
    return p.emissivity * max(cos(det), 0.0) * planck(t);
}

// The crater's flux toward the detector, the trapezium in phi over the trapezium in theta, as the CPU takes it.
fn crater_flux(sun: f32, det: f32, psi: f32) -> f32 {
    let half = p.gamma / 2.0;
    let c = pow(sin(p.gamma / 4.0), 2.0);
    let z_rim = -cos(half);
    let e = p.emissivity;
    let a = p.albedo;
    let rsun = vec3<f32>(sin(sun), 0.0, cos(sun));
    let rdet = vec3<f32>(sin(det) * cos(psi), sin(det) * sin(psi), cos(det));
    // The crater's own light on every node, the same everywhere: its share of the sunlight and of the crater's
    // radiation, and what its nodes reflect toward the detector.
    let mean_field = cos(sun) * c * (e + a * (1.0 - c)) / (1.0 - a * c);
    let reflected = cos(det) * (1.0 - e) * c * (1.0 - c) / (1.0 - c * (1.0 - e));
    var outer = 0.0;
    for (var i = 0u; i < p.nphi; i++) {
        let phi = 2.0 * PI * f32(i) / f32(p.nphi - 1u);
        var inner = 0.0;
        for (var j = 0u; j < p.ntheta; j++) {
            let theta = half * f32(j) / f32(p.ntheta - 1u);
            let rpoi = vec3<f32>(sin(theta) * cos(phi), sin(theta) * sin(phi), -cos(theta));
            var cos_sun_local = cos_between(rpoi, -rsun);
            var cos_det_local = cos_between(rpoi, -rdet);
            if (rpoi.z - 2.0 * cos_between(rpoi, rdet) * rdet.z <= z_rim) {
                cos_det_local = 0.0;
            }
            if (rpoi.z - 2.0 * cos_between(rpoi, rsun) * rsun.z <= z_rim) {
                cos_sun_local = 0.0;
            }
            let t = pow(p.absorbed * (cos_sun_local + mean_field) / (e * p.sigma), 0.25);
            var w = 1.0;
            if (j == 0u || j == p.ntheta - 1u) {
                w = 0.5;
            }
            inner += w * e * planck(t) * sin(theta) * (cos_det_local + reflected);
        }
        inner *= half / f32(p.ntheta - 1u);
        var w = 1.0;
        if (i == 0u || i == p.nphi - 1u) {
            w = 0.5;
        }
        outer += w * inner;
    }
    outer *= 2.0 * PI / f32(p.nphi - 1u);
    return outer / (PI * pow(sin(half), 2.0));
}

fn angles_of(n: vec3<f32>) -> vec3<f32> {
    let nn = normalize(n);
    let s = normalize(p.sun);
    let d = normalize(p.det);
    let cs = dot(nn, s);
    let cd = dot(nn, d);
    let sp = s - cs * nn;
    let dp = d - cd * nn;
    let ls = length(sp);
    let ld = length(dp);
    var psi = 0.0;
    if (ls >= 1e-6 && ld >= 1e-6) {
        psi = acos(clamp(dot(sp, dp) / (ls * ld), -1.0, 1.0));
    }
    return vec3<f32>(acos(clamp(cs, -1.0, 1.0)), acos(clamp(cd, -1.0, 1.0)), psi);
}

// The correction for the angles `g` (incidence, emission, psi): `Crater::correction`'s first value.
fn ratio(g: vec3<f32>) -> f32 {
    let sun = g.x;
    let det = g.y;
    var psi = g.z;
    if (p.gamma == 0.0) {
        return 1.0;
    }
    if (det == 0.0 && sun == 0.0) {
        psi = 0.0;
    }
    // Past the horizon nothing is emitted toward the detector nor absorbed: no correction.
    if (cos(det) <= 1e-6 || cos(sun) <= 1e-6) {
        return 1.0;
    }
    let flat = flat_flux(sun, det);
    let reference = flat_flux(0.0, 0.0);
    if (flat <= 1e-7 * reference) {
        return 1.0;
    }
    let r = (p.density * crater_flux(sun, det, psi) + (1.0 - p.density) * flat) / flat;
    if (r != r || r > 3.0e38 || r == 0.0) {
        return 1.0;
    }
    return r;
}

fn correction_counted(gid: vec3<u32>) -> bool {
    let k = gid.y * p.stride + gid.x;
    if (k >= p.n_items) {
        return false;
    }
    var g = vec3<f32>(items[3u * k], items[3u * k + 1u], items[3u * k + 2u]);
    if (p.from_normals == 1u) {
        g = angles_of(g);
    }
    out[k] = ratio(g);
    return true;
}

@compute @workgroup_size(64)
fn correction(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (correction_counted(gid)) {
        atomicAdd(&tally_here, 1u);
    }
    workgroupBarrier();
    if (tally_li == 0u) {
        let ran = atomicLoad(&tally_here);
        if (ran > 0u) {
            atomicAdd(&tally[(tally_wid.y * tally_nwg.x + tally_wid.x) >> 4u], ran);
        }
    }
}

// What facet `k` sends toward the observer in the band, as a pixel sees it: `R L + rho E mu0 lit / pi`, `L` the
// band radiance of its temperature, `R` the correction where the surface is rough and the emission and the
// incidence under their bounds, and the sunlight a Lambertian facet of reflectance `rho` sends back.
fn observed_counted(gid: vec3<u32>) -> bool {
    let k = gid.y * p.stride + gid.x;
    if (k >= p.n_items) {
        return false;
    }
    let g = angles_of(vec3<f32>(items[3u * k], items[3u * k + 1u], items[3u * k + 2u]));
    var r = 1.0;
    if (p.rough == 1u && cos(g.y) > p.cos_max_emission && cos(g.x) > p.cos_max_incidence) {
        r = ratio(g);
        // The ratio is a crater's in sunlight: a facet in shadow takes none of it, `1 + s (C - 1)`.
        if (p.lit_on == 1u) {
            r = 1.0 + lit[k] * (r - 1.0);
        }
    }
    var v = r * thermal[k * p.band_stride + p.band];
    if (p.irradiance > 0.0) {
        var share = 1.0;
        if (p.lit_on == 1u) {
            share = lit[k];
        }
        v += reflectance[k * p.refl_stride] * p.irradiance * max(cos(g.x), 0.0) * share / PI;
    }
    out[k] = v;
    return true;
}

@compute @workgroup_size(64)
fn observed(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (observed_counted(gid)) {
        atomicAdd(&tally_here, 1u);
    }
    workgroupBarrier();
    if (tally_li == 0u) {
        let ran = atomicLoad(&tally_here);
        if (ran > 0u) {
            atomicAdd(&tally[(tally_wid.y * tally_nwg.x + tally_wid.x) >> 4u], ran);
        }
    }
}
