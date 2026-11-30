//! Parametric connections. The core stores only `template` + `params` (JSON);
//! this module provides the strong type, validation and (Phase 3) generation of plates/bolts/welds.
//! The design checks live in [`crate::connection_checks`]. New templates are the ideal entry point
//! for detailing contributors.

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
        /// Distance from the support face (weld) to the bolt line (m); 50 mm when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lever: Option<f64>,
        /// Horizontal distance from the outer bolt line to the plate edge (m); 1.5·d0 when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        edge: Option<f64>,
    },
    /// End plate (header plate) carrying the beam end shear.
    EndPlate {
        plate_thickness: f64,
        bolts: BoltGroup,
        weld: Weld,
        /// Distance from the top and bottom bolts to the plate edges (m); 1.5·d0 when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        edge: Option<f64>,
    },
    /// Base plate with anchor rods; `l` runs along the column depth and `b` along its flanges.
    BasePlate {
        plate_thickness: f64,
        b: f64,
        l: f64,
        anchors: BoltGroup,
        /// Characteristic (cylinder) strength of the foundation concrete (Pa); 25 MPa when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fc: Option<f64>,
    },
    /// Rigid anchor plate (embedded plate): a plate on the face of a concrete element, held by
    /// anchor bars or studs, that receives the end of a steel beam or brace. `b` runs across the
    /// member's flanges and `l` along its depth. Thick enough to stay plane, so the anchors share
    /// the forces equally.
    AnchorPlate {
        plate_thickness: f64,
        b: f64,
        l: f64,
        anchors: BoltGroup,
        /// Characteristic (cylinder) strength of the concrete (Pa); 25 MPa when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fc: Option<f64>,
    },
}

/// Which end of the supported member a connection sits at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemberEnd {
    Start,
    End,
}

/// What a connection element stores: the template and the end of the supported member (the
/// first of the element's `members`). Without `at`, base plates sit at the lower end of their
/// column and other connections at the member's end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectionSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<MemberEnd>,
    #[serde(flatten)]
    pub template: ConnectionTemplate,
}

impl ConnectionSpec {
    /// The end of a member with axis `start`→`end` (z up) the connection sits at.
    pub fn end(&self, start_z: f64, end_z: f64) -> MemberEnd {
        match (self.at, &self.template) {
            (Some(at), _) => at,
            (None, ConnectionTemplate::BasePlate { .. }) if end_z < start_z => MemberEnd::End,
            (None, ConnectionTemplate::BasePlate { .. }) => MemberEnd::Start,
            (None, _) => MemberEnd::End,
        }
    }

    pub fn to_params(&self) -> (String, BTreeMap<String, serde_json::Value>) {
        let v = serde_json::to_value(self).expect("serializable");
        let params = v
            .as_object()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .collect();
        (self.template.template_id().to_string(), params)
    }

    pub fn from_params(
        params: &BTreeMap<String, serde_json::Value>,
    ) -> Result<Self, serde_json::Error> {
        serde_json::from_value(serde_json::Value::Object(
            params.clone().into_iter().collect(),
        ))
    }

