// The exchange between facets fed from the bodies' steppers and fed back into them, on the GPU
// (`GpuExchange::exchange`): nothing crosses to the host at a step.
//
// `gather` writes a body's share of what the exchange is given: what each facet scatters of the direct
// sunlight, and its surface temperature. The first is its albedo times the flux its stepper's insolation pass
// wrote over what the facet absorbs of it, `A flux / (1 - A)`; or, where the albedo changes with the Sun's angle
// of incidence, the sunlight falling on the facet less that flux, both written by that pass. `scatter`
// adds what the exchange found each facet absorbs to that stepper's flux, and, for a body with craters, writes it
// where `GpuCraterColumns` reads what other facets send.

struct Io {
    // The body's first facet in the exchange's.
    offset: u32,
    n: u32,
    // Layers of the stepper's columns: facet `f`'s surface is `t[f * layers]`.
    layers: u32,
    stride: u32,
    craters: u32,
    // 1: what a facet scatters of the direct sunlight is `incident - flux`.
    from_incident: u32,
    // 1: the first scattering is by a law, which takes the sunlight falling on the facet itself, `incident`.
    law: u32,
    _p2: u32,
};

@group(0) @binding(0) var<uniform> io: Io;
// The exchange's surfaces, two a facet: albedo, emissivity.
@group(0) @binding(1) var<storage, read> props: array<f32>;
// `gather`.
@group(0) @binding(2) var<storage, read> flux: array<f32>;
@group(0) @binding(3) var<storage, read> t: array<f32>;
@group(0) @binding(4) var<storage, read_write> given: array<f32>;
@group(0) @binding(8) var<storage, read> incident: array<f32>;
// `scatter`.
@group(0) @binding(5) var<storage, read> absorbed: array<f32>;
@group(0) @binding(6) var<storage, read_write> into: array<f32>;
@group(0) @binding(7) var<storage, read_write> incoming: array<f32>;
// The threads that ran to their end, a count a block of 1024 (`gpu::Tally`), counted by workgroup: each thread that
// ran to its end adds itself to `tally_here`, and the workgroup's first adds the workgroup's count after a barrier,
// so that a pass the system cut short is told by its count.
@group(0) @binding(9) var<storage, read_write> tally: array<atomic<u32>>;
var<workgroup> tally_here: atomic<u32>;

fn gather_counted(gid: vec3<u32>) -> bool {
    let f = gid.y * io.stride + gid.x;
    if (f >= io.n) {
        return false;
    }
    let k = io.offset + f;
    let a = props[2u * k];
    var scattered = 0.0;
    if (io.law == 1u) {
        scattered = incident[f];
    } else if (io.from_incident == 1u) {
        scattered = max(incident[f] - flux[f], 0.0);
    } else if (a < 1.0) {
        scattered = a * (flux[f] / (1.0 - a));
    }
    given[2u * k] = scattered;
    given[2u * k + 1u] = t[f * io.layers];
    return true;
}

@compute @workgroup_size(64)
fn gather(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (gather_counted(gid)) {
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

fn scatter_counted(gid: vec3<u32>) -> bool {
    let f = gid.y * io.stride + gid.x;
    if (f >= io.n) {
        return false;
    }
    let k = io.offset + f;
    let s = absorbed[2u * k];
    let th = absorbed[2u * k + 1u];
    into[f] = into[f] + s + th;
    if (io.craters == 1u) {
        incoming[2u * f] = s;
        incoming[2u * f + 1u] = th;
    }
    return true;
}

@compute @workgroup_size(64)
fn scatter(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (scatter_counted(gid)) {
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
