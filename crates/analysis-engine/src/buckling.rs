//! Linear buckling of the 3D frame: the factors λ by which the loads of a combination would
//! have to grow for the structure to lose its stiffness, (K + λ K_G) φ = 0, and the shapes φ.
//!
//! The formulation follows FieldCraft (<https://github.com/tangency-labs/fieldcraft>, MIT OR
//! Apache-2.0; `crates/solver/src/buckle.rs`): a linear static preload, the initial-stress
//! stiffness of its internal forces, and Lanczos on K⁻¹(−K_G) in the K inner product, whose
//! largest positive eigenvalues θ = 1/λ are the lowest load factors (R. G. Grimes, J. G. Lewis,
//! H. D. Simon, SIAM J. Matrix Anal. Appl. 15(1):228–272, 1994, §3). FieldCraft has no
//! initial-stress stiffness for beams; here it is the one of [`crate::frame3d`]'s P-Delta
//! analysis, on the same model, supports and stiffness.
//!
//! - Preload: the first-order analysis of the combination, all its actions together (they all
//!   grow with λ, permanent ones and imposed displacements included).
//! - Every piece of a member is divided in [`DIVISIONS`], since one cubic element per member
//!   misses the buckling between its joints: it is 22 % high for a member pinned at both ends
//!   and gives no buckling at all for one clamped at both. With four, Euler's load is matched
//!   within 0.1 % with pinned ends and 1 % with clamped ones.
//! - The axial force varies linearly between the ends of each piece, exact for loads uniform
//!   along the member; K_G is integrated with it.
//! - Only flexural buckling under axial force is found. Lateral-torsional, torsional and local
//!   buckling are not: the design codes check them member by member.
//! - Only what is modelled holds a member: the lateral bracing given to the design codes, or a
//!   slab that is not connected in the model, does not.
//! - The stiffness is the model's own (gross sections, elastic): for concrete, cracking makes
//!   the real factors lower (RFC 0018).

#![allow(clippy::needless_range_loop)]

use core_bim::{Combination, Id, LimitState, Point3};
use serde::{Deserialize, Serialize};

use crate::dynamics::{condense_mass, lanczos};
use crate::frame3d::{
    Disc, Elem, Equations, FrameSolver, GAUSS3, assemble_k, hermite, k_local, report_weak,
    transform_k,
};
use crate::sparse::{Csr, Factor, Sparse};
use crate::{AnalyticalModel, LoadSet};

/// Parts each piece of a member is divided in (slab strips are already short and are not).
pub const DIVISIONS: usize = 4;

/// Load factors above this are not reported: the combination does not buckle the structure.
pub const LARGEST_FACTOR: f64 = 1e6;

/// Share of the joints in the largest translation from which a mode is one of the structure.
pub const SWAY_SHARE: f64 = 0.5;

/// Residual at which an eigenvalue 1/λ has converged, whatever its size.
const FLOOR: f64 = 1e-9;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BucklingOptions {
    /// Number of modes per combination (the lowest load factors).
    pub modes: usize,
    /// Pinned column bases instead of fixed (as [`FrameSolver::pinned_bases`]).
    #[serde(default)]
    pub pinned_bases: bool,
}

