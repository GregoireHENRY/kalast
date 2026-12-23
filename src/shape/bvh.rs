//! Rays against a shape model: a bounding volume hierarchy over its
//! triangles, binned by the surface area heuristic, traversed nearest child
//! first. What hides a point from a camera, or the Sun from it.

use super::{F, V3};

/// A node: its box, and either two children -- `first`, `first + 1` -- or,
/// a leaf, `count` triangles from `first`.
#[derive(Clone, Copy)]
struct Node {
    lo: [f32; 3],
    hi: [f32; 3],
    first: u32,
    count: u32,
}

/// The hierarchy, its triangles in its own order, `f32`: a millimetre on a
/// body of kilometres.
pub struct Bvh {
    nodes: Vec<Node>,
    tris: Vec<[[f32; 3]; 3]>,
    /// The facet each of `tris` is, in the mesh's order.
    ids: Vec<u32>,
}

const BINS: usize = 12;
const LEAF: usize = 4;

/// How many rays go through the tree together ([`Bvh::blocked_pack`]).
pub const PACK: usize = 8;

/// A number a ray.
type Lanes = [f32; PACK];

/// Rays side by side: those of points near one another towards the same
/// camera, or the same Sun, go through nearly the same boxes.
#[derive(Clone, Copy)]
#[repr(align(32))]
pub struct Rays {
    o: [Lanes; 3],
    d: [Lanes; 3],
    inv: [Lanes; 3],
    far: Lanes,
}

impl Rays {
    /// From each origin along its unit direction, as far as its number; at
    /// most [`PACK`] of them.
    pub fn new(rays: impl Iterator<Item = (V3, V3, F)>) -> Rays {
        let mut r = Rays { o: [[0.0; PACK]; 3], d: [[0.0; PACK]; 3], inv: [[0.0; PACK]; 3], far: [0.0; PACK] };
        for (i, (o, d, far)) in rays.take(PACK).enumerate() {
            for (a, (o, d)) in [(o.x, d.x), (o.y, d.y), (o.z, d.z)].into_iter().enumerate() {
                r.o[a][i] = o as f32;
                r.d[a][i] = d as f32;
                r.inv[a][i] = 1.0 / d as f32;
            }
            r.far[i] = far as f32;
        }
        r
    }
}

impl Bvh {
    /// Over `indices`' triangles of `positions`. Three seconds or so for 4M.
    pub fn new<P: Copy + Into<V3>>(positions: &[P], indices: &[u32]) -> Bvh {
        let count = indices.len() / 3;
        let corner = |f: usize, k: usize| -> [f32; 3] {
            let p: V3 = positions[indices[3 * f + k] as usize].into();
            [p.x as f32, p.y as f32, p.z as f32]
        };
        let tris: Vec<[[f32; 3]; 3]> = (0..count).map(|f| [corner(f, 0), corner(f, 1), corner(f, 2)]).collect();
        let centres: Vec<[f32; 3]> = tris
            .iter()
            .map(|t| std::array::from_fn(|a| (t[0][a] + t[1][a] + t[2][a]) / 3.0))
            .collect();
        let mut ids: Vec<u32> = (0..count as u32).collect();
        let mut nodes = Vec::with_capacity(2 * count / LEAF + 1);
        nodes.push(Node { lo: [0.0; 3], hi: [0.0; 3], first: 0, count: count as u32 });
        // Split nodes until each leaf holds a few triangles or splitting
        // would cost more than it saves.
        let mut stack = vec![0usize];
        while let Some(at) = stack.pop() {
            let (first, count) = (nodes[at].first as usize, nodes[at].count as usize);
            let span = &ids[first..first + count];
            let (lo, hi) = bounds(span.iter().map(|&i| &tris[i as usize]));
            nodes[at].lo = lo;
            nodes[at].hi = hi;
            if count <= LEAF {
                continue;
            }
            let Some((axis, split)) = best_split(span, &tris, &centres) else {
                continue;
            };
            // Partition by the centre's bin.
            let span = &mut ids[first..first + count];
            let mut left = 0;
            for k in 0..count {
                if centres[span[k] as usize][axis] < split {
                    span.swap(k, left);
                    left += 1;
                }
            }
            if left == 0 || left == count {
                continue;
            }
            let child = nodes.len();
            nodes.push(Node { lo: [0.0; 3], hi: [0.0; 3], first: first as u32, count: left as u32 });
            nodes.push(Node { lo: [0.0; 3], hi: [0.0; 3], first: (first + left) as u32, count: (count - left) as u32 });
            nodes[at].first = child as u32;
            nodes[at].count = 0;
            stack.push(child);
            stack.push(child + 1);
        }
        let tris = ids.iter().map(|&i| tris[i as usize]).collect();
        Bvh { nodes, tris, ids }
    }

