// Roughness in the boundary condition on the GPU: the twin of `tpm::relief::ReliefColumns`. A random relief of
// triangles under each facet (Senshu et al. 2022), each triangle with a column of layers that a `GpuStepper` steps.
// One thread a triangle of a facet, except `radiance`, one a facet. The module's text in `src/tpm/relief.rs` has
// the equations; here in single precision.
//
// A step: `sunlit` writes for each triangle what it absorbs of the direct sunlight and the two radiosities'
// sources (the sunlight it scatters first, and its thermal emission); `seed` and `bounce` follow the radiosities
// to every order where asked (`x = x0 + c V x`, both at once, `c` the albedo for the scattered light and `1 - e`
// for the thermal); `absorb` adds what each triangle takes of the others and of the sky, into the stepper's
// fluxes. For what an observer sees, `emit` writes each triangle's radiance, `seed` and `bounce` add what it
// reflects, and `radiance` sums what each facet shows of its relief.

struct Params {
    // The Sun's direction in the body's frame for the step, or the observer's for `radiance`.
    dir_x: f32,
    dir_y: f32,
    dir_z: f32,
    // The sunlight at the body (W/m2).
    flux: f32,
    n_facets: u32,
    n_elements: u32,
    samples: u32,
    azimuths: u32,
    // Width of the dispatch grid in threads.
    stride: u32,
    has_incoming: u32,
    // The albedo's law (`core::Laws`): `A(i) = A0 + a (i / 45 deg)^3 + b (i / 90 deg)^8`, or Lommel-Seeliger's.
    albedo_a: f32,
    albedo_b: f32,
    lommel_seeliger: u32,
    // 0: no exchange of thermal radiation, 1: absorbed once, 2: to every order.
    thermal_mode: u32,
    // Whether the sunlight the triangles scatter reaches the others.
    scattered: u32,
    // For `seed`, `bounce` and `emit`: 0 for a step's two radiosities, 1 for the radiance in the band.
    channel: u32,
    // At one wavelength (m), or over all of them for 0.
    wavelength: f32,
    sigma: f32,
    density: f32,
    // For `bounce` on the band: whether the triangles' reflections are followed (1) or not (0).
    reflected: u32,
    // Layers of a column in the stepper's temperatures: column `c`'s surface is `temperatures[c * layers]`.
    layers: u32,
    // 1 for Hapke's albedo (`core::Laws::hapke`), when `lommel_seeliger` is 0.
    hapke: u32,
    _pad1: u32,
    _pad2: u32,
};

@group(0) @binding(0) var<uniform> p: Params;
// Five a triangle: its normal, its area, its share of the sky.
@group(0) @binding(1) var<storage, read> geom: array<f32>;
// The tangent of each point's horizon in each azimuth: `samples` points a triangle, `azimuths` a point.
@group(0) @binding(2) var<storage, read> horizon: array<f32>;
// Fourteen a facet: its frame (three rows of three), albedo, emissivity, lit share, the light other facets send it
// (scattered and thermal, W/m2 on its plane), and one spare.
@group(0) @binding(3) var<storage, read> facets: array<f32>;
// The stepper's temperatures, each column's layers together: column `c`'s surface at `c * layers`.
@group(0) @binding(4) var<storage, read> temperatures: array<f32>;
// Three a triangle of a facet: what it absorbs of the direct sunlight, and the two radiosities' sources.
@group(0) @binding(5) var<storage, read_write> sources: array<f32>;
// The view factors, row by row.
@group(0) @binding(6) var<storage, read> start: array<u32>;
@group(0) @binding(7) var<storage, read> index: array<u32>;
@group(0) @binding(8) var<storage, read> factor: array<f32>;
// The radiosities, two a triangle of a facet, read and written in turn.
@group(0) @binding(9) var<storage, read> x: array<f32>;
@group(0) @binding(10) var<storage, read_write> y: array<f32>;
// What each triangle absorbs (W/m2): the stepper's fluxes.
@group(0) @binding(11) var<storage, read_write> flux_out: array<f32>;
// `radiance`: the facets' flat parts (their stepper's temperatures, `flat[f * layers]`), and one value a facet out.
@group(0) @binding(12) var<storage, read> flat: array<f32>;
@group(0) @binding(13) var<storage, read_write> seen: array<f32>;
// The threads that ran to their end, a count a block of 1024 (`gpu::Tally`), counted by workgroup: each thread that
// ran to its end adds itself to `tally_here`, and the workgroup's first adds the workgroup's count after a barrier,
// so that a pass the system cut short is told by its count.
@group(0) @binding(14) var<storage, read_write> tally: array<atomic<u32>>;
var<workgroup> tally_here: atomic<u32>;

const PI: f32 = 3.14159265358979;

fn frame_row(f: u32, r: u32) -> vec3<f32> {
    let b = f * 14u + 3u * r;
    return vec3<f32>(facets[b], facets[b + 1u], facets[b + 2u]);
}

