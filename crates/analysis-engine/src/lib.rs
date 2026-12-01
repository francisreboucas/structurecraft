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
    Combination, Element, ElementKind, Id, LimitState, LoadDirection, MemberKind, MemberLoadKind,
    MemberProperties, Model, Point3, Releases, Tolerance,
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

/// The i and j ends of a member (RFC 0008): start → end for beams and braces, lower → upper for
/// columns and walls. Positions of member loads and result stations are measured from the i end.
pub fn member_ends(e: &Element) -> Option<(Point3, Point3)> {
    let axis = e.axis()?;
    Some(if e.member_kind()?.is_vertical() {
        (axis.lower(), axis.upper())
    } else {
        (axis.start, axis.end)
    })
}

/// The local axes of a member in the analysis, as rows x, y, z in global coordinates: x from
/// the i end to the j end; y the section's depth direction (the projection of global Z for
/// beams and braces, global Y for vertical members) turned by `rotation` (degrees,
/// counterclockwise looking from j towards i); z = x × y. Local member loads act along them.
pub fn member_axes(i: Point3, j: Point3, rotation: f64) -> [[f64; 3]; 3] {
    frame3d::local_axes([i.x, i.y, i.z], [j.x, j.y, j.z], rotation)
}

/// The local axes of a member element ([`member_axes`] from its [`member_ends`]).
pub fn element_axes(e: &Element) -> Option<[[f64; 3]; 3]> {
    let (i, j) = member_ends(e)?;
    (i.distance(&j) > 1e-9).then(|| member_axes(i, j, e.rotation()))
}

/// What a member action is; positions in metres from the member's i end, `a < b`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ActionKind {
    /// A force `p` (N) at `a`.
    Force { a: f64, p: f64 },
    /// A moment `m` (N·m) at `a`, about the action's direction.
    Moment { a: f64, m: f64 },
    /// A load varying linearly from `q1` at `a` to `q2` at `b` (N/m of member length).
    Distributed { a: f64, b: f64, q1: f64, q2: f64 },
}

/// A member load other than a whole-length uniform one in a global direction (RFC 0008):
/// positions resolved and clipped to the member, `projected` already turned into the intensity
/// along the member, `direction` global or local.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberAction {
    pub element: Id,
    pub case: String,
    pub direction: LoadDirection,
    pub kind: ActionKind,
}

/// A temperature load on a member (RFC 0008): the uniform change `dt` and the differences
/// across the section `dt_y` = T(+y face) − T(−y face) and `dt_z` = T(+z face) − T(−z face), in
/// K. Every analysis piece of the member takes it.
#[derive(Debug, Clone, PartialEq)]
pub struct ThermalAction {
    pub element: Id,
    pub case: String,
    pub dt: f64,
    pub dt_y: f64,
    pub dt_z: f64,
}

/// A support movement at a column base in one case (RFC 0008): global translations (m) and
/// rotations (rad), `[ux, uy, uz, rx, ry, rz]`. A rigid degree of freedom of the base moves by
/// the value; the ground end of a spring moves by it.
#[derive(Debug, Clone, PartialEq)]
pub struct ImposedAction {
    pub position: Point3,
    pub case: String,
    pub u: [f64; 6],
}

/// Loads of every case: uniform line loads per (element, case) as a global vector (N/m), the
/// other member loads (`member`), temperature (`thermal`), support movements (`imposed`) and
/// concentrated loads at joints. Self-weight goes into case "G". `warnings` name the loads left
/// out (members not analysed, positions off the member, temperature without α, movements away
/// from the supports).
#[derive(Debug, Clone, Default)]
pub struct LoadSet {
    pub line: BTreeMap<(Id, String), [f64; 3]>,
    pub nodal: Vec<NodalForce>,
    pub member: Vec<MemberAction>,
    pub thermal: Vec<ThermalAction>,
    pub imposed: Vec<ImposedAction>,
    pub warnings: Vec<String>,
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

    /// The member actions of an element.
    pub fn actions_of(&self, id: Id) -> impl Iterator<Item = &MemberAction> {
        self.member.iter().filter(move |a| a.element == id)
    }
}

