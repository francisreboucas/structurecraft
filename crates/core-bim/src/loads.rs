use serde::{Deserialize, Serialize};

use crate::{Id, Point3};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LoadNature {
    Permanent,
    Variable,
    Wind,
    Accidental,
}

impl LoadNature {
    pub fn id(self) -> &'static str {
        match self {
            LoadNature::Permanent => "permanent",
            LoadNature::Variable => "variable",
            LoadNature::Wind => "wind",
            LoadNature::Accidental => "accidental",
        }
    }
}

/// Row of the ABNT NBR 8681 tables a load case belongs to (RFC 0007). The categories are
/// NBR 8681 terms; the other regions' rule sets ignore them.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LoadCategory {
    /// Self-weight of steel structures (Table 1).
    SelfWeightSteel,
    /// Self-weight of precast structures (Table 1).
    SelfWeightPrecast,
    /// Self-weight of cast-in-place structures (Table 1).
    SelfWeightCast,
    /// Industrialized construction elements: precast walls and façades, drywall (Table 1).
    Industrialized,
    /// Industrialized elements with in-situ additions (Table 1).
    IndustrializedInSitu,
    /// Masonry and finishes, screeds, equipment (Table 1).
    General,
    /// Indirect actions: support settlements, shrinkage (Table 3).
    Indirect,
    /// Residential buildings, restricted access (Table 6).
    Residential,
    /// Offices, shops, public access (Table 6).
    Commercial,
    /// Libraries, archives, warehouses, workshops, garages (Table 6).
    Storage,
    /// Temperature variations (Tables 4 and 6).
    Temperature,
    /// Truncated actions, limited by a physical device: water held by an overflow, ponding
    /// held by the parapet scuppers (Table 4).
    Truncated,
    /// Construction loads.
    Construction,
    /// Moving loads on footbridges (Table 6).
    Footbridge,
    /// Moving loads on road bridges (Table 6).
    RoadBridge,
    /// Moving loads on railway bridges (Table 6).
    RailBridge,
    /// Moving loads on specialized railway bridges (Table 6).
    RailBridgeSpecialized,
    /// Crane runway beams (Table 6).
    CraneRunway,
}

impl LoadCategory {
    pub const ALL: [LoadCategory; 18] = [
        LoadCategory::SelfWeightSteel,
        LoadCategory::SelfWeightPrecast,
        LoadCategory::SelfWeightCast,
        LoadCategory::Industrialized,
        LoadCategory::IndustrializedInSitu,
        LoadCategory::General,
        LoadCategory::Indirect,
        LoadCategory::Residential,
        LoadCategory::Commercial,
        LoadCategory::Storage,
        LoadCategory::Temperature,
        LoadCategory::Truncated,
        LoadCategory::Construction,
        LoadCategory::Footbridge,
        LoadCategory::RoadBridge,
        LoadCategory::RailBridge,
        LoadCategory::RailBridgeSpecialized,
        LoadCategory::CraneRunway,
    ];

