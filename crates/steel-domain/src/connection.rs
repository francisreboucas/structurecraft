//! Ligações paramétricas. O núcleo guarda apenas `template` + `params` (JSON);
//! este módulo dá o tipo forte, a validação e (Fase 3) a geração de chapas/parafusos/soldas.
//! Novos templates são o ponto de entrada ideal para contribuidores de detalhamento.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoltSpec {
    /// "ASTM A325", "ISO 4014 8.8"
    pub standard: String,
    /// Diâmetro nominal (m).
    pub diameter: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoltGroup {
    pub bolt: BoltSpec,
    pub rows: u32,
    pub cols: u32,
    /// Espaçamento vertical entre furos (m).
    pub pitch: f64,
    /// Gabarito horizontal (m).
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
    /// Chapa de cisalhamento (aleta) viga–pilar/viga–viga.
    ShearTab {
        plate_thickness: f64,
        plate_height: f64,
        bolts: BoltGroup,
        weld: Weld,
    },
    /// Chapa de topo.
    EndPlate {
        plate_thickness: f64,
        bolts: BoltGroup,
        weld: Weld,
    },
    /// Placa de base com chumbadores.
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

    /// Serializa para `ElementKind::Connection { template, params }`.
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
