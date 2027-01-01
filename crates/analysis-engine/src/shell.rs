//! Slabs as shells (RFC 0023, phase 2): the grid a slab already has ([`crate::grillage`]) with
//! its strips replaced by flat shell elements on the same joints, so loads, beams and columns
//! stay as they are.
//!
//! - Whole cells are MITC4 quadrilaterals (Bathe & Dvorkin, IJNME 21:367–383, 1985); cells cut
//!   by an oblique edge, or with a joint inside or on a side (a column off the grid lines, the
//!   grid of the slab next door), are split into MITC3 triangles (Lee & Bathe, Comput. Struct.
//!   82:945–962, 2004).
//! - In its plane the slab is a membrane (plane stress), with a weak spring that ties the
//!   rotation about the vertical to that of the membrane (Hughes & Brezzi).
//! - Every slab is horizontal, so the elements are written directly in the global axes: six
//!   degrees of freedom per joint, `[ux, uy, uz, rx, ry, rz]`.
//!
//! **Design moments.** The moment about a grid line comes from the forces of the elements on
//! one side of it, which balance the loads exactly, on both sides in turn. The twisting moment
//! is added to it, `m* = m ± |mxy|` (Wood 1968; Armer 1968, without their reductions where the
//! other direction needs no steel, so on the safe side), and `m*` is averaged over
//! [`crate::grillage::AVERAGING_WIDTH`] along the line, as for the strips of the grillage.
//!
//! The formulation follows FieldCraft (<https://github.com/tangency-labs/fieldcraft>, MIT OR
//! Apache-2.0), `fem/shell.rs`, written again for flat horizontal elements.

use std::collections::{BTreeMap, HashMap};

use core_bim::{Combination, MemberProperties, Point3, Tolerance};
use serde::{Deserialize, Serialize};

use crate::grillage::{self, AVERAGING_WIDTH, SlabGrid, StripDir, StripInfo};
use crate::{AnalyticalModel, MemberResult};

/// How slabs are analysed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SlabModel {
    /// A grid of strips in X and Y (default).
    #[default]
    Grillage,
    /// Shell elements on the same grid.
    Shell,
}

impl std::str::FromStr for SlabModel {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "grillage" => Ok(Self::Grillage),
            "shell" => Ok(Self::Shell),
            other => Err(format!("unknown slab model '{other}' (grillage, shell)")),
        }
    }
}

/// Part of the shear modulus in the spring of the rotation about the vertical.
const DRILLING: f64 = 0.01;
/// Shear correction factor of a homogeneous plate.
const SHEAR_FACTOR: f64 = 5.0 / 6.0;

/// A shell element of a slab: three or four joints, counterclockwise from above. Four are the
/// corners of a rectangle along X and Y, from its lowest one.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plate {
    /// Index of its slab in [`AnalyticalModel::slabs`].
    pub slab: usize,
    pub nodes: Vec<usize>,
}

/// Material and thickness of a slab's elements.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlateProps {
    pub thickness: f64,
    pub e_modulus: f64,
    pub poisson: f64,
    pub thermal_expansion: f64,
}

impl PlateProps {
    pub(crate) fn of(p: &MemberProperties, thickness: f64) -> Self {
        Self {
            thickness,
            e_modulus: p.e_modulus,
            // as the members' (steel 0.3, concrete 0.2)
            poisson: if p.e_modulus > 100e9 { 0.3 } else { 0.2 },
            thermal_expansion: p.thermal_expansion,
        }
    }
    fn shear_modulus(&self) -> f64 {
        self.e_modulus / (2.0 * (1.0 + self.poisson))
    }
    /// Bending stiffness E·t³/12(1 − ν²).
    fn bending(&self) -> f64 {
        self.e_modulus * self.thickness.powi(3) / (12.0 * (1.0 - self.poisson.powi(2)))
    }
}

// ----------------------------------------------------------------------------------- mesh

/// Divides the cells of every slab into elements, once all the joints of the model are known:
/// those of the slab next door and the columns under this one join its elements.
pub(crate) fn mesh(am: &mut AnalyticalModel, tol: &Tolerance) {
    for s in 0..am.slabs.len() {
        let g = am.slabs[s].clone();
        for c in &g.outline {
            am.node_at(Point3::new(c.0, c.1, g.z), tol);
        }
    }
    for s in 0..am.slabs.len() {
        let g = am.slabs[s].clone();
        let (nx, ny) = (g.xs.len(), g.ys.len());
        // the joints in the slab's plane, by the cells they are in or on the side of
        let mut in_cell: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        let touching = |c: &[f64], v: f64| -> Vec<usize> {
            let hi = c.partition_point(|x| *x < v - tol.length);
            (hi.saturating_sub(1)..(hi + 1).min(c.len().saturating_sub(1)))
                .filter(|&k| v >= c[k] - tol.length && v <= c[k + 1] + tol.length)
                .collect()
        };
        for n in &am.nodes {
            let p = n.position;
            if (p.z - g.z).abs() > tol.length {
                continue;
            }
            for i in touching(&g.xs, p.x) {
                for j in touching(&g.ys, p.y) {
                    in_cell.entry((i, j)).or_default().push(n.index);
                }
            }
        }
        for j in 0..ny.saturating_sub(1) {
            for i in 0..nx.saturating_sub(1) {
                let (x0, x1, y0, y1) = (g.xs[i], g.xs[i + 1], g.ys[j], g.ys[j + 1]);
                let ring = grillage::clip(&g.outline, x0, y0, x1, y1);
                if grillage::area(&ring) < 1e-9 {
                    continue;
                }
                let near = in_cell.get(&(i, j)).map_or(&[][..], |v| v.as_slice());
                let before = am.plates.len();
                let mut covered = 0.0;
                for t in divide(am, near, &ring, g.z, tol) {
                    let pts: Vec<(f64, f64)> = t.iter().map(|&n| plan(am, n)).collect();
                    covered += grillage::area(&pts);
                    am.plates.push(Plate { slab: s, nodes: t });
                }
                let whole = grillage::area(&ring);
                if (covered - whole).abs() > 1e-3 * whole {
                    am.plates.truncate(before);
                    am.warnings.push(format!(
                        "a cell of a slab near ({:.3}, {:.3}, {:.3}) could not be divided into shell elements and was left out",
                        (x0 + x1) / 2.0,
                        (y0 + y1) / 2.0,
                        g.z
                    ));
                }
            }
        }
    }
}

