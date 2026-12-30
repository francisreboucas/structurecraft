//! Properties of a section of any outline, with holes (RFC 0023, phase 3): area, second
//! moments, elastic and plastic moduli, and by finite elements what has no closed form in
//! general, the torsion constant, the shear centre and the warping constant.
//!
//! Saint-Venant's warping function ω satisfies ∇²ω = 0 in the section, with
//! ∂ω/∂n = y·nx − x·ny on its boundary. With x and y from the centroid and ω of zero mean,
//!
//! - J = ∫(x² + y²) dA − ∫|∇ω|² dA;
//! - the shear centre is Trefftz's, from ∫xω dA and ∫yω dA: it does not depend on Poisson's
//!   ratio and is the centre of twist;
//! - Cw = ∫ω² dA about the shear centre.
//!
//! The section is one homogeneous material. The mesh is of six-node triangles: a triangulation
//! of the outline, its diagonals flipped to avoid slender ones, divided in four until J settles.
//! Pilkey, *Analysis and Design of Elastic Beams*, 2002, chapters 5 and 6. The scope follows
//! FieldCraft (<https://github.com/tangency-labs/fieldcraft>, MIT OR Apache-2.0),
//! `solver/section.rs`; the code is written for this engine.

use std::collections::HashMap;

use glam::DVec2;
use serde::{Deserialize, Serialize};
use solids::polygon;

use crate::sparse::{Factor, Sparse, min_degree};

/// J has settled when dividing the mesh once more changes it by less than this.
pub const SETTLED: f64 = 2e-3;
/// The mesh is not divided beyond this many triangles.
const MOST_TRIANGLES: usize = 60_000;

/// Properties of a section, in the unit of its outline (m → m², m⁴, m⁶).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OutlineProperties {
    pub area: f64,
    /// Outer and inner perimeter.
    pub perimeter: f64,
    /// In the axes of the outline.
    pub centroid: [f64; 2],
    /// Second moments about the axes through the centroid: ∫y² dA, ∫x² dA and ∫xy dA.
    pub ix: f64,
    pub iy: f64,
    pub ixy: f64,
    /// Principal second moments and the angle from X to the axis of the largest (degrees,
    /// counterclockwise, −90 to 90).
    pub i1: f64,
    pub i2: f64,
    pub angle: f64,
    /// Elastic moduli about the X axis (top and bottom) and the Y axis (right and left).
    pub wx: [f64; 2],
    pub wy: [f64; 2],
    /// Plastic moduli about the axes parallel to X and Y that halve the area.
    pub zx: f64,
    pub zy: f64,
    /// Torsion constant.
    pub j: f64,
    /// Shear centre, from the centroid.
    pub shear_centre: [f64; 2],
    /// Warping constant about the shear centre.
    pub cw: f64,
    /// Relative change of J in the last division of the mesh: how far it has settled.
    pub j_change: f64,
    pub triangles: usize,
}