/// One buckling mode, its shape scaled to a largest translation of 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BucklingMode {
    /// 1 for the lowest load factor.
    pub number: usize,
    /// Factor λ on all the actions of the combination.
    pub factor: f64,
    /// Largest translation of a joint over the largest anywhere: near 1 the structure sways as
    /// a whole, near 0 a member buckles between its joints.
    pub joint_share: f64,
    /// Where the largest translation is.
    pub at: Point3,
    /// The member it is in, when it is not at a joint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Shape at every joint of [`BucklingResults::nodes`]: global ux, uy, uz, rx, ry, rz.
    pub shape: Vec<[f64; 6]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombinationBuckling {
    pub combination: String,
    pub limit_state: LimitState,
    /// Lowest load factor first; empty when the combination does not buckle the structure.
    pub modes: Vec<BucklingMode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BucklingResults {
    pub model_revision: u64,
    pub solver: String,
    /// Positions of the joints the shapes refer to.
    pub nodes: Vec<Point3>,
    pub combinations: Vec<CombinationBuckling>,
    pub warnings: Vec<String>,
    /// Whether the analysis ran (it does not on a mechanism).
    pub solved: bool,
}

impl BucklingResults {
    /// Drops the shapes and their joints, which only a drawing needs.
    pub fn clear_shapes(&mut self) {
        self.nodes.clear();
        for m in self.combinations.iter_mut().flat_map(|c| &mut c.modes) {
            m.shape.clear();
        }
    }

    /// The lowest load factor found at which the structure sways ([`SWAY_SHARE`]) rather than a
    /// member buckling between its joints, with its combination. `None` when no such mode is
    /// among those asked for.
    pub fn critical_sway(&self) -> Option<(&CombinationBuckling, &BucklingMode)> {
        self.combinations
            .iter()
            .filter_map(|c| {
                let m = c.modes.iter().find(|m| m.joint_share >= SWAY_SHARE)?;
                Some((c, m))
            })
            .min_by(|a, b| a.1.factor.total_cmp(&b.1.factor))
    }

    /// The lowest load factor of all combinations, with its combination.
    pub fn critical(&self) -> Option<(&CombinationBuckling, &BucklingMode)> {
        self.combinations
            .iter()
            .filter_map(|c| c.modes.first().map(|m| (c, m)))
            .min_by(|a, b| a.1.factor.total_cmp(&b.1.factor))
    }
}

/// The model with every piece divided: the new joints follow the original ones, so those keep
/// their numbers. `of` gives, for each part, its piece and its ends along it (0 to 1).
struct Refined {
    am: AnalyticalModel,
    elems: Vec<Elem>,
    of: Vec<(usize, [f64; 2])>,
    /// The bar each new joint is in.
    bar_of_joint: Vec<usize>,
}

fn refine(am: &AnalyticalModel, coarse: Vec<Elem>) -> Refined {
    let mut am = am.clone();
    let mut elems = vec![];
    let mut of = vec![];
    let mut bar_of_joint = vec![];
    for (pi, e) in coarse.into_iter().enumerate() {
        let n = if am.bars[e.bar].strip.is_some() {
            1
        } else {
            DIVISIONS
        };
        let (a, b) = (am.nodes[e.n1].position, am.nodes[e.n2].position);
        let mut from = e.n1;
        for k in 0..n {
            let to = if k + 1 == n {
                e.n2
            } else {
                // added by hand: two members may cross here without being joined
                let t = (k + 1) as f64 / n as f64;
                let index = am.nodes.len();
                am.nodes.push(crate::Node {
                    index,
                    position: Point3::new(
                        a.x + t * (b.x - a.x),
                        a.y + t * (b.y - a.y),
                        a.z + t * (b.z - a.z),
                    ),
                    support: false,
                    base: None,
                });
                bar_of_joint.push(e.bar);
                index
            };
            let l = e.l / n as f64;
            elems.push(Elem {
                bar: e.bar,
                n1: from,
                n2: to,
                x0: e.x0 + k as f64 * l,
                l,
                r: e.r,
                s: e.s,
                // the releases stay at the ends of the piece
                rel: e
                    .rel
                    .iter()
                    .copied()
                    .filter(|&d| if d < 6 { k == 0 } else { k + 1 == n })
                    .collect(),
            });
            of.push((pi, [k, k + 1].map(|k| k as f64 / n as f64)));
            from = to;
        }
    }
    Refined {
        am,
        elems,
        of,
        bar_of_joint,
    }
}

/// Geometric stiffness of a part whose axial force (tension positive) varies linearly from
/// `n[0]` to `n[1]`, ∫ N (v′² + w′²) dx in local axes, with the slopes of the beam's cubic shape
/// functions: three Gauss points integrate it exactly. With a constant force it is
/// [`crate::frame3d`]'s matrix.
fn k_geometric(n: [f64; 2], l: f64) -> [[f64; 12]; 12] {
    let mut k = [[0.0; 12]; 12];
    for (x, w) in GAUSS3 {
        let xi = (1.0 + x) / 2.0;
        let (_, d) = hermite(xi, l);
        let f = (n[0] + xi * (n[1] - n[0])) * w * l / 2.0;
        // θz = dv/dx, θy = −dw/dx
        for (dofs, s) in [([1, 5, 7, 11], 1.0), ([2, 4, 8, 10], -1.0)] {
            let b = [d[0], s * d[1], d[2], s * d[3]];
            for (i, &a) in dofs.iter().enumerate() {
                for (j, &c) in dofs.iter().enumerate() {
                    k[a][c] += f * b[i] * b[j];
                }
            }
        }
    }
    k
}

/// Linear buckling of the frame under each of `combos`: the `opts.modes` lowest load factors.
pub fn buckling(
    am: &AnalyticalModel,
    loads: &LoadSet,
    combos: &[Combination],
    opts: &BucklingOptions,
) -> BucklingResults {
    let solver = FrameSolver {
        pinned_bases: opts.pinned_bases,
        second_order: false,
    };
    // ---- preload: the axial force of every piece in every combination
    let mut axial: Vec<Vec<[f64; 2]>> = vec![];
    let preload = solver.solve_with(am, loads, combos, Some(&mut axial));
    let mut out = BucklingResults {
        model_revision: am.model_revision,
        solver: if opts.pinned_bases {
            "frame3d-buckling-v1 (pinned bases)".into()
        } else {
            "frame3d-buckling-v1".into()
        },
        nodes: am.nodes.iter().map(|n| n.position).collect(),
        combinations: vec![],
        warnings: preload.warnings,
        solved: false,
    };
    if am.bars.is_empty() || combos.is_empty() {
        out.warnings
            .push("buckling: there are no members or no ultimate combinations".into());
    }
    if opts.modes == 0 || am.bars.is_empty() || combos.is_empty() || axial.len() != combos.len() {
        return out;
    }

    // ---- stiffness of the divided model
    let Disc { elems, .. } = solver.discretize(am);
    let Refined {
        am: fine,
        elems,
        of,
        bar_of_joint,
    } = refine(am, elems);
    let Equations {
        eq,
        neq,
        who,
        blocks,
        ..
    } = solver.number(&fine, &elems);
    if neq == 0 {
        return out;
    }
    let kls: Vec<[[f64; 12]; 12]> = elems.iter().map(|e| k_local(e.s, e.l)).collect();
    let k = assemble_k(&fine, &elems, &eq, neq, &kls);
    let diag_max = (0..neq).map(|j| k.diagonal(j).abs()).fold(1.0, f64::max);
    let kc = Csr::from_upper(&k);
    let (kf, weak) = Factor::new(k, diag_max * 1e6, &blocks);
    // the preload has already reported the rotations with no stiffness
    let mut found = vec![];
    if report_weak(&fine, &who, &weak, &mut found) {
        out.warnings.append(&mut found);
        return out;
    }
    let kmul = |v: &[f64]| -> Vec<f64> {
        let mut y = vec![0.0; neq];
        kc.mul(v, &mut y);
        y
    };

    let joints = am.nodes.len();
    for (c, ends) in combos.iter().zip(&axial) {
        // ---- −K_G of the preload; releases condense it with the stiffness, as the mass
        let mut g = Sparse::new(neq);
        for ((e, kl), &(piece, t)) in elems.iter().zip(&kls).zip(&of) {
            let [n0, n1] = ends[piece];
            let n = t.map(|t| n0 + t * (n1 - n0));
            if n == [0.0; 2] {
                continue;
            }
            let gl = condense_mass(kl, &k_geometric([-n[0], -n[1]], e.l), &e.rel);
            let gg = transform_k(&gl, &e.r);
            let mut ds = [None; 12];
            ds[..6].copy_from_slice(&eq[e.n1]);
            ds[6..].copy_from_slice(&eq[e.n2]);
            for i in 0..12 {
                for j in 0..12 {
                    if let (Some(a), Some(b)) = (ds[i], ds[j])
                        && a <= b
                        && gg[i][j] != 0.0
                    {
                        g.add(a, b, gg[i][j]);
                    }
                }
            }
        }
        let g = Csr::from_upper(&g.compress());
        let apply = |q: &[f64], _: &[f64]| -> Vec<f64> {
            let mut y = vec![0.0; neq];
            g.mul(q, &mut y);
            kf.solve(&mut y);
            y
        };
        let (theta, vectors) = lanczos(neq, opts.modes, FLOOR, &apply, &kmul);
        let modes = theta
            .iter()
            .zip(&vectors)
            .take_while(|(t, _)| **t * LARGEST_FACTOR > 1.0)
            .enumerate()
            .map(|(i, (t, phi))| {
                let mut shape: Vec<[f64; 6]> = eq
                    .iter()
                    .map(|row| row.map(|e| e.map_or(0.0, |e| phi[e])))
                    .collect();
                let size = |u: &[f64; 6]| (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
                // the first of equals, so a joint wins over the inside of a member
                let largest = |r: std::ops::Range<usize>| {
                    r.fold((0, 0.0), |m, n| {
                        let s = size(&shape[n]);
                        if s > m.1 * (1.0 + 1e-9) { (n, s) } else { m }
                    })
                };
                let (at, top) = largest(0..shape.len());
                let joint = largest(0..joints).1;
                // a deterministic sign: the largest component there positive
                let big = shape[at][..3]
                    .iter()
                    .fold(0.0_f64, |a, v| if v.abs() > a.abs() { *v } else { a });
                let scale = if top > 0.0 { top.copysign(big) } else { 1.0 };
                shape.truncate(joints);
                shape.iter_mut().flatten().for_each(|v| *v /= scale);
                let bar = at.checked_sub(joints).map(|n| &am.bars[bar_of_joint[n]]);
                BucklingMode {
                    number: i + 1,
                    factor: 1.0 / t,
                    joint_share: if top > 0.0 { joint / top } else { 0.0 },
                    at: fine.nodes[at].position,
                    element: bar.map(|b| b.element),
                    label: bar.map(|b| b.label.clone()),
                    shape,
                }
            })
            .collect();
        out.combinations.push(CombinationBuckling {
            combination: c.name.clone(),
            limit_state: c.limit_state,
            modes,
        });
    }
    out.solved = true;
    if report_weak(&fine, &who, kf.late_weak(), &mut out.warnings) {
        out.combinations.clear();
        out.solved = false;
    }
    out
}

#[cfg(test)]
mod tests {
    use core_bim::{MemberKind, MemberProperties, SectionProperties, Tolerance};

    use super::*;
    use crate::{Bar, NodalForce};

    const E: f64 = 200e9;
    /// Major and minor second moments of the test section (m⁴).
    const I: (f64, f64) = (8e-5, 2e-5);
    const PI2: f64 = std::f64::consts::PI * std::f64::consts::PI;

    /// A frame of members between points: (from, to, pinned at both ends).
    struct Frame {
        am: AnalyticalModel,
        loads: LoadSet,
    }

    impl Frame {
        fn new() -> Self {
            Frame {
                am: AnalyticalModel::default(),
                loads: LoadSet::new(),
            }
        }

        fn member(&mut self, label: &str, a: [f64; 3], b: [f64; 3], pinned: bool) -> Id {
            let tol = Tolerance::default();
            let [n1, n2] = [a, b].map(|p| self.am.node_at(Point3::new(p[0], p[1], p[2]), &tol));
            let element = Id::new();
            let mut releases = core_bim::Releases::default();
            if pinned {
                releases.start.major = true;
                releases.start.minor = true;
                releases.end.major = true;
                releases.end.minor = true;
            }
            self.am.bars.push(Bar {
                element,
                label: label.into(),
                kind: MemberKind::Column,
                n1,
                n2,
                length: (0..3).map(|d| (b[d] - a[d]).powi(2)).sum::<f64>().sqrt(),
                props: MemberProperties {
                    section: SectionProperties {
                        // stiff axially, so the preload does not shorten the frame
                        area: 1.0,
                        i_major: I.0,
                        i_minor: I.1,
                        depth: 0.2,
                        width: 0.1,
                        ..Default::default()
                    },
                    e_modulus: E,
                    unit_weight: 0.0,
                    thermal_expansion: 1.2e-5,
                },
                rotation: 0.0,
                releases,
                strip: None,
            });
            element
        }

        fn fix(&mut self, p: [f64; 3]) {
            let n = self
                .am
                .node_at(Point3::new(p[0], p[1], p[2]), &Tolerance::default());
            self.am.nodes[n].support = true;
        }

        fn force(&mut self, p: [f64; 3], force: [f64; 3]) {
            self.loads.nodal.push(NodalForce {
                position: Point3::new(p[0], p[1], p[2]),
                case: "Q".into(),
                force,
                moment: [0.0; 3],
            });
        }

        fn run(&self, factor: f64, modes: usize) -> BucklingResults {
            buckling(
                &self.am,
                &self.loads,
                &[Combination {
                    name: "C1".into(),
                    limit_state: LimitState::Uls,
                    factors: vec![("Q".into(), factor)],
                }],
                &BucklingOptions {
                    modes,
                    pinned_bases: false,
                },
            )
        }
    }

    #[test]
    fn geometric_stiffness_of_a_constant_force_is_the_frames() {
        let (a, b) = (
            k_geometric([-3.0; 2], 2.5),
            crate::frame3d::k_geometric(-3.0, 2.5),
        );
        for i in 0..12 {
            for j in 0..12 {
                assert!((a[i][j] - b[i][j]).abs() < 1e-12, "{i},{j}");
            }
        }
    }

    fn close(a: f64, b: f64, rel: f64) {
        assert!((a / b - 1.0).abs() < rel, "{a} against {b}");
    }

    /// Euler's cantilever, P = π²EI/(4L²), about both axes; the load reversed does not buckle
    /// it, and twice the combination factor halves the load factor.
    #[test]
    fn cantilever_matches_euler() {
        let (l, p) = (4.0, 10e3);
        let mut f = Frame::new();
        f.member("C1", [0.0; 3], [0.0, 0.0, l], false);
        f.fix([0.0; 3]);
        f.force([0.0, 0.0, l], [0.0, 0.0, -p]);
        let r = f.run(1.0, 2);
        assert!(r.solved && r.warnings.is_empty(), "{:?}", r.warnings);
        let m = &r.combinations[0].modes;
        close(m[0].factor, PI2 * E * I.1 / (4.0 * l * l) / p, 1e-4);
        close(m[1].factor, PI2 * E * I.0 / (4.0 * l * l) / p, 1e-4);
        // the top sways: a joint
        assert!((m[0].joint_share - 1.0).abs() < 1e-9 && m[0].element.is_none());
        assert!((m[0].at.z - l).abs() < 1e-9);
        assert_eq!(r.critical_sway(), r.critical());
        let top = m[0].shape[1];
        assert!((top[0].hypot(top[1]) - 1.0).abs() < 1e-9, "{top:?}");
        close(
            f.run(2.0, 1).combinations[0].modes[0].factor,
            m[0].factor / 2.0,
            1e-8,
        );
        assert!(f.run(-1.0, 2).combinations[0].modes.is_empty());
        assert!(f.run(0.0, 2).combinations[0].modes.is_empty());
    }

    /// A strut held at both ends by stiff supports: pinned by releases, π²EI/L²; clamped,
    /// 4π²EI/L². It buckles between its joints, which one element per member would miss.
    #[test]
    fn struts_buckle_between_their_joints() {
        for (pinned, factor, tol) in [(true, 1.0, 1e-3), (false, 4.0, 1e-2)] {
            let (l, p) = (5.0, 10e3);
            let mut f = Frame::new();
            // the head is a joint of two members, free only along the strut: a rigid lever holds it
            let strut = f.member("D1", [0.0; 3], [0.0, 0.0, l], pinned);
            f.fix([0.0; 3]);
            let head =
                f.am.node_at(Point3::new(0.0, 0.0, l), &Tolerance::default());
            f.am.nodes[head].support = true;
            let k = [None, None, Some(1.0), None, None, None];
            f.am.nodes[head].base = Some(crate::BaseSupport::Springs(k));
            f.force([0.0, 0.0, l], [0.0, 0.0, -p]);
            let r = f.run(1.0, 1);
            assert!(r.solved, "{:?}", r.warnings);
            let m = &r.combinations[0].modes[0];
            close(m.factor, factor * PI2 * E * I.1 / (l * l) / p, tol);
            assert!(m.joint_share < 1e-3, "{}", m.joint_share);
            assert!(r.critical_sway().is_none());
            assert_eq!(m.element, Some(strut));
            assert_eq!(m.label.as_deref(), Some("D1"));
            assert!((m.at.z - l / 2.0).abs() < 1e-9);
        }
    }

    /// A column under its own weight q: (qL)cr = 7.837·EI/L² (Timoshenko & Gere, *Theory of
    /// Elastic Stability*, 2.12): the axial force varies along the member.
    #[test]
    fn column_under_its_own_weight() {
        let (l, q) = (10.0, 1e3);
        let mut f = Frame::new();
        let c = f.member("C1", [0.0; 3], [0.0, 0.0, l], false);
        f.fix([0.0; 3]);
        f.loads.insert((c, "Q".into()), q);
        let m = &f.run(1.0, 1).combinations[0].modes[0];
        close(m.factor, 7.837 * E * I.1 / (l * l) / (q * l), 1e-3);
    }

    /// Diagonals that cross without a joint are not joined by the division: each buckles over
    /// its whole length.
    #[test]
    fn crossing_members_stay_apart() {
        let (a, p) = (3.0, 10e3);
        let one = |cross: bool| {
            let mut f = Frame::new();
            f.member("D1", [0.0; 3], [a, 0.0, a], false);
            f.fix([0.0; 3]);
            f.force([a, 0.0, a], [-p, 0.0, -p]);
            if cross {
                f.member("D2", [a, 0.0, 0.0], [0.0, 0.0, a], false);
                f.fix([a, 0.0, 0.0]);
                f.fix([0.0, 0.0, a]);
            }
            f.run(1.0, 1).combinations[0].modes[0].factor
        };
        close(one(true), one(false), 1e-9);
    }

    /// The load factor is where the second-order analysis of the same column loses its
    /// stiffness: P-Delta is valid just below it and reports the critical load just above.
    #[test]
    fn agrees_with_the_p_delta_analysis() {
        let (l, p) = (4.0, 10e3);
        let mut f = Frame::new();
        // several members in line, so that both analyses have the same divisions
        for k in 0..4 {
            let z = l * k as f64 / 4.0;
            f.member("C", [0.0, 0.0, z], [0.0, 0.0, z + l / 4.0], false);
        }
        f.fix([0.0; 3]);
        f.force([0.0, 0.0, l], [p / 100.0, 0.0, -p]);
        let lambda = f.run(1.0, 1).combinations[0].modes[0].factor;
        let critical = |factor: f64| {
            use crate::Solver;
            FrameSolver {
                second_order: true,
                ..Default::default()
            }
            .solve(
                &f.am,
                &f.loads,
                &[Combination {
                    name: "C1".into(),
                    limit_state: LimitState::Uls,
                    factors: vec![("Q".into(), factor)],
                }],
            )
            .warnings
            .iter()
            .any(|w| w.contains("critical load"))
        };
        assert!(!critical(0.99 * lambda));
        assert!(critical(1.01 * lambda));
    }

    #[test]
    fn a_mechanism_is_reported() {
        let mut f = Frame::new();
        f.member("C1", [0.0; 3], [0.0, 0.0, 3.0], false);
        f.force([0.0, 0.0, 3.0], [0.0, 0.0, -1.0]);
        let r = f.run(1.0, 1);
        assert!(!r.solved && r.combinations.is_empty() && r.critical().is_none());
        assert!(r.warnings.iter().any(|w| w.contains("mechanism")));
    }
}