fn plan(am: &AnalyticalModel, n: usize) -> (f64, f64) {
    let p = am.nodes[n].position;
    (p.x, p.y)
}

/// Twice the signed area of a triangle.
fn turn(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)
}

/// The elements of a cell whose part inside the slab is `ring`: the rectangle itself when no
/// other joint of `near` is on its sides or inside, else triangles by cutting ears.
fn divide(
    am: &mut AnalyticalModel,
    near: &[usize],
    ring: &[(f64, f64)],
    z: f64,
    tol: &Tolerance,
) -> Vec<Vec<usize>> {
    let mut corners: Vec<usize> = ring
        .iter()
        .map(|c| am.node_at(Point3::new(c.0, c.1, z), tol))
        .collect();
    corners.dedup();
    while corners.len() > 1 && corners.first() == corners.last() {
        corners.pop();
    }
    if corners.len() < 3 {
        return vec![];
    }
    let signed: f64 = (1..corners.len() - 1)
        .map(|k| {
            turn(
                plan(am, corners[0]),
                plan(am, corners[k]),
                plan(am, corners[k + 1]),
            )
        })
        .sum();
    if signed < 0.0 {
        corners.reverse();
    }
    // joints on the sides go into the ring, in order; the rest are inside
    let mut full: Vec<usize> = vec![];
    let mut taken: Vec<usize> = corners.clone();
    for k in 0..corners.len() {
        let (a, b) = (corners[k], corners[(k + 1) % corners.len()]);
        full.push(a);
        let (pa, pb) = (plan(am, a), plan(am, b));
        let l = (pb.0 - pa.0).hypot(pb.1 - pa.1);
        let mut on: Vec<(f64, usize)> = near
            .iter()
            .filter(|n| !taken.contains(n))
            .filter_map(|&n| {
                let p = plan(am, n);
                let t = ((p.0 - pa.0) * (pb.0 - pa.0) + (p.1 - pa.1) * (pb.1 - pa.1)) / l;
                (turn(pa, pb, p).abs() / l <= tol.length && t > 0.0 && t < l).then_some((t, n))
            })
            .collect();
        on.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, n) in on {
            full.push(n);
            taken.push(n);
        }
    }
    let shape: Vec<(f64, f64)> = corners.iter().map(|&n| plan(am, n)).collect();
    let inner: Vec<usize> = near
        .iter()
        .copied()
        .filter(|n| !taken.contains(n) && grillage::inside(plan(am, *n), &shape))
        .collect();
    if full.len() == 4 && inner.is_empty() {
        // from the lowest corner, so that the sides run along X, Y, −X, −Y
        let first = (0..4)
            .min_by(|&a, &b| {
                let (p, q) = (plan(am, full[a]), plan(am, full[b]));
                (p.0 + p.1).total_cmp(&(q.0 + q.1))
            })
            .unwrap_or(0);
        full.rotate_left(first);
        let p: Vec<(f64, f64)> = full.iter().map(|&n| plan(am, n)).collect();
        let same = |a: f64, b: f64| (a - b).abs() <= tol.length;
        if same(p[0].1, p[1].1)
            && same(p[1].0, p[2].0)
            && same(p[2].1, p[3].1)
            && same(p[3].0, p[0].0)
        {
            return vec![full];
        }
    }
    let mut out = ears(am, full);
    for n in inner {
        let p = plan(am, n);
        // the triangle it is in, or the two that share the side it is on
        let hit: Vec<usize> = (0..out.len())
            .filter(|&t| {
                let c: Vec<(f64, f64)> = out[t].iter().map(|&n| plan(am, n)).collect();
                grillage::inside(p, &c)
            })
            .collect();
        for t in hit.into_iter().rev() {
            let old = out.swap_remove(t);
            for k in 0..3 {
                let (a, b) = (old[k], old[(k + 1) % 3]);
                if turn(plan(am, a), plan(am, b), p) > 1e-9 {
                    out.push(vec![a, b, n]);
                }
            }
        }
    }
    out
}

/// Triangles of a counterclockwise ring. An ear holds no other joint, not even on its sides, so
/// the joints on the sides of the cell stay corners of the elements; the best-shaped ear goes
/// first.
fn ears(am: &AnalyticalModel, mut ring: Vec<usize>) -> Vec<Vec<usize>> {
    let mut out = vec![];
    while ring.len() >= 3 {
        let n = ring.len();
        let best = (0..n)
            .filter_map(|k| {
                let t = [ring[(k + n - 1) % n], ring[k], ring[(k + 1) % n]];
                let p = t.map(|i| plan(am, i));
                let area = turn(p[0], p[1], p[2]);
                if area <= 1e-9 {
                    return None;
                }
                let clear = ring
                    .iter()
                    .filter(|i| !t.contains(i))
                    .all(|&i| !grillage::inside(plan(am, i), &p));
                let side2: f64 = (0..3)
                    .map(|k| {
                        let (a, b) = (p[k], p[(k + 1) % 3]);
                        (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)
                    })
                    .sum();
                clear.then_some((area / side2, k))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, k)) = best else {
            break;
        };
        out.push(vec![ring[(k + n - 1) % n], ring[k], ring[(k + 1) % n]]);
        ring.remove(k);
    }
    out
}

