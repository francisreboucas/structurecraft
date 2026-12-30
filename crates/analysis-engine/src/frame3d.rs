//! Linear 3D frame solver (direct stiffness method).
//!
//! - Euler–Bernoulli frame elements with 6 DOF per node (axial, two bending planes, torsion).
//! - Uniform line loads (gravity, global −Z) become fixed-end forces; combinations are solved
//!   directly (one factorization, one solve per combination).
//! - Member loads (RFC 0008: point forces and moments, partial and linearly varying loads, in
//!   global or local axes) become the work-equivalent nodal forces of each piece's shape
//!   functions — the clamped-end reactions of an Euler–Bernoulli element. A force or moment at
//!   an interior split node is applied to that node. Stations are added on both sides of
//!   concentrated loads, at the ends of distributed ones and where the shear vanishes, so peaks
//!   and jumps are exact in the results and the diagrams.
//! - Temperature (RFC 0008): a uniform change gives the clamped axial force E·A·α·ΔT, a
//!   difference across the depth or width the clamped moments E·I·α·ΔT/h; they join the
//!   fixed-end forces of every piece, so releases and supports decide what is left.
//! - Supports: the column bases found by [`crate::derive`], fixed, pinned or on springs.
//!   Imposed displacements (RFC 0008) move a rigid base degree of freedom by their value
//!   (the right-hand side loses K_fr·u_r) or the ground end of a spring (k·δ is added).
//! - A node lying inside another member splits it for analysis, so beams framing into beams
//!   are connected; results are gathered back per physical member.
//! - End releases (hinges) by static condensation of the element; braces are pinned by
//!   default. The section rotation turns the local axes about the member axis.
//! - The stiffness matrix is sparse: the nodes are put in minimum-degree order and it is
//!   factored as a supernodal LDLᵀ (`sparse.rs`), so slabs (a grillage of strips each)
//!   cost what their own entries cost, not a band as wide as a floor; models whose
//!   factorization would cost too much are solved by block-Jacobi conjugate gradients.
//! - Second order (`second_order`, P-Delta): each combination is solved again with the
//!   geometric stiffness of the axial forces of its last solution until the displacements
//!   settle (as femr's P-Delta solver); loads beyond the elastic critical load are reported.
//! - Rotations with no stiffness (e.g. a beam spinning about
//!   its own axis on pins) are restrained with a warning; a translation with no stiffness is a
//!   mechanism and stops the analysis.
//!
//! Local axes: x along the member; y is the section depth direction (for non-vertical members
//! the projection of global Z, for vertical members global Y), z = x × y. Strong-axis bending
//! (displacement along y, moment about z) uses `i_major`.

// Matrix code indexes several arrays with the same counters; ranges read clearer here.
#![allow(clippy::needless_range_loop)]

use std::collections::{BTreeMap, HashMap};

use core_bim::{Combination, Id, LimitState, MemberKind};

use crate::shell::Plates;
use crate::sparse::{Factor, Sparse, min_degree};
use crate::{
    AT, ActionKind, AnalysisResults, AnalyticalModel, Bar, LoadSet, MemberResult, NodeResult,
    Solver, Station, SupportReaction,
};

/// Stations per analysis element (including both ends).
const STATIONS: usize = 9;

#[derive(Default)]
pub struct FrameSolver {
    /// Pinned column bases (translations restrained) instead of fixed.
    pub pinned_bases: bool,
    /// Second-order analysis (P-Delta): each combination is solved again with the geometric
    /// stiffness of the axial forces it causes until the displacements settle.
    pub second_order: bool,
}

/// Iterations of the P-Delta analysis of a combination, and the relative change of the
/// displacements at which it has converged (as femr's P-Delta solver).
const PDELTA_ITERATIONS: usize = 20;
const PDELTA_TOL: f64 = 1e-6;

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    [a[0] / l, a[1] / l, a[2] / l]
}

/// Rotation matrix rows: local x, y, z in global coordinates. `rotation` (degrees) turns the
/// section about x (counterclockwise looking from the end towards the start).
pub(crate) fn local_axes(a: V3, b: V3, rotation: f64) -> [V3; 3] {
    let x = norm(sub(b, a));
    let up = [0.0, 0.0, 1.0];
    let proj = sub(up, [x[0] * x[2], x[1] * x[2], x[2] * x[2]]);
    let y0 = if dot(proj, proj) < 1e-12 {
        [0.0, 1.0, 0.0]
    } else {
        norm(proj)
    };
    let z0 = cross(x, y0);
    let (s, c) = rotation.to_radians().sin_cos();
    let y = [
        y0[0] * c + z0[0] * s,
        y0[1] * c + z0[1] * s,
        y0[2] * c + z0[2] * s,
    ];
    let z = cross(x, y);
    [x, y, z]
}

/// Torsion constant: the section's own when known (catalog format 2, parametric sections),
/// else thin-walled I shape (flange thickness from the area) or rectangle.
fn torsion_constant(bar: &Bar) -> f64 {
    let s = &bar.props.section;
    // grillage strips: half the strip's own constant, b·t³/6, so the two directions together
    // give the plate's torsional rigidity (Hambly)
    if bar.strip.is_some() {
        return s.width * s.depth.powi(3) / 6.0;
    }
    if let Some(j) = s.torsion_constant {
        return j;
    }
    match s.web_thickness {
        Some(tw) if s.width > tw => {
            let tf = ((s.area - s.depth * tw) / (2.0 * (s.width - tw))).clamp(0.002, s.depth / 4.0);
            (2.0 * s.width * tf.powi(3) + (s.depth - 2.0 * tf) * tw.powi(3)) / 3.0
        }
        _ => {
            let (b, h) = (s.width.min(s.depth), s.width.max(s.depth));
            (1.0 / 3.0 - 0.21 * b / h * (1.0 - (b / h).powi(4) / 12.0)) * h * b.powi(3)
        }
    }
}

/// Section and material constants of an analysis element.
#[derive(Clone, Copy)]
pub(crate) struct Stiff {
    pub(crate) ea: f64,
    pub(crate) eiy: f64,
    pub(crate) eiz: f64,
    pub(crate) gj: f64,
}

fn stiffness(bar: &Bar) -> Stiff {
    let p = &bar.props;
    let e = p.e_modulus;
    // Poisson's ratio: steel 0.3, concrete 0.2 (by modulus)
    let nu = if e > 100e9 { 0.3 } else { 0.2 };
    let g = e / (2.0 * (1.0 + nu));
    Stiff {
        ea: e * p.section.area,
        eiy: e * p.section.i_minor,
        eiz: e * p.section.i_major,
        gj: g * torsion_constant(bar),
    }
}

/// 12 × 12 local stiffness matrix.
pub(crate) fn k_local(s: Stiff, l: f64) -> [[f64; 12]; 12] {
    let mut k = [[0.0; 12]; 12];
    let mut set = |i: usize, j: usize, v: f64| {
        k[i][j] = v;
        k[j][i] = v;
    };
    let (l2, l3) = (l * l, l * l * l);
    set(0, 0, s.ea / l);
    set(0, 6, -s.ea / l);
    set(6, 6, s.ea / l);
    // bending about z (v, θz)
    set(1, 1, 12.0 * s.eiz / l3);
    set(1, 5, 6.0 * s.eiz / l2);
    set(1, 7, -12.0 * s.eiz / l3);
    set(1, 11, 6.0 * s.eiz / l2);
    set(5, 5, 4.0 * s.eiz / l);
    set(5, 7, -6.0 * s.eiz / l2);
    set(5, 11, 2.0 * s.eiz / l);
    set(7, 7, 12.0 * s.eiz / l3);
    set(7, 11, -6.0 * s.eiz / l2);
    set(11, 11, 4.0 * s.eiz / l);
    // bending about y (w, θy)
    set(2, 2, 12.0 * s.eiy / l3);
    set(2, 4, -6.0 * s.eiy / l2);
    set(2, 8, -12.0 * s.eiy / l3);
    set(2, 10, -6.0 * s.eiy / l2);
    set(4, 4, 4.0 * s.eiy / l);
    set(4, 8, 6.0 * s.eiy / l2);
    set(4, 10, 2.0 * s.eiy / l);
    set(8, 8, 12.0 * s.eiy / l3);
    set(8, 10, 6.0 * s.eiy / l2);
    set(10, 10, 4.0 * s.eiy / l);
    // torsion
    set(3, 3, s.gj / l);
    set(3, 9, -s.gj / l);
    set(9, 9, s.gj / l);
    k
}

/// Fixed-end forces (applied by the supports on a clamped member) of a uniform local load.
fn fixed_end(q: V3, l: f64) -> [f64; 12] {
    let (qx, qy, qz) = (q[0], q[1], q[2]);
    let mut f = [0.0; 12];
    f[0] = -qx * l / 2.0;
    f[6] = -qx * l / 2.0;
    f[1] = -qy * l / 2.0;
    f[5] = -qy * l * l / 12.0;
    f[7] = -qy * l / 2.0;
    f[11] = qy * l * l / 12.0;
    f[2] = -qz * l / 2.0;
    f[4] = qz * l * l / 12.0;
    f[8] = -qz * l / 2.0;
    f[10] = -qz * l * l / 12.0;
    f
}

/// Fixed-end forces (applied by the supports on a clamped element) of a temperature change:
/// `dt` uniform, `dt_y` across the depth `h` (+y face minus −y face) and `dt_z` across the
/// width `b` (+z face minus −z face). A clamped element warmed uniformly is compressed by
/// N = E·A·α·dt; a linear gradient gives a constant moment, Mz = E·Iz·α·dt_y/h (sagging, the
/// warmer +y face in compression) and My = −E·Iy·α·dt_z/b, with no shear and no deflection.
fn thermal_fixed_end(s: Stiff, alpha: f64, (h, b): (f64, f64), dt: V3) -> [f64; 12] {
    let mut f = [0.0; 12];
    let n = s.ea * alpha * dt[0];
    f[0] = n;
    f[6] = -n;
    if h > 0.0 {
        let mz = s.eiz * alpha * dt[1] / h;
        f[5] = -mz;
        f[11] = mz;
    }
    if b > 0.0 {
        let my = -s.eiy * alpha * dt[2] / b;
        f[4] = -my;
        f[10] = my;
    }
    f
}

fn add12(a: &[f64; 12], b: &[f64; 12]) -> [f64; 12] {
    let mut out = *a;
    for i in 0..12 {
        out[i] += b[i];
    }
    out
}

/// Three-point Gauss–Legendre rule on [-1, 1]: exact for polynomials up to degree 5.
pub(crate) const GAUSS3: [(f64, f64); 3] = [
    (-0.774_596_669_241_483_4, 5.0 / 9.0),
    (0.0, 8.0 / 9.0),
    (0.774_596_669_241_483_4, 5.0 / 9.0),
];

/// Member loads on one analysis element in its local axes (RFC 0008), positions from the
/// element's start: forces and moments at a point, and loads varying linearly between two
/// points (local intensities at both ends).
#[derive(Debug, Default, Clone)]
pub(crate) struct PieceLoads {
    pub forces: Vec<(f64, V3)>,
    pub moments: Vec<(f64, V3)>,
    pub dists: Vec<(f64, f64, V3, V3)>,
}

impl PieceLoads {
    pub fn is_empty(&self) -> bool {
        self.forces.is_empty() && self.moments.is_empty() && self.dists.is_empty()
    }
}

/// Cubic Hermite shape functions of a beam element (deflection at ξ = x/l from the end
/// displacements and rotations) and their slopes d/dx.
pub(crate) fn hermite(xi: f64, l: f64) -> ([f64; 4], [f64; 4]) {
    let (x2, x3) = (xi * xi, xi * xi * xi);
    (
        [
            1.0 - 3.0 * x2 + 2.0 * x3,
            l * (xi - 2.0 * x2 + x3),
            3.0 * x2 - 2.0 * x3,
            l * (-x2 + x3),
        ],
        [
            (-6.0 * xi + 6.0 * x2) / l,
            1.0 - 4.0 * xi + 3.0 * x2,
            (6.0 * xi - 6.0 * x2) / l,
            -2.0 * xi + 3.0 * x2,
        ],
    )
}

/// Adds the work-equivalent nodal forces of a local force `p` at `x` (shape functions: linear
/// axially, cubic Hermite in bending; θy = −dw/dx).
fn equivalent_force(eq: &mut [f64; 12], l: f64, x: f64, p: V3) {
    let xi = x / l;
    let (n, _) = hermite(xi, l);
    eq[0] += (1.0 - xi) * p[0];
    eq[6] += xi * p[0];
    eq[1] += n[0] * p[1];
    eq[5] += n[1] * p[1];
    eq[7] += n[2] * p[1];
    eq[11] += n[3] * p[1];
    eq[2] += n[0] * p[2];
    eq[4] -= n[1] * p[2];
    eq[8] += n[2] * p[2];
    eq[10] -= n[3] * p[2];
}

/// Adds the work-equivalent nodal forces of a local moment `m` at `x`: the work of a moment is
/// m times the rotation there (torsion linear, bending the slope of the Hermite shape).
fn equivalent_moment(eq: &mut [f64; 12], l: f64, x: f64, m: V3) {
    let xi = x / l;
    let (_, d) = hermite(xi, l);
    eq[3] += (1.0 - xi) * m[0];
    eq[9] += xi * m[0];
    // about z: θz = dv/dx
    eq[1] += d[0] * m[2];
    eq[5] += d[1] * m[2];
    eq[7] += d[2] * m[2];
    eq[11] += d[3] * m[2];
    // about y: θy = −dw/dx
    eq[2] -= d[0] * m[1];
    eq[4] += d[1] * m[1];
    eq[8] -= d[2] * m[1];
    eq[10] += d[3] * m[1];
}

/// Intensity at `x` of a load varying linearly from `q1` at `x1` to `q2` at `x2`.
fn lerp3(x1: f64, x2: f64, q1: V3, q2: V3, x: f64) -> V3 {
    let t = if x2 > x1 { (x - x1) / (x2 - x1) } else { 0.0 };
    [
        q1[0] + (q2[0] - q1[0]) * t,
        q1[1] + (q2[1] - q1[1]) * t,
        q1[2] + (q2[2] - q1[2]) * t,
    ]
}

/// Fixed-end forces (applied by the supports on a clamped element) of member loads: minus their
/// work-equivalent nodal forces, which equal the clamped-end reactions of an Euler–Bernoulli
/// element. Distributed parts are integrated by three-point Gauss–Legendre, exact for a linear
/// load times the cubic shape functions.
pub(crate) fn fixed_end_loads(p: &PieceLoads, l: f64) -> [f64; 12] {
    let mut eq = [0.0; 12];
    if p.is_empty() {
        return eq;
    }
    for (x, f) in &p.forces {
        equivalent_force(&mut eq, l, *x, *f);
    }
    for (x, m) in &p.moments {
        equivalent_moment(&mut eq, l, *x, *m);
    }
    for (x1, x2, q1, q2) in &p.dists {
        let h = (x2 - x1) / 2.0;
        for (g, w) in GAUSS3 {
            let x = x1 + h * (1.0 + g);
            let q = lerp3(*x1, *x2, *q1, *q2, x);
            equivalent_force(&mut eq, l, x, [q[0] * w * h, q[1] * w * h, q[2] * w * h]);
        }
    }
    eq.map(|v| -v)
}

