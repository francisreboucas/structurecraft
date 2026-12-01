use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use geom_kernel::Tolerance;
use serde::{Deserialize, Serialize};

use crate::{
    BimError, CombinationSettings, Element, ElementKind, Id, LoadCase, LoadNature, MaterialRef,
    MemberKind, MemberLoad, NodalLoad, SectionRef,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub name: String,
    /// Default project language (BCP 47), e.g. "pt-BR".
    pub locale: String,
    /// Regional workspace the project works in ("br-abnt", "us", "eu", "in"): design codes,
    /// load combinations, units and catalogs. Files written before workspaces existed were
    /// Brazilian.
    #[serde(default = "default_workspace")]
    pub workspace: String,
}

/// Workspace of files that do not name one.
pub const DEFAULT_WORKSPACE: &str = "br-abnt";

fn default_workspace() -> String {
    DEFAULT_WORKSPACE.to_string()
}

/// Storey / level (spatial hierarchy). Phase 2: Site > Building > Storey (IFC).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Level {
    pub id: Id,
    pub name: String,
    pub elevation: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub info: ProjectInfo,
    /// Incremented on every applied transaction. Basis of optimistic concurrency
    /// (agent proposals, analysis results, file on disk).
    pub revision: u64,
    pub levels: BTreeMap<Id, Level>,
    pub elements: BTreeMap<Id, Element>,
    pub load_cases: BTreeMap<String, LoadCase>,
    pub member_loads: BTreeMap<Id, MemberLoad>,
    /// Concentrated loads at joints. Older files have none.
    #[serde(default)]
    pub nodal_loads: BTreeMap<Id, NodalLoad>,
    /// Structural grid (axes). Older files have none.
    #[serde(default)]
    pub grids: BTreeMap<Id, GridLine>,
    /// Member types. Older files have none (their members are untyped).
    #[serde(default)]
    pub member_types: BTreeMap<Id, MemberType>,
    /// Load combination settings (RFC 0007). Older files have the defaults.
    #[serde(default)]
    pub combination_settings: CombinationSettings,
}

/// Direction of a grid line: `X` lines are parallel to the global Y axis and sit at an X
/// coordinate (usually named 1, 2, 3…); `Y` lines are parallel to X and sit at a Y coordinate
/// (usually named A, B, C…).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum GridDirection {
    X,
    Y,
}

/// One axis of the structural grid, infinite in plan and through every level.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GridLine {
    pub id: Id,
    pub name: String,
    pub direction: GridDirection,
    /// Coordinate across the line (m): X for `X` lines, Y for `Y` lines.
    pub offset: f64,
}

/// A member type: what members of one kind share (material and section), edited in one place.
/// Members point at their type (`Element::member_type`) and keep a copy of its material and
/// section, so that analysis and design read a member alone; commands keep the copies in step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemberType {
    pub id: Id,
    /// Unique among types: "W250x25.3 A572-50", "V 20x50".
    pub name: String,
    pub kind: MemberKind,
    pub material: MaterialRef,
    pub section: SectionRef,
}

/// Anything versionable in the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "entity", rename_all = "snake_case")]
pub enum Entity {
    Level(Level),
    Element(Element),
    LoadCase(LoadCase),
    MemberLoad(MemberLoad),
    NodalLoad(NodalLoad),
    Grid(GridLine),
    MemberType(MemberType),
    /// The project's load combination settings (a singleton: only updated).
    CombinationSettings(CombinationSettings),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "entity", content = "key", rename_all = "snake_case")]
pub enum EntityKey {
    Level(Id),
    Element(Id),
    LoadCase(String),
    MemberLoad(Id),
    NodalLoad(Id),
    Grid(Id),
    MemberType(Id),
    CombinationSettings,
}

