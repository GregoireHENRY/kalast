// What facets send to one another, on the GPU: the twin of `tpm::exchange`.
//
// The view factors are compressed sparse rows; one thread a facet sums its
// own row. The radiation leaving a facet, its radiosity, is
//
//   visible:  J = A_d S + A F J               S the sunlight falling on it, A_d its albedo for that sunlight
//   thermal:  J = e sigma T^4 + (1 - e) F J
//
// `A_d S`, what the facet scatters of the direct sunlight, is given: `A S`, or with an albedo that grows with
// the Sun's angle of incidence, what the facet does not absorb of it.
//
// found by substitution: `source` writes the sources, each `bounce` reads the
// radiosity of the pass before and writes the next (the two arrays change
// places between dispatches), and `absorb` writes what each facet keeps,
// `(1 - A) F J` of the first and `e F J` of the second.
//
// Eight storage buffers, the number a device has to allow a stage.

struct Params {
    n_facets: u32,
    // Width of the dispatch grid in threads.
    stride: u32,
    // Stefan and Boltzmann's constant (W m-2 K-4).
    sigma: f32,
    // 1: the sunlight's first scattering is by a law (`tpm_exchange_law.wgsl`), and its source, `A G1`, is that of
    // the second: the first pass leaves the visible radiosity at 0.
    delay: u32,
};

@group(0) @binding(0) var<uniform> params: Params;
// Row `f` holds `value[start[f] .. start[f + 1]]`, in the columns `column[...]`.
@group(0) @binding(1) var<storage, read> start: array<u32>;
@group(0) @binding(2) var<storage, read> column: array<u32>;
@group(0) @binding(3) var<storage, read> value: array<f32>;
// Two a facet: albedo, emissivity.
@group(0) @binding(4) var<storage, read> props: array<f32>;
// Two a facet: the direct sunlight it scatters (W/m2), its temperature (K).
@group(0) @binding(5) var<storage, read> given: array<f32>;
// Two a facet: the radiosity in the visible and in the thermal infrared.
@group(0) @binding(6) var<storage, read> before: array<f32>;
@group(0) @binding(7) var<storage, read_write> after: array<f32>;
// Two a facet: what it absorbs of each (W/m2).
@group(0) @binding(8) var<storage, read_write> absorbed: array<f32>;
// The threads that ran to their end, a count a block of 1024 (`gpu::Tally`), counted by workgroup: each thread that
// ran to its end adds itself to `tally_here`, and the workgroup's first adds the workgroup's count after a barrier,
// so that a pass the system cut short is told by its count.
@group(0) @binding(9) var<storage, read_write> tally: array<atomic<u32>>;
var<workgroup> tally_here: atomic<u32>;

fn sources(f: u32) -> vec2<f32> {
    let t = given[2u * f + 1u];
    let t2 = t * t;
    return vec2<f32>(given[2u * f], props[2u * f + 1u] * params.sigma * t2 * t2);
}

/// `sum_j F_fj J_j`, for the two radiosities.
fn arriving(f: u32) -> vec2<f32> {
    var sum = vec2<f32>(0.0, 0.0);
    let end = start[f + 1u];
    for (var k = start[f]; k < end; k = k + 1u) {
        let c = column[k];
        sum = sum + value[k] * vec2<f32>(before[2u * c], before[2u * c + 1u]);
    }
    return sum;
}

fn source_counted(gid: vec3<u32>) -> bool {
    let f = gid.y * params.stride + gid.x;
    if (f >= params.n_facets) {
        return false;
    }
    let s = sources(f);
    after[2u * f] = select(s.x, 0.0, params.delay == 1u);
    after[2u * f + 1u] = s.y;
    return true;
}

@compute @workgroup_size(64)
fn source(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (source_counted(gid)) {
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

fn bounce_counted(gid: vec3<u32>) -> bool {
    let f = gid.y * params.stride + gid.x;
    if (f >= params.n_facets) {
        return false;
    }
    let s = sources(f);
    let e = arriving(f);
    after[2u * f] = s.x + props[2u * f] * e.x;
    after[2u * f + 1u] = s.y + (1.0 - props[2u * f + 1u]) * e.y;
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

fn absorb_counted(gid: vec3<u32>) -> bool {
    let f = gid.y * params.stride + gid.x;
    if (f >= params.n_facets) {
        return false;
    }
    let e = arriving(f);
    absorbed[2u * f] = (1.0 - props[2u * f]) * e.x;
    absorbed[2u * f + 1u] = props[2u * f + 1u] * e.y;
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