    /// The snake_case id used in files, commands and the CLI.
    pub fn id(self) -> &'static str {
        match self {
            LoadCategory::SelfWeightSteel => "self_weight_steel",
            LoadCategory::SelfWeightPrecast => "self_weight_precast",
            LoadCategory::SelfWeightCast => "self_weight_cast",
            LoadCategory::Industrialized => "industrialized",
            LoadCategory::IndustrializedInSitu => "industrialized_in_situ",
            LoadCategory::General => "general",
            LoadCategory::Indirect => "indirect",
            LoadCategory::Residential => "residential",
            LoadCategory::Commercial => "commercial",
            LoadCategory::Storage => "storage",
            LoadCategory::Temperature => "temperature",
            LoadCategory::Truncated => "truncated",
            LoadCategory::Construction => "construction",
            LoadCategory::Footbridge => "footbridge",
            LoadCategory::RoadBridge => "road_bridge",
            LoadCategory::RailBridge => "rail_bridge",
            LoadCategory::RailBridgeSpecialized => "rail_bridge_specialized",
            LoadCategory::CraneRunway => "crane_runway",
        }
    }

    /// The nature of the load cases this category belongs to (permanent or variable).
    pub fn nature(self) -> LoadNature {
        match self {
            LoadCategory::SelfWeightSteel
            | LoadCategory::SelfWeightPrecast
            | LoadCategory::SelfWeightCast
            | LoadCategory::Industrialized
            | LoadCategory::IndustrializedInSitu
            | LoadCategory::General
            | LoadCategory::Indirect => LoadNature::Permanent,
            LoadCategory::Residential
            | LoadCategory::Commercial
            | LoadCategory::Storage
            | LoadCategory::Temperature
            | LoadCategory::Truncated
            | LoadCategory::Construction
            | LoadCategory::Footbridge
            | LoadCategory::RoadBridge
            | LoadCategory::RailBridge
            | LoadCategory::RailBridgeSpecialized
            | LoadCategory::CraneRunway => LoadNature::Variable,
        }
    }

    /// The categories of load cases of `nature` (none for wind and accidental cases).
    pub fn of(nature: LoadNature) -> impl Iterator<Item = LoadCategory> {
        Self::ALL.into_iter().filter(move |c| c.nature() == nature)
    }
}

impl std::fmt::Display for LoadCategory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.id())
    }
}

impl std::str::FromStr for LoadCategory {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let key = s.trim().to_ascii_lowercase().replace('-', "_");
        Self::ALL
            .into_iter()
            .find(|c| c.id() == key)
            .ok_or_else(|| {
                format!(
                    "unknown load category '{s}' (one of: {})",
                    Self::ALL.map(LoadCategory::id).join(", ")
                )
            })
    }
}

/// Load case ("G", "Q", "W1"). Self-weight is added automatically to case "G".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadCase {
    pub id: String,
    pub nature: LoadNature,
    pub description: String,
    /// Row of the NBR 8681 tables (RFC 0007). None: the MVP factors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<LoadCategory>,
    /// Per-case override of the unfavourable γ (normal combinations).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamma: Option<f64>,
    /// Per-case override of the favourable γ (permanent actions).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamma_fav: Option<f64>,
    /// Per-case overrides of the combination factors ψ0, ψ1 and ψ2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub psi0: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub psi1: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub psi2: Option<f64>,
    /// A variable action that can reverse the effect of the permanent ones (earth or liquid
    /// pressure): it gets favourable twins like wind.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reverses_permanent: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl LoadCase {
    /// A case without category or overrides.
    pub fn new(id: impl Into<String>, nature: LoadNature, description: impl Into<String>) -> Self {
        LoadCase {
            id: id.into(),
            nature,
            description: description.into(),
            category: None,
            gamma: None,
            gamma_fav: None,
            psi0: None,
            psi1: None,
            psi2: None,
            reverses_permanent: false,
        }
    }

    /// Checks the category against the nature and the ranges of the overrides (RFC 0007):
    /// γ ≥ 0, ψ in [0, 1], `reverses_permanent` only on variable cases.
    pub fn validate(&self) -> Result<(), String> {
        let id = &self.id;
        if let Some(c) = self.category
            && c.nature() != self.nature
        {
            let fits: Vec<&str> = LoadCategory::of(self.nature)
                .map(LoadCategory::id)
                .collect();
            return Err(if fits.is_empty() {
                format!(
                    "load case '{id}': {} load cases take no category (got '{c}')",
                    self.nature.id()
                )
            } else {
                format!(
                    "load case '{id}': category '{c}' is for {} load cases, not {} ones \
                     (use one of: {})",
                    c.nature().id(),
                    self.nature.id(),
                    fits.join(", ")
                )
            });
        }
        for (name, v) in [("gamma", self.gamma), ("gamma_fav", self.gamma_fav)] {
            if let Some(v) = v
                && !(v.is_finite() && v >= 0.0)
            {
                return Err(format!(
                    "load case '{id}': {name} must be a number ≥ 0, got {v}"
                ));
            }
        }
        for (name, v) in [
            ("psi0", self.psi0),
            ("psi1", self.psi1),
            ("psi2", self.psi2),
        ] {
            if let Some(v) = v
                && !(0.0..=1.0).contains(&v)
            {
                return Err(format!(
                    "load case '{id}': {name} must be between 0 and 1, got {v}"
                ));
            }
        }
        if self.reverses_permanent && self.nature != LoadNature::Variable {
            return Err(format!(
                "load case '{id}': reverses_permanent applies only to variable load cases, \
                 not {} ones",
                self.nature.id()
            ));
        }
        Ok(())
    }
}

