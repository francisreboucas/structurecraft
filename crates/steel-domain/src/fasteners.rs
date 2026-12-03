//! Bolt assemblies (RFC 0010 §3): what a bolt in a connection is made of (the bolt, its nuts
//! and washers), the sizes of each part and the bolt's length from the plies it clamps.
//!
//! The sizes are nominal values of the product standards, transcribed for illustration: ASME
//! B18.2.6 heavy hex bolts and nuts with ASTM F436 washers for inch bolts, ISO 4014 / 4032 /
//! 7089 for metric bolts and EN 14399-4 / -6 for metric preloadable (HV) sets. A bolt series
//! can give its own sizes with `[[bolt.size]]` rows; these tables are the fallback, and the
//! proportions of [`HeadShape::sizes`] the last resort for diameters they lack.

use serde::{Deserialize, Serialize};

use crate::catalog::{BOLT_TOLERANCE, BoltGrade, HeadShape, bolt_grade};
use crate::connection::BoltSpec;
use crate::holes::is_inch;

/// Whether a bolt is an inch or a metric size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoltSystem {
    Inch,
    Metric,
}

impl BoltSystem {
    /// The system of a diameter (m): inch when it is a whole number of sixteenths.
    pub fn of(d: f64) -> BoltSystem {
        if is_inch(d) {
            BoltSystem::Inch
        } else {
            BoltSystem::Metric
        }
    }
}

/// Where the washers of an assembly go.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Washers {
    #[default]
    None,
    /// Under the head.
    Head,
    /// Under the nut (the turned element of a pretensioned bolt).
    Nut,
    Both,
}

impl Washers {
    pub fn head(self) -> bool {
        matches!(self, Washers::Head | Washers::Both)
    }
    pub fn nut(self) -> bool {
        matches!(self, Washers::Nut | Washers::Both)
    }
    pub fn count(self) -> u32 {
        self.head() as u32 + self.nut() as u32
    }
}

/// The thread condition of a bearing bolt, or a slip-critical bolt.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BoltCondition {
    /// Threads included in the shear planes.
    #[default]
    #[serde(rename = "N")]
    N,
    /// Threads excluded from the shear planes.
    #[serde(rename = "X")]
    X,
    /// Slip critical (checked in bearing as N; the slip resistance is a separate check).
    #[serde(rename = "SC")]
    Sc,
}

/// From which ply of a bolt group the bolts are inserted (where the head goes).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoltSide {
    /// The connection's own plate or angle.
    #[default]
    First,
    /// The member or the support.
    Second,
}

/// The sizes of one diameter's bolt, nut and washer (m).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FastenerSize {
    pub d: f64,
    /// Across flats (or the socket head's diameter).
    pub head_width: f64,
    pub head_height: f64,
    /// Thread length.
    pub thread: f64,
    /// Thread pitch.
    pub pitch: f64,
    pub nut_width: f64,
    pub nut_height: f64,
    pub washer_od: f64,
    pub washer_t: f64,
}

/// A size row of a bolt series file, in mm (`[[bolt.size]]`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SizeRow {
    pub d: f64,
    pub head_width: f64,
    pub head_height: f64,
    pub thread: f64,
    #[serde(default)]
    pub pitch: Option<f64>,
    pub nut_width: f64,
    pub nut_height: f64,
    pub washer_od: f64,
    pub washer_t: f64,
}

impl SizeRow {
    fn size(&self) -> FastenerSize {
        let d = self.d * 1e-3;
        FastenerSize {
            d,
            head_width: self.head_width * 1e-3,
            head_height: self.head_height * 1e-3,
            thread: self.thread * 1e-3,
            pitch: self
                .pitch
                .map(|p| p * 1e-3)
                .unwrap_or_else(|| coarse_pitch(d)),
            nut_width: self.nut_width * 1e-3,
            nut_height: self.nut_height * 1e-3,
            washer_od: self.washer_od * 1e-3,
            washer_t: self.washer_t * 1e-3,
        }
    }
}

