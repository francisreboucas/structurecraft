//! Parametric steel sections (RFC 0003): sections given by their dimensions rather than by a
//! catalog row. Dimensions are in metres, rounded to 0.1 mm when stored so that equal sections
//! compare equal. The designation ("PS 500x250x8x16") is derived from the dimensions and can be
//! parsed back, as a convenience for typed input; the model stores the dimensions.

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
}

/// Largest accepted dimension (m): anything larger is a units mistake.
const MAX_DIM: f64 = 5.0;

/// Rounds a length in metres to 0.1 mm.
fn round(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}

/// A length in metres written in millimetres without trailing zeros ("6.3", "500").
fn mm(v: f64) -> String {
    let s = format!("{:.1}", v * 1000.0);
    s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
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
        }
    }

    /// The dimensions in designation order (m).
    pub fn dims(&self) -> Vec<f64> {
        match *self {
            Self::WeldedI { d, bf, tw, tf } => vec![d, bf, tw, tf],
            Self::Rhs { h, b, t } => vec![h, b, t],
            Self::Chs { d, t } => vec![d, t],
            Self::FlatBar { b, t } => vec![b, t],
            Self::RoundBar { d } => vec![d],
        }
    }

    /// The same section with every dimension rounded to 0.1 mm.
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
        let ok = match *self {
            Self::WeldedI { d, bf, tw, tf } => 2.0 * tf < d && tw < bf,
            Self::Rhs { h, b, t } => 2.0 * t < h.min(b),
            Self::Chs { d, t } => 2.0 * t < d,
            Self::FlatBar { .. } | Self::RoundBar { .. } => true,
        };
        if ok {
            Ok(())
        } else {
            Err(format!(
                "{self}: the thicknesses do not fit in the section ({})",
                match self {
                    Self::WeldedI { .. } => "needs 2·tf < d and tw < bf",
                    Self::Rhs { .. } => "needs 2·t < the smaller side",
                    _ => "needs 2·t < d",
                }
            ))
        }
    }

    /// Parses a designation: "PS 500x250x8x16", "RHS200*100*8", "SHS 150x6", "CHS 168,3x6,4",
    /// "FB 100x12.5", "RB 25" (mm; separators x, X, ×, *; comma or point decimals). Returns
    /// `None` when the text is not a parametric designation.
    pub fn parse(text: &str) -> Option<Self> {
        let t = text.trim().to_ascii_uppercase().replace('×', "X");
        let split = t.find(|c: char| c.is_ascii_digit())?;
        let (prefix, rest) = t.split_at(split);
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
        let s = match (prefix.trim(), nums.as_slice()) {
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
            _ => return None,
        };
        Some(s.normalized())
    }
}

impl fmt::Display for ParametricSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let dims: Vec<String> = self.dims().into_iter().map(mm).collect();
        write!(f, "{} {}", self.prefix(), dims.join("x"))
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
