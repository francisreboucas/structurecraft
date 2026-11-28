//! `analysis-engine`: analytical model derived from the physical model + solvers.
//!
//! Physical vs. analytical separation (as in Tekla/TQS): the user models physical parts; the
//! analytical model (nodes, bars, supports) is **derived** and reproducible from the BIM revision.
//! Results carry `model_revision` — UI/MCP know when they are stale.
//!
//! Solvers behind the `Solver` trait: [`frame3d::FrameSolver`] (linear 3D frame, direct
//! stiffness, 6 DOF per node; the default) and `SimpleSpanSolver` (simply supported beams and
//! load take-down, kept as a didactic comparison).

pub mod frame3d;

use std::collections::BTreeMap;

use core_bim::{
    Combination, Element, Id, LimitState, MemberKind, MemberProperties, Model, Point3, Releases,
    Tolerance,
};
use serde::{Deserialize, Serialize};

/// Resolves section + material of an element. Implemented in `app-api` by delegating to
/// the domains — keeps this crate independent of catalogs and design codes.
pub trait PropertyResolver {
    fn resolve(&self, e: &Element) -> Result<MemberProperties, String>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    pub index: usize,
    pub position: Point3,
    /// Column base at the lowest level (pinned/fixed support: Phase 1).
    pub support: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bar {
    pub element: Id,
    pub label: String,
    pub kind: MemberKind,
    /// Lower/start node and upper/end node.
    pub n1: usize,
    pub n2: usize,
    pub length: f64,
    pub props: MemberProperties,
    /// Section rotation about the axis (degrees) and end releases, with ends ordered as
    /// n1 → n2 (columns are stored bottom to top, so their releases may be swapped).
    #[serde(default)]
    pub rotation: f64,
    #[serde(default)]
    pub releases: Releases,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AnalyticalModel {
    pub model_revision: u64,
    pub nodes: Vec<Node>,
    pub bars: Vec<Bar>,
    pub warnings: Vec<String>,
}

fn node_at(nodes: &mut Vec<Node>, p: Point3, tol: &Tolerance) -> usize {
    // O(n) per lookup; Phase 1: spatial hash (grid) for large models.
    if let Some(n) = nodes.iter().find(|n| n.position.approx_eq(&p, tol)) {
        return n.index;
    }
    let index = nodes.len();
    nodes.push(Node {
        index,
        position: p,
        support: false,
    });
    index
}

/// Derives the analytical model: merges coincident end points (within tolerance) into nodes.
pub fn derive(model: &Model, resolver: &dyn PropertyResolver, tol: &Tolerance) -> AnalyticalModel {
    let mut am = AnalyticalModel {
        model_revision: model.revision,
        ..Default::default()
    };
    for e in model.elements.values() {
        let (Some(axis), Some(kind)) = (e.axis(), e.member_kind()) else {
            continue;
        };
        let props = match resolver.resolve(e) {
            Ok(p) => p,
            Err(msg) => {
                am.warnings.push(format!("{}: {msg}", e.label()));
                continue;
            }
        };
        let (a, b) = if kind == MemberKind::Column {
            (axis.lower(), axis.upper())
        } else {
            (axis.start, axis.end)
        };
        // keep releases attached to the right physical end when a column is flipped
        let flipped = kind == MemberKind::Column && axis.start.z > axis.end.z;
        let mut releases = e.releases();
        if flipped {
            std::mem::swap(&mut releases.start, &mut releases.end);
        }
        let n1 = node_at(&mut am.nodes, a, tol);
        let n2 = node_at(&mut am.nodes, b, tol);
        am.bars.push(Bar {
            element: e.id,
            label: e.label(),
            kind,
            n1,
            n2,
            length: axis.length(),
            props,
            rotation: e.rotation(),
            releases,
        });
    }
    let base_z = am
        .bars
        .iter()
        .filter(|b| b.kind == MemberKind::Column)
        .map(|b| am.nodes[b.n1].position.z)
        .fold(f64::INFINITY, f64::min);
    for b in am.bars.iter().filter(|b| b.kind == MemberKind::Column) {
        if am.nodes[b.n1].position.z <= base_z + tol.length {
            am.nodes[b.n1].support = true;
        }
    }
    am
}

/// Line loads per (element, case), N/m. Self-weight goes into case "G".
pub type LoadSet = BTreeMap<(Id, String), f64>;

pub fn collect_loads(model: &Model, am: &AnalyticalModel, include_self_weight: bool) -> LoadSet {
    let mut set = LoadSet::new();
    for l in model.member_loads.values() {
        *set.entry((l.element, l.case.clone())).or_default() += l.q;
    }
    if include_self_weight {
        for b in &am.bars {
            *set.entry((b.element, "G".to_string())).or_default() += b.props.self_weight();
        }
    }
    set
}

/// Maximum internal forces per bar and combination (SI: N, N·m, m).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberResult {
    pub element: Id,
    pub combination: String,
    pub limit_state: LimitState,
    /// Axial force (compression positive).
    pub n: f64,
    pub v_max: f64,
    pub m_max: f64,
    pub deflection: f64,
    pub length: f64,
    /// Largest sagging (≥ 0) and hogging (≤ 0) strong-axis moments along the member.
    #[serde(default)]
    pub m_pos: f64,
    #[serde(default)]
    pub m_neg: f64,
    /// Weak-axis moment with the largest magnitude (signed).
    #[serde(default)]
    pub m_minor: f64,
    /// Internal forces along the member (frame solver), for diagrams; empty for solvers that
    /// only give extremes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stations: Vec<Station>,
}

/// Internal forces and displacement at a point of a member, in its local axes (x along the
/// member, y the section depth direction, z = x × y). Units SI.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Station {
    /// Distance from the member's start (m).
    pub x: f64,
    /// Axial force, compression positive.
    pub n: f64,
    pub vy: f64,
    pub vz: f64,
    /// Minor-axis moment.
    pub my: f64,
    /// Strong-axis moment; positive sags beams (tension at the bottom).
    pub mz: f64,
    /// Torsion.
    pub t: f64,
    /// Displacement across the member relative to its chord (m).
    pub dy: f64,
    pub dz: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisResults {
    pub model_revision: u64,
    pub solver: String,
    pub combinations: Vec<Combination>,
    pub members: Vec<MemberResult>,
    pub warnings: Vec<String>,
}

impl AnalysisResults {
    pub fn for_element(&self, id: Id) -> impl Iterator<Item = &MemberResult> {
        self.members.iter().filter(move |r| r.element == id)
    }
}

pub trait Solver {
    fn name(&self) -> &'static str;
    fn solve(
        &self,
        am: &AnalyticalModel,
        loads: &LoadSet,
        combos: &[Combination],
    ) -> AnalysisResults;
}

/// Didactic solver. Explicit assumptions: simply supported beams under uniform load;
/// columns receive the reactions of the beams framing into their top node and carry them
/// down. No bending in columns, no braces, no second-order effects.
pub struct SimpleSpanSolver;

impl Solver for SimpleSpanSolver {
    fn name(&self) -> &'static str {
        "simple-span-v0"
    }

