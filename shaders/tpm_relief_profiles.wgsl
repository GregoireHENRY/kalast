// TPM2's relief on the GPU (Shimaki et al. 2020): the twin of `tpm::relief::ReliefProfiles`. A relief stepped
// through a day at each of a set of latitudes -- `shaders/tpm_relief.wgsl`'s steps, a reference facet a latitude --
// and what a facet of any shape shows by the latitude and the local time of its normal. Single precision.
//
// `keep` copies the stepper's surfaces into a kept step of the last turn. `emit` writes the radiance each triangle
// sends at a latitude's kept steps, and `bounce` adds what it reflects of the others', as far as the physics
// follows it. `radiance`, one thread a facet, reads the reliefs of its normal's two nearest latitudes, one look at
// each serving its two nearest steps. Where a facet falls among the latitudes and the steps, and the observer in
// each reference's frame, come from the host in double precision: the CPU's arithmetic, so that only the sums
// over the triangles are single here.

struct Params {
    n_elements: u32,
    samples: u32,
    azimuths: u32,
    steps: u32,
    // The pass's threads end at `count`, `base` the first: a facet's, or a latitude's first surface in `kept`.
    count: u32,
    // Width of the dispatch grid in threads.
    stride: u32,
    // Layers of a column in the stepper's temperatures: column `c`'s surface is `temperatures[c * layers]`.
    layers: u32,
    // `keep`: the kept step.
    step: u32,
    base: u32,
    // `emit`: 0 over all wavelengths, 1 at one, 2 in a band from `table`.
    mode: u32,
    n_table: u32,
    _pad0: u32,
    emissivity: f32,
    // Planck's law at the wavelength: `planck_a / (exp(planck_b / T) - 1)`, `roughness::planck`'s constants.
    planck_a: f32,
    planck_b: f32,
    sigma: f32,
    // The band's table from `t_min` (K), `t_scale` entries a kelvin.
    t_min: f32,
    t_scale: f32,
    // `bounce`: what a triangle reflects of what it receives, `1 - e`.
    reflect: f32,
    _pad1: f32,
};

@group(0) @binding(0) var<uniform> p: Params;
// Five a triangle: its normal, its area, its share of the sky.
@group(0) @binding(1) var<storage, read> geom: array<f32>;
// The tangent of each point's horizon in each azimuth: `samples` points a triangle, `azimuths` a point.
@group(0) @binding(2) var<storage, read> horizon: array<f32>;
// The stepper's temperatures, each column's layers together; triangle `k` of latitude `l` is column `l * n + k`.
@group(0) @binding(3) var<storage, read> temperatures: array<f32>;
// The triangles' surfaces through the last turn, `(latitude, step, triangle)`.
@group(0) @binding(4) var<storage, read_write> kept: array<f32>;
// A band's radiance against temperature, `radiance::Band`'s table.
@group(0) @binding(5) var<storage, read> table: array<f32>;
// The view factors, row by row.
@group(0) @binding(6) var<storage, read> start: array<u32>;
@group(0) @binding(7) var<storage, read> index: array<u32>;
@group(0) @binding(8) var<storage, read> factor: array<f32>;
// A latitude's radiances, read and written in turn, and what its triangles emit.
@group(0) @binding(9) var<storage, read> x: array<f32>;
@group(0) @binding(10) var<storage, read_write> y: array<f32>;
@group(0) @binding(11) var<storage, read_write> sources: array<f32>;
// The radiance each triangle sends, `(latitude, step, triangle)`.
@group(0) @binding(12) var<storage, read> radiances: array<f32>;
// Twelve a facet: for each of its two latitudes the observer in the reference's frame, the direction's length in
// the plane (0 straight up) and where its azimuth falls between two of the horizons' table; then where the local
// time falls between the two steps, and the latitude between the two.
@group(0) @binding(13) var<storage, read> looks: array<f32>;
// Six a facet: its two latitudes, its two steps, and the table's azimuth below each look.
@group(0) @binding(14) var<storage, read> which: array<u32>;
@group(0) @binding(15) var<storage, read_write> seen: array<f32>;
// The threads that ran to their end, a count a block of 1024 (`gpu::Tally`), counted by workgroup: each thread that
// ran to its end adds itself to `tally_here`, and the workgroup's first adds the workgroup's count after a barrier,
// so that a pass the system cut short is told by its count.
@group(0) @binding(16) var<storage, read_write> tally: array<atomic<u32>>;
var<workgroup> tally_here: atomic<u32>;

const PI: f32 = 3.14159265358979;

fn normal_of(k: u32) -> vec3<f32> {
    return vec3<f32>(geom[5u * k], geom[5u * k + 1u], geom[5u * k + 2u]);
}

// The surfaces as the stepper leaves them, kept as step `p.step`: one thread a triangle of a latitude.
fn keep_counted(gid: vec3<u32>) -> bool {
    let i = gid.y * p.stride + gid.x;
    if (i >= p.count) {
        return false;
    }
    let n = p.n_elements;
    kept[((i / n) * p.steps + p.step) * n + i % n] = temperatures[i * p.layers];
    return true;
}

