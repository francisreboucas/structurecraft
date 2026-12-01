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
pub mod grillage;

use std::collections::BTreeMap;

use core_bim::{
    Combination, Element, ElementKind, Id, LimitState, MemberKind, MemberProperties, Model, Point3,
    Releases, Tolerance,
};
use serde::{Deserialize, Serialize};

/// Resolves section + material of an element. Implemented in `app-api` by delegating to
/// the domains — keeps this crate independent of catalogs and design codes.
pub trait PropertyResolver {
    fn resolve(&self, e: &Element) -> Result<MemberProperties, String>;

    /// Support condition at the base of a column (RFC 0004). `None`: no condition of its own,
    /// the solver's model-wide setting applies (fixed, or pinned with `pinned_bases`).
    fn base_support(&self, _column: &Element, _model: &Model) -> Option<BaseSupport> {
        None
    }
}

/// Member extension with the base condition of a column (RFC 0004):
/// `{"condition": "fixed" | "pinned" | "springs", "k": [kx, ky, kz, krx, kry, krz]}`.
pub const SUPPORT_EXT: &str = "analysis.support";

/// Reads the value of [`SUPPORT_EXT`]; the error explains the expected shape.
pub fn parse_support(v: &serde_json::Value) -> Result<BaseSupport, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Raw {
        condition: String,
        #[serde(default)]
        k: Option<Vec<Option<f64>>>,
    }
    const SHAPE: &str = "analysis.support must be {\"condition\": \"fixed\" | \"pinned\" | \"springs\", \"k\": [kx, ky, kz, krx, kry, krz]} with k only for springs: six stiffnesses ≥ 0 (N/m, N·m/rad) or null for rigid";
    let r: Raw = serde_json::from_value(v.clone()).map_err(|_| SHAPE.to_string())?;
    match (r.condition.as_str(), r.k) {
        ("fixed", None) => Ok(BaseSupport::Fixed),
        ("pinned", None) => Ok(BaseSupport::Pinned),
        ("springs", Some(k))
            if k.len() == 6 && k.iter().flatten().all(|x| x.is_finite() && *x >= 0.0) =>
        {
            let mut a = [None; 6];
            a.copy_from_slice(&k);
            Ok(BaseSupport::Springs(a))
        }
        _ => Err(SHAPE.to_string()),
    }
}

/// Support condition of a column base (RFC 0004).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BaseSupport {
    /// All six degrees of freedom restrained.
    Fixed,
    /// Translations restrained, rotations free.
    Pinned,
    /// Stiffness per degree of freedom, global axes: [kx, ky, kz] in N/m and [krx, kry, krz] in
    /// N·m/rad; `None` = rigid, `0` = free.
    Springs([Option<f64>; 6]),
}

impl BaseSupport {
    /// Whether degree of freedom `d` (0–5) is a rigid restraint.
    pub fn restrains(&self, d: usize) -> bool {
        match self {
            Self::Fixed => true,
            Self::Pinned => d < 3,
            Self::Springs(k) => k[d].is_none(),
        }
    }

