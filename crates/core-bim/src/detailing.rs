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
}

fn is_detailed(l: &LevelOfDetail) -> bool {
    *l == LevelOfDetail::Detailed
}

impl DetailingSettings {
    pub fn is_default(&self) -> bool {
        *self == DetailingSettings::default()
    }
}
