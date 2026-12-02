// A body's per-facet shadows, as the renderer works them out, turned into the lit fractions the thermal model's
// GPU parts read (`GpuStepper`'s `lit`), on the GPU: nothing is read back.
//
// The shadow maps' pass sums each facet's four points as fixed point, a whole disc 2^22 a point; the ray mode's
// writes the share of the Sun each facet does not see.

struct Params {
    n: u32,
    stride: u32,
    // 0: the maps' fixed-point sums; 1: the rays' hidden shares.
    mode: u32,
    _pad: u32,
};

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage, read> raw: array<u32>;
@group(0) @binding(2) var<storage, read_write> lit: array<f32>;

@compute @workgroup_size(64)
fn convert(@builtin(global_invocation_id) gid: vec3<u32>) {
    let f = gid.y * p.stride + gid.x;
    if (f >= p.n) {
        return;
    }
    var v: f32;
    if (p.mode == 0u) {
        v = f32(raw[f]) / 16777216.0;
    } else {
        v = 1.0 - bitcast<f32>(raw[f]);
    }
    lit[f] = clamp(v, 0.0, 1.0);
}