/// Distributes the member actions of a combination over the analysis elements (RFC 0008):
/// a distributed load is clipped to each piece it covers, with the intensity interpolated at the
/// clip points; a force or moment within the model tolerance of an interior split node goes to
/// that node (returned as `(piece starting there, force, moment)` in global components);
/// elsewhere it goes to the piece containing it, the member's ends included.
fn map_actions(
    elems: &[Elem],
    pieces: &[Vec<usize>],
    bar_of: &BTreeMap<Id, usize>,
    loads: &LoadSet,
    c: &Combination,
) -> (Vec<PieceLoads>, Vec<(usize, V3, V3)>) {
    let mut out = vec![PieceLoads::default(); elems.len()];
    let mut at_nodes = vec![];
    for act in &loads.member {
        let f: f64 = c
            .factors
            .iter()
            .filter(|(case, _)| *case == act.case)
            .map(|x| x.1)
            .sum();
        if f == 0.0 {
            continue;
        }
        let Some(ps) = bar_of.get(&act.element).map(|bi| &pieces[*bi]) else {
            continue;
        };
        let Some(&first) = ps.first() else { continue };
        let r = elems[first].r;
        let u = act.direction.unit(&r);
        let along = |k: f64| [u[0] * k, u[1] * k, u[2] * k];
        let local = |v: V3| [dot(r[0], v), dot(r[1], v), dot(r[2], v)];
        let mut point = |a: f64, v: V3, moment: bool| {
            if let Some(&pi) = ps[1..].iter().find(|&&pi| (elems[pi].x0 - a).abs() <= AT) {
                let (fv, mv) = if moment { ([0.0; 3], v) } else { (v, [0.0; 3]) };
                at_nodes.push((pi, fv, mv));
                return;
            }
            let pi = *ps
                .iter()
                .find(|&&pi| a <= elems[pi].x0 + elems[pi].l + AT)
                .unwrap_or(ps.last().expect("a bar has pieces"));
            let e = &elems[pi];
            let x = (a - e.x0).clamp(0.0, e.l);
            if moment {
                out[pi].moments.push((x, local(v)));
            } else {
                out[pi].forces.push((x, local(v)));
            }
        };
        match act.kind {
            ActionKind::Force { a, p } => point(a, along(p * f), false),
            ActionKind::Moment { a, m } => point(a, along(m * f), true),
            ActionKind::Distributed { a, b, q1, q2 } => {
                let q = |x: f64| {
                    let t = if b > a { (x - a) / (b - a) } else { 0.0 };
                    (q1 + (q2 - q1) * t) * f
                };
                for &pi in ps {
                    let e = &elems[pi];
                    let (lo, hi) = (a.max(e.x0), b.min(e.x0 + e.l));
                    if hi - lo > 1e-9 {
                        out[pi].dists.push((
                            lo - e.x0,
                            hi - e.x0,
                            local(along(q(lo))),
                            local(along(q(hi))),
                        ));
                    }
                }
            }
        }
    }
    (out, at_nodes)
}

/// The factor of `case` in a combination.
pub(crate) fn factor(c: &Combination, case: &str) -> f64 {
    c.factors
        .iter()
        .filter(|(k, _)| k == case)
        .map(|x| x.1)
        .sum()
}

/// One analysis element: a whole member or a piece of one split at interior nodes.
pub(crate) struct Elem {
    pub(crate) bar: usize,
    pub(crate) n1: usize,
    pub(crate) n2: usize,
    /// Distance of the element's start from the member's start (m).
    pub(crate) x0: f64,
    pub(crate) l: f64,
    pub(crate) r: [V3; 3],
    pub(crate) s: Stiff,
    /// Released local DOFs (θy = 4/10 minor, θz = 5/11 major at start/end).
    pub(crate) rel: Vec<usize>,
}

/// Solves the small dense system `a x = b` (Gaussian elimination, partial pivoting).
pub(crate) fn solve_small(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Vec<f64> {
    let n = b.len();
    for c in 0..n {
        let p = (c..n)
            .max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs()))
            .unwrap_or(c);
        a.swap(c, p);
        b.swap(c, p);
        let d = a[c][c];
        if d.abs() < 1e-300 {
            continue;
        }
        for r in c + 1..n {
            let f = a[r][c] / d;
            for k in c..n {
                a[r][k] -= f * a[c][k];
            }
            b[r] -= f * b[c];
        }
    }
    let mut x = vec![0.0; n];
    for r in (0..n).rev() {
        let s: f64 = (r + 1..n).map(|k| a[r][k] * x[k]).sum();
        x[r] = if a[r][r].abs() < 1e-300 {
            0.0
        } else {
            (b[r] - s) / a[r][r]
        };
    }
    x
}

/// Static condensation of released DOFs: condensed stiffness and fixed-end forces.
pub(crate) fn condense(
    k: &[[f64; 12]; 12],
    f: &[f64; 12],
    rel: &[usize],
) -> ([[f64; 12]; 12], [f64; 12]) {
    if rel.is_empty() {
        return (*k, *f);
    }
    let krr: Vec<Vec<f64>> = rel
        .iter()
        .map(|&i| rel.iter().map(|&j| k[i][j]).collect())
        .collect();
    let mut kc = *k;
    let mut fc = *f;
    // K_RR⁻¹ · (column j of k restricted to R) for every j, and K_RR⁻¹ f_R
    let inv_f = solve_small(krr.clone(), rel.iter().map(|&i| f[i]).collect());
    for j in 0..12 {
        let x = solve_small(krr.clone(), rel.iter().map(|&i| k[i][j]).collect());
        for i in 0..12 {
            kc[i][j] -= rel.iter().zip(&x).map(|(&r, xr)| k[i][r] * xr).sum::<f64>();
        }
    }
    for i in 0..12 {
        fc[i] -= rel
            .iter()
            .zip(&inv_f)
            .map(|(&r, xr)| k[i][r] * xr)
            .sum::<f64>();
    }
    for &r in rel {
        for j in 0..12 {
            kc[r][j] = 0.0;
            kc[j][r] = 0.0;
        }
        fc[r] = 0.0;
    }
    (kc, fc)
}

/// Rotations at released DOFs from the element's other displacements (zero end moments).
pub(crate) fn recover_released(
    k: &[[f64; 12]; 12],
    f: &[f64; 12],
    rel: &[usize],
    u: &mut [f64; 12],
) {
    if rel.is_empty() {
        return;
    }
    for &r in rel {
        u[r] = 0.0;
    }
    let krr: Vec<Vec<f64>> = rel
        .iter()
        .map(|&i| rel.iter().map(|&j| k[i][j]).collect())
        .collect();
    let rhs: Vec<f64> = rel
        .iter()
        .map(|&i| {
            -(f[i]
                + (0..12)
                    .filter(|j| !rel.contains(j))
                    .map(|j| k[i][j] * u[j])
                    .sum::<f64>())
        })
        .collect();
    for (&r, v) in rel.iter().zip(solve_small(krr, rhs)) {
        u[r] = v;
    }
}

/// The nodes in the cells of a coarse grid, for finding those that lie on a member without
/// going through all of them for every member.
struct NodeCells {
    cells: HashMap<[i64; 3], Vec<usize>>,
    nodes: usize,
}

impl NodeCells {
    /// Side of a cell (m): about a strip of a slab's grillage.
    const CELL: f64 = 0.5;

    fn new(am: &AnalyticalModel) -> Self {
        let mut cells: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
        for n in &am.nodes {
            let p = n.position;
            cells
                .entry([p.x, p.y, p.z].map(Self::cell))
                .or_default()
                .push(n.index);
        }
        Self {
            cells,
            nodes: am.nodes.len(),
        }
    }

    fn cell(v: f64) -> i64 {
        (v / Self::CELL).floor() as i64
    }

    /// The nodes in the cells the box of `a` and `b` (grown by `margin`) touches, in index
    /// order; every node when the box has more cells than there are nodes.
    fn around(&self, a: V3, b: V3, margin: f64) -> Vec<usize> {
        let lo: [i64; 3] = std::array::from_fn(|i| Self::cell(a[i].min(b[i]) - margin));
        let hi: [i64; 3] = std::array::from_fn(|i| Self::cell(a[i].max(b[i]) + margin));
        let count = (0..3).fold(1.0, |n, i| n * (hi[i] - lo[i] + 1) as f64);
        if count > self.nodes as f64 {
            return (0..self.nodes).collect();
        }
        let mut out = vec![];
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    if let Some(list) = self.cells.get(&[x, y, z]) {
                        out.extend_from_slice(list);
                    }
                }
            }
        }
        out.sort_unstable();
        out
    }
}

/// The analysis model in solver form: members split at interior joints into pieces, and the
/// equations of the free degrees of freedom of every joint in minimum-degree order.
pub(crate) struct Disc {
    pub(crate) elems: Vec<Elem>,
    /// Pieces of each bar, in order from its i end.
    pub(crate) pieces: Vec<Vec<usize>>,
    pub(crate) bar_of: BTreeMap<Id, usize>,
    pub(crate) all_bars: BTreeMap<Id, Vec<usize>>,
    pub(crate) nn: usize,
    pub(crate) eq: Vec<[Option<usize>; 6]>,
    pub(crate) used: Vec<bool>,
    pub(crate) neq: usize,
    /// Joint and degree of freedom of each equation.
    pub(crate) who: Vec<(usize, usize)>,
    /// First equation of each joint.
    pub(crate) blocks: Vec<usize>,
}

/// The equations of a set of elements ([`FrameSolver::number`]); the fields are [`Disc`]'s.
pub(crate) struct Equations {
    pub(crate) eq: Vec<[Option<usize>; 6]>,
    pub(crate) used: Vec<bool>,
    pub(crate) neq: usize,
    pub(crate) who: Vec<(usize, usize)>,
    pub(crate) blocks: Vec<usize>,
}

impl FrameSolver {
    pub(crate) fn discretize(&self, am: &AnalyticalModel) -> Disc {
        let pos = |n: usize| -> V3 {
            let p = am.nodes[n].position;
            [p.x, p.y, p.z]
        };
        // ---- split members at interior nodes
        let cells = NodeCells::new(am);
        let mut elems: Vec<Elem> = vec![];
        for (bi, bar) in am.bars.iter().enumerate() {
            let (a, b) = (pos(bar.n1), pos(bar.n2));
            let l = dot(sub(b, a), sub(b, a)).sqrt();
            if l < 1e-9 {
                continue;
            }
            let dir = norm(sub(b, a));
            let mut inner: Vec<(f64, usize)> = cells
                .around(a, b, 1e-3)
                .into_iter()
                .map(|i| &am.nodes[i])
                .filter(|n| n.index != bar.n1 && n.index != bar.n2)
                .filter_map(|n| {
                    let p = pos(n.index);
                    let t = dot(sub(p, a), dir);
                    let off = sub(sub(p, a), [dir[0] * t, dir[1] * t, dir[2] * t]);
                    (t > 1e-6 && t < l - 1e-6 && dot(off, off).sqrt() < 1e-4)
                        .then_some((t, n.index))
                })
                .collect();
            inner.sort_by(|x, y| x.0.total_cmp(&y.0));
            let r = local_axes(a, b, bar.rotation);
            let s = stiffness(bar);
            let mut chain = vec![(0.0, bar.n1)];
            chain.extend(inner);
            chain.push((l, bar.n2));
            let last = chain.len() - 2;
            for (wi, w) in chain.windows(2).enumerate() {
                // releases apply at the member's ends, i.e. the first and last pieces
                let mut rel = vec![];
                if wi == 0 {
                    if bar.releases.start.minor {
                        rel.push(4);
                    }
                    if bar.releases.start.major {
                        rel.push(5);
                    }
                }
                if wi == last {
                    if bar.releases.end.minor {
                        rel.push(10);
                    }
                    if bar.releases.end.major {
                        rel.push(11);
                    }
                }
                elems.push(Elem {
                    bar: bi,
                    n1: w[0].1,
                    n2: w[1].1,
                    x0: w[0].0,
                    l: w[1].0 - w[0].0,
                    r,
                    s,
                    rel,
                });
            }
        }

        // pieces of each bar, in order from its i end
        let mut pieces: Vec<Vec<usize>> = vec![vec![]; am.bars.len()];
        for (i, e) in elems.iter().enumerate() {
            pieces[e.bar].push(i);
        }
        let mut bar_of: BTreeMap<Id, usize> = BTreeMap::new();
        let mut all_bars: BTreeMap<Id, Vec<usize>> = BTreeMap::new();
        for (bi, b) in am.bars.iter().enumerate() {
            if b.strip.is_none() {
                bar_of.entry(b.element).or_insert(bi);
            }
            all_bars.entry(b.element).or_default().push(bi);
        }

        let nn = am.nodes.len();
        let Equations {
            eq,
            used,
            neq,
            who,
            blocks,
        } = self.number(am, &elems);
        Disc {
            elems,
            pieces,
            bar_of,
            all_bars,
            nn,
            eq,
            used,
            neq,
            who,
            blocks,
        }
    }

    /// The equations of the free degrees of freedom of the joints `elems` meet at, in
    /// minimum-degree joint order; the supports restrain theirs.
    pub(crate) fn number(&self, am: &AnalyticalModel, elems: &[Elem]) -> Equations {
        let nn = am.nodes.len();
        let mut links: Vec<(usize, usize)> = elems.iter().map(|e| (e.n1, e.n2)).collect();
        // the joints of a shell element all meet
        for p in &am.plates {
            for (i, &a) in p.nodes.iter().enumerate() {
                links.extend(p.nodes[i + 1..].iter().map(|&b| (a, b)));
            }
        }
        links.sort_unstable();
        links.dedup();
        let order = min_degree(nn, &links);
        let mut eq: Vec<[Option<usize>; 6]> = vec![[None; 6]; nn];
        let mut by_pos: Vec<usize> = (0..nn).collect();
        by_pos.sort_by_key(|&i| order[i]);
        let mut next = 0;
        let used: Vec<bool> = {
            let mut u = vec![false; nn];
            for e in elems {
                u[e.n1] = true;
                u[e.n2] = true;
            }
            for &n in am.plates.iter().flat_map(|p| &p.nodes) {
                u[n] = true;
            }
            u
        };
        for &n in &by_pos {
            if !used[n] {
                continue;
            }
            for d in 0..6 {
                let node = &am.nodes[n];
                let restrained = node.support
                    && match &node.base {
                        Some(b) => b.restrains(d),
                        None => d < 3 || !self.pinned_bases,
                    };
                if !restrained {
                    eq[n][d] = Some(next);
                    next += 1;
                }
            }
        }
        let neq = next;
        // which node/dof each equation is
        let mut who = vec![(0usize, 0usize); neq];
        for (n, row) in eq.iter().enumerate() {
            for (d, e) in row.iter().enumerate() {
                if let Some(e) = e {
                    who[*e] = (n, d);
                }
            }
        }
        // the equations of each joint, for the preconditioner of the iterative solver
        let blocks: Vec<usize> = (0..neq)
            .filter(|&e| e == 0 || who[e].0 != who[e - 1].0)
            .collect();
        Equations {
            eq,
            used,
            neq,
            who,
            blocks,
        }
    }
}

