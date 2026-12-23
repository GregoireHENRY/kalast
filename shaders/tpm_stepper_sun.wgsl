// The sunlight each facet absorbs, for `tpm_stepper.wgsl`: computed on the
// GPU from the Sun's position, so that a step sends three floats and no
// array. A shader of its own: with the stepper's eight arrays it would pass
// the eight storage buffers that a device has to allow a stage.

struct Sun {
    // The Sun in the body's own frame (m).
    pos: vec3<f32>,
    // The solar constant at 1 au (W/m2).
    constant: f32,
    au: f32,
    n_facets: u32,
    // Width of the dispatch grid in threads.
    stride: u32,
    // Where a facet's properties are: `facet * facet_stride * 2`, 0 or 1.
    facet_stride: u32,
    // The albedo's growth with the angle of incidence i, `A(i) = A0 + a (i / 45 deg)^3 + b (i / 90 deg)^8`
    // (`Laws::albedo`): zeros for an albedo that does not change.
    albedo_a: f32,
    albedo_b: f32,
    // 1 for the Lommel-Seeliger law's albedo instead (`Laws::lommel_seeliger`):
    // `A(i) = A0 (1 - mu ln(1 + 1 / mu)) / (1 - ln 2)`.
    lommel_seeliger: f32,
    // 1 for Hapke's albedo instead (`Laws::hapke`):
    // `A(i) = A0 (1 + 2 g) / (1 + 2 g mu)`, `g = (1 - A0) / (1 + 2 A0)`.
    hapke: f32,
};

@group(0) @binding(0) var<uniform> sun: Sun;
// Facet centres and normals in the body's frame, flat xyz.
@group(0) @binding(1) var<storage, read> positions: array<f32>;
@group(0) @binding(2) var<storage, read> normals: array<f32>;
// The lit fraction of each facet, 1 where fully lit.
@group(0) @binding(3) var<storage, read> lit: array<f32>;
// Two a facet: `e sigma`, and `1 - albedo`.
@group(0) @binding(4) var<storage, read> facet_props: array<f32>;
// One a facet: what it absorbs (W/m2).
@group(0) @binding(5) var<storage, read_write> flux: array<f32>;
// One a facet: the sunlight falling on it, before its albedo (W/m2). What it scatters of the direct sunlight is
// this less what it absorbs, whatever its albedo did with the angle: for the exchange between facets.
@group(0) @binding(6) var<storage, read_write> incident: array<f32>;
// The threads that ran to their end, a count a block of 1024 (`gpu::Tally`), counted by workgroup: each thread that
// ran to its end adds itself to `tally_here`, and the workgroup's first adds the workgroup's count after a barrier,
// so that a pass the system cut short is told by its count.
@group(0) @binding(7) var<storage, read_write> tally: array<atomic<u32>>;
var<workgroup> tally_here: atomic<u32>;

/// `S (1 - A(i)) cos(i) lit / r^2` for each facet.
fn insolation_counted(gid: vec3<u32>) -> bool {
    let f = gid.y * sun.stride + gid.x;
    if (f >= sun.n_facets) {
        return false;
    }
    let i = f * 3u;
    let p = vec3<f32>(positions[i], positions[i + 1u], positions[i + 2u]);
    let nrm = vec3<f32>(normals[i], normals[i + 1u], normals[i + 2u]);
    let v = sun.pos - p;
    let d = length(v);
    let cosi = max(dot(nrm, v / d), 0.0);
    let r = d / sun.au;
    var absorbs = facet_props[f * sun.facet_stride * 2u + 1u];
    if (sun.lommel_seeliger != 0.0) {
        var r = 1.0;
        if (cosi > 0.0) {
            r = 1.0 - cosi * log(1.0 + 1.0 / cosi);
        }
        absorbs = max(1.0 - min((1.0 - absorbs) * r / 0.30685281944005469, 1.0), 0.0);
    } else if (sun.hapke != 0.0) {
        let a0 = 1.0 - absorbs;
        let g = (1.0 - a0) / (1.0 + 2.0 * a0);
        absorbs = max(1.0 - min(a0 * (1.0 + 2.0 * g) / (1.0 + 2.0 * g * cosi), 1.0), 0.0);
    } else if (sun.albedo_a != 0.0 || sun.albedo_b != 0.0) {
        let i = acos(clamp(cosi, 0.0, 1.0));
        let x = i / 0.78539816339744831;
        let y = i / 1.5707963267948966;
        let y4 = (y * y) * (y * y);
        absorbs = max(absorbs - sun.albedo_a * x * x * x - sun.albedo_b * y4 * y4, 0.0);
    }
    flux[f] = sun.constant * absorbs * cosi * lit[f] / (r * r);
    incident[f] = sun.constant * cosi * lit[f] / (r * r);
    return true;
}

@compute @workgroup_size(64)
fn insolation(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (insolation_counted(gid)) {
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