/// The properties of the section inside `outer` and outside `holes`. The error says what is
/// wrong with the outline.
pub fn properties(
    outer: &[[f64; 2]],
    holes: &[Vec<[f64; 2]>],
) -> Result<OutlineProperties, String> {
    let ring = |r: &[[f64; 2]], what: &str| -> Result<Vec<DVec2>, String> {
        if r.iter().flatten().any(|v| !v.is_finite()) {
            return Err(format!("{what}: every coordinate must be a number"));
        }
        let r = tidy(&r.iter().map(|p| DVec2::from(*p)).collect::<Vec<_>>());
        if r.len() >= 3 && crosses_itself(&r) {
            return Err(format!("{what}: it crosses or touches itself"));
        }
        if r.len() < 3 || polygon::area(&r) <= 0.0 {
            return Err(format!(
                "{what}: it needs three points or more, and an area"
            ));
        }
        Ok(polygon::ccw(&r))
    };
    let outer = ring(outer, "outline")?;
    let mut inner: Vec<Vec<DVec2>> = vec![];
    for (i, h) in holes.iter().enumerate() {
        let what = format!("hole {}", i + 1);
        let h = ring(h, &what)?;
        if rings_cross(&h, &outer) || !polygon::contains(&outer, h[0]) {
            return Err(format!("{what}: it is not inside the outline"));
        }
        for (k, o) in inner.iter().enumerate() {
            if rings_cross(&h, o) || polygon::contains(o, h[0]) || polygon::contains(&h, o[0]) {
                return Err(format!("{what}: it overlaps hole {}", k + 1));
            }
        }
        inner.push(h);
    }
    let want = polygon::area(&outer) - inner.iter().map(|h| polygon::area(h)).sum::<f64>();
    // in a unit of the section's own size, about its middle, for the conditioning
    let size = want.sqrt();
    let middle = outer.iter().sum::<DVec2>() / outer.len() as f64;
    let unit = |r: &Vec<DVec2>| r.iter().map(|p| (*p - middle) / size).collect::<Vec<_>>();
    let inner1: Vec<Vec<DVec2>> = inner.iter().map(unit).collect();
    let mut mesh = Mesh::of(&polygon::triangulate_with_holes(&unit(&outer), &inner1));
    if (mesh.area() - 1.0).abs() > 1e-6 {
        return Err("the outline could not be divided into triangles".into());
    }
    mesh.flip();
    // sides of about the thickness of the walls: long triangles would need many more
    let around = (polygon::perimeter(&outer)
        + inner.iter().map(|h| polygon::perimeter(h)).sum::<f64>())
        / size;
    mesh.shorten((3.0 / around).max(around / 2000.0));
    let g = Plane::of(&mesh);
    let mut torsion = Torsion::of(&mesh, &g)?;
    let mut change = f64::INFINITY;
    while change > SETTLED && 4 * mesh.triangles.len() <= MOST_TRIANGLES {
        mesh = mesh.divided();
        let next = Torsion::of(&mesh, &g)?;
        change = ((torsion.j - next.j) / next.j).abs();
        torsion = next;
    }

    let c = g.centroid;
    let (mean, half) = ((g.ix + g.iy) / 2.0, (g.ix - g.iy) / 2.0);
    let radius = half.hypot(g.ixy);
    let angle = if radius <= 1e-12 * mean {
        0.0
    } else {
        // I(θ) = mean + half·cos 2θ − ixy·sin 2θ
        (-g.ixy).atan2(half).to_degrees() / 2.0
    };
    let (mut lo, mut hi) = (DVec2::INFINITY, DVec2::NEG_INFINITY);
    for p in &mesh.points[..mesh.corners] {
        lo = lo.min(*p - c);
        hi = hi.max(*p - c);
    }
    let (s2, s3) = (size.powi(2), size.powi(3));
    let (s4, s6) = (size.powi(4), size.powi(6));
    let at = middle + c * size;
    Ok(OutlineProperties {
        area: s2,
        perimeter: polygon::perimeter(&outer)
            + inner.iter().map(|h| polygon::perimeter(h)).sum::<f64>(),
        centroid: at.into(),
        ix: g.ix * s4,
        iy: g.iy * s4,
        ixy: g.ixy * s4,
        i1: (mean + radius) * s4,
        i2: (mean - radius) * s4,
        angle,
        wx: [g.ix / hi.y * s3, -g.ix / lo.y * s3],
        wy: [g.iy / hi.x * s3, -g.iy / lo.x * s3],
        zx: mesh.plastic(DVec2::Y) * s3,
        zy: mesh.plastic(DVec2::X) * s3,
        j: torsion.j * s4,
        shear_centre: (torsion.shear_centre * size).into(),
        cw: torsion.cw * s6,
        j_change: change,
        triangles: mesh.triangles.len(),
    })
}

