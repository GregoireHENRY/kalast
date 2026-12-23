//! Exact partial shadowing and visibility, by polygon clipping.
//!
//! The lit fraction of a facet, computed as an *area* rather than sampled at
//! points. The per-facet shadow query (`sim.facet_shadow`) answers the same
//! question from 4 points per facet looked up in the GPU shadow maps, so a
//! facet across a hard shadow's edge comes out in steps of about a quarter;
//! this answers it as a real number, exactly, up to the shape's own
//! discretisation.
//!
//! That difference is worth 0.7 to 40 mmag on a synthetic light curve --
//! measured in `examples/analytical/shadow_quantisation.py`, and the reason
//! this module exists. For the thermophysical model the quantisation averages
//! out over a rotation and the GPU path remains the right tool; for
//! photometry it does not, and no amount of mesh refinement rescues it
//! (`N^-0.5` to `N^-0.85`, so 0.1 mmag needs 50k-240k facets).
//!
//! # The method
//!
//! Brož et al. 2023, A&A 676, A60, §3 -- carried over from Prša's Phoebe2,
//! where it models eclipsing binaries. The Sun and the observer are both
//! effectively at infinity for an asteroid, so occlusion along either is a
//! **2D problem** in the plane perpendicular to that direction:
//!
//! 1. project every facet onto that plane;
//! 2. clip the facet against every facet in front of it;
//! 3. the surviving area, back-projected onto the facet's own plane, is the
//!    lit (or visible) area.
//!
//! Run it along the Sun vector for partial shadowing and along the observer
//! vector for partial visibility. Same code, different direction.
//!
//! # Why there is no Clipper2 here
//!
//! Brož uses Vatti's general polygon clipper via Clipper2, because his
//! polygons are arbitrary. Ours are **triangles**, and that is a much easier
//! problem: a triangle is convex, the intersection of convex sets is convex,
//! and the difference `A \ B` for convex `B` with `n` edges decomposes exactly
//! into at most `n` convex pieces --
//!
//! ```text
//! A \ B = union over i of  (A ∩ H_1 ∩ ... ∩ H_{i-1} ∩ ~H_i)
//! ```
//!
//! where `H_i` are `B`'s edge half-planes. Every operation is then
//! Sutherland-Hodgman clipping against one half-plane, which is a dozen lines
//! and exact. So the whole thing needs no dependency, no C++ toolchain in the
//! `maturin develop` path on two machines, and no general-polygon edge cases.
//!
//! The cost is that the piece count can grow with the number of occluders: a
//! facet under many smaller ones -- a binary's primary under its secondary's
//! shadow -- is cut along every edge it meets. Such a facet is quartered, and
//! each quarter clipped against only the occluders that reach it, until each
//! meets a few; the quarters' areas add up to the facet's exactly.
//! [`MAX_PIECES`] bounds what is left; past that the facet reports an upper
//! bound and sets the overflow flag rather than silently returning a wrong
//! area.

use crate::{Float, Vec3};

/// Below this, an area or a cross product is treated as zero. Areas here are
/// in the mesh's own units squared, and the meshes range from a unit sphere to
/// a kilometre-scale body, so this is relative to the facet rather than
/// absolute wherever it can be.
const EPS: Float = 1e-12;

/// Cap on the convex pieces one facet's un-occluded region may be cut into.
///
/// Each occluder can split a piece into at most 3 (a triangle's edge count),
/// so this is reached only by a facet genuinely shredded by many overlapping
/// occluders -- and, with facets quartered under many, only by a facet still
/// shredded at a 4096th of it. Hitting it is reported, not hidden: see
/// [`LitArea::overflowed`].
pub const MAX_PIECES: usize = 256;

/// A convex polygon in the projection plane, counter-clockwise.
#[derive(Debug, Clone, Default)]
pub struct Poly2 {
    pub pts: Vec<[Float; 2]>,
}

impl Poly2 {
    pub fn tri(a: [Float; 2], b: [Float; 2], c: [Float; 2]) -> Self {
        // Wound counter-clockwise so every half-plane test below has one
        // sign convention. A clockwise triangle would invert every `inside`.
        let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        Self {
            pts: if cross >= 0.0 {
                vec![a, b, c]
            } else {
                vec![a, c, b]
            },
        }
    }

    /// Twice the signed area, which is what every test here actually wants.
    pub fn area2(&self) -> Float {
        let n = self.pts.len();
        if n < 3 {
            return 0.0;
        }
        let mut s = 0.0;
        for i in 0..n {
            let p = self.pts[i];
            let q = self.pts[(i + 1) % n];
            s += p[0] * q[1] - q[0] * p[1];
        }
        s
    }

    pub fn area(&self) -> Float {
        0.5 * self.area2().abs()
    }

    pub fn is_empty(&self) -> bool {
        self.pts.len() < 3 || self.area2().abs() < EPS
    }

    /// Sutherland-Hodgman against the half-plane `a x + b y + c >= 0`.
    ///
    /// Convex in, convex out, which is the property the whole decomposition
    /// rests on.
    fn clip_half_plane(&self, a: Float, b: Float, c: Float) -> Poly2 {
        let n = self.pts.len();
        if n == 0 {
            return Poly2::default();
        }
        let mut out: Vec<[Float; 2]> = Vec::with_capacity(n + 2);
        for i in 0..n {
            let p = self.pts[i];
            let q = self.pts[(i + 1) % n];
            let dp = a * p[0] + b * p[1] + c;
            let dq = a * q[0] + b * q[1] + c;
            if dp >= 0.0 {
                out.push(p);
            }
            // Strictly opposite signs: a vertex exactly on the line is
            // already emitted by the test above, and adding the crossing
            // there too would duplicate it and can make the area
            // double-count a degenerate spur.
            if (dp > 0.0 && dq < 0.0) || (dp < 0.0 && dq > 0.0) {
                let t = dp / (dp - dq);
                out.push([p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])]);
            }
        }
        Poly2 { pts: out }
    }
}

/// The half-planes of a counter-clockwise convex polygon, inward-positive.
fn half_planes(poly: &Poly2) -> Vec<(Float, Float, Float)> {
    let n = poly.pts.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let p = poly.pts[i];
        let q = poly.pts[(i + 1) % n];
        let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
        // Inward normal for a CCW winding is the left normal (-dy, dx).
        let (a, b) = (-dy, dx);
        out.push((a, b, -(a * p[0] + b * p[1])));
    }
    out
}

