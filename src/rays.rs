//! Rays against triangles on the CPU: a bounding-volume hierarchy over a set of triangles, and whether a segment
//! between two points crosses one of them. What the CPU's view factors and shadows ask when they need to know what
//! stands in the way; the GPU answers the same with its depth buffers and ray queries.
//!
//! In double precision. A tree of axis-aligned boxes, split at the median of the triangles' centres along the
//! widest axis of the centres' box, four triangles or fewer a leaf; a segment walks it from the root, a box it misses
//! cutting off everything under it. Triangles are tested by Moller & Trumbore's method (1997).

/// A triangle's corners in double precision.
pub type Triangle = [[f64; 3]; 3];

const LEAF: usize = 4;

#[derive(Clone, Copy, Debug)]
struct Node {
    lo: [f64; 3],
    hi: [f64; 3],
    /// A leaf: its first triangle in `order`; otherwise its first child, the second following it in `nodes`' order
    /// of making (`second`).
    first: u32,
    /// Triangles of a leaf; 0 for a node with children.
    count: u32,
    second: u32,
}

/// What stands in the way: the triangles, and the tree over them.
#[derive(Clone, Debug)]
pub struct Bvh {
    triangles: Vec<Triangle>,
    order: Vec<u32>,
    nodes: Vec<Node>,
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl Bvh {
    /// The tree over `triangles`; their indices are those the queries skip.
    pub fn new(triangles: &[Triangle]) -> Self {
        let mut order: Vec<u32> = (0..triangles.len() as u32).collect();
        let centres: Vec<[f64; 3]> = triangles.iter().map(|t| [0, 1, 2].map(|i| (t[0][i] + t[1][i] + t[2][i]) / 3.0)).collect();
        let mut nodes = Vec::with_capacity(2 * triangles.len() / LEAF + 1);
        if !triangles.is_empty() {
            Self::split(triangles, &centres, &mut order, 0, triangles.len(), &mut nodes);
        }
        Self { triangles: triangles.to_vec(), order, nodes }
    }

    /// Makes the node over `order[from..to]` and those under it; returns its index.
    fn split(triangles: &[Triangle], centres: &[[f64; 3]], order: &mut [u32], from: usize, to: usize, nodes: &mut Vec<Node>) -> u32 {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        let (mut clo, mut chi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for &t in &order[from..to] {
            for p in &triangles[t as usize] {
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
            let c = centres[t as usize];
            for i in 0..3 {
                clo[i] = clo[i].min(c[i]);
                chi[i] = chi[i].max(c[i]);
            }
        }
        let at = nodes.len() as u32;
        nodes.push(Node { lo, hi, first: from as u32, count: (to - from) as u32, second: 0 });
        if to - from <= LEAF {
            return at;
        }
        let axis = (0..3).max_by(|&a, &b| (chi[a] - clo[a]).total_cmp(&(chi[b] - clo[b]))).expect("three axes");
        if !(chi[axis] > clo[axis]) {
            // Every centre at one point: a leaf, however many.
            return at;
        }
        let mid = from + (to - from) / 2;
        order[from..to].select_nth_unstable_by(mid - from, |&a, &b| centres[a as usize][axis].total_cmp(&centres[b as usize][axis]));
        let first = Self::split(triangles, centres, order, from, mid, nodes);
        let second = Self::split(triangles, centres, order, mid, to, nodes);
        nodes[at as usize] = Node { lo, hi, first, count: 0, second };
        at
    }

    pub fn len(&self) -> usize {
        self.triangles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    pub fn triangle(&self, i: usize) -> &Triangle {
        &self.triangles[i]
    }

    /// Whether the segment from `from` to `to` crosses a triangle other than the two of `skip`, strictly between its
    /// ends: past `from` and short of `to` by `margin` of its length.
    pub fn blocked(&self, from: [f64; 3], to: [f64; 3], skip: [u32; 2], margin: f64) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let d = sub(to, from);
        let inv = d.map(|v| if v != 0.0 { 1.0 / v } else { f64::INFINITY });
        let (t_lo, t_hi) = (margin, 1.0 - margin);
        let mut stack = [0u32; 64];
        let mut n = 1;
        while n > 0 {
            n -= 1;
            let node = &self.nodes[stack[n] as usize];
            if !Self::crosses_box(node, from, inv, t_lo, t_hi) {
                continue;
            }
            if node.count > 0 {
                for &t in &self.order[node.first as usize..(node.first + node.count) as usize] {
                    if t != skip[0] && t != skip[1] && Self::hits(&self.triangles[t as usize], from, d, t_lo, t_hi) {
                        return true;
                    }
                }
            } else if n + 2 <= stack.len() {
                stack[n] = node.first;
                stack[n + 1] = node.second;
                n += 2;
            } else {
                // Deeper than any tree of this size: walk what is left from here, slower but whole.
                return self.blocked_from(node.first, from, d, inv, skip, t_lo, t_hi) || self.blocked_from(node.second, from, d, inv, skip, t_lo, t_hi);
            }
        }
        false
    }

    /// The nearest triangle the ray from `origin` along `dir` meets in front of it, and how far along it (in
    /// lengths of `dir`): what a camera's pixel sees.
    pub fn nearest(&self, origin: [f64; 3], dir: [f64; 3]) -> Option<(u32, f64)> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv = dir.map(|v| if v != 0.0 { 1.0 / v } else { f64::INFINITY });
        let mut best: Option<(u32, f64)> = None;
        let mut stack = vec![0u32];
        while let Some(at) = stack.pop() {
            let node = &self.nodes[at as usize];
            let reach = best.map_or(f64::INFINITY, |(_, t)| t);
            if !Self::crosses_box(node, origin, inv, 0.0, reach) {
                continue;
            }
            if node.count > 0 {
                for &k in &self.order[node.first as usize..(node.first + node.count) as usize] {
                    if let Some(t) = Self::distance(&self.triangles[k as usize], origin, dir)
                        && t < best.map_or(f64::INFINITY, |(_, b)| b)
                    {
                        best = Some((k, t));
                    }
                }
            } else {
                stack.push(node.first);
                stack.push(node.second);
            }
        }
        best
    }

    /// Where along `o + t d`, `t > 0`, the ray meets the triangle, either side.
    fn distance(tri: &Triangle, o: [f64; 3], d: [f64; 3]) -> Option<f64> {
        let (e1, e2) = (sub(tri[1], tri[0]), sub(tri[2], tri[0]));
        let p = cross(d, e2);
        let det = dot(e1, p);
        let scale = dot(e1, e1).max(dot(e2, e2)) * dot(d, d).sqrt();
        if det.abs() <= 1e-14 * scale {
            return None;
        }
        let inv = 1.0 / det;
        let s = sub(o, tri[0]);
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

    /// Whether the ray from `origin` along the unit `dir` meets a triangle other than those of `skip` before
    /// `reach`, past the origin itself (put it off the surface it leaves).
    pub fn blocked_ray(&self, origin: [f64; 3], dir: [f64; 3], reach: f64, skip: [u32; 2]) -> bool {
        // The same walk, the segment's length taken as `reach`.
        let to = [origin[0] + reach * dir[0], origin[1] + reach * dir[1], origin[2] + reach * dir[2]];
        self.blocked(origin, to, skip, 0.0)
    }

    #[allow(clippy::too_many_arguments)]
    fn blocked_from(&self, at: u32, from: [f64; 3], d: [f64; 3], inv: [f64; 3], skip: [u32; 2], t_lo: f64, t_hi: f64) -> bool {
        let node = &self.nodes[at as usize];
        if !Self::crosses_box(node, from, inv, t_lo, t_hi) {
            return false;
        }
        if node.count > 0 {
            return self.order[node.first as usize..(node.first + node.count) as usize]
                .iter()
                .any(|&t| t != skip[0] && t != skip[1] && Self::hits(&self.triangles[t as usize], from, d, t_lo, t_hi));
        }
        self.blocked_from(node.first, from, d, inv, skip, t_lo, t_hi) || self.blocked_from(node.second, from, d, inv, skip, t_lo, t_hi)
    }

    /// The slabs' test: whether the segment's part from `t_lo` to `t_hi` passes through the box.
    fn crosses_box(node: &Node, o: [f64; 3], inv: [f64; 3], t_lo: f64, t_hi: f64) -> bool {
        let (mut enter, mut leave) = (t_lo, t_hi);
        for i in 0..3 {
            let (a, b) = ((node.lo[i] - o[i]) * inv[i], (node.hi[i] - o[i]) * inv[i]);
            // A direction along the slab's plane gives NaN where the origin is on it: inside, then.
            let (a, b) = (if a.is_nan() { f64::NEG_INFINITY } else { a }, if b.is_nan() { f64::INFINITY } else { b });
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
            if enter > leave {
                return false;
            }
        }
        true
    }

    /// Moller & Trumbore: whether `o + t d` meets the triangle for some `t` in `(t_lo, t_hi)`, either side.
    fn hits(tri: &Triangle, o: [f64; 3], d: [f64; 3], t_lo: f64, t_hi: f64) -> bool {
        let (e1, e2) = (sub(tri[1], tri[0]), sub(tri[2], tri[0]));
        let p = cross(d, e2);
        let det = dot(e1, p);
        let scale = dot(e1, e1).max(dot(e2, e2)) * dot(d, d).sqrt();
        if det.abs() <= 1e-14 * scale {
            return false;
        }
        let inv = 1.0 / det;
        let s = sub(o, tri[0]);
        let u = dot(s, p) * inv;
        if !(0.0..=1.0).contains(&u) {
            return false;
        }
        let q = cross(s, e1);
        let v = dot(d, q) * inv;
        if v < 0.0 || u + v > 1.0 {
            return false;
        }
        let t = dot(e2, q) * inv;
        t > t_lo && t < t_hi
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closed box of twelve triangles, normals inward, from `lo` to `hi`.
    pub(crate) fn box_inward(lo: [f64; 3], hi: [f64; 3]) -> Vec<Triangle> {
        let c = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
        let quads = [[0, 2, 6, 4], [1, 5, 7, 3], [0, 4, 5, 1], [2, 3, 7, 6], [0, 1, 3, 2], [4, 6, 7, 5]];
        let mut tris = Vec::new();
        for q in quads {
            tris.push([c(q[0]), c(q[1]), c(q[2])]);
            tris.push([c(q[0]), c(q[2]), c(q[3])]);
        }
        tris
    }

    #[test]
    fn a_segment_is_blocked_where_a_triangle_crosses_it_and_not_elsewhere() {
        // Many small triangles in the plane z = 0, a hole in the middle.
        let mut tris = Vec::new();
        for i in -10..10 {
            for j in -10..10 {
                if (i == 0 || i == -1) && (j == 0 || j == -1) {
                    continue;
                }
                let (x, y) = (i as f64, j as f64);
                tris.push([[x, y, 0.0], [x + 1.0, y, 0.0], [x + 1.0, y + 1.0, 0.0]]);
                tris.push([[x, y, 0.0], [x + 1.0, y + 1.0, 0.0], [x, y + 1.0, 0.0]]);
            }
        }
        let bvh = Bvh::new(&tris);
        let none = [u32::MAX; 2];
        assert!(!bvh.blocked([0.0, 0.0, -1.0], [0.0, 0.0, 1.0], none, 1e-9), "through the hole");
        assert!(bvh.blocked([5.5, 3.2, -1.0], [5.5, 3.2, 1.0], none, 1e-9));
        assert!(!bvh.blocked([5.5, 3.2, 1.0], [5.5, 3.2, 2.0], none, 1e-9), "above the plane");
        assert!(!bvh.blocked([20.5, 3.2, -1.0], [20.5, 3.2, 1.0], none, 1e-9), "beside it");
        // The triangle that blocks, skipped, blocks no more.
        let k = tris.iter().position(|t| Bvh::hits(t, [5.5, 3.2, -1.0], [0.0, 0.0, 2.0], 0.0, 1.0)).unwrap() as u32;
        assert!(!bvh.blocked([5.5, 3.2, -1.0], [5.5, 3.2, 1.0], [k, u32::MAX], 1e-9));
        // Against testing every triangle.
        let mut rng = 0x9e3779b97f4a7c15u64;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng % 1_000_000) as f64 / 1_000_000.0
        };
        for _ in 0..2000 {
            let a = [next() * 24.0 - 12.0, next() * 24.0 - 12.0, next() * 4.0 - 2.0];
            let b = [next() * 24.0 - 12.0, next() * 24.0 - 12.0, next() * 4.0 - 2.0];
            let brute = tris.iter().any(|t| Bvh::hits(t, a, sub(b, a), 1e-9, 1.0 - 1e-9));
            assert_eq!(bvh.blocked(a, b, none, 1e-9), brute, "{a:?} to {b:?}");
        }
    }

    #[test]
    fn inside_a_closed_box_nothing_blocks_two_of_its_walls() {
        let tris = box_inward([0.0; 3], [1.0; 3]);
        let bvh = Bvh::new(&tris);
        // From the middle of the floor's first triangle to the middle of the ceiling's.
        let centre = |t: &Triangle| [0, 1, 2].map(|i| (t[0][i] + t[1][i] + t[2][i]) / 3.0);
        for i in 0..12 {
            for j in 0..12 {
                if i / 2 != j / 2 {
                    assert!(!bvh.blocked(centre(&tris[i]), centre(&tris[j]), [i as u32, j as u32], 1e-9), "{i} to {j}");
                }
            }
        }
    }
}