// -------------------------------------------------------------------------------- elements

/// Shape functions of an element at a point, with their derivatives in X and Y.
struct At {
    n: Vec<f64>,
    dx: Vec<f64>,
    dy: Vec<f64>,
    /// Transverse shear strains (γxz, γyz) as rows over the element's degrees of freedom.
    shear: [Vec<f64>; 2],
    /// Weight of the point: area.
    w: f64,
}

/// Shear strain along the side from joint `a` to joint `b`, times its length, as a row:
/// (w_b − w_a) + the mean rotation of the normal along the side. With the section rotations
/// βx = ry and βy = −rx.
fn side_shear(p: &[(f64, f64)], a: usize, b: usize) -> Vec<f64> {
    let mut row = vec![0.0; 6 * p.len()];
    let (dx, dy) = (p[b].0 - p[a].0, p[b].1 - p[a].1);
    row[6 * b + 2] += 1.0;
    row[6 * a + 2] -= 1.0;
    for n in [a, b] {
        row[6 * n + 4] += dx / 2.0;
        row[6 * n + 3] -= dy / 2.0;
    }
    row
}

fn combine(terms: &[(f64, &[f64])]) -> Vec<f64> {
    let mut out = vec![0.0; terms[0].1.len()];
    for (f, row) in terms {
        for (o, v) in out.iter_mut().zip(*row) {
            *o += f * v;
        }
    }
    out
}

/// The element at the natural coordinates (r, s): −1 to 1 for the rectangle, area coordinates
/// for the triangle.
fn at(p: &[(f64, f64)], r: f64, s: f64, weight: f64) -> At {
    if p.len() == 4 {
        let (a, b) = (p[1].0 - p[0].0, p[3].1 - p[0].1);
        let sign = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        let shape = |f: &dyn Fn(f64, f64) -> f64| sign.iter().map(|c| f(c.0, c.1)).collect();
        // MITC4: each shear is tied at the middle of the two sides along it
        let gx = combine(&[
            ((1.0 - s) / 2.0 / a, &side_shear(p, 0, 1)),
            ((1.0 + s) / 2.0 / a, &side_shear(p, 3, 2)),
        ]);
        let gy = combine(&[
            ((1.0 - r) / 2.0 / b, &side_shear(p, 0, 3)),
            ((1.0 + r) / 2.0 / b, &side_shear(p, 1, 2)),
        ]);
        At {
            n: shape(&|x, y| (1.0 + x * r) * (1.0 + y * s) / 4.0),
            dx: shape(&|x, y| x * (1.0 + y * s) / 2.0 / a),
            dy: shape(&|x, y| y * (1.0 + x * r) / 2.0 / b),
            shear: [gx, gy],
            w: weight * a * b / 4.0,
        }
    } else {
        // x = p0 + r·e1 + s·e2
        let (e1, e2) = (
            (p[1].0 - p[0].0, p[1].1 - p[0].1),
            (p[2].0 - p[0].0, p[2].1 - p[0].1),
        );
        let det = e1.0 * e2.1 - e1.1 * e2.0;
        // MITC3: the shear along each side is constant, c closes the third one
        let (g1, g2, g3) = (
            side_shear(p, 0, 1),
            side_shear(p, 0, 2),
            side_shear(p, 1, 2),
        );
        let c = combine(&[(1.0, &g2), (-1.0, &g1), (-1.0, &g3)]);
        let (er, es) = (
            combine(&[(1.0, &g1), (s, &c)]),
            combine(&[(1.0, &g2), (-r, &c)]),
        );
        let gx = combine(&[(e2.1 / det, &er), (-e1.1 / det, &es)]);
        let gy = combine(&[(-e2.0 / det, &er), (e1.0 / det, &es)]);
        At {
            n: vec![1.0 - r - s, r, s],
            dx: vec![(e1.1 - e2.1) / det, e2.1 / det, -e1.1 / det],
            dy: vec![(e2.0 - e1.0) / det, -e2.0 / det, e1.0 / det],
            shear: [gx, gy],
            w: weight * det / 2.0,
        }
    }
}

/// Integration points of an element.
fn points(p: &[(f64, f64)]) -> Vec<At> {
    if p.len() == 4 {
        let g = 1.0 / 3f64.sqrt();
        [(-g, -g), (g, -g), (g, g), (-g, g)]
            .iter()
            .map(|&(r, s)| at(p, r, s, 1.0))
            .collect()
    } else {
        let (a, b) = (1.0 / 6.0, 2.0 / 3.0);
        [(a, a), (b, a), (a, b)]
            .iter()
            .map(|&(r, s)| at(p, r, s, 1.0 / 3.0))
            .collect()
    }
}

impl At {
    /// Rows of the strains [εx, εy, γxy] with `u`, `v` the pair of components (and their signs)
    /// they come from: the displacements, or the rotations of the normal for the curvatures.
    fn plane(&self, u: (usize, f64), v: (usize, f64)) -> [Vec<f64>; 3] {
        let len = 6 * self.n.len();
        let mut b = [vec![0.0; len], vec![0.0; len], vec![0.0; len]];
        for k in 0..self.n.len() {
            b[0][6 * k + u.0] = u.1 * self.dx[k];
            b[1][6 * k + v.0] = v.1 * self.dy[k];
            b[2][6 * k + u.0] = u.1 * self.dy[k];
            b[2][6 * k + v.0] = v.1 * self.dx[k];
        }
        b
    }
    fn membrane(&self) -> [Vec<f64>; 3] {
        self.plane((0, 1.0), (1, 1.0))
    }
    /// Curvatures [βx,x, βy,y, βx,y + βy,x], with βx = ry and βy = −rx.
    fn curvature(&self) -> [Vec<f64>; 3] {
        self.plane((4, 1.0), (3, -1.0))
    }
    /// Rotation about the vertical less that of the membrane, (v,x − u,y)/2.
    fn drilling(&self) -> Vec<f64> {
        let mut b = vec![0.0; 6 * self.n.len()];
        for k in 0..self.n.len() {
            b[6 * k + 5] = self.n[k];
            b[6 * k] = self.dy[k] / 2.0;
            b[6 * k + 1] = -self.dx[k] / 2.0;
        }
        b
    }
}