    /// Whether a triangle meets the ray from `origin` along unit `dir`
    /// before `far`, facets for which `skip` holds aside.
    pub fn blocked(&self, origin: V3, dir: V3, far: F, skip: &dyn Fn(u32) -> bool) -> bool {
        self.trace(origin, dir, far, true, skip).is_some()
    }

    /// [`Bvh::blocked`] for the rays of `on` (a bit each), no facet skipped:
    /// the bits of those that meet a triangle. The same tests of the same
    /// numbers for each, and so the same answers; the rays go through the
    /// tree together, a box or a triangle against all of them at once.
    pub fn blocked_pack(&self, rays: &Rays, on: u32) -> u32 {
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor has what the function is compiled for.
            return unsafe { self.pack_avx2(rays, on) };
        }
        self.pack(rays, on, enters, triangles)
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn pack_avx2(&self, rays: &Rays, on: u32) -> u32 {
        self.pack(rays, on, |n, r| avx2::enters(n, r), |t, r| avx2::triangles(t, r))
    }

    /// The way through the tree, with the two tests it makes.
    #[inline(always)]
    fn pack(&self, rays: &Rays, on: u32, enters: impl Fn(&Node, &Rays) -> (u32, Lanes), triangles: impl Fn(&[[f32; 3]; 3], &Rays) -> u32) -> u32 {
        if self.tris.is_empty() {
            return 0;
        }
        let mut met = 0;
        // A leaf's triangles, for the rays that enter it.
        let leaf = |node: &Node, on: u32, met: &mut u32| {
            let first = node.first as usize;
            for t in &self.tris[first..first + node.count as usize] {
                *met |= triangles(t, rays) & on;
            }
        };
        let root = &self.nodes[0];
        if root.count > 0 {
            leaf(root, on, &mut met);
            return met;
        }
        let mut stack = [(0u32, 0u32); 128];
        let mut top = 0;
        let (mut at, mut left) = (root.first, on);
        loop {
            // The two boxes in the one that `left` entered: their first is `at`.
            let (a, b) = (&self.nodes[at as usize], &self.nodes[at as usize + 1]);
            let (in_a, ta) = enters(a, rays);
            let (in_b, tb) = enters(b, rays);
            let (mut in_a, mut in_b) = (in_a & left, in_b & left);
            if a.count > 0 && in_a != 0 {
                leaf(a, in_a, &mut met);
                in_a = 0;
            }
            if b.count > 0 && in_b != 0 {
                leaf(b, in_b, &mut met);
                in_b = 0;
            }
            // On into the nearer of what is left, by its first ray; the other waits.
            left = if in_a != 0 && in_b != 0 {
                let lane = left.trailing_zeros() as usize;
                let (near, far) = if ta[lane] <= tb[lane] { ((a, in_a), (b, in_b)) } else { ((b, in_b), (a, in_a)) };
                stack[top] = (far.0.first, far.1);
                top += 1;
                at = near.0.first;
                near.1
            } else if in_a != 0 {
                at = a.first;
                in_a
            } else {
                at = b.first;
                in_b
            } & !met; // a ray that has met one is done
            while left == 0 {
                if top == 0 {
                    return met;
                }
                top -= 1;
                at = stack[top].0;
                left = stack[top].1 & !met;
            }
        }
    }