fn local_dir(f: u32) -> vec3<f32> {
    let d = vec3<f32>(p.dir_x, p.dir_y, p.dir_z);
    return vec3<f32>(dot(frame_row(f, 0u), d), dot(frame_row(f, 1u), d), dot(frame_row(f, 2u), d));
}

fn normal_of(k: u32) -> vec3<f32> {
    return vec3<f32>(geom[5u * k], geom[5u * k + 1u], geom[5u * k + 2u]);
}

// The share of triangle `k`'s points above which the direction `d` (the relief's frame) passes the horizon.
fn lit_share(k: u32, d: vec3<f32>) -> f32 {
    if (d.z <= 0.0 || dot(normal_of(k), d) <= 0.0) {
        return 0.0;
    }
    let flat_len = sqrt(d.x * d.x + d.y * d.y);
    if (flat_len < 1e-12) {
        return 1.0;
    }
    let a = p.azimuths;
    var phi = atan2(d.y, d.x);
    if (phi < 0.0) {
        phi = phi + 2.0 * PI;
    }
    let xa = phi / (2.0 * PI) * f32(a);
    let m = min(u32(floor(xa)), a - 1u);
    let t = xa - f32(m);
    var count = 0u;
    for (var s = 0u; s < p.samples; s = s + 1u) {
        let row = (k * p.samples + s) * a;
        let h = (1.0 - t) * horizon[row + m] + t * horizon[row + (m + 1u) % a];
        if (d.z > h * flat_len) {
            count = count + 1u;
        }
    }
    return f32(count) / f32(p.samples);
}

fn albedo_at(a0: f32, cosi: f32) -> f32 {
    let mu = clamp(cosi, 0.0, 1.0);
    if (p.lommel_seeliger == 1u) {
        var r = 1.0;
        if (mu > 0.0) {
            r = 1.0 - mu * log(1.0 + 1.0 / mu);
        }
        return min(a0 * r / 0.30685281944005469, 1.0);
    }
    if (p.hapke == 1u) {
        let g = (1.0 - a0) / (1.0 + 2.0 * a0);
        return min(a0 * (1.0 + 2.0 * g) / (1.0 + 2.0 * g * mu), 1.0);
    }
    if (p.albedo_a == 0.0 && p.albedo_b == 0.0) {
        return a0;
    }
    let i = acos(mu);
    let xi = i / 0.78539816339744831;
    let yi = i / 1.5707963267948966;
    let y4 = (yi * yi) * (yi * yi);
    return min(a0 + p.albedo_a * xi * xi * xi + p.albedo_b * y4 * y4, 1.0);
}

fn planck(t: f32, w: f32) -> f32 {
    let c1 = 1.191042972e-16;
    let c2 = 1.438776877e-2;
    let e = c2 / (w * t);
    if (e > 80.0) {
        return 0.0;
    }
    return c1 / (w * w * w * w * w) / (exp(e) - 1.0);
}

fn emitted(e: f32, t: f32) -> f32 {
    if (p.wavelength > 0.0) {
        return e * planck(t, p.wavelength);
    }
    return e * p.sigma * (t * t) * (t * t) / PI;
}

// Each triangle of a facet: what it absorbs of the direct sunlight, the sunlight it scatters first with what it
// scatters of the sky's, and its thermal emission with what it reflects of the sky's.
fn sunlit_counted(gid: vec3<u32>) -> bool {
    let i = gid.y * p.stride + gid.x;
    let n = p.n_elements;
    if (i >= p.n_facets * n) {
        return false;
    }
    let f = i / n;
    let k = i % n;
    let base = f * 14u;
    let a0 = facets[base + 9u];
    let e = facets[base + 10u];
    let lit = facets[base + 11u];
    var ev = 0.0;
    var eir = 0.0;
    if (p.has_incoming == 1u) {
        ev = facets[base + 12u] / (1.0 - a0);
        eir = facets[base + 13u] / e;
    }
    let sky = geom[5u * k + 4u];
    let s = local_dir(f);
    var direct = 0.0;
    var mu = 0.0;
    if (s.z > 0.0 && p.flux > 0.0 && lit > 0.0) {
        mu = max(dot(normal_of(k), s), 0.0);
        direct = p.flux * lit * lit_share(k, s) * mu;
    }
    let a = albedo_at(a0, mu);
    let t = temperatures[i * p.layers];
    sources[3u * i] = (1.0 - a) * direct;
    sources[3u * i + 1u] = a * direct + a0 * sky * ev;
    var x0ir = e * p.sigma * (t * t) * (t * t);
    if (p.thermal_mode == 2u) {
        x0ir = x0ir + (1.0 - e) * sky * eir;
    }
    sources[3u * i + 2u] = x0ir;
    return true;
}