/// Approach for the partial factors γ of NBR 8681 (RFC 0007).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Approach {
    /// Actions considered separately: γ per category (Tables 1 and 4).
    Separated,
    /// Grouped actions: one γ per structure type (Tables 2 and 5).
    #[default]
    Grouped,
}

/// Structure type of the grouped approach of NBR 8681 (Tables 2 and 5).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum StructureType {
    /// Large bridges: self-weight above 75 % of all actions.
    LargeBridge,
    /// Type 1 buildings (variable loads above 5 kN/m²) and bridges in general.
    Type1,
    /// Type 2 buildings (variable loads not above 5 kN/m²).
    #[default]
    Type2,
}

/// When ultimate combinations get a twin with the permanent actions favourable.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum TwinRule {
    /// Only when a reversing action leads (wind, or a case marked `reverses_permanent`).
    #[default]
    Auto,
    /// For every leading variable action.
    All,
}

/// ψ2 of the exceptional combinations (NBR 8681 Table 6, notes).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ExceptionalPsi2 {
    /// The table values.
    #[default]
    Table,
    /// Led by an earthquake: ψ2 = 0.
    Earthquake,
    /// Led by fire: 0.7·ψ2.
    Fire,
}

/// Project settings of the NBR 8681 combinations (RFC 0007). The defaults give the MVP
/// combinations (grouped actions, type 2 building).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(default)]
pub struct Nbr8681Settings {
    pub approach: Approach,
    pub structure: StructureType,
    pub favourable_twins: TwinRule,
    /// Special (ELU-ESP) combinations even without a `construction` case.
    pub special: bool,
    pub exceptional_psi2: ExceptionalPsi2,
}

/// Load combination settings of the project, per rule set (RFC 0007).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct CombinationSettings {
    #[serde(default)]
    pub nbr8681: Nbr8681Settings,
}

/// Direction of a member load (RFC 0008): the direction of a force, or the axis of a moment
/// (right-hand rule). `gravity` is global −Z with the value positive downward; `x`, `y`, `z`
/// are the global axes; the local ones are the analysis's member axes: x from the i end to the
/// j end, y the section's depth direction (the projection of global Z for beams and braces,
/// global Y for columns and walls, turned by the section rotation), z = x × y.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LoadDirection {
    #[default]
    Gravity,
    X,
    Y,
    Z,
    LocalX,
    LocalY,
    LocalZ,
}

impl LoadDirection {
    pub const ALL: [LoadDirection; 7] = [
        LoadDirection::Gravity,
        LoadDirection::X,
        LoadDirection::Y,
        LoadDirection::Z,
        LoadDirection::LocalX,
        LoadDirection::LocalY,
        LoadDirection::LocalZ,
    ];

    /// Along one of the member's local axes.
    pub fn is_local(self) -> bool {
        matches!(
            self,
            LoadDirection::LocalX | LoadDirection::LocalY | LoadDirection::LocalZ
        )
    }

