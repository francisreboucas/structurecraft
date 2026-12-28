//! Parametric steel sections (RFC 0003): sections given by their dimensions rather than by a
//! catalog row. Dimensions are in metres, rounded to 0.1 mm (0.01 mm in cold-formed sections, whose
//! sheets are 2.65 or 4.75 mm thick) when stored so that equal sections compare equal. The
//! designation ("PS 500x250x8x16") is derived from the dimensions and can be parsed back, as a
//! convenience for typed input; the model stores the dimensions.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A section defined by its dimensions (m).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "family", rename_all = "snake_case")]
pub enum ParametricSection {
    /// Doubly symmetric built-up (welded) I: depth, flange width, web and flange thickness.
    WeldedI { d: f64, bf: f64, tw: f64, tf: f64 },
    /// Rectangular or square hollow section: height, width, wall thickness (sharp corners).
    Rhs { h: f64, b: f64, t: f64 },
    /// Circular hollow section: outside diameter, wall thickness.
    Chs { d: f64, t: f64 },
    /// Flat bar (plate strip): width and thickness; the width is the depth at rotation 0.
    FlatBar { b: f64, t: f64 },
    /// Solid round bar.
    RoundBar { d: f64 },
    /// Cold-formed channel (RFC 0020): depth, flange width, thickness and inner corner radius.
    Channel { h: f64, b: f64, t: f64, r: f64 },
    /// Cold-formed lipped channel (RFC 0020): depth, flange width, lip, thickness and inner corner
    /// radius.
    LippedChannel {
        h: f64,
        b: f64,
        d: f64,
        t: f64,
        r: f64,
    },
}

/// Largest accepted dimension (m): anything larger is a units mistake.
const MAX_DIM: f64 = 5.0;

/// Rounds a length in metres to 0.1 mm.
fn round(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}

/// Rounds a length in metres to 0.01 mm.
fn round_sheet(v: f64) -> f64 {
    (v * 1e5).round() / 1e5
}

