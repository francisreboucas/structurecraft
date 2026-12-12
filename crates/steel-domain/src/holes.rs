//! Bolt holes (RFC 0010): the hole types and their sizes by design code. One function,
//! [`size`], gives the hole the checks, the 3D geometry and the shop drawings all use.
//!
//! The sizes are data of the environments (RFC 0014): `holes` libraries giving each code's
//! table (ABNT NBR 8800:2008 Table 12, AISC 360 Tables J3.3 and J3.3M, EN 1090-2 Table 11) as
//! clearances by diameter range. This module reads them and computes the hole.

use std::sync::{Mutex, OnceLock};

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

/// Whose hole table applies: a handle to a `holes` library of the environments, by its id
/// (`nbr8800`, `aisc360`, `en1090`). A check names the table its clauses refer to; a project
/// drills by its environment's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct HoleCode(&'static str);

impl HoleCode {
    /// The table `id` names, when an environment served gives it.
    pub fn of(id: &str) -> Option<HoleCode> {
        tables()
            .into_iter()
            .find(|t| t.id == id)
            .map(|t| HoleCode(t.id.as_str()))
    }

    /// The handle of a table read from an environment's library: the served one when it is
    /// the same, a new one otherwise (an environment being validated). A table whose id is
    /// served with other values is refused: an id means one thing.
    pub fn intern(table: HoleTable) -> Result<HoleCode, String> {
        let mut all = registry().lock().unwrap_or_else(|e| e.into_inner());
        match all.iter().find(|t| t.id == table.id) {
            Some(t) if **t == table => Ok(HoleCode(t.id.as_str())),
            Some(t) => Err(format!(
                "ENV_CONFLICT: hole table '{}' is given by another environment with other values",
                t.id
            )),
            None => {
                let t: &'static HoleTable = Box::leak(Box::new(table));
                all.push(t);
                Ok(HoleCode(t.id.as_str()))
            }
        }
    }

    /// The table a design code's clauses refer to. It ships with the built-in environments,
    /// so its absence is a build defect.
    pub fn named(id: &str) -> HoleCode {
        HoleCode::of(id).unwrap_or_else(|| panic!("hole table '{id}' is not served"))
    }

    pub fn id(&self) -> &'static str {
        self.0
    }

    fn table(&self) -> &'static HoleTable {
        tables()
            .into_iter()
            .find(|t| t.id == self.0)
            .expect("a HoleCode names a known table")
    }
}

/// Clearances of one diameter range: added to the bolt's diameter (mm for metric rows, inches
/// for inch rows), for d up to `up_to` (the last row: any larger).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HoleRow {
    #[serde(default)]
    pub up_to: Option<f64>,
    pub standard: f64,
    pub oversized: f64,
    pub short_slot: f64,
}

/// A `holes` library: the nominal hole sizes of one code's table.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HoleTable {
    pub format: u32,
    pub kind: String,
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub status: String,
    /// Long slot length as a multiple of the diameter.
    pub long_slot: f64,
    /// Metric rows compare the diameter rounded to the millimetre (else exactly).
    #[serde(default)]
    pub round_mm: bool,
    pub metric: Vec<HoleRow>,
    /// Inch bolts; absent: inch bolts take the metric rows.
    #[serde(default)]
    pub inch: Vec<HoleRow>,
}

impl HoleTable {
    fn row(rows: &[HoleRow], d: f64) -> Option<&HoleRow> {
        rows.iter()
            .find(|r| r.up_to.is_none_or(|u| d <= u + 1e-6))
            .or(rows.last())
    }
}

