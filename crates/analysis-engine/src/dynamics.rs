//! Modal analysis and response spectrum analysis of the 3D frame.
//!
//! The approach follows femr (<https://github.com/ml-rust/femr>, Apache-2.0): consistent
//! Euler–Bernoulli beam mass, the generalized eigenproblem K φ = ω² M φ solved by shift-invert
//! Lanczos, participation factors from the rigid-body vectors, and design spectra combined
//! mode by mode with SRSS or CQC (Der Kiureghian's correlation). The model, its splitting
//! into pieces, the supports and the stiffness are [`crate::frame3d`]'s, so a modal analysis
//! sees exactly the structure a static one does.
//!
//! - Mass: the gravity loads of the cases of a mass source (the seismic mass G + ψ₂·Q), each
//!   divided by g: line loads (self weight included) spread along their pieces as consistent
//!   mass (translation in every direction, torsional inertia from the polar radius of the
//!   section), nodal forces lumped at their joints. Released ends condense the mass with the
//!   same static condensation as the stiffness.
//! - Eigenproblem: Lanczos on K⁻¹M in the M inner product with full reorthogonalization, so
//!   massless degrees of freedom (rotations of a lumped mass) give no spurious modes; the
//!   Lanczos basis grows until the modes asked for have converged.
//! - Participation: Γ = φᵀ M r for the global translations X, Y and Z; the effective mass Γ²
//!   and its share of the mass of the free degrees of freedom.
//! - Response spectrum: each mode responds with Γ_dir · Sa(T) / ω² · φ; displacements, base
//!   shears and member end forces are combined across modes with SRSS or CQC.

#![allow(clippy::needless_range_loop)]

use core_bim::{Id, Point3, Tolerance};
use serde::{Deserialize, Serialize};

use crate::frame3d::{
    Disc, FrameSolver, assemble_k, condense, k_local, recover_released, report_weak, solve_small,
    transform_k, transform_vec,
};
use crate::sparse::{Csr, Factor, Sparse};
use crate::{ActionKind, AnalyticalModel, LoadSet};

/// Standard gravity (m/s²) that turns weights into masses.
pub const STANDARD_GRAVITY: f64 = 9.806_65;

/// What a modal analysis computes and with what mass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModalOptions {
    /// Number of modes (the lowest frequencies).
    pub modes: usize,
    /// Pinned column bases instead of fixed (as [`FrameSolver::pinned_bases`]).
    #[serde(default)]
    pub pinned_bases: bool,
    /// Load cases whose gravity loads are the mass, with their factors, e.g. `G` 1.0 and `Q`
    /// ψ₂. A case may appear once.
    pub mass_source: Vec<(String, f64)>,
}

/// One vibration mode, its shape mass-normalized (φᵀ M φ = 1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mode {
    /// 1 for the lowest frequency.
    pub number: usize,
    /// Circular frequency (rad/s).
    pub omega: f64,
    /// Frequency (Hz).
    pub frequency: f64,
    /// Period (s).
    pub period: f64,
    /// Participation factors Γ for the global translations X, Y, Z (√kg).
    pub participation: [f64; 3],
    /// Effective masses Γ² (kg).
    pub effective_mass: [f64; 3],
    /// Effective mass over the mass of the free degrees of freedom, per direction.
    pub mass_ratio: [f64; 3],
    /// Shape at every joint of [`ModalResults::nodes`]: global ux, uy, uz, rx, ry, rz.
    pub shape: Vec<[f64; 6]>,
    /// Local end forces of every piece of [`ModalResults::pieces`] in this shape: N, Vy, Vz,
    /// T, My, Mz at the i end, then at the j end (forces the joints apply to the piece).
    pub member_forces: Vec<[f64; 12]>,
}

/// A piece of a member, as the analysis split it at interior joints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    pub element: Id,
    pub label: String,
    /// Distance of its i end from the member's i end (m).
    pub x0: f64,
    pub length: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModalResults {
    pub model_revision: u64,
    pub solver: String,
    /// Mass of the free degrees of freedom in X, Y and Z (kg).
    pub total_mass: [f64; 3],
    /// Sum of the mass ratios of the modes found, per direction.
    pub cumulative_mass_ratio: [f64; 3],
    /// Positions of the joints the shapes refer to.
    pub nodes: Vec<Point3>,
    pub pieces: Vec<Piece>,
    pub modes: Vec<Mode>,
    pub warnings: Vec<String>,
}