/// The commercial lengths of a series, in mm: by `step` up to `until`, by `then` above, up to
/// `max`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Lengths {
    pub step: f64,
    pub until: f64,
    pub then: f64,
    pub max: f64,
}

impl Lengths {
    /// Inch bolts: by 1/4" up to 6", by 1/2" above, up to 12".
    pub const INCH: Lengths = Lengths {
        step: 6.35,
        until: 152.4,
        then: 12.7,
        max: 304.8,
    };
    /// Metric bolts: by 5 mm up to 80 mm, by 10 mm above, up to 300 mm.
    pub const METRIC: Lengths = Lengths {
        step: 5.0,
        until: 80.0,
        then: 10.0,
        max: 300.0,
    };

    /// The default lengths of a diameter's system.
    pub fn of(d: f64) -> Lengths {
        match BoltSystem::of(d) {
            BoltSystem::Inch => Lengths::INCH,
            BoltSystem::Metric => Lengths::METRIC,
        }
    }

    /// The shortest commercial length (m) not below `l` (m); past the longest, `l` rounded up
    /// to the coarse step.
    pub fn round_up(&self, l: f64) -> f64 {
        let mm = l * 1000.0 - 1e-6;
        let v = if mm <= self.until {
            (mm / self.step).ceil() * self.step
        } else {
            self.until + ((mm - self.until) / self.then).ceil() * self.then
        };
        v.max(self.step) / 1000.0
    }
}

/// A bolt in a connection with everything it is made of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Assembly {
    pub size: FastenerSize,
    pub head: HeadShape,
    /// The plies it clamps (m).
    pub grip: f64,
    /// Length under the head (m), a commercial one unless the user fixed it.
    pub length: f64,
    pub washers: Washers,
    pub bevelled: Washers,
    pub nuts: u32,
}

impl Assembly {
    /// How far the shank stands past the outer nut (m).
    pub fn stick_out(&self) -> f64 {
        self.length
            - self.grip
            - self.washers.count() as f64 * self.size.washer_t
            - self.nuts as f64 * self.size.nut_height
    }

    /// Whether the threads reach into the grip: the plain shank (length − thread) is shorter
    /// than the plies and the washer under the head.
    pub fn threads_in_grip(&self) -> bool {
        let under_head = if self.washers.head() {
            self.size.washer_t
        } else {
            0.0
        };
        self.length - self.size.thread < self.grip + under_head - 1e-9
    }
}

/// Coarse thread pitch of a diameter (m): UNC for inch sizes, ISO coarse for metric.
pub fn coarse_pitch(d: f64) -> f64 {
    let mm = d * 1000.0;
    if is_inch(d) {
        let tpi = match (d / 0.0254 * 16.0).round() as i64 {
            ..=8 => 13.0,
            9..=10 => 11.0,
            11..=12 => 10.0,
            13..=14 => 9.0,
            15..=16 => 8.0,
            17..=20 => 7.0,
            21..=24 => 6.0,
            _ => 4.5,
        };
        0.0254 / tpi
    } else {
        let p = match mm.round() as i64 {
            ..=10 => 1.5,
            11..=12 => 1.75,
            13..=16 => 2.0,
            17..=22 => 2.5,
            23..=27 => 3.0,
            28..=33 => 3.5,
            34..=39 => 4.0,
            _ => 4.5,
        };
        p / 1000.0
    }
}

// (d, head across flats, head height, thread, nut height, washer OD, washer t), mm.
type Row = (f64, f64, f64, f64, f64, f64, f64);

/// Heavy hex structural bolts (ASME B18.2.6), heavy hex nuts, F436 washers.
const INCH_HEAVY_HEX: [Row; 8] = [
    (12.7, 22.23, 7.94, 25.4, 12.30, 26.97, 4.0),
    (15.875, 26.99, 9.92, 31.75, 15.48, 33.34, 4.0),
    (19.05, 31.75, 11.91, 34.93, 18.65, 37.31, 4.0),
    (22.225, 36.51, 13.89, 38.10, 21.83, 44.45, 4.0),
    (25.4, 41.28, 15.88, 44.45, 25.00, 50.80, 4.0),
    (28.575, 46.04, 17.46, 50.80, 28.18, 57.15, 4.0),
    (31.75, 50.80, 19.84, 50.80, 31.35, 63.50, 4.0),
    (38.1, 60.33, 23.81, 57.15, 37.70, 76.20, 4.0),
];

