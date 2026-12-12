//! Welds (RFC 0010 §4): fillet welds on one or both sides, all round or intermittent, shop or
//! site; complete and partial joint penetration welds with their groove preparation. The
//! connection templates store a [`Weld`]; the checks read its effective area, the 3D view and
//! the bill of materials its leg, length and cross-section.

use serde::{Deserialize, Serialize};

/// Which sides of the welded part a fillet runs along.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeldSides {
    One,
    #[default]
    Both,
}

impl WeldSides {
    pub fn count(self) -> u32 {
        match self {
            WeldSides::One => 1,
            WeldSides::Both => 2,
        }
    }
}

/// An intermittent fillet: segments of `length` every `pitch` (from one segment's start to the
/// next), staggered between the two sides or facing each other (m).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Intermittent {
    pub length: f64,
    pub pitch: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub staggered: bool,
}

impl Intermittent {
    /// The segments along a line of length `l`, as (start, end) from its start: as many as fit,
    /// the pattern centred on the line.
    pub fn segments(&self, l: f64) -> Vec<(f64, f64)> {
        if self.length <= 0.0 || self.pitch < self.length || l < self.length {
            return vec![(0.0, l.max(0.0))];
        }
        let n = ((l - self.length) / self.pitch + 1e-9).floor() as usize + 1;
        let used = (n - 1) as f64 * self.pitch + self.length;
        let start = (l - used) / 2.0;
        (0..n)
            .map(|i| {
                let a = start + i as f64 * self.pitch;
                (a, a + self.length)
            })
            .collect()
    }

    /// The welded length over a line of length `l`.
    pub fn welded(&self, l: f64) -> f64 {
        self.segments(l).iter().map(|(a, b)| b - a).sum()
    }
}

/// The shape of a groove.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrooveShape {
    /// One part bevelled from one face.
    #[default]
    SingleBevel,
    /// Both parts bevelled from one face.
    SingleV,
    /// One part bevelled from both faces (K).
    DoubleBevel,
    /// Both parts bevelled from both faces (X).
    DoubleV,
    /// Square edges with a gap (thin parts).
    Square,
}

/// A groove preparation; lengths in m, the angle in radians.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GroovePrep {
    #[serde(default)]
    pub shape: GrooveShape,
    /// The groove angle: 45° for a bevel, 60° for a V by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
    #[serde(default = "default_gap")]
    pub root_gap: f64,
    #[serde(default)]
    pub root_face: f64,
    /// A backing bar under the root.
    #[serde(default, skip_serializing_if = "is_false")]
    pub backing: bool,
}