/// Modal analysis of the frame: the `opts.modes` lowest modes and their participation.
pub fn modal(am: &AnalyticalModel, loads: &LoadSet, opts: &ModalOptions) -> ModalResults {
    let solver = FrameSolver {
        pinned_bases: opts.pinned_bases,
        ..Default::default()
    };
    let mut warnings = am.warnings.clone();
    warnings.extend(loads.warnings.iter().cloned());
    let Disc {
        elems,
        eq,
        used,
        neq,
        who,
        blocks,
        ..
    } = solver.discretize(am);
    let mut out = ModalResults {
        model_revision: am.model_revision,
        solver: if opts.pinned_bases {
            "frame3d-modal-v1 (pinned bases)".into()
        } else {
            "frame3d-modal-v1".into()
        },
        total_mass: [0.0; 3],
        cumulative_mass_ratio: [0.0; 3],
        nodes: am.nodes.iter().map(|n| n.position).collect(),
        pieces: elems
            .iter()
            .map(|e| {
                let b = &am.bars[e.bar];
                Piece {
                    element: b.element,
                    label: b.label.clone(),
                    x0: e.x0,
                    length: e.l,
                }
            })
            .collect(),
        modes: vec![],
        warnings: vec![],
    };
    if opts.modes == 0 || neq == 0 {
        warnings.push("modal analysis: no modes asked for or no free degrees of freedom".into());
        out.warnings = warnings;
        return out;
    }

    // ---- mass per length of each bar, and lumped masses at joints
    let factor = |case: &str| -> f64 {
        opts.mass_source
            .iter()
            .filter(|(c, _)| c == case)
            .map(|(_, f)| f)
            .sum()
    };
    let mut per_length = vec![0.0; am.bars.len()];
    let mut upward = false;
    for (bi, b) in am.bars.iter().enumerate() {
        for ((id, case), v) in loads.line.range((b.element, String::new())..) {
            if *id != b.element {
                break;
            }
            let f = factor(case);
            if f != 0.0 {
                per_length[bi] += -v[2] * f / STANDARD_GRAVITY;
            }
        }
        if per_length[bi] < 0.0 {
            upward = true;
            per_length[bi] = 0.0;
        }
    }
    let tol = Tolerance::default();
    let finder = crate::NodeIndex::of(&am.nodes, &tol);
    let mut lumped = vec![0.0; am.nodes.len()];
    for nl in &loads.nodal {
        let f = factor(&nl.case);
        if f == 0.0 {
            continue;
        }
        match finder.find(&am.nodes, &nl.position, &tol, |n| used[n.index]) {
            Some(n) => lumped[n] += -nl.force[2] * f / STANDARD_GRAVITY,
            None => warnings.push(format!(
                "modal analysis: the nodal load at ({:.3}, {:.3}, {:.3}) in case {} is not at a joint and gives no mass",
                nl.position.x, nl.position.y, nl.position.z, nl.case
            )),
        }
    }
    for m in &mut lumped {
        if *m < 0.0 {
            upward = true;
            *m = 0.0;
        }
    }
    if upward {
        warnings.push(
            "modal analysis: upward loads in the mass source give no (negative) mass and were left out"
                .into(),
        );
    }
    if loads
        .member
        .iter()
        .any(|a| factor(&a.case) != 0.0 && !matches!(a.kind, ActionKind::Moment { .. }))
    {
        warnings.push(
            "modal analysis: member point and partial loads of the mass source are not turned into mass"
                .into(),
        );
    }

    // ---- stiffness and mass
    let kls: Vec<[[f64; 12]; 12]> = elems.iter().map(|e| k_local(e.s, e.l)).collect();
    let k = assemble_k(am, &elems, &eq, neq, &kls);
    let diag_max = (0..neq).map(|j| k.diagonal(j).abs()).fold(1.0, f64::max);
    let mut m = Sparse::new(neq);
    for (e, kl) in elems.iter().zip(&kls) {
        let mbar = per_length[e.bar];
        if mbar == 0.0 {
            continue;
        }
        // polar radius of gyration² of the section: (Iy + Iz) / A
        let rp2 = if e.s.ea > 0.0 {
            (e.s.eiy + e.s.eiz) / e.s.ea
        } else {
            0.0
        };
        let ml = condense_mass(kl, &m_local(mbar, rp2, e.l), &e.rel);
        let mg = transform_k(&ml, &e.r);
        let mut ds = [None; 12];
        ds[..6].copy_from_slice(&eq[e.n1]);
        ds[6..].copy_from_slice(&eq[e.n2]);
        for i in 0..12 {
            for j in 0..12 {
                if let (Some(a), Some(b)) = (ds[i], ds[j])
                    && a <= b
                    && mg[i][j] != 0.0
                {
                    m.add(a, b, mg[i][j]);
                }
            }
        }
    }
    for (n, &mass) in lumped.iter().enumerate() {
        for d in 0..3 {
            if let Some(e) = eq[n][d]
                && mass > 0.0
            {
                m.add(e, e, mass);
            }
        }
    }
    let m = m.compress();
    let mc = Csr::from_upper(&m);
    let mmul = |v: &[f64]| -> Vec<f64> {
        let mut y = vec![0.0; neq];
        mc.mul(v, &mut y);
        y
    };

    // ---- rigid-body translations and the mass they carry
    let rigid: [Vec<f64>; 3] = std::array::from_fn(|d| {
        let mut r = vec![0.0; neq];
        for row in &eq {
            if let Some(e) = row[d] {
                r[e] = 1.0;
            }
        }
        r
    });
    let m_rigid: [Vec<f64>; 3] = std::array::from_fn(|d| mmul(&rigid[d]));
    for d in 0..3 {
        out.total_mass[d] = dot(&rigid[d], &m_rigid[d]);
    }
    if out.total_mass.iter().all(|t| *t <= 0.0) {
        warnings.push(
            "modal analysis: the mass source gives no mass (name the load cases whose gravity loads are the mass)"
                .into(),
        );
        out.warnings = warnings;
        return out;
    }

    let (kf, weak) = Factor::new(k, diag_max * 1e6, &blocks);
    if report_weak(am, &who, &weak, &mut warnings) {
        out.warnings = warnings;
        return out;
    }
    let solve = |b: &[f64]| -> Vec<f64> {
        let mut x = b.to_vec();
        kf.solve(&mut x);
        x
    };
    let (theta, vectors) = lanczos(neq, opts.modes, 0.0, &|_, mq| solve(mq), &mmul);
    if report_weak(am, &who, kf.late_weak(), &mut warnings) {
        out.warnings = warnings;
        return out;
    }
    if theta.len() < opts.modes {
        warnings.push(format!(
            "modal analysis: {} modes asked for, the mass has {} (each mass degree of freedom gives one)",
            opts.modes,
            theta.len()
        ));
    }

    for (i, (t, mut phi)) in theta.into_iter().zip(vectors).enumerate() {
        // a deterministic sign: the largest component positive
        let big = phi
            .iter()
            .copied()
            .fold(0.0_f64, |a, v| if v.abs() > a.abs() { v } else { a });
        if big < 0.0 {
            phi.iter_mut().for_each(|v| *v = -*v);
        }
        let omega = (1.0 / t).sqrt();
        let participation: [f64; 3] = std::array::from_fn(|d| dot(&phi, &m_rigid[d]));
        let effective_mass = participation.map(|g| g * g);
        let mass_ratio: [f64; 3] = std::array::from_fn(|d| {
            if out.total_mass[d] > 0.0 {
                effective_mass[d] / out.total_mass[d]
            } else {
                0.0
            }
        });
        for d in 0..3 {
            out.cumulative_mass_ratio[d] += mass_ratio[d];
        }
        let shape: Vec<[f64; 6]> = eq
            .iter()
            .map(|row| row.map(|e| e.map_or(0.0, |e| phi[e])))
            .collect();
        let member_forces = elems
            .iter()
            .zip(&kls)
            .map(|(e, kl)| {
                let mut ug = [0.0; 12];
                ug[..6].copy_from_slice(&shape[e.n1]);
                ug[6..].copy_from_slice(&shape[e.n2]);
                let mut ul = transform_vec(&ug, &e.r);
                recover_released(kl, &[0.0; 12], &e.rel, &mut ul);
                std::array::from_fn(|r| (0..12).map(|c| kl[r][c] * ul[c]).sum())
            })
            .collect();
        out.modes.push(Mode {
            number: i + 1,
            omega,
            frequency: omega / (2.0 * std::f64::consts::PI),
            period: 2.0 * std::f64::consts::PI / omega,
            participation,
            effective_mass,
            mass_ratio,
            shape,
            member_forces,
        });
    }
    out.warnings = warnings;
    out
}

