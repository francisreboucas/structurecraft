use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::geom::Tolerance;
use serde::{Deserialize, Serialize};

use crate::{
    BimError, CombinationSettings, Element, ElementKind, Id, ImposedDisplacement, LoadCase,
    LoadNature, MaterialRef, MemberKind, MemberLoad, NodalLoad, PanelLoad, Point3, SectionRef,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub name: String,
    /// Default project language (BCP 47), e.g. "pt-BR".
    pub locale: String,
    /// The id of the environment the project works in (RFC 0014): design codes, load
    /// combinations, units and catalogs. Empty in files written before workspaces existed,
    /// which are read in the default environment (the first of the list).
    #[serde(default)]
    pub workspace: String,
}

/// The environment a project works in, as it was admitted when the project took it (RFC 0014
/// §4): its id, version and origin, the hash of its files and the files themselves. An open
/// project uses its snapshot, not the installed copy, so moving it to another machine changes
/// nothing; updating it is an explicit, undoable change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentSnapshot {
    pub id: String,
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub based_on: Option<String>,
    /// SHA-256 of the files in name order (`Environment::hash`).
    pub hash: String,
    /// File name → text, exactly as admitted.
    pub files: BTreeMap<String, String>,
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
    /// Support movements per load case (RFC 0008). Older files have none, and models without
    /// any are written as before.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub imposed_displacements: BTreeMap<Id, ImposedDisplacement>,
    /// Loads on slabs and walls (RFC 0008). Older files have none, and models without any are
    /// written as before.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub panel_loads: BTreeMap<Id, PanelLoad>,
    /// Load combination settings (RFC 0007). Older files have the defaults.
    #[serde(default)]
    pub combination_settings: CombinationSettings,
    /// Detailing settings (RFC 0010). Older files have none (the workspace's defaults), and
    /// models that do not set them are written as before.
    #[serde(default, skip_serializing_if = "crate::DetailingSettings::is_default")]
    pub detailing: crate::DetailingSettings,
    /// The building's settings (RFC 0013), once its building has been set up. Older files
    /// have none, and models without them are written as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub building: Option<crate::BuildingSettings>,
    /// The environment the project carries (RFC 0014 §4). Files of format 14 and older have
    /// none: they take the installed environment their workspace names, and are given its
    /// snapshot when they are saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<EnvironmentSnapshot>,
    /// Reference drawings (DXF/DWG) laid under the levels' plans. Files of format 15 and
    /// older have none, and models without any are written as before.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub underlays: BTreeMap<Id, crate::Underlay>,
    /// Dimensions, texts and tags of the plans and elevations (RFC 0016). Files of format 19
    /// and older have none, and models without any are written as before.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub annotations: BTreeMap<Id, crate::Annotation>,
    /// By the id of the level or the grid line of the view. A view without an entry is at 1:50.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub view_settings: BTreeMap<Id, crate::ViewSettings>,
    /// Drawing sheets (RFC 0017). Files of format 20 and older have none, and models without
    /// any are written as before; so for the three maps below.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sheets: BTreeMap<Id, crate::Sheet>,
    /// The title blocks the project uses, by id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub title_blocks: BTreeMap<String, crate::TitleBlockFile>,
    /// Logos and other images, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub images: BTreeMap<String, crate::ImageFile>,
    /// The project's own variables, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variables: BTreeMap<String, crate::Variable>,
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
    /// A free line (any direction, or an arc): then `direction` and `offset` are not used.
    /// Files of format 16 and older have only orthogonal axes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<crate::GridShape>,
    /// The grid it belongs to, its colour, its line type and the levels it shows on.
    /// Files of format 17 and older have none (every line on every level, dash-dot).
    #[serde(default, skip_serializing_if = "crate::GridLook::is_default")]
    pub look: crate::GridLook,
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
// The settings singletons are larger than the elements; entities live in short-lived ops and
// in the journal, where boxing them would change every constructor for little gain.
#[allow(clippy::large_enum_variant)]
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
    ImposedDisplacement(ImposedDisplacement),
    PanelLoad(PanelLoad),
    /// The project's load combination settings (a singleton: only updated).
    CombinationSettings(CombinationSettings),
    /// The project's detailing settings (a singleton: only updated).
    DetailingSettings(crate::DetailingSettings),
    /// The project's name, language and workspace (a singleton: only updated).
    ProjectInfo(ProjectInfo),
    /// The building's settings (RFC 0013): inserted by *New building*, then updated.
    Building(crate::BuildingSettings),
    /// The environment the project carries (RFC 0014): inserted, then updated.
    Environment(EnvironmentSnapshot),
    /// A level's reference drawing.
    Underlay(crate::Underlay),
    /// A dimension, text or tag of a plan or an elevation (RFC 0016).
    Annotation(crate::Annotation),
    /// The scale of a plan or an elevation (RFC 0016).
    ViewSettings(crate::ViewSettings),
    /// A drawing sheet (RFC 0017).
    Sheet(crate::Sheet),
    /// A title block the project uses.
    TitleBlock(crate::TitleBlockFile),
    /// A logo or another image.
    Image(crate::ImageFile),
    /// A variable of the project's own.
    Variable(crate::Variable),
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
    ImposedDisplacement(Id),
    PanelLoad(Id),
    CombinationSettings,
    DetailingSettings,
    ProjectInfo,
    Building,
    Environment,
    Underlay(Id),
    Annotation(Id),
    /// By the id of the view's level or grid line.
    ViewSettings(Id),
    Sheet(Id),
    TitleBlock(String),
    Image(String),
    Variable(String),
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
            EntityKey::ImposedDisplacement(id) => {
                write!(f, "imposed_displacement:{}", id.short())
            }
            EntityKey::PanelLoad(id) => write!(f, "panel_load:{}", id.short()),
            EntityKey::CombinationSettings => write!(f, "combination_settings"),
            EntityKey::DetailingSettings => write!(f, "detailing_settings"),
            EntityKey::ProjectInfo => write!(f, "project_info"),
            EntityKey::Building => write!(f, "building"),
            EntityKey::Environment => write!(f, "environment"),
            EntityKey::Underlay(id) => write!(f, "underlay:{}", id.short()),
            EntityKey::Annotation(id) => write!(f, "annotation:{}", id.short()),
            EntityKey::ViewSettings(id) => write!(f, "view_settings:{}", id.short()),
            EntityKey::Sheet(id) => write!(f, "sheet:{}", id.short()),
            EntityKey::TitleBlock(id) => write!(f, "title_block:{}", id),
            EntityKey::Image(id) => write!(f, "image:{}", id),
            EntityKey::Variable(id) => write!(f, "variable:{}", id),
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
            Entity::ImposedDisplacement(d) => EntityKey::ImposedDisplacement(d.id),
            Entity::PanelLoad(l) => EntityKey::PanelLoad(l.id),
            Entity::CombinationSettings(_) => EntityKey::CombinationSettings,
            Entity::DetailingSettings(_) => EntityKey::DetailingSettings,
            Entity::ProjectInfo(_) => EntityKey::ProjectInfo,
            Entity::Building(_) => EntityKey::Building,
            Entity::Environment(_) => EntityKey::Environment,
            Entity::Underlay(u) => EntityKey::Underlay(u.id),
            Entity::Annotation(a) => EntityKey::Annotation(a.id),
            Entity::ViewSettings(s) => EntityKey::ViewSettings(s.view.id()),
            Entity::Sheet(s) => EntityKey::Sheet(s.id),
            Entity::TitleBlock(s) => EntityKey::TitleBlock(s.id.clone()),
            Entity::Image(s) => EntityKey::Image(s.name.clone()),
            Entity::Variable(s) => EntityKey::Variable(s.name.clone()),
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
                workspace: String::new(),
            },
            revision: 0,
            levels: BTreeMap::new(),
            elements: BTreeMap::new(),
            load_cases,
            member_loads: BTreeMap::new(),
            nodal_loads: BTreeMap::new(),
            grids: BTreeMap::new(),
            member_types: BTreeMap::new(),
            imposed_displacements: BTreeMap::new(),
            panel_loads: BTreeMap::new(),
            combination_settings: CombinationSettings::default(),
            detailing: crate::DetailingSettings::default(),
            building: None,
            environment: None,
            underlays: BTreeMap::new(),
            annotations: BTreeMap::new(),
            view_settings: BTreeMap::new(),
            sheets: BTreeMap::new(),
            title_blocks: BTreeMap::new(),
            images: BTreeMap::new(),
            variables: BTreeMap::new(),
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
            EntityKey::ImposedDisplacement(id) => self
                .imposed_displacements
                .get(id)
                .cloned()
                .map(Entity::ImposedDisplacement),
            EntityKey::PanelLoad(id) => self.panel_loads.get(id).cloned().map(Entity::PanelLoad),
            EntityKey::CombinationSettings => {
                Some(Entity::CombinationSettings(self.combination_settings))
            }
            EntityKey::DetailingSettings => Some(Entity::DetailingSettings(self.detailing.clone())),
            EntityKey::ProjectInfo => Some(Entity::ProjectInfo(self.info.clone())),
            EntityKey::Building => self.building.clone().map(Entity::Building),
            EntityKey::Environment => self.environment.clone().map(Entity::Environment),
            EntityKey::Underlay(id) => self.underlays.get(id).cloned().map(Entity::Underlay),
            EntityKey::Annotation(id) => self.annotations.get(id).cloned().map(Entity::Annotation),
            EntityKey::ViewSettings(id) => self
                .view_settings
                .get(id)
                .cloned()
                .map(Entity::ViewSettings),
            EntityKey::Sheet(id) => self.sheets.get(id).cloned().map(Entity::Sheet),
            EntityKey::TitleBlock(id) => self.title_blocks.get(id).cloned().map(Entity::TitleBlock),
            EntityKey::Image(id) => self.images.get(id).cloned().map(Entity::Image),
            EntityKey::Variable(id) => self.variables.get(id).cloned().map(Entity::Variable),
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
            Entity::ImposedDisplacement(d) => {
                self.imposed_displacements.insert(d.id, d);
            }
            Entity::PanelLoad(l) => {
                self.panel_loads.insert(l.id, l);
            }
            Entity::CombinationSettings(c) => self.combination_settings = c,
            Entity::DetailingSettings(d) => self.detailing = d,
            Entity::ProjectInfo(i) => self.info = i,
            Entity::Building(b) => self.building = Some(b),
            Entity::Environment(e) => self.environment = Some(e),
            Entity::Underlay(u) => {
                self.underlays.insert(u.id, u);
            }
            Entity::Annotation(a) => {
                self.annotations.insert(a.id, a);
            }
            Entity::ViewSettings(s) => {
                self.view_settings.insert(s.view.id(), s);
            }
            Entity::Sheet(s) => {
                self.sheets.insert(s.id, s);
            }
            Entity::TitleBlock(s) => {
                self.title_blocks.insert(s.id.clone(), s);
            }
            Entity::Image(s) => {
                self.images.insert(s.name.clone(), s);
            }
            Entity::Variable(s) => {
                self.variables.insert(s.name.clone(), s);
            }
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
            EntityKey::ImposedDisplacement(id) => {
                self.imposed_displacements.remove(id);
            }
            EntityKey::PanelLoad(id) => {
                self.panel_loads.remove(id);
            }
            // a singleton: deleting it restores the defaults
            EntityKey::CombinationSettings => {
                self.combination_settings = CombinationSettings::default();
            }
            EntityKey::DetailingSettings => {
                self.detailing = crate::DetailingSettings::default();
            }
            // the project always has its info: deleting it is refused before getting here
            EntityKey::ProjectInfo => {}
            EntityKey::Building => self.building = None,
            EntityKey::Environment => self.environment = None,
            EntityKey::Underlay(id) => {
                self.underlays.remove(id);
            }
            EntityKey::Annotation(id) => {
                self.annotations.remove(id);
            }
            EntityKey::ViewSettings(id) => {
                self.view_settings.remove(id);
            }
            EntityKey::Sheet(id) => {
                self.sheets.remove(id);
            }
            EntityKey::TitleBlock(id) => {
                self.title_blocks.remove(id);
            }
            EntityKey::Image(id) => {
                self.images.remove(id);
            }
            EntityKey::Variable(id) => {
                self.variables.remove(id);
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
                    Some(c) if &c != before || key == EntityKey::ProjectInfo => {
                        return Err(BimError::Conflict(key));
                    }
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

    /// A reference drawing by UUID, short id or name.
    pub fn resolve_underlay(&self, r: &str) -> Result<Id, BimError> {
        if let Ok(id) = r.parse::<Id>()
            && self.underlays.contains_key(&id)
        {
            return Ok(id);
        }
        self.underlays
            .values()
            .find(|u| u.name == r || u.id.short() == r)
            .map(|u| u.id)
            .ok_or_else(|| BimError::UnknownRef(r.to_string()))
    }

    /// Orthogonal grid lines of one direction sorted by offset (free lines are left out).
    pub fn grid_lines(&self, dir: GridDirection) -> Vec<&GridLine> {
        let mut v: Vec<_> = self
            .grids
            .values()
            .filter(|g| g.shape.is_none() && g.direction == dir)
            .collect();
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
                ElementKind::Roof { outline, .. } if RoofPlane::of(outline).is_none() => {
                    out.push(Issue::new(
                        Error,
                        "issue.bad_area",
                        Some(e.id),
                        &[("element", e.label())],
                    ));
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
        // a merge can bring a sheet whose number is taken
        let mut numbers: BTreeMap<&str, usize> = BTreeMap::new();
        for s in self.sheets.values() {
            *numbers.entry(s.number.as_str()).or_default() += 1;
        }
        for (n, _) in numbers.into_iter().filter(|(_, count)| *count > 1) {
            let args = [("name", n.to_string())];
            out.push(Issue::new(Warning, "issue.duplicate_sheet", None, &args));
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
            // positions beyond a member shortened after the load was added
            if let Some(e) = self.elements.get(&l.element)
                && let Some(axis) = e.axis()
                && let Some((a, b)) = l.span(axis.length())
                && (a < -tol.length || b > axis.length() + tol.length)
            {
                out.push(Issue::new(
                    Warning,
                    "issue.load_outside_member",
                    Some(l.id),
                    &[
                        ("load", l.id.short()),
                        ("element", e.label()),
                        ("length", format!("{:.3}", axis.length())),
                    ],
                ));
            }
        }
        // supports of the analysis: column and wall bases at the lowest of them (RFC 0004)
        let lower: Vec<crate::Point3> = self
            .elements
            .values()
            .filter(|e| e.member_kind().is_some_and(MemberKind::is_vertical))
            .filter_map(|e| e.axis().map(|a| a.lower()))
            .collect();
        let base_z = lower.iter().map(|p| p.z).fold(f64::INFINITY, f64::min);
        for d in self.imposed_displacements.values() {
            if !self.load_cases.contains_key(&d.case) {
                out.push(Issue::new(
                    Error,
                    "issue.unknown_case",
                    Some(d.id),
                    &[("case", d.case.clone())],
                ));
            }
            let at_base = lower
                .iter()
                .any(|p| p.z <= base_z + tol.length && p.approx_eq(&d.position, tol));
            if !at_base {
                out.push(Issue::new(
                    Warning,
                    "issue.imposed_off_support",
                    Some(d.id),
                    &[("load", d.id.short())],
                ));
            }
        }
        for l in self.panel_loads.values() {
            let Some(e) = self.elements.get(&l.element) else {
                out.push(Issue::new(
                    Error,
                    "issue.dangling_ref",
                    Some(l.id),
                    &[("element", l.id.short()), ("target", l.element.short())],
                ));
                continue;
            };
            if !self.load_cases.contains_key(&l.case) {
                out.push(Issue::new(
                    Error,
                    "issue.unknown_case",
                    Some(l.id),
                    &[("case", l.case.clone())],
                ));
            }
            if !l.points.iter().all(|p| on_panel(e, *p, tol)) {
                out.push(Issue::new(
                    Warning,
                    "issue.panel_load_outside",
                    Some(l.id),
                    &[("load", l.id.short()), ("element", e.label())],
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

/// Whether panel coordinates `p` lie on the panel (within the tolerance): `[x, y]` inside a
/// slab's outline in plan, `[s, z]` on a wall (`s` along its base line, `z` between its base
/// and top). Other elements have no panel.
pub fn on_panel(e: &Element, p: [f64; 2], tol: &Tolerance) -> bool {
    match &e.kind {
        ElementKind::Slab { outline, .. } | ElementKind::Roof { outline, .. } => {
            let pts: Vec<(f64, f64)> = outline.iter().map(|q| (q.x, q.y)).collect();
            in_polygon(&pts, p, tol.length)
        }
        ElementKind::Member {
            kind: MemberKind::Wall,
            axis,
            section,
            ..
        } => {
            let length = match section {
                SectionRef::Rectangular { h, .. } => *h,
                _ => 0.0,
            };
            p[0] >= -tol.length
                && p[0] <= length + tol.length
                && p[1] >= axis.lower().z - tol.length
                && p[1] <= axis.upper().z + tol.length
        }
        _ => false,
    }
}

/// The panel frame of a wall (RFC 0008): its base line in plan from `start` along the unit
/// vector `dir` (the wall's local y), its `length`, and the elevations of its `base` and `top`.
/// Panel coordinates `[s, z]` are `s` along the base line from its start and the elevation
/// `z`; the wall is analysed as a column at `s = length / 2`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WallFrame {
    pub start: [f64; 2],
    pub dir: [f64; 2],
    pub length: f64,
    pub base: f64,
    pub top: f64,
}

impl WallFrame {
    /// The frame of a wall element (a vertical member of kind wall with a rectangular section
    /// whose `h` is its length, turned by its rotation); `None` for other elements.
    pub fn of(e: &Element) -> Option<Self> {
        let ElementKind::Member {
            kind: MemberKind::Wall,
            axis,
            section: SectionRef::Rectangular { h, .. },
            rotation,
            ..
        } = &e.kind
        else {
            return None;
        };
        let (s, c) = rotation.to_radians().sin_cos();
        let dir = [-s, c];
        let base = axis.lower();
        Some(WallFrame {
            start: [base.x - dir[0] * h / 2.0, base.y - dir[1] * h / 2.0],
            dir,
            length: *h,
            base: base.z,
            top: axis.upper().z,
        })
    }

    /// The global point of panel coordinates `[s, z]` (on the wall's centre plane).
    pub fn point(&self, p: [f64; 2]) -> Point3 {
        Point3::new(
            self.start[0] + self.dir[0] * p[0],
            self.start[1] + self.dir[1] * p[0],
            p[1],
        )
    }

    /// The wall's normal, its local z: horizontal, to the left of the base line looking from
    /// its start to its end.
    pub fn normal(&self) -> [f64; 3] {
        [-self.dir[1], self.dir[0], 0.0]
    }
}

/// The outline of a panel in panel coordinates: a slab's plan polygon `[x, y]`, a wall's
/// rectangle `[s, z]` (RFC 0008); `None` for other elements.
pub fn panel_outline(e: &Element) -> Option<Vec<[f64; 2]>> {
    match &e.kind {
        ElementKind::Slab { outline, .. } | ElementKind::Roof { outline, .. } => {
            Some(outline.iter().map(|p| [p.x, p.y]).collect())
        }
        _ => WallFrame::of(e).map(|w| {
            vec![
                [0.0, w.base],
                [w.length, w.base],
                [w.length, w.top],
                [0.0, w.top],
            ]
        }),
    }
}

/// The plane of a roof (RFC 0015): `z = z0 + gx·(x − x0) + gy·(y − y0)`, with its upward unit
/// normal. Panel coordinates of a roof are plan `[x, y]`; the plane gives their elevation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoofPlane {
    pub origin: Point3,
    /// Slopes dz/dx and dz/dy.
    pub gx: f64,
    pub gy: f64,
    /// Upward unit normal.
    pub normal: [f64; 3],
}

impl RoofPlane {
    /// The plane of a polygon (Newell's normal, through its centroid); `None` when it has fewer
    /// than three points, no area in plan, or is vertical (slope 80° or more), or when a point
    /// lies off the plane by more than 1 cm.
    pub fn of(outline: &[Point3]) -> Option<RoofPlane> {
        let n = outline.len();
        if n < 3 {
            return None;
        }
        let mut nv = [0.0f64; 3];
        for i in 0..n {
            let (a, b) = (outline[i], outline[(i + 1) % n]);
            nv[0] += (a.y - b.y) * (a.z + b.z);
            nv[1] += (a.z - b.z) * (a.x + b.x);
            nv[2] += (a.x - b.x) * (a.y + b.y);
        }
        let len = (nv[0] * nv[0] + nv[1] * nv[1] + nv[2] * nv[2]).sqrt();
        if len < 1e-9 {
            return None;
        }
        let mut u = [nv[0] / len, nv[1] / len, nv[2] / len];
        if u[2] < 0.0 {
            u = [-u[0], -u[1], -u[2]];
        }
        // slope under 80°: cos 80° ≈ 0.1736
        if u[2] < 0.1736 {
            return None;
        }
        let c = outline
            .iter()
            .fold([0.0; 3], |s, p| [s[0] + p.x, s[1] + p.y, s[2] + p.z]);
        let origin = Point3::new(c[0] / n as f64, c[1] / n as f64, c[2] / n as f64);
        let plane = RoofPlane {
            origin,
            gx: -u[0] / u[2],
            gy: -u[1] / u[2],
            normal: u,
        };
        if outline
            .iter()
            .any(|p| (plane.z(p.x, p.y) - p.z).abs() > 0.01)
        {
            return None;
        }
        Some(plane)
    }

    /// Elevation of the plane at plan point (x, y).
    pub fn z(&self, x: f64, y: f64) -> f64 {
        self.origin.z + self.gx * (x - self.origin.x) + self.gy * (y - self.origin.y)
    }

    /// Slope from the horizontal (rad).
    pub fn slope(&self) -> f64 {
        self.normal[2].clamp(-1.0, 1.0).acos()
    }

    /// Surface area per unit plan area (1 / cos slope).
    pub fn stretch(&self) -> f64 {
        1.0 / self.normal[2]
    }

    /// Signed distance of a point from the plane, along the normal (positive above).
    pub fn distance(&self, p: Point3) -> f64 {
        (p.z - self.z(p.x, p.y)) * self.normal[2]
    }
}

/// Point in a plan polygon, its edges included (within `tol`).
fn in_polygon(poly: &[(f64, f64)], p: [f64; 2], tol: f64) -> bool {
    let (x, y) = (p[0], p[1]);
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        // on the edge
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 {
            (((x - a.0) * dx + (y - a.1) * dy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
        if ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() <= tol {
            return true;
        }
        if (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) * dx / dy {
            inside = !inside;
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ImposedDisplacement, Line3, LoadDirection, MaterialFamily, MemberLoadKind, PanelLoad,
        PanelLoadDirection, PanelLoadKind, Point3,
    };

    fn member(kind: MemberKind, a: Point3, b: Point3, section: SectionRef) -> Element {
        Element {
            id: Id::new(),
            name: None,
            level: None,
            material: MaterialRef {
                family: MaterialFamily::Concrete,
                grade: "C30".into(),
            },
            kind: ElementKind::Member {
                kind,
                axis: Line3::new(a, b),
                section,
                rotation: 0.0,
                releases: Default::default(),
            },
            member_type: None,
            ext: Default::default(),
        }
    }

    fn codes(m: &Model) -> Vec<String> {
        m.validate(&Tolerance::default())
            .into_iter()
            .map(|i| i.code)
            .collect()
    }

    /// RFC 0008 warnings: a load beyond a shortened member, a settlement away from the column
    /// bases and a panel load outside its slab or wall.
    #[test]
    fn general_load_warnings() {
        let mut m = Model::new("t", "en-US");
        let rect = SectionRef::Rectangular { b: 0.2, h: 0.5 };
        let beam = member(
            MemberKind::Beam,
            Point3::new(0.0, 0.0, 3.0),
            Point3::new(6.0, 0.0, 3.0),
            rect.clone(),
        );
        let col = member(
            MemberKind::Column,
            Point3::new(0.0, 0.0, 3.0),
            Point3::new(0.0, 0.0, 0.0),
            rect,
        );
        // a wall 4 m long from z = 0 to 3
        let wall = member(
            MemberKind::Wall,
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(10.0, 0.0, 3.0),
            SectionRef::Rectangular { b: 0.2, h: 4.0 },
        );
        let slab = Element {
            kind: ElementKind::Slab {
                outline: [(0.0, 0.0), (6.0, 0.0), (6.0, 5.0), (0.0, 5.0)]
                    .map(|(x, y)| Point3::new(x, y, 3.0))
                    .to_vec(),
                thickness: 0.12,
            },
            ..member(
                MemberKind::Beam,
                Point3::default(),
                Point3::default(),
                SectionRef::Rectangular { b: 0.1, h: 0.1 },
            )
        };
        let mut inside = MemberLoad::uniform(beam.id, "Q", 20_000.0, LoadDirection::Gravity);
        inside.kind = MemberLoadKind::Point;
        inside.a = Some(6.0);
        let mut beyond = inside.clone();
        beyond.id = Id::new();
        beyond.a = Some(6.5);
        let panel = |element: Id, points: Vec<[f64; 2]>| PanelLoad {
            id: Id::new(),
            element,
            case: "Q".into(),
            kind: PanelLoadKind::Point,
            direction: PanelLoadDirection::Normal,
            q: 1000.0,
            q2: None,
            points,
            gamma: None,
            z0: None,
            dt: 0.0,
            dt_t: 0.0,
            projected: false,
        };
        let settle = |p: Point3| ImposedDisplacement {
            id: Id::new(),
            position: p,
            case: "G".into(),
            translation: [0.0, 0.0, -0.01],
            rotation: [0.0; 3],
        };
        let ok = [
            panel(slab.id, vec![[6.0, 2.5]]),
            panel(slab.id, vec![[3.0, 2.5]]),
            panel(wall.id, vec![[4.0, 3.0]]),
        ];
        let (base, beam_id) = (settle(Point3::new(0.0, 0.0, 0.0)), beam.id);
        for e in [beam, col, wall.clone(), slab.clone()] {
            m.elements.insert(e.id, e);
        }
        m.member_loads.insert(inside.id, inside);
        for p in ok {
            m.panel_loads.insert(p.id, p);
        }
        m.imposed_displacements.insert(base.id, base);
        assert!(codes(&m).is_empty(), "{:?}", codes(&m));

        m.member_loads.insert(beyond.id, beyond);
        let top = settle(Point3::new(0.0, 0.0, 3.0));
        m.imposed_displacements.insert(top.id, top);
        for p in [
            panel(slab.id, vec![[7.0, 2.5]]),
            panel(wall.id, vec![[4.5, 1.0]]),
        ] {
            m.panel_loads.insert(p.id, p);
        }
        let mut lost = panel(beam_id, vec![]);
        lost.element = Id::new();
        m.panel_loads.insert(lost.id, lost);
        let c = codes(&m);
        let n = |code: &str| c.iter().filter(|x| *x == code).count();
        assert_eq!(n("issue.load_outside_member"), 1, "{c:?}");
        assert_eq!(n("issue.imposed_off_support"), 1, "{c:?}");
        assert_eq!(n("issue.panel_load_outside"), 2, "{c:?}");
        assert_eq!(n("issue.dangling_ref"), 1, "{c:?}");
    }
}