fn default_gap() -> f64 {
    0.003
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Height of the cap (reinforcement) drawn and billed over a groove weld (m).
pub const GROOVE_CAP: f64 = 0.0015;

impl Default for GroovePrep {
    fn default() -> Self {
        GroovePrep {
            shape: GrooveShape::SingleBevel,
            angle: None,
            root_gap: default_gap(),
            root_face: 0.0,
            backing: false,
        }
    }
}

impl GroovePrep {
    pub fn of(shape: GrooveShape) -> GroovePrep {
        GroovePrep {
            shape,
            ..GroovePrep::default()
        }
    }

    /// The groove angle (rad).
    pub fn angle(&self) -> f64 {
        self.angle.unwrap_or(match self.shape {
            GrooveShape::SingleBevel | GrooveShape::DoubleBevel => 45f64.to_radians(),
            GrooveShape::SingleV | GrooveShape::DoubleV => 60f64.to_radians(),
            GrooveShape::Square => 0.0,
        })
    }

    /// The groove's opening across the parts at the faces, for a part `t` thick welded through
    /// `depth` of it (m): the gap plus the bevels' widths.
    pub fn opening(&self, depth: f64) -> f64 {
        let a = self.angle();
        let bevel = (depth - self.root_face).max(0.0);
        let per_face = match self.shape {
            GrooveShape::SingleBevel => bevel * a.tan(),
            GrooveShape::SingleV => 2.0 * bevel * (a / 2.0).tan(),
            GrooveShape::DoubleBevel => bevel / 2.0 * a.tan(),
            GrooveShape::DoubleV => bevel * (a / 2.0).tan(),
            GrooveShape::Square => 0.0,
        };
        self.root_gap + per_face
    }

    /// The groove's cross-section filled by weld metal through `depth` of the part (m²),
    /// cap included.
    pub fn area(&self, depth: f64) -> f64 {
        let gap = self.root_gap * depth;
        let a = self.angle();
        let b = (depth - self.root_face).max(0.0);
        let bevels = match self.shape {
            GrooveShape::SingleBevel => b * b * a.tan() / 2.0,
            GrooveShape::SingleV => b * b * (a / 2.0).tan(),
            GrooveShape::DoubleBevel => 2.0 * (b / 2.0) * (b / 2.0) * a.tan() / 2.0,
            GrooveShape::DoubleV => 2.0 * (b / 2.0) * (b / 2.0) * (a / 2.0).tan(),
            GrooveShape::Square => 0.0,
        };
        let faces = match self.shape {
            GrooveShape::DoubleBevel | GrooveShape::DoubleV => 2.0,
            _ => 1.0,
        };
        gap + bevels + faces * GROOVE_CAP * self.opening(depth)
    }
}

/// A weld of a connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Weld {
    Fillet {
        /// Effective throat a (m).
        throat: f64,
        /// Length of each weld line (m).
        length: f64,
        /// One or both sides of the welded part; the template's default (both) when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sides: Option<WeldSides>,
        /// All round the welded part.
        #[serde(default, skip_serializing_if = "is_false")]
        around: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        intermittent: Option<Intermittent>,
        /// A field (site) weld.
        #[serde(default, skip_serializing_if = "is_false")]
        site: bool,
    },
    FullPenetration {
        length: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prep: Option<GroovePrep>,
        #[serde(default, skip_serializing_if = "is_false")]
        site: bool,
    },
    PartialPenetration {
        /// Effective throat (m).
        throat: f64,
        length: f64,
        #[serde(default)]
        prep: GroovePrep,
        #[serde(default, skip_serializing_if = "is_false")]
        site: bool,
    },
}

impl Weld {
    /// A fillet of throat `a` along `length` on both sides, as the templates' defaults.
    pub fn fillet(a: f64, length: f64) -> Weld {
        Weld::Fillet {
            throat: a,
            length,
            sides: None,
            around: false,
            intermittent: None,
            site: false,
        }
    }

    pub fn length(&self) -> f64 {
        match self {
            Weld::Fillet { length, .. }
            | Weld::FullPenetration { length, .. }
            | Weld::PartialPenetration { length, .. } => *length,
        }
    }

    pub fn site(&self) -> bool {
        match self {
            Weld::Fillet { site, .. }
            | Weld::FullPenetration { site, .. }
            | Weld::PartialPenetration { site, .. } => *site,
        }
    }

    /// The effective throat of a fillet or partial penetration weld.
    pub fn throat(&self) -> Option<f64> {
        match self {
            Weld::Fillet { throat, .. } | Weld::PartialPenetration { throat, .. } => Some(*throat),
            Weld::FullPenetration { .. } => None,
        }
    }

    /// The leg of an equal-leg fillet (a·√2), what drawings and bills show.
    pub fn leg(&self) -> Option<f64> {
        match self {
            Weld::Fillet { throat, .. } => Some(throat * std::f64::consts::SQRT_2),
            _ => None,
        }
    }

    /// Sides welded (fillets; a groove weld goes through, one line).
    pub fn sides(&self) -> WeldSides {
        match self {
            Weld::Fillet { sides, .. } => sides.unwrap_or_default(),
            _ => WeldSides::One,
        }
    }

    /// The welded length of one line (intermittent welds count their segments only).
    pub fn welded_length(&self) -> f64 {
        match self {
            Weld::Fillet {
                length,
                intermittent: Some(i),
                ..
            } => i.welded(*length),
            w => w.length(),
        }
    }