/// Consistent mass of a piece in local axes (Przemieniecki; femr's `beam_consistent_mass_local`):
/// `mbar` mass per length (kg/m), `rp2` the polar radius of gyration² of the section (m²).
/// Signs follow [`k_local`]: θz = dv/dx, θy = −dw/dx.
fn m_local(mbar: f64, rp2: f64, l: f64) -> [[f64; 12]; 12] {
    let mut m = [[0.0; 12]; 12];
    let mut set = |i: usize, j: usize, v: f64| {
        m[i][j] = v;
        m[j][i] = v;
    };
    let total = mbar * l;
    // axial and torsion: linear shape functions
    set(0, 0, total / 3.0);
    set(6, 6, total / 3.0);
    set(0, 6, total / 6.0);
    set(3, 3, total * rp2 / 3.0);
    set(9, 9, total * rp2 / 3.0);
    set(3, 9, total * rp2 / 6.0);
    // bending: cubic shape functions
    let c = total / 420.0;
    let l2 = l * l;
    for (v1, t1, v2, t2, s) in [(1, 5, 7, 11, 1.0), (2, 4, 8, 10, -1.0)] {
        set(v1, v1, 156.0 * c);
        set(v2, v2, 156.0 * c);
        set(v1, v2, 54.0 * c);
        set(t1, t1, 4.0 * l2 * c);
        set(t2, t2, 4.0 * l2 * c);
        set(t1, t2, -3.0 * l2 * c);
        set(v1, t1, s * 22.0 * l * c);
        set(v1, t2, -s * 13.0 * l * c);
        set(t1, v2, s * 13.0 * l * c);
        set(v2, t2, -s * 22.0 * l * c);
    }
    m
}

/// Mass of a piece with released ends: the released rotations follow the others as in the
/// static condensation of the stiffness (u_R = −K_RR⁻¹ K_RF u_F), so M_c = Tᵀ M T.
pub(crate) fn condense_mass(
    k: &[[f64; 12]; 12],
    m: &[[f64; 12]; 12],
    rel: &[usize],
) -> [[f64; 12]; 12] {
    if rel.is_empty() {
        return *m;
    }
    let (kc, _) = condense(k, &[0.0; 12], rel);
    debug_assert!(rel.iter().all(|&r| kc[r][r] == 0.0));
    let krr: Vec<Vec<f64>> = rel
        .iter()
        .map(|&i| rel.iter().map(|&j| k[i][j]).collect())
        .collect();
    let mut t = [[0.0; 12]; 12];
    for j in (0..12).filter(|j| !rel.contains(j)) {
        t[j][j] = 1.0;
        let x = solve_small(krr.clone(), rel.iter().map(|&r| k[r][j]).collect());
        for (a, &r) in rel.iter().enumerate() {
            t[r][j] = -x[a];
        }
    }
    let mt: Vec<[f64; 12]> = (0..12)
        .map(|i| std::array::from_fn(|j| (0..12).map(|a| m[i][a] * t[a][j]).sum()))
        .collect();
    std::array::from_fn(|i| std::array::from_fn(|j| (0..12).map(|a| t[a][i] * mt[a][j]).sum()))
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn axpy(y: &mut [f64], a: f64, x: &[f64]) {
    for (yi, xi) in y.iter_mut().zip(x) {
        *yi += a * xi;
    }
}

/// Applies the operator of [`lanczos`] to a vector q, given q and M q.
type Operator<'a> = dyn Fn(&[f64], &[f64]) -> Vec<f64> + 'a;

/// The `want` largest positive eigenvalues θ of an operator symmetric in the M inner product
/// and their M-orthonormal vectors, by Lanczos with full reorthogonalization. `apply(q, M q)`
/// applies the operator and `mmul` M: K⁻¹M for the modes of vibration (θ = 1/ω²), K⁻¹(−K_G)
/// with K as M for buckling (θ = 1/λ). A pair has converged at a residual of 1e-10·θ, or of
/// `floor`. Fewer come back when the operator has fewer.
pub(crate) fn lanczos(
    n: usize,
    want: usize,
    floor: f64,
    apply: &Operator,
    mmul: &dyn Fn(&[f64]) -> Vec<f64>,
) -> (Vec<f64>, Vec<Vec<f64>>) {
    // start in the range of the operator: a fixed pseudo-random vector, mapped once
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let start: Vec<f64> = (0..n)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64 + 0.5
        })
        .collect();
    let mut r = apply(&start, &mmul(&start));
    let mut mr = mmul(&r);
    let mut b = dot(&r, &mr).max(0.0).sqrt();
    if b == 0.0 || !b.is_finite() {
        return (vec![], vec![]);
    }
    let mut q: Vec<Vec<f64>> = vec![];
    let mut mq: Vec<Vec<f64>> = vec![];
    let mut alpha: Vec<f64> = vec![];
    let mut beta: Vec<f64> = vec![];
    let mut target = n.min((2 * want + 20).max(30));
    let mut exhausted = false;
    loop {
        while q.len() < target && !exhausted {
            let qj: Vec<f64> = r.iter().map(|v| v / b).collect();
            let mqj: Vec<f64> = mr.iter().map(|v| v / b).collect();
            let mut w = apply(&qj, &mqj);
            let a = dot(&mqj, &w);
            axpy(&mut w, -a, &qj);
            if let Some(prev) = q.last() {
                axpy(&mut w, -b, prev);
            }
            q.push(qj);
            mq.push(mqj);
            for _ in 0..2 {
                for (qi, mqi) in q.iter().zip(&mq) {
                    let c = dot(mqi, &w);
                    axpy(&mut w, -c, qi);
                }
            }
            alpha.push(a);
            mr = mmul(&w);
            let nb = dot(&w, &mr).max(0.0).sqrt();
            // the off-diagonals count too: the spectrum of buckling may be symmetric about zero
            let scale = alpha
                .iter()
                .chain(&beta)
                .fold(0.0_f64, |s, v| s.max(v.abs()));
            r = w;
            b = nb;
            beta.push(nb);
            if nb.partial_cmp(&(1e-10 * scale)) != Some(std::cmp::Ordering::Greater) {
                exhausted = true;
            }
        }
        let size = alpha.len();
        let (theta, s) = symmetric_eigen(size, |i, j| {
            if i == j {
                alpha[i]
            } else if i + 1 == j {
                beta[i]
            } else if j + 1 == i {
                beta[j]
            } else {
                0.0
            }
        });
        // largest θ first
        let mut order: Vec<usize> = (0..size).collect();
        order.sort_by(|&x, &y| theta[y].total_cmp(&theta[x]));
        let top = theta[order[0]].max(0.0);
        let keep: Vec<usize> = order
            .iter()
            .copied()
            .filter(|&k| theta[k] > 1e-12 * top)
            .take(want)
            .collect();
        let last = *beta.last().unwrap_or(&0.0);
        // with no positive value yet, the largest one tells whether there is any
        let watch = if keep.is_empty() { &order[..1] } else { &keep };
        let converged = watch
            .iter()
            .all(|&k| (last * s[size - 1][k]).abs() <= (1e-10 * theta[k].abs()).max(floor));
        if converged || exhausted || size >= n {
            let vectors = keep
                .iter()
                .map(|&k| {
                    let mut x = vec![0.0; n];
                    for (i, qi) in q.iter().enumerate() {
                        axpy(&mut x, s[i][k], qi);
                    }
                    x
                })
                .collect();
            return (keep.iter().map(|&k| theta[k]).collect(), vectors);
        }
        target = n.min(2 * target);
    }
}