/// Hex bolts (ISO 4014/4017), hex nuts (ISO 4032), plain washers (ISO 7089); thread 2d + 6.
const METRIC_HEX: [Row; 9] = [
    (12.0, 18.0, 7.5, 30.0, 10.8, 24.0, 2.5),
    (16.0, 24.0, 10.0, 38.0, 14.8, 30.0, 3.0),
    (20.0, 30.0, 12.5, 46.0, 18.0, 37.0, 3.0),
    (22.0, 34.0, 14.0, 50.0, 19.4, 39.0, 3.0),
    (24.0, 36.0, 15.0, 54.0, 21.5, 44.0, 4.0),
    (27.0, 41.0, 17.0, 60.0, 23.8, 50.0, 4.0),
    (30.0, 46.0, 18.7, 66.0, 25.6, 56.0, 4.0),
    (36.0, 55.0, 22.5, 78.0, 31.0, 66.0, 5.0),
    (42.0, 65.0, 26.0, 90.0, 34.0, 78.0, 8.0),
];

/// Preloadable HV sets (EN 14399-4 bolts and nuts, EN 14399-6 washers).
const METRIC_HEAVY_HEX: [Row; 8] = [
    (12.0, 22.0, 8.0, 23.0, 10.0, 24.0, 3.0),
    (16.0, 27.0, 10.0, 28.0, 13.0, 30.0, 4.0),
    (20.0, 32.0, 13.0, 33.0, 16.0, 37.0, 4.0),
    (22.0, 36.0, 14.0, 34.0, 18.0, 39.0, 4.0),
    (24.0, 41.0, 15.0, 39.0, 20.0, 44.0, 4.0),
    (27.0, 46.0, 17.0, 41.0, 22.0, 50.0, 5.0),
    (30.0, 50.0, 19.0, 44.0, 24.0, 56.0, 5.0),
    (36.0, 60.0, 23.0, 52.0, 29.0, 66.0, 6.0),
];

fn from_table(table: &[Row], d: f64, nut_width: impl Fn(f64) -> f64) -> Option<FastenerSize> {
    let mm = d * 1000.0;
    table
        .iter()
        .find(|r| (r.0 - mm).abs() <= BOLT_TOLERANCE * 1000.0)
        .map(|&(_, s, k, b, m, od, t)| FastenerSize {
            d,
            head_width: s * 1e-3,
            head_height: k * 1e-3,
            thread: b * 1e-3,
            pitch: coarse_pitch(d),
            nut_width: nut_width(s) * 1e-3,
            nut_height: m * 1e-3,
            washer_od: od * 1e-3,
            washer_t: t * 1e-3,
        })
}

/// The sizes of a bolt of `head` shape and diameter `d` (m) from the built-in tables, or from
/// the shape's proportions for diameters the tables lack.
pub fn nominal_size(head: HeadShape, d: f64) -> FastenerSize {
    let inch = is_inch(d);
    let table = match (head, inch) {
        (HeadShape::HeavyHex, true) => from_table(&INCH_HEAVY_HEX, d, |s| s),
        (HeadShape::HeavyHex, false) => from_table(&METRIC_HEAVY_HEX, d, |s| s),
        (HeadShape::Hex, false) => from_table(&METRIC_HEX, d, |s| s),
        (HeadShape::Socket, false) => from_table(&METRIC_HEX, d, |s| s).map(|z| FastenerSize {
            head_width: 1.5 * d,
            head_height: d,
            ..z
        }),
        (HeadShape::Hex | HeadShape::Socket, true) => None,
    };
    table.unwrap_or_else(|| {
        let z = head.sizes(d);
        FastenerSize {
            d,
            head_width: z.head_width,
            head_height: z.head_height,
            thread: 2.0 * d + 0.006,
            pitch: coarse_pitch(d),
            nut_width: z.nut_width,
            nut_height: z.nut_height,
            washer_od: 2.0 * d,
            washer_t: if inch { 0.004 } else { (0.15 * d).max(0.0025) },
        }
    })
}