    /// Unit vector in global coordinates; `axes` are the member's local axes (rows x, y, z in
    /// global coordinates), used by the local directions. Gravity is −Z.
    pub fn unit(self, axes: &[[f64; 3]; 3]) -> [f64; 3] {
        match self {
            LoadDirection::Gravity => [0.0, 0.0, -1.0],
            LoadDirection::X => [1.0, 0.0, 0.0],
            LoadDirection::Y => [0.0, 1.0, 0.0],
            LoadDirection::Z => [0.0, 0.0, 1.0],
            LoadDirection::LocalX => axes[0],
            LoadDirection::LocalY => axes[1],
            LoadDirection::LocalZ => axes[2],
        }
    }

    /// Global load vector for an intensity `q` in a global direction; `None` for the local
    /// directions, which need the member's axes ([`LoadDirection::unit`]).
    pub fn vector(self, q: f64) -> Option<[f64; 3]> {
        if self.is_local() {
            return None;
        }
        let u = self.unit(&[[0.0; 3]; 3]);
        Some([u[0] * q, u[1] * q, u[2] * q])
    }

    /// The JSON name ("gravity", "local_z").
    pub fn name(self) -> &'static str {
        match self {
            LoadDirection::Gravity => "gravity",
            LoadDirection::X => "x",
            LoadDirection::Y => "y",
            LoadDirection::Z => "z",
            LoadDirection::LocalX => "local_x",
            LoadDirection::LocalY => "local_y",
            LoadDirection::LocalZ => "local_z",
        }
    }
}

/// What a member load is (RFC 0008).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum MemberLoadKind {
    /// `q` (N/m) over the whole member.
    #[default]
    Uniform,
    /// A force `q` (N) at distance `a`.
    Point,
    /// A moment `q` (N·m) at distance `a`; `direction` is its axis.
    Moment,
    /// Linear from `q` (N/m) at `a` (default 0) to `q2` (default `q`) at `b` (default the
    /// length): partial, triangular and trapezoidal loads.
    Trapezoidal,
    /// Temperature change `dt` and gradients `dt_y`, `dt_z` (K).
    Temperature,
}

impl MemberLoadKind {
    pub const ALL: [MemberLoadKind; 5] = [
        MemberLoadKind::Uniform,
        MemberLoadKind::Point,
        MemberLoadKind::Moment,
        MemberLoadKind::Trapezoidal,
        MemberLoadKind::Temperature,
    ];

    pub fn name(self) -> &'static str {
        match self {
            MemberLoadKind::Uniform => "uniform",
            MemberLoadKind::Point => "point",
            MemberLoadKind::Moment => "moment",
            MemberLoadKind::Trapezoidal => "trapezoidal",
            MemberLoadKind::Temperature => "temperature",
        }
    }

    /// Distributed over a length (N/m).
    pub fn is_distributed(self) -> bool {
        matches!(self, MemberLoadKind::Uniform | MemberLoadKind::Trapezoidal)
    }
}

/// A load on a member (RFC 0008). Without the optional fields it is a uniform line load over
/// the whole member. Positions `a` and `b` are metres along the member from its **i end** (the
/// axis start for beams and braces, the lower end for columns and walls). Values are signed: a
/// negative value acts against the direction named.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemberLoad {
    pub id: Id,
    pub element: Id,
    pub case: String,
    /// N/m (uniform, trapezoidal at `a`), N (point) or N·m (moment); unused by temperature.
    #[serde(default)]
    pub q: f64,
    #[serde(default, skip_serializing_if = "is_gravity")]
    pub direction: LoadDirection,
    #[serde(default, skip_serializing_if = "is_uniform")]
    pub kind: MemberLoadKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<f64>,
    /// Trapezoidal: the value at `b` (default `q`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q2: Option<f64>,
    /// A global distributed load given per unit length of the member's projection on the plane
    /// normal to the load (per horizontal length for gravity).
    #[serde(default, skip_serializing_if = "is_false")]
    pub projected: bool,
    /// Temperature: uniform change (K), positive warming.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dt: f64,
    /// Temperature: T(+y face) − T(−y face) (K).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dt_y: f64,
    /// Temperature: T(+z face) − T(−z face) (K).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dt_z: f64,
}