    /// Geometry and material sanity: positive sizes, at least one bolt, known bolt standard.
    pub fn validate(&self) -> Result<(), String> {
        let pos = |v: f64| v.is_finite() && v > 0.0;
        let group = |g: &BoltGroup| -> Result<(), String> {
            if g.rows == 0 || g.cols == 0 || !pos(g.bolt.diameter) {
                return Err("bolt groups need rows ≥ 1, cols ≥ 1 and a positive diameter".into());
            }
            if (g.rows > 1 && !pos(g.pitch)) || (g.cols > 1 && !pos(g.gauge)) {
                return Err(
                    "bolt groups with several rows/columns need a positive pitch/gauge".into(),
                );
            }
            bolt_fub(&g.bolt.standard)
                .map(|_| ())
                .ok_or_else(|| format!("unknown bolt standard '{}'", g.bolt.standard))
        };
        let weld_ok = |w: &Weld| match w {
            Weld::Fillet { throat, length } => pos(*throat) && pos(*length),
            Weld::FullPenetration { length } => pos(*length),
        };
        let opt = |v: Option<f64>| v.is_none_or(pos);
        match &self.template {
            ConnectionTemplate::ShearTab {
                plate_thickness,
                plate_height,
                bolts,
                weld,
                lever,
                edge,
            } => {
                group(bolts)?;
                if !(pos(*plate_thickness)
                    && pos(*plate_height)
                    && weld_ok(weld)
                    && opt(*lever)
                    && opt(*edge))
                {
                    return Err(
                        "shear tab needs positive plate, weld, lever and edge sizes (m)".into(),
                    );
                }
                if (bolts.rows - 1) as f64 * bolts.pitch >= *plate_height {
                    return Err("the bolts do not fit in the plate height".into());
                }
            }
            ConnectionTemplate::EndPlate {
                plate_thickness,
                bolts,
                weld,
                edge,
            } => {
                group(bolts)?;
                if !(pos(*plate_thickness) && weld_ok(weld) && opt(*edge)) {
                    return Err("end plate needs positive plate, weld and edge sizes (m)".into());
                }
            }
            ConnectionTemplate::BasePlate {
                plate_thickness,
                b,
                l,
                anchors,
                fc,
            } => {
                group(anchors)?;
                if !(pos(*plate_thickness) && pos(*b) && pos(*l) && opt(*fc)) {
                    return Err("base plate needs positive thickness, b, l and fc".into());
                }
            }
            ConnectionTemplate::AnchorPlate {
                plate_thickness,
                b,
                l,
                anchors,
                fc,
            } => {
                group(anchors)?;
                if !(pos(*plate_thickness) && pos(*b) && pos(*l) && opt(*fc)) {
                    return Err("anchor plate needs positive thickness, b, l and fc".into());
                }
                if (anchors.cols - 1) as f64 * anchors.gauge >= *b
                    || (anchors.rows - 1) as f64 * anchors.pitch >= *l
                {
                    return Err("the anchors do not fit in the plate".into());
                }
            }
        }
        Ok(())
    }
}

/// Replaces a `"plate": "CH 25"` in a connection spec (JSON, as the commands receive it) by the
/// thickness of that plate of the region's catalog. A spec with no plate is left as it is; a
/// plate and an explicit `plate_thickness` together are refused, so the two cannot disagree.
/// The plate's width and length belong to the component (`b`, `l`, `plate_height`…).
pub fn apply_plate(
    spec: &mut serde_json::Value,
    series: Option<crate::catalog::PlateSeries>,
) -> Result<(), String> {
    let Some(obj) = spec.as_object_mut() else {
        return Ok(());
    };
    let Some(plate) = obj.remove("plate") else {
        return Ok(());
    };
    let text = plate
        .as_str()
        .ok_or("the plate is a catalog designation such as \"CH 25\"")?;
    let series = series.ok_or("the workspace has no plate catalog")?;
    let p = series.find(text).ok_or_else(|| {
        format!(
            "'{text}' is not a plate of the catalog {} (e.g. {})",
            series.name(),
            series
                .plates()
                .first()
                .map(|p| p.designation.as_str())
                .unwrap_or("—")
        )
    })?;
    if obj.contains_key("plate_thickness") {
        return Err("give either plate or plate_thickness, not both".into());
    }
    obj.insert("plate_thickness".into(), p.thickness().into());
    Ok(())
}

/// Ultimate tensile strength (Pa) of a bolt or anchor rod, from the bolt catalogs
/// (`catalogs/bolts-*.toml`) by its standard or property class.
pub fn bolt_fub(standard: &str) -> Option<f64> {
    crate::catalog::bolt_grade(standard).map(|g| g.fub_pa())
}

/// Default bolt hole clearance used to size plates from their bolts (m).
const HOLE_CLEARANCE: f64 = 0.002;

impl ConnectionTemplate {
    /// Thickness of the connection's plate (m).
    pub fn plate_thickness(&self) -> f64 {
        match self {
            Self::ShearTab {
                plate_thickness, ..
            }
            | Self::EndPlate {
                plate_thickness, ..
            }
            | Self::BasePlate {
                plate_thickness, ..
            }
            | Self::AnchorPlate {
                plate_thickness, ..
            } => *plate_thickness,
        }
    }

    /// The plate as cut, thickness × width × height (m): a fin plate is as wide as its lever,
    /// bolt gauge and edge and `plate_height` tall; an end plate as wide and tall as its bolts
    /// and edges need; base and anchor plates are `b` × `l`.
    pub fn plate_size(&self) -> [f64; 3] {
        match self {
            Self::ShearTab {
                plate_thickness,
                plate_height,
                bolts,
                lever,
                edge,
                ..
            } => {
                let d0 = bolts.bolt.diameter + HOLE_CLEARANCE;
                let w = lever.unwrap_or(0.05)
                    + (bolts.cols - 1) as f64 * bolts.gauge
                    + edge.unwrap_or(1.5 * d0);
                [*plate_thickness, w, *plate_height]
            }
            Self::EndPlate {
                plate_thickness,
                bolts,
                edge,
                ..
            } => {
                let e1 = edge.unwrap_or(1.5 * (bolts.bolt.diameter + HOLE_CLEARANCE));
                let w = (bolts.cols - 1) as f64 * bolts.gauge + 2.0 * e1;
                let h = (bolts.rows - 1) as f64 * bolts.pitch + 2.0 * e1;
                [*plate_thickness, w, h]
            }
            Self::BasePlate {
                plate_thickness,
                b,
                l,
                ..
            }
            | Self::AnchorPlate {
                plate_thickness,
                b,
                l,
                ..
            } => [*plate_thickness, *b, *l],
        }
    }

