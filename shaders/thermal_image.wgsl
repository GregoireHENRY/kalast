// The thermal image: each pixel given the radiance of the facet it sees, from the facet-id pass's target, on the
// GPU (`sim.request_thermal_image`). `radiance` holds each facet's of every body, in the index space the id pass
// draws (`1 + offset + facet`, 0 for nothing), `stride` values a facet, the one at `band` used.

struct Params {
    width: u32,
    height: u32,
    stride: u32,
    band: u32,
    total: u32,
    _p0: u32,
    _p1: u32,
    _p2: u32,
};

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var ids: texture_2d<u32>;
@group(0) @binding(2) var<storage, read> radiance: array<f32>;
@group(0) @binding(3) var<storage, read_write> image: array<f32>;

@compute @workgroup_size(8, 8)
fn paint(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= p.width || g.y >= p.height) {
        return;
    }
    let id = textureLoad(ids, vec2<i32>(i32(g.x), i32(g.y)), 0).r;
    var v = 0.0;
    if (id > 0u && id <= p.total) {
        v = radiance[(id - 1u) * p.stride + p.band];
    }
    image[g.y * p.width + g.x] = v;
}
