// What each facet of a body sends out, from its stepper, for the forces on the GPU (`GpuRecoil::push_steppers`):
// its thermal emission, `e sigma T^4` of its surface temperature, and the direct sunlight it scatters, taken as the
// exchange's `gather` takes it from what the stepper's sunlight pass wrote: the flux over `1 - A` times `A`, or,
// where the albedo changes with the Sun's angle of incidence, the sunlight falling on the facet less that flux.
// The stepper's flux has to be the direct sunlight alone: with an exchange, its radiosities are what the facets
// send out (`push_exchange`).

struct Io {
    // The body's first facet among the forces'.
    offset: u32,
    n: u32,
    // Layers of the stepper's columns: facet `f`'s surface is `t[f * layers]`.
    layers: u32,
    stride: u32,
    // 1: what a facet scatters of the direct sunlight is `incident - flux`.
    from_incident: u32,
    // 1: `surfaces` holds a pair a facet; 0: one pair for all.
    per_facet: u32,
    sigma: f32,
    pad: u32,
};

@group(0) @binding(0) var<uniform> io: Io;
@group(0) @binding(1) var<storage, read> flux: array<f32>;
@group(0) @binding(2) var<storage, read> t: array<f32>;
@group(0) @binding(3) var<storage, read> incident: array<f32>;
// Albedo and emissivity: a pair a facet of the body, or one pair for all.
@group(0) @binding(4) var<storage, read> surfaces: array<f32>;
@group(0) @binding(5) var<storage, read_write> sent: array<f32>;
// The threads that ran to their end, a count a block of 1024 (`gpu::Tally`), counted by workgroup: each thread that
// ran to its end adds itself to `tally_here`, and the workgroup's first adds the workgroup's count after a barrier,
// so that a pass the system cut short is told by its count.
@group(0) @binding(6) var<storage, read_write> tally: array<atomic<u32>>;
var<workgroup> tally_here: atomic<u32>;

fn gather_counted(gid: vec3<u32>) -> bool {
    let f = gid.y * io.stride + gid.x;
    if (f >= io.n) {
        return false;
    }
    let k = select(0u, f, io.per_facet == 1u);
    let a = surfaces[2u * k];
    let e = surfaces[2u * k + 1u];
    var scattered = 0.0;
    if (io.from_incident == 1u) {
        scattered = max(incident[f] - flux[f], 0.0);
    } else if (a < 1.0) {
        scattered = a * (flux[f] / (1.0 - a));
    }
    let temperature = t[f * io.layers];
    let t2 = temperature * temperature;
    sent[io.offset + f] = e * io.sigma * t2 * t2 + scattered;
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
