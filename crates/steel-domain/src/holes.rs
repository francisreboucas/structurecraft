//! Bolt holes (RFC 0010): the hole types and their sizes by design code. One function,
//! [`size`], gives the hole the checks, the 3D geometry and the shop drawings all use.
//!
//! The values are the nominal hole sizes of the codes' tables, transcribed for illustration:
//! ABNT NBR 8800:2008 Table 12, AISC 360 Tables J3.3 and J3.3M, EN 1090-2 Table 11 (IS 800
//! follows the same clearances). They must be checked against the code texts before the
//! geometry is used for fabrication.

use serde::{Deserialize, Serialize};

/// Which way a slotted hole runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotDirection {
    /// Along the member's axis (up the member when the bolt itself runs along the axis).
    #[default]
    Along,
    /// Across it, square to the axis and to the bolt.
    Across,
}

/// The kind of hole a bolt group is punched with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HoleType {
    #[default]
    Standard,
    Oversized,
    ShortSlot {
        #[serde(default)]
        direction: SlotDirection,
    },
    LongSlot {
        #[serde(default)]
        direction: SlotDirection,
    },
}

impl HoleType {
    /// The slot's direction, for slotted holes.
    pub fn slot(&self) -> Option<SlotDirection> {
        match self {
            HoleType::ShortSlot { direction } | HoleType::LongSlot { direction } => {
                Some(*direction)
            }
            HoleType::Standard | HoleType::Oversized => None,
        }
    }
}

/// Whose hole table applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HoleCode {
    /// ABNT NBR 8800 (Brazil).
    Nbr8800,
    /// AISC 360 (inch bolts by Table J3.3, metric by J3.3M).
    Aisc360,
    /// EN 1090-2, also used with EN 1993-1-8 and IS 800.
    En1090,
}

/// A hole's size (m): `width` across it and `length` along its slot (equal for round holes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HoleSize {
    pub width: f64,
    pub length: f64,
}

impl HoleSize {
    pub fn is_round(&self) -> bool {
        (self.length - self.width).abs() < 1e-9
    }
}

const INCH: f64 = 0.0254;

/// Whether `d` (m) is an inch size: a whole number of sixteenths of an inch.
pub fn is_inch(d: f64) -> bool {
    let n = d / (INCH / 16.0);
    n > 0.5 && (n - n.round()).abs() < 0.01
}

/// The hole for a bolt of nominal diameter `d` (m) of the given type, by `code`'s table.
pub fn size(code: HoleCode, d: f64, hole: &HoleType) -> HoleSize {
    let mm = d * 1000.0;
    // (standard, oversized, short slot length, long slot length) in mm
    let (std, over, short, long) = match code {
        HoleCode::Nbr8800 if is_inch(d) => inch(d),
        HoleCode::Nbr8800 => {
            let std = mm + 1.5;
            if mm <= 24.0 + 1e-6 {
                (std, mm + 5.0, mm + 6.0, 2.5 * mm)
            } else if mm <= 27.0 + 1e-6 {
                (std, mm + 6.0, mm + 8.0, 2.5 * mm)
            } else {
                (std, mm + 8.0, mm + 9.5, 2.5 * mm)
            }
        }
        HoleCode::Aisc360 if is_inch(d) => inch(d),
        HoleCode::Aisc360 => {
            // Table J3.3M
            let (s, o, sl) = match mm.round() as i64 {
                ..=20 => (mm + 2.0, mm + 4.0, mm + 6.0),
                21..=22 => (mm + 2.0, mm + 6.0, mm + 8.0),
                23..=24 => (mm + 3.0, mm + 6.0, mm + 8.0),
                25..=27 => (mm + 3.0, mm + 8.0, mm + 10.0),
                _ => (mm + 3.0, mm + 8.0, mm + 10.0),
            };
            (s, o, sl, 2.5 * mm)
        }
        HoleCode::En1090 => {
            let (s, o, sl) = match mm.round() as i64 {
                ..=14 => (mm + 1.0, mm + 3.0, mm + 4.0),
                15..=22 => (mm + 2.0, mm + 4.0, mm + 6.0),
                23..=24 => (mm + 2.0, mm + 6.0, mm + 8.0),
                _ => (mm + 3.0, mm + 8.0, mm + 10.0),
            };
            (s, o, sl, 2.5 * mm)
        }
    };
    let (width, length) = match hole {
        HoleType::Standard => (std, std),
        HoleType::Oversized => (over, over),
        HoleType::ShortSlot { .. } => (std, short.max(std)),
        HoleType::LongSlot { .. } => (std, long.max(std)),
    };
    HoleSize {
        width: width / 1000.0,
        length: length / 1000.0,
    }
}