impl MemberLoad {
    /// A uniform load over the whole member (today's member load).
    pub fn uniform(element: Id, case: &str, q: f64, direction: LoadDirection) -> Self {
        MemberLoad {
            id: Id::new(),
            element,
            case: case.to_string(),
            q,
            direction,
            kind: MemberLoadKind::Uniform,
            a: None,
            b: None,
            q2: None,
            projected: false,
            dt: 0.0,
            dt_y: 0.0,
            dt_z: 0.0,
        }
    }

    /// The interval of the member it acts on, `[a, b]` for distributed loads and `[a, a]` for
    /// concentrated ones, given the member's length; `None` for temperature.
    pub fn span(&self, length: f64) -> Option<(f64, f64)> {
        match self.kind {
            MemberLoadKind::Uniform => Some((0.0, length)),
            MemberLoadKind::Point | MemberLoadKind::Moment => {
                let a = self.a.unwrap_or(0.0);
                Some((a, a))
            }
            MemberLoadKind::Trapezoidal => Some((self.a.unwrap_or(0.0), self.b.unwrap_or(length))),
            MemberLoadKind::Temperature => None,
        }
    }

    /// The values at both ends of [`MemberLoad::span`] (equal but for trapezoidal loads).
    pub fn values(&self) -> (f64, f64) {
        match self.kind {
            MemberLoadKind::Trapezoidal => (self.q, self.q2.unwrap_or(self.q)),
            _ => (self.q, self.q),
        }
    }
}

fn is_gravity(d: &LoadDirection) -> bool {
    *d == LoadDirection::Gravity
}

fn is_uniform(k: &MemberLoadKind) -> bool {
    *k == MemberLoadKind::Uniform
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// Concentrated load at a point of the structure (a member end or joint): global force (N)
/// and moment (N·m) components.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodalLoad {
    pub id: Id,
    pub position: Point3,
    pub case: String,
    pub force: [f64; 3],
    #[serde(default)]
    pub moment: [f64; 3],
}

/// A support movement (RFC 0008): three global translations (m) and three rotations (rad) of a
/// column base in a load case. Each non-zero component acts on one degree of freedom of the
/// base.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImposedDisplacement {
    pub id: Id,
    pub position: Point3,
    pub case: String,
    #[serde(default)]
    pub translation: [f64; 3],
    #[serde(default)]
    pub rotation: [f64; 3],
}

/// What a panel load is (RFC 0008).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PanelLoadKind {
    /// A force `q` (N) at one point.
    Point,
    /// `q` (N/m) at the first point to `q2` (default `q`) at the second.
    Line,
    /// `q` (Pa) over a polygon, or over the whole panel without points.
    #[default]
    Pressure,
    /// p = `q` + `gamma`·(`z0` − z) below `z0` (Pa), over a polygon or the whole panel.
    Hydrostatic,
    /// Uniform change `dt` and gradient `dt_t` through the thickness (K).
    Temperature,
}

impl PanelLoadKind {
    pub const ALL: [PanelLoadKind; 5] = [
        PanelLoadKind::Point,
        PanelLoadKind::Line,
        PanelLoadKind::Pressure,
        PanelLoadKind::Hydrostatic,
        PanelLoadKind::Temperature,
    ];

    pub fn name(self) -> &'static str {
        match self {
            PanelLoadKind::Point => "point",
            PanelLoadKind::Line => "line",
            PanelLoadKind::Pressure => "pressure",
            PanelLoadKind::Hydrostatic => "hydrostatic",
            PanelLoadKind::Temperature => "temperature",
        }
    }
}

/// Direction of a panel load: `normal` presses on a slab's top face (downward) or acts along
/// a wall's local z; the others are global.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PanelLoadDirection {
    #[default]
    Normal,
    Gravity,
    X,
    Y,
    Z,
}

impl PanelLoadDirection {
    pub const ALL: [PanelLoadDirection; 5] = [
        PanelLoadDirection::Normal,
        PanelLoadDirection::Gravity,
        PanelLoadDirection::X,
        PanelLoadDirection::Y,
        PanelLoadDirection::Z,
    ];