/// Global stiffness (Tᵀ k T of each piece, condensed for its releases) from the local matrices
/// `kls`, with the shell elements of slabs and the springs of elastic supports.
pub(crate) fn assemble_k(
    am: &AnalyticalModel,
    elems: &[Elem],
    eq: &[[Option<usize>; 6]],
    neq: usize,
    kls: &[[[f64; 12]; 12]],
) -> Sparse {
    let dofs = |e: &Elem| -> [Option<usize>; 12] {
        let mut out = [None; 12];
        out[..6].copy_from_slice(&eq[e.n1]);
        out[6..].copy_from_slice(&eq[e.n2]);
        out
    };
    let mut k = Sparse::new(neq);
    for (e, kl) in elems.iter().zip(kls) {
        let (kc, _) = condense(kl, &[0.0; 12], &e.rel);
        let kg = transform_k(&kc, &e.r);
        let ds = dofs(e);
        for i in 0..12 {
            for j in 0..12 {
                if let (Some(a), Some(b)) = (ds[i], ds[j])
                    && a <= b
                {
                    k.add(a, b, kg[i][j]);
                }
            }
        }
    }
    Plates::new(am).assemble(eq, |a, b, v| k.add(a, b, v));
    // elastic supports (RFC 0004): spring stiffness on the diagonal of free base DOFs
    for (n, node) in am.nodes.iter().enumerate() {
        let Some(base) = node.base.filter(|_| node.support) else {
            continue;
        };
        for d in 0..6 {
            if let (Some(kd), Some(e)) = (base.spring(d), eq[n][d])
                && kd > 0.0
            {
                k.add(e, e, kd);
            }
        }
    }
    k.compress()
}

// ---------------------------------------------------------------------------------- solver

impl Solver for FrameSolver {
    fn name(&self) -> &'static str {
        match (self.pinned_bases, self.second_order) {
            (false, false) => "frame3d-v1",
            (true, false) => "frame3d-v1 (pinned bases)",
            (false, true) => "frame3d-v1 (P-Delta)",
            (true, true) => "frame3d-v1 (P-Delta, pinned bases)",
        }
    }

    fn solve(
        &self,
        am: &AnalyticalModel,
        loads: &LoadSet,
        combos: &[Combination],
    ) -> AnalysisResults {
        self.solve_with(am, loads, combos, None)
    }
}

impl FrameSolver {
    /// [`Solver::solve`], which also puts in `axial` the axial force (N, tension positive) at
    /// both ends of every piece of [`FrameSolver::discretize`], for each combination in order.
    /// It stays empty when the structure is a mechanism.
    pub(crate) fn solve_with(
        &self,
        am: &AnalyticalModel,
        loads: &LoadSet,
        combos: &[Combination],
        mut axial: Option<&mut Vec<Vec<[f64; 2]>>>,
    ) -> AnalysisResults {
        let mut warnings = am.warnings.clone();
        warnings.extend(loads.warnings.iter().cloned());

        let Disc {
            elems,
            pieces,
            bar_of,
            all_bars,
            nn,
            eq,
            used,
            neq,
            who,
            blocks,
        } = self.discretize(am);
        let dofs = |e: &Elem| -> [Option<usize>; 12] {
            let mut out = [None; 12];
            out[..6].copy_from_slice(&eq[e.n1]);
            out[6..].copy_from_slice(&eq[e.n2]);
            out
        };

        // ---- local element matrices, and the global stiffness (Tᵀ k T, condensed for releases)
        let kg_all: Vec<[[f64; 12]; 12]> = elems.iter().map(|e| k_local(e.s, e.l)).collect();
        let assemble = |kls: &[[[f64; 12]; 12]]| assemble_k(am, &elems, &eq, neq, kls);
        let k = assemble(&kg_all);
        let diag_max = (0..neq).map(|j| k.diagonal(j).abs()).fold(1.0, f64::max);
        let (k, weak) = Factor::new(k, diag_max * 1e6, &blocks);
        let mechanism = report_weak(am, &who, &weak, &mut warnings);
        if mechanism {
            return AnalysisResults {
                model_revision: am.model_revision,
                solver: self.name().into(),
                combinations: combos.to_vec(),
                members: vec![],
                warnings,
                nodes: vec![],
                reactions: vec![],
            };
        }

        let plates = Plates::new(am);

        // the joint of each nodal load
        let tol = core_bim::Tolerance::default();
        let finder = crate::NodeIndex::of(&am.nodes, &tol);
        let nodal_at: Vec<Option<usize>> = loads
            .nodal
            .iter()
            .map(|nl| finder.find(&am.nodes, &nl.position, &tol, |_| true))
            .collect();
        for (nl, at) in loads.nodal.iter().zip(&nodal_at) {
            if at.is_none() {
                let p = nl.position;
                warnings.push(format!(
                    "nodal load at ({:.3}, {:.3}, {:.3}) is not at a joint and was ignored (a force or moment on a member away from its ends is a member point or moment load)",
                    p.x, p.y, p.z
                ));
            }
        }

        // ---- imposed displacements: the base node of each, and the components that act on no
        // restraint or spring
        let imposed_at: Vec<Option<usize>> = loads
            .imposed
            .iter()
            .map(|d| finder.find(&am.nodes, &d.position, &tol, |n| n.support && used[n.index]))
            .collect();
        let spring_of = |n: usize, d: usize| -> Option<f64> {
            let node = &am.nodes[n];
            node.base
                .filter(|_| node.support)
                .and_then(|b| b.spring(d))
                .filter(|k| *k > 0.0 && eq[n][d].is_some())
        };
        for (d, at) in loads.imposed.iter().zip(&imposed_at) {
            let p = d.position;
            let Some(n) = *at else {
                warnings.push(format!(
                    "imposed displacement at ({:.3}, {:.3}, {:.3}) in case {} is not at a supported joint and was ignored",
                    p.x, p.y, p.z, d.case
                ));
                continue;
            };
            let free: Vec<&str> = (0..6)
                .filter(|&k| d.u[k] != 0.0 && eq[n][k].is_some() && spring_of(n, k).is_none())
                .map(|k| ["ux", "uy", "uz", "rx", "ry", "rz"][k])
                .collect();
            if !free.is_empty() {
                warnings.push(format!(
                    "imposed displacement at ({:.3}, {:.3}, {:.3}) in case {}: {} on free degrees of freedom of the base, ignored",
                    p.x,
                    p.y,
                    p.z,
                    d.case,
                    free.join(", ")
                ));
            }
        }

        // the line loads of each bar's element, by case
        let mut lines_of: BTreeMap<Id, Vec<(&str, V3)>> = BTreeMap::new();
        for ((id, case), v) in &loads.line {
            lines_of.entry(*id).or_default().push((case.as_str(), *v));
        }
        let bar_lines: Vec<&[(&str, V3)]> = am
            .bars
            .iter()
            .map(|b| lines_of.get(&b.element).map_or(&[][..], |l| l.as_slice()))
            .collect();

        // ---- solve each combination
        let mut members = vec![];
        let mut node_results = vec![];
        let mut reactions = vec![];
        for c in combos {
            let q_of = |bar: usize| -> V3 {
                let mut v = [0.0; 3];
                for (case, f) in &c.factors {
                    if let Some((_, l)) = bar_lines[bar].iter().find(|(k, _)| k == case) {
                        for i in 0..3 {
                            v[i] += f * l[i];
                        }
                    }
                }
                v
            };
            // local uniform load of each element: gravity q (N/m, positive down) as global −Z
            let ql: Vec<V3> = elems
                .iter()
                .map(|e| {
                    let g = q_of(e.bar);
                    [dot(e.r[0], g), dot(e.r[1], g), dot(e.r[2], g)]
                })
                .collect();
            let (extra, at_nodes) = map_actions(&elems, &pieces, &bar_of, loads, c);
            // clamped fixed-end forces of each piece's member loads
            let fx: Vec<[f64; 12]> = elems
                .iter()
                .zip(&extra)
                .map(|(e, p)| fixed_end_loads(p, e.l))
                .collect();
            // and of temperature, kept apart: it has no clamped-span deflection
            let mut th = vec![[0.0; 12]; elems.len()];
            // a member's bar, or every strip of a slab (RFC 0008)
            for t in &loads.thermal {
                let f = factor(c, &t.case);
                if f == 0.0 {
                    continue;
                }
                for &bi in all_bars.get(&t.element).into_iter().flatten() {
                    let p = &am.bars[bi].props;
                    for &pi in &pieces[bi] {
                        let fe = thermal_fixed_end(
                            elems[pi].s,
                            p.thermal_expansion,
                            (p.section.depth, p.section.width),
                            [t.dt * f, t.dt_y * f, t.dt_z * f],
                        );
                        th[pi] = add12(&th[pi], &fe);
                    }
                }
            }
            let plate_th = plates.thermal(loads, c);
            // prescribed values of the rigid base degrees of freedom that move, and the
            // movements of the ground ends of springs
            let mut pres = vec![[0.0; 6]; nn];
            let mut moved = vec![false; nn];
            let mut ground = vec![];
            for (d, at) in loads.imposed.iter().zip(&imposed_at) {
                let (Some(n), f) = (*at, factor(c, &d.case)) else {
                    continue;
                };
                for k in 0..6 {
                    let v = d.u[k] * f;
                    if v == 0.0 {
                        continue;
                    }
                    match (eq[n][k], spring_of(n, k)) {
                        (None, _) => {
                            pres[n][k] += v;
                            moved[n] = true;
                        }
                        // the spring's force is k·(u − δ): k·δ joins the loads
                        (Some(e), Some(kd)) => ground.push((e, kd * v)),
                        (Some(_), None) => {}
                    }
                }
            }
            let fe_of =
                |i: usize, e: &Elem, q: V3| add12(&add12(&fixed_end(q, e.l), &fx[i]), &th[i]);
            let mut keep_start = vec![false; elems.len()];
            for (piece, _, _) in &at_nodes {
                keep_start[*piece] = true;
            }
            let build_rhs = |kls: &[[[f64; 12]; 12]], weak: &[usize]| -> Vec<f64> {
                let mut rhs = vec![0.0; neq];
                for (i, ((e, q), kl)) in elems.iter().zip(&ql).zip(kls).enumerate() {
                    let (kc, fe) = condense(kl, &fe_of(i, e, *q), &e.rel);
                    // a moved support: the free degrees of freedom lose K_fr·u_r
                    if moved[e.n1] || moved[e.n2] {
                        let mut ug = [0.0; 12];
                        ug[..6].copy_from_slice(&pres[e.n1]);
                        ug[6..].copy_from_slice(&pres[e.n2]);
                        let kg = transform_k(&kc, &e.r);
                        for (i, d) in dofs(e).iter().enumerate() {
                            if let Some(d) = d {
                                rhs[*d] -= (0..12).map(|j| kg[i][j] * ug[j]).sum::<f64>();
                            }
                        }
                    }
                    let pg = transform_back(&fe, &e.r);
                    for (i, d) in dofs(e).iter().enumerate() {
                        if let Some(d) = d {
                            rhs[*d] -= pg[i];
                        }
                    }
                }
                plates.rhs(&eq, &plate_th, &moved, &pres, &mut rhs);
                for (nl, at) in loads.nodal.iter().zip(&nodal_at) {
                    let Some(f) = c
                        .factors
                        .iter()
                        .find(|(case, _)| *case == nl.case)
                        .map(|x| x.1)
                    else {
                        continue;
                    };
                    let Some(n) = *at else {
                        continue;
                    };
                    for d in 0..6 {
                        let v = if d < 3 { nl.force[d] } else { nl.moment[d - 3] };
                        if let Some(e) = eq[n][d] {
                            rhs[e] += f * v;
                        }
                    }
                }
                for &(e, v) in &ground {
                    rhs[e] += v;
                }
                // forces and moments at interior split nodes act on the node, in global components
                for (piece, f, m) in &at_nodes {
                    let n = elems[*piece].n1;
                    for d in 0..6 {
                        let v = if d < 3 { f[d] } else { m[d - 3] };
                        if let Some(e) = eq[n][d] {
                            rhs[e] += v;
                        }
                    }
                }
                for w in weak {
                    rhs[*w] = 0.0;
                }
                rhs
            };
            let mut rhs = build_rhs(&kg_all, &weak);
            k.solve(&mut rhs);
            // ---- second order: the geometric stiffness of each piece's axial force joins its
            // stiffness, and the combination is solved again until the displacements settle
            let mut kls: Vec<[[f64; 12]; 12]> = vec![];
            if self.second_order {
                let mut settled = false;
                for _ in 0..PDELTA_ITERATIONS {
                    let current: &[[[f64; 12]; 12]] = if kls.is_empty() { &kg_all } else { &kls };
                    let u_of = |n: usize, d: usize| eq[n][d].map(|e| rhs[e]).unwrap_or(pres[n][d]);
                    let next: Vec<[[f64; 12]; 12]> = elems
                        .iter()
                        .zip(&ql)
                        .zip(current)
                        .zip(&kg_all)
                        .enumerate()
                        .map(|(pi, (((e, q), kt), ke))| {
                            let mut ug = [0.0; 12];
                            for d in 0..6 {
                                ug[d] = u_of(e.n1, d);
                                ug[6 + d] = u_of(e.n2, d);
                            }
                            let mut ul = transform_vec(&ug, &e.r);
                            let fe = fe_of(pi, e, *q);
                            recover_released(kt, &fe, &e.rel, &mut ul);
                            let f: Vec<f64> = (0..12)
                                .map(|i| fe[i] + (0..12).map(|j| kt[i][j] * ul[j]).sum::<f64>())
                                .collect();
                            // tension positive: the far end pulls along +x, the near end along −x
                            let n = (f[6] - f[0]) / 2.0;
                            add_kk(ke, &k_geometric(n, e.l))
                        })
                        .collect();
                    let (kt, weak_t) = Factor::new(assemble(&next), diag_max * 1e6, &blocks);
                    let mut u = build_rhs(&next, &weak_t);
                    kt.solve(&mut u);
                    kls = next;
                    if kt.negative_pivots() > 0 {
                        warnings.push(format!(
                            "combination {}: the loads exceed the elastic critical load (the second-order stiffness is not positive definite); its second-order results are not valid",
                            c.name
                        ));
                        rhs = u;
                        settled = true;
                        break;
                    }
                    let change = rel_change(&rhs, &u);
                    rhs = u;
                    if change < PDELTA_TOL {
                        settled = true;
                        break;
                    }
                }
                if !settled {
                    warnings.push(format!(
                        "combination {}: the second-order (P-Delta) analysis did not converge in {PDELTA_ITERATIONS} iterations",
                        c.name
                    ));
                }
            }
            let kls: &[[[f64; 12]; 12]] = if kls.is_empty() { &kg_all } else { &kls };
            let u_of = |n: usize, d: usize| eq[n][d].map(|e| rhs[e]).unwrap_or(pres[n][d]);
            for n in am.nodes.iter().filter(|n| used[n.index]) {
                let mut u = [0.0; 6];
                for (d, v) in u.iter_mut().enumerate() {
                    *v = u_of(n.index, d);
                }
                node_results.push(NodeResult {
                    combination: c.name.clone(),
                    position: n.position,
                    u,
                });
            }

            // ---- element end forces and stations, gathered per member
            let mut per_bar: BTreeMap<usize, Vec<Station>> = BTreeMap::new();
            // what the ground gives to each support: the end forces of every piece that meets
            // there less the loads applied to the joint itself
            let mut ground_force: BTreeMap<usize, [f64; 6]> = am
                .nodes
                .iter()
                .filter(|n| n.support && used[n.index])
                .map(|n| (n.index, [0.0; 6]))
                .collect();
            for (nl, at) in loads.nodal.iter().zip(&nodal_at) {
                if let Some(r) = at.and_then(|n| ground_force.get_mut(&n)) {
                    let k = factor(c, &nl.case);
                    for d in 0..3 {
                        r[d] -= k * nl.force[d];
                        r[3 + d] -= k * nl.moment[d];
                    }
                }
            }
            for (piece, p, m) in &at_nodes {
                if let Some(r) = ground_force.get_mut(&elems[*piece].n1) {
                    for d in 0..3 {
                        r[d] -= p[d];
                        r[3 + d] -= m[d];
                    }
                }
            }
            if let Some(axial) = axial.as_deref_mut() {
                axial.push(Vec::with_capacity(elems.len()));
            }
            for (pi, ((e, q), kl)) in elems.iter().zip(&ql).zip(kls).enumerate() {
                let mut ug = [0.0; 12];
                for d in 0..6 {
                    ug[d] = u_of(e.n1, d);
                    ug[6 + d] = u_of(e.n2, d);
                }
                let mut ul = transform_vec(&ug, &e.r);
                let fe = fe_of(pi, e, *q);
                recover_released(kl, &fe, &e.rel, &mut ul);
                let mut f = [0.0; 12];
                for i in 0..12 {
                    f[i] = fe[i] + (0..12).map(|j| kl[i][j] * ul[j]).sum::<f64>();
                }
                if let Some(ends) = axial.as_deref_mut().and_then(|a| a.last_mut()) {
                    ends.push([-f[0], f[6]]);
                }
                if am.nodes[e.n1].support || am.nodes[e.n2].support {
                    let fg = transform_back(&f, &e.r);
                    for (n, at) in [(e.n1, 0), (e.n2, 6)] {
                        if let Some(r) = ground_force.get_mut(&n) {
                            for d in 0..6 {
                                r[d] += fg[at + d];
                            }
                        }
                    }
                }
                let st = per_bar.entry(e.bar).or_default();
                let p = &extra[pi];
                if p.is_empty() {
                    for s in 0..STATIONS {
                        if s == 0 && !st.is_empty() && !keep_start[pi] {
                            continue; // shared with the previous piece
                        }
                        let x = e.l * s as f64 / (STATIONS - 1) as f64;
                        st.push(station(e, &f, &ul, *q, x));
                    }
                } else {
                    let at =
                        |x: f64, right: bool| station_with(e, &f, &ul, *q, x, p, &fx[pi], right);
                    for (k, (x, right)) in station_points(e.l, p, &at).into_iter().enumerate() {
                        if k == 0 && !st.is_empty() && !keep_start[pi] {
                            continue; // shared with the previous piece
                        }
                        st.push(at(x, right));
                    }
                }
            }
            if !am.plates.is_empty() {
                let joint = |n: usize| std::array::from_fn(|d| u_of(n, d));
                let forces: Vec<Vec<f64>> = (0..am.plates.len())
                    .map(|e| plates.forces(e, &joint, &plate_th[e]))
                    .collect();
                for (p, f) in am.plates.iter().zip(&forces) {
                    for (n, f) in p.nodes.iter().zip(f.chunks(6)) {
                        if let Some(r) = ground_force.get_mut(n) {
                            for d in 0..6 {
                                r[d] += f[d];
                            }
                        }
                    }
                }
                members.extend(crate::shell::rows(am, c, &forces, &joint));
            }
            reactions.extend(ground_force.into_iter().map(|(n, f)| SupportReaction {
                combination: c.name.clone(),
                limit_state: c.limit_state,
                position: am.nodes[n].position,
                f,
            }));
            for (bi, mut st) in per_bar {
                let bar = &am.bars[bi];
                // deflection relative to the member's chord (between its end displacements)
                let (v0, w0) = (st[0].dy, st[0].dz);
                let (v1, w1) = (st[st.len() - 1].dy, st[st.len() - 1].dz);
                let l = bar.length.max(1e-9);
                let mut defl: f64 = 0.0;
                for s in st.iter_mut() {
                    let t = s.x / l;
                    s.dy -= v0 + (v1 - v0) * t;
                    s.dz -= w0 + (w1 - w0) * t;
                    defl = defl.max((s.dy * s.dy + s.dz * s.dz).sqrt());
                }
                let pick = |f: &dyn Fn(&Station) -> f64| {
                    st.iter()
                        .map(f)
                        .max_by(|a, b| a.abs().total_cmp(&b.abs()))
                        .unwrap_or(0.0)
                };
                let m_pos = st.iter().map(|s| s.mz).fold(0.0, f64::max);
                let m_neg = st.iter().map(|s| s.mz).fold(0.0, f64::min);
                members.push(MemberResult {
                    element: bar.element,
                    combination: c.name.clone(),
                    limit_state: c.limit_state,
                    n: pick(&|s| s.n),
                    v_max: pick(&|s| s.vy).abs(),
                    // beams: strong axis; columns and braces: the axis with the larger moment
                    m_max: {
                        let (mz, my) = (pick(&|s| s.mz), pick(&|s| s.my));
                        if bar.kind == MemberKind::Beam || mz.abs() >= my.abs() {
                            mz
                        } else {
                            my
                        }
                    },
                    m_pos,
                    m_neg,
                    m_minor: pick(&|s| s.my),
                    v_minor: pick(&|s| s.vz).abs(),
                    deflection: if c.limit_state == LimitState::Sls || bar.kind == MemberKind::Beam
                    {
                        defl
                    } else {
                        0.0
                    },
                    length: bar.length,
                    stations: st,
                    strip: bar.strip,
                });
            }
        }
        // the iterative solver gave up and a direct factorization took over: what it restrained
        if report_weak(am, &who, k.late_weak(), &mut warnings) {
            return AnalysisResults {
                model_revision: am.model_revision,
                solver: self.name().into(),
                combinations: combos.to_vec(),
                members: vec![],
                warnings,
                nodes: vec![],
                reactions: vec![],
            };
        }
        let mut results = AnalysisResults {
            model_revision: am.model_revision,
            solver: self.name().into(),
            combinations: combos.to_vec(),
            members,
            warnings,
            nodes: node_results,
            reactions,
        };
        if !am.plates.is_empty() {
            results.solver += ", shell slabs";
        }
        crate::grillage::aggregate(&mut results);
        results
    }
}