    /// The effective area of a fillet or partial penetration weld group: throat × welded
    /// length × lines (m²). `None` for complete penetration welds, which are as strong as the
    /// part.
    pub fn effective_area(&self) -> Option<f64> {
        let lines = self.sides().count() as f64;
        self.throat().map(|a| a * self.welded_length() * lines)
    }

    /// Whether the geometry is valid: positive sizes, segments shorter than their pitch.
    pub fn is_valid(&self) -> bool {
        let pos = |v: f64| v.is_finite() && v > 0.0;
        let prep_ok = |p: &GroovePrep| {
            p.root_gap >= 0.0
                && p.root_face >= 0.0
                && p.angle
                    .is_none_or(|a| (0.0..std::f64::consts::FRAC_PI_2).contains(&a))
        };
        match self {
            Weld::Fillet {
                throat,
                length,
                intermittent,
                ..
            } => {
                pos(*throat)
                    && pos(*length)
                    && intermittent.is_none_or(|i| pos(i.length) && i.pitch >= i.length)
            }
            Weld::FullPenetration { length, prep, .. } => {
                pos(*length) && prep.as_ref().is_none_or(prep_ok)
            }
            Weld::PartialPenetration {
                throat,
                length,
                prep,
                ..
            } => pos(*throat) && pos(*length) && prep_ok(prep),
        }
    }
}

/// Density of steel weld metal (kg/m³).
pub const WELD_DENSITY: f64 = crate::material::DENSITY;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_welds_read_as_both_sided_fillets() {
        let w: Weld =
            serde_json::from_str(r#"{"type": "fillet", "throat": 0.005, "length": 0.2}"#).unwrap();
        assert_eq!(w, Weld::fillet(0.005, 0.2));
        assert!((w.effective_area().unwrap() - 2.0 * 0.005 * 0.2).abs() < 1e-12);
        assert!((w.leg().unwrap() - 0.005 * 2f64.sqrt()).abs() < 1e-12);
        // written as before
        assert_eq!(
            serde_json::to_value(&w).unwrap(),
            serde_json::json!({"type": "fillet", "throat": 0.005, "length": 0.2})
        );
    }

    #[test]
    fn one_side_halves_the_area_and_intermittent_welds_count_their_segments() {
        let one: Weld = serde_json::from_str(
            r#"{"type": "fillet", "throat": 0.005, "length": 0.2, "sides": "one"}"#,
        )
        .unwrap();
        assert!((one.effective_area().unwrap() - 0.005 * 0.2).abs() < 1e-12);
        // 50 mm every 150 mm over 450 mm: 3 segments, centred
        let i = Intermittent {
            length: 0.05,
            pitch: 0.15,
            staggered: false,
        };
        let s = i.segments(0.45);
        assert_eq!(s.len(), 3);
        assert!((s[0].0 - 0.05).abs() < 1e-12 && (s[2].1 - 0.40).abs() < 1e-12);
        assert!((i.welded(0.45) - 0.15).abs() < 1e-12);
    }

    #[test]
    fn groove_areas() {
        // single bevel 45°, 3 mm gap, 16 mm plate: 3·16 + 16²/2 = 176 mm², plus the cap
        let p = GroovePrep::default();
        let a = p.area(0.016) * 1e6;
        let cap = GROOVE_CAP * p.opening(0.016) * 1e6;
        assert!((a - 176.0 - cap).abs() < 1e-6, "{a}");
        assert!((p.opening(0.016) - 0.019).abs() < 1e-12);
        let w: Weld = serde_json::from_str(
            r#"{"type": "partial_penetration", "throat": 0.006, "length": 0.3,
                "prep": {"shape": "single_v"}}"#,
        )
        .unwrap();
        assert!(w.is_valid());
        assert!((w.effective_area().unwrap() - 0.006 * 0.3).abs() < 1e-12);
    }
}
