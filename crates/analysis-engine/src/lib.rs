//! `analysis-engine`: analytical model derived from the physical model + solvers.
//!
//! Physical vs. analytical separation (as in Tekla/TQS): the user models physical parts; the
//! analytical model (nodes, bars, supports) is **derived** and reproducible from the BIM revision.
//! Results carry `model_revision` — UI/MCP know when they are stale.
//!
//! Solvers behind the `Solver` trait: [`frame3d::FrameSolver`] (linear 3D frame, direct
//! stiffness, 6 DOF per node; the default) and `SimpleSpanSolver` (simply supported beams and
//! load take-down, kept as a didactic comparison).

pub mod buckling;
pub mod dynamics;
pub mod frame3d;
pub mod grillage;
pub mod roof;
pub mod section;
pub mod shell;
mod sparse;

use std::collections::{BTreeMap, HashMap};

use core_bim::{
    Combination, Element, ElementKind, Id, LimitState, LoadDirection, MemberKind, MemberLoadKind,
    MemberProperties, Model, PanelLoad, PanelLoadDirection, PanelLoadKind, Point3, Releases,
    Tolerance, WallFrame,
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
    /// Shell elements of the slabs analysed with them (RFC 0023); those have no strips.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plates: Vec<shell::Plate>,
    /// Where the nodes are, for [`AnalyticalModel::node_at`] (made again when `nodes` was
    /// changed some other way).
    #[serde(skip)]
    index: NodeIndex,
}

/// The nodes by position, in the cells of a grid: the node at a point is looked for in the
/// point's cell and those around it rather than among all nodes (a slab alone brings hundreds).
#[derive(Debug, Clone, Default)]
pub(crate) struct NodeIndex {
    /// Side of a cell, no smaller than the tolerance: a match lies in the point's cell or in
    /// one beside it.
    cell: f64,
    cells: HashMap<[i64; 3], Vec<usize>>,
    /// How many nodes are in the cells.
    len: usize,
}

impl NodeIndex {
    fn cell_for(tol: &Tolerance) -> f64 {
        tol.length.max(1e-3)
    }

    pub(crate) fn of(nodes: &[Node], tol: &Tolerance) -> Self {
        let mut index = Self {
            cell: Self::cell_for(tol),
            cells: HashMap::new(),
            len: 0,
        };
        for n in nodes {
            index.insert(n);
        }
        index
    }

    fn key(&self, p: &Point3) -> [i64; 3] {
        [p.x, p.y, p.z].map(|v| (v / self.cell).floor() as i64)
    }

    fn insert(&mut self, n: &Node) {
        self.cells
            .entry(self.key(&n.position))
            .or_default()
            .push(n.index);
        self.len += 1;
    }

    /// The first node (lowest index) within `tol` of `p` that `keep` accepts, as a search
    /// through `nodes` in order finds it.
    pub(crate) fn find(
        &self,
        nodes: &[Node],
        p: &Point3,
        tol: &Tolerance,
        keep: impl Fn(&Node) -> bool,
    ) -> Option<usize> {
        let k = self.key(p);
        let mut best: Option<usize> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(list) = self.cells.get(&[k[0] + dx, k[1] + dy, k[2] + dz]) else {
                        continue;
                    };
                    for &i in list {
                        let n = &nodes[i];
                        if best.is_none_or(|b| i < b) && n.position.approx_eq(p, tol) && keep(n) {
                            best = Some(i);
                        }
                    }
                }
            }
        }
        best
    }
}

impl AnalyticalModel {
    /// The node at `p` (within the tolerance), made if there is none.
    pub(crate) fn node_at(&mut self, p: Point3, tol: &Tolerance) -> usize {
        if self.index.len != self.nodes.len() || self.index.cell != NodeIndex::cell_for(tol) {
            self.index = NodeIndex::of(&self.nodes, tol);
        }
        if let Some(i) = self.index.find(&self.nodes, &p, tol, |_| true) {
            return i;
        }
        let index = self.nodes.len();
        self.nodes.push(Node {
            index,
            position: p,
            support: false,
            base: None,
        });
        self.index.insert(&self.nodes[index]);
        index
    }
}