    /// Spring stiffness of degree of freedom `d`, if it is a spring.
    pub fn spring(&self, d: usize) -> Option<f64> {
        match self {
            Self::Springs(k) => k[d],
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Pinned => "pinned",
            Self::Springs(_) => "springs",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    pub index: usize,
    pub position: Point3,
    /// Column base at the lowest level.
    pub support: bool,
    /// Condition of that support when the column sets its own (RFC 0004); `None` follows the
    /// solver's model-wide setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<BaseSupport>,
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
    /// Set on the strips that model a slab (grillage analogy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strip: Option<grillage::StripInfo>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AnalyticalModel {
    pub model_revision: u64,
    pub nodes: Vec<Node>,
    pub bars: Vec<Bar>,
    pub warnings: Vec<String>,
    /// Grids of the slabs (grillage analogy), for applying their area loads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slabs: Vec<grillage::SlabGrid>,
}

pub(crate) fn node_at(nodes: &mut Vec<Node>, p: Point3, tol: &Tolerance) -> usize {
    // O(n) per lookup; Phase 1: spatial hash (grid) for large models.
    if let Some(n) = nodes.iter().find(|n| n.position.approx_eq(&p, tol)) {
        return n.index;
    }
    let index = nodes.len();
    nodes.push(Node {
        index,
        position: p,
        support: false,
        base: None,
    });
    index
}

/// Extension (`true`) on members the analysis leaves out: secondary steel such as stairs and
/// guardrails, drawn and listed but not part of the frame.
pub const NON_STRUCTURAL_EXT: &str = "analysis.non_structural";

/// A wall is one bar at its centre line (RFC 0006): a member end that meets the wall's top or
/// base elsewhere along its length is not connected to it. Warns about each one.
fn wall_edge_warnings(am: &mut AnalyticalModel, tol: &Tolerance) {
    let mut warn = vec![];
    for w in am.bars.iter().filter(|b| b.kind == MemberKind::Wall) {
        let half = w.props.section.depth / 2.0;
        let (s, c) = w.rotation.to_radians().sin_cos();
        let dir = (-s, c);
        for node in [w.n1, w.n2] {
            let p = am.nodes[node].position;
            for b in am.bars.iter().filter(|b| b.element != w.element) {
                for n in [b.n1, b.n2] {
                    if n == node {
                        continue;
                    }
                    let q = am.nodes[n].position;
                    let (dx, dy) = (q.x - p.x, q.y - p.y);
                    let along = dx * dir.0 + dy * dir.1;
                    let across = (dx * dir.1 - dy * dir.0).abs();
                    if (q.z - p.z).abs() <= tol.length
                        && across <= w.props.section.width / 2.0 + tol.length
                        && along.abs() <= half + tol.length
                    {
                        warn.push(format!(
                            "{}: meets the wall {} away from its centre line; not connected (the wall is analysed as a column at its centre)",
                            b.label, w.label
                        ));
                    }
                }
            }
        }
    }
    warn.dedup();
    am.warnings.extend(warn);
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
        if e.ext.get(NON_STRUCTURAL_EXT).and_then(|v| v.as_bool()) == Some(true) {
            continue;
        }
        let props = match resolver.resolve(e) {
            Ok(p) => p,
            Err(msg) => {
                am.warnings.push(format!("{}: {msg}", e.label()));
                continue;
            }
        };
        let (a, b) = if kind.is_vertical() {
            (axis.lower(), axis.upper())
        } else {
            (axis.start, axis.end)
        };
        // keep releases attached to the right physical end when a column is flipped
        let flipped = kind.is_vertical() && axis.start.z > axis.end.z;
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
            strip: None,
        });
    }
    wall_edge_warnings(&mut am, tol);
    for e in model
        .elements
        .values()
        .filter(|e| matches!(e.kind, ElementKind::Slab { .. }))
    {
        // the slab gets nodes where member ends touch its plane (column tops, beam ends)
        let z = match &e.kind {
            ElementKind::Slab { outline, .. } => outline.first().map_or(0.0, |p| p.z),
            _ => 0.0,
        };
        let snap: Vec<(f64, f64)> = model
            .elements
            .values()
            .filter_map(|m| m.axis())
            .flat_map(|a| [a.start, a.end])
            .filter(|p| (p.z - z).abs() <= tol.length)
            .map(|p| (p.x, p.y))
            .collect();
        let added = resolver
            .resolve(e)
            .and_then(|props| grillage::add_slab(&mut am, e, &props, tol, &snap));
        if let Err(msg) = added {
            am.warnings.push(format!("{}: {msg}", e.label()));
        }
    }
    let base_z = am
        .bars
        .iter()
        .filter(|b| b.kind.is_vertical())
        .map(|b| am.nodes[b.n1].position.z)
        .fold(f64::INFINITY, f64::min);
    for b in am.bars.iter().filter(|b| b.kind.is_vertical()) {
        if am.nodes[b.n1].position.z <= base_z + tol.length {
            am.nodes[b.n1].support = true;
            if let Some(e) = model.elements.get(&b.element) {
                am.nodes[b.n1].base = resolver.base_support(e, model);
            }
        }
    }
    am
}

/// A concentrated load case entry at a point (global force N, moment N·m).
#[derive(Debug, Clone, PartialEq)]
pub struct NodalForce {
    pub position: Point3,
    pub case: String,
    pub force: [f64; 3],
    pub moment: [f64; 3],
}

/// Loads of every case: uniform line loads per (element, case) as a global vector (N/m) and
/// concentrated loads at joints. Self-weight goes into case "G".
#[derive(Debug, Clone, Default)]
pub struct LoadSet {
    pub line: BTreeMap<(Id, String), [f64; 3]>,
    pub nodal: Vec<NodalForce>,
}