/// `subject \ clipper`, as convex pieces. Both must be convex and CCW.
///
/// The decomposition is exact: walking the clipper's edges, the `i`-th piece
/// is what lies inside the first `i-1` half-planes and outside the `i`-th, and
/// those pieces are disjoint and cover the difference exactly.
pub fn convex_difference(subject: &Poly2, clipper: &Poly2) -> Vec<Poly2> {
    if subject.is_empty() {
        return vec![];
    }
    if clipper.is_empty() {
        return vec![subject.clone()];
    }
    let mut pieces = Vec::new();
    let mut inside = subject.clone();
    for (a, b, c) in half_planes(clipper) {
        // Outside this edge, but inside every edge before it.
        let outside = inside.clip_half_plane(-a, -b, -c);
        if !outside.is_empty() {
            pieces.push(outside);
        }
        inside = inside.clip_half_plane(a, b, c);
        if inside.is_empty() {
            // Nothing of the subject reaches the remaining edges, so the
            // pieces collected so far are the whole difference.
            break;
        }
    }
    pieces
}

/// The facet's plane in projection coordinates: `w = a u + b v + c`.
///
/// Brož's back-projection, eq. (14), solved from the triangle's own three
/// projected points rather than from its normal, so it needs no separate
/// normal and degenerates gracefully. `None` when the triangle is edge-on to
/// the ray, where it has no projected area and can shadow nothing.
fn plane_in_projection(p: &[[Float; 3]; 3]) -> Option<(Float, Float, Float)> {
    let (x0, y0, z0) = (p[0][0], p[0][1], p[0][2]);
    let (x1, y1, z1) = (p[1][0], p[1][1], p[1][2]);
    let (x2, y2, z2) = (p[2][0], p[2][1], p[2][2]);
    let det = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
    if det.abs() < EPS {
        return None;
    }
    let a = ((z1 - z0) * (y2 - y0) - (z2 - z0) * (y1 - y0)) / det;
    let b = ((x1 - x0) * (z2 - z0) - (x2 - x0) * (z1 - z0)) / det;
    Some((a, b, z0 - a * x0 - b * y0))
}

/// Intersection of two convex polygons: clip one by every half-plane of the
/// other. Convex in, convex out.
fn convex_intersection(subject: &Poly2, clipper: &Poly2) -> Poly2 {
    let mut out = subject.clone();
    for (a, b, c) in half_planes(clipper) {
        out = out.clip_half_plane(a, b, c);
        if out.pts.len() < 3 {
            return Poly2::default();
        }
    }
    out
}

fn centroid(poly: &Poly2) -> [Float; 2] {
    let n = poly.pts.len() as Float;
    let mut s = [0.0, 0.0];
    for p in &poly.pts {
        s[0] += p[0];
        s[1] += p[1];
    }
    [s[0] / n, s[1] / n]
}

/// A facet's lit area, and whether the piece cap was hit computing it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LitArea {
    /// Area still lit, in the projection plane.
    pub projected: Float,
    /// The facet's own projected area, so `projected / total` is the fraction.
    pub total: Float,
    /// True if [`MAX_PIECES`] was reached, meaning `projected` is an upper
    /// bound rather than the answer.
    pub overflowed: bool,
}

impl LitArea {
    pub fn fraction(&self) -> Float {
        if self.total <= EPS {
            0.0
        } else {
            (self.projected / self.total).clamp(0.0, 1.0)
        }
    }
}

/// Two axes spanning the plane perpendicular to `d`.
pub fn basis_for(d: Vec3) -> (Vec3, Vec3) {
    let t = if d.z.abs() > 0.9 { Vec3::X } else { Vec3::Z };
    let u = d.cross(t).normalize();
    (u, d.cross(u))
}

/// Exact lit fraction of `target` against `occluders`, looking along `dir`.
///
/// `dir` points from the body toward the light (or the observer). Only
/// occluders in front of the target along `dir` are subtracted, judged by the
/// plane offset -- for a mesh whose facets do not interpenetrate, that is the
/// same answer a per-point depth test gives and costs one dot product.
///
/// The caller is responsible for handing in a candidate list; doing that
/// naively is `O(n^2)` and the whole point of a spatial index. See
/// [`lit_fractions`].
pub fn lit_area(target: &[Vec3; 3], occluders: &[[Vec3; 3]], dir: Vec3) -> LitArea {
    let nothing = LitArea {
        projected: 0.0,
        total: 0.0,
        overflowed: false,
    };
    let Some(view) = Seen::along(target, dir) else {
        return nothing;
    };
    let occ = view.occluders(occluders);
    let all: Vec<usize> = (0..occ.len()).collect();
    let (projected, overflowed) = uncovered(&view.outline, &all, &occ, view.plane, 0, None);
    LitArea {
        projected,
        total: view.outline.area(),
        overflowed,
    }
}

/// The part of `target` that is both lit and seen: what no occluder toward
/// `sun` shadows and none toward `observer` hides, as a share of the facet.
///
/// The product of the two shares is not it. A facet crossed by the edge of a
/// shadow and by the edge of what hides it from the observer has the two
/// regions where they are: near opposition a moon's shadow lies behind the
/// moon, on the same part of the facet, and the product would count it
/// twice. `toward_sun` and `toward_observer` are what may stand in front
/// along each direction, as [`lit_area`] takes them.
///
/// Exact: the lit region's convex pieces, carried from the Sun's plane to the
/// facet's own and on to the observer's, are clipped there against what hides
/// them.
pub fn lit_and_seen_area(
    target: &[Vec3; 3],
    toward_sun: &[[Vec3; 3]],
    sun: Vec3,
    toward_observer: &[[Vec3; 3]],
    observer: Vec3,
) -> LitArea {
    let (Some(lit), Some(seen)) = (Seen::along(target, sun), Seen::along(target, observer)) else {
        return LitArea {
            projected: 0.0,
            total: 0.0,
            overflowed: false,
        };
    };
    let occ = lit.occluders(toward_sun);
    let all: Vec<usize> = (0..occ.len()).collect();
    let mut pieces = Vec::new();
    let (_, mut overflowed) = uncovered(&lit.outline, &all, &occ, lit.plane, 0, Some(&mut pieces));

    let occ = seen.occluders(toward_observer);
    let all: Vec<usize> = (0..occ.len()).collect();
    let mut projected = 0.0;
    for piece in &pieces {
        let across: Vec<[Float; 2]> = piece.pts.iter().map(|&q| seen.across(lit.on_facet(q))).collect();
        for k in 1..across.len() - 1 {
            // A fan of triangles, which `uncovered` can quarter.
            let part = Poly2::tri(across[0], across[k], across[k + 1]);
            if part.is_empty() {
                continue;
            }
            let (area, over) = uncovered(&part, &all, &occ, seen.plane, 0, None);
            projected += area;
            overflowed |= over;
        }
    }
    LitArea {
        projected,
        total: seen.outline.area(),
        overflowed,
    }
}

