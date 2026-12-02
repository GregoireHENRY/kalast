// The exchange between facets fed from the bodies' steppers and fed back into them, on the GPU
// (`GpuExchange::exchange`): nothing crosses to the host at a step.
//
// `gather` writes a body's share of what the exchange is given: each facet's sunlight, the flux its stepper's
// insolation pass wrote divided by what the facet absorbs of it, `1 - A`, and its surface temperature. `scatter`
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
    _p0: u32,
    _p1: u32,
    _p2: u32,
};

@group(0) @binding(0) var<uniform> io: Io;
// The exchange's surfaces, two a facet: albedo, emissivity.
@group(0) @binding(1) var<storage, read> props: array<f32>;
// `gather`.
@group(0) @binding(2) var<storage, read> flux: array<f32>;
@group(0) @binding(3) var<storage, read> t: array<f32>;
@group(0) @binding(4) var<storage, read_write> given: array<f32>;
// `scatter`.
@group(0) @binding(5) var<storage, read> absorbed: array<f32>;
@group(0) @binding(6) var<storage, read_write> into: array<f32>;
@group(0) @binding(7) var<storage, read_write> incoming: array<f32>;

@compute @workgroup_size(64)
fn gather(@builtin(global_invocation_id) gid: vec3<u32>) {
    let f = gid.y * io.stride + gid.x;
    if (f >= io.n) {
        return;
    }
    let k = io.offset + f;
    let a = props[2u * k];
    var sunlight = 0.0;
    if (a < 1.0) {
        sunlight = flux[f] / (1.0 - a);
    }
    given[2u * k] = sunlight;
    given[2u * k + 1u] = t[f * io.layers];
}

@compute @workgroup_size(64)
fn scatter(@builtin(global_invocation_id) gid: vec3<u32>) {
    let f = gid.y * io.stride + gid.x;
    if (f >= io.n) {
        return;
    }
    let k = io.offset + f;
    let s = absorbed[2u * k];
    let th = absorbed[2u * k + 1u];
    into[f] = into[f] + s + th;
    if (io.craters == 1u) {
        incoming[2u * f] = s;
        incoming[2u * f + 1u] = th;
    }
}
