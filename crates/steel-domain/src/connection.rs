//! Parametric connections. The core stores only `template` + `params` (JSON);
//! this module provides the strong type, validation and (Phase 3) generation of plates/bolts/welds.
//! The design checks live in [`crate::connection_checks`]. New templates are the ideal entry point
//! for detailing contributors.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BoltSpec {
    /// "ASTM A325", "ISO 4014 8.8"
    pub standard: String,
    /// Nominal diameter (m).
    pub diameter: f64,
    /// Thread condition: threads included (N) or excluded (X) from the shear planes, or slip
    /// critical (SC) (RFC 0010 §3.1).
    #[serde(default, skip_serializing_if = "is_default")]
    pub condition: crate::fasteners::BoltCondition,
    /// Washers, when not the assembly's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub washers: Option<crate::fasteners::Washers>,
    /// Bevelled washers (sloped flanges).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bevelled: Option<crate::fasteners::Washers>,
    /// A second (lock) nut.
    #[serde(default, skip_serializing_if = "is_default")]
    pub lock_nut: bool,
    /// Length under the head (m) when the user fixes it; from the grip otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

impl BoltSpec {
    /// A bolt of `standard` and diameter `d` (m) with the assembly's defaults.
    pub fn new(standard: impl Into<String>, d: f64) -> BoltSpec {
        BoltSpec {
            standard: standard.into(),
            diameter: d,
            ..BoltSpec::default()
        }
    }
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
    /// The holes the bolts go through (RFC 0010); standard holes when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hole: Option<crate::holes::HoleType>,
    /// Which ply the bolts are inserted from (the head's side); the template's default when
    /// omitted (RFC 0010 §3.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<crate::fasteners::BoltSide>,
}

impl BoltGroup {
    /// The kind of hole of the group.
    pub fn hole_type(&self) -> crate::holes::HoleType {
        self.hole.unwrap_or_default()
    }
}

pub use crate::welds::Weld;

/// How the anchor rods of a base plate hold in the concrete.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorShape {
    /// Straight threaded rod: no mechanical anchorage, held by bond only.
    #[default]
    Straight,
    /// Rod bent into a J (hook turned back up), the usual cast-in anchor of light frames.
    JHook,
    /// Rod bent at 90° (L).
    LHook,
    /// Rod with a nut or plate washer at its embedded end.
    Headed,
}

impl AnchorShape {
    fn is_straight(&self) -> bool {
        *self == AnchorShape::Straight
    }
}

/// Where the stiffeners of a base plate stand, all outside the column, welded to the base
/// plate along their bottom edge and to the column along their inner edge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StiffenerLayout {
    /// In the plane of the web, one outside each flange (2).
    #[default]
    Web,
    /// In line with the flange tips, two outside each flange (4).
    Flanges,
    /// Both (6).
    Both,
}

impl StiffenerLayout {
    pub fn count(self) -> u32 {
        match self {
            StiffenerLayout::Web => 2,
            StiffenerLayout::Flanges => 4,
            StiffenerLayout::Both => 6,
        }
    }
    /// How many stiffeners share each side's cantilever of the plate.
    pub fn per_side(self) -> u32 {
        self.count() / 2
    }
}

/// The stiffener plates of a base plate (chapa de base enrijecida): vertical plates welded to
/// the base plate and to the column flange, each `width` out from the flange (usually the
/// plate's overhang) and `height` tall, with fillet welds `weld` on both faces (its `length`
/// is the vertical weld to the column; the weld to the base plate runs the width).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stiffeners {
    pub thickness: f64,
    pub height: f64,
    pub width: f64,
    #[serde(default)]
    pub layout: StiffenerLayout,
    pub weld: Weld,
}