/// A facet as seen along a direction: the plane perpendicular to it, the
/// facet's outline there and its depth over it.
///
/// Measured from the facet's first corner, not from the body's centre. An
/// area is a sum of products of coordinates, and in single precision those of
/// a facet a thousand times smaller than its distance to the origin are lost
/// in the rounding: the pieces left between small occluders, of no area, each
/// kept one, and an eclipse came out 0.07 % too shallow on spheres of 81,920
/// facets where it is good to a tenth of that.
struct Seen {
    origin: Vec3,
    u: Vec3,
    v: Vec3,
    dir: Vec3,
    outline: Poly2,
    plane: (Float, Float, Float),
}

impl Seen {
    /// `None` where the facet is edge-on to `dir`, with no outline.
    fn along(target: &[Vec3; 3], dir: Vec3) -> Option<Self> {
        let (u, v) = basis_for(dir);
        let origin = target[0];
        let corners = target.map(|p| p - origin);
        let [a, b, c] = corners.map(|p| [p.dot(u), p.dot(v)]);
        let outline = Poly2::tri(a, b, c);
        if outline.area() <= EPS {
            return None;
        }
        let plane = plane_in_projection(&corners.map(|p| [p.dot(u), p.dot(v), p.dot(dir)]))?;
        Some(Self { origin, u, v, dir, outline, plane })
    }

    /// The projection of a point given from the facet's first corner.
    fn across(&self, p: Vec3) -> [Float; 2] {
        [p.dot(self.u), p.dot(self.v)]
    }

    /// The facet's point that `q` is the projection of, from its first corner.
    /// The three axes are orthogonal, and `dir` may be of any length.
    fn on_facet(&self, q: [Float; 2]) -> Vec3 {
        let w = self.plane.0 * q[0] + self.plane.1 * q[1] + self.plane.2;
        let (u2, v2, d2) = (self.u.length_squared(), self.v.length_squared(), self.dir.length_squared());
        self.u * (q[0] / u2) + self.v * (q[1] / v2) + self.dir * (w / d2)
    }

    /// What may stand in front, in this projection; an edge-on one has no
    /// projected area to cast, and no plane.
    fn occluders(&self, occluders: &[[Vec3; 3]]) -> Vec<Occluder> {
        occluders
            .iter()
            .filter_map(|o| {
                let corners = o.map(|p| p - self.origin);
                let [a, b, c] = corners.map(|p| self.across(p));
                let poly = Poly2::tri(a, b, c);
                if poly.is_empty() {
                    return None;
                }
                let plane = plane_in_projection(&corners.map(|p| [p.dot(self.u), p.dot(self.v), p.dot(self.dir)]))?;
                Some(Occluder { poly, plane })
            })
            .collect()
    }
}

/// Above this many occluders in front of a region, the region is quartered
/// and each quarter clipped against only the occluders that reach it.
///
/// Subtracting occluders one at a time cuts what is left into convex pieces
/// along every edge met, so a facet under many small occluders shatters: a
/// 23 m facet of Didymos under the shadow of Dimorphos's 5 m facets meets 30
/// to 60 of them, and went past [`MAX_PIECES`] on every epoch of an eclipse.
/// A quarter meets a quarter of them, and the pieces of a region are a few
/// times its occluders, so quartering keeps them small; the areas of the
/// quarters add up to the region's exactly, so nothing is approximated.
const SPLIT_ABOVE: usize = 8;

/// How many times a facet may be quartered: into 4^6 = 4096 at most.
const MAX_DEPTH: u32 = 6;

/// An occluder in the projection plane: its triangle, and its plane as
/// depth `w = a u + b v + c`.
struct Occluder {
    poly: Poly2,
    plane: (Float, Float, Float),
}

/// The area of `region`, a triangle of the target in the projection plane,
/// that no occluder in front of the target covers; and whether the piece cap
/// was hit, which makes the area an upper bound. Its convex pieces go into
/// `keep`, when there is one.
fn uncovered(
    region: &Poly2,
    cands: &[usize],
    occ: &[Occluder],
    target: (Float, Float, Float),
    depth: u32,
    mut keep: Option<&mut Vec<Poly2>>,
) -> (Float, bool) {
    // Which of the two is in front is decided **at the centroid of their
    // overlap**, not at either triangle's own centroid.
    //
    // Comparing triangle centroids is the obvious thing and it is wrong for a
    // facet near grazing incidence: such a facet is nearly edge-on, its plane
    // is steep in projection, and its centroid depth says almost nothing
    // about the depth where it actually meets an occluder. Measured against a
    // converged ray trace on a cratered sphere, that version disagreed by up
    // to 0.435 on facets with mu_i < 0.05 -- immaterial for flux, since those
    // facets carry 0.22 % of the lit area, but wrong, and wrong in the regime
    // shadows come from. Two facets that do not cut through each other keep
    // one in front over all their overlap, so deciding it on a quarter's
    // share of the overlap gives the same answer.
    let front: Vec<usize> = cands
        .iter()
        .copied()
        .filter(|&k| {
            let o = &occ[k];
            let overlap = convex_intersection(region, &o.poly);
            if overlap.is_empty() {
                return false;
            }
            let m = centroid(&overlap);
            let w_t = target.0 * m[0] + target.1 * m[1] + target.2;
            let w_o = o.plane.0 * m[0] + o.plane.1 * m[1] + o.plane.2;
            w_o > w_t // behind the target where they meet: no shadow
        })
        .collect();
    if front.is_empty() {
        if let Some(keep) = keep {
            keep.push(region.clone());
        }
        return (region.area(), false);
    }

    if front.len() > SPLIT_ABOVE && depth < MAX_DEPTH {
        let (mut area, mut overflowed) = (0.0, false);
        for quarter in quarters(region) {
            let (a, o) = uncovered(&quarter, &front, occ, target, depth + 1, keep.as_deref_mut());
            area += a;
            overflowed |= o;
        }
        return (area, overflowed);
    }

    let mut pieces = vec![region.clone()];
    for &k in &front {
        let mut next = Vec::with_capacity(pieces.len());
        for p in &pieces {
            next.extend(convex_difference(p, &occ[k].poly));
        }
        if next.len() > MAX_PIECES {
            // What is left before this occluder: the occluders after it are
            // not subtracted, so an upper bound.
            let area = pieces.iter().map(|p| p.area()).sum();
            if let Some(keep) = keep {
                keep.extend(pieces);
            }
            return (area, true);
        }
        pieces = next;
        if pieces.is_empty() {
            break;
        }
    }
    let area = pieces.iter().map(|p| p.area()).sum();
    if let Some(keep) = keep {
        keep.extend(pieces);
    }
    (area, false)
}