fn add_outer(k: &mut [f64], n: usize, a: &[f64], b: &[f64], f: f64) {
    for (i, x) in a.iter().enumerate().filter(|x| *x.1 != 0.0) {
        for (j, y) in b.iter().enumerate() {
            k[i * n + j] += f * x * y;
        }
    }
}

/// Stiffness of an element, by rows, over the six global components of each of its joints.
fn stiffness(p: &[(f64, f64)], m: &PlateProps) -> Vec<f64> {
    let n = 6 * p.len();
    let mut k = vec![0.0; n * n];
    let (g, nu, t) = (m.shear_modulus(), m.poisson, m.thickness);
    let mem = m.e_modulus * t / (1.0 - nu * nu);
    for q in points(p) {
        for (b, c) in [(q.membrane(), mem), (q.curvature(), m.bending())] {
            let c = c * q.w;
            add_outer(&mut k, n, &b[0], &b[0], c);
            add_outer(&mut k, n, &b[1], &b[1], c);
            add_outer(&mut k, n, &b[0], &b[1], c * nu);
            add_outer(&mut k, n, &b[1], &b[0], c * nu);
            add_outer(&mut k, n, &b[2], &b[2], c * (1.0 - nu) / 2.0);
        }
        for b in &q.shear {
            add_outer(&mut k, n, b, b, SHEAR_FACTOR * g * t * q.w);
        }
        let b = q.drilling();
        add_outer(&mut k, n, &b, &b, DRILLING * g * t * q.w);
    }
    k
}

/// Forces that hold an element clamped under a uniform temperature change `dt` and a
/// difference `dt_z` = T(top) − T(bottom).
fn thermal(p: &[(f64, f64)], m: &PlateProps, dt: f64, dt_z: f64) -> Vec<f64> {
    let nu = m.poisson;
    let n = m.e_modulus * m.thickness * m.thermal_expansion * dt / (1.0 - nu);
    let mo = m.bending() * (1.0 + nu) * m.thermal_expansion * dt_z / m.thickness;
    let mut f = vec![0.0; 6 * p.len()];
    for q in points(p) {
        for (b, s) in [(q.membrane(), n), (q.curvature(), mo)] {
            for (i, v) in f.iter_mut().enumerate() {
                *v -= (b[0][i] + b[1][i]) * s * q.w;
            }
        }
    }
    f
}

/// The elements of a model with their stiffness; elements of the same shape share it.
pub(crate) struct Plates<'a> {
    am: &'a AnalyticalModel,
    kinds: Vec<Vec<f64>>,
    kind: Vec<usize>,
}

impl<'a> Plates<'a> {
    pub(crate) fn new(am: &'a AnalyticalModel) -> Self {
        let mut index: HashMap<(usize, Vec<i64>), usize> = HashMap::new();
        let mut kinds = vec![];
        let kind = am
            .plates
            .iter()
            .map(|e| {
                let p = corners(am, e);
                // to the nanometre
                let key = p
                    .iter()
                    .flat_map(|q| [q.0 - p[0].0, q.1 - p[0].1])
                    .map(|v| (v * 1e9).round() as i64)
                    .collect();
                *index.entry((e.slab, key)).or_insert_with(|| {
                    kinds.push(
                        am.slabs[e.slab]
                            .plate
                            .map_or(vec![0.0; 36 * p.len() * p.len()], |m| stiffness(&p, &m)),
                    );
                    kinds.len() - 1
                })
            })
            .collect();
        Self { am, kinds, kind }
    }

    /// The equations of an element's degrees of freedom.
    fn dofs(&self, e: usize, eq: &[[Option<usize>; 6]]) -> Vec<Option<usize>> {
        self.am.plates[e]
            .nodes
            .iter()
            .flat_map(|&n| eq[n])
            .collect()
    }

    /// Hands each term of the global stiffness (upper triangle) to `add`.
    pub(crate) fn assemble(
        &self,
        eq: &[[Option<usize>; 6]],
        mut add: impl FnMut(usize, usize, f64),
    ) {
        for e in 0..self.kind.len() {
            let ds = self.dofs(e, eq);
            let k = &self.kinds[self.kind[e]];
            for (i, a) in ds.iter().enumerate() {
                for (j, b) in ds.iter().enumerate() {
                    if let (Some(a), Some(b)) = (a, b)
                        && a <= b
                        && k[i * ds.len() + j] != 0.0
                    {
                        add(*a, *b, k[i * ds.len() + j]);
                    }
                }
            }
        }
    }

    /// The clamped forces of temperature on each element in a combination (empty without any).
    pub(crate) fn thermal(&self, loads: &crate::LoadSet, c: &Combination) -> Vec<Vec<f64>> {
        let mut out = vec![vec![]; self.kind.len()];
        for t in &loads.thermal {
            let f = crate::frame3d::factor(c, &t.case);
            if f == 0.0 {
                continue;
            }
            for (e, o) in self.am.plates.iter().zip(&mut out) {
                let g = &self.am.slabs[e.slab];
                let (true, Some(m)) = (g.element == t.element, g.plate) else {
                    continue;
                };
                let fe = thermal(&corners(self.am, e), &m, t.dt * f, t.dt_y * f);
                if o.is_empty() {
                    *o = fe;
                } else {
                    for (a, b) in o.iter_mut().zip(fe) {
                        *a += b;
                    }
                }
            }
        }
        out
    }