@compute @workgroup_size(64)
fn sunlit(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (sunlit_counted(gid)) {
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

// For what an observer sees: each triangle's radiance in the band, the radiosity's source on channel 1.
fn emit_counted(gid: vec3<u32>) -> bool {
    let i = gid.y * p.stride + gid.x;
    let n = p.n_elements;
    if (i >= p.n_facets * n) {
        return false;
    }
    let f = i / n;
    let e = facets[f * 14u + 10u];
    sources[3u * i + 1u] = emitted(e, temperatures[i * p.layers]);
    sources[3u * i + 2u] = 0.0;
    return true;
}

@compute @workgroup_size(64)
fn emit(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (emit_counted(gid)) {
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

// `y = x0`: the radiosities' start.
fn seed_counted(gid: vec3<u32>) -> bool {
    let i = gid.y * p.stride + gid.x;
    if (i >= p.n_facets * p.n_elements) {
        return false;
    }
    y[2u * i] = sources[3u * i + 1u];
    y[2u * i + 1u] = sources[3u * i + 2u];
    return true;
}

@compute @workgroup_size(64)
fn seed(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (seed_counted(gid)) {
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

// `y = x0 + c V x`: a bounce more of both radiosities, `c` the albedo for the first (the emissivity's complement
// on channel 1) and `1 - e` for the second.
fn bounce_counted(gid: vec3<u32>) -> bool {
    let i = gid.y * p.stride + gid.x;
    let n = p.n_elements;
    if (i >= p.n_facets * n) {
        return false;
    }
    let f = i / n;
    let k = i % n;
    let a0 = facets[f * 14u + 9u];
    let e = facets[f * 14u + 10u];
    var c0 = 0.0;
    var c1 = 0.0;
    if (p.channel == 0u) {
        if (p.scattered == 1u) {
            c0 = a0;
        }
        if (p.thermal_mode == 2u) {
            c1 = 1.0 - e;
        }
    } else if (p.reflected == 1u) {
        c0 = 1.0 - e;
    }
    var s0 = 0.0;
    var s1 = 0.0;
    let row = f * n;
    for (var q = start[k]; q < start[k + 1u]; q = q + 1u) {
        let j = row + index[q];
        let v = factor[q];
        s0 = s0 + v * x[2u * j];
        s1 = s1 + v * x[2u * j + 1u];
    }
    y[2u * i] = sources[3u * i + 1u] + c0 * s0;
    y[2u * i + 1u] = sources[3u * i + 2u] + c1 * s1;
    return true;
}

@compute @workgroup_size(64)
fn bounce(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (bounce_counted(gid)) {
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

// What each triangle absorbs: the direct sunlight's share, and what it takes of the others' radiosities and of
// the sky's light, into the stepper's fluxes.
fn absorb_counted(gid: vec3<u32>) -> bool {
    let i = gid.y * p.stride + gid.x;
    let n = p.n_elements;
    if (i >= p.n_facets * n) {
        return false;
    }
    let f = i / n;
    let k = i % n;
    let base = f * 14u;
    let a0 = facets[base + 9u];
    let e = facets[base + 10u];
    var ev = 0.0;
    var eir = 0.0;
    if (p.has_incoming == 1u) {
        ev = facets[base + 12u] / (1.0 - a0);
        eir = facets[base + 13u] / e;
    }
    let sky = geom[5u * k + 4u];
    var s0 = 0.0;
    var s1 = 0.0;
    let row = f * n;
    for (var q = start[k]; q < start[k + 1u]; q = q + 1u) {
        let j = row + index[q];
        let v = factor[q];
        s0 = s0 + v * x[2u * j];
        s1 = s1 + v * x[2u * j + 1u];
    }
    if (p.scattered == 0u) {
        s0 = 0.0;
    }
    if (p.thermal_mode == 0u) {
        s1 = 0.0;
    }
    flux_out[i] = sources[3u * i] + (1.0 - a0) * (s0 + sky * ev) + e * (s1 + sky * eir);
    return true;
}

@compute @workgroup_size(64)
fn absorb(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (absorb_counted(gid)) {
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

// What each facet sends toward the observer in `dir`, per unit of its area: its flat part's and its relief's,
// the mean radiance of what is seen of the relief (channel 0 of `x`) times the facet's projection.
fn radiance_counted(gid: vec3<u32>) -> bool {
    let f = gid.y * p.stride + gid.x;
    if (f >= p.n_facets) {
        return false;
    }
    let o = local_dir(f);
    if (o.z <= 0.0) {
        seen[f] = 0.0;
        return true;
    }
    let n = p.n_elements;
    var sent = 0.0;
    var covered = 0.0;
    for (var k = 0u; k < n; k = k + 1u) {
        let c = max(dot(normal_of(k), o), 0.0);
        if (c > 0.0) {
            let a = geom[5u * k + 3u] * c * lit_share(k, o);
            sent = sent + a * x[2u * (f * n + k)];
            covered = covered + a;
        }
    }
    var relief = 0.0;
    if (covered > 0.0) {
        relief = o.z * sent / covered;
    }
    let e = facets[f * 14u + 10u];
    let flat_part = emitted(e, flat[f * p.layers]) * o.z;
    seen[f] = (1.0 - p.density) * flat_part + p.density * relief;
    return true;
}

@compute @workgroup_size(64)
fn radiance(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (radiance_counted(gid)) {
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