/// A triangle cut into four by its edges' midpoints.
fn quarters(t: &Poly2) -> [Poly2; 4] {
    let [a, b, c] = [t.pts[0], t.pts[1], t.pts[2]];
    let mid = |p: [Float; 2], q: [Float; 2]| [0.5 * (p[0] + q[0]), 0.5 * (p[1] + q[1])];
    let (ab, bc, ca) = (mid(a, b), mid(b, c), mid(c, a));
    [
        Poly2::tri(a, ab, ca),
        Poly2::tri(ab, b, bc),
        Poly2::tri(ca, bc, c),
        Poly2::tri(ab, bc, ca),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ground of small square cells (two triangles each) at z = 0, facing up, from -n to n cells of `size`.
    fn ground(n: i32, size: f64) -> Vec<crate::rays::Triangle> {
        let mut out = Vec::new();
        for i in -n..n {
            for j in -n..n {
                let (x, y) = (i as f64 * size, j as f64 * size);
                out.push([[x, y, 0.0], [x + size, y, 0.0], [x + size, y + size, 0.0]]);
                out.push([[x, y, 0.0], [x + size, y + size, 0.0], [x, y + size, 0.0]]);
            }
        }
        out
    }

    #[test]
    fn on_the_edge_of_a_wall_s_shadow_half_the_disc_is_seen() {
        // A tiny facet under the edge of a wide wall that hides the half x < 0 of the sky toward the Sun overhead:
        // half of the limb-darkened disc, by symmetry, whatever the darkening.
        let mut tris = vec![[[-1e-3, -1e-3, 0.0], [1e-3, -1e-3, 0.0], [0.0, 1e-3, 0.0]]];
        tris.push([[0.0, -1e4, 10.0], [-1e4, 0.0, 10.0], [0.0, 1e4, 10.0]]);
        let sun = Disc { centre: [0.0, 0.0, 1e3], radius: 50.0, samples: 256, probe: 16 };
        let lit = lit_fractions_disc(&tris, sun, 0..1)[0];
        assert!((lit - 0.5).abs() < 0.02, "{lit}");
        // A point Sun just off the edge's line: all or nothing.
        let point = |x: f64| lit_fractions_disc(&tris, Disc { centre: [x, 0.0, 1e3], radius: 0.0, samples: 1, probe: 0 }, 0..1)[0];
        assert_eq!(point(-5.0), 0.0);
        assert_eq!(point(5.0), 1.0);
        // Deeper in the shadow, less of the disc; out of it, all.
        let at = |x: f64| lit_fractions_disc(&tris, Disc { centre: [x, 0.0, 1e3], ..sun }, 0..1)[0];
        assert!(at(-20.0) < lit && lit < at(20.0));
        assert_eq!(at(-120.0), 0.0);
        assert_eq!(at(120.0), 1.0);
    }

    #[test]
    fn with_a_point_sun_the_rays_are_the_exact_clipping_where_a_facet_is_all_lit_or_all_dark() {
        // A ground of cells under a tilted plate, the Sun far off at 30 degrees.
        let mut tris = ground(12, 1.0);
        tris.push([[-3.3, -2.1, 2.0], [4.1, -2.6, 2.6], [0.4, 3.9, 2.2]]);
        let dir = [0.5f64, 0.1, 0.86];
        let far = 1e9;
        let sun = Disc { centre: dir.map(|v| v * far), radius: 0.0, samples: 1, probe: 0 };
        let rays = lit_fractions_disc(&tris, sun, 0..tris.len() - 1);
        let narrow: Vec<[Vec3; 3]> = tris.iter().map(|t| t.map(|p| Vec3::new(p[0] as Float, p[1] as Float, p[2] as Float))).collect();
        let exact = lit_fractions(&narrow, Vec3::new(dir[0] as Float, dir[1] as Float, dir[2] as Float));
        let (mut whole, mut agree) = (0, 0);
        for (k, r) in rays.iter().enumerate() {
            let e = exact[k].fraction() as f64;
            if e == 0.0 || e == 1.0 {
                whole += 1;
                agree += (*r == e) as usize;
            } else {
                // A facet the shadow's edge crosses: the four points see some of it.
                assert!((r - e).abs() <= 0.75, "facet {k}: {r} against {e}");
            }
        }
        assert!(whole > 400 && agree == whole, "{agree} of {whole}");
    }

    fn tri(a: [Float; 2], b: [Float; 2], c: [Float; 2]) -> Poly2 {
        Poly2::tri(a, b, c)
    }

    fn unit() -> Poly2 {
        tri([0.0, 0.0], [1.0, 0.0], [0.0, 1.0])
    }

    #[test]
    fn triangle_area_is_right_either_winding() {
        assert!((unit().area() - 0.5).abs() < 1e-12);
        // Clockwise input must be rewound, not negated away.
        let cw = tri([0.0, 0.0], [0.0, 1.0], [1.0, 0.0]);
        assert!((cw.area() - 0.5).abs() < 1e-12);
        assert!(cw.area2() > 0.0, "tri() must produce CCW");
    }

    #[test]
    fn subtracting_a_disjoint_triangle_changes_nothing() {
        let far = tri([5.0, 5.0], [6.0, 5.0], [5.0, 6.0]);
        let d = convex_difference(&unit(), &far);
        let a: Float = d.iter().map(|p| p.area()).sum();
        assert!((a - 0.5).abs() < 1e-12, "got {a}");
    }

    #[test]
    fn subtracting_itself_leaves_nothing() {
        let d = convex_difference(&unit(), &unit());
        let a: Float = d.iter().map(|p| p.area()).sum();
        assert!(a < 1e-12, "got {a}");
    }

    #[test]
    fn subtracting_a_covering_triangle_leaves_nothing() {
        let big = tri([-1.0, -1.0], [3.0, -1.0], [-1.0, 3.0]);
        let d = convex_difference(&unit(), &big);
        let a: Float = d.iter().map(|p| p.area()).sum();
        assert!(a < 1e-12, "got {a}");
    }

    /// The case the whole module exists for: a partial overlap, where a
    /// 4-point sample would answer 1/4, 1/2 or 3/4 and this answers exactly.
    #[test]
    fn a_half_covering_square_leaves_exactly_half() {
        // The unit triangle cut by x >= 0.5 has area 0.5 * (0.5)^2 = 0.125
        // remaining on the far side, so the near side keeps 0.375.
        let cover = Poly2 {
            pts: vec![[0.5, -1.0], [3.0, -1.0], [3.0, 3.0], [0.5, 3.0]],
        };
        let d = convex_difference(&unit(), &cover);
        let a: Float = d.iter().map(|p| p.area()).sum();
        assert!((a - 0.375).abs() < 1e-12, "got {a}, want 0.375");
    }

    /// Pieces of a difference must not overlap, or the area double-counts.
    /// Checked by Monte Carlo, which is independent of the decomposition.
    #[test]
    fn difference_pieces_tile_without_overlapping() {
        let subject = tri([0.0, 0.0], [4.0, 0.0], [0.0, 4.0]);
        let clipper = tri([0.5, 0.5], [2.5, 0.5], [0.5, 2.5]);
        let pieces = convex_difference(&subject, &clipper);

        // *Strictly* inside, by a margin. Adjacent pieces share an edge by
        // construction, so an inclusive test counts every boundary point
        // twice and reports an overlap that is not there -- 22 of 40,000 on
        // this configuration, all of them on the clipper's x + y = 3 diagonal.
        // The property that actually matters is that no point is interior to
        // two pieces.
        let inside = |p: &Poly2, x: Float, y: Float| {
            half_planes(p)
                .iter()
                .all(|(a, b, c)| a * x + b * y + c > 1e-9)
        };

        let n = 200;
        let mut hits = 0u32;
        let mut multi = 0u32;
        for i in 0..n {
            for j in 0..n {
                let x = 4.0 * (i as Float + 0.5) / n as Float;
                let y = 4.0 * (j as Float + 0.5) / n as Float;
                let k = pieces.iter().filter(|p| inside(p, x, y)).count();
                if k > 0 {
                    hits += 1;
                }
                if k > 1 {
                    multi += 1;
                }
            }
        }
        assert_eq!(multi, 0, "{multi} sample points landed in two pieces");

        // And the covered area agrees with the analytic 8 - 2 = 6.
        let cell = 16.0 / (n * n) as Float;
        let mc = hits as Float * cell;
        let exact: Float = pieces.iter().map(|p| p.area()).sum();
        assert!((exact - 6.0).abs() < 1e-9, "exact area {exact}");

        // The grid estimate is only good to about `perimeter * cell`, which
        // here is ~20 * 0.02 = 0.4: the boundaries are diagonal and no cell
        // size makes a square grid follow them. Measured 5.94 against 6. This
        // is a sanity bound catching a factor-two error in the decomposition,
        // not a precision claim -- the precision claim is the analytic 6.0
        // above, and the point of the Monte Carlo is that it is derived a
        // completely different way.
        assert!((mc - exact).abs() < 0.4, "monte carlo {mc} vs {exact}");
    }

    #[test]
    fn an_occluder_behind_the_target_does_not_shadow_it() {
        let target = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        let dir = Vec3::Z;
        // Same footprint, but further from the light.
        let behind = [
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(1.0, 0.0, -1.0),
            Vec3::new(0.0, 1.0, -1.0),
        ];
        let r = lit_area(&target, &[behind], dir);
        assert!((r.fraction() - 1.0).abs() < 1e-12, "got {}", r.fraction());

        // In front, it shadows completely.
        let front = [
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 1.0),
        ];
        let r = lit_area(&target, &[front], dir);
        assert!(r.fraction() < 1e-12, "got {}", r.fraction());
    }

    /// A fraction a point-sampling scheme cannot produce.
    #[test]
    fn partial_shadow_is_a_real_number_not_a_quarter() {
        let target = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        // Covers x > 0.3 of the footprint: leaves 1 - (0.7)^2 = 0.51.
        let front = [
            Vec3::new(0.3, -1.0, 1.0),
            Vec3::new(3.0, -1.0, 1.0),
            Vec3::new(0.3, 3.0, 1.0),
        ];
        let f = lit_area(&target, &[front], Vec3::Z).fraction();
        assert!((f - 0.51).abs() < 1e-9, "got {f}, want 0.51");
        for q in [0.0, 0.25, 0.5, 0.75, 1.0] {
            assert!((f - q).abs() > 1e-3, "landed on the quantised value {q}");
        }
    }

    /// A square plate over a facet, half of it: with the Sun and the observer
    /// along one direction what it shadows it also hides, and half the facet
    /// is lit and seen, where the product of the two halves is a quarter;
    /// seen from the other side, the lit half is the hidden one.
    #[test]
    fn what_is_lit_and_seen_is_not_the_product_of_the_two() {
        let target = [Vec3::new(-1.0, -1.0, 0.0), Vec3::new(1.0, -1.0, 0.0), Vec3::new(0.0, 1.0, 0.0)];
        let plate = |z: Float| {
            [
                [Vec3::new(0.0, -5.0, z), Vec3::new(5.0, -5.0, z), Vec3::new(5.0, 5.0, z)],
                [Vec3::new(0.0, -5.0, z), Vec3::new(5.0, 5.0, z), Vec3::new(0.0, 5.0, z)],
            ]
        };
        let over = plate(1.0);
        assert!((lit_area(&target, &over, Vec3::Z).fraction() - 0.5).abs() < 1e-6);
        let same = lit_and_seen_area(&target, &over, Vec3::Z, &over, Vec3::Z);
        assert!((same.fraction() - 0.5).abs() < 1e-6, "{}", same.fraction());

        // The Sun and the observer tilted either way: the plate's edge, 1
        // over the facet, moves by the tangent, shadowing x > -s and hiding
        // x > s. Lit and seen: x < -s, against the facet's own plane.
        let s: Float = 0.25;
        let (sun, observer) = (Vec3::new(s, 0.0, 1.0), Vec3::new(-s, 0.0, 1.0));
        let left = |x: Float| 0.5 * (1.0 + x) * (1.0 + x); // the facet's share at less than x <= 0
        let got = lit_and_seen_area(&target, &over, sun, &over, observer);
        assert!((got.fraction() - left(-s)).abs() < 1e-5, "{} against {}", got.fraction(), left(-s));
        let lit = lit_area(&target, &over, sun).fraction();
        assert!((lit - left(-s)).abs() < 1e-5, "{lit}");
    }

    /// A large facet under the shadow of a body of small facets -- Didymos
    /// under Dimorphos's -- is exact and does not overflow. The body is a
    /// square slab over the facet, its near and far sides each a 16 x 16 grid
    /// of triangles, so every shadowed point is under two, and they come in a
    /// scrambled order. Subtracted one at a time, this shredded the facet
    /// past the piece cap.
    #[test]
    fn a_facet_under_many_small_occluders_is_exact() {
        let target = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(0.0, 10.0, 0.0),
        ];
        let (n, lo, hi) = (16, 1.0, 4.5);
        let s = (hi - lo) / n as Float;
        let mut occ = Vec::new();
        for z in [1.0, 2.0] {
            for i in 0..n {
                for j in 0..n {
                    let (x, y) = (lo + i as Float * s, lo + j as Float * s);
                    let p = |a: Float, b: Float| Vec3::new(a, b, z);
                    occ.push([p(x, y), p(x + s, y), p(x + s, y + s)]);
                    occ.push([p(x, y), p(x + s, y + s), p(x, y + s)]);
                }
            }
        }
        // A fixed scramble, so the order carries no spatial coherence.
        let mut state = 12345u64;
        for k in (1..occ.len()).rev() {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            occ.swap(k, (state >> 33) as usize % (k + 1));
        }
        let r = lit_area(&target, &occ, Vec3::Z);
        assert!(!r.overflowed, "overflowed");
        let want = 50.0 - (hi - lo) * (hi - lo);
        assert!((r.projected - want).abs() < 1e-9, "got {}, want {want}", r.projected);

        // The same a thousandth of the size, away from the origin, as a facet
        // of a fine mesh is: as good as its corners are, in single precision.
        let small = |t: &[Vec3; 3]| t.map(|p| Vec3::new(0.6, 0.7, 0.3) + p * 1e-3);
        let there: Vec<_> = occ.iter().map(small).collect();
        let r = lit_area(&small(&target), &there, Vec3::Z);
        assert!((r.fraction() - want / 50.0).abs() < 1e-4, "got {}, want {}", r.fraction(), want / 50.0);
    }
}