fn is_false(v: &bool) -> bool {
    !*v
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
        /// How the anchor rods end in the concrete; straight when omitted.
        #[serde(default, skip_serializing_if = "AnchorShape::is_straight")]
        anchor_shape: AnchorShape,
        /// Embedded length of the anchor rods (m); 12·d when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        embedment: Option<f64>,
        /// Stiffener plates welded to the base plate and to the column (chapa de base
        /// enrijecida); none when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stiffeners: Option<Stiffeners>,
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
    /// Double web angles (clip angles, cantoneiras de alma): two equal-leg angles bolted to
    /// both sides of the beam web and to the support, a simple shear connection. `bolts` is the
    /// group through the web (in double shear); each outstanding leg takes one column of as
    /// many rows into the support.
    ClipAngle {
        /// Leg of the equal-leg angles (m).
        angle_leg: f64,
        /// Thickness of the angles (m).
        angle_thickness: f64,
        /// Length of the angles along the beam depth (m).
        angle_length: f64,
        bolts: BoltGroup,
        /// Distance from the support face to the bolt line on the web (m); 60 % of the leg
        /// when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lever: Option<f64>,
    },
    /// Gusset plate at the end of a brace (chapa gusset de contraventamento): the brace is
    /// bolted to a plate welded to the joint. `l` runs along the brace and `b` across it; the
    /// bolts lie along the brace axis (`rows` along it, `cols` across).
    GussetPlate {
        plate_thickness: f64,
        b: f64,
        l: f64,
        bolts: BoltGroup,
        weld: Weld,
    },
    /// Seated connection (apoio em cantoneira): the beam end bears on an angle bolted to the
    /// support under its bottom flange.
    SeatAngle {
        angle_leg: f64,
        angle_thickness: f64,
        /// Length of the seat across the beam flange (m).
        angle_length: f64,
        /// Bolts through the vertical leg into the support (`cols` across the seat).
        bolts: BoltGroup,
        /// Bearing length of the beam on the seat (m); the leg minus 20 mm when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bearing: Option<f64>,
    },
    /// End of a tension rod (apoio do tensor): the threaded rod ends in a clevis pinned to a
    /// lug plate welded to the support. `bolts` is the pin (usually one bolt, in double shear
    /// through the clevis); `b` × `l` is the lug. `turnbuckle` marks a rod tensioned by a
    /// turnbuckle (esticador) along its length.
    RodEnd {
        plate_thickness: f64,
        b: f64,
        l: f64,
        bolts: BoltGroup,
        weld: Weld,
        #[serde(default, skip_serializing_if = "is_false")]
        turnbuckle: bool,
    },
    /// Bolted splice of two beams in line (emenda parafusada): a cover plate outside each
    /// flange (and two inner plates beside the web when `inner_plates`, putting the flange bolts
    /// in double shear) and a plate on each side of the web. The bolt groups are those on one
    /// side of the joint: `flange_bolts` per flange (`rows` along the beam, `cols` across),
    /// `web_bolts` on the web (`rows` up the web, `cols` along the beam). The splice sits at
    /// the end `at` of the first member; the second is the beam it continues into.
    BoltedSplice {
        flange_plate_thickness: f64,
        /// Length of the flange plates along the beam, both sides of the joint (m).
        flange_plate_length: f64,
        #[serde(default, skip_serializing_if = "is_false")]
        inner_plates: bool,
        flange_bolts: BoltGroup,
        web_plate_thickness: f64,
        web_plate_height: f64,
        /// Length of the web plates along the beam (m).
        web_plate_length: f64,
        web_bolts: BoltGroup,
        /// Gap between the two beam ends (m); 10 mm when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gap: Option<f64>,
    },
    /// Welded splice of two beams in line (emenda soldada): complete joint penetration welds
    /// through the flanges and the web, with matching filler metal. `stagger` moves the web
    /// joint off the flange joints, the Z-shaped cut of shop splices; 0 for a straight cut.
    WeldedSplice {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stagger: Option<f64>,
        /// Groove preparation of the flanges (single bevel 45° when omitted) and of the web
        /// (double bevel when omitted) (RFC 0010 §4).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        flange_prep: Option<crate::welds::GroovePrep>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        web_prep: Option<crate::welds::GroovePrep>,
        /// Welded on site (a field splice).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        site: bool,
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
    /// Copes of a beam framing into a beam's web (RFC 0010 §6); computed when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cope: Option<crate::cuts::Copes>,
    #[serde(flatten)]
    pub template: ConnectionTemplate,
    /// The values computed from the members rather than fixed by the user (RFC 0019): paths
    /// into the template such as `"bolts.rows"` or `"plate_thickness"`, among the template's
    /// [`ConnectionTemplate::auto_paths`]. The template stores their current values, which the
    /// planner recomputes whenever the members change; an empty list (every older file) means
    /// every value is fixed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auto: Vec<String>,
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

    /// Whether the value at `path` follows the members (RFC 0019).
    pub fn is_auto(&self, path: &str) -> bool {
        self.auto.iter().any(|p| p == path)
    }

    /// Geometry and material sanity: positive sizes, at least one bolt, known bolt standard,
    /// automatic values the template has.
    pub fn validate(&self) -> Result<(), String> {
        let allowed = self.template.auto_paths();
        if let Some(p) = self.auto.iter().find(|p| !allowed.contains(&p.as_str())) {
            return Err(if allowed.is_empty() {
                format!(
                    "{} has no automatic values ('{p}')",
                    self.template.template_id()
                )
            } else {
                format!(
                    "'{p}' cannot be automatic in {} (only {})",
                    self.template.template_id(),
                    allowed.join(", ")
                )
            });
        }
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
        let weld_ok = |w: &Weld| w.is_valid();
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
                embedment,
                stiffeners,
                ..
            } => {
                group(anchors)?;
                if let Some(s) = stiffeners
                    && !(pos(s.thickness) && pos(s.height) && pos(s.width) && weld_ok(&s.weld))
                {
                    return Err("stiffeners need positive thickness, height, width and weld".into());
                }
                if !(pos(*plate_thickness) && pos(*b) && pos(*l) && opt(*fc) && opt(*embedment)) {
                    return Err(
                        "base plate needs positive thickness, b, l, fc and embedment".into(),
                    );
                }
            }
            ConnectionTemplate::ClipAngle {
                angle_leg,
                angle_thickness,
                angle_length,
                bolts,
                lever,
            } => {
                group(bolts)?;
                if !(pos(*angle_leg) && pos(*angle_thickness) && pos(*angle_length) && opt(*lever))
                {
                    return Err("clip angles need positive leg, thickness and length (m)".into());
                }
                if 2.0 * angle_thickness >= *angle_leg {
                    return Err("the angle is thicker than half its leg".into());
                }
                if (bolts.rows - 1) as f64 * bolts.pitch >= *angle_length {
                    return Err("the bolts do not fit in the angle length".into());
                }
            }
            ConnectionTemplate::GussetPlate {
                plate_thickness,
                b,
                l,
                bolts,
                weld,
            } => {
                group(bolts)?;
                if !(pos(*plate_thickness) && pos(*b) && pos(*l) && weld_ok(weld)) {
                    return Err("gusset needs positive thickness, b, l and weld sizes (m)".into());
                }
                if (bolts.rows - 1) as f64 * bolts.pitch >= *l
                    || (bolts.cols - 1) as f64 * bolts.gauge >= *b
                {
                    return Err("the bolts do not fit in the gusset".into());
                }
            }
            ConnectionTemplate::SeatAngle {
                angle_leg,
                angle_thickness,
                angle_length,
                bolts,
                bearing,
            } => {
                group(bolts)?;
                if !(pos(*angle_leg)
                    && pos(*angle_thickness)
                    && pos(*angle_length)
                    && opt(*bearing))
                {
                    return Err("seat angle needs positive leg, thickness and length (m)".into());
                }
                if 2.0 * angle_thickness >= *angle_leg {
                    return Err("the angle is thicker than half its leg".into());
                }
                if (bolts.cols - 1) as f64 * bolts.gauge >= *angle_length {
                    return Err("the bolts do not fit in the seat length".into());
                }
            }
            ConnectionTemplate::RodEnd {
                plate_thickness,
                b,
                l,
                bolts,
                weld,
                ..
            } => {
                group(bolts)?;
                if !(pos(*plate_thickness) && pos(*b) && pos(*l) && weld_ok(weld)) {
                    return Err("rod end needs positive lug and weld sizes (m)".into());
                }
            }
            ConnectionTemplate::BoltedSplice {
                flange_plate_thickness,
                flange_plate_length,
                flange_bolts,
                web_plate_thickness,
                web_plate_height,
                web_plate_length,
                web_bolts,
                gap,
                ..
            } => {
                group(flange_bolts)?;
                group(web_bolts)?;
                if !(pos(*flange_plate_thickness)
                    && pos(*flange_plate_length)
                    && pos(*web_plate_thickness)
                    && pos(*web_plate_height)
                    && pos(*web_plate_length)
                    && gap.is_none_or(|g| g.is_finite() && g >= 0.0))
                {
                    return Err("splice needs positive plate sizes (m)".into());
                }
                let g = gap.unwrap_or_else(|| splice_gap(flange_bolts.bolt.diameter));
                if 2.0 * (flange_bolts.rows - 1) as f64 * flange_bolts.pitch + g
                    >= *flange_plate_length
                    || 2.0 * (web_bolts.cols - 1) as f64 * web_bolts.gauge + g >= *web_plate_length
                    || (web_bolts.rows - 1) as f64 * web_bolts.pitch >= *web_plate_height
                {
                    return Err("the bolts do not fit in the splice plates".into());
                }
            }
            ConnectionTemplate::WeldedSplice { stagger, .. } => {
                if stagger.is_some_and(|s| !s.is_finite() || s < 0.0) {
                    return Err("the stagger of a welded splice is ≥ 0 (m)".into());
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
/// (the environments' `bolts.toml`) by its standard or property class.
pub fn bolt_fub(standard: &str) -> Option<f64> {
    crate::catalog::bolt_grade(standard).map(|g| g.fub_pa())
}

// The defaults below are detailing data (`[rules]` of the detailing table of the bolt's
// system, RFC 0014), read where the connection leaves them unset.

/// Bolt hole clearance used to size plates from bolts of diameter `d` (m).
pub fn hole_clearance(d: f64) -> f64 {
    crate::detailing::rules_of(d).hole_clearance * 1e-3
}

/// Gap between the beam ends of a bolted splice whose flange bolts are `d` (m).
pub fn splice_gap(d: f64) -> f64 {
    crate::detailing::rules_of(d).splice_gap * 1e-3
}

/// Embedment of anchor rods of diameter `d` (m).
pub fn embedment(d: f64) -> f64 {
    crate::detailing::rules_of(d).embedment_diameters * d
}

/// Distance from the support face to the bolt line of a shear tab with bolts `d` (m).
pub fn default_lever(d: f64) -> f64 {
    crate::detailing::rules_of(d).lever * 1e-3
}

/// Clearance between a beam's end and the face it frames into, with bolts `d` (m).
pub fn end_clearance(d: f64) -> f64 {
    crate::detailing::rules_of(d).end_clearance * 1e-3
}

impl ConnectionTemplate {
    /// Thickness of the connection's plate (m); the angles' thickness for clip and seat angles.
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
            }
            | Self::GussetPlate {
                plate_thickness, ..
            }
            | Self::RodEnd {
                plate_thickness, ..
            } => *plate_thickness,
            Self::ClipAngle {
                angle_thickness, ..
            }
            | Self::SeatAngle {
                angle_thickness, ..
            } => *angle_thickness,
            Self::BoltedSplice {
                flange_plate_thickness,
                ..
            } => *flange_plate_thickness,
            // welded through: no plate
            Self::WeldedSplice { .. } => 0.0,
        }
    }

    /// Every flat piece the connection is cut from, thickness × width × height (m): the plate,
    /// and the stiffeners of a base plate; an angle counts as its developed strip
    /// (2·leg − t wide).
    pub fn pieces(&self) -> Vec<[f64; 3]> {
        match self {
            Self::BasePlate {
                plate_thickness,
                b,
                l,
                stiffeners: Some(s),
                ..
            } => {
                let mut v = vec![[*plate_thickness, *b, *l]];
                v.extend(std::iter::repeat_n(
                    [s.thickness, s.width, s.height],
                    s.layout.count() as usize,
                ));
                v
            }
            Self::ClipAngle {
                angle_leg,
                angle_thickness,
                angle_length,
                ..
            } => {
                let strip = [
                    *angle_thickness,
                    2.0 * angle_leg - angle_thickness,
                    *angle_length,
                ];
                vec![strip, strip]
            }
            Self::BoltedSplice {
                flange_plate_thickness: tf,
                flange_plate_length,
                inner_plates,
                flange_bolts,
                web_plate_thickness: tw,
                web_plate_height,
                web_plate_length,
                ..
            } => {
                // flange plates as wide as their bolts and edges need
                let d0 = flange_bolts.bolt.diameter + hole_clearance(flange_bolts.bolt.diameter);
                let wf = (flange_bolts.cols - 1) as f64 * flange_bolts.gauge + 3.0 * d0 * 1.5;
                let mut v = vec![[*tf, wf, *flange_plate_length]; 2];
                if *inner_plates {
                    let wi = ((wf - 0.02) / 2.0).max(0.04);
                    v.extend([[*tf, wi, *flange_plate_length]; 4]);
                }
                v.extend([[*tw, *web_plate_length, *web_plate_height]; 2]);
                v
            }
            Self::WeldedSplice { .. } => vec![],
            _ => vec![self.plate_size()],
        }
    }

    /// The bolt groups and how many bolts of each the connection uses: the web bolts and the
    /// support legs of clip angles, both sides of a splice.
    pub fn bolt_lines(&self) -> Vec<(&BoltGroup, u32)> {
        let n = |g: &BoltGroup| g.rows * g.cols;
        match self {
            Self::ClipAngle { bolts, .. } => vec![(bolts, n(bolts) + 2 * bolts.rows)],
            Self::BoltedSplice {
                flange_bolts,
                web_bolts,
                ..
            } => vec![
                (flange_bolts, 4 * n(flange_bolts)),
                (web_bolts, 2 * n(web_bolts)),
            ],
            Self::WeldedSplice { .. } => vec![],
            other => other.bolts().map(|g| vec![(g, n(g))]).unwrap_or_default(),
        }
    }

    /// How many bolts (or anchor rods) the connection uses.
    pub fn bolt_count(&self) -> u32 {
        self.bolt_lines().iter().map(|(_, n)| n).sum()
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
                let d0 = bolts.bolt.diameter + hole_clearance(bolts.bolt.diameter);
                let w = lever.unwrap_or_else(|| default_lever(bolts.bolt.diameter))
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
                let e1 = edge
                    .unwrap_or(1.5 * (bolts.bolt.diameter + hole_clearance(bolts.bolt.diameter)));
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
            }
            | Self::GussetPlate {
                plate_thickness,
                b,
                l,
                ..
            }
            | Self::RodEnd {
                plate_thickness,
                b,
                l,
                ..
            } => [*plate_thickness, *b, *l],
            Self::ClipAngle {
                angle_leg,
                angle_thickness,
                angle_length,
                ..
            }
            | Self::SeatAngle {
                angle_leg,
                angle_thickness,
                angle_length,
                ..
            } => [*angle_thickness, *angle_leg, *angle_length],
            Self::BoltedSplice { .. } | Self::WeldedSplice { .. } => {
                self.pieces().first().copied().unwrap_or([0.0; 3])
            }
        }
    }

    /// The bolts, or the anchor rods of base and anchor plates; the flange bolts of a bolted
    /// splice; none for a welded splice.
    pub fn bolts(&self) -> Option<&BoltGroup> {
        Some(match self {
            Self::BoltedSplice { flange_bolts, .. } => flange_bolts,
            Self::WeldedSplice { .. } => return None,
            Self::ShearTab { bolts, .. }
            | Self::EndPlate { bolts, .. }
            | Self::ClipAngle { bolts, .. }
            | Self::GussetPlate { bolts, .. }
            | Self::SeatAngle { bolts, .. }
            | Self::RodEnd { bolts, .. } => bolts,
            Self::BasePlate { anchors, .. } | Self::AnchorPlate { anchors, .. } => anchors,
        })
    }

    /// The values of the template that may follow its members (RFC 0019 §1.2), as paths into
    /// its JSON: the sizes a beam-end shear connection takes from the supported beam. Choices
    /// (bolt standard, number of bolt columns, weld type and throat) are never automatic.
    pub fn auto_paths(&self) -> &'static [&'static str] {
        Self::auto_paths_for(self.template_id().trim_start_matches("steel."))
    }

    /// [`Self::auto_paths`] of a template by its name in a spec (`"end_plate"`).
    pub fn auto_paths_for(template: &str) -> &'static [&'static str] {
        match template {
            "end_plate" => &[
                "plate_thickness",
                "bolts.bolt.diameter",
                "bolts.rows",
                "bolts.pitch",
                "bolts.gauge",
                "edge",
                "weld.length",
            ],
            "shear_tab" => &[
                "plate_thickness",
                "plate_height",
                "bolts.bolt.diameter",
                "bolts.rows",
                "bolts.pitch",
                "edge",
                "weld.length",
            ],
            "clip_angle" => &[
                "angle_leg",
                "angle_thickness",
                "angle_length",
                "bolts.bolt.diameter",
                "bolts.rows",
                "bolts.pitch",
            ],
            _ => &[],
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
            Self::ClipAngle { .. } => "steel.clip_angle",
            Self::GussetPlate { .. } => "steel.gusset_plate",
            Self::SeatAngle { .. } => "steel.seat_angle",
            Self::RodEnd { .. } => "steel.rod_end",
            Self::BoltedSplice { .. } => "steel.bolted_splice",
            Self::WeldedSplice { .. } => "steel.welded_splice",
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
                bolt: BoltSpec::new("ASTM A325", 0.016),
                rows: 3,
                cols: 1,
                pitch: 0.07,
                gauge: 0.0,
                hole: None,
                head: None,
            },
            weld: Weld::fillet(0.005, 0.2),
            lever: None,
            edge: None,
        };
        let (t, p) = c.to_params();
        assert_eq!(t, "steel.shear_tab");
        assert_eq!(ConnectionTemplate::from_params(&p).unwrap(), c);
        let spec = ConnectionSpec {
            at: Some(MemberEnd::Start),
            cope: None,
            template: c,
            auto: vec![],
        };
        let (_, p) = spec.to_params();
        assert!(!p.contains_key("auto"), "no automatic values, no key");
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

    /// RFC 0019: the automatic values are a list of paths beside the template's values; the
    /// template alone (what every reader deserializes) ignores it, and a spec without it keeps
    /// every value fixed. Paths the template has no automatic value for are refused.
    #[test]
    fn automatic_values_are_listed_beside_the_template() {
        let json = serde_json::json!({"template": "end_plate", "plate_thickness": 0.0125,
            "bolts": {"bolt": {"standard": "ASTM A325", "diameter": 0.01905},
                "rows": 3, "cols": 2, "pitch": 0.075, "gauge": 0.09},
            "weld": {"type": "fillet", "throat": 0.005, "length": 0.22},
            "auto": ["bolts.rows", "plate_thickness"]});
        let spec: ConnectionSpec = serde_json::from_value(json.clone()).unwrap();
        assert!(spec.is_auto("bolts.rows") && !spec.is_auto("bolts.cols"));
        spec.validate().unwrap();
        let (_, p) = spec.to_params();
        assert_eq!(
            p["auto"],
            serde_json::json!(["bolts.rows", "plate_thickness"])
        );
        // a reader of the template alone sees the same numbers
        let t = ConnectionTemplate::from_params(&p).unwrap();
        assert_eq!(t, spec.template);
        // an older file: no list, every value fixed
        let mut old = json.clone();
        old.as_object_mut().unwrap().remove("auto");
        let old: ConnectionSpec = serde_json::from_value(old).unwrap();
        assert!(old.auto.is_empty() && old.validate().is_ok());
        // a choice cannot be automatic, nor can anything of a template without automatic values
        let mut cols = spec.clone();
        cols.auto = vec!["bolts.cols".into()];
        assert!(cols.validate().unwrap_err().contains("bolts.cols"));
        let splice: ConnectionSpec = serde_json::from_value(serde_json::json!({
            "template": "welded_splice", "auto": ["stagger"]}))
        .unwrap();
        assert!(splice.validate().is_err());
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