impl BoltGrade {
    /// Inch or metric: as the file says, else from the diameters.
    pub fn system(&self) -> BoltSystem {
        self.system.unwrap_or_else(|| {
            let inch = self
                .labels
                .iter()
                .filter(|l| l.contains('"'))
                .count()
                .max(self.diameters.iter().filter(|d| is_inch(*d * 1e-3)).count());
            if 2 * inch >= self.diameters.len().max(1) {
                BoltSystem::Inch
            } else {
                BoltSystem::Metric
            }
        })
    }

    /// The sizes of diameter `d` (m): the file's row, else the built-in tables.
    pub fn size(&self, d: f64) -> FastenerSize {
        self.sizes
            .iter()
            .find(|r| (r.d * 1e-3 - d).abs() <= BOLT_TOLERANCE)
            .map(SizeRow::size)
            .unwrap_or_else(|| nominal_size(self.head, d))
    }

    /// The washers it is bought with: the file's, else one under the nut for preloadable
    /// (heavy hex) bolts and none otherwise.
    pub fn default_washers(&self) -> Washers {
        self.washers.unwrap_or(match self.head {
            HeadShape::HeavyHex if !self.anchor => Washers::Nut,
            _ => Washers::None,
        })
    }

    /// The commercial lengths of its diameter `d` (m): the file's, else by the diameter's
    /// system (a series may sell one standard in both).
    pub fn commercial_lengths(&self, d: f64) -> Lengths {
        self.lengths.unwrap_or_else(|| Lengths::of(d))
    }
}

/// The assembly of bolt `spec` clamping plies of total thickness `grip` (m): its sizes,
/// washers, nuts and length, which is the grip plus washers plus nuts plus two thread pitches
/// past the nut, rounded up to a commercial length (or the user's length when fixed).
pub fn assembly(spec: &BoltSpec, grip: f64) -> Assembly {
    let d = spec.diameter;
    let grade = bolt_grade(&spec.standard);
    let head = grade.map(|g| g.head).unwrap_or_default();
    let size = grade
        .map(|g| g.size(d))
        .unwrap_or_else(|| nominal_size(head, d));
    let washers = spec
        .washers
        .unwrap_or_else(|| grade.map(|g| g.default_washers()).unwrap_or_default());
    let nuts = 1 + spec.lock_nut as u32;
    let lengths = grade
        .map(|g| g.commercial_lengths(d))
        .unwrap_or_else(|| Lengths::of(d));
    let need = grip
        + washers.count() as f64 * size.washer_t
        + nuts as f64 * size.nut_height
        + 2.0 * size.pitch;
    let length = spec.length.unwrap_or_else(|| lengths.round_up(need));
    Assembly {
        size,
        head,
        grip,
        length,
        washers,
        bevelled: spec.bevelled.unwrap_or_default(),
        nuts,
    }
}