/// Exact lit fraction for every facet of a mesh, looking along `dir`.
///
/// The naive form is `O(n^2)` clips. Because the rays are parallel, the
/// candidate occluders of a facet are exactly those whose *projected* bounding
/// box overlaps its own, so triangles are bucketed into a grid in the
/// projection plane and each facet only meets the ones sharing its cells. That
/// is the same observation the method itself rests on, applied twice.
///
/// `dir` points from the body toward the light or the observer, and need not
/// be normalised -- only its direction is used, and depth comparisons are
/// monotone in its length.
pub fn lit_fractions(tris: &[[Vec3; 3]], dir: Vec3) -> Vec<LitArea> {
    lit_fractions_where(tris, dir, |_| true)
}

/// [`lit_fractions`] for only the facets `need` names, every facet still an
/// occluder; the others come back unlit, with no area, without the work.
///
/// For a caller that reads some facets only -- a flux reads the lit fraction
/// of a facet facing the Sun and no other. The ones it skips are the
/// costliest: a night side lies under the whole day side.
pub fn lit_fractions_where(
    tris: &[[Vec3; 3]],
    dir: Vec3,
    need: impl Fn(usize) -> bool,
) -> Vec<LitArea> {
    if tris.is_empty() {
        return vec![];
    }
    let mut boxes = Boxes::along(tris, dir);
    (0..tris.len())
        .map(|t| {
            if !need(t) {
                return LitArea {
                    projected: 0.0,
                    total: 0.0,
                    overflowed: false,
                };
            }
            boxes.in_front(t);
            lit_area(&tris[t], &boxes.found, boxes.dir)
        })
        .collect()
}