@compute @workgroup_size(64)
fn keep(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (keep_counted(gid)) {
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

// The band's table read between two entries, held at its ends: `radiance::Band::radiance`.
fn band(t: f32) -> f32 {
    let x = max((t - p.t_min) * p.t_scale, 0.0);
    let i = min(u32(x), p.n_table - 2u);
    let f = min(x - f32(i), 1.0);
    return table[i] + f * (table[i + 1u] - table[i]);
}

// `relief::Emission::of`. Planck's law is cut where its exponent passes 80, where a float's `exp` would overflow
// (the CPU's at 100): what is cut is below 1e-30 of the law's peak.
fn emitted(t: f32) -> f32 {
    if (p.mode == 2u) {
        return band(t);
    }
    if (p.mode == 1u) {
        if (!(t > 0.0)) {
            return 0.0;
        }
        let e = p.planck_b / t;
        if (e > 80.0) {
            return 0.0;
        }
        return p.emissivity * p.planck_a / (exp(e) - 1.0);
    }
    return p.emissivity * p.sigma * (t * t) * (t * t) / PI;
}

// What each triangle of a latitude emits at each kept step, where the bounces start: one thread a triangle of a
// step, `base` the latitude's first surface in `kept`.
fn emit_counted(gid: vec3<u32>) -> bool {
    let i = gid.y * p.stride + gid.x;
    if (i >= p.count) {
        return false;
    }
    let b = emitted(kept[p.base + i]);
    sources[i] = b;
    y[i] = b;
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

// `y = x0 + (1 - e) V x`: a bounce more of what each triangle reflects of the others', a step's relief at a time.
fn bounce_counted(gid: vec3<u32>) -> bool {
    let i = gid.y * p.stride + gid.x;
    if (i >= p.count) {
        return false;
    }
    let k = i % p.n_elements;
    let row = i - k;
    var s = 0.0;
    for (var q = start[k]; q < start[k + 1u]; q = q + 1u) {
        s = s + factor[q] * x[row + index[q]];
    }
    y[i] = sources[i] + p.reflect * s;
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

// What the relief of latitude `l` shows toward `d` (its reference's frame) at its steps `ma` and `mb`, per unit
// area: the mean radiance of what is seen of it times the projection, `ReliefColumns::shown`, its horizons read as
// `Relief::lit_into` reads them. One look serves both steps: what is seen of the relief does not change with time.
fn look(l: u32, ma: u32, mb: u32, d: vec3<f32>, flat_len: f32, m: u32, t: f32) -> vec2<f32> {
    if (!(d.z > 0.0)) {
        return vec2<f32>(0.0, 0.0);
    }
    let n = p.n_elements;
    let a = p.azimuths;
    let s = p.samples;
    let m1 = (m + 1u) % a;
    let ra = (l * p.steps + ma) * n;
    let rb = (l * p.steps + mb) * n;
    var sa = 0.0;
    var sb = 0.0;
    var covered = 0.0;
    for (var k = 0u; k < n; k = k + 1u) {
        let c = dot(normal_of(k), d);
        if (c > 0.0) {
            var count = s;
            if (flat_len > 0.0) {
                count = 0u;
                for (var q = 0u; q < s; q = q + 1u) {
                    let row = (k * s + q) * a;
                    let h = (1.0 - t) * horizon[row + m] + t * horizon[row + m1];
                    if (d.z > h * flat_len) {
                        count = count + 1u;
                    }
                }
            }
            let w = geom[5u * k + 3u] * c * f32(count) / f32(s);
            sa = sa + w * radiances[ra + k];
            sb = sb + w * radiances[rb + k];
            covered = covered + w;
        }
    }
    if (covered > 0.0) {
        return d.z * vec2<f32>(sa, sb) / covered;
    }
    return vec2<f32>(0.0, 0.0);
}

// What each facet sends toward the observer per unit of its area, `ReliefProfiles::radiance`: one thread a facet,
// its relief read between its two nearest latitudes, each between its two nearest steps.
fn radiance_counted(gid: vec3<u32>) -> bool {
    let f = p.base + gid.y * p.stride + gid.x;
    if (f >= p.count) {
        return false;
    }
    let b = 12u * f;
    let w = 6u * f;
    let l0 = which[w];
    let l1 = which[w + 1u];
    let m0 = which[w + 2u];
    let m1 = which[w + 3u];
    let tm = looks[b + 10u];
    let tl = looks[b + 11u];
    let s0 = look(l0, m0, m1, vec3<f32>(looks[b], looks[b + 1u], looks[b + 2u]), looks[b + 3u], which[w + 4u], looks[b + 4u]);
    var v = (1.0 - tm) * s0.x + tm * s0.y;
    if (l1 != l0) {
        let s1 = look(l1, m0, m1, vec3<f32>(looks[b + 5u], looks[b + 6u], looks[b + 7u]), looks[b + 8u], which[w + 5u], looks[b + 9u]);
        v = (1.0 - tl) * v + tl * ((1.0 - tm) * s1.x + tm * s1.y);
    }
    seen[f] = v;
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