/// A length (m) as the bolt's system writes it: `2 1/4"` or `65 mm`.
pub fn length_label(d: f64, l: f64) -> String {
    if is_inch(d) {
        let q = (l / 0.0254 * 4.0).round() as i64; // quarters of an inch
        let (whole, frac) = (q / 4, q % 4);
        let frac = match frac {
            1 => "1/4",
            2 => "1/2",
            3 => "3/4",
            _ => "",
        };
        match (whole, frac.is_empty()) {
            (0, _) => format!("{frac}\""),
            (w, true) => format!("{w}\""),
            (w, false) => format!("{w} {frac}\""),
        }
    } else {
        format!("{} mm", (l * 1000.0).round())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(standard: &str, d: f64) -> BoltSpec {
        BoltSpec::new(standard, d)
    }

    #[test]
    fn commercial_lengths_round_up() {
        let i = Lengths::INCH;
        // just below, at and just above a 1/4" step
        assert!((i.round_up(0.0570) - 0.05715).abs() < 1e-9);
        assert!((i.round_up(0.05715) - 0.05715).abs() < 1e-9);
        assert!((i.round_up(0.0572) - 0.0635).abs() < 1e-9);
        // past 6" by 1/2"
        assert!((i.round_up(0.153) - 0.1651).abs() < 1e-9);
        let m = Lengths::METRIC;
        assert!((m.round_up(0.0601) - 0.065).abs() < 1e-9);
        assert!((m.round_up(0.060) - 0.060).abs() < 1e-9);
        assert!((m.round_up(0.081) - 0.090).abs() < 1e-9);
    }

    #[test]
    fn a325_three_quarter_through_two_plies() {
        // 10 mm plate + 8 mm web: grip 18, F436 washer 4, nut 18.65, 2 pitches 5.08 → 45.73
        // → 1 3/4" (44.45) is short, 2" (50.8) it is
        let a = assembly(&spec("ASTM A325", 0.01905), 0.018);
        assert_eq!(a.washers, Washers::Nut);
        assert_eq!(a.nuts, 1);
        assert!((a.length - 0.0508).abs() < 1e-9, "{}", a.length);
        assert_eq!(length_label(0.01905, a.length), "2\"");
        assert!(a.stick_out() >= 2.0 * a.size.pitch - 1e-9);
        assert!((a.size.head_width - 0.03175).abs() < 1e-9);
    }

    #[test]
    fn metric_bolts_and_lock_nuts() {
        // M20 8.8: grip 20 + nut 18 + 2·2.5 = 43 → 45 mm, no washer
        let a = assembly(&spec("ISO 4014 8.8", 0.020), 0.020);
        assert_eq!(a.washers, Washers::None);
        assert!((a.length - 0.045).abs() < 1e-9, "{}", a.length);
        assert_eq!(length_label(0.020, a.length), "45 mm");
        let mut s = spec("ISO 4014 8.8", 0.020);
        s.lock_nut = true;
        s.washers = Some(Washers::Both);
        let b = assembly(&s, 0.020);
        assert_eq!(b.nuts, 2);
        // 20 + 2·3 + 2·18 + 5 = 67 → 70
        assert!((b.length - 0.070).abs() < 1e-9, "{}", b.length);
        // a fixed length wins
        s.length = Some(0.1);
        assert_eq!(assembly(&s, 0.020).length, 0.1);
    }

    #[test]
    fn threads_in_the_grip() {
        // 3/4" A325, thread 1 3/8": a 2" bolt over 18 mm of plies has its threads in the grip
        let a = assembly(&spec("ASTM A325", 0.01905), 0.018);
        assert!(a.threads_in_grip());
        // a 3" bolt over 40 mm keeps them out (plain shank 41.3 mm)
        let mut s = spec("ASTM A325", 0.01905);
        s.length = Some(0.0762);
        assert!(!assembly(&s, 0.040).threads_in_grip());
    }

    #[test]
    fn systems_of_the_series() {
        let a325 = bolt_grade("ASTM A325").unwrap();
        assert_eq!(a325.system(), BoltSystem::Inch);
        assert_eq!(
            bolt_grade("ISO 4014 8.8").unwrap().system(),
            BoltSystem::Metric
        );
        assert_eq!(BoltSystem::of(0.01905), BoltSystem::Inch);
        assert_eq!(BoltSystem::of(0.020), BoltSystem::Metric);
    }

    #[test]
    fn condition_reads_as_the_letters() {
        let c: BoltCondition = serde_json::from_str("\"X\"").unwrap();
        assert_eq!(c, BoltCondition::X);
        assert_eq!(serde_json::to_string(&BoltCondition::Sc).unwrap(), "\"SC\"");
    }
}