/// Distance within which a load position counts as the member's end or an analysis node: the
/// model tolerance (m).
pub(crate) const AT: f64 = 1e-4;

/// Turns a member load into the analysis's terms on a member of length `length` and unit axis
/// `x` (i → j): positions resolved and clipped, `projected` applied. `Err` says why a load is
/// left out.
fn member_action(
    l: &core_bim::MemberLoad,
    label: &str,
    length: f64,
    x: [f64; 3],
) -> Result<MemberAction, String> {
    let m = |v: f64| format!("{v:.3} m");
    let kind = match l.kind {
        MemberLoadKind::Temperature => {
            return Err(format!(
                "{label}: a temperature load is not a force or moment; ignored here"
            ));
        }
        MemberLoadKind::Point | MemberLoadKind::Moment => {
            let a = l.a.unwrap_or(0.0);
            if !(-AT..=length + AT).contains(&a) {
                return Err(format!(
                    "{label}: a {} load at {} is outside the member (length {}) and was ignored",
                    l.kind.name(),
                    m(a),
                    m(length)
                ));
            }
            let a = a.clamp(0.0, length);
            if l.kind == MemberLoadKind::Point {
                ActionKind::Force { a, p: l.q }
            } else if l.direction == LoadDirection::Gravity {
                return Err(format!(
                    "{label}: a moment needs an axis (gravity is not one); ignored"
                ));
            } else {
                ActionKind::Moment { a, m: l.q }
            }
        }
        MemberLoadKind::Uniform | MemberLoadKind::Trapezoidal => {
            let (a, b) = l.span(length).unwrap_or((0.0, length));
            let (q1, q2) = l.values();
            let at = |t: f64| {
                if b > a {
                    q1 + (q2 - q1) * (t - a) / (b - a)
                } else {
                    q1
                }
            };
            let (ca, cb) = (a.max(0.0), b.min(length));
            if cb - ca <= AT {
                return Err(format!(
                    "{label}: a load from {} to {} is outside the member (length {}) and was ignored",
                    m(a),
                    m(b),
                    m(length)
                ));
            }
            // projected: per unit length of the projection on the plane normal to the load
            let mut f = 1.0;
            if l.projected && !l.direction.is_local() {
                let d = l.direction.unit(&[[0.0; 3]; 3]);
                let c = [
                    x[1] * d[2] - x[2] * d[1],
                    x[2] * d[0] - x[0] * d[2],
                    x[0] * d[1] - x[1] * d[0],
                ];
                f = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
            }
            ActionKind::Distributed {
                a: ca,
                b: cb,
                q1: at(ca) * f,
                q2: at(cb) * f,
            }
        }
    };
    Ok(MemberAction {
        element: l.element,
        case: l.case.clone(),
        direction: l.direction,
        kind,
    })
}