/// The node at `p` among `nodes`, made if there is none (the tests build small models node by
/// node; [`AnalyticalModel::node_at`] does the same through its index).
#[cfg(test)]
pub(crate) fn node_at(nodes: &mut Vec<Node>, p: Point3, tol: &Tolerance) -> usize {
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
/// Slabs are grillages; [`derive_with`] can take shell elements for them.
pub fn derive(model: &Model, resolver: &dyn PropertyResolver, tol: &Tolerance) -> AnalyticalModel {
    derive_with(model, resolver, tol, shell::SlabModel::default())
}

/// [`derive`] with the slabs as `slabs` says.
pub fn derive_with(
    model: &Model,
    resolver: &dyn PropertyResolver,
    tol: &Tolerance,
    slabs: shell::SlabModel,
) -> AnalyticalModel {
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
        let n1 = am.node_at(a, tol);
        let n2 = am.node_at(b, tol);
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
        let mut snap: Vec<(f64, f64)> = model
            .elements
            .values()
            .filter_map(|m| m.axis())
            .flat_map(|a| [a.start, a.end])
            .filter(|p| (p.z - z).abs() <= tol.length)
            .map(|p| (p.x, p.y))
            .collect();
        // and at its point loads and the ends of its line loads, of every case (RFC 0008)
        snap.extend(
            model
                .panel_loads
                .values()
                .filter(|l| {
                    l.element == e.id
                        && matches!(l.kind, PanelLoadKind::Point | PanelLoadKind::Line)
                })
                .flat_map(|l| l.points.iter().map(|p| (p[0], p[1]))),
        );
        let added = resolver
            .resolve(e)
            .and_then(|props| grillage::add_slab(&mut am, e, &props, tol, &snap, slabs));
        if let Err(msg) = added {
            am.warnings.push(format!("{}: {msg}", e.label()));
        }
    }
    if slabs == shell::SlabModel::Shell {
        shell::mesh(&mut am, tol);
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
    panel_loads(model, am, &mut set);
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

/// Turns the panel loads of the model into the analysis's loads (RFC 0008): nodal forces at the
/// grid nodes of slabs, member actions on the column of walls, and temperature of the slab's
/// strips and the wall's column. Loads that cannot be applied are warned about.
fn panel_loads(model: &Model, am: &AnalyticalModel, set: &mut LoadSet) {
    let tol = Tolerance::default();
    for l in model.panel_loads.values() {
        let Some(e) = model.elements.get(&l.element) else {
            set.warnings.push(format!(
                "panel load {} in case {}: its element is missing; ignored",
                l.id.short(),
                l.case
            ));
            continue;
        };
        let label = e.label();
        let kind = l.kind.name();
        if !l.points.iter().all(|p| core_bim::on_panel(e, *p, &tol)) {
            set.warnings.push(format!(
                "{label}: a {kind} load in case {} lies outside the panel and was ignored",
                l.case
            ));
            continue;
        }
        let temperature = |set: &mut LoadSet, alpha: Option<f64>, dt_y: f64, dt_z: f64| {
            if alpha.is_some_and(|a| a > 0.0) {
                set.thermal.push(ThermalAction {
                    element: l.element,
                    case: l.case.clone(),
                    dt: l.dt,
                    dt_y,
                    dt_z,
                });
            } else {
                set.warnings.push(format!(
                    "{label}: its material gives no coefficient of thermal expansion; the temperature load in case {} has no effect",
                    l.case
                ));
            }
        };
        if let ElementKind::Roof { .. } = e.kind {
            // a load panel (RFC 0015): its load goes to the members that hold it
            let Some(r) = roof::Roof::of(e, am) else {
                set.warnings.push(format!(
                    "{label}: the roof's outline is not a plane polygon; its {kind} load in case {} was ignored",
                    l.case
                ));
                continue;
            };
            if r.supports.is_empty() {
                set.warnings.push(format!(
                    "{label}: no member holds the roof (members whose ends lie within {:.2} m of its plane, under it); its {kind} load in case {} was ignored",
                    roof::SUPPORT_GAP,
                    l.case
                ));
                continue;
            }
            let shared = r.share(l);
            if shared.cantilever {
                set.warnings.push(format!(
                    "{label}: part of its {kind} load in case {} has a member on one side only along the span and went to it whole",
                    l.case
                ));
            }
            if shared.fallback {
                set.warnings.push(format!(
                    "{label}: part of its {kind} load in case {} meets no member along the span and went to the nearest",
                    l.case
                ));
            }
            set.member.extend(shared.actions);
            continue;
        }
        if let ElementKind::Slab { .. } = e.kind {
            let Some(g) = am.slabs.iter().find(|g| g.element == l.element) else {
                set.warnings.push(format!(
                    "{label}: the slab has no grid in the analysis; its {kind} load in case {} was ignored",
                    l.case
                ));
                continue;
            };
            if l.kind == PanelLoadKind::Temperature {
                // every strip: the uniform change, and the gradient over the thickness along
                // its local y, which is vertical
                let alpha = am
                    .bars
                    .iter()
                    .find(|b| b.element == l.element && b.strip.is_some())
                    .map(|b| b.props.thermal_expansion)
                    .or(g.plate.map(|p| p.thermal_expansion));
                temperature(set, alpha, l.dt_t, 0.0);
                continue;
            }
            match g.panel_forces(l) {
                Ok(forces) => set
                    .nodal
                    .extend(forces.into_iter().map(|(p, fz)| NodalForce {
                        position: p,
                        case: l.case.clone(),
                        force: [0.0, 0.0, fz],
                        moment: [0.0; 3],
                    })),
                Err(w) => set.warnings.push(format!(
                    "{label}: {w}; the load in case {} was ignored",
                    l.case
                )),
            }
            continue;
        }
        let Some(w) = WallFrame::of(e) else {
            set.warnings.push(format!(
                "{label}: not a slab, a wall or a roof; its {kind} load in case {} was ignored",
                l.case
            ));
            continue;
        };
        let Some(bar) = am
            .bars
            .iter()
            .find(|b| b.element == l.element && b.strip.is_none())
        else {
            set.warnings.push(format!(
                "{label}: not in the analysis; its {kind} load in case {} was ignored",
                l.case
            ));
            continue;
        };
        if l.kind == PanelLoadKind::Temperature {
            // the wall's column: the gradient across its thickness, its local z
            temperature(set, Some(bar.props.thermal_expansion), 0.0, l.dt_t);
            continue;
        }
        let (i, j) = (am.nodes[bar.n1].position, am.nodes[bar.n2].position);
        set.member
            .extend(wall_actions(l, &w, member_axes(i, j, bar.rotation)));
    }
}

/// The member actions on a wall's column (RFC 0008) of a panel load other than temperature:
/// the load moved to the centre line (`s = L/2`) with the moment of its offset `e = s − L/2`
/// (a normal force adds a torsion, a vertical one an in-plane moment). Positions along the
/// column are elevations above the wall's base. A point load is a member point load; a line
/// load a trapezoidal load over its height (a point load at its resultant when horizontal);
/// a pressure the line load p(z)·w(z) of the polygon's width w(z), as trapezoidal pieces
/// between the polygon's vertex elevations (and `z0`), each split in four, exact for a
/// constant width. The offset moment of each load or piece acts at its resultant.
pub fn wall_actions(l: &PanelLoad, w: &WallFrame, axes: [[f64; 3]; 3]) -> Vec<MemberAction> {
    let (direction, d) = match l.direction {
        PanelLoadDirection::Normal => (LoadDirection::LocalZ, axes[2]),
        PanelLoadDirection::Gravity => (LoadDirection::Gravity, [0.0, 0.0, -1.0]),
        PanelLoadDirection::X => (LoadDirection::X, [1.0, 0.0, 0.0]),
        PanelLoadDirection::Y => (LoadDirection::Y, [0.0, 1.0, 0.0]),
        PanelLoadDirection::Z => (LoadDirection::Z, [0.0, 0.0, 1.0]),
    };
    // the moment of a unit force at offset e = 1 along the base line, in local components
    let y = axes[1];
    let c = [
        y[1] * d[2] - y[2] * d[1],
        y[2] * d[0] - y[0] * d[2],
        y[0] * d[1] - y[1] * d[0],
    ];
    let unit_moment: Vec<(LoadDirection, f64)> = [
        LoadDirection::LocalX,
        LoadDirection::LocalY,
        LoadDirection::LocalZ,
    ]
    .into_iter()
    .zip(axes)
    .map(|(ld, ax)| (ld, ax[0] * c[0] + ax[1] * c[1] + ax[2] * c[2]))
    .filter(|(_, v)| v.abs() > 1e-12)
    .collect();
    let height = w.top - w.base;
    let at = |z: f64| (z - w.base).clamp(0.0, height);
    let half = w.length / 2.0;
    let mut out = vec![];
    let act = |kind: ActionKind, direction: LoadDirection| MemberAction {
        element: l.element,
        case: l.case.clone(),
        direction,
        kind,
    };
    let moment = |out: &mut Vec<MemberAction>, z: f64, me: f64| {
        if me.abs() <= 1e-9 {
            return;
        }
        for (ld, k) in &unit_moment {
            out.push(act(
                ActionKind::Moment {
                    a: at(z),
                    m: me * k,
                },
                *ld,
            ));
        }
    };
    match l.kind {
        PanelLoadKind::Point => {
            let Some(p) = l.points.first() else {
                return out;
            };
            out.push(act(
                ActionKind::Force {
                    a: at(p[1]),
                    p: l.q,
                },
                direction,
            ));
            moment(&mut out, p[1], l.q * (p[0] - half));
        }
        PanelLoadKind::Line => {
            let (Some(p1), Some(p2)) = (l.points.first(), l.points.get(1)) else {
                return out;
            };
            let (q1, q2) = (l.q, l.q2.unwrap_or(l.q));
            let len = (p2[0] - p1[0]).hypot(p2[1] - p1[1]);
            // resultant, offset moment and first moment in z by two-point Gauss (exact)
            let g = 0.5 / 3f64.sqrt();
            let (mut f, mut me, mut fz) = (0.0, 0.0, 0.0);
            for t in [0.5 - g, 0.5 + g] {
                let q = (q1 + (q2 - q1) * t) * len / 2.0;
                f += q;
                me += q * (p1[0] + (p2[0] - p1[0]) * t - half);
                fz += q * (p1[1] + (p2[1] - p1[1]) * t);
            }
            let dz = p2[1] - p1[1];
            if dz.abs() <= AT {
                out.push(act(ActionKind::Force { a: at(p1[1]), p: f }, direction));
                moment(&mut out, p1[1], me);
            } else {
                let k = len / dz.abs();
                let ((za, qa), (zb, qb)) = if dz > 0.0 {
                    ((p1[1], q1), (p2[1], q2))
                } else {
                    ((p2[1], q2), (p1[1], q1))
                };
                out.push(act(
                    ActionKind::Distributed {
                        a: at(za),
                        b: at(zb),
                        q1: qa * k,
                        q2: qb * k,
                    },
                    direction,
                ));
                let zc = if f.abs() > 1e-12 {
                    fz / f
                } else {
                    (za + zb) / 2.0
                };
                moment(&mut out, zc, me);
            }
        }
        PanelLoadKind::Pressure | PanelLoadKind::Hydrostatic => {
            let poly: Vec<(f64, f64)> = if l.points.is_empty() {
                vec![
                    (0.0, w.base),
                    (w.length, w.base),
                    (w.length, w.top),
                    (0.0, w.top),
                ]
            } else {
                l.points.iter().map(|p| (p[0], p[1])).collect()
            };
            // width and first moment about the centre line of the polygon's chord at z
            let chord = |z: f64| -> (f64, f64) {
                grillage::intervals(&poly, z, true).into_iter().fold(
                    (0.0, 0.0),
                    |(w0, s0), (a, b)| {
                        (
                            w0 + (b - a),
                            s0 + ((b - half).powi(2) - (a - half).powi(2)) / 2.0,
                        )
                    },
                )
            };
            let (lo, hi) = poly.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                (lo.min(p.1), hi.max(p.1))
            });
            let mut zs: Vec<f64> = poly.iter().map(|p| p.1).collect();
            if l.kind == PanelLoadKind::Hydrostatic
                && let Some(z0) = l.z0
            {
                zs.push(z0.clamp(lo, hi));
            }
            zs.sort_by(f64::total_cmp);
            zs.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);
            // the pressure within a band below z0 (linear, continuous up to z0)
            let pressure = |z: f64| match (l.kind, l.z0) {
                (PanelLoadKind::Hydrostatic, Some(z0)) => l.q + l.gamma.unwrap_or(0.0) * (z0 - z),
                _ => l.q,
            };
            for band in zs.windows(2) {
                let (za, zb) = (band[0], band[1]);
                let h = zb - za;
                // nothing above the free surface
                let dry =
                    l.kind == PanelLoadKind::Hydrostatic && l.z0.is_none_or(|z0| za >= z0 - 1e-9);
                if h <= 1e-9 || dry {
                    continue;
                }
                // the width is linear within the band: from two inner chords
                let (z1, z2) = (za + h / 4.0, za + 3.0 * h / 4.0);
                let (w1, w2) = (chord(z1).0, chord(z2).0);
                let width = |z: f64| w1 + (w2 - w1) * (z - z1) / (z2 - z1);
                for k in 0..4 {
                    let (a, b) = (za + h * k as f64 / 4.0, za + h * (k + 1) as f64 / 4.0);
                    let (fa, fb) = (pressure(a) * width(a), pressure(b) * width(b));
                    if fa == 0.0 && fb == 0.0 {
                        continue;
                    }
                    out.push(act(
                        ActionKind::Distributed {
                            a: at(a),
                            b: at(b),
                            q1: fa,
                            q2: fb,
                        },
                        direction,
                    ));
                    // offset moment and resultant height by three-point Gauss
                    let (mut f, mut fz, mut me) = (0.0, 0.0, 0.0);
                    for (gp, gw) in frame3d::GAUSS3 {
                        let z = (a + b) / 2.0 + gp * (b - a) / 2.0;
                        let p = pressure(z) * gw * (b - a) / 2.0;
                        f += p * width(z);
                        fz += p * width(z) * z;
                        me += p * chord(z).1;
                    }
                    let zc = if f.abs() > 1e-12 {
                        fz / f
                    } else {
                        (a + b) / 2.0
                    };
                    moment(&mut out, zc, me);
                }
            }
        }
        PanelLoadKind::Temperature => {}
    }
    out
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
    /// Reaction of every support per combination (frame solver).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<SupportReaction>,
}