    /// The first triangle the ray meets before `far`: its distance and its
    /// facet in the mesh's order.
    pub fn first(&self, origin: V3, dir: V3, far: F, skip: &dyn Fn(u32) -> bool) -> Option<(F, u32)> {
        self.trace(origin, dir, far, false, skip)
    }

    /// How many triangles the ray from `origin` along unit `dir` meets: odd
    /// inside a closed mesh, even outside.
    pub fn crossings(&self, origin: V3, dir: V3) -> usize {
        if self.tris.is_empty() {
            return 0;
        }
        let o = [origin.x as f32, origin.y as f32, origin.z as f32];
        let d = [dir.x as f32, dir.y as f32, dir.z as f32];
        let inv = d.map(|x| 1.0 / x);
        let mut count = 0;
        let mut stack = [0u32; 128];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let node = &self.nodes[stack[top] as usize];
            if node.count > 0 {
                let first = node.first as usize;
                for k in first..first + node.count as usize {
                    if triangle(&self.tris[k], o, d).is_some() {
                        count += 1;
                    }
                }
                continue;
            }
            for child in [node.first as usize, node.first as usize + 1] {
                if enter(&self.nodes[child], o, inv, f32::INFINITY).is_some() {
                    stack[top] = child as u32;
                    top += 1;
                }
            }
        }
        count
    }

    fn trace(&self, origin: V3, dir: V3, far: F, any: bool, skip: &dyn Fn(u32) -> bool) -> Option<(F, u32)> {
        if self.tris.is_empty() {
            return None;
        }
        let o = [origin.x as f32, origin.y as f32, origin.z as f32];
        let d = [dir.x as f32, dir.y as f32, dir.z as f32];
        let inv = d.map(|x| 1.0 / x);
        let mut best = far as f32;
        let mut hit = None;
        let mut stack = [0u32; 128];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let node = &self.nodes[stack[top] as usize];
            if node.count > 0 {
                let first = node.first as usize;
                for k in first..first + node.count as usize {
                    let id = self.ids[k];
                    if let Some(t) = triangle(&self.tris[k], o, d) {
                        if t < best && !skip(id) {
                            best = t;
                            hit = Some((t as F, id));
                            if any {
                                return hit;
                            }
                        }
                    }
                }
                continue;
            }
            let (a, b) = (node.first as usize, node.first as usize + 1);
            let ta = enter(&self.nodes[a], o, inv, best);
            let tb = enter(&self.nodes[b], o, inv, best);
            // The nearer child last, popped first.
            match (ta, tb) {
                (Some(ta), Some(tb)) => {
                    let (near, far) = if ta <= tb { (a, b) } else { (b, a) };
                    stack[top] = far as u32;
                    stack[top + 1] = near as u32;
                    top += 2;
                }
                (Some(_), None) => {
                    stack[top] = a as u32;
                    top += 1;
                }
                (None, Some(_)) => {
                    stack[top] = b as u32;
                    top += 1;
                }
                (None, None) => {}
            }
        }
        hit
    }
}

fn bounds<'a>(tris: impl Iterator<Item = &'a [[f32; 3]; 3]>) -> ([f32; 3], [f32; 3]) {
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for t in tris {
        for p in t {
            for a in 0..3 {
                lo[a] = lo[a].min(p[a]);
                hi[a] = hi[a].max(p[a]);
            }
        }
    }
    (lo, hi)
}

fn area(lo: [f32; 3], hi: [f32; 3]) -> f32 {
    let e = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    if e[0] < 0.0 {
        return 0.0;
    }
    e[0] * e[1] + e[1] * e[2] + e[2] * e[0]
}