/// Geometric stiffness of a piece under axial force `n` (tension positive), local axes: the
/// cubic-displacement (consistent) matrix of both bending planes (Przemieniecki; femr's
/// `beam_geometric_stiffness_local`). Axial and torsional terms are left out.
pub(crate) fn k_geometric(n: f64, l: f64) -> [[f64; 12]; 12] {
    let mut k = [[0.0; 12]; 12];
    let c = n / l;
    let mut set = |i: usize, j: usize, v: f64| {
        k[i][j] = v;
        k[j][i] = v;
    };
    let (a, b, d, e) = (
        1.2 * c,
        0.1 * l * c,
        2.0 * l * l * c / 15.0,
        -l * l * c / 30.0,
    );
    // v, θz (same signs as the elastic matrix)
    set(1, 1, a);
    set(7, 7, a);
    set(1, 7, -a);
    set(1, 5, b);
    set(1, 11, b);
    set(5, 7, -b);
    set(7, 11, -b);
    set(5, 5, d);
    set(11, 11, d);
    set(5, 11, e);
    // w, θy
    set(2, 2, a);
    set(8, 8, a);
    set(2, 8, -a);
    set(2, 4, -b);
    set(2, 10, -b);
    set(4, 8, b);
    set(8, 10, b);
    set(4, 4, d);
    set(10, 10, d);
    set(4, 10, e);
    k
}

fn add_kk(a: &[[f64; 12]; 12], b: &[[f64; 12]; 12]) -> [[f64; 12]; 12] {
    std::array::from_fn(|i| std::array::from_fn(|j| a[i][j] + b[i][j]))
}

/// ‖b − a‖ / ‖b‖ (0 when both vanish).
fn rel_change(a: &[f64], b: &[f64]) -> f64 {
    let num: f64 = a.iter().zip(b).map(|(x, y)| (y - x) * (y - x)).sum();
    let den: f64 = b.iter().map(|y| y * y).sum();
    if den == 0.0 {
        if num == 0.0 { 0.0 } else { f64::INFINITY }
    } else {
        (num / den).sqrt()
    }
}

/// Warns about the equations a solver restrained: a translation is a mechanism (returns
/// `true`), a rotation with no stiffness is only counted.
pub(crate) fn report_weak(
    am: &AnalyticalModel,
    who: &[(usize, usize)],
    weak: &[usize],
    warnings: &mut Vec<String>,
) -> bool {
    let mut mechanism = false;
    let mut restrained_rot = 0;
    for w in weak {
        let (n, d) = who[*w];
        if d < 3 {
            mechanism = true;
            let p = am.nodes[n].position;
            warnings.push(format!(
                "mechanism: node at ({:.3}, {:.3}, {:.3}) is free to move along {}; check supports and connections",
                p.x,
                p.y,
                p.z,
                ["x", "y", "z"][d]
            ));
        } else {
            restrained_rot += 1;
        }
    }
    if restrained_rot > 0 {
        warnings.push(format!(
            "{restrained_rot} rotation(s) with no stiffness were restrained"
        ));
    }
    mechanism
}

/// Internal forces and local displacement at `x` of an element with end forces `f` (applied by
/// the nodes on the element), local end displacements `u` and uniform local load `q`.
fn station(e: &Elem, f: &[f64; 12], u: &[f64; 12], q: V3, x: f64) -> Station {
    let l = e.l;
    // internal forces from the equilibrium of the part 0..x
    let n_c = f[0] + q[0] * x; // compression positive
    let vy = f[1] + q[1] * x;
    let vz = f[2] + q[2] * x;
    let mz = -f[5] + f[1] * x + q[1] * x * x / 2.0;
    let my = -f[4] - f[2] * x - q[2] * x * x / 2.0;
    let t = -f[3];
    // transverse displacements: cubic Hermite of the end values + clamped-span particular part
    let xi = x / l;
    let h1 = 1.0 - 3.0 * xi * xi + 2.0 * xi.powi(3);
    let h2 = l * (xi - 2.0 * xi * xi + xi.powi(3));
    let h3 = 3.0 * xi * xi - 2.0 * xi.powi(3);
    let h4 = l * (-xi * xi + xi.powi(3));
    let bubble = x * x * (l - x) * (l - x) / 24.0;
    let dy = h1 * u[1] + h2 * u[5] + h3 * u[7] + h4 * u[11] + q[1] * bubble / e.s.eiz;
    let dz = h1 * u[2] - h2 * u[4] + h3 * u[8] - h4 * u[10] + q[2] * bubble / e.s.eiy;
    Station {
        x: e.x0 + x,
        n: n_c,
        vy,
        vz,
        my,
        mz,
        t,
        dy,
        dz,
    }
}

/// Whether a concentrated load at `a` lies on the part `[0, x]`: before `x`, or at `x` for the
/// station just after it (`right`).
fn on_left(a: f64, x: f64, right: bool) -> bool {
    a < x - 1e-9 || (right && a <= x + 1e-9)
}

/// Force and moment about its start of the part `[x1, xe]` of a load varying linearly from `q1`
/// at `x1` to `qe` at `xe`, per component.
fn trapezoid(x1: f64, xe: f64, q1: V3, qe: V3) -> (V3, V3) {
    let len = xe - x1;
    let mut f = [0.0; 3];
    let mut m = [0.0; 3];
    for i in 0..3 {
        f[i] = (q1[i] + qe[i]) / 2.0 * len;
        m[i] = len * len * (q1[i] + 2.0 * qe[i]) / 6.0;
    }
    (f, m)
}

/// [`station`] with the element's member loads (`p`, whose clamped fixed-end forces are `fx`):
/// the loads on `[0, x]` join the internal forces, and the clamped-span deflection of each load
/// (Macaulay's double integration of its clamped moment diagram) joins the displacement.
/// `right` takes a concentrated load at `x` itself as already passed.
#[allow(clippy::too_many_arguments)]
fn station_with(
    e: &Elem,
    f: &[f64; 12],
    u: &[f64; 12],
    q: V3,
    x: f64,
    p: &PieceLoads,
    fx: &[f64; 12],
    right: bool,
) -> Station {
    let mut s = station(e, f, u, q, x);
    // EI·v and EI·w of the clamped span under the member loads
    let mut ev = -fx[5] * x * x / 2.0 + fx[1] * x.powi(3) / 6.0;
    let mut ew = fx[4] * x * x / 2.0 + fx[2] * x.powi(3) / 6.0;
    for (a, pf) in &p.forces {
        if on_left(*a, x, right) {
            let d = x - a;
            s.n += pf[0];
            s.vy += pf[1];
            s.vz += pf[2];
            s.mz += pf[1] * d;
            s.my -= pf[2] * d;
            ev += pf[1] * d.powi(3) / 6.0;
            ew += pf[2] * d.powi(3) / 6.0;
        }
    }
    for (a, m) in &p.moments {
        if on_left(*a, x, right) {
            let d = x - a;
            s.t -= m[0];
            s.my -= m[1];
            s.mz -= m[2];
            ev -= m[2] * d * d / 2.0;
            ew += m[1] * d * d / 2.0;
        }
    }
    for (x1, x2, q1, q2) in &p.dists {
        if *x1 >= x {
            continue;
        }
        let xe = x2.min(x);
        let qe = lerp3(*x1, *x2, *q1, *q2, xe);
        let (fr, mr) = trapezoid(*x1, xe, *q1, qe);
        s.n += fr[0];
        s.vy += fr[1];
        s.vz += fr[2];
        s.mz += fr[1] * (x - x1) - mr[1];
        s.my -= fr[2] * (x - x1) - mr[2];
        // ∫ q(t)·(x − t)³/6 dt over the loaded part: degree 4, exact by Gauss
        let h = (xe - x1) / 2.0;
        for (g, w) in GAUSS3 {
            let t = x1 + h * (1.0 + g);
            let qt = lerp3(*x1, *x2, *q1, *q2, t);
            let k = w * h * (x - t).powi(3) / 6.0;
            ev += qt[1] * k;
            ew += qt[2] * k;
        }
    }
    if e.s.eiz > 0.0 {
        s.dy += ev / e.s.eiz;
    }
    if e.s.eiy > 0.0 {
        s.dz += ew / e.s.eiy;
    }
    s
}