    pub fn name(self) -> &'static str {
        match self {
            PanelLoadDirection::Normal => "normal",
            PanelLoadDirection::Gravity => "gravity",
            PanelLoadDirection::X => "x",
            PanelLoadDirection::Y => "y",
            PanelLoadDirection::Z => "z",
        }
    }
}

fn is_normal(d: &PanelLoadDirection) -> bool {
    *d == PanelLoadDirection::Normal
}

/// A load on a slab or a wall (RFC 0008). `points` are panel coordinates in metres: `[x, y]`
/// in plan for a slab, `[s, z]` for a wall (`s` along its base line from its start, `z` the
/// elevation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanelLoad {
    pub id: Id,
    pub element: Id,
    pub case: String,
    #[serde(default)]
    pub kind: PanelLoadKind,
    #[serde(default, skip_serializing_if = "is_normal")]
    pub direction: PanelLoadDirection,
    #[serde(default)]
    pub q: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q2: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f64; 2]>,
    /// Hydrostatic: unit weight (N/m³).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamma: Option<f64>,
    /// Hydrostatic: the level of the free surface (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z0: Option<f64>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dt: f64,
    /// Temperature gradient through the thickness (K): top minus bottom for a slab, the +z face
    /// minus the −z face for a wall.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dt_t: f64,
}

impl PanelLoad {
    /// A panel load of `kind` with its value `q`, normal to the panel, without points (the whole
    /// panel) or the other fields.
    pub fn new(element: Id, case: &str, kind: PanelLoadKind, q: f64) -> Self {
        PanelLoad {
            id: Id::new(),
            element,
            case: case.to_string(),
            kind,
            direction: PanelLoadDirection::Normal,
            q,
            q2: None,
            points: vec![],
            gamma: None,
            z0: None,
            dt: 0.0,
            dt_t: 0.0,
        }
    }