/// A length in metres written in millimetres without trailing zeros ("6.3", "2.65", "500").
fn mm(v: f64) -> String {
    let s = format!("{:.2}", v * 1000.0);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Inner corner radius of a cold-formed section that does not give its own (m): the sheet
/// thickness up to 6.3 mm and 1.5 times it above, as in NBR 6355.
pub fn default_corner_radius(t: f64) -> f64 {
    round_sheet(if t <= 6.3e-3 + 1e-9 { t } else { 1.5 * t })
}

impl ParametricSection {
    /// Family prefix used in designations.
    pub fn prefix(&self) -> &'static str {
        match self {
            Self::WeldedI { .. } => "PS",
            Self::Rhs { .. } => "RHS",
            Self::Chs { .. } => "CHS",
            Self::FlatBar { .. } => "FB",
            Self::RoundBar { .. } => "RB",
            Self::Channel { .. } => "U",
            Self::LippedChannel { .. } => "Ue",
        }
    }

    /// The dimensions in designation order (m). The corner radius of cold-formed sections is not
    /// one of them: see [`Self::corner_radius`].
    pub fn dims(&self) -> Vec<f64> {
        match *self {
            Self::WeldedI { d, bf, tw, tf } => vec![d, bf, tw, tf],
            Self::Rhs { h, b, t } => vec![h, b, t],
            Self::Chs { d, t } => vec![d, t],
            Self::FlatBar { b, t } => vec![b, t],
            Self::RoundBar { d } => vec![d],
            Self::Channel { h, b, t, .. } => vec![h, b, t],
            Self::LippedChannel { h, b, d, t, .. } => vec![h, b, d, t],
        }
    }

    /// Inner corner radius (m) of the cold-formed sections.
    pub fn corner_radius(&self) -> Option<f64> {
        match *self {
            Self::Channel { r, .. } | Self::LippedChannel { r, .. } => Some(r),
            _ => None,
        }
    }

    /// The same section with every dimension rounded to 0.1 mm (0.01 mm when cold-formed).
    pub fn normalized(self) -> Self {
        match self {
            Self::WeldedI { d, bf, tw, tf } => Self::WeldedI {
                d: round(d),
                bf: round(bf),
                tw: round(tw),
                tf: round(tf),
            },
            Self::Rhs { h, b, t } => Self::Rhs {
                h: round(h),
                b: round(b),
                t: round(t),
            },
            Self::Chs { d, t } => Self::Chs {
                d: round(d),
                t: round(t),
            },
            Self::FlatBar { b, t } => Self::FlatBar {
                b: round(b),
                t: round(t),
            },
            Self::RoundBar { d } => Self::RoundBar { d: round(d) },
            Self::Channel { h, b, t, r } => Self::Channel {
                h: round_sheet(h),
                b: round_sheet(b),
                t: round_sheet(t),
                r: round_sheet(r),
            },
            Self::LippedChannel { h, b, d, t, r } => Self::LippedChannel {
                h: round_sheet(h),
                b: round_sheet(b),
                d: round_sheet(d),
                t: round_sheet(t),
                r: round_sheet(r),
            },
        }
    }

    /// Checks that the dimensions describe a real section; the message names the problem.
    pub fn validate(&self) -> Result<(), String> {
        let dims = self.dims();
        if dims.iter().any(|v| !v.is_finite() || *v <= 0.0) {
            return Err(format!("{self}: every dimension must be positive"));
        }
        if dims.iter().any(|v| *v > MAX_DIM) {
            return Err(format!("{self}: dimensions are in metres (at most 5 m)"));
        }
        if self
            .corner_radius()
            .is_some_and(|r| !r.is_finite() || r < 0.0)
        {
            return Err(format!("{self}: the corner radius must not be negative"));
        }
        let ok = match *self {
            Self::WeldedI { d, bf, tw, tf } => 2.0 * tf < d && tw < bf,
            Self::Rhs { h, b, t } => 2.0 * t < h.min(b),
            Self::Chs { d, t } => 2.0 * t < d,
            Self::FlatBar { .. } | Self::RoundBar { .. } => true,
            // every side keeps a flat part between its corners
            Self::Channel { h, b, t, r } => h > 2.0 * (r + t) && b > r + t,
            Self::LippedChannel { h, b, d, t, r } => {
                h.min(b) > 2.0 * (r + t) && d > r + t && 2.0 * d < h
            }
        };
        if ok {
            Ok(())
        } else {
            Err(format!(
                "{self}: the thicknesses do not fit in the section ({})",
                match self {
                    Self::WeldedI { .. } => "needs 2·tf < d and tw < bf",
                    Self::Rhs { .. } => "needs 2·t < the smaller side",
                    Self::Channel { .. } => "needs 2·(r + t) < h and r + t < b",
                    Self::LippedChannel { .. } =>
                        "needs 2·(r + t) < h and b, r + t < d and 2·d < h",
                    _ => "needs 2·t < d",
                }
            ))
        }
    }

    /// Parses a designation: "PS 500x250x8x16", "RHS200*100*8", "SHS 150x6", "CHS 168,3x6,4",
    /// "FB 100x12.5", "RB 25", "U 150x50x3", "Ue 200x75x25x2.65" (mm; separators x, X, ×, *; comma
    /// or point decimals). U and Ue take the inner corner radius at the end, "U 150x50x3 r4.5";
    /// without it, it is [`default_corner_radius`]. Returns `None` when the text is not a
    /// parametric designation.
    pub fn parse(text: &str) -> Option<Self> {
        let t = text.trim().to_ascii_uppercase().replace('×', "X");
        let split = t.find(|c: char| c.is_ascii_digit())?;
        let (prefix, rest) = t.split_at(split);
        let prefix = prefix.trim();
        let (rest, radius) = match rest.split_once('R') {
            Some((dims, r)) if matches!(prefix, "U" | "UE") => {
                let r = r.trim().replace(',', ".").parse::<f64>().ok()?;
                (dims, Some(r / 1000.0))
            }
            _ => (rest, None),
        };
        let nums: Vec<f64> = rest
            .split(['X', '*'])
            .map(|s| {
                s.trim()
                    .replace(',', ".")
                    .parse::<f64>()
                    .ok()
                    .map(|v| v / 1000.0)
            })
            .collect::<Option<_>>()?;
        let s = match (prefix, nums.as_slice()) {
            ("PS", [d, bf, tw, tf]) => Self::WeldedI {
                d: *d,
                bf: *bf,
                tw: *tw,
                tf: *tf,
            },
            ("RHS", [h, b, t]) => Self::Rhs {
                h: *h,
                b: *b,
                t: *t,
            },
            ("SHS", [b, t]) => Self::Rhs {
                h: *b,
                b: *b,
                t: *t,
            },
            ("SHS", [h, b, t]) if h == b => Self::Rhs {
                h: *h,
                b: *b,
                t: *t,
            },
            ("CHS", [d, t]) => Self::Chs { d: *d, t: *t },
            ("FB", [b, t]) => Self::FlatBar { b: *b, t: *t },
            ("RB", [d]) => Self::RoundBar { d: *d },
            ("U", [h, b, t]) => Self::Channel {
                h: *h,
                b: *b,
                t: *t,
                r: radius.unwrap_or_else(|| default_corner_radius(*t)),
            },
            ("UE", [h, b, d, t]) => Self::LippedChannel {
                h: *h,
                b: *b,
                d: *d,
                t: *t,
                r: radius.unwrap_or_else(|| default_corner_radius(*t)),
            },
            _ => return None,
        };
        Some(s.normalized())
    }
}