/// Roots in (s0, s1) of the quadratic through (s0, v0), (mid, vm), (s1, v1).
pub(crate) fn quadratic_roots(s0: f64, s1: f64, v0: f64, vm: f64, v1: f64) -> Vec<f64> {
    let (a, b, c) = (2.0 * v1 + 2.0 * v0 - 4.0 * vm, 4.0 * vm - 3.0 * v0 - v1, v0);
    let scale = v0.abs().max(vm.abs()).max(v1.abs());
    let mut ts = vec![];
    if scale == 0.0 {
        return ts;
    }
    if a.abs() <= 1e-12 * scale {
        if b.abs() > 1e-12 * scale {
            ts.push(-c / b);
        }
    } else {
        let disc = b * b - 4.0 * a * c;
        if disc >= 0.0 {
            let r = disc.sqrt();
            ts.push((-b - r) / (2.0 * a));
            ts.push((-b + r) / (2.0 * a));
        }
    }
    ts.into_iter()
        .filter(|t| *t > 1e-9 && *t < 1.0 - 1e-9)
        .map(|t| s0 + t * (s1 - s0))
        .collect()
}

/// Where to evaluate an element with member loads, as (x, right): the even stations, both sides
/// of each concentrated load, the ends of distributed loads and the points of zero shear in
/// each axis (moment peaks), sorted. `at` evaluates a station.
fn station_points(l: f64, p: &PieceLoads, at: &dyn Fn(f64, bool) -> Station) -> Vec<(f64, bool)> {
    let eps = 1e-9;
    let inside = |x: f64| x > eps && x < l - eps;
    // the last even station reads the member just before its end
    let mut xs: Vec<(f64, bool)> = (0..STATIONS)
        .map(|s| (l * s as f64 / (STATIONS - 1) as f64, s + 1 < STATIONS))
        .collect();
    let mut breaks = vec![0.0, l];
    for (a, _) in p.forces.iter().chain(&p.moments) {
        if inside(*a) {
            xs.push((*a, false));
            xs.push((*a, true));
            breaks.push(*a);
        }
    }
    for (x1, x2, _, _) in &p.dists {
        for x in [*x1, *x2] {
            if inside(x) {
                xs.push((x, true));
                breaks.push(x);
            }
        }
    }
    breaks.sort_by(f64::total_cmp);
    breaks.dedup_by(|a, b| (*a - *b).abs() <= eps);
    for w in breaks.windows(2) {
        let (s0, s1) = (w[0], w[1]);
        if s1 - s0 <= eps {
            continue;
        }
        let (a, m, b) = (at(s0, true), at((s0 + s1) / 2.0, true), at(s1, false));
        for x in quadratic_roots(s0, s1, a.vy, m.vy, b.vy)
            .into_iter()
            .chain(quadratic_roots(s0, s1, a.vz, m.vz, b.vz))
        {
            xs.push((x, true));
        }
    }
    xs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    xs.dedup_by(|a, b| (a.0 - b.0).abs() <= eps && a.1 == b.1);
    xs
}

pub(crate) fn transform_k(kl: &[[f64; 12]; 12], r: &[V3; 3]) -> [[f64; 12]; 12] {
    // Kg = Tᵀ k T with T = blockdiag(R, R, R, R)
    let mut tmp = [[0.0; 12]; 12];
    for i in 0..12 {
        for bj in 0..4 {
            for c in 0..3 {
                // (k T)[i][3bj + c] = Σ_a k[i][3bj + a] R[a][c]
                tmp[i][3 * bj + c] = (0..3).map(|a| kl[i][3 * bj + a] * r[a][c]).sum();
            }
        }
    }
    let mut out = [[0.0; 12]; 12];
    for bi in 0..4 {
        for c in 0..3 {
            for j in 0..12 {
                out[3 * bi + c][j] = (0..3).map(|a| r[a][c] * tmp[3 * bi + a][j]).sum();
            }
        }
    }
    out
}

/// Local → global for a 12-vector (Tᵀ v).
pub(crate) fn transform_back(v: &[f64; 12], r: &[V3; 3]) -> [f64; 12] {
    let mut out = [0.0; 12];
    for b in 0..4 {
        for c in 0..3 {
            out[3 * b + c] = (0..3).map(|a| r[a][c] * v[3 * b + a]).sum();
        }
    }
    out
}

