// The sunlight's first scattering between facets by a reflectance law, on the GPU: the twin of
// `tpm::directional::absorbed` (Lommel-Seeliger's or Hapke's law in place of Lambert's).
//
// `prepare` gives each lit facet its law at its incidence, `pi f_r(mu0, mu)` as `(k, mu0, gamma)`, and `kappa`, what
// shares among the facets of its own body what that body catches of its light (counted by rays on the CPU, at the
// heights of their pattern); `first_light` gathers the first irradiance on each facet over its row, along the line
// between the facets' centres; `law_source` makes the Lambertian scatterings' source of it, `A G1`, for the
// exchange's passes (whose `source` waits one pass for it, `delay`); `law_after` adds what each facet absorbs of the
// first irradiance itself, `(1 - A) G1`.
//
// At most eight storage buffers an entry point: a facet's body is its centre's `w`, the heights are uniforms.

struct LawParams {
    // The direction of the Sun, in the facets' frame.
    sun: vec3<f32>,
    // 1: Lommel-Seeliger; 2: Hapke.
    law: u32,
    n_facets: u32,
    stride: u32,
    // The pattern's heights, and the u32 words a facet's counts fill (four counts a word).
    heights: u32,
    words: u32,
    h: array<vec4<f32>, 8>,
};

@group(0) @binding(0) var<uniform> lp: LawParams;
@group(0) @binding(1) var<storage, read> start: array<u32>;
@group(0) @binding(2) var<storage, read> column: array<u32>;
@group(0) @binding(3) var<storage, read> value: array<f32>;
// Two a facet: albedo at normal incidence, emissivity.
@group(0) @binding(4) var<storage, read> props: array<f32>;
// Two a facet: the sunlight falling on it (W/m2), its temperature; `law_source` writes `A G1` in the first.
@group(0) @binding(5) var<storage, read_write> given: array<f32>;
// Two a facet: its centre (w: its body), its normal.
@group(0) @binding(6) var<storage, read> geometry: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read> caught: array<u32>;
// A facet: (k, mu0, gamma, kappa); k = 0 for a facet the Sun does not light.
@group(0) @binding(8) var<storage, read_write> state: array<vec4<f32>>;
@group(0) @binding(9) var<storage, read_write> first: array<f32>;
// Two a facet: what it absorbs (the exchange's).
@group(0) @binding(10) var<storage, read_write> absorbed: array<f32>;
// The threads that ran to their end, a count a block of 1024 (`gpu::Tally`), counted by workgroup: each thread that
// ran to its end adds itself to `tally_here`, and the workgroup's first adds the workgroup's count after a barrier,
// so that a pass the system cut short is told by its count.
@group(0) @binding(11) var<storage, read_write> tally: array<atomic<u32>>;
var<workgroup> tally_here: atomic<u32>;

const LN2: f32 = 0.6931471805599453;

fn height_between(i: u32, j: u32) -> f32 {
    let d = geometry[2u * j].xyz - geometry[2u * i].xyz;
    let l = length(d);
    if (l <= 0.0) {
        return 0.0;
    }
    return dot(geometry[2u * i + 1u].xyz, d) / l;
}

fn brdf(st: vec4<f32>, mu: f32) -> f32 {
    if (mu <= 0.0 || st.x <= 0.0) {
        return 0.0;
    }
    if (lp.law == 1u) {
        return st.x / (st.y + mu);
    }
    return st.x * (1.0 + 2.0 * mu) / (1.0 + 2.0 * st.z * mu) / (st.y + mu);
}

fn albedo_law(a0: f32, mu0: f32) -> f32 {
    let mu = clamp(mu0, 0.0, 1.0);
    if (lp.law == 1u) {
        var r = 1.0;
        if (mu > 0.0) {
            r = 1.0 - mu * log(1.0 + 1.0 / mu);
        }
        return min(a0 * r / (1.0 - LN2), 1.0);
    }
    let g = (1.0 - a0) / (1.0 + 2.0 * a0);
    return min(a0 * (1.0 + 2.0 * g) / (1.0 + 2.0 * g * mu), 1.0);
}

fn height(h: u32) -> f32 {
    return lp.h[h / 4u][h % 4u];
}

