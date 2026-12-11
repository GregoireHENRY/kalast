// Roughness in the boundary condition on the GPU: what `tpm::craters` computes, for every facet at once, one
// thread a facet. The same arithmetic as the CPU's in single precision; `src/tpm/craters.rs` has the equations.
//
// `absorbed` writes what each element of a facet's crater absorbs into the flux of the stepper that holds the
// elements' columns, reading their surfaces where that stepper keeps them: a step sends a direction and a
// number, and nothing comes back. `radiance` gives what each facet sends toward an observer.

struct Params {
    // The Sun (`absorbed`) or the observer (`radiance`), a unit vector in the body's frame.
    dir: vec3<f32>,
    // The sunlight at the body (W/m2).
    flux: f32,
    n_facets: u32,
    n_elements: u32,
    // Layers of a column: element `c`'s surface is `t[c * layers]`.
    layers: u32,
    // Width of the dispatch grid in threads.
    stride: u32,
    // The share of what an element radiates that the crater takes back.
    s: f32,
    cos_rim: f32,
    // 1 for an albedo and an emissivity a facet, 0 for one pair.
    surface_stride: u32,
    has_incoming: u32,
    density: f32,
    // Planck's radiance at this wavelength (m), or over all of them for 0.
    wavelength: f32,
    sigma: f32,
    _pad: f32,
};

@group(0) @binding(0) var<uniform> p: Params;
// Twelve an element: u0, u1, phi0, width, area, its vector area (3), its centre (3), how far its edge goes.
@group(0) @binding(1) var<storage, read> elements: array<f32>;
// Nine a facet: its frame in the body's, two directions in its plane then its normal.
@group(0) @binding(2) var<storage, read> frames: array<f32>;
// Albedo and emissivity, a pair a facet or one pair.
@group(0) @binding(3) var<storage, read> surface: array<f32>;

// `absorbed`.
@group(0) @binding(4) var<storage, read> lit: array<f32>;
// Two a facet: the sunlight other facets scatter to it and their thermal radiation, as a flat facet absorbs
// them (`exchange::absorbed`).
@group(0) @binding(5) var<storage, read> incoming: array<f32>;
@group(0) @binding(6) var<storage, read> t: array<f32>;
@group(0) @binding(7) var<storage, read_write> flux: array<f32>;

// `radiance`: with `t` above, the facets' flat parts, `flat[f * layers]`, and one value a facet out.
@group(0) @binding(8) var<storage, read> flat: array<f32>;
@group(0) @binding(9) var<storage, read_write> seen: array<f32>;
// The threads that ran to their end, a count a block of 1024 (`gpu::Tally`), counted by workgroup: each thread that
// ran to its end adds itself to `tally_here`, and the workgroup's first adds the workgroup's count after a barrier,
// so that a pass the system cut short is told by its count.
@group(0) @binding(10) var<storage, read_write> tally: array<atomic<u32>>;
var<workgroup> tally_here: atomic<u32>;

const PI: f32 = 3.14159265358979;
const TAU: f32 = 6.28318530717959;
// The shadow's axis tilted by a hair, so that its circle never runs along an edge of the elements.
const TILT: vec3<f32> = vec3<f32>(7.3e-6, 3.1e-6, -5.9e-6);
// A crossing within this of a run's end is at its corner.
const NEAR: f32 = 2e-5;

fn point(u: f32, phi: f32) -> vec3<f32> {
    let rho = sqrt(max(u * (2.0 - u), 0.0));
    return vec3<f32>(rho * cos(phi), rho * sin(phi), u - 1.0);
}

fn rem(x: f32, m: f32) -> f32 {
    return x - m * floor(x / m);
}

// The cap `q . a >= c` that the rim hides, and its circle `c a + s (cos psi e1 + sin psi e2)`.
struct Shadow {
    a: vec3<f32>,
    c: f32,
    s: f32,
    radius: f32,
    e1: vec3<f32>,
    e2: vec3<f32>,
};

fn shadow_of(axis: vec3<f32>, c: f32) -> Shadow {
    let a = normalize(axis);
    var k = vec3<f32>(1.0, 0.0, 0.0);
    if (abs(a.x) >= 0.9) {
        k = vec3<f32>(0.0, 1.0, 0.0);
    }
    let e1 = normalize(cross(a, k));
    let e2 = cross(a, e1);
    return Shadow(a, c, sqrt(max(1.0 - c * c, 0.0)), acos(clamp(c, -1.0, 1.0)), e1, e2);
}