    /// The pressure (Pa) at elevation `z` of a `pressure` or `hydrostatic` load:
    /// `q` + `gamma`·(`z0` − z) at and below `z0`, 0 above it; `q` for a pressure.
    pub fn pressure_at(&self, z: f64) -> f64 {
        match (self.kind, self.z0) {
            (PanelLoadKind::Hydrostatic, Some(z0)) => {
                if z <= z0 + 1e-9 {
                    self.q + self.gamma.unwrap_or(0.0) * (z0 - z).max(0.0)
                } else {
                    0.0
                }
            }
            (PanelLoadKind::Hydrostatic, None) => 0.0,
            _ => self.q,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitState {
    /// Ultimate limit state (ELU / ULS).
    Uls,
    /// Serviceability limit state (ELS / SLS).
    Sls,
    /// Characteristic (rare) service combination: permanent actions, one variable action in full
    /// and the others with their companion factor. For soil bearing under service loads.
    Characteristic,
    /// Frequent service combination: permanent actions, one variable action with its frequent
    /// factor ψ1 and the others with ψ2 (NBR 8681 5.1.5.2). For crack widths (NBR 6118 17.3.3).
    Frequent,
}

/// Load combination: sum of factored load cases. Generated by the design codes (`design-codes`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Combination {
    pub name: String,
    pub limit_state: LimitState,
    pub factors: Vec<(String, f64)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A uniform gravity load is written exactly as before RFC 0008 (no new fields), and a
    /// record of an older file reads as a uniform load over the whole member.
    #[test]
    fn todays_member_loads_keep_their_shape() {
        let l = MemberLoad::uniform(Id::new(), "G", 5000.0, LoadDirection::Gravity);
        let v = serde_json::to_value(&l).unwrap();
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(|k| k.as_str()).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["case", "element", "id", "q"]);
        let old: MemberLoad = serde_json::from_value(serde_json::json!({
            "id": Id::new(), "element": Id::new(), "case": "W1", "q": 1500.0, "direction": "x"
        }))
        .unwrap();
        assert_eq!(old.kind, MemberLoadKind::Uniform);
        assert_eq!(old.direction, LoadDirection::X);
        assert_eq!(old.span(6.0), Some((0.0, 6.0)));
        assert_eq!(LoadDirection::Gravity.vector(2.0), Some([0.0, 0.0, -2.0]));
        assert_eq!(LoadDirection::LocalY.vector(2.0), None);
    }

    #[test]
    fn categories_have_snake_case_ids_and_a_nature() {
        for c in LoadCategory::ALL {
            assert_eq!(serde_json::to_value(c).unwrap(), c.id());
            assert_eq!(c.id().parse::<LoadCategory>().unwrap(), c);
        }
        assert_eq!(
            "Self-Weight-Cast".parse::<LoadCategory>().unwrap(),
            LoadCategory::SelfWeightCast
        );
        assert!("office".parse::<LoadCategory>().is_err());
        assert_eq!(LoadCategory::of(LoadNature::Permanent).count(), 7);
        assert_eq!(LoadCategory::of(LoadNature::Variable).count(), 11);
        assert_eq!(LoadCategory::of(LoadNature::Wind).count(), 0);
    }

    #[test]
    fn validation_of_categories_and_overrides() {
        let case = |nature, f: &dyn Fn(&mut LoadCase)| {
            let mut c = LoadCase::new("X", nature, "");
            f(&mut c);
            c.validate()
        };
        use LoadNature::*;
        assert!(
            case(Permanent, &|c| c.category =
                Some(LoadCategory::SelfWeightCast))
            .is_ok()
        );
        assert!(case(Variable, &|c| c.category = Some(LoadCategory::Residential)).is_ok());
        let e = case(Permanent, &|c| c.category = Some(LoadCategory::Residential)).unwrap_err();
        assert!(
            e.contains("'residential' is for variable load cases, not permanent"),
            "{e}"
        );
        let e = case(Wind, &|c| c.category = Some(LoadCategory::Storage)).unwrap_err();
        assert!(e.contains("wind load cases take no category"), "{e}");
        assert!(case(Accidental, &|c| c.category = Some(LoadCategory::General)).is_err());
        assert!(case(Permanent, &|c| c.gamma = Some(0.0)).is_ok());
        let e = case(Permanent, &|c| c.gamma = Some(-0.1)).unwrap_err();
        assert!(e.contains("gamma must be a number ≥ 0"), "{e}");
        assert!(case(Permanent, &|c| c.gamma_fav = Some(f64::NAN)).is_err());
        assert!(case(Variable, &|c| c.psi0 = Some(1.0)).is_ok());
        let e = case(Variable, &|c| c.psi2 = Some(1.2)).unwrap_err();
        assert!(e.contains("psi2 must be between 0 and 1"), "{e}");
        assert!(case(Variable, &|c| c.psi1 = Some(-0.01)).is_err());
        assert!(case(Variable, &|c| c.reverses_permanent = true).is_ok());
        let e = case(Wind, &|c| c.reverses_permanent = true).unwrap_err();
        assert!(
            e.contains("reverses_permanent applies only to variable"),
            "{e}"
        );
        assert!(case(Permanent, &|c| c.reverses_permanent = true).is_err());
    }

    #[test]
    fn empty_fields_are_not_written() {
        let c = LoadCase::new("Q", LoadNature::Variable, "Live load");
        assert_eq!(
            serde_json::to_value(&c).unwrap(),
            serde_json::json!({"id": "Q", "nature": "variable", "description": "Live load"})
        );
        let s: CombinationSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, CombinationSettings::default());
        let s: CombinationSettings =
            serde_json::from_str(r#"{"nbr8681": {"approach": "separated"}}"#).unwrap();
        assert_eq!(s.nbr8681.approach, Approach::Separated);
        assert_eq!(s.nbr8681.structure, StructureType::Type2);
    }
}