/// Parses a `holes` library, checking its rows.
pub fn parse(text: &str) -> Result<HoleTable, String> {
    let t: HoleTable = toml::from_str(text).map_err(|e| e.to_string())?;
    if t.format != 2 || t.kind != "holes" {
        return Err(format!("'{}' is not a holes library of format 2", t.id));
    }
    if t.metric.is_empty() {
        return Err(format!("'{}' has no metric rows", t.id));
    }
    for rows in [&t.metric, &t.inch] {
        let mut last = 0.0;
        for (i, r) in rows.iter().enumerate() {
            let tail = i + 1 == rows.len();
            match r.up_to {
                Some(u) if u > last => last = u,
                None if tail => {}
                _ => {
                    return Err(format!(
                        "'{}': rows must rise in up_to, the last may omit it",
                        t.id
                    ));
                }
            }
            if !(r.standard > 0.0 && r.oversized >= r.standard && r.short_slot >= r.standard) {
                return Err(format!(
                    "'{}': clearances need 0 < standard ≤ oversized, short_slot",
                    t.id
                ));
            }
        }
    }
    if t.long_slot < 1.0 {
        return Err(format!(
            "'{}': long_slot is a multiple of d, at least 1",
            t.id
        ));
    }
    Ok(t)
}

/// The hole tables known: those of every environment served, each id once, and those of
/// environments interned since.
fn registry() -> &'static Mutex<Vec<&'static HoleTable>> {
    static R: OnceLock<Mutex<Vec<&'static HoleTable>>> = OnceLock::new();
    R.get_or_init(|| {
        let mut out: Vec<&'static HoleTable> = vec![];
        for text in environment_files::library_texts_of(&["holes"]) {
            match parse(text) {
                Ok(t) if !out.iter().any(|o| o.id == t.id) => out.push(Box::leak(Box::new(t))),
                Ok(_) => {}
                Err(e) => eprintln!("holes library: {e}"),
            }
        }
        Mutex::new(out)
    })
}

fn tables() -> Vec<&'static HoleTable> {
    registry().lock().unwrap_or_else(|e| e.into_inner()).clone()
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
    let t = code.table();
    // (standard, oversized, short slot length, long slot length) in mm
    let (std, over, short, long) = match HoleTable::row(&t.inch, d / INCH) {
        Some(r) if is_inch(d) => {
            let din = d / INCH;
            let i = |x: f64| x * 25.4;
            (
                i(din + r.standard),
                i(din + r.oversized),
                i(din + r.short_slot),
                i(t.long_slot * din),
            )
        }
        _ => {
            let mm = d * 1000.0;
            let key = if t.round_mm { mm.round() } else { mm };
            let r = HoleTable::row(&t.metric, key).expect("a table has metric rows");
            (
                mm + r.standard,
                mm + r.oversized,
                mm + r.short_slot,
                t.long_slot * mm,
            )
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
        assert_eq!(s(HoleCode::named("nbr8800"), 0.020), 21.5);
        assert_eq!(s(HoleCode::named("nbr8800"), 0.01905), 20.6); // 3/4" + 1/16"
        assert_eq!(s(HoleCode::named("aisc360"), 0.01905), 20.6);
        assert_eq!(s(HoleCode::named("aisc360"), 0.0254), 28.6); // 1" + 1/8"
        assert_eq!(s(HoleCode::named("aisc360"), 0.020), 22.0);
        assert_eq!(s(HoleCode::named("aisc360"), 0.024), 27.0);
        assert_eq!(s(HoleCode::named("en1090"), 0.012), 13.0);
        assert_eq!(s(HoleCode::named("en1090"), 0.020), 22.0);
        assert_eq!(s(HoleCode::named("en1090"), 0.030), 33.0);
    }

    #[test]
    fn oversized_and_slotted_holes() {
        let along = SlotDirection::Along;
        assert_eq!(
            mm(size(
                HoleCode::named("nbr8800"),
                0.020,
                &HoleType::Oversized
            )),
            (25.0, 25.0)
        );
        assert_eq!(
            mm(size(
                HoleCode::named("nbr8800"),
                0.020,
                &HoleType::ShortSlot { direction: along }
            )),
            (21.5, 26.0)
        );
        assert_eq!(
            mm(size(
                HoleCode::named("nbr8800"),
                0.020,
                &HoleType::LongSlot { direction: along }
            )),
            (21.5, 50.0)
        );
        // 3/4": 13/16" × 1"
        assert_eq!(
            mm(size(
                HoleCode::named("aisc360"),
                0.01905,
                &HoleType::ShortSlot { direction: along }
            )),
            (20.6, 25.4)
        );
        assert!(size(HoleCode::named("en1090"), 0.016, &HoleType::Standard).is_round());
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
