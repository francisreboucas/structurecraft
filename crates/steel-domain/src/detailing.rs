//! Detailing tables (RFC 0010 §5): the numbers a detailer uses to lay out a connection, per
//! bolt system. They live in catalog files of `kind = "detailing"` (the environments' `detailing-*.toml`,
//! id `inch` or `metric`), so a fabricator's own comes with an environment of its own.
//!
//! The minimum distances stay the codes' (the checks verify them); these are the defaults the
//! component panel proposes.

use serde::{Deserialize, Serialize};

use crate::catalog::{BOLT_TOLERANCE, CatalogFile, CatalogKind, catalogs};
use crate::fasteners::BoltSystem;

/// The defaults for one bolt diameter, mm.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DetailSize {
    /// Bolt diameter.
    pub d: f64,
    /// Bolt pitch (centre to centre).
    pub pitch: f64,
    /// Smallest edge distance to a rolled or cut edge (the codes' minimum, for reference).
    pub edge_min: f64,
    /// Default edge and end distance.
    pub edge: f64,
    /// Gauge of end plates (between the two bolt columns).
    pub gauge: f64,
    /// Default plate thickness of shear tabs and end plates.
    pub plate: f64,
    /// Clip angle leg and thickness.
    pub angle_leg: f64,
    pub angle_t: f64,
}

/// The usual gauge of an angle leg (distance from the heel to the bolt line) and the largest
/// bolt it takes, mm.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AngleGauge {
    pub leg: f64,
    pub gauge: f64,
    pub max_bolt: f64,
}

/// Clearances and placement rules, mm.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DetailRules {
    /// First bolt below the top of a supported beam.
    pub first_hole: f64,
    /// Clear distance kept below the top flange (and above the bottom one) of a supported
    /// beam's web when its bolt rows are laid out.
    pub top_clearance: f64,
    /// Beam end to the face of its support.
    pub end_clearance: f64,
    /// Cope: horizontal clearance to the supporting flange's edge and vertical one below its
    /// fillet; depth and length rounded up to `cope_round`; corner radius.
    pub cope_horizontal: f64,
    pub cope_vertical: f64,
    pub cope_round: f64,
    pub cope_radius: f64,
    /// Weld access holes: length max(`access_length_tw`·tw, `access_length`), height
    /// max(tw, `access_height`), radius.
    pub access_length_tw: f64,
    pub access_length: f64,
    pub access_height: f64,
    pub access_radius: f64,
    /// Gap between the members' ends of a splice, unless the connection sets one.
    #[serde(default = "default_splice_gap")]
    pub splice_gap: f64,
    /// Anchor rod embedment in diameters, unless the connection sets one.
    #[serde(default = "default_embedment_diameters")]
    pub embedment_diameters: f64,
    /// Lever of a shear tab or clip angle (support face to the bolt line), unless the
    /// connection sets one.
    #[serde(default = "default_lever")]
    pub lever: f64,
    /// Hole clearance over the bolt diameter in the net sections of a preliminary design.
    #[serde(default = "default_hole_clearance")]
    pub hole_clearance: f64,
}

fn default_splice_gap() -> f64 {
    10.0
}
fn default_embedment_diameters() -> f64 {
    12.0
}
fn default_lever() -> f64 {
    50.0
}
fn default_hole_clearance() -> f64 {
    2.0
}

impl Default for DetailRules {
    fn default() -> Self {
        DetailRules {
            first_hole: 75.0,
            top_clearance: 10.0,
            end_clearance: 12.0,
            cope_horizontal: 12.0,
            cope_vertical: 6.0,
            cope_round: 5.0,
            cope_radius: 13.0,
            access_length_tw: 1.5,
            access_length: 38.0,
            access_height: 19.0,
            access_radius: 10.0,
            splice_gap: default_splice_gap(),
            embedment_diameters: default_embedment_diameters(),
            lever: default_lever(),
            hole_clearance: default_hole_clearance(),
        }
    }
}

/// One loaded detailing table.
#[derive(Debug, Clone, Copy)]
pub struct DetailingTable {
    file: &'static CatalogFile,
}