    fn solve(
        &self,
        am: &AnalyticalModel,
        loads: &LoadSet,
        combos: &[Combination],
    ) -> AnalysisResults {
        let mut members = Vec::new();
        let mut warnings = am.warnings.clone();
        if am.bars.iter().any(|b| b.kind == MemberKind::Brace) {
            warnings.push("braces ignored by simple-span solver (frame solver: phase 1)".into());
        }
        let q_of = |id: Id, c: &Combination| -> f64 {
            c.factors
                .iter()
                .map(|(case, f)| f * loads.get(&(id, case.clone())).copied().unwrap_or(0.0))
                .sum()
        };

        for c in combos {
            let mut node_load = vec![0.0_f64; am.nodes.len()];
            for b in am.bars.iter().filter(|b| b.kind == MemberKind::Beam) {
                let q = q_of(b.element, c);
                let l = b.length;
                let ei = b.props.e_modulus * b.props.section.i_major;
                let r = q * l / 2.0;
                node_load[b.n1] += r;
                node_load[b.n2] += r;
                members.push(MemberResult {
                    element: b.element,
                    combination: c.name.clone(),
                    limit_state: c.limit_state,
                    n: 0.0,
                    v_max: r,
                    m_max: q * l * l / 8.0,
                    deflection: 5.0 * q * l.powi(4) / (384.0 * ei),
                    length: l,
                    m_pos: (q * l * l / 8.0).max(0.0),
                    m_neg: (q * l * l / 8.0).min(0.0),
                    m_minor: 0.0,
                    stations: vec![],
                });
            }
            // Load takedown: columns from top to bottom.
            let mut cols: Vec<&Bar> = am
                .bars
                .iter()
                .filter(|b| b.kind == MemberKind::Column)
                .collect();
            cols.sort_by(|a, b| {
                am.nodes[b.n2]
                    .position
                    .z
                    .total_cmp(&am.nodes[a.n2].position.z)
            });
            for b in cols {
                // load "q" on a column = linear self-weight (N/m) along its height
                let n = node_load[b.n2] + q_of(b.element, c) * b.length;
                node_load[b.n1] += n;
                members.push(MemberResult {
                    element: b.element,
                    combination: c.name.clone(),
                    limit_state: c.limit_state,
                    n,
                    v_max: 0.0,
                    m_max: 0.0,
                    deflection: 0.0,
                    length: b.length,
                    m_pos: 0.0,
                    m_neg: 0.0,
                    m_minor: 0.0,
                    stations: vec![],
                });
            }
        }
        AnalysisResults {
            model_revision: am.model_revision,
            solver: self.name().into(),
            combinations: combos.to_vec(),
            members,
            warnings,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_bim::SectionProperties;

    fn props() -> MemberProperties {
        MemberProperties {
            section: SectionProperties {
                area: 0.01,
                i_major: 1e-4,
                i_minor: 1e-5,
                w_el_major: 1e-3,
                z_pl_major: 1.1e-3,
                depth: 0.3,
                width: 0.15,
                web_thickness: Some(0.006),
            },
            e_modulus: 200e9,
            unit_weight: 0.0,
        }
    }

    #[test]
    fn simply_supported_beam_and_load_takedown() {
        let mut am = AnalyticalModel::default();
        let tol = Tolerance::default();
        let p = |x: f64, z: f64| Point3::new(x, 0.0, z);
        let (a0, a1) = (
            node_at(&mut am.nodes, p(0.0, 0.0), &tol),
            node_at(&mut am.nodes, p(0.0, 3.0), &tol),
        );
        let (b0, b1) = (
            node_at(&mut am.nodes, p(6.0, 0.0), &tol),
            node_at(&mut am.nodes, p(6.0, 3.0), &tol),
        );
        let (beam, c1, c2) = (Id::new(), Id::new(), Id::new());
        let bar = |element, kind, n1, n2, length| Bar {
            element,
            label: String::new(),
            kind,
            n1,
            n2,
            length,
            props: props(),
            rotation: 0.0,
            releases: Releases::default(),
        };
        am.bars.push(bar(beam, MemberKind::Beam, a1, b1, 6.0));
        am.bars.push(bar(c1, MemberKind::Column, a0, a1, 3.0));
        am.bars.push(bar(c2, MemberKind::Column, b0, b1, 3.0));
        let mut loads = LoadSet::new();
        loads.insert((beam, "Q".into()), 10_000.0);
        let combo = Combination {
            name: "c".into(),
            limit_state: LimitState::Uls,
            factors: vec![("Q".into(), 1.0)],
        };
        let r = SimpleSpanSolver.solve(&am, &loads, &[combo]);
        let rb = r.for_element(beam).next().unwrap();
        assert!((rb.m_max - 45_000.0).abs() < 1e-6); // qL²/8
        let rc = r.for_element(c1).next().unwrap();
        assert!((rc.n - 30_000.0).abs() < 1e-6); // qL/2
    }
}
