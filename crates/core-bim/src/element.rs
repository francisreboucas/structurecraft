use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use crate::geom::{Line3, Point3};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Stable identifier of any model entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Id(pub Uuid);

impl Id {
    pub fn new() -> Self {
        Id(Uuid::new_v4())
    }
    /// Short form for UI/CLI (8 hex digits). Prefix resolution in `Model::resolve`.
    pub fn short(&self) -> String {
        self.0.simple().to_string()[..8].to_string()
    }
}

impl Default for Id {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for Id {
    type Err = uuid::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s).map(Id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialFamily {
    Steel,
    Concrete,
}

/// Material reference by grade name ("A572-50", "C30"). Properties are
/// resolved by the domain crates — the core knows nothing about design codes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialRef {
    pub family: MaterialFamily,
    pub grade: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SectionRef {
    /// Catalog shape (steel): "W250x25.3".
    Catalog { designation: String },
    /// Rectangular section (concrete), dimensions in m.
    Rectangular { b: f64, h: f64 },
    /// Steel section given by its dimensions (RFC 0003).
    Parametric(crate::ParametricSection),
}

impl fmt::Display for SectionRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SectionRef::Catalog { designation } => write!(f, "{designation}"),
            SectionRef::Rectangular { b, h } => write!(f, "{:.0}x{:.0}", b * 100.0, h * 100.0),
            SectionRef::Parametric(p) => write!(f, "{p}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemberKind {
    Beam,
    Column,
    Brace,
    /// Structural wall (RFC 0006): a vertical member whose rectangular section is the wall's
    /// thickness (`b`) by its length (`h`), turned to the wall's direction.
    Wall,
}

impl MemberKind {
    /// Columns and walls: vertical members whose lower end is their base.
    pub fn is_vertical(self) -> bool {
        matches!(self, MemberKind::Column | MemberKind::Wall)
    }
}

/// Physical categories. Closed enum on purpose: adding a category is a contract
/// change (RFC). Domain variations go in `Element::ext` or in `Connection::params`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "category", rename_all = "snake_case")]
pub enum ElementKind {
    Member {
        kind: MemberKind,
        axis: Line3,
        section: SectionRef,
        /// Rotation of the section about the member axis (degrees, counterclockwise looking
        /// from the end towards the start). At 0 the section depth points up (projection of
        /// global Z) for beams and braces, and along global Y for vertical members.
        #[serde(default, skip_serializing_if = "is_zero")]
        rotation: f64,
        /// Moment releases at the ends (hinges); rigid by default.
        #[serde(default, skip_serializing_if = "Releases::is_rigid")]
        releases: Releases,
    },
    Slab {
        outline: Vec<Point3>,
        thickness: f64,
    },
    Footing {
        position: Point3,
        b: f64,
        l: f64,
        h: f64,
    },
    /// Strip footing (RFC 0006): `axis` is the centre line of its top, `b` the width and `h`
    /// the height (m).
    StripFooting { axis: Line3, b: f64, h: f64 },
    /// Pile cap (RFC 0006): `position` is the centre of its top, B along X, L along Y (m).
    PileCap {
        position: Point3,
        b: f64,
        l: f64,
        h: f64,
    },
    /// Pile (RFC 0006): `position` is the centre of its head; it goes down `length` (m).
    Pile {
        position: Point3,
        diameter: f64,
        length: f64,
    },
    Plate {
        outline: Vec<Point3>,
        thickness: f64,
    },
    /// Parametric component (Tekla "component" style): `template` is interpreted
    /// by the domain (e.g. "steel.shear_tab"), `params` is the serialized state.
    Connection {
        template: String,
        members: Vec<Id>,
        params: BTreeMap<String, serde_json::Value>,
    },
    /// Roof (RFC 0015): a load panel, not analysed itself. `outline` is a plane polygon, not
    /// vertical; its panel loads go to the members that hold it, along `span`.
    Roof {
        outline: Vec<Point3>,
        #[serde(default, skip_serializing_if = "RoofSpan::is_two_way")]
        span: RoofSpan,
    },
}

/// How a roof takes its loads to its members (RFC 0015).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoofSpan {
    /// Every point goes to the nearest member: the 45° envelope of a bay bounded by beams,
    /// half the spacing either side of parallel purlins.
    #[default]
    TwoWay,
    /// The roofing spans along a plan direction `[dx, dy]`: a point goes along it to the
    /// member on either side, shared by the lever rule.
    OneWay([f64; 2]),
}

impl RoofSpan {
    pub fn is_two_way(&self) -> bool {
        *self == RoofSpan::TwoWay
    }
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// Moment releases at one end of a member: `major` frees the strong-axis bending moment,
/// `minor` the weak-axis one. Both together make a pinned end.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct EndRelease {
    #[serde(default)]
    pub major: bool,
    #[serde(default)]
    pub minor: bool,
}

impl EndRelease {
    pub const RIGID: EndRelease = EndRelease {
        major: false,
        minor: false,
    };
    pub const PINNED: EndRelease = EndRelease {
        major: true,
        minor: true,
    };

    pub fn is_rigid(&self) -> bool {
        !self.major && !self.minor
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct Releases {
    #[serde(default)]
    pub start: EndRelease,
    #[serde(default)]
    pub end: EndRelease,
}

impl Releases {
    pub const PINNED: Releases = Releases {
        start: EndRelease::PINNED,
        end: EndRelease::PINNED,
    };

    pub fn is_rigid(&self) -> bool {
        self.start.is_rigid() && self.end.is_rigid()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Element {
    pub id: Id,
    /// Design mark/name: "B101", "C1".
    pub name: Option<String>,
    pub level: Option<Id>,
    pub material: MaterialRef,
    pub kind: ElementKind,
    /// The member's type (`Model::member_types`); members of older files have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_type: Option<Id>,
    /// Domain extensions under namespaced keys (e.g. "concrete.reinforcement").
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ext: BTreeMap<String, serde_json::Value>,
}

impl Element {
    pub fn axis(&self) -> Option<&Line3> {
        match &self.kind {
            ElementKind::Member { axis, .. } => Some(axis),
            _ => None,
        }
    }

    pub fn section(&self) -> Option<&SectionRef> {
        match &self.kind {
            ElementKind::Member { section, .. } => Some(section),
            _ => None,
        }
    }

    pub fn member_kind(&self) -> Option<MemberKind> {
        match &self.kind {
            ElementKind::Member { kind, .. } => Some(*kind),
            _ => None,
        }
    }

    /// Section rotation about the member axis (degrees), 0 for non-members.
    pub fn rotation(&self) -> f64 {
        match &self.kind {
            ElementKind::Member { rotation, .. } => *rotation,
            _ => 0.0,
        }
    }

    /// End releases (rigid for non-members).
    pub fn releases(&self) -> Releases {
        match &self.kind {
            ElementKind::Member { releases, .. } => *releases,
            _ => Releases::default(),
        }
    }

    /// Friendly label: the mark if present, otherwise the short ID.
    pub fn label(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.id.short())
    }
}