    /// The load of clamped forces `th` and of moved supports `pres` on the free equations.
    pub(crate) fn rhs(
        &self,
        eq: &[[Option<usize>; 6]],
        th: &[Vec<f64>],
        moved: &[bool],
        pres: &[[f64; 6]],
        rhs: &mut [f64],
    ) {
        for (e, plate) in self.am.plates.iter().enumerate() {
            let held = plate.nodes.iter().any(|&n| moved[n]);
            if !held && th[e].is_empty() {
                continue;
            }
            let f = if held {
                self.forces(e, &|n| pres[n], &th[e])
            } else {
                th[e].clone()
            };
            for (d, v) in self.dofs(e, eq).into_iter().zip(f) {
                if let Some(d) = d {
                    rhs[d] -= v;
                }
            }
        }
    }

    /// The forces the joints apply to an element, K·u plus the clamped forces.
    pub(crate) fn forces(&self, e: usize, u: &dyn Fn(usize) -> [f64; 6], th: &[f64]) -> Vec<f64> {
        let ue: Vec<f64> = self.am.plates[e].nodes.iter().flat_map(|&n| u(n)).collect();
        let k = &self.kinds[self.kind[e]];
        let mut f: Vec<f64> = k
            .chunks(ue.len())
            .map(|row| row.iter().zip(&ue).map(|(a, b)| a * b).sum())
            .collect();
        for (a, b) in f.iter_mut().zip(th) {
            *a += b;
        }
        f
    }
}

fn corners(am: &AnalyticalModel, e: &Plate) -> Vec<(f64, f64)> {
    e.nodes.iter().map(|&n| plan(am, n)).collect()
}

// --------------------------------------------------------------------------------- results

/// A joint on a grid line, on one side of it: its band along the line, and the moments (top and
/// bottom reinforcement) and shear per metre there.
struct OnLine {
    from: f64,
    to: f64,
    pos: f64,
    neg: f64,
    v: f64,
}

/// The rows of every slab in one combination, one per direction: the design moments and shears
/// per metre and the deflection, as [`grillage::aggregate`] gives them for the strips.
pub(crate) fn rows(
    am: &AnalyticalModel,
    c: &Combination,
    forces: &[Vec<f64>],
    u: &dyn Fn(usize) -> [f64; 6],
) -> Vec<MemberResult> {
    let mut of_slab: Vec<Vec<usize>> = vec![vec![]; am.slabs.len()];
    for (i, p) in am.plates.iter().enumerate() {
        of_slab[p.slab].push(i);
    }
    let mut out = vec![];
    for (g, list) in am.slabs.iter().zip(&of_slab) {
        let Some(m) = g.plate else {
            continue;
        };
        let twist = twist(am, list, &m, u);
        for dir in [StripDir::X, StripDir::Y] {
            let (pos, neg, v) = design(am, g, list, forces, &twist, dir);
            let (deflection, span) = deflection(am, g, list, u, dir);
            out.push(MemberResult {
                element: g.element,
                combination: c.name.clone(),
                limit_state: c.limit_state,
                n: 0.0,
                v_max: v,
                m_max: if pos >= -neg { pos } else { neg },
                deflection,
                length: span,
                m_pos: pos,
                m_neg: neg,
                m_minor: 0.0,
                v_minor: 0.0,
                stations: vec![],
                strip: Some(StripInfo {
                    dir,
                    width: 1.0,
                    span,
                    offset: 0.0,
                    shell: true,
                }),
            });
        }
    }
    out
}

/// |mxy| at the joints of a slab: the mean of its elements' there, by area.
fn twist(
    am: &AnalyticalModel,
    list: &[usize],
    m: &PlateProps,
    u: &dyn Fn(usize) -> [f64; 6],
) -> HashMap<usize, f64> {
    let mut sum: HashMap<usize, (f64, f64)> = HashMap::new();
    for &i in list {
        let e = &am.plates[i];
        let p = corners(am, e);
        let a = grillage::area(&p);
        let natural: &[(f64, f64)] = if p.len() == 4 {
            &[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        } else {
            &[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)]
        };
        let ue: Vec<f64> = e.nodes.iter().flat_map(|&n| u(n)).collect();
        for (&n, &(r, s)) in e.nodes.iter().zip(natural) {
            let k: f64 = at(&p, r, s, 1.0).curvature()[2]
                .iter()
                .zip(&ue)
                .map(|(a, b)| a * b)
                .sum();
            let x = sum.entry(n).or_default();
            x.0 += a * m.bending() * (1.0 - m.poisson) / 2.0 * k;
            x.1 += a;
        }
    }
    sum.into_iter()
        .map(|(n, (m, a))| (n, (m / a).abs()))
        .collect()
}