impl fmt::Display for EntityKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EntityKey::Level(id) => write!(f, "level:{}", id.short()),
            EntityKey::Element(id) => write!(f, "element:{}", id.short()),
            EntityKey::LoadCase(c) => write!(f, "load_case:{c}"),
            EntityKey::MemberLoad(id) => write!(f, "member_load:{}", id.short()),
            EntityKey::NodalLoad(id) => write!(f, "nodal_load:{}", id.short()),
            EntityKey::Grid(id) => write!(f, "grid:{}", id.short()),
            EntityKey::MemberType(id) => write!(f, "member_type:{}", id.short()),
            EntityKey::CombinationSettings => write!(f, "combination_settings"),
        }
    }
}

impl Entity {
    pub fn key(&self) -> EntityKey {
        match self {
            Entity::Level(l) => EntityKey::Level(l.id),
            Entity::Element(e) => EntityKey::Element(e.id),
            Entity::LoadCase(c) => EntityKey::LoadCase(c.id.clone()),
            Entity::MemberLoad(l) => EntityKey::MemberLoad(l.id),
            Entity::NodalLoad(l) => EntityKey::NodalLoad(l.id),
            Entity::Grid(g) => EntityKey::Grid(g.id),
            Entity::MemberType(t) => EntityKey::MemberType(t.id),
            Entity::CombinationSettings(_) => EntityKey::CombinationSettings,
        }
    }
}

/// Atomic, reversible mutation. `before` acts as a precondition
/// (compare-and-swap): if the current state differs, the operation is refused.
// Ops live in short-lived batches and in the journal; boxing the entities would change every
// constructor for little gain.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    Insert { after: Entity },
    Update { before: Entity, after: Entity },
    Delete { before: Entity },
}

impl Op {
    pub fn inverse(&self) -> Op {
        match self {
            Op::Insert { after } => Op::Delete {
                before: after.clone(),
            },
            Op::Update { before, after } => Op::Update {
                before: after.clone(),
                after: before.clone(),
            },
            Op::Delete { before } => Op::Insert {
                after: before.clone(),
            },
        }
    }