pub fn collect_loads(model: &Model, am: &AnalyticalModel, include_self_weight: bool) -> LoadSet {
    let mut set = LoadSet::new();
    for l in model.member_loads.values() {
        let label = model
            .elements
            .get(&l.element)
            .map_or_else(|| l.element.short(), |e| e.label());
        let Some(bar) = am
            .bars
            .iter()
            .find(|b| b.element == l.element && b.strip.is_none())
        else {
            set.warnings.push(format!(
                "{label}: not in the analysis; its load in case {} was ignored",
                l.case
            ));
            continue;
        };
        if l.kind == MemberLoadKind::Temperature {
            if bar.props.thermal_expansion > 0.0 {
                set.thermal.push(ThermalAction {
                    element: l.element,
                    case: l.case.clone(),
                    dt: l.dt,
                    dt_y: l.dt_y,
                    dt_z: l.dt_z,
                });
            } else {
                set.warnings.push(format!(
                    "{label}: its material gives no coefficient of thermal expansion; the temperature load in case {} has no effect",
                    l.case
                ));
            }
            continue;
        }
        // today's loads keep their path: whole-length uniform loads in global directions
        if l.kind == MemberLoadKind::Uniform
            && !l.projected
            && let Some(v) = l.direction.vector(l.q)
        {
            set.add_line((l.element, l.case.clone()), v);
            continue;
        }
        let (p, q) = (am.nodes[bar.n1].position, am.nodes[bar.n2].position);
        let d = [q.x - p.x, q.y - p.y, q.z - p.z];
        let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-12);
        match member_action(l, &label, bar.length, [d[0] / n, d[1] / n, d[2] / n]) {
            Ok(a) => {
                // a distributed load reaching past a shortened member keeps its part on it
                if let (ActionKind::Distributed { a: ca, b: cb, .. }, Some((a0, b0))) =
                    (a.kind, l.span(bar.length))
                    && (ca > a0 + AT || cb < b0 - AT)
                {
                    set.warnings.push(format!(
                        "{label}: the part of a load beyond the member's length ({:.3} m) was ignored",
                        bar.length
                    ));
                }
                set.member.push(a);
            }
            Err(w) => set.warnings.push(w),
        }
    }
    // support movements act on column bases, the only supports of the analysis (RFC 0004)
    let tol = Tolerance::default();
    for d in model.imposed_displacements.values() {
        let p = d.position;
        if !am
            .nodes
            .iter()
            .any(|n| n.support && n.position.approx_eq(&p, &tol))
        {
            set.warnings.push(format!(
                "imposed displacement at ({:.3}, {:.3}, {:.3}) in case {} is not at a column base and was ignored",
                p.x, p.y, p.z, d.case
            ));
            continue;
        }
        let r = d.rotation;
        let t = d.translation;
        set.imposed.push(ImposedAction {
            position: p,
            case: d.case.clone(),
            u: [t[0], t[1], t[2], r[0], r[1], r[2]],
        });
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

/// Didactic solver. Explicit assumptions: simply supported beams; columns receive the reactions
/// of the beams framing into their top node and carry them down. No bending in columns, no
/// braces, no second-order effects. Member loads (RFC 0008): beams take the vertical components
/// of forces and distributed loads and the moments about the horizontal axis across them;
/// columns carry vertical forces down. Other components are ignored with a warning.
pub struct SimpleSpanSolver;

/// Vertical loads on a simply supported span, along the member from its i end: forces (N,
/// positive down), moments (N·m, positive clockwise seen with the span to the right, i.e.
/// increasing the sagging moment beyond them) and linear loads (N/m, positive down).
#[derive(Default)]
struct SpanLoads {
    forces: Vec<(f64, f64)>,
    moments: Vec<(f64, f64)>,
    dists: Vec<(f64, f64, f64, f64)>,
}

impl SpanLoads {
    /// Force and moment about `x` of the loads on `[0, x]` (`right`: a concentrated load at `x`
    /// is passed). Returns (Σ downward force, Σ moment of the forces about x, Σ moments).
    fn left_of(&self, x: f64, right: bool) -> (f64, f64, f64) {
        let mut f = 0.0;
        let mut m = 0.0;
        let mut c = 0.0;
        for (a, p) in &self.forces {
            if a < &(x - 1e-9) || (right && *a <= x + 1e-9) {
                f += p;
                m += p * (x - a);
            }
        }
        for (a, cm) in &self.moments {
            if a < &(x - 1e-9) || (right && *a <= x + 1e-9) {
                c += cm;
            }
        }
        for (a, b, q1, q2) in &self.dists {
            if *a >= x {
                continue;
            }
            let xe = b.min(x);
            let qe = q1 + (q2 - q1) * if b > a { (xe - a) / (b - a) } else { 0.0 };
            let len = xe - a;
            let fr = (q1 + qe) / 2.0 * len;
            f += fr;
            m += fr * (x - a) - len * len * (q1 + 2.0 * qe) / 6.0;
        }
        (f, m, c)
    }

    fn breaks(&self, l: f64) -> Vec<f64> {
        let mut b = vec![0.0, l];
        b.extend(self.forces.iter().map(|x| x.0));
        b.extend(self.moments.iter().map(|x| x.0));
        for (a, e, _, _) in &self.dists {
            b.push(*a);
            b.push(*e);
        }
        b.retain(|x| (0.0..=l).contains(x));
        b.sort_by(f64::total_cmp);
        b.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);
        b
    }
}

