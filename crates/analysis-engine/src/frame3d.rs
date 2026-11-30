//! Linear 3D frame solver (direct stiffness method).
//!
//! - Euler–Bernoulli frame elements with 6 DOF per node (axial, two bending planes, torsion).
//! - Uniform line loads (gravity, global −Z) become fixed-end forces; combinations are solved
//!   directly (one factorization, one solve per combination).
//! - Supports: the column bases found by [`crate::derive`], fixed or pinned.
//! - A node lying inside another member splits it for analysis, so beams framing into beams
//!   are connected; results are gathered back per physical member.
//! - End releases (hinges) by static condensation of the element; braces are pinned by
//!   default. The section rotation turns the local axes about the member axis.
//! - The stiffness matrix is stored as a skyline (variable band) after reverse Cuthill–McKee
//!   node ordering and factored as LDLᵀ. Rotations with no stiffness (e.g. a beam spinning about
//!   its own axis on pins) are restrained with a warning; a translation with no stiffness is a
//!   mechanism and stops the analysis.
//!
//! Local axes: x along the member; y is the section depth direction (for non-vertical members
//! the projection of global Z, for vertical members global Y), z = x × y. Strong-axis bending
//! (displacement along y, moment about z) uses `i_major`.

// Matrix code indexes several arrays with the same counters; ranges read clearer here.
#![allow(clippy::needless_range_loop)]

use std::collections::{BTreeMap, VecDeque};

use core_bim::{Combination, Id, LimitState, MemberKind};

use crate::{
    AnalysisResults, AnalyticalModel, Bar, LoadSet, MemberResult, NodeResult, Solver, Station,
};

/// Stations per analysis element (including both ends).
const STATIONS: usize = 9;

