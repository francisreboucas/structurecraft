use core_bim::Element;
use serde::{Deserialize, Serialize};

pub const EXT_KEY: &str = "concrete.reinforcement";

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BarSet {
    pub count: u32,
    /// Diameter (m): 0.010 = ϕ10.
    pub diameter: f64,
}

impl BarSet {
    pub fn area(&self) -> f64 {
        self.count as f64 * std::f64::consts::PI * self.diameter.powi(2) / 4.0
    }
}

/// Beam reinforcement (MVP: one bottom/top layer + stirrups).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BeamReinforcement {
    pub bottom: BarSet,
    #[serde(default)]
    pub top: Option<BarSet>,
    pub stirrup_diameter: f64,
    pub stirrup_spacing: f64,
    /// Nominal cover (m) — depends on the environmental aggressiveness class
    /// (NBR 6118 Table 7.2).
    pub cover: f64,
    /// Reinforcing steel grade ("CA-50"); the workspace's when omitted (RFC 0011).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<String>,
    /// Grade of the stirrups when it differs from the main bars' ("CA-60").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stirrup_grade: Option<String>,
}

impl BeamReinforcement {
    /// Effective depth d.
    pub fn effective_depth(&self, h: f64) -> f64 {
        h - self.cover - self.stirrup_diameter - self.bottom.diameter / 2.0
    }
}

pub fn get(e: &Element) -> Option<BeamReinforcement> {
    e.ext
        .get(EXT_KEY)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
}

pub fn to_value(r: &BeamReinforcement) -> serde_json::Value {
    serde_json::to_value(r).expect("serializable")
}

pub const COLUMN_EXT_KEY: &str = "concrete.column_reinforcement";

/// Column reinforcement (MVP: longitudinal bars lumped half on each face, plus ties).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnReinforcement {
    pub bars: BarSet,
    pub tie_diameter: f64,
    pub tie_spacing: f64,
    pub cover: f64,
    /// The ties go on through the depth of the beams framing into the column's ends (the
    /// joint); false stops them at the beams' faces and leaves the joint to the beams (#4).
    #[serde(default = "through_joint", skip_serializing_if = "is_through_joint")]
    pub ties_through_joint: bool,
    /// Reinforcing steel grade ("CA-50"); the workspace's when omitted (RFC 0011).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<String>,
    /// Grade of the ties when it differs from the main bars' ("CA-60").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tie_grade: Option<String>,
}

const fn through_joint() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if passes a reference
const fn is_through_joint(v: &bool) -> bool {
    *v
}

impl ColumnReinforcement {
    /// Distance from each face to the centroid of the bars on it.
    pub fn d_prime(&self) -> f64 {
        self.cover + self.tie_diameter + self.bars.diameter / 2.0
    }
}

pub fn column(e: &Element) -> Option<ColumnReinforcement> {
    e.ext
        .get(COLUMN_EXT_KEY)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
}

/// Longitudinal steel of a column for the checks: the provided bars when the element has them,
/// otherwise `assumed` area at `d_prime`. Returns (total area, d', provided).
pub fn column_steel(e: &Element, assumed: f64, d_prime: f64) -> (f64, f64, bool) {
    match column(e) {
        Some(c) => (c.bars.area(), c.d_prime(), true),
        None => (assumed, d_prime, false),
    }
}

/// Minimum longitudinal steel of a column with provided bars: demand the code minimum
/// (`as_min`, with its formula), capacity the provided area. `None` without provided bars.
pub fn min_steel_check(
    ctx: &design_codes::CheckContext,
    code: &str,
    clause: &str,
    as_min: f64,
    formula: &str,
) -> Option<design_codes::CheckResult> {
    let c = column(ctx.element)?;
    let provided = c.bars.area();
    Some(
        ctx.result(
            code,
            clause,
            "check.as_min_column",
            "—",
            i18n::Quantity::Area,
            as_min,
            provided,
            &[],
        )
        .with_steps(vec![
            design_codes::CheckStep::q(
                "As,min",
                "step.as_min",
                formula,
                as_min,
                i18n::Quantity::Area,
            ),
            design_codes::CheckStep::q(
                "As",
                "step.as_column",
                "provided",
                provided,
                i18n::Quantity::Area,
            ),
        ]),
    )
}