impl LoadSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a gravity line load (N/m, positive downward).
    pub fn insert(&mut self, key: (Id, String), q: f64) {
        self.add_line(key, [0.0, 0.0, -q]);
    }

    pub fn add_line(&mut self, key: (Id, String), v: [f64; 3]) {
        let e = self.line.entry(key).or_insert([0.0; 3]);
        for i in 0..3 {
            e[i] += v[i];
        }
    }

    /// Global line load vector of an element in a case.
    pub fn vector(&self, id: Id, case: &str) -> [f64; 3] {
        self.line
            .get(&(id, case.to_string()))
            .copied()
            .unwrap_or([0.0; 3])
    }

    /// Gravity intensity (positive downward) of an element in a case.
    pub fn gravity(&self, id: Id, case: &str) -> f64 {
        -self.vector(id, case)[2]
    }

    /// True when some load is horizontal or concentrated.
    pub fn has_lateral_or_nodal(&self) -> bool {
        !self.nodal.is_empty()
            || self
                .line
                .values()
                .any(|v| v[0].abs() > 0.0 || v[1].abs() > 0.0)
    }
}

pub fn collect_loads(model: &Model, am: &AnalyticalModel, include_self_weight: bool) -> LoadSet {
    let mut set = LoadSet::new();
    for l in model.member_loads.values() {
        set.add_line((l.element, l.case.clone()), l.direction.vector(l.q));
    }
    for l in model.nodal_loads.values() {
        set.nodal.push(NodalForce {
            position: l.position,
            case: l.case.clone(),
            force: l.force,
            moment: l.moment,
        });
    }
    if include_self_weight {
        // slab strips overlap in X and Y: their weight goes to the grid nodes instead
        for b in am.bars.iter().filter(|b| b.strip.is_none()) {
            set.insert((b.element, "G".to_string()), b.props.self_weight());
        }
    }
    for g in &am.slabs {
        let mut per_case: Vec<(String, f64)> = model
            .elements
            .get(&g.element)
            .and_then(|e| e.ext.get(grillage::LOADS_EXT))
            .and_then(|v| v.as_object())
            .map(|o| {
                o.iter()
                    .filter_map(|(k, v)| v.as_f64().map(|q| (k.clone(), q)))
                    .collect()
            })
            .unwrap_or_default();
        if include_self_weight {
            per_case.push(("G".into(), g.thickness * g.unit_weight));
        }
        for (case, q) in per_case {
            for (p, area) in &g.nodes {
                set.nodal.push(NodalForce {
                    position: *p,
                    case: case.clone(),
                    force: [0.0, 0.0, -q * area],
                    moment: [0.0; 3],
                });
            }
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
    /// Weak-axis shear with the largest magnitude (absolute); `v_max` is the strong-axis one.
    #[serde(default)]
    pub v_minor: f64,
    /// Internal forces along the member (frame solver), for diagrams; empty for solvers that
    /// only give extremes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stations: Vec<Station>,
    /// Slab rows (grillage): the direction, with moments and shears per metre of width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strip: Option<grillage::StripInfo>,
}

impl MemberResult {
    /// The largest shear in either axis, for summaries (a column bending about its weak axis
    /// carries its shear in `v_minor`).
    pub fn shear(&self) -> f64 {
        self.v_max.max(self.v_minor)
    }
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
    /// Joint displacements per combination (frame solver), for deformed shapes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<NodeResult>,
}

/// Displacement of a joint in a combination: translations (m) and rotations (rad), global.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeResult {
    pub combination: String,
    pub position: Point3,
    pub u: [f64; 6],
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
        if loads.has_lateral_or_nodal() {
            warnings.push("horizontal and nodal loads ignored by simple-span solver".into());
        }
        if am.bars.iter().any(|b| b.kind == MemberKind::Brace) {
            warnings.push("braces ignored by simple-span solver (frame solver: phase 1)".into());
        }
        if !am.slabs.is_empty() {
            warnings.push("slabs ignored by simple-span solver (use the frame solver)".into());
        }
        if am.nodes.iter().any(|n| n.base.is_some()) {
            warnings.push(
                "column base conditions (analysis.support, footing springs) ignored by simple-span solver (use the frame solver)"
                    .into(),
            );
        }
        let q_of = |id: Id, c: &Combination| -> f64 {
            c.factors
                .iter()
                .map(|(case, f)| f * loads.gravity(id, case))
                .sum()
        };

        for c in combos {
            let mut node_load = vec![0.0_f64; am.nodes.len()];
            for b in am
                .bars
                .iter()
                .filter(|b| b.kind == MemberKind::Beam && b.strip.is_none())
            {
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
                    v_minor: 0.0,
                    stations: vec![],
                    strip: None,
                });
            }
            // Load takedown: columns from top to bottom.
            let mut cols: Vec<&Bar> = am.bars.iter().filter(|b| b.kind.is_vertical()).collect();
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
                    v_minor: 0.0,
                    stations: vec![],
                    strip: None,
                });
            }
        }
        AnalysisResults {
            model_revision: am.model_revision,
            solver: self.name().into(),
            combinations: combos.to_vec(),
            members,
            warnings,
            nodes: vec![],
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
                ..Default::default()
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
            strip: None,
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