/// The share of each of `facets` that is both lit from `sun` and seen from
/// `observer` ([`lit_and_seen_area`]), every facet of `tris` an occluder:
/// for the facets a shadow's edge and a hidden part's edge both cross, where
/// the product of [`lit_fractions`]' two shares is not it.
pub fn lit_and_seen(tris: &[[Vec3; 3]], sun: Vec3, observer: Vec3, facets: &[usize]) -> Vec<LitArea> {
    if facets.is_empty() {
        return vec![];
    }
    let (mut to_sun, mut to_observer) = (Boxes::along(tris, sun), Boxes::along(tris, observer));
    facets
        .iter()
        .map(|&t| {
            to_sun.in_front(t);
            to_observer.in_front(t);
            lit_and_seen_area(&tris[t], &to_sun.found, to_sun.dir, &to_observer.found, to_observer.dir)
        })
        .collect()
}

/// A mesh's triangles by their boxes in the plane perpendicular to `dir`, in
/// a grid: which of them may stand in front of one.
struct Boxes<'a> {
    tris: &'a [[Vec3; 3]],
    dir: Vec3,
    lo: Vec<[Float; 2]>,
    hi: Vec<[Float; 2]>,
    origin: [Float; 2],
    cell: [Float; 2],
    side: usize,
    buckets: Vec<Vec<u32>>,
    /// What `in_front` found, and which: kept to be filled again.
    found: Vec<[Vec3; 3]>,
    which: Vec<u32>,
}

impl<'a> Boxes<'a> {
    fn along(tris: &'a [[Vec3; 3]], dir: Vec3) -> Self {
        let n = tris.len();
        let dir = dir.normalize();
        let (u, v) = basis_for(dir);

        // Projected bounding boxes, and the extent they all live in.
        let mut lo = vec![[Float::MAX; 2]; n];
        let mut hi = vec![[Float::MIN; 2]; n];
        let (mut gmin, mut gmax) = ([Float::MAX; 2], [Float::MIN; 2]);
        for (t, tri) in tris.iter().enumerate() {
            for p in tri {
                let q = [p.dot(u), p.dot(v)];
                for k in 0..2 {
                    lo[t][k] = lo[t][k].min(q[k]);
                    hi[t][k] = hi[t][k].max(q[k]);
                    gmin[k] = gmin[k].min(q[k]);
                    gmax[k] = gmax[k].max(q[k]);
                }
            }
        }

        // Roughly 8 triangles a cell, the same target the Python prototype used.
        let side = ((n as Float / 8.0).sqrt().ceil() as usize).max(1);
        let cell = [
            ((gmax[0] - gmin[0]) / side as Float).max(EPS),
            ((gmax[1] - gmin[1]) / side as Float).max(EPS),
        ];
        let mut boxes = Self {
            tris,
            dir,
            lo,
            hi,
            origin: gmin,
            cell,
            side,
            buckets: vec![Vec::new(); side * side],
            found: Vec::new(),
            which: Vec::new(),
        };
        for t in 0..n {
            for i in boxes.cells(t, 0) {
                for j in boxes.cells(t, 1) {
                    boxes.buckets[i * side + j].push(t as u32);
                }
            }
        }
        boxes
    }

    fn cells(&self, t: usize, k: usize) -> std::ops::RangeInclusive<usize> {
        let of = |x: Float| (((x - self.origin[k]) / self.cell[k]) as isize).clamp(0, self.side as isize - 1) as usize;
        of(self.lo[t][k])..=of(self.hi[t][k])
    }

    /// The triangles whose box overlaps `t`'s and that are in front of it,
    /// into `found`. Both tests are cheap next to a clip.
    fn in_front(&mut self, t: usize) {
        self.found.clear();
        self.which.clear();
        let depth_of = |t: &[Vec3; 3]| (t[0] + t[1] + t[2]).dot(self.dir) / 3.0;
        let d_t = depth_of(&self.tris[t]);
        for i in self.cells(t, 0) {
            for j in self.cells(t, 1) {
                for &o in &self.buckets[i * self.side + j] {
                    let a = o as usize;
                    if a == t || self.which.contains(&o) {
                        continue;
                    }
                    if (0..2).any(|k| self.lo[a][k] > self.hi[t][k] || self.hi[a][k] < self.lo[t][k]) {
                        continue;
                    }
                    if depth_of(&self.tris[a]) <= d_t {
                        continue;
                    }
                    self.which.push(o);
                    self.found.push(self.tris[a]);
                }
            }
        }
    }
}

