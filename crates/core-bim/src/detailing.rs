//! The project's detailing settings (RFC 0010 §1): which bolt system its connections default
//! to, the default bolt and anchor rod, and how much of a connection the 3D view draws. Every
//! field left unset takes the workspace's default, so files written before the settings
//! existed open as they were.

use serde::{Deserialize, Serialize};

/// Inch or metric bolts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BoltSystem {
    /// Inch bolts (ASTM A325 3/4"...): civil construction in Brazil and the United States.
    Inch,
    /// Metric bolts (M20...): industry, Europe and India.
    Metric,
}

/// How much of a connection the 3D view draws.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LevelOfDetail {
    /// Plates, bolts and welds as blocks, members uncut: fast, for big models.
    Schematic,
    /// Holes, washers, real bolt lengths and cuts.
    #[default]
    Detailed,
}

/// The detailing settings; `None` means the workspace's default.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DetailingSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bolt_system: Option<BoltSystem>,
    /// Default structural bolt standard ("ASTM A325").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bolt: Option<String>,
    /// Default anchor rod standard ("F1554 Gr36").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    #[serde(default, skip_serializing_if = "is_detailed")]
    pub level_of_detail: LevelOfDetail,
    /// How reinforcement is detailed (RFC 0011 §1.2).
    #[serde(default, skip_serializing_if = "ConcreteDetailing::is_default")]
    pub concrete: ConcreteDetailing,
}

fn is_detailed(l: &LevelOfDetail) -> bool {
    *l == LevelOfDetail::Detailed
}

/// How many of the bars are lapped in one section (RFC 0011 §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LapStagger {
    All,
    Half,
    Third,
    Quarter,
}

impl LapStagger {
    /// The share of the bars lapped in one section.
    pub fn share(self) -> f64 {
        match self {
            LapStagger::All => 1.0,
            LapStagger::Half => 0.5,
            LapStagger::Third => 1.0 / 3.0,
            LapStagger::Quarter => 0.25,
        }
    }
}

/// How a column's bars continue from one storey to the next (RFC 0011 §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ColumnSplice {
    /// Lapped above each floor with starter bars (the Brazilian practice).
    LapAboveFloor,
    /// Run on, lapped only where they exceed the stock length.
    Continuous,
    /// Joined by mechanical couplers (named; drawn as a joint without a lap).
    Coupler,
}

/// The hooks closing a stirrup or tie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub enum StirrupHooks {
    #[serde(rename = "135")]
    Deg135,
    #[serde(rename = "90")]
    Deg90,
}

/// How bars are numbered in the bending schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Marks {
    /// Identical bars share one mark across the project, as the bending shop works.
    PerProject,
    /// N1, N2… restart in each element.
    PerElement,
}

/// How far the top bars of a slab reach past a support's axis (RFC 0011 §6.3).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "rule", rename_all = "snake_case")]
pub enum TopBarRule {
    /// `fraction` of the larger adjacent short span (0.25 is the usual rule).
    SpanFraction { fraction: f64 },
    /// To where the slab's hogging moment ends, plus the anchorage length.
    Envelope,
    /// A fixed length (m).
    Fixed { length: f64 },
}

impl Default for TopBarRule {
    fn default() -> Self {
        TopBarRule::SpanFraction { fraction: 0.25 }
    }
}

/// The reinforcement detailing settings (RFC 0011 §1.2); `None` takes the default.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConcreteDetailing {
    /// Longest bar before a lap (m); the rebar series' first stock length when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock_length: Option<f64>,
    /// Maximum aggregate size (m), for the clear spacing of bars; 19 mm when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aggregate: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lap_stagger: Option<LapStagger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_splice: Option<ColumnSplice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stirrup_hooks: Option<StirrupHooks>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marks: Option<Marks>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slab_top_bars: Option<TopBarRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_for_slabs: Option<bool>,
}

impl ConcreteDetailing {
    pub fn is_default(&self) -> bool {
        *self == ConcreteDetailing::default()
    }
    /// The maximum aggregate size (m).
    pub fn aggregate(&self) -> f64 {
        self.aggregate.unwrap_or(0.019)
    }
    pub fn lap_stagger(&self) -> LapStagger {
        self.lap_stagger.unwrap_or(LapStagger::Half)
    }
    pub fn column_splice(&self) -> ColumnSplice {
        self.column_splice.unwrap_or(ColumnSplice::LapAboveFloor)
    }
    pub fn stirrup_hooks(&self) -> StirrupHooks {
        self.stirrup_hooks.unwrap_or(StirrupHooks::Deg135)
    }
    pub fn marks(&self) -> Marks {
        self.marks.unwrap_or(Marks::PerProject)
    }
    pub fn slab_top_bars(&self) -> TopBarRule {
        self.slab_top_bars.unwrap_or_default()
    }
    pub fn mesh_for_slabs(&self) -> bool {
        self.mesh_for_slabs.unwrap_or(false)
    }
    /// What is wrong with the values, if anything.
    pub fn validate(&self) -> Result<(), String> {
        let pos = |v: f64| v.is_finite() && v > 0.0;
        if self.stock_length.is_some_and(|v| !pos(v) || v > 30.0) {
            return Err("stock_length must be a positive length up to 30 m".into());
        }
        if self.aggregate.is_some_and(|v| !pos(v) || v > 0.1) {
            return Err("aggregate must be a positive size up to 0.1 m".into());
        }
        match self.slab_top_bars {
            Some(TopBarRule::SpanFraction { fraction }) if !(fraction > 0.0 && fraction <= 0.5) => {
                Err("slab_top_bars fraction must be in (0, 0.5]".into())
            }
            Some(TopBarRule::Fixed { length }) if !pos(length) => {
                Err("slab_top_bars length must be positive (m)".into())
            }
            _ => Ok(()),
        }
    }
}

impl DetailingSettings {
    pub fn is_default(&self) -> bool {
        *self == DetailingSettings::default()
    }
}