fn prepare_counted(gid: vec3<u32>) -> bool {
    let i = gid.y * lp.stride + gid.x;
    if (i >= lp.n_facets) {
        return false;
    }
    let e = given[2u * i];
    let mu0 = min(dot(geometry[2u * i + 1u].xyz, lp.sun), 1.0);
    if (e <= 0.0 || mu0 <= 0.0) {
        state[i] = vec4<f32>(0.0);
        return true;
    }
    let a0 = props[2u * i];
    let g = (1.0 - a0) / (1.0 + 2.0 * a0);
    let alb = albedo_law(a0, mu0);
    var k = a0 / (2.0 * (1.0 - LN2));
    if (lp.law == 2u) {
        // k so that 2 int_0^1 k H(mu) mu / (mu0 + mu) dmu = A(mu0), by Gauss and Legendre, 16 nodes.
        var nodes = array<vec2<f32>, 8>(
            vec2<f32>(0.0950125098376374, 0.1894506104550685),
            vec2<f32>(0.2816035507792589, 0.1826034150449236),
            vec2<f32>(0.4580167776572274, 0.1691565193950025),
            vec2<f32>(0.6178762444026438, 0.1495959888165767),
            vec2<f32>(0.7554044083550030, 0.1246289712555339),
            vec2<f32>(0.8656312023878318, 0.0951585116824928),
            vec2<f32>(0.9445750230732326, 0.0622535239386479),
            vec2<f32>(0.9894009349916499, 0.0271524594117541),
        );
        var s = 0.0;
        for (var q = 0u; q < 8u; q = q + 1u) {
            let t = nodes[q].x;
            let w = nodes[q].y;
            for (var side = 0u; side < 2u; side = side + 1u) {
                let x = select(0.5 * (1.0 + t), 0.5 * (1.0 - t), side == 0u);
                s = s + 0.5 * w * (1.0 + 2.0 * x) / (1.0 + 2.0 * g * x) * x / (mu0 + x);
            }
        }
        k = alb / (2.0 * s);
    }
    var st = vec4<f32>(k, mu0, g, 0.0);
    var got = 0.0;
    var all = 0.0;
    for (var h = 0u; h < lp.heights; h = h + 1u) {
        let f = brdf(st, height(h));
        let word = caught[i * lp.words + h / 4u];
        got = got + f32((word >> (8u * (h % 4u))) & 255u) * f;
        all = all + 8.0 * f;
    }
    if (all > 0.0 && got > 0.0) {
        let own = geometry[2u * i].w;
        var sum = 0.0;
        let end = start[i + 1u];
        for (var q = start[i]; q < end; q = q + 1u) {
            let j = column[q];
            if (j != i && geometry[2u * j].w == own) {
                sum = sum + value[q] * brdf(st, height_between(i, j));
            }
        }
        if (sum > 0.0) {
            st.w = alb * (got / all) / sum;
        }
    }
    state[i] = st;
    return true;
}

@compute @workgroup_size(64)
fn prepare(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (prepare_counted(gid)) {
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

fn first_light_counted(gid: vec3<u32>) -> bool {
    let j = gid.y * lp.stride + gid.x;
    if (j >= lp.n_facets) {
        return false;
    }
    let own = geometry[2u * j].w;
    var sum = 0.0;
    let end = start[j + 1u];
    for (var q = start[j]; q < end; q = q + 1u) {
        let i = column[q];
        let st = state[i];
        if (i == j || st.x <= 0.0) {
            continue;
        }
        let f = brdf(st, height_between(i, j));
        var psi = f;
        if (geometry[2u * i].w == own) {
            psi = st.w * f;
        }
        sum = sum + value[q] * given[2u * i] * psi;
    }
    first[j] = sum;
    return true;
}

@compute @workgroup_size(64)
fn first_light(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (first_light_counted(gid)) {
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

fn law_source_counted(gid: vec3<u32>) -> bool {
    let j = gid.y * lp.stride + gid.x;
    if (j >= lp.n_facets) {
        return false;
    }
    given[2u * j] = props[2u * j] * first[j];
    return true;
}

@compute @workgroup_size(64)
fn law_source(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (law_source_counted(gid)) {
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

fn law_after_counted(gid: vec3<u32>) -> bool {
    let j = gid.y * lp.stride + gid.x;
    if (j >= lp.n_facets) {
        return false;
    }
    absorbed[2u * j] = absorbed[2u * j] + (1.0 - props[2u * j]) * first[j];
    return true;
}

@compute @workgroup_size(64)
fn law_after(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (law_after_counted(gid)) {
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