/// The limb darkening of the Sun's disc, `I(mu) = 1 - u (1 - mu)`, as the GPU's shadows have it
/// (`LIMB_DARKENING` in `shaders/raytrace.wgsl`).
pub const LIMB_DARKENING: f64 = 0.56;

const GOLDEN_ANGLE: f64 = 2.399_963_2;
const TAU: f64 = std::f64::consts::TAU;

/// A turn of the disc's pattern for each point, the GPU's (`ray_turn` in `shaders/sun_rays.wgsl`), so that the two
/// trace the same rays.
fn turn(key: u32) -> f64 {
    let mut h = key.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    h = ((h >> ((h >> 28) + 4)) ^ h).wrapping_mul(277_803_737);
    h = (h >> 22) ^ h;
    h as f64 * (TAU / 4_294_967_296.0)
}

/// The squared radius, on the disc of radius 1, inside which a share `t` of the limb-darkened disc's light falls:
/// the radial distribution inverted by Newton's method, as the GPU does.
fn limb_radius2(t: f64) -> f64 {
    let u = LIMB_DARKENING;
    let total = 1.0 - u / 3.0;
    let mut x = t;
    for _ in 0..6 {
        let mu = (1.0 - x).max(0.0).sqrt();
        let f = ((1.0 - u) * x + u * (2.0 / 3.0) * (1.0 - mu * mu * mu)) / total - t;
        let df = ((1.0 - u) + u * mu) / total;
        x = (x - f / df.max(1e-6)).clamp(0.0, 1.0);
    }
    x
}

/// Sample `i` of `n` on the disc of radius 1, each carrying the same share of its light: the GPU's pattern.
fn disc_sample(i: usize, n: usize, turn: f64) -> [f64; 2] {
    let r = limb_radius2((i as f64 + 0.5) / n as f64).sqrt();
    let phi = i as f64 * GOLDEN_ANGLE + turn;
    [r * phi.cos(), r * phi.sin()]
}

/// How the Sun is traced: its centre, its radius (0 for a point), the rays a point across the disc and those tried
/// first.
#[derive(Clone, Copy, Debug)]
pub struct Disc {
    pub centre: [f64; 3],
    pub radius: f64,
    pub samples: usize,
    pub probe: usize,
}

/// Each facet's lit share with the Sun a disc, traced as the GPU's ray mode traces it (`shaders/raytrace.wgsl`):
/// its three corners and its centre, each seeing the share of the limb-darkened disc its rays reach, then their
/// mean. `samples` rays a point, each carrying the same share of the disc's light; `probe` of them first, half on
/// the rim and half inside, and where they all agree the rest are not traced (0: all of them everywhere). A point
/// Sun, `radius` 0 or `samples` 1, takes one ray a point. A point whose surface faces away from the Sun's centre
/// sees none of it.
///
/// `triangles` are every body's, in the frame of `sun.centre`: any of them can shadow any other. The result is for
/// `facets`, a run of them (one body's), the disc's pattern turned for each point as the GPU turns it for that
/// body's facets. On every core.
pub fn lit_fractions_disc(triangles: &[crate::rays::Triangle], sun: Disc, facets: std::ops::Range<usize>) -> Vec<f64> {
    let bvh = crate::rays::Bvh::new(triangles);
    let first = facets.start;
    each(facets.len(), |k| {
        let f = first + k;
        let t = &triangles[f];
        let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let (e1, e2) = (sub(t[1], t[0]), sub(t[2], t[0]));
        let c = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
        let length = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
        if !(length > 0.0) {
            return 0.0;
        }
        let n = c.map(|v| v / length);
        let centre = [0, 1, 2].map(|i| (t[0][i] + t[1][i] + t[2][i]) / 3.0);
        let size = [e1, e2].iter().map(|e| (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt()).fold(0.0, f64::max);
        let mut lit = 0.0;
        for (j, p) in [t[0], t[1], t[2], centre].into_iter().enumerate() {
            lit += seen(&bvh, p, n, size, f as u32, sun, turn(4 * k as u32 + j as u32));
        }
        lit / 4.0
    })
}

/// The share of the Sun's light the point `p` of a surface facing `n` sees, as `ray_sun_seen` on the GPU.
fn seen(bvh: &crate::rays::Bvh, p: [f64; 3], n: [f64; 3], size: f64, facet: u32, sun: Disc, turn: f64) -> f64 {
    let to = [sun.centre[0] - p[0], sun.centre[1] - p[1], sun.centre[2] - p[2]];
    let dist = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
    let d = to.map(|v| v / dist);
    if !(d[0] * n[0] + d[1] * n[1] + d[2] * n[2] > 0.0) {
        return 0.0;
    }
    // Off the surface by what the GPU's offset is, a few units in the last place of single precision.
    let lift = 16.0 * f32::EPSILON as f64 * size.max(p[0].abs().max(p[1].abs()).max(p[2].abs()));
    let origin = [p[0] + lift * n[0], p[1] + lift * n[1], p[2] + lift * n[2]];
    let skip = [facet, u32::MAX];
    if !(sun.radius > 0.0) || sun.samples <= 1 {
        return (!bvh.blocked_ray(origin, d, dist, skip)) as u8 as f64;
    }
    let side = if d[2].abs() > 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
    let c = [d[1] * side[2] - d[2] * side[1], d[2] * side[0] - d[0] * side[2], d[0] * side[1] - d[1] * side[0]];
    let l = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    let t1 = c.map(|v| v / l);
    let t2 = [d[1] * t1[2] - d[2] * t1[1], d[2] * t1[0] - d[0] * t1[2], d[0] * t1[1] - d[1] * t1[0]];
    let hidden = |s: [f64; 2]| {
        let target = [0, 1, 2].map(|i| sun.centre[i] + sun.radius * (s[0] * t1[i] + s[1] * t2[i]) - origin[i]);
        let len = (target[0] * target[0] + target[1] * target[1] + target[2] * target[2]).sqrt();
        bvh.blocked_ray(origin, target.map(|v| v / len), len, skip)
    };
    if sun.probe > 0 && sun.samples > sun.probe {
        let rim = sun.probe / 2;
        let mut count = 0;
        for i in 0..sun.probe {
            let s = if i < rim {
                let phi = (i as f64 + 0.5) * (TAU / rim as f64) + turn;
                [0.999 * phi.cos(), 0.999 * phi.sin()]
            } else {
                disc_sample(i - rim, sun.probe - rim, turn)
            };
            count += hidden(s) as usize;
        }
        if count == 0 {
            return 1.0;
        }
        if count == sun.probe {
            return 0.0;
        }
    }
    let seen = (0..sun.samples).filter(|&i| !hidden(disc_sample(i, sun.samples, turn))).count();
    seen as f64 / sun.samples as f64
}

/// `f` for each of `0..n`, on every core where there are threads to have.
#[cfg(not(target_arch = "wasm32"))]
fn each<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync + Send) -> Vec<T> {
    use rayon::prelude::*;
    (0..n).into_par_iter().map(f).collect()
}