    /// The bolts, or the anchor rods of base and anchor plates.
    pub fn bolts(&self) -> &BoltGroup {
        match self {
            Self::ShearTab { bolts, .. } | Self::EndPlate { bolts, .. } => bolts,
            Self::BasePlate { anchors, .. } | Self::AnchorPlate { anchors, .. } => anchors,
        }
    }

    /// Whether its bolts are anchor rods (cast into concrete).
    pub fn anchored(&self) -> bool {
        matches!(self, Self::BasePlate { .. } | Self::AnchorPlate { .. })
    }

    pub fn template_id(&self) -> &'static str {
        match self {
            Self::ShearTab { .. } => "steel.shear_tab",
            Self::EndPlate { .. } => "steel.end_plate",
            Self::BasePlate { .. } => "steel.base_plate",
            Self::AnchorPlate { .. } => "steel.anchor_plate",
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
            lever: None,
            edge: None,
        };
        let (t, p) = c.to_params();
        assert_eq!(t, "steel.shear_tab");
        assert_eq!(ConnectionTemplate::from_params(&p).unwrap(), c);
        let spec = ConnectionSpec {
            at: Some(MemberEnd::Start),
            template: c,
        };
        let (_, p) = spec.to_params();
        assert_eq!(ConnectionSpec::from_params(&p).unwrap(), spec);
        assert!(spec.validate().is_ok());
        assert_eq!(bolt_fub("ISO 4014 8.8"), Some(800e6));
        assert_eq!(bolt_fub("ASTM A325"), Some(825e6));
        // free text from before the catalog keeps its strength
        assert_eq!(bolt_fub("A490 bolts"), Some(1035e6));
        assert_eq!(bolt_fub("class 10.9"), Some(1000e6));
        assert_eq!(bolt_fub("F1554 Gr55"), Some(517e6));
        assert_eq!(bolt_fub("F1554"), Some(400e6));
        assert_eq!(bolt_fub("unknown"), None);
    }

    /// A catalog plate in a spec becomes the template's thickness, for every template; the
    /// plate's size stays the component's. Unknown plates and a plate given twice are refused.
    #[test]
    fn plates_come_from_the_catalog() {
        let br = crate::catalog::plate_series("br");
        let anchors = serde_json::json!({"bolt": {"standard": "F1554 Gr36", "diameter": 0.019},
            "rows": 2, "cols": 2, "pitch": 0.2, "gauge": 0.15});
        let mut spec = serde_json::json!({"template": "anchor_plate", "plate": "CH 19",
            "b": 0.25, "l": 0.35, "anchors": anchors});
        apply_plate(&mut spec, br).unwrap();
        let s: ConnectionSpec = serde_json::from_value(spec).unwrap();
        s.validate().unwrap();
        let [t, b, l] = s.template.plate_size();
        assert!((t - 0.019).abs() < 1e-12 && b == 0.25 && l == 0.35);
        assert!(s.template.anchored());
        // by its bare size too, and on an end plate
        let mut end = serde_json::json!({"template": "end_plate", "plate": "12.5"});
        apply_plate(&mut end, br).unwrap();
        assert!((end["plate_thickness"].as_f64().unwrap() - 0.0125).abs() < 1e-12);
        let mut both = serde_json::json!({"template": "base_plate", "plate": "CH 25",
            "plate_thickness": 0.025});
        assert!(apply_plate(&mut both, br).is_err());
        let mut odd = serde_json::json!({"template": "base_plate", "plate": "CH 27"});
        assert!(apply_plate(&mut odd, br).is_err());
        // the anchors must fit in the plate
        let tight = serde_json::json!({"template": "anchor_plate", "plate_thickness": 0.019,
            "b": 0.12, "l": 0.35, "anchors": anchors});
        let s: ConnectionSpec = serde_json::from_value(tight).unwrap();
        assert!(s.validate().is_err());
    }
}