/// Eigenvalues and eigenvectors (columns of the second result) of a small symmetric matrix
/// given by `a(i, j)`, by cyclic Jacobi rotations.
fn symmetric_eigen(n: usize, a: impl Fn(usize, usize) -> f64) -> (Vec<f64>, Vec<Vec<f64>>) {
    let mut m: Vec<Vec<f64>> = (0..n).map(|i| (0..n).map(|j| a(i, j)).collect()).collect();
    let mut v: Vec<Vec<f64>> = (0..n)
        .map(|i| (0..n).map(|j| if i == j { 1.0 } else { 0.0 }).collect())
        .collect();
    for _ in 0..100 {
        let off: f64 = (0..n)
            .flat_map(|i| (0..n).filter(move |&j| j != i).map(move |j| (i, j)))
            .map(|(i, j)| m[i][j] * m[i][j])
            .sum();
        let diag: f64 = (0..n).map(|i| m[i][i] * m[i][i]).sum();
        if off <= 1e-30 * diag.max(f64::MIN_POSITIVE) {
            break;
        }
        for p in 0..n {
            for qq in p + 1..n {
                if m[p][qq] == 0.0 {
                    continue;
                }
                let theta = (m[qq][qq] - m[p][p]) / (2.0 * m[p][qq]);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let t = if theta == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..n {
                    let (mkp, mkq) = (m[k][p], m[k][qq]);
                    m[k][p] = c * mkp - s * mkq;
                    m[k][qq] = s * mkp + c * mkq;
                }
                for k in 0..n {
                    let (mpk, mqk) = (m[p][k], m[qq][k]);
                    m[p][k] = c * mpk - s * mqk;
                    m[qq][k] = s * mpk + c * mqk;
                }
                for row in v.iter_mut() {
                    let (vp, vq) = (row[p], row[qq]);
                    row[p] = c * vp - s * vq;
                    row[qq] = s * vp + c * vq;
                }
            }
        }
    }
    ((0..n).map(|i| m[i][i]).collect(), v)
}

// ------------------------------------------------------------------------- response spectrum

/// A design acceleration spectrum Sa(T) in m/s², already divided by the behaviour factor and
/// multiplied by the importance factor where the code does so.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Spectrum {
    /// ABNT NBR 15421 (item 6.3): `ag` the design ground acceleration (m/s²), `ca` and `cv`
    /// the soil amplification factors of the site class; the elastic spectrum is multiplied
    /// by I / R.
    Nbr15421 {
        ag: f64,
        ca: f64,
        cv: f64,
        #[serde(default = "one")]
        r: f64,
        #[serde(default = "one")]
        importance: f64,
    },
    /// EN 1998-1 horizontal spectrum (3.2.2): elastic when `q` = 1, else the design spectrum
    /// with the lower bound 0.2·ag (as femr).
    Eurocode8 {
        ag: f64,
        soil: f64,
        tb: f64,
        tc: f64,
        td: f64,
        #[serde(default = "one")]
        q: f64,
        #[serde(default = "one")]
        importance: f64,
    },
    /// ASCE 7 (11.4.6), `sds` and `sd1` in g; multiplied by Ie / R.
    Asce7 {
        sds: f64,
        sd1: f64,
        tl: f64,
        #[serde(default = "one")]
        r: f64,
        #[serde(default = "one")]
        importance: f64,
    },
    /// Points (T in s, Sa in m/s²), linear between them and constant beyond the ends.
    Table { points: Vec<[f64; 2]> },
}