/// The largest sagging and hogging design moments and shear per metre of a slab in a direction.
fn design(
    am: &AnalyticalModel,
    g: &SlabGrid,
    list: &[usize],
    forces: &[Vec<f64>],
    twist: &HashMap<usize, f64>,
    dir: StripDir,
) -> (f64, f64, f64) {
    let along = |p: (f64, f64)| if dir == StripDir::X { p.0 } else { p.1 };
    let across = |p: (f64, f64)| if dir == StripDir::X { p.1 } else { p.0 };
    let lines = if dir == StripDir::X { &g.xs } else { &g.ys };
    let line_of = |v: f64| {
        let k = lines.partition_point(|x| *x < v - 1e-4);
        (k < lines.len() && (lines[k] - v).abs() <= 1e-4).then_some(k)
    };
    // by line and side: at each joint, its band and the resultant moment and shear
    type Joints = BTreeMap<usize, (f64, f64, f64, f64)>;
    let mut at: BTreeMap<(usize, bool), Joints> = BTreeMap::new();
    for &i in list {
        let e = &am.plates[i];
        let p = corners(am, e);
        let centre = p.iter().map(|q| along(*q)).sum::<f64>() / p.len() as f64;
        for (k, &n) in e.nodes.iter().enumerate() {
            let Some(line) = line_of(along(p[k])) else {
                continue;
            };
            let after = centre > lines[line];
            let here = across(p[k]);
            let f = &forces[i][6 * k..6 * k + 6];
            // the moment that sags the slab, from the forces on the part beyond the line:
            // moments turn about +Y for X, −X for Y
            let m = if dir == StripDir::X { f[4] } else { -f[3] };
            let m = if after { m } else { -m };
            let x = at
                .entry((line, after))
                .or_default()
                .entry(n)
                .or_insert((here, here, 0.0, 0.0));
            x.2 += m;
            x.3 += f[2];
            // half of the element's side along the line, if it has one
            for q in &p {
                if (along(*q) - along(p[k])).abs() <= 1e-4 {
                    let mid = (here + across(*q)) / 2.0;
                    x.0 = x.0.min(mid);
                    x.1 = x.1.max(mid);
                }
            }
        }
    }
    let (mut pos, mut neg, mut shear) = (0.0f64, 0.0f64, 0.0f64);
    for joints in at.values() {
        let list: Vec<OnLine> = joints
            .iter()
            .filter(|(_, x)| x.1 - x.0 > 1e-6)
            .map(|(n, &(from, to, m, v))| {
                let w = to - from;
                let t = twist.get(n).copied().unwrap_or(0.0);
                OnLine {
                    from,
                    to,
                    pos: (m / w + t).max(0.0),
                    neg: (m / w - t).min(0.0),
                    v: v / w,
                }
            })
            .collect();
        for c in &list {
            let mid = (c.from + c.to) / 2.0;
            let (lo, hi) = (mid - AVERAGING_WIDTH / 2.0, mid + AVERAGING_WIDTH / 2.0);
            let mut s = [0.0; 4];
            for q in &list {
                let w = (hi.min(q.to) - lo.max(q.from)).max(0.0);
                s[0] += q.pos * w;
                s[1] += q.neg * w;
                s[2] += q.v * w;
                s[3] += w;
            }
            pos = pos.max(s[0] / s[3]);
            neg = neg.min(s[1] / s[3]);
            shear = shear.max((s[2] / s[3]).abs());
        }
    }
    (pos, neg, shear)
}

/// The largest deflection of the slab's grid lines from the chord between their ends, with the
/// length of the line: the one with the largest ratio of the two.
fn deflection(
    am: &AnalyticalModel,
    g: &SlabGrid,
    list: &[usize],
    u: &dyn Fn(usize) -> [f64; 6],
    dir: StripDir,
) -> (f64, f64) {
    let lines = if dir == StripDir::X { &g.ys } else { &g.xs };
    let mut joints: Vec<usize> = list
        .iter()
        .flat_map(|&i| am.plates[i].nodes.iter().copied())
        .collect();
    joints.sort_unstable();
    joints.dedup();
    let mut worst = (0.0, 0.0);
    for &c in lines {
        for (a, b) in grillage::intervals(&g.outline, c, dir == StripDir::X) {
            let mut on: Vec<(f64, f64)> = joints
                .iter()
                .filter_map(|&n| {
                    let p = plan(am, n);
                    let (s, o) = if dir == StripDir::X { p } else { (p.1, p.0) };
                    ((o - c).abs() <= 1e-4 && s >= a - 1e-4 && s <= b + 1e-4).then(|| (s, u(n)[2]))
                })
                .collect();
            on.sort_by(|x, y| x.0.total_cmp(&y.0));
            let (Some(&(s0, w0)), Some(&(s1, w1))) = (on.first(), on.last()) else {
                continue;
            };
            let l = s1 - s0;
            if l <= 1e-6 {
                continue;
            }
            let d = on
                .iter()
                .map(|(s, w)| (w - w0 - (w1 - w0) * (s - s0) / l).abs())
                .fold(0.0, f64::max);
            if worst.1 == 0.0 || d / l > worst.0 / worst.1 {
                worst = (d, l);
            }
        }
    }
    worst
}

#[cfg(test)]
mod tests {
    use core_bim::{Element, ElementKind, LimitState, SectionProperties};

    use super::*;
    use crate::frame3d::FrameSolver;
    use crate::{AnalysisResults, LoadSet, NodalForce, Solver, ThermalAction};

    const PROPS: PlateProps = PlateProps {
        thickness: 0.15,
        e_modulus: 30e9,
        poisson: 0.2,
        thermal_expansion: 1e-5,
    };

    /// A slab at z = 0 with this outline, its joints supported where `held` says.
    fn plate(outline: &[(f64, f64)], snap: &[(f64, f64)]) -> AnalyticalModel {
        let t = PROPS.thickness;
        let slab = Element {
            member_type: None,
            id: core_bim::Id::new(),
            name: Some("S1".into()),
            level: None,
            material: core_bim::MaterialRef {
                family: core_bim::MaterialFamily::Concrete,
                grade: "C30".into(),
            },
            kind: ElementKind::Slab {
                outline: outline.iter().map(|p| Point3::new(p.0, p.1, 0.0)).collect(),
                thickness: t,
            },
            ext: Default::default(),
        };
        let props = MemberProperties {
            section: SectionProperties {
                area: t,
                depth: t,
                width: 1.0,
                ..Default::default()
            },
            e_modulus: PROPS.e_modulus,
            unit_weight: 25e3,
            thermal_expansion: PROPS.thermal_expansion,
        };
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        // joints of others in the slab's plane, on its grid or not
        for p in snap {
            am.node_at(Point3::new(p.0, p.1, 0.0), &tol);
        }
        grillage::add_slab(&mut am, &slab, &props, &tol, &[], SlabModel::Shell).unwrap();
        mesh(&mut am, &tol);
        am
    }