/// Global → local for a 12-vector (T v).
pub(crate) fn transform_vec(v: &[f64; 12], r: &[V3; 3]) -> [f64; 12] {
    let mut out = [0.0; 12];
    for b in 0..4 {
        for a in 0..3 {
            out[3 * b + a] = (0..3).map(|c| r[a][c] * v[3 * b + c]).sum();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Node, node_at};
    use core_bim::{MemberProperties, Point3, SectionProperties, Tolerance};

    fn props(i_major: f64) -> MemberProperties {
        MemberProperties {
            section: SectionProperties {
                area: 0.01,
                i_major,
                i_minor: 1e-5,
                w_el_major: 1e-3,
                z_pl_major: 1.1e-3,
                depth: 0.3,
                width: 0.15,
                web_thickness: Some(0.006),
                ..Default::default()
            },
            e_modulus: 200e9,
            unit_weight: 0.0,
            thermal_expansion: 1.2e-5,
        }
    }

    fn bar(element: Id, kind: MemberKind, n1: usize, n2: usize, length: f64, i: f64) -> Bar {
        let mut props = props(i);
        if kind == MemberKind::Column {
            // columns' strong axis faces global Y; give both axes the stiffness so the
            // in-plane (XZ) behavior of these portals is controlled by `i`
            props.section.i_minor = i;
        }
        Bar {
            element,
            label: String::new(),
            kind,
            n1,
            n2,
            length,
            props,
            rotation: 0.0,
            releases: core_bim::Releases::default(),
            strip: None,
        }
    }

    fn combo(ls: LimitState) -> Combination {
        Combination {
            name: "c".into(),
            limit_state: ls,
            factors: vec![("Q".into(), 1.0)],
        }
    }

    /// Fixed-base portal (columns h = 3, beam L = 6, q = 10 kN/m on the beam).
    fn portal(i_col: f64, pinned: bool) -> (AnalysisResults, Id, Id) {
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let p = |x: f64, z: f64| Point3::new(x, 0.0, z);
        let a0 = node_at(&mut am.nodes, p(0.0, 0.0), &tol);
        let a1 = node_at(&mut am.nodes, p(0.0, 3.0), &tol);
        let b0 = node_at(&mut am.nodes, p(6.0, 0.0), &tol);
        let b1 = node_at(&mut am.nodes, p(6.0, 3.0), &tol);
        am.nodes[a0].support = true;
        am.nodes[b0].support = true;
        let (beam, c1, c2) = (Id::new(), Id::new(), Id::new());
        am.bars.push(bar(beam, MemberKind::Beam, a1, b1, 6.0, 1e-4));
        am.bars
            .push(bar(c1, MemberKind::Column, a0, a1, 3.0, i_col));
        am.bars
            .push(bar(c2, MemberKind::Column, b0, b1, 3.0, i_col));
        let mut loads = LoadSet::new();
        loads.insert((beam, "Q".into()), 10_000.0);
        let r = FrameSolver {
            pinned_bases: pinned,
            ..Default::default()
        }
        .solve(&am, &loads, &[combo(LimitState::Sls)]);
        (r, beam, c1)
    }

    /// The portal of [`portal`] with a horizontal load at the top as well (so the bases bend
    /// under both gravity and sway) and an explicit condition on both bases.
    fn portal_on(base: Option<crate::BaseSupport>, pinned: bool) -> Vec<MemberResult> {
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let p = |x: f64, z: f64| Point3::new(x, 0.0, z);
        let a0 = node_at(&mut am.nodes, p(0.0, 0.0), &tol);
        let a1 = node_at(&mut am.nodes, p(0.0, 3.0), &tol);
        let b0 = node_at(&mut am.nodes, p(6.0, 0.0), &tol);
        let b1 = node_at(&mut am.nodes, p(6.0, 3.0), &tol);
        for n in [a0, b0] {
            am.nodes[n].support = true;
            am.nodes[n].base = base;
        }
        let beam = Id::new();
        am.bars.push(bar(beam, MemberKind::Beam, a1, b1, 6.0, 1e-4));
        am.bars
            .push(bar(Id::new(), MemberKind::Column, a0, a1, 3.0, 1e-4));
        am.bars
            .push(bar(Id::new(), MemberKind::Column, b0, b1, 3.0, 1e-4));
        let mut loads = LoadSet::new();
        loads.insert((beam, "Q".into()), 10_000.0);
        loads.nodal.push(crate::NodalForce {
            position: p(0.0, 3.0),
            case: "Q".into(),
            force: [20_000.0, 0.0, 0.0],
            moment: [0.0; 3],
        });
        let r = FrameSolver {
            pinned_bases: pinned,
            ..Default::default()
        }
        .solve(&am, &loads, &[combo(LimitState::Sls)]);
        assert!(
            !r.warnings.iter().any(|w| w.starts_with("mechanism")),
            "{:?}",
            r.warnings
        );
        r.members
    }

    fn same_forces(a: &[MemberResult], b: &[MemberResult], rel: f64) {
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b) {
            for (u, v) in [(x.m_max, y.m_max), (x.v_max, y.v_max), (x.n, y.n)] {
                assert!(
                    (u - v).abs() <= rel * v.abs().max(1_000.0),
                    "{:?}: {u} vs {v}",
                    x.element
                );
            }
        }
    }

    /// RFC 0004, limits on a portal: zero rotational springs give the pinned-base portal
    /// exactly, very stiff ones (10⁴ × 4EI/h) the fixed-base portal.
    #[test]
    fn base_springs_reach_the_pinned_and_fixed_limits() {
        use crate::BaseSupport;
        let free = BaseSupport::Springs([None, None, None, Some(0.0), Some(0.0), Some(0.0)]);
        same_forces(&portal_on(Some(free), false), &portal_on(None, true), 1e-9);
        let k = 1e4 * 4.0 * 200e9 * 1e-4 / 3.0;
        let stiff = BaseSupport::Springs([None, None, None, Some(k), Some(k), Some(k)]);
        same_forces(
            &portal_on(Some(stiff), false),
            &portal_on(None, false),
            1e-3,
        );
        // explicit conditions match the model-wide switch
        same_forces(
            &portal_on(Some(BaseSupport::Pinned), false),
            &portal_on(None, true),
            1e-12,
        );
        same_forces(
            &portal_on(Some(BaseSupport::Fixed), true),
            &portal_on(None, false),
            1e-12,
        );
    }

    #[test]
    fn portal_statics_hold() {
        let (r, beam, c1) = portal(1e-4, false);
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        let b = r.for_element(beam).next().unwrap();
        // symmetric beam: midspan sagging + end hogging = qL²/8 = 45 kN·m
        assert!(
            (b.m_pos - b.m_neg - 45_000.0).abs() < 1.0,
            "{} {}",
            b.m_pos,
            b.m_neg
        );
        // each column carries half the load
        let c = r.for_element(c1).next().unwrap();
        assert!((c.n - 30_000.0).abs() < 1.0, "{}", c.n);
    }

    #[test]
    fn weak_axis_column_shear_is_reported() {
        // the portal's columns bend about their weak axis (rotation 0, frame in XZ): their
        // shear is the horizontal base reaction, which equals the beam's axial force
        let (r, beam, c1) = portal(1e-4, false);
        let b = r.for_element(beam).next().unwrap();
        let c = r.for_element(c1).next().unwrap();
        assert!(b.n.abs() > 1_000.0, "{}", b.n);
        assert!((c.v_minor - b.n.abs()).abs() < 1.0, "{} {}", c.v_minor, b.n);
        assert!(c.v_max.abs() < 1.0, "{}", c.v_max);
        assert!((c.shear() - c.v_minor).abs() < 1e-9);
    }

    #[test]
    fn stiff_columns_tend_to_fixed_fixed_and_soft_to_simply_supported() {
        let (r, beam, _) = portal(1e3, false);
        let b = r.for_element(beam).next().unwrap();
        assert!((-b.m_neg - 30_000.0).abs() < 30.0, "end {}", b.m_neg); // qL²/12
        assert!((b.m_pos - 15_000.0).abs() < 30.0, "mid {}", b.m_pos); // qL²/24
        let ei = 200e9 * 1e-4;
        let d_ff = 10_000.0 * 6f64.powi(4) / (384.0 * ei);
        assert!(
            (b.deflection - d_ff).abs() / d_ff < 0.01,
            "{} vs {d_ff}",
            b.deflection
        );

        let (r, beam, _) = portal(1e-9, true);
        let b = r.for_element(beam).next().unwrap();
        assert!((b.m_pos - 45_000.0).abs() < 50.0, "{}", b.m_pos); // qL²/8
        let d_ss = 5.0 * 10_000.0 * 6f64.powi(4) / (384.0 * ei);
        assert!(
            (b.deflection - d_ss).abs() / d_ss < 0.01,
            "{} vs {d_ss}",
            b.deflection
        );
    }

    #[test]
    fn beam_framing_into_a_beam_splits_it() {
        // beam 0→6 m on two stiff columns, a second beam from its midspan to a third column
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let p = |x: f64, y: f64, z: f64| Point3::new(x, y, z);
        let n: Vec<usize> = [
            p(0.0, 0.0, 0.0),
            p(0.0, 0.0, 3.0),
            p(6.0, 0.0, 0.0),
            p(6.0, 0.0, 3.0),
            p(3.0, 0.0, 3.0),
            p(3.0, 5.0, 0.0),
            p(3.0, 5.0, 3.0),
        ]
        .into_iter()
        .map(|q| node_at(&mut am.nodes, q, &tol))
        .collect();
        for i in [0, 2, 5] {
            am.nodes[n[i]].support = true;
        }
        let (main, sec) = (Id::new(), Id::new());
        am.bars
            .push(bar(main, MemberKind::Beam, n[1], n[3], 6.0, 1e-4));
        am.bars
            .push(bar(sec, MemberKind::Beam, n[4], n[6], 5.0, 1e-4));
        for (a, b) in [(0, 1), (2, 3), (5, 6)] {
            am.bars
                .push(bar(Id::new(), MemberKind::Column, n[a], n[b], 3.0, 1e-4));
        }
        let mut loads = LoadSet::new();
        loads.insert((sec, "Q".into()), 10_000.0);
        let r = FrameSolver::default().solve(&am, &loads, &[combo(LimitState::Uls)]);
        assert!(
            !r.warnings.iter().any(|w| w.starts_with("mechanism")),
            "{:?}",
            r.warnings
        );
        // the main beam picks up the secondary beam's end reaction at midspan
        let m = r.for_element(main).next().unwrap();
        assert!(m.m_pos > 1_000.0, "{}", m.m_pos);
        assert_eq!(m.stations.len(), 2 * STATIONS - 1);
        let _ = Node {
            index: 0,
            position: p(0.0, 0.0, 0.0),
            support: false,
            base: None,
        };
    }

    /// Portal with pinned beam ends: the beam is simply supported (qL²/8, no end moment) and
    /// the columns carry no moment.
    #[test]
    fn pinned_beam_ends_give_simple_span_moments() {
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let p = |x: f64, z: f64| Point3::new(x, 0.0, z);
        let a0 = node_at(&mut am.nodes, p(0.0, 0.0), &tol);
        let a1 = node_at(&mut am.nodes, p(0.0, 3.0), &tol);
        let b0 = node_at(&mut am.nodes, p(6.0, 0.0), &tol);
        let b1 = node_at(&mut am.nodes, p(6.0, 3.0), &tol);
        am.nodes[a0].support = true;
        am.nodes[b0].support = true;
        let (beam, c1) = (Id::new(), Id::new());
        let mut bm = bar(beam, MemberKind::Beam, a1, b1, 6.0, 1e-4);
        bm.releases = core_bim::Releases::PINNED;
        am.bars.push(bm);
        am.bars.push(bar(c1, MemberKind::Column, a0, a1, 3.0, 1e-4));
        am.bars
            .push(bar(Id::new(), MemberKind::Column, b0, b1, 3.0, 1e-4));
        let mut loads = LoadSet::new();
        loads.insert((beam, "Q".into()), 10_000.0);
        let r = FrameSolver::default().solve(&am, &loads, &[combo(LimitState::Sls)]);
        let b = r.for_element(beam).next().unwrap();
        assert!((b.m_pos - 45_000.0).abs() < 1.0, "{}", b.m_pos);
        assert!(b.m_neg.abs() < 1.0, "{}", b.m_neg);
        let ei = 200e9 * 1e-4;
        let d_ss = 5.0 * 10_000.0 * 6f64.powi(4) / (384.0 * ei);
        assert!(
            (b.deflection - d_ss).abs() / d_ss < 0.01,
            "{} vs {d_ss}",
            b.deflection
        );
        let c = r.for_element(c1).next().unwrap();
        assert!(c.m_max.abs() < 1.0, "{}", c.m_max);
    }

    /// Turning the columns 90° puts their strong axis in the frame's plane: stiffer columns,
    /// larger hogging at the beam ends.
    #[test]
    fn rotation_turns_the_strong_axis() {
        let run = |rot: f64| {
            let mut am = AnalyticalModel::default();
            let tol = Tolerance::default();
            let p = |x: f64, z: f64| Point3::new(x, 0.0, z);
            let a0 = node_at(&mut am.nodes, p(0.0, 0.0), &tol);
            let a1 = node_at(&mut am.nodes, p(0.0, 3.0), &tol);
            let b0 = node_at(&mut am.nodes, p(6.0, 0.0), &tol);
            let b1 = node_at(&mut am.nodes, p(6.0, 3.0), &tol);
            am.nodes[a0].support = true;
            am.nodes[b0].support = true;
            let beam = Id::new();
            am.bars.push(bar(beam, MemberKind::Beam, a1, b1, 6.0, 1e-4));
            for (n1, n2) in [(a0, a1), (b0, b1)] {
                let mut c = bar(Id::new(), MemberKind::Column, n1, n2, 3.0, 1e-4);
                c.props.section.i_minor = 1e-6;
                c.rotation = rot;
                am.bars.push(c);
            }
            let mut loads = LoadSet::new();
            loads.insert((beam, "Q".into()), 10_000.0);
            let r = FrameSolver::default().solve(&am, &loads, &[combo(LimitState::Sls)]);
            r.for_element(beam).next().unwrap().m_neg
        };
        let (weak, strong) = (run(0.0), run(90.0));
        assert!(strong < weak - 1_000.0, "rot 0: {weak}, rot 90: {strong}");
    }

    #[test]
    fn condensation_matches_a_propped_cantilever() {
        // fixed at the start, pinned (released) at the end: K for the end rotation vanishes and
        // the uniform-load fixed-end moment moves to the fixed end as qL²/8
        let s = Stiff {
            ea: 1.0,
            eiy: 1.0,
            eiz: 2.0,
            gj: 1.0,
        };
        let l = 4.0;
        let k = k_local(s, l);
        let fe = fixed_end([0.0, -1.0, 0.0], l);
        let (kc, fc) = condense(&k, &fe, &[11]);
        assert!(kc[11].iter().all(|v| *v == 0.0));
        assert!((fc[5] - l * l / 8.0).abs() < 1e-12, "{}", fc[5]);
        assert!((kc[5][5] - 3.0 * s.eiz / l).abs() < 1e-12);
    }

    /// Cantilever column (fixed base) with a horizontal load H at the top and a uniform wind
    /// load w along it: base moment H·h + w·h²/2, top displacement H·h³/3EI + w·h⁴/8EI.
    #[test]
    fn lateral_and_nodal_loads_on_a_cantilever() {
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let a = node_at(&mut am.nodes, Point3::new(0.0, 0.0, 0.0), &tol);
        let b = node_at(&mut am.nodes, Point3::new(0.0, 0.0, 4.0), &tol);
        am.nodes[a].support = true;
        let col = Id::new();
        // column strong axis faces global Y, so bending under X loads uses i_minor = i
        am.bars.push(bar(col, MemberKind::Column, a, b, 4.0, 2e-4));
        let mut loads = LoadSet::new();
        loads.add_line((col, "Q".into()), [3_000.0, 0.0, 0.0]);
        loads.nodal.push(crate::NodalForce {
            position: Point3::new(0.0, 0.0, 4.0),
            case: "Q".into(),
            force: [10_000.0, 0.0, 0.0],
            moment: [0.0; 3],
        });
        let r = FrameSolver::default().solve(&am, &loads, &[combo(LimitState::Sls)]);
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        let c = r.for_element(col).next().unwrap();
        let m_base = 10_000.0 * 4.0 + 3_000.0 * 16.0 / 2.0;
        assert!(
            (c.m_max.abs() - m_base).abs() < 1.0,
            "{} vs {m_base}",
            c.m_max
        );
        let ei = 200e9 * 2e-4;
        let top = 10_000.0 * 64.0 / (3.0 * ei) + 3_000.0 * 256.0 / (8.0 * ei);
        // deflection relative to the chord: the chord follows the top, so check the station
        // displacement before the chord is removed through the end values instead
        let s_top = c.stations.last().unwrap();
        let s_bot = c.stations.first().unwrap();
        assert!(s_top.dy.abs() < 1e-9 && s_bot.dy.abs() < 1e-9);
        assert!(c.deflection > 0.0 && c.deflection < top);
        let n = r.nodes.iter().find(|n| n.position.z > 3.9).unwrap();
        assert!((n.u[0] - top).abs() / top < 1e-6, "{} vs {top}", n.u[0]);
        // the ground holds the whole load, and its moment about global Y
        let [g] = r.reactions.as_slice() else {
            panic!("{:?}", r.reactions)
        };
        let expected = [-22_000.0, 0.0, 0.0, 0.0, -m_base, 0.0];
        for (a, b) in g.f.iter().zip(expected) {
            assert!((a - b).abs() < 1e-3, "{:?}", g.f);
        }
    }

    #[test]
    fn unsupported_structure_is_a_mechanism() {
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let a = node_at(&mut am.nodes, Point3::new(0.0, 0.0, 3.0), &tol);
        let b = node_at(&mut am.nodes, Point3::new(6.0, 0.0, 3.0), &tol);
        let id = Id::new();
        am.bars.push(bar(id, MemberKind::Beam, a, b, 6.0, 1e-4));
        let mut loads = LoadSet::new();
        loads.insert((id, "Q".into()), 1_000.0);
        let r = FrameSolver::default().solve(&am, &loads, &[combo(LimitState::Uls)]);
        assert!(r.members.is_empty());
        assert!(r.warnings.iter().any(|w| w.starts_with("mechanism")));
    }

    // ------------------------------------------------------------ member loads (RFC 0008)

    use crate::{ActionKind, MemberAction, NodalForce};
    use core_bim::LoadDirection;

    fn act(element: Id, direction: LoadDirection, kind: ActionKind) -> MemberAction {
        MemberAction {
            element,
            case: "Q".into(),
            direction,
            kind,
        }
    }

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol * b.abs().max(1.0)
    }

    /// Beam theory, both ends fixed (Roark's Formulas for Stress and Strain, Table 8.1; the
    /// fixed-end moment tables of structural analysis textbooks): a force P at a gives end
    /// moments P·a·b²/L² and P·a²·b/L² and end shears P·b²(3a + b)/L³ and P·a²(a + 3b)/L³; a
    /// load varying from q1 to q2 over the span L²(3q1 + 2q2)/60 and L²(2q1 + 3q2)/60 (a
    /// triangle 0 → q: qL²/30 and qL²/20); a moment M0 at a: M0·b(2a − b)/L² and
    /// M0·a(2b − a)/L²; an axial force or a torque at a splits as b/L and a/L.
    #[test]
    fn fixed_end_forces_match_the_clamped_beam_formulas() {
        let (l, a) = (6.0, 2.0);
        let b = l - a;
        let p = 20_000.0;
        // force P downward (local −y) at a
        let f = fixed_end_loads(
            &PieceLoads {
                forces: vec![(a, [0.0, -p, 0.0])],
                ..Default::default()
            },
            l,
        );
        assert!(close(f[5], p * a * b * b / (l * l), 1e-12), "{}", f[5]);
        assert!(close(f[11], -p * a * a * b / (l * l), 1e-12), "{}", f[11]);
        assert!(close(f[1], p * b * b * (3.0 * a + b) / l.powi(3), 1e-12));
        assert!(close(f[7], p * a * a * (a + 3.0 * b) / l.powi(3), 1e-12));
        // the same in the other bending plane (local z): θy = −dw/dx flips the moments' sign
        let g = fixed_end_loads(
            &PieceLoads {
                forces: vec![(a, [0.0, 0.0, -p])],
                ..Default::default()
            },
            l,
        );
        assert!(close(g[4], -f[5], 1e-12) && close(g[10], -f[11], 1e-12));
        assert!(close(g[2], f[1], 1e-12) && close(g[8], f[7], 1e-12));
        // trapezoid q1 → q2 downward over the span, and the triangle 0 → q
        let (q1, q2) = (3_000.0, 8_000.0);
        let t = fixed_end_loads(
            &PieceLoads {
                dists: vec![(0.0, l, [0.0, -q1, 0.0], [0.0, -q2, 0.0])],
                ..Default::default()
            },
            l,
        );
        assert!(close(t[5], l * l * (3.0 * q1 + 2.0 * q2) / 60.0, 1e-12));
        assert!(close(t[11], -l * l * (2.0 * q1 + 3.0 * q2) / 60.0, 1e-12));
        assert!(close(t[1] + t[7], (q1 + q2) / 2.0 * l, 1e-12));
        let tri = fixed_end_loads(
            &PieceLoads {
                dists: vec![(0.0, l, [0.0; 3], [0.0, -q2, 0.0])],
                ..Default::default()
            },
            l,
        );
        assert!(close(tri[5], q2 * l * l / 30.0, 1e-12));
        assert!(close(tri[11], -q2 * l * l / 20.0, 1e-12));
        // a uniform load over the span gives today's closed form
        let u = fixed_end_loads(
            &PieceLoads {
                dists: vec![(0.0, l, [0.0, -q1, 0.0], [0.0, -q1, 0.0])],
                ..Default::default()
            },
            l,
        );
        let today = fixed_end([0.0, -q1, 0.0], l);
        for i in 0..12 {
            assert!(close(u[i], today[i], 1e-12), "{i}: {} {}", u[i], today[i]);
        }
        // moment M0 about z at a: the supports' moments have the sense of M0
        let m0 = 15_000.0;
        let m = fixed_end_loads(
            &PieceLoads {
                moments: vec![(a, [0.0, 0.0, m0])],
                ..Default::default()
            },
            l,
        );
        assert!(
            close(m[5], m0 * b * (2.0 * a - b) / (l * l), 1e-12),
            "{}",
            m[5]
        );
        assert!(
            close(m[11], m0 * a * (2.0 * b - a) / (l * l), 1e-12),
            "{}",
            m[11]
        );
        assert!(close(m[1], 6.0 * m0 * a * b / l.powi(3), 1e-12));
        // axial force and torque
        let ax = fixed_end_loads(
            &PieceLoads {
                forces: vec![(a, [p, 0.0, 0.0])],
                moments: vec![(a, [m0, 0.0, 0.0])],
                ..Default::default()
            },
            l,
        );
        assert!(close(ax[0], -p * b / l, 1e-12) && close(ax[6], -p * a / l, 1e-12));
        assert!(close(ax[3], -m0 * b / l, 1e-12) && close(ax[9], -m0 * a / l, 1e-12));
    }

    /// The clamped-span deflection of the stations (Macaulay's integration of the moment of the
    /// clamped fixed-end forces) closes at the far end with zero slope: an independent check of
    /// the fixed-end forces of every kind and position, in both planes.
    #[test]
    fn clamped_deflection_closes_at_the_far_end() {
        let l = 5.0;
        let p = PieceLoads {
            forces: vec![(1.2, [100.0, -3_000.0, 2_000.0]), (5.0, [0.0, 700.0, 0.0])],
            moments: vec![(3.1, [0.0, 4_000.0, -2_500.0]), (0.0, [0.0, 0.0, 900.0])],
            dists: vec![
                (0.5, 4.0, [0.0, -1_000.0, 300.0], [0.0, 2_500.0, -800.0]),
                (2.0, 5.0, [0.0, 600.0, 600.0], [0.0, 600.0, 600.0]),
            ],
        };
        let fx = fixed_end_loads(&p, l);
        let e = Elem {
            bar: 0,
            n1: 0,
            n2: 1,
            x0: 0.0,
            l,
            r: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]],
            s: Stiff {
                ea: 1.0,
                eiy: 3e7,
                eiz: 2e7,
                gj: 1.0,
            },
            rel: vec![],
        };
        // end forces of the clamped element: its fixed-end forces alone
        let s = |x: f64| station_with(&e, &fx, &[0.0; 12], [0.0; 3], x, &p, &fx, x >= l);
        let h = 1e-6;
        for (v, slope) in [
            (s(l).dy, (s(l).dy - s(l - h).dy) / h),
            (s(l).dz, (s(l).dz - s(l - h).dz) / h),
        ] {
            assert!(v.abs() < 1e-12, "{v}");
            assert!(slope.abs() < 1e-8, "{slope}");
        }
        // and its internal forces balance at the far end: what is left is the far support
        let end = s(l);
        assert!((end.vy + fx[7]).abs() < 1e-8, "{} {}", end.vy, fx[7]);
        assert!((end.mz - fx[11]).abs() < 1e-8, "{} {}", end.mz, fx[11]);
    }

    /// A simply supported beam: the portal of [`portal`] with pinned beam ends, loaded by the
    /// member actions `acts` (case Q). Returns the beam's result and the two columns'.
    fn simply_supported(
        acts: impl Fn(Id) -> Vec<MemberAction>,
    ) -> (MemberResult, MemberResult, MemberResult) {
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let p = |x: f64, z: f64| Point3::new(x, 0.0, z);
        let a0 = node_at(&mut am.nodes, p(0.0, 0.0), &tol);
        let a1 = node_at(&mut am.nodes, p(0.0, 3.0), &tol);
        let b0 = node_at(&mut am.nodes, p(6.0, 0.0), &tol);
        let b1 = node_at(&mut am.nodes, p(6.0, 3.0), &tol);
        am.nodes[a0].support = true;
        am.nodes[b0].support = true;
        let (beam, c1, c2) = (Id::new(), Id::new(), Id::new());
        let mut bm = bar(beam, MemberKind::Beam, a1, b1, 6.0, 1e-4);
        bm.releases = core_bim::Releases::PINNED;
        am.bars.push(bm);
        am.bars.push(bar(c1, MemberKind::Column, a0, a1, 3.0, 1e-4));
        am.bars.push(bar(c2, MemberKind::Column, b0, b1, 3.0, 1e-4));
        let mut loads = LoadSet::new();
        loads.member = acts(beam);
        let r = FrameSolver::default().solve(&am, &loads, &[combo(LimitState::Sls)]);
        assert!(
            !r.warnings.iter().any(|w| w.starts_with("mechanism")),
            "{:?}",
            r.warnings
        );
        let get = |id| r.for_element(id).next().unwrap().clone();
        (get(beam), get(c1), get(c2))
    }

    /// The station at `x`, on the side after a load there (`right`) or before it.
    fn at(r: &MemberResult, x: f64, right: bool) -> Station {
        let hits: Vec<&Station> = r
            .stations
            .iter()
            .filter(|s| (s.x - x).abs() < 1e-9)
            .collect();
        assert!(!hits.is_empty(), "no station at {x}");
        *if right { hits[hits.len() - 1] } else { hits[0] }
    }

    /// RFC 0008 benchmark 1 (beam theory, e.g. Hibbeler, Mechanics of Materials, beam
    /// deflection tables): a simply supported beam with P at a has M = P·a·b/L, end shears P·b/L
    /// and P·a/L and the deflection P·a²·b²/(3EIL) under the load.
    #[test]
    fn point_load_on_a_simply_supported_beam() {
        let (l, a, p) = (6.0, 2.0, 20_000.0);
        let b = l - a;
        let (r, c1, c2) = simply_supported(|id| {
            vec![act(id, LoadDirection::Gravity, ActionKind::Force { a, p })]
        });
        assert!(close(r.m_pos, p * a * b / l, 1e-9), "{}", r.m_pos);
        assert!(r.m_neg.abs() < 1e-6);
        assert!(close(c1.n, p * b / l, 1e-9) && close(c2.n, p * a / l, 1e-9));
        // shear jumps by P under the load
        assert!(close(at(&r, a, false).vy, p * b / l, 1e-9));
        assert!(close(at(&r, a, true).vy, -p * a / l, 1e-9));
        let ei = 200e9 * 1e-4;
        let d = p * a * a * b * b / (3.0 * ei * l);
        assert!(
            close(-at(&r, a, true).dy, d, 1e-6),
            "{} vs {d}",
            at(&r, a, true).dy
        );
    }

    /// RFC 0008 benchmarks 2–4 on a simply supported beam (statics): a moment M0 at a gives
    /// reactions ±M0/L and a moment jumping from −M0·a/L to M0·b/L; q over the left half gives
    /// reactions 3qL/8 and qL/8 and Mmax = 9qL²/128 at 3L/8; a triangle 0 → q gives
    /// Mmax = qL²/(9√3) at L/√3 from the zero end.
    #[test]
    fn moments_partial_and_triangular_loads_on_a_simply_supported_beam() {
        let l = 6.0;
        // global +Y is the axis of a clockwise moment for a beam along +X seen from −Y
        let (a, m0) = (2.0, 30_000.0);
        let (r, c1, c2) =
            simply_supported(|id| vec![act(id, LoadDirection::Y, ActionKind::Moment { a, m: m0 })]);
        assert!(close(at(&r, a, false).mz, -m0 * a / l, 1e-9), "{}", r.m_neg);
        assert!(
            close(at(&r, a, true).mz, m0 * (l - a) / l, 1e-9),
            "{}",
            r.m_pos
        );
        assert!(close(r.m_neg, -m0 * a / l, 1e-9) && close(r.m_pos, m0 * (l - a) / l, 1e-9));
        assert!(close(c1.n, -m0 / l, 1e-9) && close(c2.n, m0 / l, 1e-9));

        let q = 10_000.0;
        let half = |id| {
            vec![act(
                id,
                LoadDirection::Gravity,
                ActionKind::Distributed {
                    a: 0.0,
                    b: l / 2.0,
                    q1: q,
                    q2: q,
                },
            )]
        };
        let (r, c1, c2) = simply_supported(half);
        assert!(close(c1.n, 3.0 * q * l / 8.0, 1e-9) && close(c2.n, q * l / 8.0, 1e-9));
        assert!(close(r.m_pos, 9.0 * q * l * l / 128.0, 1e-9), "{}", r.m_pos);
        assert!(close(at(&r, 3.0 * l / 8.0, true).mz, r.m_pos, 1e-9));

        let tri = |id| {
            vec![act(
                id,
                LoadDirection::Gravity,
                ActionKind::Distributed {
                    a: 0.0,
                    b: l,
                    q1: 0.0,
                    q2: q,
                },
            )]
        };
        let (r, c1, c2) = simply_supported(tri);
        assert!(close(c1.n, q * l / 6.0, 1e-9) && close(c2.n, q * l / 3.0, 1e-9));
        let mmax = q * l * l / (9.0 * 3f64.sqrt());
        assert!(close(r.m_pos, mmax, 1e-9), "{} vs {mmax}", r.m_pos);
        assert!(close(at(&r, l / 3f64.sqrt(), true).mz, mmax, 1e-9));
    }

    /// A gravity load is a local −y load on a level beam, and a global −Y one a local +z load
    /// (beam along X at rotation 0: y = Z, z = x × y = −Y): the same results either way.
    #[test]
    fn local_and_global_directions_agree() {
        let point =
            |d: LoadDirection, p: f64| move |id| vec![act(id, d, ActionKind::Force { a: 2.5, p })];
        let (g, _, _) = simply_supported(point(LoadDirection::Gravity, 20_000.0));
        let (y, _, _) = simply_supported(point(LoadDirection::LocalY, -20_000.0));
        assert_eq!(g.stations.len(), y.stations.len());
        for (s, t) in g.stations.iter().zip(&y.stations) {
            assert!(close(s.mz, t.mz, 1e-9) && close(s.vy, t.vy, 1e-9) && close(s.dy, t.dy, 1e-6));
        }
        let (gy, _, _) = simply_supported(point(LoadDirection::Y, -8_000.0));
        let (lz, _, _) = simply_supported(point(LoadDirection::LocalZ, 8_000.0));
        assert!(gy.m_minor.abs() > 1_000.0, "{}", gy.m_minor);
        for (s, t) in gy.stations.iter().zip(&lz.stations) {
            assert!(close(s.my, t.my, 1e-9) && close(s.vz, t.vz, 1e-9) && close(s.dz, t.dz, 1e-6));
        }
    }

    /// RFC 0008 benchmark 7: a beam split at midspan by a beam framing into it. A force at the
    /// split node gives the results of a nodal load there, and a moment there the jump of the
    /// moment diagram; a partial load across the split gives those of its two parts.
    #[test]
    fn loads_at_and_across_a_split_node() {
        let run = |acts: &dyn Fn(Id) -> Vec<MemberAction>, nodal: Option<NodalForce>| {
            let mut am = AnalyticalModel::default();
            let tol = Tolerance::default();
            let p = |x: f64, y: f64, z: f64| Point3::new(x, y, z);
            let n: Vec<usize> = [
                p(0.0, 0.0, 0.0),
                p(0.0, 0.0, 3.0),
                p(6.0, 0.0, 0.0),
                p(6.0, 0.0, 3.0),
                p(3.0, 0.0, 3.0),
                p(3.0, 5.0, 0.0),
                p(3.0, 5.0, 3.0),
            ]
            .into_iter()
            .map(|q| node_at(&mut am.nodes, q, &tol))
            .collect();
            for i in [0, 2, 5] {
                am.nodes[n[i]].support = true;
            }
            let (main, sec) = (Id::new(), Id::new());
            am.bars
                .push(bar(main, MemberKind::Beam, n[1], n[3], 6.0, 1e-4));
            am.bars
                .push(bar(sec, MemberKind::Beam, n[4], n[6], 5.0, 1e-4));
            for (a, b) in [(0, 1), (2, 3), (5, 6)] {
                am.bars
                    .push(bar(Id::new(), MemberKind::Column, n[a], n[b], 3.0, 1e-4));
            }
            let mut loads = LoadSet::new();
            loads.member = acts(main);
            loads.nodal.extend(nodal);
            let r = FrameSolver::default().solve(&am, &loads, &[combo(LimitState::Uls)]);
            assert!(
                !r.warnings.iter().any(|w| w.starts_with("mechanism")),
                "{:?}",
                r.warnings
            );
            (r.clone(), r.for_element(main).next().unwrap().clone())
        };
        let mid = Point3::new(3.0, 0.0, 3.0);
        let (a, ma) = run(
            &|id| {
                vec![act(
                    id,
                    LoadDirection::Gravity,
                    ActionKind::Force {
                        a: 3.0,
                        p: 20_000.0,
                    },
                )]
            },
            None,
        );
        let (b, mb) = run(
            &|_| vec![],
            Some(NodalForce {
                position: mid,
                case: "Q".into(),
                force: [0.0, 0.0, -20_000.0],
                moment: [0.0; 3],
            }),
        );
        for (x, y) in a.nodes.iter().zip(&b.nodes) {
            for d in 0..6 {
                assert!((x.u[d] - y.u[d]).abs() < 1e-12, "{:?} {:?}", x.u, y.u);
            }
        }
        for (x, y) in a.members.iter().zip(&b.members) {
            assert!(close(x.m_max, y.m_max, 1e-9) && close(x.n, y.n, 1e-9));
        }
        // the load at the node is applied once: both sides of the node are reported
        assert_eq!(ma.stations.len(), mb.stations.len() + 1);
        // the shear jumps under the load (less the secondary beam's support), the moment not
        let jump = at(&ma, 3.0, false).vy - at(&ma, 3.0, true).vy;
        assert!(jump > 1_000.0, "{jump}");
        assert!(close(at(&ma, 3.0, false).mz, at(&ma, 3.0, true).mz, 1e-9));

        // a moment at the split node acts as a nodal moment there (local z is −Y), and the
        // main beam's moment diagram jumps under it
        let m0 = 12_000.0;
        let (c, mc) = run(
            &|id| {
                vec![act(
                    id,
                    LoadDirection::LocalZ,
                    ActionKind::Moment { a: 3.0, m: m0 },
                )]
            },
            None,
        );
        let (d, _) = run(
            &|_| vec![],
            Some(NodalForce {
                position: mid,
                case: "Q".into(),
                force: [0.0; 3],
                moment: [0.0, -m0, 0.0],
            }),
        );
        for (x, y) in c.nodes.iter().zip(&d.nodes) {
            for k in 0..6 {
                assert!((x.u[k] - y.u[k]).abs() < 1e-12, "{:?} {:?}", x.u, y.u);
            }
        }
        let jump = at(&mc, 3.0, false).mz - at(&mc, 3.0, true).mz;
        assert!(jump > 1_000.0 && jump <= m0 + 1e-6, "{jump}");

        // a trapezoid from 1 to 5 m across the split equals its two parts
        let (q1, q2) = (2_000.0, 10_000.0);
        let qm = q1 + (q2 - q1) * (3.0 - 1.0) / 4.0;
        let dist = |a: f64, b: f64, q1: f64, q2: f64| ActionKind::Distributed { a, b, q1, q2 };
        let (whole, mw) = run(
            &|id| vec![act(id, LoadDirection::Gravity, dist(1.0, 5.0, q1, q2))],
            None,
        );
        let (parts, mp) = run(
            &|id| {
                vec![
                    act(id, LoadDirection::Gravity, dist(1.0, 3.0, q1, qm)),
                    act(id, LoadDirection::Gravity, dist(3.0, 5.0, qm, q2)),
                ]
            },
            None,
        );
        for (x, y) in whole.nodes.iter().zip(&parts.nodes) {
            for d in 0..6 {
                assert!((x.u[d] - y.u[d]).abs() < 1e-12);
            }
        }
        assert_eq!(mw.stations.len(), mp.stations.len());
        for (s, t) in mw.stations.iter().zip(&mp.stations) {
            assert!(close(s.mz, t.mz, 1e-9) && close(s.vy, t.vy, 1e-9));
        }
    }

    /// RFC 0008 benchmark 8 (statics of a cantilever): a column fixed at its base with a
    /// horizontal force P at height a has the base moment P·a and nothing above a; a torque T
    /// (`local_x`) at a gives the base torsion T.
    #[test]
    fn cantilever_column_with_a_force_and_a_torque_along_it() {
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let a0 = node_at(&mut am.nodes, Point3::new(0.0, 0.0, 0.0), &tol);
        let a1 = node_at(&mut am.nodes, Point3::new(0.0, 0.0, 4.0), &tol);
        am.nodes[a0].support = true;
        let col = Id::new();
        am.bars
            .push(bar(col, MemberKind::Column, a0, a1, 4.0, 2e-4));
        let (p, a, t) = (10_000.0, 2.5, 3_000.0);
        let mut loads = LoadSet::new();
        loads.member = vec![
            act(col, LoadDirection::X, ActionKind::Force { a, p }),
            act(
                col,
                LoadDirection::LocalX,
                ActionKind::Moment { a: 1.0, m: t },
            ),
        ];
        let r = FrameSolver::default().solve(&am, &loads, &[combo(LimitState::Sls)]);
        let c = r.for_element(col).next().unwrap();
        assert!(close(c.m_max.abs(), p * a, 1e-9), "{}", c.m_max);
        assert!(at(c, 3.0, true).my.abs() < 1e-6 && at(c, 3.0, true).mz.abs() < 1e-6);
        assert!(close(at(c, 0.0, true).t, t, 1e-9), "{}", at(c, 0.0, true).t);
        assert!(at(c, 1.0, true).t.abs() < 1e-6, "{}", at(c, 1.0, true).t);
        // top displacement of a cantilever under P at a: P·a²(3h − a)/(6EI)
        let ei = 200e9 * 2e-4;
        let top = p * a * a * (3.0 * 4.0 - a) / (6.0 * ei);
        let n = r.nodes.iter().find(|n| n.position.z > 3.9).unwrap();
        assert!(close(n.u[0], top, 1e-9), "{} vs {top}", n.u[0]);
    }

    // ------------------------------------------------------------ RFC 0008, phase 2

    const ALPHA: f64 = 1.2e-5;

    /// A beam along X at z = 3 of length `l` whose both end joints are supports (exactly
    /// fixed-fixed, unlike a portal), with the j end's base condition `right`, its major axis
    /// released at the j end when `released`, under the loads that `loads` makes for it (case
    /// Q). Local axes: y = +Z (depth 0.3 m), z = −Y (width 0.15 m).
    fn clamped_beam(
        l: f64,
        released: bool,
        right: Option<crate::BaseSupport>,
        loads: impl FnOnce(Id) -> LoadSet,
    ) -> (MemberResult, AnalysisResults) {
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let a = node_at(&mut am.nodes, Point3::new(0.0, 0.0, 3.0), &tol);
        let b = node_at(&mut am.nodes, Point3::new(l, 0.0, 3.0), &tol);
        am.nodes[a].support = true;
        am.nodes[b].support = true;
        am.nodes[b].base = right;
        let beam = Id::new();
        let mut bm = bar(beam, MemberKind::Beam, a, b, l, 1e-4);
        if released {
            bm.releases.end.major = true;
        }
        am.bars.push(bm);
        let r = FrameSolver::default().solve(&am, &loads(beam), &[combo(LimitState::Sls)]);
        assert!(
            !r.warnings.iter().any(|w| w.starts_with("mechanism")),
            "{:?}",
            r.warnings
        );
        let m = r.for_element(beam).next().unwrap().clone();
        (m, r)
    }

    fn thermal(element: Id, dt: V3) -> crate::ThermalAction {
        crate::ThermalAction {
            element,
            case: "Q".into(),
            dt: dt[0],
            dt_y: dt[1],
            dt_z: dt[2],
        }
    }

    fn imposed(x: f64, z: f64, u: [f64; 6]) -> crate::ImposedAction {
        crate::ImposedAction {
            position: Point3::new(x, 0.0, z),
            case: "Q".into(),
            u,
        }
    }

    fn joint(r: &AnalysisResults, x: f64, z: f64) -> [f64; 6] {
        r.nodes
            .iter()
            .find(|n| (n.position.x - x).abs() < 1e-9 && (n.position.z - z).abs() < 1e-9)
            .unwrap()
            .u
    }

    /// RFC 0008 benchmarks 10 and 11 (thermal stresses of restrained members, e.g. Timoshenko
    /// & Goodier, Theory of Elasticity, ch. 14; Ghali & Neville, Structural Analysis, the
    /// fixed-end forces of temperature): a fixed-fixed beam warmed by ΔT carries
    /// N = E·A·α·ΔT in compression and no moment; a difference ΔT across the depth h gives a
    /// constant M = E·I·α·ΔT/h (sagging, the warmer top compressed) and no deflection, and
    /// across the width b the weak-axis M = E·Iy·α·ΔT/b; a cantilever under the gradient bends
    /// freely, tip deflection α·ΔT·L²/(2h) away from the warmer face, with no forces; propped
    /// at the far end, the fixed end takes 3·E·I·α·ΔT/(2h).
    #[test]
    fn temperature_on_restrained_and_free_beams() {
        let (l, dt) = (6.0, 25.0);
        let (e, area, iz, iy, h, b) = (200e9, 0.01, 1e-4, 1e-5, 0.3, 0.15);
        let set = |acts: Vec<crate::ThermalAction>| LoadSet {
            thermal: acts,
            ..Default::default()
        };
        let (m, r) = clamped_beam(l, false, None, |id| set(vec![thermal(id, [dt, 0.0, 0.0])]));
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        assert!(close(m.n, e * area * ALPHA * dt, 1e-12), "{}", m.n);
        assert!(m.m_max.abs() < 1e-6 && m.deflection < 1e-12, "{m:?}");

        let (m, _) = clamped_beam(l, false, None, |id| set(vec![thermal(id, [0.0, dt, 0.0])]));
        let mz = e * iz * ALPHA * dt / h;
        assert!(m.stations.iter().all(|s| close(s.mz, mz, 1e-9)), "{m:?}");
        assert!(m.v_max < 1e-6 && m.n.abs() < 1e-6 && m.deflection < 1e-12);

        let (m, _) = clamped_beam(l, false, None, |id| set(vec![thermal(id, [0.0, 0.0, dt])]));
        assert!(
            close(m.m_minor.abs(), e * iy * ALPHA * dt / b, 1e-9),
            "{}",
            m.m_minor
        );
        assert!(m.v_minor < 1e-6 && m.deflection < 1e-12);

        // propped cantilever: the j end released
        let (m, _) = clamped_beam(l, true, None, |id| set(vec![thermal(id, [0.0, dt, 0.0])]));
        assert!(close(m.m_pos, 1.5 * mz, 1e-9), "{}", m.m_pos);
        assert!(close(at(&m, 0.0, true).mz, 1.5 * mz, 1e-9));
        assert!(at(&m, l, false).mz.abs() < 1e-6);

        // cantilever: only the i end supported
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let a = node_at(&mut am.nodes, Point3::new(0.0, 0.0, 3.0), &tol);
        let c = node_at(&mut am.nodes, Point3::new(l, 0.0, 3.0), &tol);
        am.nodes[a].support = true;
        let beam = Id::new();
        am.bars.push(bar(beam, MemberKind::Beam, a, c, l, 1e-4));
        let r = FrameSolver::default().solve(
            &am,
            &set(vec![thermal(beam, [dt, dt, 0.0])]),
            &[combo(LimitState::Sls)],
        );
        let m = r.for_element(beam).next().unwrap();
        assert!(m.m_max.abs() < 1e-6 && m.n.abs() < 1e-6 && m.v_max < 1e-6);
        let tip = joint(&r, l, 3.0);
        assert!(
            close(tip[2], -ALPHA * dt * l * l / (2.0 * h), 1e-9),
            "{tip:?}"
        );
        assert!(close(tip[0], ALPHA * dt * l, 1e-9), "{tip:?}");
        // the deflection relative to the chord: α·ΔT·L²/(8h) at midspan
        assert!(close(m.deflection, ALPHA * dt * l * l / (8.0 * h), 1e-9));
    }

    /// RFC 0008 benchmarks 9 and 14: a cantilever column warmed by ΔT grows by α·ΔT·h with no
    /// forces; a rotation θ of its base about Y tilts it, top displacement θ·h along X.
    #[test]
    fn cantilever_column_expands_and_tilts_freely() {
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let a0 = node_at(&mut am.nodes, Point3::new(0.0, 0.0, 0.0), &tol);
        let a1 = node_at(&mut am.nodes, Point3::new(0.0, 0.0, 4.0), &tol);
        am.nodes[a0].support = true;
        let col = Id::new();
        am.bars
            .push(bar(col, MemberKind::Column, a0, a1, 4.0, 2e-4));
        let (dt, theta) = (30.0, 0.002);
        let loads = LoadSet {
            thermal: vec![thermal(col, [dt, 0.0, 0.0])],
            imposed: vec![imposed(0.0, 0.0, [0.0, 0.0, 0.0, 0.0, theta, 0.0])],
            ..Default::default()
        };
        let r = FrameSolver::default().solve(&am, &loads, &[combo(LimitState::Sls)]);
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        let c = r.for_element(col).next().unwrap();
        assert!(
            c.n.abs() < 1e-6 && c.m_max.abs() < 1e-6 && c.v_max < 1e-6,
            "{c:?}"
        );
        let top = joint(&r, 0.0, 4.0);
        assert!(close(top[2], ALPHA * dt * 4.0, 1e-9), "{top:?}");
        assert!(close(top[0], theta * 4.0, 1e-9), "{top:?}");
        assert!(close(top[4], theta, 1e-9), "{top:?}");
        // the base joint shows the imposed rotation
        assert!(close(joint(&r, 0.0, 0.0)[4], theta, 1e-12));
    }

    /// RFC 0008 benchmarks 12 and 13 (slope-deflection equations, e.g. Hibbeler, Structural
    /// Analysis, ch. 11): a fixed-fixed beam whose end settles by δ has end moments 6EIδ/L² and
    /// shear 12EIδ/L³ (3EIδ/L² with the far end released); a rotation θ imposed at one end gives
    /// 4EIθ/L there and 2EIθ/L at the other.
    #[test]
    fn settlement_and_rotation_of_a_fixed_end() {
        let (l, delta, theta) = (6.0, 0.01, 0.002);
        let ei = 200e9 * 1e-4;
        let settle = |_: Id| LoadSet {
            imposed: vec![imposed(l, 3.0, [0.0, 0.0, -delta, 0.0, 0.0, 0.0])],
            ..Default::default()
        };
        let (m, r) = clamped_beam(l, false, None, settle);
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        assert!(
            close(m.m_max.abs(), 6.0 * ei * delta / (l * l), 1e-9),
            "{}",
            m.m_max
        );
        assert!(
            close(m.v_max, 12.0 * ei * delta / l.powi(3), 1e-9),
            "{}",
            m.v_max
        );
        assert!(close(joint(&r, l, 3.0)[2], -delta, 1e-12));
        // deflection is measured from the chord: the settlement itself is not counted
        assert!(m.deflection < 0.1 * delta, "{}", m.deflection);

        let (m, _) = clamped_beam(l, true, None, settle);
        assert!(
            close(m.m_max.abs(), 3.0 * ei * delta / (l * l), 1e-9),
            "{}",
            m.m_max
        );
        assert!(at(&m, l, false).mz.abs() < 1e-6);

        let (m, _) = clamped_beam(l, false, None, |_| LoadSet {
            imposed: vec![imposed(0.0, 3.0, [0.0, 0.0, 0.0, 0.0, theta, 0.0])],
            ..Default::default()
        });
        assert!(close(
            at(&m, 0.0, true).mz.abs(),
            4.0 * ei * theta / l,
            1e-9
        ));
        assert!(close(at(&m, l, false).mz.abs(), 2.0 * ei * theta / l, 1e-9));
    }

    /// RFC 0008 benchmark 15 on an exact fixed-fixed beam: the far support on a vertical spring
    /// kz (RFC 0004) whose ground settles by δ moves by δ·kz/(kz + 12EI/L³), and the end moments
    /// are 6EI/L² times that. Records of one base and case add up; movements on free degrees of
    /// freedom and away from the supports are reported.
    #[test]
    fn settlement_under_a_spring_moves_its_ground_end() {
        use crate::BaseSupport;
        let (l, delta) = (6.0, 0.01);
        let ei = 200e9 * 1e-4;
        let kz = 5e6;
        let spring = BaseSupport::Springs([None, None, Some(kz), None, None, Some(0.0)]);
        let (m, r) = clamped_beam(l, false, Some(spring), |_| LoadSet {
            imposed: vec![
                imposed(l, 3.0, [0.0, 0.0, -delta / 2.0, 0.0, 0.0, 0.0]),
                imposed(l, 3.0, [0.0, 0.0, -delta / 2.0, 0.0, 0.0, 0.01]),
                imposed(3.0, 3.0, [0.0, 0.0, -delta, 0.0, 0.0, 0.0]),
            ],
            ..Default::default()
        });
        let u = delta * kz / (kz + 12.0 * ei / l.powi(3));
        assert!(
            close(joint(&r, l, 3.0)[2], -u, 1e-9),
            "{:?}",
            joint(&r, l, 3.0)
        );
        assert!(
            close(m.m_max.abs(), 6.0 * ei * u / (l * l), 1e-9),
            "{}",
            m.m_max
        );
        let warned = |s: &str| r.warnings.iter().filter(|w| w.contains(s)).count();
        assert_eq!(
            warned("rz on free degrees of freedom"),
            1,
            "{:?}",
            r.warnings
        );
        assert_eq!(warned("not at a supported joint"), 1, "{:?}", r.warnings);
    }

    /// Cantilever column (8 pieces, fixed base) under an axial load `p` (positive down) and a
    /// lateral load `h` at the top; returns the top's lateral displacement and the warnings.
    fn cantilever(second_order: bool, p: f64, h: f64) -> (f64, Vec<String>) {
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let n = 8;
        let l = 4.0;
        let ids: Vec<usize> = (0..=n)
            .map(|k| {
                node_at(
                    &mut am.nodes,
                    Point3::new(0.0, 0.0, l * k as f64 / n as f64),
                    &tol,
                )
            })
            .collect();
        am.nodes[ids[0]].support = true;
        for k in 0..n {
            am.bars.push(bar(
                Id::new(),
                MemberKind::Column,
                ids[k],
                ids[k + 1],
                l / n as f64,
                1e-5,
            ));
        }
        let mut loads = LoadSet::new();
        loads.nodal.push(crate::NodalForce {
            position: Point3::new(0.0, 0.0, l),
            case: "Q".into(),
            force: [h, 0.0, -p],
            moment: [0.0; 3],
        });
        let r = FrameSolver {
            second_order,
            ..Default::default()
        }
        .solve(&am, &loads, &[combo(LimitState::Uls)]);
        let top = r
            .nodes
            .iter()
            .find(|n| (n.position.z - l).abs() < 1e-9)
            .map_or(f64::NAN, |n| n.u[0]);
        (top, r.warnings)
    }

    /// Exact second-order deflection of a cantilever under P and H (Timoshenko & Gere):
    /// δ = H (tan kL / k − L) / P, k = √(P / EI); at P = Pcr/2 it is about twice the linear one.
    #[test]
    fn p_delta_cantilever_matches_the_exact_amplification() {
        let (ei, l, h) = (200e9 * 1e-5, 4.0, 1_000.0);
        let pcr = std::f64::consts::PI.powi(2) * ei / (4.0 * l * l);
        let p = 0.5 * pcr;
        let (lin, w1) = cantilever(false, p, h);
        let (sec, w2) = cantilever(true, p, h);
        assert!(w1.is_empty() && w2.is_empty(), "{w1:?} {w2:?}");
        assert!((lin - h * l.powi(3) / (3.0 * ei)).abs() < 1e-9 * lin.abs());
        let k = (p / ei).sqrt();
        let exact = h * ((k * l).tan() / k - l) / p;
        assert!(
            (sec / exact - 1.0).abs() < 2e-3,
            "P-Delta {sec}, exact {exact}"
        );
        // tension stiffens: the same load pulling up deflects less than the linear analysis
        let (tens, _) = cantilever(true, -p, h);
        assert!(tens < lin && tens > 0.0);
        // without axial load the second-order analysis is the linear one
        let (zero, _) = cantilever(true, 0.0, h);
        assert!((zero - lin).abs() < 1e-12);
    }

    #[test]
    fn p_delta_above_the_critical_load_is_reported() {
        let (ei, l) = (200e9 * 1e-5, 4.0);
        let pcr = std::f64::consts::PI.powi(2) * ei / (4.0 * l * l);
        let (_, w) = cantilever(true, 1.3 * pcr, 1_000.0);
        assert!(w.iter().any(|m| m.contains("critical load")), "{w:?}");
    }
}