fn one() -> f64 {
    1.0
}

impl Spectrum {
    pub fn validate(&self) -> Result<(), String> {
        let pos = |v: f64, name: &str| {
            if v.is_finite() && v > 0.0 {
                Ok(())
            } else {
                Err(format!("spectrum: {name} must be positive, got {v}"))
            }
        };
        let at_least_one = |v: f64, name: &str| {
            if v.is_finite() && v >= 1.0 {
                Ok(())
            } else {
                Err(format!("spectrum: {name} must be at least 1, got {v}"))
            }
        };
        match *self {
            Spectrum::Nbr15421 {
                ag,
                ca,
                cv,
                r,
                importance,
            } => {
                pos(ag, "ag")?;
                pos(ca, "ca")?;
                pos(cv, "cv")?;
                at_least_one(r, "r")?;
                pos(importance, "importance")
            }
            Spectrum::Eurocode8 {
                ag,
                soil,
                tb,
                tc,
                td,
                q,
                importance,
            } => {
                pos(ag, "ag")?;
                pos(soil, "soil")?;
                pos(tb, "tb")?;
                if !(tb <= tc && tc <= td) {
                    return Err(format!(
                        "spectrum: the corner periods must satisfy tb ≤ tc ≤ td, got {tb}, {tc}, {td}"
                    ));
                }
                at_least_one(q, "q")?;
                pos(importance, "importance")
            }
            Spectrum::Asce7 {
                sds,
                sd1,
                tl,
                r,
                importance,
            } => {
                pos(sds, "sds")?;
                pos(sd1, "sd1")?;
                pos(tl, "tl")?;
                if tl < sd1 / sds {
                    return Err(format!(
                        "spectrum: tl ({tl}) must be at least Ts = sd1 / sds ({})",
                        sd1 / sds
                    ));
                }
                at_least_one(r, "r")?;
                pos(importance, "importance")
            }
            Spectrum::Table { ref points } => {
                if points.is_empty() {
                    return Err("spectrum: the table has no points".into());
                }
                for w in points.windows(2) {
                    if w[1][0].partial_cmp(&w[0][0]) != Some(std::cmp::Ordering::Greater) {
                        return Err("spectrum: the table's periods must increase".into());
                    }
                }
                if points
                    .iter()
                    .any(|p| !(p[0] >= 0.0 && p[1] >= 0.0 && p[1].is_finite()))
                {
                    return Err("spectrum: periods and accelerations must not be negative".into());
                }
                Ok(())
            }
        }
    }

    /// Design spectral acceleration (m/s²) at period `t` (s).
    pub fn sa(&self, t: f64) -> f64 {
        match *self {
            Spectrum::Nbr15421 {
                ag,
                ca,
                cv,
                r,
                importance,
            } => {
                let (ags0, ags1) = (ca * ag, cv * ag);
                let elastic = if t <= 0.08 * cv / ca {
                    ags0 * (18.75 * t * ca / cv + 1.0)
                } else if t <= 0.4 * cv / ca {
                    2.5 * ags0
                } else {
                    ags1 / t
                };
                elastic * importance / r
            }
            Spectrum::Eurocode8 {
                ag,
                soil,
                tb,
                tc,
                td,
                q,
                importance,
            } => {
                let ag = ag * importance;
                if q == 1.0 {
                    let s = ag * soil;
                    if t < tb {
                        s * (1.0 + 1.5 * t / tb)
                    } else if t <= tc {
                        2.5 * s
                    } else if t <= td {
                        2.5 * s * tc / t
                    } else {
                        2.5 * s * tc * td / (t * t)
                    }
                } else {
                    let s = ag * soil;
                    let plateau = 2.5 / q;
                    let floor = 0.2 * ag;
                    if t < tb {
                        s * (2.0 / 3.0 + t / tb * (plateau - 2.0 / 3.0))
                    } else if t <= tc {
                        s * plateau
                    } else if t <= td {
                        (s * plateau * tc / t).max(floor)
                    } else {
                        (s * plateau * tc * td / (t * t)).max(floor)
                    }
                }
            }
            Spectrum::Asce7 {
                sds,
                sd1,
                tl,
                r,
                importance,
            } => {
                let ts = sd1 / sds;
                let t0 = 0.2 * ts;
                let g = if t < t0 {
                    sds * (0.4 + 0.6 * t / t0)
                } else if t <= ts {
                    sds
                } else if t <= tl {
                    sd1 / t
                } else {
                    sd1 * tl / (t * t)
                };
                g * STANDARD_GRAVITY * importance / r
            }
            Spectrum::Table { ref points } => {
                let first = points[0];
                let last = points[points.len() - 1];
                if t <= first[0] {
                    return first[1];
                }
                if t >= last[0] {
                    return last[1];
                }
                let k = points.partition_point(|p| p[0] <= t);
                let (a, b) = (points[k - 1], points[k]);
                a[1] + (b[1] - a[1]) * (t - a[0]) / (b[0] - a[0])
            }
        }
    }
}

/// How the responses of the modes are combined.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModalCombination {
    /// Square root of the sum of the squares.
    Srss,
    /// Complete quadratic combination with the damping ratio of every mode (0.05 typical).
    Cqc { damping: f64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpectrumOptions {
    pub spectrum: Spectrum,
    /// Direction of the ground motion (global, normalized here).
    pub direction: [f64; 3],
    pub combination: ModalCombination,
}

/// The contribution of one mode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpectrumMode {
    pub number: usize,
    pub period: f64,
    /// Spectral acceleration (m/s²).
    pub sa: f64,
    /// Participation factor along the direction.
    pub participation: f64,
    /// Base shear along the direction (N).
    pub base_shear: f64,
}

/// Peak displacements of a joint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodePeak {
    pub position: Point3,
    pub u: [f64; 6],
}

