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

/// Load case ("G", "Q", "W1"). Self-weight is added automatically to case "G".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadCase {
    pub id: String,
    pub nature: LoadNature,
    pub description: String,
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

fn is_false(b: &bool) -> bool {
    !*b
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
}