/// A simply supported span of length `l` and stiffness `ei` under `loads`: the end reactions
/// (upward), the stations (shear, sagging moment and deflection by integrating M/EI) and the
/// largest deflection.
fn simple_span(l: f64, ei: f64, loads: &SpanLoads) -> (f64, f64, Vec<Station>, f64) {
    let (ft, mt, ct) = loads.left_of(l, true);
    // M(l) = R1·l − (moment of the loads about l) + Σ moments = 0
    let r1 = (mt - ct) / l;
    let r2 = ft - r1;
    let moment = |x: f64, right: bool| {
        let (_, m, c) = loads.left_of(x, right);
        r1 * x - m + c
    };
    let shear = |x: f64, right: bool| r1 - loads.left_of(x, right).0;
    let breaks = loads.breaks(l);
    // ∫₀ˣ (x − s)·M(s) ds, exact by Gauss between the loads' break points
    let first_moment = |x: f64| {
        let mut sum = 0.0;
        for w in breaks.windows(2) {
            let (s0, s1) = (w[0], w[1].min(x));
            if s1 <= s0 {
                break;
            }
            let h = (s1 - s0) / 2.0;
            for (g, wt) in frame3d::GAUSS3 {
                let s = s0 + h * (1.0 + g);
                sum += wt * h * (x - s) * moment(s, true);
            }
        }
        sum
    };
    let whole = first_moment(l);
    // downward deflection: δ'' = −M/EI with δ(0) = δ(l) = 0
    let deflection = |x: f64| (x / l * whole - first_moment(x)) / ei;
    // stations: even ones, both sides of concentrated loads, ends of distributed ones and the
    // points of zero shear
    let mut xs: Vec<(f64, bool)> = (0..9).map(|s| (l * s as f64 / 8.0, s < 8)).collect();
    for (a, _) in loads.forces.iter().chain(&loads.moments) {
        if *a > 1e-9 && *a < l - 1e-9 {
            xs.push((*a, false));
            xs.push((*a, true));
        }
    }
    for w in breaks.windows(2) {
        let (s0, s1) = (w[0], w[1]);
        xs.push((s0, true));
        for x in frame3d::quadratic_roots(
            s0,
            s1,
            shear(s0, true),
            shear((s0 + s1) / 2.0, true),
            shear(s1, false),
        ) {
            xs.push((x, true));
        }
    }
    xs.retain(|x| x.0 >= 0.0 && x.0 <= l);
    xs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    xs.dedup_by(|a, b| (a.0 - b.0).abs() <= 1e-9 && a.1 == b.1);
    let stations: Vec<Station> = xs
        .iter()
        .map(|&(x, right)| Station {
            x,
            n: 0.0,
            vy: shear(x, right),
            vz: 0.0,
            my: 0.0,
            mz: moment(x, right),
            t: 0.0,
            dy: -deflection(x),
            dz: 0.0,
        })
        .collect();
    // the largest deflection: a fine scan, then golden-section search around the best point
    let n = 64;
    let best = (0..=n)
        .map(|i| l * i as f64 / n as f64)
        .max_by(|a, b| deflection(*a).abs().total_cmp(&deflection(*b).abs()))
        .unwrap_or(0.0);
    let (mut lo, mut hi) = ((best - l / n as f64).max(0.0), (best + l / n as f64).min(l));
    let g = (5f64.sqrt() - 1.0) / 2.0;
    for _ in 0..60 {
        let (x1, x2) = (hi - g * (hi - lo), lo + g * (hi - lo));
        if deflection(x1).abs() > deflection(x2).abs() {
            hi = x2;
        } else {
            lo = x1;
        }
    }
    let dmax = deflection((lo + hi) / 2.0)
        .abs()
        .max(deflection(best).abs());
    (r1, r2, stations, dmax)
}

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
        warnings.extend(loads.warnings.iter().cloned());
        if loads.has_lateral_or_nodal() {
            warnings.push("horizontal and nodal loads ignored by simple-span solver".into());
        }
        if am.bars.iter().any(|b| b.kind == MemberKind::Brace) {
            warnings.push("braces ignored by simple-span solver (frame solver: phase 1)".into());
        }
        if !am.slabs.is_empty() {
            warnings.push("slabs ignored by simple-span solver (use the frame solver)".into());
        }
        if !loads.thermal.is_empty() {
            warnings.push(
                "temperature loads ignored by simple-span solver (use the frame solver)".into(),
            );
        }
        if !loads.imposed.is_empty() {
            warnings.push(
                "imposed support displacements ignored by simple-span solver (use the frame solver)"
                    .into(),
            );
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
        // member actions in the solver's terms, per bar: vertical forces and loads (down) and
        // moments about the horizontal axis across beams; what is left out is warned once
        let mut other_components = false;
        let mut column_moments = false;
        let mut span_of = |b: &Bar, c: &Combination| -> SpanLoads {
            let mut out = SpanLoads::default();
            let (p, q) = (am.nodes[b.n1].position, am.nodes[b.n2].position);
            let r = member_axes(p, q, b.rotation);
            let x = r[0];
            // horizontal axis across a beam (the bending axis of vertical loads)
            let across = {
                let v = [-x[1], x[0], 0.0];
                let n = (v[0] * v[0] + v[1] * v[1]).sqrt();
                (n > 1e-9).then(|| [v[0] / n, v[1] / n, 0.0])
            };
            for act in loads.actions_of(b.element) {
                let f: f64 = c
                    .factors
                    .iter()
                    .filter(|(case, _)| *case == act.case)
                    .map(|x| x.1)
                    .sum();
                if f == 0.0 {
                    continue;
                }
                let u = act.direction.unit(&r);
                let down = -u[2];
                let horizontal = (u[0] * u[0] + u[1] * u[1]).sqrt();
                match act.kind {
                    ActionKind::Force { a, p } => {
                        other_components |= horizontal > 1e-9;
                        out.forces.push((a, p * f * down));
                    }
                    ActionKind::Distributed { a, b: e, q1, q2 } => {
                        other_components |= horizontal > 1e-9;
                        out.dists.push((a, e, q1 * f * down, q2 * f * down));
                    }
                    ActionKind::Moment { a, m } => match (b.kind, across) {
                        (MemberKind::Beam, Some(n)) => {
                            let along = u[0] * n[0] + u[1] * n[1] + u[2] * n[2];
                            other_components |= (1.0 - along.abs()) > 1e-9;
                            out.moments.push((a, m * f * along));
                        }
                        _ => column_moments = true,
                    },
                }
            }
            out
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
                let mut span = span_of(b, c);
                if span.forces.is_empty() && span.moments.is_empty() && span.dists.is_empty() {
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
                    continue;
                }
                if q != 0.0 {
                    span.dists.push((0.0, l, q, q));
                }
                let (r1, r2, stations, deflection) = simple_span(l, ei, &span);
                node_load[b.n1] += r1;
                node_load[b.n2] += r2;
                let pick = |f: &dyn Fn(&Station) -> f64| {
                    stations
                        .iter()
                        .map(f)
                        .max_by(|a, b| a.abs().total_cmp(&b.abs()))
                        .unwrap_or(0.0)
                };
                members.push(MemberResult {
                    element: b.element,
                    combination: c.name.clone(),
                    limit_state: c.limit_state,
                    n: 0.0,
                    v_max: pick(&|s| s.vy).abs(),
                    m_max: pick(&|s| s.mz),
                    deflection,
                    length: l,
                    m_pos: stations.iter().map(|s| s.mz).fold(0.0, f64::max),
                    m_neg: stations.iter().map(|s| s.mz).fold(0.0, f64::min),
                    m_minor: 0.0,
                    v_minor: 0.0,
                    stations,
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
                // load "q" on a column = linear self-weight (N/m) along its height, plus the
                // vertical member loads on it
                let span = span_of(b, c);
                let along: f64 = span.forces.iter().map(|x| x.1).sum::<f64>()
                    + span
                        .dists
                        .iter()
                        .map(|(a, e, q1, q2)| (q1 + q2) / 2.0 * (e - a))
                        .sum::<f64>();
                let n = node_load[b.n2] + q_of(b.element, c) * b.length + along;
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
        if other_components {
            warnings.push(
                "member load components other than vertical forces and moments about the axis across beams ignored by simple-span solver"
                    .into(),
            );
        }
        if column_moments {
            warnings.push("moments on columns ignored by simple-span solver".into());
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
            thermal_expansion: 1.2e-5,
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

    /// The beam and columns of `simply_supported_beam_and_load_takedown`, with member actions
    /// (case Q) on the beam and the columns, solved by the simple-span solver.
    fn simple_span_run(
        acts: impl Fn(Id, Id) -> Vec<MemberAction>,
    ) -> (AnalysisResults, Id, Id, Id) {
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
        loads.member = acts(beam, c1);
        let combo = Combination {
            name: "c".into(),
            limit_state: LimitState::Uls,
            factors: vec![("Q".into(), 1.0)],
        };
        (SimpleSpanSolver.solve(&am, &loads, &[combo]), beam, c1, c2)
    }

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

    fn warned_in(set: &LoadSet, s: &str) -> usize {
        set.warnings.iter().filter(|w| w.contains(s)).count()
    }

    /// RFC 0008 benchmark 1 with the simple-span solver (beam deflection tables, e.g. AISC Steel
    /// Construction Manual, Table 3-23, simple beam with a concentrated load at any point):
    /// M = P·a·b/L, reactions P·b/L and P·a/L, P·a²·b²/(3EIL) under the load and the largest
    /// deflection P·a·b·(a + 2b)·√(3a(a + 2b))/(27EIL) with a the larger part. A moment about
    /// the axis across the beam jumps the moment diagram; columns carry their vertical point
    /// loads down.
    #[test]
    fn simple_span_member_loads() {
        let (l, a, p) = (6.0, 2.0, 20_000.0);
        let b = l - a;
        let (r, beam, c1, c2) = simple_span_run(|beam, col| {
            vec![
                act(beam, LoadDirection::Gravity, ActionKind::Force { a, p }),
                act(col, LoadDirection::Gravity, ActionKind::Force { a: 1.0, p }),
            ]
        });
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        let m = r.for_element(beam).next().unwrap();
        assert!(close(m.m_pos, p * a * b / l, 1e-12), "{}", m.m_pos);
        assert!(close(m.v_max, p * b / l, 1e-12));
        let n = |id| r.for_element(id).next().unwrap().n;
        assert!(close(n(c1), p * b / l + p, 1e-12) && close(n(c2), p * a / l, 1e-12));
        let ei = 200e9 * 1e-4;
        let under = m.stations.iter().find(|s| (s.x - a).abs() < 1e-12).unwrap();
        assert!(close(-under.dy, p * a * a * b * b / (3.0 * ei * l), 1e-12));
        let (big, small) = (b, a);
        let dmax = p * big * small * (big + 2.0 * small) * (3.0 * big * (big + 2.0 * small)).sqrt()
            / (27.0 * ei * l);
        assert!(
            close(m.deflection, dmax, 1e-9),
            "{} vs {dmax}",
            m.deflection
        );

        // moment about global Y (the axis across a beam along X): −M0·a/L to M0·b/L
        let m0 = 30_000.0;
        let (r, beam, c1, _) = simple_span_run(|beam, col| {
            vec![
                act(beam, LoadDirection::Y, ActionKind::Moment { a, m: m0 }),
                act(col, LoadDirection::X, ActionKind::Moment { a: 1.0, m: m0 }),
            ]
        });
        let m = r.for_element(beam).next().unwrap();
        assert!(close(m.m_neg, -m0 * a / l, 1e-12) && close(m.m_pos, m0 * b / l, 1e-12));
        assert!(close(r.for_element(c1).next().unwrap().n, -m0 / l, 1e-12));
        assert!(
            r.warnings.iter().any(|w| w.contains("moments on columns")),
            "{:?}",
            r.warnings
        );

        // a triangle 0 → q: Mmax = qL²/(9√3); a horizontal load is warned about
        let q = 10_000.0;
        let (r, beam, _, _) = simple_span_run(|beam, _| {
            vec![
                act(
                    beam,
                    LoadDirection::Gravity,
                    ActionKind::Distributed {
                        a: 0.0,
                        b: l,
                        q1: 0.0,
                        q2: q,
                    },
                ),
                act(beam, LoadDirection::X, ActionKind::Force { a, p }),
            ]
        });
        let m = r.for_element(beam).next().unwrap();
        assert!(
            close(m.m_pos, q * l * l / (9.0 * 3f64.sqrt()), 1e-12),
            "{}",
            m.m_pos
        );
        assert!(r.warnings.iter().any(|w| w.contains("other than vertical")));
    }

    struct Props;
    impl PropertyResolver for Props {
        fn resolve(&self, _: &Element) -> Result<MemberProperties, String> {
            Ok(props())
        }
    }

    /// `collect_loads` keeps today's uniform loads in `line`, resolves the others along the
    /// member (a projected load on a rafter at θ is q·cos θ per member length, a gravity load
    /// q·|x × d|), clips what lies beyond the member and reports the loads it leaves out.
    #[test]
    fn member_loads_are_resolved_along_the_member() {
        use core_bim::{
            Element, ElementKind, Line3, MaterialFamily, MaterialRef, MemberLoad, MemberLoadKind,
            SectionRef,
        };
        let mut m = Model::new("t", "en-US");
        let member = |a: Point3, b: Point3| Element {
            id: Id::new(),
            name: None,
            level: None,
            material: MaterialRef {
                family: MaterialFamily::Steel,
                grade: "A572-50".into(),
            },
            kind: ElementKind::Member {
                kind: MemberKind::Beam,
                axis: Line3::new(a, b),
                section: SectionRef::Catalog {
                    designation: "W250x25.3".into(),
                },
                rotation: 0.0,
                releases: Default::default(),
            },
            member_type: None,
            ext: Default::default(),
        };
        // a rafter 4 m across and 3 m up: length 5, cos θ = 0.8
        let rafter = member(Point3::new(0.0, 0.0, 3.0), Point3::new(4.0, 0.0, 6.0));
        let mut stair = member(Point3::new(0.0, 2.0, 3.0), Point3::new(4.0, 2.0, 3.0));
        stair
            .ext
            .insert(NON_STRUCTURAL_EXT.into(), serde_json::Value::Bool(true));
        let w = 1_000.0;
        let load = |kind, direction, a: Option<f64>, b: Option<f64>| {
            let mut l = MemberLoad::uniform(rafter.id, "Q", w, direction);
            l.kind = kind;
            l.a = a;
            l.b = b;
            l
        };
        let mut projected = load(MemberLoadKind::Uniform, LoadDirection::Gravity, None, None);
        projected.projected = true;
        let mut sideways = projected.clone();
        sideways.id = Id::new();
        sideways.direction = LoadDirection::X;
        let mut temp = load(
            MemberLoadKind::Temperature,
            LoadDirection::Gravity,
            None,
            None,
        );
        temp.dt = 10.0;
        let loads = [
            load(MemberLoadKind::Uniform, LoadDirection::Gravity, None, None),
            projected,
            sideways,
            load(MemberLoadKind::Uniform, LoadDirection::LocalY, None, None),
            load(
                MemberLoadKind::Point,
                LoadDirection::Gravity,
                Some(7.0),
                None,
            ),
            load(
                MemberLoadKind::Trapezoidal,
                LoadDirection::Gravity,
                Some(3.0),
                Some(7.0),
            ),
            temp,
            MemberLoad::uniform(stair.id, "Q", w, LoadDirection::Gravity),
        ];
        for l in loads {
            m.member_loads.insert(l.id, l);
        }
        let settle = core_bim::ImposedDisplacement {
            id: Id::new(),
            position: Point3::new(4.0, 0.0, 6.0),
            case: "Q".into(),
            translation: [0.0, 0.0, -0.01],
            rotation: [0.0; 3],
        };
        m.imposed_displacements.insert(settle.id, settle);
        let rid = rafter.id;
        for e in [rafter, stair] {
            m.elements.insert(e.id, e);
        }
        let am = derive(&m, &Props, &Tolerance::default());
        let set = collect_loads(&m, &am, false);
        assert_eq!(set.vector(rid, "Q"), [0.0, 0.0, -w]);
        let dist = |d: LoadDirection| {
            set.member
                .iter()
                .filter(|a| a.direction == d)
                .map(|a| a.kind)
                .collect::<Vec<_>>()
        };
        // projected gravity: w·|x × (−Z)| = w·cos θ; projected X: w·|x × X| = w·sin θ
        let g = dist(LoadDirection::Gravity);
        assert!(g.iter().any(
            |k| matches!(k, ActionKind::Distributed { a: 0.0, b: 5.0, q1, q2 }
            if close(*q1, 0.8 * w, 1e-12) && close(*q2, 0.8 * w, 1e-12))
        ));
        assert!(
            matches!(dist(LoadDirection::X)[..], [ActionKind::Distributed { q1, .. }]
            if close(q1, 0.6 * w, 1e-12))
        );
        assert!(
            matches!(dist(LoadDirection::LocalY)[..], [ActionKind::Distributed { a: 0.0, b: 5.0, q1, .. }]
            if q1 == w)
        );
        // the trapezoid from 3 to 7 m keeps its part on the member; the point load is dropped
        assert!(
            g.iter()
                .any(|k| matches!(k, ActionKind::Distributed { a: 3.0, b: 5.0, .. }))
        );
        assert!(!g.iter().any(|k| matches!(k, ActionKind::Force { .. })));
        let warned = |s: &str| set.warnings.iter().filter(|w| w.contains(s)).count();
        assert_eq!(warned("beyond the member"), 1, "{:?}", set.warnings);
        assert_eq!(warned("outside the member"), 1, "{:?}", set.warnings);
        assert_eq!(warned("not in the analysis"), 1, "{:?}", set.warnings);
        // temperature goes to `thermal`; a movement away from the column bases is reported
        assert!(
            matches!(&set.thermal[..], [t] if t.element == rid && t.dt == 10.0),
            "{:?}",
            set.thermal
        );
        assert_eq!(warned("not at a column base"), 1, "{:?}", set.warnings);
        let simple = SimpleSpanSolver.solve(&am, &set, &[]);
        assert!(
            simple
                .warnings
                .iter()
                .any(|w| w.contains("temperature loads ignored")),
            "{:?}",
            simple.warnings
        );
        // without α a temperature load has no effect, and says so
        struct NoAlpha;
        impl PropertyResolver for NoAlpha {
            fn resolve(&self, _: &Element) -> Result<MemberProperties, String> {
                Ok(MemberProperties {
                    thermal_expansion: 0.0,
                    ..props()
                })
            }
        }
        let am = derive(&m, &NoAlpha, &Tolerance::default());
        let set = collect_loads(&m, &am, false);
        assert!(set.thermal.is_empty());
        assert_eq!(
            warned_in(&set, "thermal expansion"),
            1,
            "{:?}",
            set.warnings
        );
        // the axes of the rafter: x up the slope, y the projection of Z
        let ax = element_axes(&m.elements[&rid]).unwrap();
        assert!(close(ax[0][0], 0.8, 1e-12) && close(ax[0][2], 0.6, 1e-12));
        assert!(close(ax[1][0], -0.6, 1e-12) && close(ax[1][2], 0.8, 1e-12));
        assert!(close(ax[2][1], -1.0, 1e-12));
    }
}