#[cfg(target_arch = "wasm32")]
fn each<T>(n: usize, f: impl Fn(usize) -> T) -> Vec<T> {
    (0..n).map(f).collect()
}

#[cfg(feature = "python")]
pub(crate) mod py {
    use numpy::{AllowTypeChange, PyArray1, PyArrayLike2, PyReadonlyArrayDyn};
    use pyo3::prelude::*;

    use super::{Float, Vec3};

    /// `(vertices, indices)` -> triangles, with the index range checked.
    ///
    /// Shared with `lightcurve`, which needs exactly the same conversion:
    /// a second copy is how two entry points end up disagreeing about what
    /// an out-of-range index does.
    ///
    /// `indices` may be `(m, 3)` or flat `(3m,)`. Flat because that is what
    /// `kalast.mesh.Mesh.indices` hands back, and requiring a `.reshape(-1, 3)`
    /// at every call site is the kind of papercut that gets worked around with
    /// a hand-rolled `.obj` loader instead -- which three scripts here already
    /// carry.
    pub fn triangles<'py>(
        vertices: PyArrayLike2<'py, Float, AllowTypeChange>,
        indices: PyReadonlyArrayDyn<'py, u32>,
    ) -> PyResult<Vec<[Vec3; 3]>> {
        let v = vertices.as_array();
        let f = indices.as_array();
        let flat = f.as_slice().ok_or_else(|| {
            pyo3::exceptions::PyValueError::new_err("indices must be contiguous")
        })?;
        let ok_shape = match f.shape() {
            [_, 3] => true,
            [n] => n % 3 == 0,
            _ => false,
        };
        if v.shape()[1] != 3 || !ok_shape {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "vertices must be (n, 3) and indices (m, 3) or (3m,)",
            ));
        }
        let nv = v.shape()[0];
        let mut tris = Vec::with_capacity(flat.len() / 3);
        for t in flat.chunks_exact(3) {
            let mut tri = [Vec3::ZERO; 3];
            for (k, &idx) in t.iter().enumerate() {
                let i = idx as usize;
                if i >= nv {
                    return Err(pyo3::exceptions::PyValueError::new_err(format!(
                        "index {i} out of range for {nv} vertices"
                    )));
                }
                tri[k] = Vec3::new(v[[i, 0]], v[[i, 1]], v[[i, 2]]);
            }
            tris.push(tri);
        }
        Ok(tris)
    }

    /// Each facet's lit share with the Sun a disc, traced with rays as the GPU's ray mode does
    /// (`config.shadows.method = "rays"`), on the CPU: its three corners and its centre, each seeing the share of
    /// the limb-darkened disc its rays reach. `(n_facets,)` in `[0, 1]`, for the facets `facets = (first, count)`
    /// (all of them for `None`): one body's, so that the disc's pattern turns as the GPU's does for that body.
    ///
    /// `vertices` and `indices` are every body's, in one frame with `sun`, the Sun's centre: any facet can shadow
    /// any other, the body's own relief and the other body. `radius` is the Sun's (0 for a point Sun, one ray a
    /// point); `samples` the rays a point across the disc, each carrying the same share of its light; `probe` the
    /// rays tried first, the rest only where they disagree (0: all of them). The GPU's defaults are 64 and 16.
    #[pyfunction]
    #[pyo3(name = "lit_fractions_disc", signature = (vertices, indices, sun, radius=0.0, samples=64, probe=16, facets=None))]
    #[allow(clippy::too_many_arguments)]
    pub fn py_lit_fractions_disc<'py>(
        py: Python<'py>,
        vertices: PyArrayLike2<'py, Float, AllowTypeChange>,
        indices: PyReadonlyArrayDyn<'py, u32>,
        sun: [f64; 3],
        radius: f64,
        samples: usize,
        probe: usize,
        facets: Option<(usize, usize)>,
    ) -> PyResult<Bound<'py, PyArray1<f64>>> {
        let tris: Vec<crate::rays::Triangle> = triangles(vertices, indices)?.iter().map(|t| t.map(|p| [p.x as f64, p.y as f64, p.z as f64])).collect();
        let (first, count) = facets.unwrap_or((0, tris.len()));
        if first + count > tris.len() {
            return Err(pyo3::exceptions::PyValueError::new_err(format!("facets {first} to {} of {}", first + count, tris.len())));
        }
        if !(radius >= 0.0 && radius.is_finite()) || samples == 0 {
            return Err(pyo3::exceptions::PyValueError::new_err(format!("a Sun of radius {radius} traced by {samples} rays a point: a radius of 0 or more, a ray or more")));
        }
        let disc = super::Disc { centre: sun, radius, samples, probe };
        let out = py.detach(|| super::lit_fractions_disc(&tris, disc, first..first + count));
        Ok(PyArray1::from_vec(py, out))
    }

    /// Exact lit fraction per facet, `(n_facets,)` in `[0, 1]`.
    ///
    /// `vertices` is `(n_vertices, 3)` in any float dtype, `indices` is
    /// `(n_facets, 3)` or flat `(3 n_facets,)`, and
    /// `direction` points from the body toward the Sun (for shadowing) or the
    /// observer (for visibility).
    ///
    /// Unlike `sim.facet_shadow`, this is a real number rather than a multiple
    /// of 1/4, and it needs no GPU, no shadow map and no bias constants.
    #[pyfunction]
    #[pyo3(name = "lit_fractions")]
    pub fn py_lit_fractions<'py>(
        py: Python<'py>,
        vertices: PyArrayLike2<'py, Float, AllowTypeChange>,
        indices: PyReadonlyArrayDyn<'py, u32>,
        direction: [Float; 3],
    ) -> PyResult<Bound<'py, PyArray1<Float>>> {
        let tris = triangles(vertices, indices)?;
        let d = Vec3::new(direction[0], direction[1], direction[2]);
        let out: Vec<Float> = py.detach(|| {
            super::lit_fractions(&tris, d)
                .iter()
                .map(|a| a.fraction())
                .collect()
        });
        Ok(PyArray1::from_vec(py, out))
    }
}
