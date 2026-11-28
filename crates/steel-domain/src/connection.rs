//! Parametric connections. The core stores only `template` + `params` (JSON);
//! this module provides the strong type, validation and (Phase 3) generation of plates/bolts/welds.
//! New templates are the ideal entry point for detailing contributors.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoltSpec {
    /// "ASTM A325", "ISO 4014 8.8"
    pub standard: String,
    /// Nominal diameter (m).
    pub diameter: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoltGroup {
    pub bolt: BoltSpec,
    pub rows: u32,
    pub cols: u32,
    /// Vertical spacing between holes (pitch) (m).
    pub pitch: f64,
    /// Horizontal gauge (m).
    pub gauge: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Weld {
    Fillet { throat: f64, length: f64 },
    FullPenetration { length: f64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "template", rename_all = "snake_case")]
pub enum ConnectionTemplate {
    /// Shear tab, beam–column/beam–beam.
    ShearTab {
        plate_thickness: f64,
        plate_height: f64,
        bolts: BoltGroup,
        weld: Weld,
    },
    /// End plate.
    EndPlate {
        plate_thickness: f64,
        bolts: BoltGroup,
        weld: Weld,
    },
    /// Base plate with anchor rods.
    BasePlate {
        plate_thickness: f64,
        b: f64,
        l: f64,
        anchors: BoltGroup,
    },
}

impl ConnectionTemplate {
    pub fn template_id(&self) -> &'static str {
        match self {
            Self::ShearTab { .. } => "steel.shear_tab",
            Self::EndPlate { .. } => "steel.end_plate",
            Self::BasePlate { .. } => "steel.base_plate",
        }
    }

    /// Serializes to `ElementKind::Connection { template, params }`.
    pub fn to_params(&self) -> (String, BTreeMap<String, serde_json::Value>) {
        let v = serde_json::to_value(self).expect("serializable");
        let params = v
            .as_object()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .collect();
        (self.template_id().to_string(), params)
    }

    pub fn from_params(
        params: &BTreeMap<String, serde_json::Value>,
    ) -> Result<Self, serde_json::Error> {
        serde_json::from_value(serde_json::Value::Object(
            params.clone().into_iter().collect(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_params() {
        let c = ConnectionTemplate::ShearTab {
            plate_thickness: 0.008,
            plate_height: 0.2,
            bolts: BoltGroup {
                bolt: BoltSpec {
                    standard: "ASTM A325".into(),
                    diameter: 0.016,
                },
                rows: 3,
                cols: 1,
                pitch: 0.07,
                gauge: 0.0,
            },
            weld: Weld::Fillet {
                throat: 0.005,
                length: 0.2,
            },
        };
        let (t, p) = c.to_params();
        assert_eq!(t, "steel.shear_tab");
        assert_eq!(ConnectionTemplate::from_params(&p).unwrap(), c);
    }
}