#[derive(Default)]
pub struct FrameSolver {
    /// Pinned column bases (translations restrained) instead of fixed.
    pub pinned_bases: bool,
}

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
fn local_axes(a: V3, b: V3, rotation: f64) -> [V3; 3] {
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
struct Stiff {
    ea: f64,
    eiy: f64,
    eiz: f64,
    gj: f64,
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
fn k_local(s: Stiff, l: f64) -> [[f64; 12]; 12] {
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

/// One analysis element: a whole member or a piece of one split at interior nodes.
struct Elem {
    bar: usize,
    n1: usize,
    n2: usize,
    /// Distance of the element's start from the member's start (m).
    x0: f64,
    l: f64,
    r: [V3; 3],
    s: Stiff,
    /// Released local DOFs (θy = 4/10 minor, θz = 5/11 major at start/end).
    rel: Vec<usize>,
}

/// Solves the small dense system `a x = b` (Gaussian elimination, partial pivoting).
fn solve_small(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Vec<f64> {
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
fn condense(k: &[[f64; 12]; 12], f: &[f64; 12], rel: &[usize]) -> ([[f64; 12]; 12], [f64; 12]) {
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
fn recover_released(k: &[[f64; 12]; 12], f: &[f64; 12], rel: &[usize], u: &mut [f64; 12]) {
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

// ---------------------------------------------------------------------------------- skyline

/// Symmetric matrix in skyline storage: column j keeps rows first[j]..=j.
struct Skyline {
    first: Vec<usize>,
    start: Vec<usize>,
    data: Vec<f64>,
}

impl Skyline {
    fn new(first: Vec<usize>) -> Self {
        let mut start = Vec::with_capacity(first.len() + 1);
        let mut at = 0;
        for (j, f) in first.iter().enumerate() {
            start.push(at);
            at += j - f + 1;
        }
        start.push(at);
        Self {
            first,
            start,
            data: vec![0.0; at],
        }
    }
    fn idx(&self, i: usize, j: usize) -> usize {
        // i <= j and i >= first[j]
        self.start[j] + (i - self.first[j])
    }
    fn add(&mut self, i: usize, j: usize, v: f64) {
        let (i, j) = if i <= j { (i, j) } else { (j, i) };
        let k = self.idx(i, j);
        self.data[k] += v;
    }
    fn get(&self, i: usize, j: usize) -> f64 {
        if i < self.first[j] {
            0.0
        } else {
            self.data[self.idx(i, j)]
        }
    }

    /// In-place LDLᵀ (Bathe's active column method). Returns equations with a zero pivot,
    /// which the caller restrains (`penalty` replaces their pivot).
    fn factor(&mut self, penalty: f64) -> Vec<usize> {
        let n = self.first.len();
        let mut weak = vec![];
        let mut d = vec![0.0; n];
        for j in 0..n {
            let fj = self.first[j];
            // g_ij for i in fj..j
            for i in fj..j {
                let fi = self.first[i];
                let r0 = fi.max(fj);
                let mut g = self.data[self.idx(i, j)];
                for r in r0..i {
                    g -= self.data[self.idx(r, i)] * self.data[self.idx(r, j)];
                }
                let k = self.idx(i, j);
                self.data[k] = g;
            }
            let mut dj = self.data[self.idx(j, j)];
            let scale = dj.abs().max(1.0);
            for r in fj..j {
                let k = self.idx(r, j);
                let g = self.data[k];
                let l = g / d[r];
                dj -= l * g;
                self.data[k] = l;
            }
            if dj.abs() <= 1e-9 * scale {
                weak.push(j);
                dj = penalty;
            }
            d[j] = dj;
            let k = self.idx(j, j);
            self.data[k] = dj;
        }
        weak
    }

    fn solve(&self, b: &mut [f64]) {
        let n = self.first.len();
        for j in 0..n {
            let mut s = b[j];
            for r in self.first[j]..j {
                s -= self.data[self.idx(r, j)] * b[r];
            }
            b[j] = s;
        }
        for j in 0..n {
            b[j] /= self.data[self.idx(j, j)];
        }
        for j in (0..n).rev() {
            let x = b[j];
            for r in self.first[j]..j {
                b[r] -= self.data[self.idx(r, j)] * x;
            }
        }
    }
}

/// Reverse Cuthill–McKee ordering of nodes (smaller profile).
fn rcm(n: usize, edges: &[(usize, usize)]) -> Vec<usize> {
    let mut adj = vec![vec![]; n];
    for &(a, b) in edges {
        if a != b {
            adj[a].push(b);
            adj[b].push(a);
        }
    }
    for a in adj.iter_mut() {
        a.sort_unstable();
        a.dedup();
    }
    let mut order = Vec::with_capacity(n);
    let mut seen = vec![false; n];
    let mut by_degree: Vec<usize> = (0..n).collect();
    by_degree.sort_by_key(|&i| adj[i].len());
    for &s in &by_degree {
        if seen[s] {
            continue;
        }
        seen[s] = true;
        let mut q = VecDeque::from([s]);
        while let Some(v) = q.pop_front() {
            order.push(v);
            let mut nb: Vec<usize> = adj[v].iter().copied().filter(|&u| !seen[u]).collect();
            nb.sort_by_key(|&u| adj[u].len());
            for u in nb {
                seen[u] = true;
                q.push_back(u);
            }
        }
    }
    order.reverse();
    let mut pos = vec![0; n];
    for (i, &v) in order.iter().enumerate() {
        pos[v] = i;
    }
    pos
}

// ---------------------------------------------------------------------------------- solver

impl Solver for FrameSolver {
    fn name(&self) -> &'static str {
        if self.pinned_bases {
            "frame3d-v1 (pinned bases)"
        } else {
            "frame3d-v1"
        }
    }

    fn solve(
        &self,
        am: &AnalyticalModel,
        loads: &LoadSet,
        combos: &[Combination],
    ) -> AnalysisResults {
        let mut warnings = am.warnings.clone();
        let pos = |n: usize| -> V3 {
            let p = am.nodes[n].position;
            [p.x, p.y, p.z]
        };

        // ---- split members at interior nodes
        let mut elems: Vec<Elem> = vec![];
        for (bi, bar) in am.bars.iter().enumerate() {
            let (a, b) = (pos(bar.n1), pos(bar.n2));
            let l = dot(sub(b, a), sub(b, a)).sqrt();
            if l < 1e-9 {
                continue;
            }
            let dir = norm(sub(b, a));
            let mut inner: Vec<(f64, usize)> = am
                .nodes
                .iter()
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

        // ---- equations: restrained DOFs at supports, RCM node order
        let nn = am.nodes.len();
        let order = rcm(nn, &elems.iter().map(|e| (e.n1, e.n2)).collect::<Vec<_>>());
        let mut eq: Vec<[Option<usize>; 6]> = vec![[None; 6]; nn];
        let mut by_pos: Vec<usize> = (0..nn).collect();
        by_pos.sort_by_key(|&i| order[i]);
        let mut next = 0;
        let used: Vec<bool> = {
            let mut u = vec![false; nn];
            for e in &elems {
                u[e.n1] = true;
                u[e.n2] = true;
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
        let dofs = |e: &Elem| -> [Option<usize>; 12] {
            let mut out = [None; 12];
            out[..6].copy_from_slice(&eq[e.n1]);
            out[6..].copy_from_slice(&eq[e.n2]);
            out
        };

        // ---- global element matrices (Tᵀ k T) and assembly
        let mut first: Vec<usize> = (0..neq).collect();
        for e in &elems {
            let ds: Vec<usize> = dofs(e).iter().flatten().copied().collect();
            if let Some(&m) = ds.iter().min() {
                for &d in &ds {
                    first[d] = first[d].min(m);
                }
            }
        }
        let mut k = Skyline::new(first);
        let mut kg_all = Vec::with_capacity(elems.len());
        for e in &elems {
            let kl = k_local(e.s, e.l);
            let (kc, _) = condense(&kl, &[0.0; 12], &e.rel);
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
            kg_all.push(kl);
        }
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
        let diag_max = (0..neq).map(|j| k.get(j, j).abs()).fold(1.0, f64::max);
        let weak = k.factor(diag_max * 1e6);
        // which node/dof each equation is
        let mut who = vec![(0usize, 0usize); neq];
        for (n, row) in eq.iter().enumerate() {
            for (d, e) in row.iter().enumerate() {
                if let Some(e) = e {
                    who[*e] = (n, d);
                }
            }
        }
        let mut mechanism = false;
        let mut restrained_rot = 0;
        for w in &weak {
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
        if mechanism {
            return AnalysisResults {
                model_revision: am.model_revision,
                solver: self.name().into(),
                combinations: combos.to_vec(),
                members: vec![],
                warnings,
                nodes: vec![],
            };
        }

        for nl in &loads.nodal {
            if !am.nodes.iter().any(|n| {
                n.position
                    .approx_eq(&nl.position, &core_bim::Tolerance::default())
            }) {
                let p = nl.position;
                warnings.push(format!(
                    "nodal load at ({:.3}, {:.3}, {:.3}) is not at a joint and was ignored",
                    p.x, p.y, p.z
                ));
            }
        }

        // ---- solve each combination
        let mut members = vec![];
        let mut node_results = vec![];
        for c in combos {
            let q_of = |id: Id| -> V3 {
                let mut v = [0.0; 3];
                for (case, f) in &c.factors {
                    let l = loads.vector(id, case);
                    for i in 0..3 {
                        v[i] += f * l[i];
                    }
                }
                v
            };
            // local uniform load of each element: gravity q (N/m, positive down) as global −Z
            let ql: Vec<V3> = elems
                .iter()
                .map(|e| {
                    let g = q_of(am.bars[e.bar].element);
                    [dot(e.r[0], g), dot(e.r[1], g), dot(e.r[2], g)]
                })
                .collect();
            let mut rhs = vec![0.0; neq];
            for ((e, q), kl) in elems.iter().zip(&ql).zip(&kg_all) {
                let (_, fe) = condense(kl, &fixed_end(*q, e.l), &e.rel);
                let pg = transform_back(&fe, &e.r);
                for (i, d) in dofs(e).iter().enumerate() {
                    if let Some(d) = d {
                        rhs[*d] -= pg[i];
                    }
                }
            }
            for nl in &loads.nodal {
                let Some(f) = c
                    .factors
                    .iter()
                    .find(|(case, _)| *case == nl.case)
                    .map(|x| x.1)
                else {
                    continue;
                };
                let Some(n) = am.nodes.iter().find(|n| {
                    n.position
                        .approx_eq(&nl.position, &core_bim::Tolerance::default())
                }) else {
                    continue;
                };
                for d in 0..6 {
                    let v = if d < 3 { nl.force[d] } else { nl.moment[d - 3] };
                    if let Some(e) = eq[n.index][d] {
                        rhs[e] += f * v;
                    }
                }
            }
            for w in &weak {
                rhs[*w] = 0.0;
            }
            k.solve(&mut rhs);
            let u_of = |n: usize, d: usize| eq[n][d].map(|e| rhs[e]).unwrap_or(0.0);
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
            for ((e, q), kl) in elems.iter().zip(&ql).zip(&kg_all) {
                let mut ug = [0.0; 12];
                for d in 0..6 {
                    ug[d] = u_of(e.n1, d);
                    ug[6 + d] = u_of(e.n2, d);
                }
                let mut ul = transform_vec(&ug, &e.r);
                let fe = fixed_end(*q, e.l);
                recover_released(kl, &fe, &e.rel, &mut ul);
                let mut f = [0.0; 12];
                for i in 0..12 {
                    f[i] = fe[i] + (0..12).map(|j| kl[i][j] * ul[j]).sum::<f64>();
                }
                let st = per_bar.entry(e.bar).or_default();
                for s in 0..STATIONS {
                    if s == 0 && !st.is_empty() {
                        continue; // shared with the previous piece
                    }
                    let x = e.l * s as f64 / (STATIONS - 1) as f64;
                    st.push(station(e, &f, &ul, *q, x));
                }
            }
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
        let mut results = AnalysisResults {
            model_revision: am.model_revision,
            solver: self.name().into(),
            combinations: combos.to_vec(),
            members,
            warnings,
            nodes: node_results,
        };
        crate::grillage::aggregate(&mut results);
        results
    }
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

fn transform_k(kl: &[[f64; 12]; 12], r: &[V3; 3]) -> [[f64; 12]; 12] {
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
fn transform_back(v: &[f64; 12], r: &[V3; 3]) -> [f64; 12] {
    let mut out = [0.0; 12];
    for b in 0..4 {
        for c in 0..3 {
            out[3 * b + c] = (0..3).map(|a| r[a][c] * v[3 * b + a]).sum();
        }
    }
    out
}

/// Global → local for a 12-vector (T v).
fn transform_vec(v: &[f64; 12], r: &[V3; 3]) -> [f64; 12] {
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

    #[test]
    fn skyline_solves_a_small_system() {
        // [4 1 0; 1 3 1; 0 1 2] x = [1 2 3]
        let mut k = Skyline::new(vec![0, 0, 1]);
        for (i, j, v) in [
            (0, 0, 4.0),
            (0, 1, 1.0),
            (1, 1, 3.0),
            (1, 2, 1.0),
            (2, 2, 2.0),
        ] {
            k.add(i, j, v);
        }
        assert!(k.factor(1e12).is_empty());
        let mut b = [1.0, 2.0, 3.0];
        k.solve(&mut b);
        let x = [b[0], b[1], b[2]];
        let r = [
            4.0 * x[0] + x[1],
            x[0] + 3.0 * x[1] + x[2],
            x[1] + 2.0 * x[2],
        ];
        for (a, e) in r.iter().zip([1.0, 2.0, 3.0]) {
            assert!((a - e).abs() < 1e-12);
        }
    }
}