/// Inch bolts (AISC 360 Table J3.3, which NBR 8800 Table 12 repeats for inch bolts), mm.
fn inch(d: f64) -> (f64, f64, f64, f64) {
    let i = |x: f64| x * 25.4;
    let din = d / INCH;
    let (std, over, short) = if din <= 0.875 + 1e-6 {
        (din + 1.0 / 16.0, din + 3.0 / 16.0, din + 1.0 / 4.0)
    } else if din <= 1.0 + 1e-6 {
        (din + 1.0 / 8.0, din + 1.0 / 4.0, din + 5.0 / 16.0)
    } else {
        (din + 1.0 / 8.0, din + 5.0 / 16.0, din + 3.0 / 8.0)
    };
    (i(std), i(over), i(short), i(2.5 * din))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mm(s: HoleSize) -> (f64, f64) {
        (
            (s.width * 1e4).round() / 10.0,
            (s.length * 1e4).round() / 10.0,
        )
    }

    #[test]
    fn inch_sizes_are_recognised() {
        assert!(is_inch(0.01905));
        assert!(is_inch(0.015875));
        assert!(is_inch(0.0254));
        assert!(!is_inch(0.016));
        assert!(!is_inch(0.020));
        assert!(!is_inch(0.024));
    }

    #[test]
    fn standard_holes_by_code() {
        let s = |c, d| mm(size(c, d, &HoleType::Standard)).0;
        assert_eq!(s(HoleCode::Nbr8800, 0.020), 21.5);
        assert_eq!(s(HoleCode::Nbr8800, 0.01905), 20.6); // 3/4" + 1/16"
        assert_eq!(s(HoleCode::Aisc360, 0.01905), 20.6);
        assert_eq!(s(HoleCode::Aisc360, 0.0254), 28.6); // 1" + 1/8"
        assert_eq!(s(HoleCode::Aisc360, 0.020), 22.0);
        assert_eq!(s(HoleCode::Aisc360, 0.024), 27.0);
        assert_eq!(s(HoleCode::En1090, 0.012), 13.0);
        assert_eq!(s(HoleCode::En1090, 0.020), 22.0);
        assert_eq!(s(HoleCode::En1090, 0.030), 33.0);
    }

    #[test]
    fn oversized_and_slotted_holes() {
        let along = SlotDirection::Along;
        assert_eq!(
            mm(size(HoleCode::Nbr8800, 0.020, &HoleType::Oversized)),
            (25.0, 25.0)
        );
        assert_eq!(
            mm(size(
                HoleCode::Nbr8800,
                0.020,
                &HoleType::ShortSlot { direction: along }
            )),
            (21.5, 26.0)
        );
        assert_eq!(
            mm(size(
                HoleCode::Nbr8800,
                0.020,
                &HoleType::LongSlot { direction: along }
            )),
            (21.5, 50.0)
        );
        // 3/4": 13/16" × 1"
        assert_eq!(
            mm(size(
                HoleCode::Aisc360,
                0.01905,
                &HoleType::ShortSlot { direction: along }
            )),
            (20.6, 25.4)
        );
        assert!(size(HoleCode::En1090, 0.016, &HoleType::Standard).is_round());
    }

    #[test]
    fn hole_types_read_and_write_as_tagged_json() {
        let h: HoleType =
            serde_json::from_str(r#"{"type":"long_slot","direction":"across"}"#).unwrap();
        assert_eq!(
            h,
            HoleType::LongSlot {
                direction: SlotDirection::Across
            }
        );
        let s: HoleType = serde_json::from_str(r#"{"type":"short_slot"}"#).unwrap();
        assert_eq!(s.slot(), Some(SlotDirection::Along));
        assert_eq!(
            serde_json::to_value(HoleType::Oversized).unwrap(),
            serde_json::json!({"type": "oversized"})
        );
    }
}