    fn support(am: &mut AnalyticalModel, held: impl Fn(f64, f64) -> bool) {
        for n in &mut am.nodes {
            n.support = held(n.position.x, n.position.y);
        }
    }

    fn solve(
        am: &AnalyticalModel,
        q: f64,
        pinned: bool,
        thermal: Option<(f64, f64)>,
    ) -> AnalysisResults {
        let mut loads = LoadSet::new();
        for (p, a) in &am.slabs[0].nodes {
            loads.nodal.push(NodalForce {
                position: *p,
                case: "Q".into(),
                force: [0.0, 0.0, -q * a],
                moment: [0.0; 3],
            });
        }
        if let Some((dt, dt_y)) = thermal {
            loads.thermal.push(ThermalAction {
                element: am.slabs[0].element,
                case: "Q".into(),
                dt,
                dt_y,
                dt_z: 0.0,
            });
        }
        let combo = Combination {
            name: "c".into(),
            limit_state: LimitState::Uls,
            factors: vec![("Q".into(), 1.0)],
        };
        let r = FrameSolver {
            pinned_bases: pinned,
            ..Default::default()
        }
        .solve(am, &loads, &[combo]);
        assert!(!r.members.is_empty(), "{:?}", r.warnings);
        r
    }

    fn row(r: &AnalysisResults, dir: StripDir) -> &MemberResult {
        let mut found = r.members.iter().filter(|m| m.strip.unwrap().dir == dir);
        let first = found.next().unwrap();
        assert!(found.next().is_none(), "one row per direction");
        assert!(first.strip.unwrap().shell);
        first
    }

    fn uz(r: &AnalysisResults, x: f64, y: f64) -> f64 {
        r.nodes
            .iter()
            .find(|n| (n.position.x - x).hypot(n.position.y - y) < 1e-6)
            .unwrap()
            .u[2]
    }

    fn close(a: f64, b: f64, rel: f64) {
        assert!((a - b).abs() <= rel * b.abs(), "{a} vs {b}");
    }

    fn area_of(am: &AnalyticalModel) -> f64 {
        am.plates
            .iter()
            .map(|e| grillage::area(&corners(am, e)))
            .sum()
    }

    const QUAD: [(f64, f64); 4] = [(0.0, 0.0), (0.6, 0.0), (0.6, 0.4), (0.0, 0.4)];
    const TRI: [(f64, f64); 3] = [(0.1, 0.0), (0.7, 0.2), (0.2, 0.5)];

    /// An element moved as a rigid body takes no forces, and is symmetric.
    #[test]
    fn rigid_motions_are_free() {
        for p in [&QUAD[..], &TRI[..]] {
            let k = stiffness(p, &PROPS);
            let n = 6 * p.len();
            let top = k.iter().fold(0.0f64, |a, v| a.max(v.abs()));
            for i in 0..n {
                for j in 0..n {
                    assert!((k[i * n + j] - k[j * n + i]).abs() < 1e-9 * top);
                }
            }
            for m in 0..6 {
                let u: Vec<f64> = p
                    .iter()
                    .flat_map(|&(x, y)| match m {
                        3 => [0.0, 0.0, y, 1.0, 0.0, 0.0],
                        4 => [0.0, 0.0, -x, 0.0, 1.0, 0.0],
                        5 => [-y, x, 0.0, 0.0, 0.0, 1.0],
                        d => std::array::from_fn(|i| if i == d { 1.0 } else { 0.0 }),
                    })
                    .collect();
                for row in k.chunks(n) {
                    let f: f64 = row.iter().zip(&u).map(|(a, b)| a * b).sum();
                    assert!(f.abs() < 1e-8 * top, "motion {m}: {f}");
                }
            }
        }
    }

    /// Patch test: a state of constant curvature (all three) with no shear is exact in
    /// both elements, w = −(κx·x² + κy·y² + κxy·x·y)/2.
    #[test]
    fn constant_curvature_is_exact() {
        let (kx, ky, kxy) = (1e-3, -4e-4, 7e-4);
        for p in [&QUAD[..], &TRI[..]] {
            let u: Vec<f64> = p
                .iter()
                .flat_map(|&(x, y)| {
                    let w = -(kx * x * x + ky * y * y + kxy * x * y) / 2.0;
                    let (bx, by) = (kx * x + kxy * y / 2.0, ky * y + kxy * x / 2.0);
                    [0.0, 0.0, w, -by, bx, 0.0]
                })
                .collect();
            let k = stiffness(p, &PROPS);
            let energy: f64 = k
                .chunks(u.len())
                .zip(&u)
                .map(|(row, a)| a * row.iter().zip(&u).map(|(k, b)| k * b).sum::<f64>())
                .sum();
            let nu = PROPS.poisson;
            let density = PROPS.bending()
                * (kx * kx + ky * ky + 2.0 * nu * kx * ky + (1.0 - nu) / 2.0 * kxy * kxy);
            close(energy, density * grillage::area(p), 1e-6);
        }
    }