/// What the ground gives to the structure at a support in a combination: every member that meets
/// there (columns, braces, slab strips) and the loads on the joint itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SupportReaction {
    pub combination: String,
    pub limit_state: LimitState,
    pub position: Point3,
    /// Forces (N) and moments (N·m) about the global axes, acting on the structure.
    pub f: [f64; 6],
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

    /// The results of a column with the reaction of its support as the first station, for the
    /// foundation under it: the reaction has the forces of the braces that meet the base, which
    /// the column's own do not. Axial force along the vertical, shears and moments about the
    /// column's section axes, with the signs of [`Station`]. Unchanged when the base is not a
    /// support or the solver gives no reactions.
    pub fn at_base(&self, column: &Element, tol: &Tolerance) -> Vec<MemberResult> {
        let base = column.axis().map(|a| a.lower());
        let there: HashMap<&str, &[f64; 6]> = self
            .reactions
            .iter()
            .filter(|r| base.is_some_and(|b| r.position.approx_eq(&b, tol)))
            .map(|r| (r.combination.as_str(), &r.f))
            .collect();
        let axes = frame3d::local_axes([0.0; 3], [0.0, 0.0, 1.0], column.rotation());
        let turn = |v: &[f64]| axes.map(|a| a[0] * v[0] + a[1] * v[1] + a[2] * v[2]);
        self.for_element(column.id)
            .cloned()
            .map(|mut m| {
                if let (Some(f), Some(st)) =
                    (there.get(m.combination.as_str()), m.stations.first_mut())
                {
                    let (p, c) = (turn(&f[..3]), turn(&f[3..]));
                    (st.n, st.vy, st.vz) = (p[0], p[1], p[2]);
                    (st.t, st.my, st.mz) = (-c[0], -c[1], -c[2]);
                }
                m
            })
            .collect()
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
            reactions: vec![],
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

    /// Concrete members and slabs: a rectangular section b × h (for a wall, its thickness by
    /// its length), or a 1 m strip of the slab's thickness.
    struct Concrete;
    impl PropertyResolver for Concrete {
        fn resolve(&self, e: &Element) -> Result<MemberProperties, String> {
            let (b, h) = match &e.kind {
                ElementKind::Slab { thickness, .. } => (1.0, *thickness),
                ElementKind::Member {
                    section: core_bim::SectionRef::Rectangular { b, h },
                    ..
                } => (*b, *h),
                _ => return Err("no section".into()),
            };
            Ok(MemberProperties {
                section: SectionProperties {
                    area: b * h,
                    i_major: b * h.powi(3) / 12.0,
                    i_minor: h * b.powi(3) / 12.0,
                    w_el_major: b * h * h / 6.0,
                    z_pl_major: b * h * h / 4.0,
                    depth: h,
                    width: b,
                    web_thickness: None,
                    ..Default::default()
                },
                e_modulus: 30e9,
                unit_weight: 25e3,
                thermal_expansion: 1e-5,
            })
        }
    }

    /// A wall 4 m long along +X from (0, 0) to (4, 0), from z = 0 to 3, 0.2 m thick: its
    /// column stands at (2, 0) and its normal (local z) is +Y.
    fn wall() -> Element {
        Element {
            member_type: None,
            id: Id::new(),
            name: Some("PAR1".into()),
            level: None,
            material: core_bim::MaterialRef {
                family: core_bim::MaterialFamily::Concrete,
                grade: "C30".into(),
            },
            kind: ElementKind::Member {
                kind: MemberKind::Wall,
                axis: core_bim::Line3::new(Point3::new(2.0, 0.0, 0.0), Point3::new(2.0, 0.0, 3.0)),
                section: core_bim::SectionRef::Rectangular { b: 0.2, h: 4.0 },
                rotation: 270.0,
                releases: Releases::default(),
            },
            ext: Default::default(),
        }
    }

    /// Force and moment about the base (z = 0) of a wall's distributed and point actions in
    /// one direction, and the moments by axis.
    fn wall_sums(acts: &[MemberAction], d: LoadDirection) -> (f64, f64, [f64; 3]) {
        let (mut f, mut m, mut mom) = (0.0, 0.0, [0.0; 3]);
        for a in acts {
            match a.kind {
                ActionKind::Distributed {
                    a: za,
                    b: zb,
                    q1,
                    q2,
                } if a.direction == d => {
                    let r = (q1 + q2) / 2.0 * (zb - za);
                    f += r;
                    m += (zb - za) * (zb - za) * (q1 + 2.0 * q2) / 6.0 + za * r;
                }
                ActionKind::Force { a: za, p } if a.direction == d => {
                    f += p;
                    m += p * za;
                }
                ActionKind::Moment { m: v, .. } => {
                    let k = match a.direction {
                        LoadDirection::LocalX => 0,
                        LoadDirection::LocalY => 1,
                        _ => 2,
                    };
                    mom[k] += v;
                }
                _ => {}
            }
        }
        (f, m, mom)
    }

    /// RFC 0008 benchmarks 19 and 20 in the load mapping: water against a whole wall gives
    /// γ·H²·B/2 with its moment γ·H³·B/6 about the base (a surcharge p0 adds p0·H·B and
    /// p0·H²·B/2), with no offset moment; a normal force at offset e from the centre line
    /// adds a torsion P·e, a vertical one an in-plane moment P·e; an off-centre polygon its
    /// resultant times its centroid's offset.
    #[test]
    fn wall_panel_loads_map_onto_its_column() {
        let e = wall();
        let w = WallFrame::of(&e).unwrap();
        assert!(close(w.start[0], 0.0, 1e-12) && w.start[1].abs() < 1e-12);
        assert!(close(w.dir[0], 1.0, 1e-12) && close(w.normal()[1], 1.0, 1e-12));
        let axes = element_axes(&e).unwrap();
        assert!(close(axes[2][1], 1.0, 1e-12), "the normal is local z");
        let (h, b, gamma) = (3.0, 4.0, 10e3);
        let mut water = PanelLoad::new(e.id, "H", PanelLoadKind::Hydrostatic, 0.0);
        water.gamma = Some(gamma);
        water.z0 = Some(3.0);
        let acts = wall_actions(&water, &w, axes);
        let (f, m, mom) = wall_sums(&acts, LoadDirection::LocalZ);
        assert!(close(f, gamma * h * h * b / 2.0, 1e-9), "{f}");
        assert!(close(m, gamma * h.powi(3) * b / 6.0, 1e-9), "{m}");
        assert_eq!(mom, [0.0; 3]);
        let p0 = 5e3;
        water.q = p0;
        let (f2, m2, _) = wall_sums(&wall_actions(&water, &w, axes), LoadDirection::LocalZ);
        assert!(close(f2 - f, p0 * h * b, 1e-9) && close(m2 - m, p0 * h * h * b / 2.0, 1e-9));
        // half full: only below z0, a surcharge too
        water.z0 = Some(1.5);
        let (f, m, _) = wall_sums(&wall_actions(&water, &w, axes), LoadDirection::LocalZ);
        let want = gamma * 1.5 * 1.5 * b / 2.0 + p0 * 1.5 * b;
        assert!(close(f, want, 1e-9), "{f} vs {want}");
        let want = gamma * 1.5f64.powi(3) * b / 6.0 + p0 * 1.5 * 1.5 * b / 2.0;
        assert!(close(m, want, 1e-9), "{m} vs {want}");

        let p = 10e3;
        let mut point = PanelLoad::new(e.id, "Q", PanelLoadKind::Point, p);
        point.points = vec![[3.5, 2.0]];
        let acts = wall_actions(&point, &w, axes);
        assert!(
            acts.iter().any(|a| a.direction == LoadDirection::LocalZ
                && a.kind == ActionKind::Force { a: 2.0, p })
        );
        assert_eq!(
            wall_sums(&acts, LoadDirection::LocalZ).2,
            [1.5 * p, 0.0, 0.0]
        );
        point.direction = PanelLoadDirection::Gravity;
        point.points = vec![[0.5, 3.0]];
        let acts = wall_actions(&point, &w, axes);
        assert!(
            acts.iter().any(|a| a.direction == LoadDirection::Gravity
                && a.kind == ActionKind::Force { a: 3.0, p })
        );
        let mom = wall_sums(&acts, LoadDirection::Gravity).2;
        assert!(
            mom[0] == 0.0 && mom[1] == 0.0 && close(mom[2], -1.5 * p, 1e-12),
            "{mom:?}"
        );

        // a pressure on the corner square s ∈ [3, 4], z ∈ [0, 1]: torsion q·1·1.5
        let mut patch = PanelLoad::new(e.id, "Q", PanelLoadKind::Pressure, 2e3);
        patch.points = vec![[3.0, 0.0], [4.0, 0.0], [4.0, 1.0], [3.0, 1.0]];
        let (f, m, mom) = wall_sums(&wall_actions(&patch, &w, axes), LoadDirection::LocalZ);
        assert!(close(f, 2e3, 1e-9) && close(m, 1e3, 1e-9), "{f} {m}");
        assert!(close(mom[0], 3e3, 1e-9), "{mom:?}");
        // a triangle (width varying with z): the resultant within 1 %
        patch.points = vec![[0.0, 0.0], [4.0, 0.0], [2.0, 3.0]];
        let (f, _, _) = wall_sums(&wall_actions(&patch, &w, axes), LoadDirection::LocalZ);
        assert!(close(f, 2e3 * 6.0, 1e-2), "{f}");
        // a line load up the wall's face: a trapezoid over its height and its offset moment
        let mut line = PanelLoad::new(e.id, "Q", PanelLoadKind::Line, 1e3);
        line.points = vec![[1.0, 0.0], [1.0, 2.0]];
        line.q2 = Some(3e3);
        let (f, m, mom) = wall_sums(&wall_actions(&line, &w, axes), LoadDirection::LocalZ);
        assert!(close(f, 4e3, 1e-12) && close(m, 2.0 * 2.0 * 7e3 / 6.0, 1e-12));
        assert!(close(mom[0], -4e3, 1e-12), "{mom:?}");
    }

    /// RFC 0008 benchmark 21: the temperature of a slab reaches every strip with the gradient
    /// over the thickness (strips clamped at the slab's edges carry m = E·t²·α·ΔT/12 per metre
    /// in both directions) and that of a wall its column, across the thickness (a cantilever
    /// wall bends freely, its top moving α·ΔT·H²/(2t) along its normal).
    #[test]
    fn panel_temperature_reaches_every_strip_and_the_walls_column() {
        use crate::frame3d::FrameSolver;
        let mut m = Model::new("t", "en-US");
        let (a, t) = (4.0, 0.12);
        let slab = Element {
            kind: ElementKind::Slab {
                outline: [(0.0, 0.0), (a, 0.0), (a, a), (0.0, a)]
                    .map(|(x, y)| Point3::new(x, y, 10.0))
                    .to_vec(),
                thickness: t,
            },
            name: Some("L1".into()),
            id: Id::new(),
            ..wall()
        };
        let wall = wall();
        let (dt, dt_t) = (12.0, 20.0);
        for e in [&slab, &wall] {
            let mut l = PanelLoad::new(e.id, "T", PanelLoadKind::Temperature, 0.0);
            l.dt = dt;
            l.dt_t = dt_t;
            m.panel_loads.insert(l.id, l);
        }
        m.elements.insert(slab.id, slab.clone());
        m.elements.insert(wall.id, wall.clone());
        let mut am = derive(&m, &Concrete, &Tolerance::default());
        let set = collect_loads(&m, &am, false);
        assert!(set.warnings.is_empty(), "{:?}", set.warnings);
        let of = |id: Id| set.thermal.iter().find(|x| x.element == id).unwrap();
        let (st, wt) = (of(slab.id), of(wall.id));
        assert_eq!((st.dt, st.dt_y, st.dt_z), (dt, dt_t, 0.0));
        assert_eq!((wt.dt, wt.dt_y, wt.dt_z), (dt, 0.0, dt_t));
        // the slab's edges clamped
        for n in am.nodes.iter_mut().filter(|n| n.position.z == 10.0) {
            let (x, y) = (n.position.x, n.position.y);
            n.support = x == 0.0 || y == 0.0 || x == a || y == a;
        }
        let combo = Combination {
            name: "T".into(),
            limit_state: LimitState::Sls,
            factors: vec![("T".into(), 1.0)],
        };
        let r = FrameSolver::default().solve(&am, &set, &[combo]);
        let want = 30e9 * t * t * 1e-5 * dt_t / 12.0;
        for d in [grillage::StripDir::X, grillage::StripDir::Y] {
            let row = r
                .members
                .iter()
                .find(|x| x.element == slab.id && x.strip.map(|s| s.dir) == Some(d))
                .unwrap();
            assert!(
                close(row.m_pos, want, 1e-6),
                "{d:?}: {} vs {want}",
                row.m_pos
            );
        }
        // the wall: free curvature α·ΔT/t, top moving along −normal (the warm +z face grows)
        let top = r
            .nodes
            .iter()
            .find(|n| {
                n.position
                    .approx_eq(&Point3::new(2.0, 0.0, 3.0), &Tolerance::default())
            })
            .unwrap();
        let drift = 1e-5 * dt_t * 9.0 / (2.0 * 0.2);
        assert!(
            close(top.u[1].abs(), drift, 1e-6),
            "{} vs {drift}",
            top.u[1]
        );
        assert!(close(top.u[2], 1e-5 * dt * 3.0, 1e-6), "{}", top.u[2]);
        let col = r.members.iter().find(|x| x.element == wall.id).unwrap();
        assert!(
            col.m_max.abs() < 1e-3 && col.n.abs() < 1e-3,
            "free: no forces"
        );
    }

    /// Panel loads in the analysis: slab loads become nodal forces at the grid's nodes (the
    /// grid snaps to point loads), wall loads member actions on its column; loads off their
    /// panel and in-plane slab loads are reported.
    #[test]
    fn collect_loads_turns_panel_loads_into_nodal_forces_and_member_actions() {
        let mut m = Model::new("t", "en-US");
        let slab = Element {
            kind: ElementKind::Slab {
                outline: [(0.0, 0.0), (6.0, 0.0), (6.0, 5.0), (0.0, 5.0)]
                    .map(|(x, y)| Point3::new(x, y, 3.0))
                    .to_vec(),
                thickness: 0.12,
            },
            name: Some("L1".into()),
            id: Id::new(),
            ..wall()
        };
        let wall = wall();
        let load = |e: &Element, kind, q, points: Vec<[f64; 2]>| PanelLoad {
            points,
            ..PanelLoad::new(e.id, "Q", kind, q)
        };
        let mut sideways = load(&slab, PanelLoadKind::Pressure, 1e3, vec![]);
        sideways.direction = PanelLoadDirection::X;
        for l in [
            load(&slab, PanelLoadKind::Point, 10e3, vec![[2.37, 1.83]]),
            load(&slab, PanelLoadKind::Point, 10e3, vec![[7.0, 1.0]]),
            sideways,
            load(&wall, PanelLoadKind::Point, 5e3, vec![[3.0, 1.0]]),
        ] {
            m.panel_loads.insert(l.id, l);
        }
        m.elements.insert(slab.id, slab.clone());
        m.elements.insert(wall.id, wall.clone());
        let am = derive(&m, &Concrete, &Tolerance::default());
        let set = collect_loads(&m, &am, false);
        // the snapped point load falls on one node
        let at = Point3::new(2.37, 1.83, 3.0);
        assert!(
            matches!(&set.nodal[..], [n] if n.position.approx_eq(&at, &Tolerance::default())
                && n.force == [0.0, 0.0, -10e3]),
            "{:?}",
            set.nodal
        );
        assert!(set.member.iter().all(|a| a.element == wall.id));
        assert_eq!(set.member.len(), 2, "force and its torsion");
        assert_eq!(
            warned_in(&set, "outside the panel"),
            1,
            "{:?}",
            set.warnings
        );
        assert_eq!(warned_in(&set, "slab's plane"), 1, "{:?}", set.warnings);
    }
}