/// The ring without repeated points or points in the middle of a straight side.
fn tidy(r: &[DVec2]) -> Vec<DVec2> {
    let (mut lo, mut hi) = (DVec2::INFINITY, DVec2::NEG_INFINITY);
    for p in r {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    let tiny = 1e-9 * (hi - lo).length();
    let mut out: Vec<DVec2> = vec![];
    for p in r {
        if out.last().is_none_or(|q| q.distance(*p) > tiny) {
            out.push(*p);
        }
    }
    while out.len() > 1 && out[0].distance(out[out.len() - 1]) <= tiny {
        out.pop();
    }
    let n = out.len();
    (0..n)
        .filter(|&i| {
            let (a, b, c) = (out[(i + n - 1) % n], out[i], out[(i + 1) % n]);
            ((b - a).perp_dot(c - a)).abs() > tiny * a.distance(c).max(tiny)
        })
        .map(|i| out[i])
        .collect()
}

/// Whether two segments have a point in common.
fn meet(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let side = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
    let (s1, s2, s3, s4) = (side(a, b, c), side(a, b, d), side(c, d, a), side(c, d, b));
    if s1 * s2 < 0.0 && s3 * s4 < 0.0 {
        return true;
    }
    let on = |p: DVec2, q: DVec2, r: DVec2, s: f64| {
        s == 0.0 && r.cmpge(p.min(q)).all() && r.cmple(p.max(q)).all()
    };
    on(a, b, c, s1) || on(a, b, d, s2) || on(c, d, a, s3) || on(c, d, b, s4)
}

fn crosses_itself(r: &[DVec2]) -> bool {
    let n = r.len();
    (0..n).any(|i| {
        (i + 2..n)
            .filter(|&j| !(i == 0 && j == n - 1))
            .any(|j| meet(r[i], r[i + 1], r[j], r[(j + 1) % n]))
    })
}

fn rings_cross(a: &[DVec2], b: &[DVec2]) -> bool {
    (0..a.len())
        .any(|i| (0..b.len()).any(|j| meet(a[i], a[(i + 1) % a.len()], b[j], b[(j + 1) % b.len()])))
}

// ----------------------------------------------------------------------------------- mesh

/// Six-node triangles: corners counterclockwise, then the middles of the sides 0–1, 1–2, 2–0.
struct Mesh {
    /// The corners first, then the middles of the sides.
    points: Vec<DVec2>,
    corners: usize,
    triangles: Vec<[usize; 6]>,
}

impl Mesh {
    fn of(triangles: &[[DVec2; 3]]) -> Self {
        let mut at: HashMap<[i64; 2], usize> = HashMap::new();
        let mut points = vec![];
        let mut out = vec![];
        for t in triangles {
            if (t[1] - t[0]).perp_dot(t[2] - t[0]) <= 1e-14 {
                continue;
            }
            out.push(t.map(|p| {
                *at.entry([p.x, p.y].map(|v| (v * 1e11).round() as i64))
                    .or_insert_with(|| {
                        points.push(p);
                        points.len() - 1
                    })
            }));
        }
        Self::with_middles(points, &out)
    }

    fn with_middles(mut points: Vec<DVec2>, triangles: &[[usize; 3]]) -> Self {
        let corners = points.len();
        let mut middle: HashMap<(usize, usize), usize> = HashMap::new();
        let triangles = triangles
            .iter()
            .map(|t| {
                let m = [(0, 1), (1, 2), (2, 0)].map(|(i, j)| {
                    let (a, b) = (t[i].min(t[j]), t[i].max(t[j]));
                    *middle.entry((a, b)).or_insert_with(|| {
                        points.push((points[a] + points[b]) / 2.0);
                        points.len() - 1
                    })
                });
                [t[0], t[1], t[2], m[0], m[1], m[2]]
            })
            .collect();
        Self {
            points,
            corners,
            triangles,
        }
    }

    fn corner_points(&self, t: &[usize; 6]) -> [DVec2; 3] {
        [t[0], t[1], t[2]].map(|i| self.points[i])
    }

    fn area(&self) -> f64 {
        self.triangles
            .iter()
            .map(|t| {
                let [a, b, c] = self.corner_points(t);
                (b - a).perp_dot(c - a) / 2.0
            })
            .sum()
    }

    /// Each triangle in four.
    fn divided(&self) -> Self {
        let out: Vec<[usize; 3]> = self
            .triangles
            .iter()
            .flat_map(|&[a, b, c, ab, bc, ca]| {
                [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
            })
            .collect();
        Self::with_middles(self.points.clone(), &out)
    }

    /// Flips the side two triangles share while that makes the mesh Delaunay (Lawson).
    fn flip(&mut self) {
        let mut tri: Vec<[usize; 3]> = self.triangles.iter().map(|t| [t[0], t[1], t[2]]).collect();
        self.points.truncate(self.corners);
        let p = &self.points;
        // every pass strictly improves; the cap only guards against rounding
        for _ in 0..100 {
            let mut owner: HashMap<(usize, usize), usize> = HashMap::new();
            for (i, t) in tri.iter().enumerate() {
                for k in 0..3 {
                    owner.insert((t[k], t[(k + 1) % 3]), i);
                }
            }
            let mut touched = vec![false; tri.len()];
            let mut flipped = false;
            for i in 0..tri.len() {
                for k in 0..3 {
                    if touched[i] {
                        break;
                    }
                    let (a, b, c) = (tri[i][k], tri[i][(k + 1) % 3], tri[i][(k + 2) % 3]);
                    let Some(&j) = owner.get(&(b, a)) else {
                        continue;
                    };
                    if touched[j] || i == j {
                        continue;
                    }
                    let Some(&d) = tri[j].iter().find(|v| **v != a && **v != b) else {
                        continue;
                    };
                    let angle = |o: usize| (p[a] - p[o]).angle_to(p[b] - p[o]).abs();
                    let convex = (p[d] - p[c]).perp_dot(p[a] - p[c]) < -1e-12
                        && (p[d] - p[c]).perp_dot(p[b] - p[c]) > 1e-12;
                    if convex && angle(c) + angle(d) > std::f64::consts::PI + 1e-9 {
                        tri[i] = [c, a, d];
                        tri[j] = [d, b, c];
                        touched[i] = true;
                        touched[j] = true;
                        flipped = true;
                    }
                }
            }
            if !flipped {
                break;
            }
        }
        *self = Self::with_middles(std::mem::take(&mut self.points), &tri);
    }

    /// Halves the sides longer than `limit`, longest first, flipping after each round.
    fn shorten(&mut self, limit: f64) {
        for _ in 0..40 {
            let mut points = self.points[..self.corners].to_vec();
            let mut tri: Vec<[usize; 3]> =
                self.triangles.iter().map(|t| [t[0], t[1], t[2]]).collect();
            let mut owner: HashMap<(usize, usize), usize> = HashMap::new();
            let mut long: Vec<(f64, usize, usize)> = vec![];
            for (i, t) in tri.iter().enumerate() {
                for k in 0..3 {
                    let (a, b) = (t[k], t[(k + 1) % 3]);
                    owner.insert((a, b), i);
                    let l = points[a].distance(points[b]);
                    if l > limit {
                        long.push((l, a, b));
                    }
                }
            }
            if long.is_empty() {
                return;
            }
            long.sort_by(|x, y| y.0.total_cmp(&x.0).then((x.1, x.2).cmp(&(y.1, y.2))));
            let mut touched = vec![false; tri.len()];
            for (_, a, b) in long {
                let sides = [(a, b), (b, a)].map(|s| owner.get(&s).map(|&i| (i, s)));
                if sides.iter().flatten().any(|&(i, _)| touched[i]) {
                    continue;
                }
                points.push((points[a] + points[b]) / 2.0);
                let m = points.len() - 1;
                for (i, (a, b)) in sides.into_iter().flatten() {
                    let c = tri[i].iter().copied().find(|v| *v != a && *v != b);
                    let c = c.expect("a triangle has three corners");
                    touched[i] = true;
                    tri[i] = [a, m, c];
                    tri.push([m, b, c]);
                }
            }
            *self = Self::with_middles(points, &tri);
            self.flip();
        }
    }

    /// ∫|s − s0| dA along `axis`, with s0 halving the area (which is 1).
    fn plastic(&self, axis: DVec2) -> f64 {
        // area and first moment, about `s0`, of the part of a triangle beyond it
        let beyond = |s0: f64| -> (f64, f64) {
            let (mut area, mut moment) = (0.0, 0.0);
            for t in &self.triangles {
                let q = self.corner_points(t);
                let s = q.map(|p| p.dot(axis) - s0);
                let mut cut: Vec<(DVec2, f64)> = vec![];
                for k in 0..3 {
                    let n = (k + 1) % 3;
                    if s[k] >= 0.0 {
                        cut.push((q[k], s[k]));
                    }
                    if (s[k] >= 0.0) != (s[n] >= 0.0) {
                        cut.push((q[k] + (q[n] - q[k]) * (s[k] / (s[k] - s[n])), 0.0));
                    }
                }
                for k in 1..cut.len().saturating_sub(1) {
                    let a = (cut[k].0 - cut[0].0).perp_dot(cut[k + 1].0 - cut[0].0) / 2.0;
                    area += a;
                    moment += a * (cut[0].1 + cut[k].1 + cut[k + 1].1) / 3.0;
                }
            }
            (area, moment)
        };
        let s = self.points.iter().map(|p| p.dot(axis));
        let (mut lo, mut hi) = s.fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
        for _ in 0..50 {
            let mid = (lo + hi) / 2.0;
            if beyond(mid).0 > 0.5 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let s0 = (lo + hi) / 2.0;
        // ∫(s − s0) over the whole, less the negative part counted twice
        let whole: f64 = self
            .triangles
            .iter()
            .map(|t| {
                let [a, b, c] = self.corner_points(t);
                (b - a).perp_dot(c - a) / 2.0 * ((a + b + c).dot(axis) / 3.0 - s0)
            })
            .sum();
        2.0 * beyond(s0).1 - whole
    }
}

/// Values of the shape functions at the six points of the rule of degree 4 (Dunavant), with
/// their derivatives in two of the area coordinates and the weights.
fn rule() -> [([f64; 6], [[f64; 2]; 6], f64); 6] {
    let (a, wa) = (0.445_948_490_915_965, 0.223_381_589_678_011);
    let (b, wb) = (0.091_576_213_509_771, 0.109_951_743_655_322);
    [
        (a, a, wa),
        (1.0 - 2.0 * a, a, wa),
        (a, 1.0 - 2.0 * a, wa),
        (b, b, wb),
        (1.0 - 2.0 * b, b, wb),
        (b, 1.0 - 2.0 * b, wb),
    ]
    .map(|(r, s, w)| {
        let q = 1.0 - r - s;
        (
            [
                q * (2.0 * q - 1.0),
                r * (2.0 * r - 1.0),
                s * (2.0 * s - 1.0),
                4.0 * q * r,
                4.0 * r * s,
                4.0 * s * q,
            ],
            [
                [1.0 - 4.0 * q, 1.0 - 4.0 * q],
                [4.0 * r - 1.0, 0.0],
                [0.0, 4.0 * s - 1.0],
                [4.0 * (q - r), -4.0 * r],
                [4.0 * s, 4.0 * r],
                [-4.0 * s, 4.0 * (q - s)],
            ],
            w,
        )
    })
}

// ------------------------------------------------------------------------------ integrals

/// Second moments of the section of unit area, about its centroid.
struct Plane {
    centroid: DVec2,
    ix: f64,
    iy: f64,
    ixy: f64,
}

impl Plane {
    fn of(mesh: &Mesh) -> Self {
        let mut first = DVec2::ZERO;
        let mut second = [0.0; 3];
        let area = mesh.area();
        for t in &mesh.triangles {
            let p = mesh.corner_points(t);
            let a = (p[1] - p[0]).perp_dot(p[2] - p[0]) / 2.0;
            let sum = p[0] + p[1] + p[2];
            first += a * sum / 3.0;
            // ∫fg over a triangle = A/12·(Σfᵢgᵢ + Σf·Σg)
            let two = |f: &dyn Fn(DVec2) -> f64, g: &dyn Fn(DVec2) -> f64| {
                a / 12.0 * (p.iter().map(|q| f(*q) * g(*q)).sum::<f64>() + f(sum) * g(sum))
            };
            second[0] += two(&|q| q.y, &|q| q.y);
            second[1] += two(&|q| q.x, &|q| q.x);
            second[2] += two(&|q| q.x, &|q| q.y);
        }
        let c = first / area;
        Self {
            centroid: c,
            ix: second[0] - area * c.y * c.y,
            iy: second[1] - area * c.x * c.x,
            ixy: second[2] - area * c.x * c.y,
        }
    }
}

struct Torsion {
    j: f64,
    shear_centre: DVec2,
    cw: f64,
}

impl Torsion {
    fn of(mesh: &Mesh, g: &Plane) -> Result<Self, String> {
        let n = mesh.points.len();
        let mut links: Vec<(usize, usize)> = mesh
            .triangles
            .iter()
            .flat_map(|t| (0..6).flat_map(move |i| (i + 1..6).map(move |j| (t[i], t[j]))))
            .collect();
        links.sort_unstable();
        links.dedup();
        let order = min_degree(n, &links);
        // ω is known but for a constant: the last equation is left out and its value is zero
        let eq = |k: usize| (order[k] + 1 < n).then_some(order[k]);
        let rule = rule();
        let mut k = Sparse::new(n - 1);
        let mut rhs = vec![0.0; n - 1];
        for t in &mesh.triangles {
            let [p0, p1, p2] = mesh.corner_points(t).map(|p| p - g.centroid);
            let (e1, e2) = (p1 - p0, p2 - p0);
            let det = e1.perp_dot(e2);
            let mut ke = [[0.0; 6]; 6];
            let mut fe = [0.0; 6];
            for (nq, dq, w) in &rule {
                let w = w * det / 2.0;
                let at: DVec2 = (0..6)
                    .map(|i| (mesh.points[t[i]] - g.centroid) * nq[i])
                    .sum();
                let d =
                    dq.map(|[r, s]| DVec2::new(e2.y * r - e1.y * s, -e2.x * r + e1.x * s) / det);
                for i in 0..6 {
                    fe[i] += w * (d[i].x * at.y - d[i].y * at.x);
                    for j in 0..6 {
                        ke[i][j] += w * d[i].dot(d[j]);
                    }
                }
            }
            for i in 0..6 {
                let Some(a) = eq(t[i]) else { continue };
                rhs[a] += fe[i];
                for j in 0..6 {
                    if let Some(b) = eq(t[j])
                        && a <= b
                    {
                        k.add(a, b, ke[i][j]);
                    }
                }
            }
        }
        let load = rhs.clone();
        let blocks: Vec<usize> = (0..n - 1).collect();
        let (f, weak) = Factor::new(k.compress(), 1e12, &blocks);
        if !weak.is_empty() {
            return Err("the section is in separate pieces".into());
        }
        f.solve(&mut rhs);
        let energy: f64 = rhs.iter().zip(&load).map(|(a, b)| a * b).sum();
        let omega = |k: usize| eq(k).map_or(0.0, |e| rhs[e]);
        // ∫ω, ∫ω², ∫xω and ∫yω
        let (mut q, mut i2, mut ix, mut iy) = (0.0, 0.0, 0.0, 0.0);
        for t in &mesh.triangles {
            let [p0, p1, p2] = mesh.corner_points(t);
            let det = (p1 - p0).perp_dot(p2 - p0);
            for (nq, _, w) in &rule {
                let w = w * det / 2.0;
                let at: DVec2 = (0..6)
                    .map(|i| (mesh.points[t[i]] - g.centroid) * nq[i])
                    .sum();
                let o: f64 = (0..6).map(|i| omega(t[i]) * nq[i]).sum();
                q += w * o;
                i2 += w * o * o;
                ix += w * at.x * o;
                iy += w * at.y * o;
            }
        }
        // the axes pass through the centroid, so the mean of ω does not enter ix and iy
        let det = g.ix * g.iy - g.ixy * g.ixy;
        let s = DVec2::new(
            (g.ixy * ix - g.iy * iy) / det,
            (g.ix * ix - g.ixy * iy) / det,
        );
        Ok(Self {
            j: g.ix + g.iy - energy,
            shear_centre: s,
            cw: (i2 - q * q - s.y * ix + s.x * iy).max(0.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, rel: f64) {
        assert!((a - b).abs() <= rel * b.abs(), "{a} vs {b}");
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<[f64; 2]> {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    fn circle(r: f64, n: usize) -> Vec<[f64; 2]> {
        (0..n)
            .map(|i| {
                let a = i as f64 / n as f64 * std::f64::consts::TAU;
                [r * a.cos(), r * a.sin()]
            })
            .collect()
    }

    /// Rectangles (Timoshenko & Goodier, §109): J = 0.1406·a⁴ for the square and 0.229·b·t³ for
    /// 2:1; the plastic modulus b·h²/4; the axes away from the origin.
    #[test]
    fn rectangles() {
        let p = properties(&rect(3.0, -1.0, 4.0, 0.0), &[]).unwrap();
        close(p.j, 0.140_577, 1e-4);
        close(p.centroid[0], 3.5, 1e-12);
        close(p.ix, 1.0 / 12.0, 1e-12);
        close(p.zx, 0.25, 1e-9);
        close(p.wx[0], 1.0 / 6.0, 1e-12);
        assert!(p.shear_centre[0].hypot(p.shear_centre[1]) < 1e-6);
        let p = properties(&rect(0.0, 0.0, 0.2, 0.1), &[]).unwrap();
        close(p.j, 0.228_68 * 0.2 * 0.1f64.powi(3), 1e-3);
        close(p.i1, 0.1 * 0.2f64.powi(3) / 12.0, 1e-9);
        close(p.angle.abs(), 90.0, 1e-9);
    }

    /// Equilateral triangle, J = √3·a⁴/80 (exact), and a round bar and tube, J = 2·I without
    /// warping.
    #[test]
    fn triangle_and_circles() {
        let a = 0.3;
        let p = properties(
            &[[0.0, 0.0], [a, 0.0], [a / 2.0, a * 3f64.sqrt() / 2.0]],
            &[],
        );
        close(p.unwrap().j, 3f64.sqrt() * a.powi(4) / 80.0, 1e-3);
        let p = properties(&circle(0.05, 128), &[circle(0.04, 128)]).unwrap();
        close(p.j, p.ix + p.iy, 2e-3);
        close(
            p.ix,
            std::f64::consts::PI / 4.0 * (0.05f64.powi(4) - 0.04f64.powi(4)),
            2e-3,
        );
        assert!(p.cw < 1e-6 * p.ix * p.area);
    }

    /// A thin channel: the shear centre at e = 3b²/(6b + h) outside the web's mid-line and
    /// Cw = t·b³·h²/12·(3b + 2h)/(6b + h) (b and h on the mid-lines).
    #[test]
    fn thin_channel() {
        let (h, b, t) = (0.2, 0.08, 0.002);
        let (x1, y) = (b, h / 2.0);
        let s = t / 2.0;
        let p = properties(
            &[
                [-s, -y - s],
                [x1, -y - s],
                [x1, -y + s],
                [s, -y + s],
                [s, y - s],
                [x1, y - s],
                [x1, y + s],
                [-s, y + s],
            ],
            &[],
        )
        .unwrap();
        close(
            p.centroid[0] + p.shear_centre[0],
            -3.0 * b * b / (6.0 * b + h),
            0.01,
        );
        assert!(p.shear_centre[1].abs() < 1e-6);
        close(
            p.cw,
            t * b.powi(3) * h * h / 12.0 * (3.0 * b + 2.0 * h) / (6.0 * b + h),
            0.02,
        );
        close(p.j, (2.0 * b + h) * t.powi(3) / 3.0, 0.02);
    }

    /// An equal-leg angle: the shear centre at the meeting of the legs, principal axes at 45°.
    #[test]
    fn angle() {
        let (b, t) = (0.1, 0.004);
        let p = properties(
            &[[0.0, 0.0], [b, 0.0], [b, t], [t, t], [t, b], [0.0, b]],
            &[],
        )
        .unwrap();
        for k in 0..2 {
            assert!((p.centroid[k] + p.shear_centre[k] - t / 2.0).abs() < 0.02 * b);
        }
        close(p.angle.abs(), 45.0, 1e-6);
        // the largest second moment is about the axis of symmetry
        assert!(p.angle > 0.0 && p.i1 > 3.0 * p.i2, "{p:?}");
    }

    /// A square tube: Bredt's 4·Am²·t/s, 1 % or so lower than the exact with thin walls.
    #[test]
    fn square_tube() {
        let (b, t) = (0.1, 0.002);
        let p = properties(&rect(0.0, 0.0, b, b), &[rect(t, t, b - t, b - t)]).unwrap();
        close(p.j, (b - t).powi(3) * t, 0.02);
        close(p.perimeter, 4.0 * b + 4.0 * (b - 2.0 * t), 1e-12);
    }

    #[test]
    fn wrong_outlines_are_refused() {
        let r = rect(0.0, 0.0, 1.0, 1.0);
        for (outer, holes, says) in [
            (vec![[0.0, 0.0], [1.0, 0.0]], vec![], "three points"),
            (
                vec![[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]],
                vec![],
                "crosses",
            ),
            (
                vec![[0.0, 0.0], [f64::NAN, 0.0], [1.0, 1.0]],
                vec![],
                "number",
            ),
            (r.clone(), vec![rect(0.5, 0.5, 1.5, 0.8)], "not inside"),
            (
                r.clone(),
                vec![rect(0.1, 0.1, 0.5, 0.5), rect(0.2, 0.2, 0.3, 0.3)],
                "overlaps",
            ),
        ] {
            let e = properties(&outer, &holes).unwrap_err();
            assert!(e.contains(says), "{e}");
        }
    }
}