/// The axis and the plane across it that split `span` cheapest, by the
/// surface area heuristic over `BINS` bins of the centres; `None` when no
/// split costs less than the leaf.
fn best_split(span: &[u32], tris: &[[[f32; 3]; 3]], centres: &[[f32; 3]]) -> Option<(usize, f32)> {
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for &i in span {
        let c = centres[i as usize];
        for a in 0..3 {
            lo[a] = lo[a].min(c[a]);
            hi[a] = hi[a].max(c[a]);
        }
    }
    let mut best: Option<(f32, usize, f32)> = None;
    for axis in 0..3 {
        let extent = hi[axis] - lo[axis];
        if !(extent > 0.0) {
            continue;
        }
        let scale = BINS as f32 / extent;
        let mut counts = [0usize; BINS];
        let mut boxes = [([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]); BINS];
        for &i in span {
            let b = (((centres[i as usize][axis] - lo[axis]) * scale) as usize).min(BINS - 1);
            counts[b] += 1;
            let (bl, bh) = &mut boxes[b];
            for p in &tris[i as usize] {
                for a in 0..3 {
                    bl[a] = bl[a].min(p[a]);
                    bh[a] = bh[a].max(p[a]);
                }
            }
        }
        // Left of each plane, then right of it.
        let mut left = [(0usize, 0f32); BINS - 1];
        let (mut n, mut bl, mut bh) = (0, [f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for b in 0..BINS - 1 {
            n += counts[b];
            for a in 0..3 {
                bl[a] = bl[a].min(boxes[b].0[a]);
                bh[a] = bh[a].max(boxes[b].1[a]);
            }
            left[b] = (n, area(bl, bh));
        }
        let (mut n, mut bl, mut bh) = (0, [f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for b in (1..BINS).rev() {
            n += counts[b];
            for a in 0..3 {
                bl[a] = bl[a].min(boxes[b].0[a]);
                bh[a] = bh[a].max(boxes[b].1[a]);
            }
            let (nl, al) = left[b - 1];
            if nl == 0 || n == 0 {
                continue;
            }
            let cost = nl as f32 * al + n as f32 * area(bl, bh);
            if best.is_none_or(|(c, _, _)| cost < c) {
                best = Some((cost, axis, lo[axis] + b as f32 / scale));
            }
        }
    }
    let (cost, axis, split) = best?;
    let (blo, bhi) = bounds(span.iter().map(|&i| &tris[i as usize]));
    // A leaf costs its triangles; a split, a traversal step more.
    (cost < (span.len() as f32 - 1.0) * area(blo, bhi) || span.len() > 4 * LEAF).then_some((axis, split))
}

/// Where the ray enters the box, if before `far`.
#[inline]
fn enter(node: &Node, o: [f32; 3], inv: [f32; 3], far: f32) -> Option<f32> {
    let (mut t0, mut t1) = (0f32, far);
    for a in 0..3 {
        let ta = (node.lo[a] - o[a]) * inv[a];
        let tb = (node.hi[a] - o[a]) * inv[a];
        let (ta, tb) = if ta <= tb { (ta, tb) } else { (tb, ta) };
        // NaN, from a zero direction on a box's face, leaves the bound.
        t0 = if ta > t0 { ta } else { t0 };
        t1 = if tb < t1 { tb } else { t1 };
    }
    (t0 <= t1).then_some(t0)
}

/// A bit a lane that holds.
#[inline(always)]
fn bits(holds: [bool; PACK]) -> u32 {
    holds.iter().enumerate().fold(0, |m, (i, &h)| m | (h as u32) << i)
}

/// [`enter`] for each ray, against its `far`: a bit where it enters, and
/// where.
#[inline(always)]
fn enters(node: &Node, r: &Rays) -> (u32, Lanes) {
    let (mut t0, mut t1) = ([0f32; PACK], r.far);
    for a in 0..3 {
        for i in 0..PACK {
            let ta = (node.lo[a] - r.o[a][i]) * r.inv[a][i];
            let tb = (node.hi[a] - r.o[a][i]) * r.inv[a][i];
            let (ta, tb) = if ta <= tb { (ta, tb) } else { (tb, ta) };
            t0[i] = if ta > t0[i] { ta } else { t0[i] };
            t1[i] = if tb < t1[i] { tb } else { t1[i] };
        }
    }
    (bits(std::array::from_fn(|i| t0[i] <= t1[i])), t0)
}

/// [`triangle`] for each ray: a bit where it meets it before its `far`.
#[inline(always)]
fn triangles(t: &[[f32; 3]; 3], r: &Rays) -> u32 {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let e1 = sub(t[1], t[0]);
    let e2 = sub(t[2], t[0]);
    let mut meets = [false; PACK];
    for i in 0..PACK {
        let (o, d) = ([r.o[0][i], r.o[1][i], r.o[2][i]], [r.d[0][i], r.d[1][i], r.d[2][i]]);
        let p = cross(d, e2);
        let det = dot(e1, p);
        let inv = 1.0 / det;
        let s = sub(o, t[0]);
        let u = dot(s, p) * inv;
        let q = cross(s, e1);
        let v = dot(d, q) * inv;
        let at = dot(e2, q) * inv;
        // Every test made: no ray waits for another's branch.
        meets[i] = !(det.abs() < 1e-20) & (u >= 0.0) & (u <= 1.0) & !(v < 0.0) & !(u + v > 1.0) & (at > 0.0) & (at < r.far[i]);
    }
    bits(meets)
}

/// The same two tests in the processor's own instructions, which the
/// compiler does not make of the loops over the lanes.
#[cfg(target_arch = "x86_64")]
mod avx2 {
    use super::{Lanes, Node, Rays, PACK};
    use std::arch::x86_64::*;

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn enters(node: &Node, r: &Rays) -> (u32, Lanes) {
        // SAFETY: loads and stores of whole arrays of eight.
        unsafe {
            let (mut t0, mut t1) = (_mm256_setzero_ps(), _mm256_loadu_ps(r.far.as_ptr()));
            for a in 0..3 {
                let (o, inv) = (_mm256_loadu_ps(r.o[a].as_ptr()), _mm256_loadu_ps(r.inv[a].as_ptr()));
                let ta = _mm256_mul_ps(_mm256_sub_ps(_mm256_set1_ps(node.lo[a]), o), inv);
                let tb = _mm256_mul_ps(_mm256_sub_ps(_mm256_set1_ps(node.hi[a]), o), inv);
                // `if ta <= tb`: a NaN swaps them, as there.
                let le = _mm256_cmp_ps::<_CMP_LE_OQ>(ta, tb);
                let (near, far) = (_mm256_blendv_ps(tb, ta, le), _mm256_blendv_ps(ta, tb, le));
                // max(a, b) is `if a > b { a } else { b }`, a NaN giving b; min so too.
                t0 = _mm256_max_ps(near, t0);
                t1 = _mm256_min_ps(far, t1);
            }
            let mut at = [0f32; PACK];
            _mm256_storeu_ps(at.as_mut_ptr(), t0);
            (_mm256_movemask_ps(_mm256_cmp_ps::<_CMP_LE_OQ>(t0, t1)) as u32, at)
        }
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn triangles(t: &[[f32; 3]; 3], r: &Rays) -> u32 {
        // SAFETY: loads of whole arrays of eight.
        unsafe {
            let all = |x: [f32; 3]| [_mm256_set1_ps(x[0]), _mm256_set1_ps(x[1]), _mm256_set1_ps(x[2])];
            let of = |x: &[Lanes; 3]| [_mm256_loadu_ps(x[0].as_ptr()), _mm256_loadu_ps(x[1].as_ptr()), _mm256_loadu_ps(x[2].as_ptr())];
            let sub = |a: [__m256; 3], b: [__m256; 3]| [_mm256_sub_ps(a[0], b[0]), _mm256_sub_ps(a[1], b[1]), _mm256_sub_ps(a[2], b[2])];
            let less = |a, b, c, d| _mm256_sub_ps(_mm256_mul_ps(a, b), _mm256_mul_ps(c, d));
            let cross = |a: [__m256; 3], b: [__m256; 3]| [less(a[1], b[2], a[2], b[1]), less(a[2], b[0], a[0], b[2]), less(a[0], b[1], a[1], b[0])];
            let dot = |a: [__m256; 3], b: [__m256; 3]| _mm256_add_ps(_mm256_add_ps(_mm256_mul_ps(a[0], b[0]), _mm256_mul_ps(a[1], b[1])), _mm256_mul_ps(a[2], b[2]));
            let edge = |k: usize| all([t[k][0] - t[0][0], t[k][1] - t[0][1], t[k][2] - t[0][2]]);
            let (e1, e2, o, d) = (edge(1), edge(2), of(&r.o), of(&r.d));
            let (zero, one) = (_mm256_setzero_ps(), _mm256_set1_ps(1.0));
            let p = cross(d, e2);
            let det = dot(e1, p);
            let inv = _mm256_div_ps(one, det);
            let s = sub(o, all(t[0]));
            let u = _mm256_mul_ps(dot(s, p), inv);
            let q = cross(s, e1);
            let v = _mm256_mul_ps(dot(d, q), inv);
            let at = _mm256_mul_ps(dot(e2, q), inv);
            let size = _mm256_andnot_ps(_mm256_set1_ps(-0.0), det);
            let holds = [
                _mm256_cmp_ps::<_CMP_NLT_UQ>(size, _mm256_set1_ps(1e-20)),
                _mm256_cmp_ps::<_CMP_GE_OQ>(u, zero),
                _mm256_cmp_ps::<_CMP_LE_OQ>(u, one),
                _mm256_cmp_ps::<_CMP_NLT_UQ>(v, zero),
                _mm256_cmp_ps::<_CMP_NGT_UQ>(_mm256_add_ps(u, v), one),
                _mm256_cmp_ps::<_CMP_GT_OQ>(at, zero),
                _mm256_cmp_ps::<_CMP_LT_OQ>(at, _mm256_loadu_ps(r.far.as_ptr())),
            ];
            _mm256_movemask_ps(holds.into_iter().reduce(|a, b| _mm256_and_ps(a, b)).expect("seven")) as u32
        }
    }
}

/// Moller-Trumbore: the distance along the ray to the triangle, either
/// side of it.
#[inline]
fn triangle(t: &[[f32; 3]; 3], o: [f32; 3], d: [f32; 3]) -> Option<f32> {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let e1 = sub(t[1], t[0]);
    let e2 = sub(t[2], t[0]);
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-20 {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub(o, t[0]);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(d, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(e2, q) * inv;
    (t > 0.0).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit cube's twelve triangles.
    fn cube() -> (Vec<V3>, Vec<u32>) {
        let p: Vec<V3> = (0..8).map(|k| V3::new((k & 1) as F, ((k >> 1) & 1) as F, ((k >> 2) & 1) as F)).collect();
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let mut idx = vec![];
        for q in quads {
            idx.extend_from_slice(&[q[0], q[1], q[2], q[0], q[2], q[3]]);
        }
        (p, idx)
    }

    #[test]
    fn rays_meet_the_cube_where_they_should() {
        let (p, idx) = cube();
        let bvh = Bvh::new(&p, &idx);
        let none = |_: u32| false;
        let (t, _) = bvh.first(V3::new(0.5, 0.5, -2.0), V3::Z, 10.0, &none).unwrap();
        assert!((t - 2.0).abs() < 1e-6, "{t}");
        assert!(bvh.first(V3::new(2.0, 0.5, -2.0), V3::Z, 10.0, &none).is_none());
        assert!(!bvh.blocked(V3::new(0.5, 0.5, -2.0), V3::Z, 1.5, &none));
        // From inside, out through the top.
        let (t, f) = bvh.first(V3::new(0.3, 0.6, 0.5), V3::Z, 10.0, &none).unwrap();
        assert!((t - 0.5).abs() < 1e-6);
        // Skipping that facet, the ray leaves through its twin or not at all.
        let skip = move |g: u32| g == f;
        assert!(bvh.first(V3::new(0.3, 0.6, 0.5), V3::Z, 10.0, &skip).is_none_or(|(_, g)| g != f));
    }

    /// A bumpy sheet of `2 (n - 1)^2` triangles.
    fn sheet(n: usize) -> (Vec<V3>, Vec<u32>) {
        let mut p = vec![];
        for j in 0..n {
            for i in 0..n {
                let (x, y) = (i as F / 10.0, j as F / 10.0);
                p.push(V3::new(x, y, (x * 1.3).sin() * (y * 0.7).cos()));
            }
        }
        let mut idx = vec![];
        for j in 0..n - 1 {
            for i in 0..n - 1 {
                let a = (j * n + i) as u32;
                idx.extend_from_slice(&[a, a + 1, a + n as u32 + 1, a, a + n as u32 + 1, a + n as u32]);
            }
        }
        (p, idx)
    }

    /// Numbers from 0 to 1, the same every time.
    fn numbers() -> impl FnMut() -> F {
        let mut seed = 12345u64;
        move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 11) as F / (1u64 << 53) as F
        }
    }

    #[test]
    fn a_pack_of_rays_has_each_rays_own_answer() {
        let (p, idx) = sheet(101);
        let none = |_: u32| false;
        let mut rand = numbers();
        let (mut met, mut free) = (0, 0);
        for few in [idx.len() / 3, 3, 0] {
            // The whole sheet; three triangles, the root a leaf; none at all.
            let bvh = Bvh::new(&p, &idx[..3 * few]);
            for k in 0..3000 {
                // Rays from about one place, one way or every way, some along an axis, some short.
                let (at, way) = (V3::new(rand() * 10.0, rand() * 10.0, rand() * 2.4 - 1.2), V3::new(rand() - 0.5, rand() - 0.5, rand() - 0.3));
                let wide = if k % 3 == 0 { 2.0 } else { 0.05 };
                let rays: [(V3, V3, F); PACK] = std::array::from_fn(|i| {
                    let mut turned = || V3::new(rand() - 0.5, rand() - 0.5, rand() - 0.5) * wide;
                    let (o, mut d) = (at + turned(), way + turned());
                    if (k + i) % 7 == 0 {
                        d = [V3::X, V3::NEG_Y, V3::Z][(k + i) % 3];
                    }
                    (o, d.normalize(), if (k + i) % 5 == 0 { rand() } else { F::INFINITY })
                });
                let pack = Rays::new(rays.into_iter());
                let on = if k % 4 == 0 { (rand() * 256.0) as u32 } else { 255 };
                let alone = rays.iter().enumerate().filter(|(i, r)| on >> i & 1 == 1 && bvh.blocked(r.0, r.1, r.2, &none)).fold(0, |m, (i, _)| m | 1 << i);
                assert_eq!(bvh.blocked_pack(&pack, on), alone, "{rays:?}");
                assert_eq!(bvh.pack(&pack, on, enters, triangles), alone, "without the processor's own instructions: {rays:?}");
                met += alone.count_ones();
                free += (on & !alone).count_ones();
            }
        }
        assert!(met > 5000 && free > 5000, "{met} met one, {free} none");
    }

    #[test]
    fn many_triangles_agree_with_brute_force() {
        // 20k triangles, rays from above at random.
        let (p, idx) = sheet(101);
        let bvh = Bvh::new(&p, &idx);
        let none = |_: u32| false;
        let mut rand = numbers();
        for _ in 0..200 {
            let o = V3::new(rand() * 10.0, rand() * 10.0, 3.0);
            let d = V3::new(rand() - 0.5, rand() - 0.5, -1.0).normalize();
            let fast = bvh.first(o, d, 100.0, &none);
            let mut slow: Option<(F, u32)> = None;
            for f in 0..idx.len() / 3 {
                let t: [[f32; 3]; 3] = std::array::from_fn(|k| {
                    let q = p[idx[3 * f + k] as usize];
                    [q.x as f32, q.y as f32, q.z as f32]
                });
                let o32 = [o.x as f32, o.y as f32, o.z as f32];
                let d32 = [d.x as f32, d.y as f32, d.z as f32];
                if let Some(t) = triangle(&t, o32, d32) {
                    if slow.is_none_or(|(s, _)| (t as F) < s) {
                        slow = Some((t as F, f as u32));
                    }
                }
            }
            match (fast, slow) {
                (Some((a, _)), Some((b, _))) => assert!((a - b).abs() < 1e-5, "{a} {b}"),
                (None, None) => {}
                other => panic!("{other:?}"),
            }
        }
    }
}