impl fmt::Display for ParametricSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let dims: Vec<String> = self.dims().into_iter().map(mm).collect();
        write!(f, "{} {}", self.prefix(), dims.join("x"))?;
        match *self {
            // two sections that differ only in the radius need different names
            Self::Channel { t, r, .. } | Self::LippedChannel { t, r, .. }
                if (r - default_corner_radius(t)).abs() > 5e-6 =>
            {
                write!(f, " r{}", mm(r))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ParametricSection as P;

    #[test]
    fn designation_round_trips() {
        let s = P::WeldedI {
            d: 0.5,
            bf: 0.25,
            tw: 0.008,
            tf: 0.016,
        };
        assert_eq!(s.to_string(), "PS 500x250x8x16");
        assert_eq!(P::parse("ps500*250*8*16"), Some(s));
        assert_eq!(
            P::parse("CHS 168,3 × 6,4").unwrap().to_string(),
            "CHS 168.3x6.4"
        );
        assert_eq!(P::parse("SHS 150x6").unwrap().to_string(), "RHS 150x150x6");
        assert_eq!(P::parse("RB 25").unwrap().to_string(), "RB 25");
        assert_eq!(P::parse("W250x25.3"), None);
        assert_eq!(P::parse("RHS 200x100"), None);
    }

    /// RFC 0020: sheets of 2.65 mm keep their thickness, the radius follows NBR 6355 unless the
    /// designation gives another, and then the name says so.
    #[test]
    fn cold_formed_designations_round_trip() {
        let s = P::parse("Ue 200 × 75 × 25 × 2,65").unwrap();
        assert_eq!(
            s,
            P::LippedChannel {
                h: 0.2,
                b: 0.075,
                d: 0.025,
                t: 0.00265,
                r: 0.00265
            }
        );
        assert_eq!(s.to_string(), "Ue 200x75x25x2.65");
        assert_eq!(P::parse("U 200x75x8").unwrap().corner_radius(), Some(0.012));
        for text in ["U 150x50x3", "Ue 200x75x25x2.65 r4", "U 200x75x8 r8"] {
            let s = P::parse(text).unwrap();
            assert_eq!(s.to_string(), text);
            assert_eq!(P::parse(&s.to_string()), Some(s));
            assert!(s.validate().is_ok(), "{text}");
        }
        assert_eq!(P::parse("U 150x50x3 r3").unwrap().to_string(), "U 150x50x3");
        // lip shorter than the corner, lips that meet, flange without a flat part
        for text in [
            "Ue 200x75x5x3",
            "Ue 50x40x25x1.5",
            "U 100x10x5",
            "Ue 200x75x25x3 r40",
        ] {
            assert!(P::parse(text).unwrap().validate().is_err(), "{text}");
        }
        assert_eq!(P::parse("Ue 200x75x25"), None);
    }

    #[test]
    fn rounding_makes_equal_sections_equal() {
        let a = P::FlatBar { b: 0.1, t: 0.0125 }.normalized();
        let b = P::FlatBar {
            b: 0.100_000_3,
            t: 0.012_499_8,
        }
        .normalized();
        assert_eq!(a, b);
    }

    #[test]
    fn validation_refuses_impossible_sections() {
        assert!(P::parse("PS 500x250x8x16").unwrap().validate().is_ok());
        assert!(P::parse("PS 30x250x8x16").unwrap().validate().is_err());
        assert!(P::parse("RHS 100x50x30").unwrap().validate().is_err());
        assert!(P::Chs { d: 0.1, t: 0.0 }.validate().is_err());
        assert!(P::RoundBar { d: 25.0 }.validate().is_err());
    }
}