/// Peak local end forces of a piece (absolute values, combined component by component).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PiecePeak {
    pub element: Id,
    pub label: String,
    pub x0: f64,
    pub length: f64,
    pub forces: [f64; 12],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpectrumResults {
    pub direction: [f64; 3],
    /// Combined base shear, global X, Y, Z components (N).
    pub base_shear: [f64; 3],
    pub modes: Vec<SpectrumMode>,
    /// Share of the mass along the direction that the modes hold.
    pub effective_mass_ratio: f64,
    pub nodes: Vec<NodePeak>,
    pub members: Vec<PiecePeak>,
    pub warnings: Vec<String>,
}

/// Der Kiureghian's CQC correlation of two modes with equal damping.
pub fn cqc_correlation(omega_i: f64, omega_j: f64, damping: f64) -> f64 {
    let r = omega_j / omega_i;
    let z2 = damping * damping;
    let num = 8.0 * z2 * (1.0 + r) * r * r.sqrt();
    let den = (1.0 - r * r).powi(2) + 4.0 * z2 * r * (1.0 + r).powi(2);
    if den <= 0.0 { 1.0 } else { num / den }
}

/// Response spectrum analysis from the modes of [`modal`].
pub fn response_spectrum(
    modal: &ModalResults,
    opts: &SpectrumOptions,
) -> Result<SpectrumResults, String> {
    opts.spectrum.validate()?;
    if let ModalCombination::Cqc { damping } = opts.combination
        && !(damping > 0.0 && damping < 1.0)
    {
        return Err(format!(
            "CQC damping ratio must lie between 0 and 1, got {damping}"
        ));
    }
    let len = opts.direction.iter().map(|v| v * v).sum::<f64>().sqrt();
    if !(len.is_finite() && len > 1e-12) {
        return Err("the direction of the ground motion has no length".into());
    }
    let dir = opts.direction.map(|v| v / len);
    if modal.modes.is_empty() {
        return Err("the modal analysis found no modes".into());
    }
    let omegas: Vec<f64> = modal.modes.iter().map(|m| m.omega).collect();
    let rho: Vec<Vec<f64>> = match opts.combination {
        ModalCombination::Srss => (0..omegas.len())
            .map(|i| (0..omegas.len()).map(|j| f64::from(i == j)).collect())
            .collect(),
        ModalCombination::Cqc { damping } => omegas
            .iter()
            .map(|&wi| {
                omegas
                    .iter()
                    .map(|&wj| cqc_correlation(wi, wj, damping))
                    .collect()
            })
            .collect(),
    };
    let combine = |r: &dyn Fn(usize) -> f64| -> f64 {
        let v: Vec<f64> = (0..omegas.len()).map(r).collect();
        let mut s = 0.0;
        for i in 0..v.len() {
            for j in 0..v.len() {
                s += rho[i][j] * v[i] * v[j];
            }
        }
        s.max(0.0).sqrt()
    };

    let mut modes = vec![];
    // the scale of each mass-normalized shape: Γ_dir · Sa / ω²
    let mut scale = vec![];
    let mut effective = 0.0;
    for m in &modal.modes {
        let gamma = (0..3).map(|d| dir[d] * m.participation[d]).sum::<f64>();
        let sa = opts.spectrum.sa(m.period);
        scale.push(gamma * sa / (m.omega * m.omega));
        effective += gamma * gamma;
        modes.push(SpectrumMode {
            number: m.number,
            period: m.period,
            sa,
            participation: gamma,
            base_shear: gamma * gamma * sa,
        });
    }
    let total = (0..3)
        .map(|d| dir[d] * dir[d] * modal.total_mass[d])
        .sum::<f64>();
    let effective_mass_ratio = if total > 0.0 {
        (effective / total).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let base_shear: [f64; 3] = std::array::from_fn(|d| {
        combine(&|i| {
            let m = &modal.modes[i];
            m.participation[d] * modes[i].participation * modes[i].sa
        })
    });
    let nodes = modal
        .nodes
        .iter()
        .enumerate()
        .filter(|(n, _)| {
            modal
                .modes
                .iter()
                .any(|m| m.shape[*n].iter().any(|v| *v != 0.0))
        })
        .map(|(n, p)| NodePeak {
            position: *p,
            u: std::array::from_fn(|d| combine(&|i| scale[i] * modal.modes[i].shape[n][d])),
        })
        .collect();
    let members = modal
        .pieces
        .iter()
        .enumerate()
        .map(|(pi, p)| PiecePeak {
            element: p.element,
            label: p.label.clone(),
            x0: p.x0,
            length: p.length,
            forces: std::array::from_fn(|c| {
                combine(&|i| scale[i] * modal.modes[i].member_forces[pi][c])
            }),
        })
        .collect();
    let mut warnings = vec![];
    if effective_mass_ratio < 0.9 {
        warnings.push(format!(
            "the modes hold {:.1}% of the mass along the direction; codes ask for at least 90%: compute more modes",
            100.0 * effective_mass_ratio
        ));
    }
    Ok(SpectrumResults {
        direction: dir,
        base_shear,
        modes,
        effective_mass_ratio,
        nodes,
        members,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jacobi_finds_the_eigenvalues_of_a_tridiagonal_matrix() {
        // tridiag(-1, 2, -1) of size n: λ_k = 2 − 2 cos(kπ/(n+1))
        let n = 12;
        let (vals, vecs) = symmetric_eigen(n, |i, j| {
            if i == j {
                2.0
            } else if i.abs_diff(j) == 1 {
                -1.0
            } else {
                0.0
            }
        });
        let mut got = vals.clone();
        got.sort_by(f64::total_cmp);
        for (k, v) in got.iter().enumerate() {
            let exact = 2.0 - 2.0 * ((k + 1) as f64 * std::f64::consts::PI / (n + 1) as f64).cos();
            assert!((v - exact).abs() < 1e-12, "{v} vs {exact}");
        }
        // orthonormal vectors
        for a in 0..n {
            for b in 0..n {
                let d: f64 = (0..n).map(|i| vecs[i][a] * vecs[i][b]).sum();
                assert!((d - f64::from(a == b)).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn consistent_mass_keeps_the_total_mass_and_condenses_releases() {
        let (mbar, l) = (100.0, 3.0);
        let m = m_local(mbar, 0.01, l);
        // a rigid translation carries the whole mass in each direction
        for d in 0..3 {
            let mut u = [0.0; 12];
            u[d] = 1.0;
            u[6 + d] = 1.0;
            let mu: f64 = (0..12)
                .map(|i| u[i] * (0..12).map(|j| m[i][j] * u[j]).sum::<f64>())
                .sum();
            assert!((mu - mbar * l).abs() < 1e-9, "direction {d}: {mu}");
        }
        // symmetric, and a pinned-pinned condensation still carries it
        let s = crate::frame3d::Stiff {
            ea: 1e9,
            eiy: 1e6,
            eiz: 2e6,
            gj: 1e5,
        };
        let k = k_local(s, l);
        let mc = condense_mass(&k, &m, &[4, 5, 10, 11]);
        for i in 0..12 {
            for j in 0..12 {
                assert!((mc[i][j] - mc[j][i]).abs() < 1e-9);
            }
        }
        let mut u = [0.0; 12];
        u[1] = 1.0;
        u[7] = 1.0;
        let mu: f64 = (0..12)
            .map(|i| u[i] * (0..12).map(|j| mc[i][j] * u[j]).sum::<f64>())
            .sum();
        assert!((mu - mbar * l).abs() < 1e-9, "{mu}");
    }

    #[test]
    fn spectra_are_continuous_at_their_corners() {
        let nbr = Spectrum::Nbr15421 {
            ag: 0.15 * STANDARD_GRAVITY,
            ca: 1.2,
            cv: 1.7,
            r: 1.0,
            importance: 1.0,
        };
        nbr.validate().unwrap();
        let ags0 = 1.2 * 0.15 * STANDARD_GRAVITY;
        assert!((nbr.sa(0.0) - ags0).abs() < 1e-12);
        for t in [0.08 * 1.7 / 1.2, 0.4 * 1.7 / 1.2] {
            assert!((nbr.sa(t - 1e-9) - nbr.sa(t + 1e-9)).abs() < 1e-6);
            assert!((nbr.sa(t) - 2.5 * ags0).abs() < 1e-9);
        }
        let ec8 = Spectrum::Eurocode8 {
            ag: 2.0,
            soil: 1.2,
            tb: 0.15,
            tc: 0.5,
            td: 2.0,
            q: 1.0,
            importance: 1.0,
        };
        for t in [0.15, 0.5, 2.0] {
            assert!((ec8.sa(t - 1e-9) - ec8.sa(t + 1e-9)).abs() < 1e-6);
        }
        let table = Spectrum::Table {
            points: vec![[0.0, 1.0], [1.0, 3.0], [2.0, 2.0]],
        };
        assert_eq!(table.sa(0.5), 2.0);
        assert_eq!(table.sa(5.0), 2.0);
        assert!(
            Spectrum::Table {
                points: vec![[1.0, 1.0], [0.5, 1.0]]
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn cqc_of_well_separated_modes_tends_to_srss() {
        assert!((cqc_correlation(10.0, 10.0, 0.05) - 1.0).abs() < 1e-12);
        assert!(cqc_correlation(10.0, 30.0, 0.05) < 0.01);
        assert!(cqc_correlation(10.0, 11.0, 0.05) > 0.5);
    }

    use crate::{Bar, node_at};
    use core_bim::{MemberKind, MemberProperties, SectionProperties};

    const E: f64 = 200e9;

    fn member(
        kind: MemberKind,
        n1: usize,
        n2: usize,
        length: f64,
        i_major: f64,
        i_minor: f64,
    ) -> Bar {
        Bar {
            element: Id::new(),
            label: String::new(),
            kind,
            n1,
            n2,
            length,
            props: MemberProperties {
                section: SectionProperties {
                    area: 0.01,
                    i_major,
                    i_minor,
                    depth: 0.3,
                    width: 0.15,
                    ..Default::default()
                },
                e_modulus: E,
                unit_weight: 0.0,
                thermal_expansion: 1.2e-5,
            },
            rotation: 0.0,
            releases: core_bim::Releases::default(),
            strip: None,
        }
    }

    fn mass_g() -> Vec<(String, f64)> {
        vec![("G".into(), 1.0)]
    }

    /// Massless cantilever column (4 pieces, fixed base, L = 3 m) with a mass `m` at the top.
    fn cantilever(m: f64) -> (AnalyticalModel, LoadSet) {
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let l = 3.0;
        let ids: Vec<usize> = (0..=4)
            .map(|k| {
                node_at(
                    &mut am.nodes,
                    Point3::new(0.0, 0.0, l * k as f64 / 4.0),
                    &tol,
                )
            })
            .collect();
        am.nodes[ids[0]].support = true;
        for k in 0..4 {
            am.bars.push(member(
                MemberKind::Column,
                ids[k],
                ids[k + 1],
                l / 4.0,
                4e-5,
                1e-5,
            ));
        }
        let mut loads = LoadSet::new();
        loads.nodal.push(crate::NodalForce {
            position: Point3::new(0.0, 0.0, l),
            case: "G".into(),
            force: [0.0, 0.0, -m * STANDARD_GRAVITY],
            moment: [0.0; 3],
        });
        (am, loads)
    }

    #[test]
    fn cantilever_with_a_tip_mass_matches_the_exact_frequencies() {
        let m = 2_000.0;
        let (am, loads) = cantilever(m);
        let r = modal(
            &am,
            &loads,
            &ModalOptions {
                modes: 3,
                pinned_bases: false,
                mass_source: mass_g(),
            },
        );
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        assert_eq!(r.modes.len(), 3);
        // the column's strong axis faces global Y: bending along Y uses i_major, along X i_minor
        let w = |i: f64| (3.0 * E * i / (m * 27.0)).sqrt();
        assert!(
            (r.modes[0].omega / w(1e-5) - 1.0).abs() < 1e-9,
            "{}",
            r.modes[0].omega
        );
        assert!(
            (r.modes[1].omega / w(4e-5) - 1.0).abs() < 1e-9,
            "{}",
            r.modes[1].omega
        );
        // axial: EA / (m L)
        let wa = (E * 0.01 / (m * 3.0)).sqrt();
        assert!((r.modes[2].omega / wa - 1.0).abs() < 1e-9);
        // one mass: each mode carries all of it in its direction
        assert!((r.modes[0].mass_ratio[0] - 1.0).abs() < 1e-9);
        assert!((r.modes[1].mass_ratio[1] - 1.0).abs() < 1e-9);
        assert!((r.modes[2].mass_ratio[2] - 1.0).abs() < 1e-9);
        assert!((r.total_mass[0] - m).abs() < 1e-9);
        // and there are no more modes than mass degrees of freedom
        let more = modal(
            &am,
            &loads,
            &ModalOptions {
                modes: 10,
                pinned_bases: false,
                mass_source: mass_g(),
            },
        );
        assert_eq!(more.modes.len(), 3);
        assert!(
            more.warnings
                .iter()
                .any(|w| w.contains("10 modes asked for"))
        );
    }

    #[test]
    fn simply_supported_beam_matches_the_exact_frequency() {
        // 10 pieces between pinned supports, m̄ = 50 kg/m
        let (l, mbar, n) = (8.0, 50.0, 10);
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let ids: Vec<usize> = (0..=n)
            .map(|k| {
                node_at(
                    &mut am.nodes,
                    Point3::new(l * k as f64 / n as f64, 0.0, 0.0),
                    &tol,
                )
            })
            .collect();
        am.nodes[ids[0]].support = true;
        am.nodes[ids[n]].support = true;
        let mut loads = LoadSet::new();
        for k in 0..n {
            let b = member(
                MemberKind::Beam,
                ids[k],
                ids[k + 1],
                l / n as f64,
                4e-5,
                1e-4,
            );
            loads.insert((b.element, "G".into()), mbar * STANDARD_GRAVITY);
            am.bars.push(b);
        }
        let r = modal(
            &am,
            &loads,
            &ModalOptions {
                modes: 4,
                pinned_bases: true,
                mass_source: mass_g(),
            },
        );
        let f1 = std::f64::consts::PI / (2.0 * l * l) * (E * 4e-5 / mbar).sqrt();
        let first = &r.modes[0];
        assert!(
            (first.frequency / f1 - 1.0).abs() < 1e-5,
            "{} vs {f1}",
            first.frequency
        );
        // vertical, with about 8/π² of the mass
        assert!(first.mass_ratio[2] > 0.75 && first.mass_ratio[0] < 1e-9);
        let eff = first.effective_mass[2] / (8.0 / std::f64::consts::PI.powi(2) * mbar * l);
        assert!((eff - 1.0).abs() < 0.03, "{eff}");
        // the lateral mode (i_minor) is the second: √2.5 times the first
        assert!((r.modes[1].frequency / (f1 * 2.5f64.sqrt()) - 1.0).abs() < 1e-5);
        assert!(r.modes[1].mass_ratio[1] > 0.75);
    }

    #[test]
    fn response_spectrum_of_one_mass_is_the_static_answer() {
        let m = 2_000.0;
        let (am, loads) = cantilever(m);
        let modal = modal(
            &am,
            &loads,
            &ModalOptions {
                modes: 3,
                pinned_bases: false,
                mass_source: mass_g(),
            },
        );
        let a = 3.0;
        for combination in [
            ModalCombination::Srss,
            ModalCombination::Cqc { damping: 0.05 },
        ] {
            let r = response_spectrum(
                &modal,
                &SpectrumOptions {
                    spectrum: Spectrum::Table {
                        points: vec![[0.0, a]],
                    },
                    direction: [2.0, 0.0, 0.0],
                    combination,
                },
            )
            .unwrap();
            assert!(r.warnings.is_empty(), "{:?}", r.warnings);
            assert!(
                (r.base_shear[0] - m * a).abs() < 1e-6 * m * a,
                "{:?}",
                r.base_shear
            );
            assert!(r.base_shear[1].abs() < 1e-6 && r.base_shear[2].abs() < 1e-6);
            assert!((r.effective_mass_ratio - 1.0).abs() < 1e-9);
            // the top moves F / k = m a L³ / (3 E I)
            let top = r
                .nodes
                .iter()
                .find(|n| (n.position.z - 3.0).abs() < 1e-9)
                .unwrap();
            let k = 3.0 * E * 1e-5 / 27.0;
            assert!((top.u[0] / (m * a / k) - 1.0).abs() < 1e-9, "{}", top.u[0]);
            // the base moment is F L
            let base = r.members.iter().find(|p| p.x0 == 0.0).unwrap();
            let moment = base.forces[4].max(base.forces[5]);
            assert!(
                (moment / (m * a * 3.0) - 1.0).abs() < 1e-9,
                "{:?}",
                base.forces
            );
        }
        assert!(
            response_spectrum(
                &modal,
                &SpectrumOptions {
                    spectrum: Spectrum::Table { points: vec![] },
                    direction: [1.0, 0.0, 0.0],
                    combination: ModalCombination::Srss,
                },
            )
            .is_err()
        );
    }

    #[test]
    fn no_mass_and_mechanisms_are_reported() {
        let (am, _) = cantilever(1.0);
        let r = modal(
            &am,
            &LoadSet::new(),
            &ModalOptions {
                modes: 3,
                pinned_bases: false,
                mass_source: mass_g(),
            },
        );
        assert!(r.modes.is_empty());
        assert!(r.warnings.iter().any(|w| w.contains("no mass")));
        // a pinned base under a cantilever has no stiffness: reported as the static solver does
        let (am, loads) = cantilever(1_000.0);
        let r = modal(
            &am,
            &loads,
            &ModalOptions {
                modes: 3,
                pinned_bases: true,
                mass_source: mass_g(),
            },
        );
        assert!(!r.warnings.is_empty());
    }
}