    /// Square plate, uniform load (Timoshenko & Woinowsky-Krieger, tables 8 and 35): simply
    /// supported w = 0.00406·q·a⁴/D and M = 0.0368·(1 + ν)·q·a²; clamped w = 0.00126·q·a⁴/D and
    /// 0.0513·q·a² at the middle of the sides.
    #[test]
    fn square_plates() {
        let (a, q) = (6.0, 10e3);
        let mut am = plate(&[(0.0, 0.0), (a, 0.0), (a, a), (0.0, a)], &[]);
        assert!(am.plates.iter().all(|p| p.nodes.len() == 4));
        let edge = |x: f64, y: f64| x.min(y).min(a - x).min(a - y).abs() < 1e-6;
        support(&mut am, edge);
        let w = q * a.powi(4) / PROPS.bending();
        let r = solve(&am, q, true, None);
        close(-uz(&r, a / 2.0, a / 2.0), 0.00406 * w, 0.02);
        let (x, y) = (row(&r, StripDir::X), row(&r, StripDir::Y));
        close(x.m_pos, 0.0368 * 1.2 * q * a * a, 0.04);
        close(x.m_pos, y.m_pos, 1e-6);
        close(x.deflection, 0.00406 * w, 0.02);
        close(x.length, a, 1e-9);
        // the supports carry the whole load
        let up: f64 = r.reactions.iter().map(|r| r.f[2]).sum();
        close(up, q * a * a, 1e-6);

        let r = solve(&am, q, false, None);
        close(-uz(&r, a / 2.0, a / 2.0), 0.00126 * w, 0.03);
        close(-row(&r, StripDir::X).m_neg, 0.0513 * q * a * a, 0.06);
    }

    /// Supported along two sides with free ones, a slab bends as a beam: M = q·L²/8.
    #[test]
    fn one_way_slab() {
        let (l, b, q) = (5.0, 2.0, 8e3);
        let mut am = plate(&[(0.0, 0.0), (l, 0.0), (l, b), (0.0, b)], &[]);
        support(&mut am, |x, _| x < 1e-6 || x > l - 1e-6);
        let r = solve(&am, q, true, None);
        close(row(&r, StripDir::X).m_pos, q * l * l / 8.0, 0.03);
        // between a beam and cylindrical bending, which Poisson's effect makes stiffer
        let w = 5.0 * q * l.powi(4) / 384.0;
        let ei = PROPS.e_modulus * PROPS.thickness.powi(3) / 12.0;
        let mid = -uz(&r, l / 2.0, b / 2.0);
        assert!(
            mid < 1.005 * w / ei && mid > 0.995 * w / PROPS.bending(),
            "{mid}"
        );
    }

    /// The same simply supported square turned by 45°: its sides cut the cells, and the
    /// triangles there keep the deflection at the centre.
    #[test]
    fn oblique_edges() {
        let (a, q) = (6.0, 10e3);
        let h = a / 2f64.sqrt();
        let mut am = plate(&[(0.0, -h), (h, 0.0), (0.0, h), (-h, 0.0)], &[(0.0, 0.0)]);
        assert!(am.plates.iter().any(|p| p.nodes.len() == 3));
        assert!(am.warnings.is_empty(), "{:?}", am.warnings);
        close(area_of(&am), a * a, 1e-9);
        // on the edge, vertically only: a joint fixed in plan would clamp the oblique edge
        support(&mut am, |x, y| x.abs() + y.abs() > h - 1e-6);
        let r = solve(&am, q, true, None);
        close(
            -uz(&r, 0.0, 0.0),
            0.00406 * q * a.powi(4) / PROPS.bending(),
            0.04,
        );
    }

    /// Joints off the grid lines (inside a cell and on its side) become corners of triangles,
    /// and an L-shaped slab is covered whole.
    #[test]
    fn joints_off_the_grid_join_the_elements() {
        let am = plate(
            &[
                (0.0, 0.0),
                (6.0, 0.0),
                (6.0, 3.0),
                (3.0, 3.0),
                (3.0, 5.0),
                (0.0, 5.0),
            ],
            &[(1.7, 1.3), (0.5, 0.7), (3.0, 3.2), (5.77, 2.91)],
        );
        assert!(am.warnings.is_empty(), "{:?}", am.warnings);
        close(area_of(&am), 24.0, 1e-9);
        for n in 0..4 {
            assert!(am.plates.iter().any(|p| p.nodes.contains(&n)), "joint {n}");
        }
        // no joint lies on the side of an element without being its corner
        for e in &am.plates {
            let p = corners(&am, e);
            for n in am.nodes.iter().filter(|n| !e.nodes.contains(&n.index)) {
                assert!(!grillage::inside((n.position.x, n.position.y), &p));
            }
        }
    }

    /// Temperature: a clamped slab with a gradient takes M = D·(1 + ν)·α·ΔT/t with no
    /// deflection; free to expand, a uniform change gives α·ΔT·L and no moment.
    #[test]
    fn temperature() {
        let mut am = plate(&[(0.0, 0.0), (4.0, 0.0), (4.0, 3.0), (0.0, 3.0)], &[]);
        support(&mut am, |x, y| {
            x.min(y).min(4.0 - x).min(3.0 - y).abs() < 1e-6
        });
        let r = solve(&am, 0.0, false, Some((0.0, 10.0)));
        let m = PROPS.bending() * 1.2 * 1e-5 * 10.0 / PROPS.thickness;
        // the hot face is compressed: hot on top, the slab sags at its clamped sides
        close(row(&r, StripDir::X).m_pos, m, 1e-6);
        assert!(uz(&r, 2.0, 1.5).abs() < 1e-12);

        support(&mut am, |x, y| x.abs() < 1e-6 && y.abs() < 1e-6);
        let r = solve(&am, 0.0, false, Some((20.0, 0.0)));
        let far = r
            .nodes
            .iter()
            .find(|n| n.position.x > 4.0 - 1e-6 && n.position.y > 3.0 - 1e-6)
            .unwrap();
        // about the corner held against rotation, by the weak drilling spring
        close(far.u[0], 1e-5 * 20.0 * 4.0, 1e-3);
        close(far.u[1], 1e-5 * 20.0 * 3.0, 1e-3);
        assert!(row(&r, StripDir::X).m_pos.abs() < 1.0);
    }
}