impl DetailingTable {
    pub fn id(&self) -> &'static str {
        &self.file.id
    }
    pub fn name(&self) -> &'static str {
        &self.file.name
    }
    pub fn status(&self) -> &'static str {
        &self.file.status
    }
    pub fn sizes(&self) -> &'static [DetailSize] {
        &self.file.detail_sizes
    }
    pub fn angles(&self) -> &'static [AngleGauge] {
        &self.file.angles
    }
    pub fn rules(&self) -> DetailRules {
        self.file.rules.unwrap_or_default()
    }

    /// The row of diameter `d` (m), or the nearest one.
    pub fn size(&self, d: f64) -> Option<&'static DetailSize> {
        let mm = d * 1000.0;
        self.sizes()
            .iter()
            .find(|r| (r.d - mm).abs() <= BOLT_TOLERANCE * 1000.0)
            .or_else(|| {
                self.sizes()
                    .iter()
                    .min_by(|a, b| (a.d - mm).abs().total_cmp(&(b.d - mm).abs()))
            })
    }

    /// The diameters it has rows for (m), ascending.
    pub fn diameters(&self) -> Vec<f64> {
        self.sizes().iter().map(|r| r.d * 1e-3).collect()
    }

    /// The gauge of an angle leg (m) and the largest bolt it takes (m): the row of the leg, or
    /// the largest row not longer than it; `None` for a leg shorter than every row.
    pub fn angle(&self, leg: f64) -> Option<(f64, f64)> {
        let mm = leg * 1000.0 + 1.0;
        self.angles()
            .iter()
            .filter(|a| a.leg <= mm)
            .max_by(|a, b| a.leg.total_cmp(&b.leg))
            .map(|a| (a.gauge * 1e-3, a.max_bolt * 1e-3))
    }

    /// How many bolt rows a supported beam's web takes (RFC 0010 §5.2): the clear web depth
    /// `d − 2·(tf + r) − 2·top_clearance` filled at the pitch of diameter `bolt`, the two end
    /// bolts at the edge distance from the plate's ends; at least two. All lengths in m.
    pub fn rows(&self, d: f64, tf: f64, r: f64, bolt: f64) -> u32 {
        let Some(z) = self.size(bolt) else { return 2 };
        let rules = self.rules();
        let clear = d - 2.0 * (tf + r) - 2.0 * rules.top_clearance * 1e-3;
        let (edge, pitch) = (z.edge * 1e-3, z.pitch * 1e-3);
        let n = ((clear - 2.0 * edge) / pitch + 1e-9).floor();
        if n.is_finite() && n >= 1.0 {
            (n as u32 + 1).max(2)
        } else {
            2
        }
    }
}

/// The detailing table of a bolt system (the last loaded wins, so a user's file replaces the
/// built-in one).
pub fn table(system: BoltSystem) -> Option<DetailingTable> {
    let id = match system {
        BoltSystem::Inch => "inch",
        BoltSystem::Metric => "metric",
    };
    catalogs()
        .iter()
        .rev()
        .find(|c| c.kind == CatalogKind::Detailing && c.id == id)
        .map(|file| DetailingTable { file })
}

/// The rules of the detailing table of bolt diameter `d`'s system (m), else the defaults.
pub fn rules_of(d: f64) -> DetailRules {
    table(BoltSystem::of(d))
        .map(|t| t.rules())
        .unwrap_or_default()
}

/// Checks a detailing file's rows (called by the catalog parser).
pub(crate) fn validate(c: &CatalogFile) -> Result<(), String> {
    if c.format < 2 || c.id.is_empty() || c.detail_sizes.is_empty() {
        return Err("a detailing table needs format 2, an id and sizes".into());
    }
    let pos = |v: f64| v.is_finite() && v > 0.0;
    for z in &c.detail_sizes {
        let who = format!("{} d = {}", c.id, z.d);
        if ![
            z.d,
            z.pitch,
            z.edge_min,
            z.edge,
            z.gauge,
            z.plate,
            z.angle_leg,
            z.angle_t,
        ]
        .into_iter()
        .all(pos)
        {
            return Err(format!("{who}: every size must be positive (mm)"));
        }
        if z.edge < z.edge_min || z.pitch < 2.0 * z.d {
            return Err(format!(
                "{who}: the edge must not be below edge_min, nor the pitch below 2·d"
            ));
        }
    }
    if c.detail_sizes.windows(2).any(|w| w[1].d <= w[0].d) {
        return Err(format!("{}: sizes must be ascending in d", c.id));
    }
    for a in &c.angles {
        if ![a.leg, a.gauge, a.max_bolt].into_iter().all(pos) || a.gauge >= a.leg {
            return Err(format!(
                "{} angle {}: sizes must be positive, the gauge inside the leg",
                c.id, a.leg
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 0010 §5.2: 3/4" bolts at 75 mm with 35 mm edges give 2 rows for a W200 and a W250,
    /// 3 for a W310, 4 for a W410, 5 for a W460, 6 for a W530 and 7 for a W610.
    #[test]
    fn rows_fill_the_web() {
        let t = table(BoltSystem::Inch).unwrap();
        // (d, tf, r) of typical W shapes, m
        for (d, tf, r, rows) in [
            (0.203, 0.011, 0.010, 2),
            (0.257, 0.013, 0.010, 2),
            (0.310, 0.010, 0.010, 3),
            (0.410, 0.014, 0.010, 4),
            (0.460, 0.015, 0.010, 5),
            (0.530, 0.016, 0.013, 6),
            (0.610, 0.019, 0.013, 7),
        ] {
            assert_eq!(t.rows(d, tf, r, 0.01905), rows, "d = {d}");
        }
    }

    #[test]
    fn both_systems_have_a_table() {
        let inch = table(BoltSystem::Inch).unwrap();
        let metric = table(BoltSystem::Metric).unwrap();
        let z = inch.size(0.01905).unwrap();
        assert_eq!((z.pitch, z.edge), (75.0, 35.0));
        let m = metric.size(0.020).unwrap();
        assert_eq!((m.pitch, m.edge, m.gauge), (70.0, 35.0, 100.0));
        // the nearest row for a size without one
        assert_eq!(metric.size(0.021).unwrap().d, 20.0);
        // a 3" (76 mm) leg: 45 mm gauge, up to 3/4"
        let (g, max) = inch.angle(0.0762).unwrap();
        assert!((g - 0.045).abs() < 1e-9 && (max - 0.01905).abs() < 1e-9);
        assert!(inch.angle(0.03).is_none());
    }
}
