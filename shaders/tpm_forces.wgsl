// The force and the torque of what the facets send out, on the GPU: the twin of `tpm::forces::Recoil::apply`.
//
// Each facet's push on each body for one W/m2 sent out (a force and a torque, worked out once on the CPU, as
// `Recoil` keeps them) times what the facet sends out, added up: `sum_facets` adds 64 facets at a time, pairwise,
// into one partial a workgroup; `sum_groups` adds a step's partials, one workgroup a body and a quantity, into that
// step's slot. The slots are read back together.

struct Params {
    n_facets: u32,
    bodies: u32,
    // Width of the dispatch grid in threads.
    stride: u32,
    // The partials `sum_facets` writes: its workgroups.
    groups: u32,
    slot: u32,
    // 0: `sent` holds one value a facet; 1: two a facet (an exchange's radiosities, the visible and the thermal
    // infrared), added.
    pairs: u32,
    pad0: u32,
    pad1: u32,
};

@group(0) @binding(0) var<uniform> params: Params;
// `2 (f bodies + b)`: facet `f`'s force on body `b` for one W/m2 (xyz, N), then its torque (xyz, N m).
@group(0) @binding(1) var<storage, read> push: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> sent: array<f32>;
// `2 (g bodies + b)`: workgroup `g`'s force and torque on body `b`.
@group(0) @binding(3) var<storage, read_write> partials: array<vec4<f32>>;
// `2 (slot bodies + b)`: a step's force and torque on body `b`.
@group(0) @binding(4) var<storage, read_write> slots: array<vec4<f32>>;
// The threads that ran to their end, a count a block of 1024 (`gpu::Tally`): the first thread of a workgroup counts
// the workgroup's threads once the reduction is done (`sum_facets` its threads of a facet, `sum_groups` all of them),
// so that a pass the system cut short is told by its count. `sum_facets` and `sum_groups` each have their own tally.
@group(0) @binding(5) var<storage, read_write> tally: array<atomic<u32>>;

var<workgroup> force: array<vec4<f32>, 64>;
var<workgroup> torque: array<vec4<f32>, 64>;

fn sent_by(f: u32) -> f32 {
    if (params.pairs == 1u) {
        return sent[2u * f] + sent[2u * f + 1u];
    }
    return sent[f];
}

@compute @workgroup_size(64)
fn sum_facets(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
    @builtin(workgroup_id) wg: vec3<u32>,
) {
    let f = gid.y * params.stride + gid.x;
    let g = wg.y * (params.stride / 64u) + wg.x;
    var w = 0.0;
    if (f < params.n_facets) {
        w = sent_by(f);
    }
    for (var b = 0u; b < params.bodies; b = b + 1u) {
        var a = vec4<f32>(0.0);
        var t = vec4<f32>(0.0);
        if (f < params.n_facets) {
            let k = 2u * (f * params.bodies + b);
            a = push[k] * w;
            t = push[k + 1u] * w;
        }
        force[li] = a;
        torque[li] = t;
        workgroupBarrier();
        // Pairwise: 64 values with six roundings each.
        for (var s = 32u; s > 0u; s = s >> 1u) {
            if (li < s) {
                force[li] = force[li] + force[li + s];
                torque[li] = torque[li] + torque[li + s];
            }
            workgroupBarrier();
        }
        if (li == 0u) {
            let k = 2u * (g * params.bodies + b);
            partials[k] = force[0];
            partials[k + 1u] = torque[0];
        }
        workgroupBarrier();
    }
    if (li == 0u) {
        let first = min(64u * g, params.n_facets);
        let ran = min(64u, params.n_facets - first);
        if (ran > 0u) {
            atomicAdd(&tally[g >> 4u], ran);
        }
    }
}

// Workgroup `2 b + q`: body `b`'s force (q = 0) or torque (q = 1), the partials of every workgroup added.
@compute @workgroup_size(64)
fn sum_groups(@builtin(local_invocation_index) li: u32, @builtin(workgroup_id) wg: vec3<u32>) {
    let b = wg.x / 2u;
    let q = wg.x % 2u;
    var s = vec4<f32>(0.0);
    for (var g = li; g < params.groups; g = g + 64u) {
        s = s + partials[2u * (g * params.bodies + b) + q];
    }
    force[li] = s;
    workgroupBarrier();
    for (var h = 32u; h > 0u; h = h >> 1u) {
        if (li < h) {
            force[li] = force[li] + force[li + h];
        }
        workgroupBarrier();
    }
    if (li == 0u) {
        slots[2u * (params.slot * params.bodies + b) + q] = force[0];
        atomicAdd(&tally[wg.x >> 4u], 64u);
    }
}