fn on_circle(sh: Shadow, psi: f32) -> vec3<f32> {
    return sh.c * sh.a + sh.s * (cos(psi) * sh.e1 + sin(psi) * sh.e2);
}

fn angle_of(sh: Shadow, q: vec3<f32>) -> f32 {
    return atan2(dot(q, sh.e2), dot(q, sh.e1));
}

// Half of `int q x dq` along the circle from psi0 to psi1, the cap on the left.
fn arc(sh: Shadow, psi0: f32, psi1: f32) -> vec3<f32> {
    let ds = sin(psi1) - sin(psi0);
    let dc = cos(psi1) - cos(psi0);
    return 0.5 * (-sh.c * sh.s * (sh.e1 * ds - sh.e2 * dc) + sh.s * sh.s * (psi1 - psi0) * sh.a);
}

fn holds(q: vec3<f32>, u0: f32, u1: f32, phi0: f32, width: f32) -> bool {
    let u = 1.0 + q.z;
    return u >= u0 && u <= u1 && rem(atan2(q.y, q.x) - phi0, TAU) <= width;
}

fn meridian(theta: f32, phi: f32) -> vec3<f32> {
    return vec3<f32>(sin(theta) * cos(phi), sin(theta) * sin(phi), -cos(theta));
}

// `int q dA` over the part of the element inside the cap: each edge's runs inside the other region, the
// element's in its own sense, the circle's with the cap on its left (Stokes, see `craters::Shadow::within`).
fn within(sh: Shadow, u0: f32, u1: f32, phi0: f32, width: f32) -> vec3<f32> {
    let phi1 = phi0 + width;
    let t0 = acos(clamp(1.0 - u0, -1.0, 1.0));
    let t1 = acos(clamp(1.0 - u1, -1.0, 1.0));
    var v = vec3<f32>(0.0);
    var crossings: array<f32, 16>;
    var n = 0u;
    for (var edge = 0u; edge < 4u; edge++) {
        var cuts: array<f32, 2>;
        var m = 0u;
        if (edge == 0u || edge == 2u) {
            // Along a circle of latitude: from phi0 to phi1 at u0, back at u1.
            var u = u0;
            var start = phi0;
            var end = phi1;
            if (edge == 2u) {
                u = u1;
                start = phi1;
                end = phi0;
            }
            let rho = sqrt(max(u * (2.0 - u), 0.0));
            let z = u - 1.0;
            let side = length(sh.a.xy) * rho;
            if (side > 1e-12) {
                let q = (sh.c - z * sh.a.z) / side;
                if (abs(q) < 1.0) {
                    let toward = atan2(sh.a.y, sh.a.x);
                    let off = acos(q);
                    for (var j = 0u; j < 2u; j++) {
                        var phi = toward + off;
                        if (j == 1u) {
                            phi = toward - off;
                        }
                        var tt: f32;
                        if (end > start) {
                            tt = rem(phi - start, TAU) / (end - start);
                        } else {
                            tt = rem(start - phi, TAU) / (start - end);
                        }
                        if (tt * abs(end - start) > TAU - NEAR) {
                            tt = 0.0;
                        }
                        if (tt > NEAR && tt < 1.0 - NEAR) {
                            cuts[m] = tt;
                            m++;
                        } else if (tt <= 1.0 + NEAR && n < 16u) {
                            crossings[n] = angle_of(sh, point(u, start + min(tt, 1.0) * (end - start)));
                            n++;
                        }
                    }
                }
            }
            if (m == 2u && cuts[1] < cuts[0]) {
                let x = cuts[0];
                cuts[0] = cuts[1];
                cuts[1] = x;
            }
            var last = 0.0;
            for (var i = 0u; i <= m; i++) {
                var cut = 1.0;
                if (i < m) {
                    cut = cuts[i];
                }
                let fa = start + last * (end - start);
                let fb = start + cut * (end - start);
                if (dot(point(u, 0.5 * (fa + fb)), sh.a) > sh.c) {
                    v += vec3<f32>(-0.5 * z * rho * (sin(fb) - sin(fa)), 0.5 * z * rho * (cos(fb) - cos(fa)), 0.5 * rho * rho * (fb - fa));
                }
                if (i < m && n < 16u) {
                    crossings[n] = angle_of(sh, point(u, fb));
                    n++;
                }
                last = cut;
            }
        } else {
            // Along a meridian: up phi1 from t0 to t1, down phi0.
            var phi = phi1;
            var start = t0;
            var end = t1;
            if (edge == 3u) {
                phi = phi0;
                start = t1;
                end = t0;
            }
            let pp = sh.a.x * cos(phi) + sh.a.y * sin(phi);
            let qq = -sh.a.z;
            let size = sqrt(pp * pp + qq * qq);
            if (size > 1e-12 && abs(sh.c / size) < 1.0) {
                let toward = atan2(pp, qq);
                let off = acos(sh.c / size);
                for (var j = 0u; j < 2u; j++) {
                    var th = toward + off;
                    if (j == 1u) {
                        th = toward - off;
                    }
                    th = rem(th + PI, TAU) - PI;
                    let along = (th - start) / (end - start);
                    if (along > NEAR && along < 1.0 - NEAR) {
                        cuts[m] = along;
                        m++;
                    } else if (along >= -NEAR && along <= 1.0 + NEAR && n < 16u) {
                        crossings[n] = angle_of(sh, meridian(start + clamp(along, 0.0, 1.0) * (end - start), phi));
                        n++;
                    }
                }
            }
            if (m == 2u && cuts[1] < cuts[0]) {
                let x = cuts[0];
                cuts[0] = cuts[1];
                cuts[1] = x;
            }
            var last = 0.0;
            for (var i = 0u; i <= m; i++) {
                var cut = 1.0;
                if (i < m) {
                    cut = cuts[i];
                }
                let ta = start + last * (end - start);
                let tb = start + cut * (end - start);
                if (dot(meridian(0.5 * (ta + tb), phi), sh.a) > sh.c) {
                    v += vec3<f32>(0.5 * sin(phi) * (tb - ta), -0.5 * cos(phi) * (tb - ta), 0.0);
                }
                if (i < m && n < 16u) {
                    crossings[n] = angle_of(sh, meridian(tb, phi));
                    n++;
                }
                last = cut;
            }
        }
    }
    // The circle's runs inside the element.
    if (n == 0u) {
        if (holds(on_circle(sh, 0.0), u0, u1, phi0, width)) {
            v += arc(sh, 0.0, TAU);
        }
    } else {
        for (var i = 1u; i < n; i++) {
            let x = crossings[i];
            var j = i;
            while (j > 0u && crossings[j - 1u] > x) {
                crossings[j] = crossings[j - 1u];
                j--;
            }
            crossings[j] = x;
        }
        for (var i = 0u; i < n; i++) {
            let a = crossings[i];
            var b = crossings[0] + TAU;
            if (i + 1u < n) {
                b = crossings[i + 1u];
            }
            if (holds(on_circle(sh, 0.5 * (a + b)), u0, u1, phi0, width)) {
                v += arc(sh, a, b);
            }
        }
    }
    return v;
}

