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