    pub fn key(&self) -> EntityKey {
        match self {
            Op::Insert { after } | Op::Update { after, .. } => after.key(),
            Op::Delete { before } => before.key(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Warning,
    Error,
}

/// Consistency problem. `code` is an i18n key ("issue.zero_length").
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Issue {
    pub severity: Severity,
    pub code: String,
    pub entity: Option<Id>,
    pub args: BTreeMap<String, String>,
}

impl Issue {
    fn new(severity: Severity, code: &str, entity: Option<Id>, args: &[(&str, String)]) -> Self {
        Issue {
            severity,
            code: code.to_string(),
            entity,
            args: args
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        }
    }
}

impl Model {
    pub fn new(name: impl Into<String>, locale: impl Into<String>) -> Self {
        let mut load_cases = BTreeMap::new();
        for (id, nature, desc) in [
            ("G", LoadNature::Permanent, "Permanent (incl. self-weight)"),
            ("Q", LoadNature::Variable, "Live load"),
        ] {
            load_cases.insert(id.to_string(), LoadCase::new(id, nature, desc));
        }
        Model {
            info: ProjectInfo {
                name: name.into(),
                locale: locale.into(),
                workspace: default_workspace(),
            },
            revision: 0,
            levels: BTreeMap::new(),
            elements: BTreeMap::new(),
            load_cases,
            member_loads: BTreeMap::new(),
            nodal_loads: BTreeMap::new(),
            grids: BTreeMap::new(),
            member_types: BTreeMap::new(),
            combination_settings: CombinationSettings::default(),
        }
    }

    pub fn get(&self, key: &EntityKey) -> Option<Entity> {
        match key {
            EntityKey::Level(id) => self.levels.get(id).cloned().map(Entity::Level),
            EntityKey::Element(id) => self.elements.get(id).cloned().map(Entity::Element),
            EntityKey::LoadCase(c) => self.load_cases.get(c).cloned().map(Entity::LoadCase),
            EntityKey::MemberLoad(id) => self.member_loads.get(id).cloned().map(Entity::MemberLoad),
            EntityKey::NodalLoad(id) => self.nodal_loads.get(id).cloned().map(Entity::NodalLoad),
            EntityKey::Grid(id) => self.grids.get(id).cloned().map(Entity::Grid),
            EntityKey::MemberType(id) => self.member_types.get(id).cloned().map(Entity::MemberType),
            EntityKey::CombinationSettings => {
                Some(Entity::CombinationSettings(self.combination_settings))
            }
        }
    }

    fn put(&mut self, e: Entity) {
        match e {
            Entity::Level(l) => {
                self.levels.insert(l.id, l);
            }
            Entity::Element(x) => {
                self.elements.insert(x.id, x);
            }
            Entity::LoadCase(c) => {
                self.load_cases.insert(c.id.clone(), c);
            }
            Entity::MemberLoad(l) => {
                self.member_loads.insert(l.id, l);
            }
            Entity::NodalLoad(l) => {
                self.nodal_loads.insert(l.id, l);
            }
            Entity::Grid(g) => {
                self.grids.insert(g.id, g);
            }
            Entity::MemberType(t) => {
                self.member_types.insert(t.id, t);
            }
            Entity::CombinationSettings(c) => self.combination_settings = c,
        }
    }

    fn remove(&mut self, key: &EntityKey) {
        match key {
            EntityKey::Level(id) => {
                self.levels.remove(id);
            }
            EntityKey::Element(id) => {
                self.elements.remove(id);
            }
            EntityKey::LoadCase(c) => {
                self.load_cases.remove(c);
            }
            EntityKey::MemberLoad(id) => {
                self.member_loads.remove(id);
            }
            EntityKey::NodalLoad(id) => {
                self.nodal_loads.remove(id);
            }
            EntityKey::Grid(id) => {
                self.grids.remove(id);
            }
            EntityKey::MemberType(id) => {
                self.member_types.remove(id);
            }
            // a singleton: deleting it restores the defaults
            EntityKey::CombinationSettings => {
                self.combination_settings = CombinationSettings::default();
            }
        }
    }

    /// Applies one operation, checking preconditions. Does not change `revision`.
    pub fn apply_op(&mut self, op: &Op) -> Result<(), BimError> {
        let key = op.key();
        let current = self.get(&key);
        match op {
            Op::Insert { after } => {
                if current.is_some() {
                    return Err(BimError::AlreadyExists(key));
                }
                self.put(after.clone());
            }
            Op::Update { before, after } => {
                match current {
                    None => return Err(BimError::NotFound(key)),
                    Some(c) if &c != before || before.key() != after.key() => {
                        return Err(BimError::Conflict(key));
                    }
                    _ => {}
                }
                self.put(after.clone());
            }
            Op::Delete { before } => {
                match current {
                    None => return Err(BimError::NotFound(key)),
                    Some(c) if &c != before => return Err(BimError::Conflict(key)),
                    _ => {}
                }
                self.remove(&key);
            }
        }
        Ok(())
    }

    /// Applies a batch atomically (all or nothing) and increments the revision.
    pub fn apply_all(&mut self, ops: &[Op]) -> Result<(), BimError> {
        for (i, op) in ops.iter().enumerate() {
            if let Err(e) = self.apply_op(op) {
                for done in ops[..i].iter().rev() {
                    self.apply_op(&done.inverse())
                        .expect("rollback of just-applied op must succeed");
                }
                return Err(e);
            }
        }
        self.revision += 1;
        Ok(())
    }

    /// Resolves a textual element reference: full UUID, unique UUID prefix
    /// or exact mark/name ("B101"). Used by CLI and MCP (agents make fewer mistakes with names).
    pub fn resolve(&self, r: &str) -> Result<Id, BimError> {
        let r = r.trim();
        if let Ok(id) = r.parse::<Id>()
            && self.elements.contains_key(&id)
        {
            return Ok(id);
        }
        let by_name: Vec<Id> = self
            .elements
            .values()
            .filter(|e| e.name.as_deref() == Some(r))
            .map(|e| e.id)
            .collect();
        if by_name.len() == 1 {
            return Ok(by_name[0]);
        }
        if by_name.len() > 1 {
            return Err(BimError::AmbiguousRef(r.to_string()));
        }
        let needle = r.to_ascii_lowercase().replace('-', "");
        if needle.len() >= 4 {
            let hits: Vec<Id> = self
                .elements
                .keys()
                .filter(|id| id.0.simple().to_string().starts_with(&needle))
                .copied()
                .collect();
            match hits.len() {
                1 => return Ok(hits[0]),
                n if n > 1 => return Err(BimError::AmbiguousRef(r.to_string())),
                _ => {}
            }
        }
        Err(BimError::UnknownRef(r.to_string()))
    }

    /// Resolves a grid line by UUID, UUID prefix or name ("A", "3").
    pub fn resolve_grid(&self, r: &str) -> Result<Id, BimError> {
        if let Ok(id) = r.parse::<Id>()
            && self.grids.contains_key(&id)
        {
            return Ok(id);
        }
        self.grids
            .values()
            .find(|g| g.name == r || g.id.short() == r)
            .map(|g| g.id)
            .ok_or_else(|| BimError::UnknownRef(r.to_string()))
    }

    /// Grid lines of one direction sorted by offset.
    pub fn grid_lines(&self, dir: GridDirection) -> Vec<&GridLine> {
        let mut v: Vec<_> = self.grids.values().filter(|g| g.direction == dir).collect();
        v.sort_by(|a, b| a.offset.total_cmp(&b.offset));
        v
    }

    pub fn resolve_level(&self, r: &str) -> Result<Id, BimError> {
        if let Ok(id) = r.parse::<Id>()
            && self.levels.contains_key(&id)
        {
            return Ok(id);
        }
        self.levels
            .values()
            .find(|l| l.name == r || l.id.short() == r)
            .map(|l| l.id)
            .ok_or_else(|| BimError::UnknownRef(r.to_string()))
    }

    /// A member type by name, UUID or UUID prefix.
    pub fn resolve_type(&self, r: &str) -> Result<Id, BimError> {
        if let Ok(id) = r.parse::<Id>()
            && self.member_types.contains_key(&id)
        {
            return Ok(id);
        }
        self.member_types
            .values()
            .find(|t| t.name == r || t.id.short() == r)
            .map(|t| t.id)
            .ok_or_else(|| BimError::UnknownRef(r.to_string()))
    }

    /// The members of a type.
    pub fn instances_of(&self, ty: Id) -> impl Iterator<Item = &Element> {
        self.elements
            .values()
            .filter(move |e| e.member_type == Some(ty))
    }

    /// Geometric/referential consistency validation. Run before every agent commit
    /// and exposed via CLI (`validate`) and MCP (`validate_model`).
    pub fn validate(&self, tol: &Tolerance) -> Vec<Issue> {
        use Severity::*;
        let mut out = Vec::new();
        let mut names: BTreeMap<&str, usize> = BTreeMap::new();

        for e in self.elements.values() {
            if let Some(n) = e.name.as_deref() {
                *names.entry(n).or_default() += 1;
            }
            if let Some(ty) = e.member_type {
                match self.member_types.get(&ty) {
                    None => out.push(Issue::new(
                        Error,
                        "issue.dangling_ref",
                        Some(e.id),
                        &[("element", e.label()), ("target", ty.short())],
                    )),
                    Some(t)
                        if e.member_kind() != Some(t.kind)
                            || e.material != t.material
                            || e.section() != Some(&t.section) =>
                    {
                        out.push(Issue::new(
                            Warning,
                            "issue.type_mismatch",
                            Some(e.id),
                            &[("element", e.label()), ("type", t.name.clone())],
                        ))
                    }
                    Some(_) => {}
                }
            }
            if let Some(l) = e.level
                && !self.levels.contains_key(&l)
            {
                out.push(Issue::new(
                    Error,
                    "issue.missing_level",
                    Some(e.id),
                    &[("element", e.label())],
                ));
            }
            match &e.kind {
                ElementKind::Member { axis, .. } if axis.length() <= tol.length => {
                    out.push(Issue::new(
                        Error,
                        "issue.zero_length",
                        Some(e.id),
                        &[("element", e.label())],
                    ));
                }
                ElementKind::Member {
                    section: crate::SectionRef::Parametric(p),
                    ..
                } if p.validate().is_err() => {
                    out.push(Issue::new(
                        Error,
                        "issue.bad_section",
                        Some(e.id),
                        &[("element", e.label()), ("section", p.to_string())],
                    ));
                }
                ElementKind::Slab { outline, thickness }
                | ElementKind::Plate { outline, thickness } => {
                    if outline.len() < 3 || *thickness <= 0.0 {
                        out.push(Issue::new(
                            Error,
                            "issue.bad_area",
                            Some(e.id),
                            &[("element", e.label())],
                        ));
                    }
                }
                ElementKind::Connection { members, .. } => {
                    for m in members {
                        if !self.elements.contains_key(m) {
                            out.push(Issue::new(
                                Error,
                                "issue.dangling_ref",
                                Some(e.id),
                                &[("element", e.label()), ("target", m.short())],
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
        for (n, count) in names {
            if count > 1 {
                out.push(Issue::new(
                    Warning,
                    "issue.duplicate_name",
                    None,
                    &[("name", n.to_string())],
                ));
            }
        }
        let mut type_names: BTreeMap<&str, usize> = BTreeMap::new();
        for t in self.member_types.values() {
            *type_names.entry(t.name.as_str()).or_default() += 1;
        }
        for (n, count) in type_names {
            if count > 1 {
                out.push(Issue::new(
                    Warning,
                    "issue.duplicate_type",
                    None,
                    &[("name", n.to_string())],
                ));
            }
        }
        let mut grid_names: BTreeMap<&str, usize> = BTreeMap::new();
        for g in self.grids.values() {
            *grid_names.entry(g.name.as_str()).or_default() += 1;
        }
        for (n, count) in grid_names {
            if count > 1 {
                out.push(Issue::new(
                    Warning,
                    "issue.duplicate_grid",
                    None,
                    &[("name", n.to_string())],
                ));
            }
        }
        for l in self.member_loads.values() {
            if !self.elements.contains_key(&l.element) {
                out.push(Issue::new(
                    Error,
                    "issue.dangling_ref",
                    Some(l.id),
                    &[("element", l.id.short()), ("target", l.element.short())],
                ));
            }
            if !self.load_cases.contains_key(&l.case) {
                out.push(Issue::new(
                    Error,
                    "issue.unknown_case",
                    Some(l.id),
                    &[("case", l.case.clone())],
                ));
            }
        }
        let ends: Vec<crate::Point3> = self
            .elements
            .values()
            .filter_map(|e| e.axis())
            .flat_map(|a| [a.start, a.end])
            .collect();
        for l in self.nodal_loads.values() {
            if !self.load_cases.contains_key(&l.case) {
                out.push(Issue::new(
                    Error,
                    "issue.unknown_case",
                    Some(l.id),
                    &[("case", l.case.clone())],
                ));
            }
            if !ends.iter().any(|p| p.approx_eq(&l.position, tol)) {
                out.push(Issue::new(
                    Warning,
                    "issue.nodal_load_off_node",
                    Some(l.id),
                    &[("load", l.id.short())],
                ));
            }
        }
        out.sort();
        out
    }

    /// Issues of severity Error present in `after` and absent from `before`.
    pub fn new_errors(before: &[Issue], after: &[Issue]) -> Vec<Issue> {
        let old: BTreeSet<_> = before.iter().collect();
        after
            .iter()
            .filter(|i| i.severity == Severity::Error && !old.contains(i))
            .cloned()
            .collect()
    }
}