// Element `k`'s mean of `max(mu, 0)` where the rim does not hide the direction `d` (the facet's frame).
fn share(k: u32, d: vec3<f32>, sh: Shadow) -> f32 {
    let b = 12u * k;
    let area = elements[b + 4u];
    let whole = vec3<f32>(elements[b + 5u], elements[b + 6u], elements[b + 7u]);
    let centre = vec3<f32>(elements[b + 8u], elements[b + 9u], elements[b + 10u]);
    let apart = acos(clamp(dot(centre, sh.a), -1.0, 1.0));
    var lit = whole;
    if (apart + elements[b + 11u] < sh.radius) {
        lit = vec3<f32>(0.0);
    } else if (apart - elements[b + 11u] <= sh.radius) {
        lit = whole - within(sh, elements[b], elements[b + 1u], elements[b + 2u], elements[b + 3u]);
    }
    return max(-dot(d, lit) / area, 0.0);
}

// A direction of the body's frame in facet `f`'s.
fn local(f: u32, v: vec3<f32>) -> vec3<f32> {
    let i = 9u * f;
    return vec3<f32>(
        dot(vec3<f32>(frames[i], frames[i + 1u], frames[i + 2u]), v),
        dot(vec3<f32>(frames[i + 3u], frames[i + 4u], frames[i + 5u]), v),
        dot(vec3<f32>(frames[i + 6u], frames[i + 7u], frames[i + 8u]), v),
    );
}

// The rim's shadow (or what it hides from an observer) for a direction at the height `d.z`.
fn hidden(d: vec3<f32>) -> Shadow {
    return shadow_of(vec3<f32>(2.0 * d.z * d.x, 2.0 * d.z * d.y, 2.0 * d.z * d.z - 1.0) + TILT, p.cos_rim);
}

// What each element of each facet absorbs (W/m2).
fn absorbed_counted(gid: vec3<u32>) -> bool {
    let f = gid.y * p.stride + gid.x;
    if (f >= p.n_facets) {
        return false;
    }
    let n = p.n_elements;
    let first = f * n;
    let d = local(f, p.dir);
    let sp = 2u * f * p.surface_stride;
    let a = surface[sp];
    let e = surface[sp + 1u];
    let l = lit[f];
    var ev = 0.0;
    var eir = 0.0;
    if (p.has_incoming == 1u) {
        ev = incoming[2u * f] / (1.0 - a);
        eir = incoming[2u * f + 1u] / e;
    }
    let s = p.s;
    // The elements' shares of the sunlight, kept in the flux until the crater's own light is known.
    var dbar = 0.0;
    if (d.z > 0.0) {
        let sh = hidden(d);
        for (var k = 0u; k < n; k++) {
            let dk = share(k, d, sh);
            flux[first + k] = dk;
            dbar += dk;
        }
    } else {
        for (var k = 0u; k < n; k++) {
            flux[first + k] = 0.0;
        }
    }
    dbar = dbar / f32(n);
    var emitted = 0.0;
    for (var k = 0u; k < n; k++) {
        let tk = t[(first + k) * p.layers];
        emitted += tk * tk * tk * tk;
    }
    emitted = emitted * e * p.sigma / f32(n);
    let jv = a * (p.flux * l * dbar + (1.0 - s) * ev) / (1.0 - a * s);
    let jir = (emitted + (1.0 - e) * (1.0 - s) * eir) / (1.0 - (1.0 - e) * s);
    let crater_light = (1.0 - a) * ((1.0 - s) * ev + s * jv) + e * ((1.0 - s) * eir + s * jir);
    for (var k = 0u; k < n; k++) {
        flux[first + k] = (1.0 - a) * p.flux * l * flux[first + k] + crater_light;
    }
    return true;
}

@compute @workgroup_size(64)
fn absorbed(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
        @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
    if (absorbed_counted(gid)) {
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

// Planck's radiance at `p.wavelength` (W/m2/m/sr), or `sigma T^4 / pi` over all wavelengths (W/m2/sr).
fn radiance_of(temperature: f32) -> f32 {
    if (p.wavelength <= 0.0) {
        let t2 = temperature * temperature;
        return p.sigma * t2 * t2 / PI;
    }
    if (temperature <= 0.0) {
        return 0.0;
    }
    let x = 1.438769e-2 / (p.wavelength * temperature);
    if (x >= 80.0) {
        return 0.0;
    }
    let l2 = p.wavelength * p.wavelength;
    return 1.191e-16 / (l2 * l2 * p.wavelength) / (exp(x) - 1.0);
}

// What each facet sends toward the observer, per unit of its area: its flat part's `e B mu_e` and its crater's,
// with what the crater reflects, weighed by the share the craters cover.
fn radiance_counted(gid: vec3<u32>) -> bool {
    let f = gid.y * p.stride + gid.x;
    if (f >= p.n_facets) {
        return false;
    }
    let d = local(f, p.dir);
    if (!(d.z > 0.0)) {
        seen[f] = 0.0;
        return true;
    }
    let n = p.n_elements;
    let e = surface[2u * f * p.surface_stride + 1u];
    let s = p.s;
    let sh = hidden(d);
    var shown = 0.0;
    var all = 0.0;
    for (var k = 0u; k < n; k++) {
        let eb = e * radiance_of(t[(f * n + k) * p.layers]);
        shown += eb * share(k, d, sh);
        all += eb;
    }
    let crater = shown / (f32(n) * (1.0 - s)) + d.z * (1.0 - e) * s * (all / f32(n)) / (1.0 - (1.0 - e) * s);
    let plain = e * radiance_of(flat[f * p.layers]) * d.z;
    seen[f] = (1.0 - p.density) * plain + p.density * crater;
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
