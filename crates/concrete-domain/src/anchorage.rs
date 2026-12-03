//! Anchorage and laps (RFC 0011 §4, §5): bond conditions, the basic and required anchorage
//! lengths and lap lengths of NBR 6118, ACI 318, EN 1992-1-1 and IS 456. Lengths in metres,
//! strengths in pascals.

use serde::Serialize;

pub use crate::bending::BarCode;
use crate::rebar::{RebarGrade, Surface};

/// Bond conditions of a bar (NBR 6118 9.3.1, EN 1992 8.4.2(2), ACI's ψt).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Bond {
    Good,
    Poor,
}

/// The bond of a bar at `bar_height` above the bottom of an element `element_height` deep
/// (m), inclined `inclination` degrees to the horizontal.
pub fn bond(code: BarCode, element_height: f64, bar_height: f64, inclination: f64) -> Bond {
    if inclination.abs() >= 45.0 {
        return Bond::Good;
    }
    let from_top = element_height - bar_height;
    let good = match code {
        // 9.3.1: h < 60 cm, within 30 cm of the bottom; h ≥ 60 cm, at least 30 cm below the top
        BarCode::Nbr6118 => {
            if element_height < 0.60 {
                bar_height <= 0.30
            } else {
                from_top >= 0.30
            }
        }
        // Figure 8.2: h ≤ 250 mm all good; up to 600 mm the bottom 250 mm; deeper, all but the
        // top 300 mm
        BarCode::Ec2 => {
            if element_height <= 0.25 {
                true
            } else if element_height <= 0.60 {
                bar_height <= 0.25
            } else {
                from_top >= 0.30
            }
        }
        // ψt = 1.3 for horizontal bars with more than 300 mm of fresh concrete below them
        BarCode::Aci318 => bar_height <= 0.30,
        BarCode::Is456 => true,
    };
    if good { Bond::Good } else { Bond::Poor }
}

/// How a bar ends where it is anchored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ending {
    Straight,
    Hooked,
}

/// Anchorage lengths of a bar (m).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Anchorage {
    /// Basic anchorage length (NBR `lb`, EC2 `lb,rqd`, ACI `ld` or `ldh`, IS `Ld`).
    pub lb: f64,
    /// Required anchorage length (`lb,nec`, `lbd`).
    pub required: f64,
    /// Minimum anchorage length.
    pub minimum: f64,
    pub clause: &'static str,
}

/// fctm (Pa) of a concrete of characteristic strength `fck` (Pa), group I.
fn fctm(fck: f64) -> f64 {
    0.30 * (fck / 1e6).powf(2.0 / 3.0) * 1e6
}

/// Design bond strength (Pa).
pub fn fbd(code: BarCode, grade: &RebarGrade, fck: f64, d: f64, bond: Bond) -> f64 {
    let mm = d * 1e3;
    let big = if mm <= 32.0 {
        1.0
    } else {
        (132.0 - mm) / 100.0
    };
    let b = if bond == Bond::Good { 1.0 } else { 0.7 };
    match code {
        // 9.3.2.1: fbd = η1·η2·η3·fctd, fctd = 0.7·fctm/1.4
        BarCode::Nbr6118 => {
            let eta1 = match grade.surface {
                Surface::Plain => 1.0,
                Surface::Indented => 1.4,
                Surface::Ribbed => 2.25,
            };
            eta1 * b * big * 0.7 * fctm(fck) / 1.4
        }
        // 8.4.2: fbd = 2.25·η1·η2·fctd, fctd = αct·0.7·fctm/1.5 (αct = 1)
        BarCode::Ec2 => {
            let ribs = if grade.surface == Surface::Plain {
                1.0 / 2.25
            } else {
                1.0
            };
            2.25 * ribs * b * big * 0.7 * fctm(fck) / 1.5
        }
        // 26.2.1.1: τbd of plain bars by grade, +60 % for deformed bars
        BarCode::Is456 => {
            let m = fck / 1e6;
            let tau = if m < 25.0 {
                1.2
            } else if m < 30.0 {
                1.4
            } else if m < 35.0 {
                1.5
            } else if m < 40.0 {
                1.7
            } else {
                1.9
            };
            let deformed = if grade.surface == Surface::Plain {
                1.0
            } else {
                1.6
            };
            tau * deformed * 1e6
        }
        // ACI has no bond strength of its own: ld is a direct expression
        BarCode::Aci318 => 0.0,
    }
}

/// Anchorage of a bar of diameter `d` (m) in tension (or `compression`), ending as given,
/// with `ratio` = As,calc/As,ef (1.0 when not known: the full stress in the bar).
#[allow(clippy::too_many_arguments)]
pub fn anchorage(
    code: BarCode,
    grade: &RebarGrade,
    fck: f64,
    d: f64,
    bond: Bond,
    ending: Ending,
    ratio: f64,
    compression: bool,
) -> Anchorage {
    let ratio = ratio.clamp(0.0, 1.0);
    let fyk = grade.fyk_pa();
    match code {
        BarCode::Nbr6118 => {
            let fyd = fyk / 1.15;
            let lb = (d / 4.0 * fyd / fbd(code, grade, fck, d, bond)).max(25.0 * d);
            let alpha = if ending == Ending::Hooked && !compression {
                0.7
            } else {
                1.0
            };
            let minimum = if compression {
                (0.6 * lb).max(10.0 * d).max(0.100)
            } else {
                (0.3 * lb).max(10.0 * d).max(0.100)
            };
            Anchorage {
                lb,
                required: (alpha * lb * ratio).max(minimum),
                minimum,
                clause: "NBR 6118 9.4.2.4, 9.4.2.5",
            }
        }
        BarCode::Ec2 => {
            let fyd = fyk / 1.15;
            let lb = d / 4.0 * fyd * ratio / fbd(code, grade, fck, d, bond);
            let alpha1 = if ending == Ending::Hooked && !compression {
                0.7
            } else {
                1.0
            };
            let lb_full = d / 4.0 * fyd / fbd(code, grade, fck, d, bond);
            let minimum = if compression {
                (0.6 * lb_full).max(10.0 * d).max(0.100)
            } else {
                (0.3 * lb_full).max(10.0 * d).max(0.100)
            };
            Anchorage {
                lb: lb_full,
                required: (alpha1 * lb).max(minimum),
                minimum,
                clause: "EN 1992-1-1 8.4.3, 8.4.4",
            }
        }
        BarCode::Aci318 => {
            let (fy, fc) = (fyk / 1e6, (fck / 1e6).min(69.0));
            let sq = fc.sqrt();
            let mm = d * 1e3;
            if compression {
                // 25.4.9.2
                let ld = (0.24 * fy / sq * mm).max(0.043 * fy * mm).max(200.0) / 1e3;
                return Anchorage {
                    lb: ld,
                    required: (ld * ratio).max(0.200),
                    minimum: 0.200,
                    clause: "ACI 318 25.4.9",
                };
            }
            let psi_t = if bond == Bond::Poor { 1.3 } else { 1.0 };
            let psi_g = if fy <= 420.0 {
                1.0
            } else if fy <= 550.0 {
                1.15
            } else {
                1.3
            };
            match ending {
                // Table 25.4.2.3 (clear spacing and cover at least db, minimum stirrups)
                Ending::Straight => {
                    let k = if mm <= 19.5 { 2.1 } else { 1.7 };
                    let ld = (fy * psi_t * psi_g / (k * sq) * mm / 1e3).max(0.300);
                    Anchorage {
                        lb: ld,
                        required: (ld * ratio).max(0.300),
                        minimum: 0.300,
                        clause: "ACI 318 25.4.2.3",
                    }
                }
                // 25.4.3.1: ψe = ψo = 1, ψr = 1.6 (no confining ties), ψc for fc' < 40 MPa
                Ending::Hooked => {
                    let psi_c = if fc < 40.0 { fc / 105.0 + 0.6 } else { 1.0 };
                    let ldh = fy * 1.6 * psi_c / (23.0 * sq) * mm.powf(1.5) / 1e3;
                    let minimum = (8.0 * d).max(0.150);
                    Anchorage {
                        lb: ldh,
                        required: ldh.max(minimum),
                        minimum,
                        clause: "ACI 318 25.4.3",
                    }
                }
            }
        }
        BarCode::Is456 => {
            // 26.2.1: Ld = ϕ·σs/(4·τbd), σs = 0.87·fy; +25 % bond in compression; a 90° bend
            // is worth 8 ϕ (26.2.2.1)
            let mut tau = fbd(code, grade, fck, d, bond);
            if compression {
                tau *= 1.25;
            }
            let ld = d * 0.87 * fyk * ratio / (4.0 * tau);
            let hook = if ending == Ending::Hooked && !compression {
                8.0 * d
            } else {
                0.0
            };
            let ld_full = d * 0.87 * fyk / (4.0 * tau);
            Anchorage {
                lb: ld_full,
                required: (ld - hook).max(10.0 * d),
                minimum: 10.0 * d,
                clause: "IS 456 26.2.1",
            }
        }
    }
}

/// A lap length with its clause.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Lap {
    pub length: f64,
    pub clause: &'static str,
}

/// Lap length of bars of diameter `d` (m) in tension (or `compression`), `share` of them
/// (0–1) lapped in one section.
#[allow(clippy::too_many_arguments)]
pub fn lap(
    code: BarCode,
    grade: &RebarGrade,
    fck: f64,
    d: f64,
    bond: Bond,
    share: f64,
    compression: bool,
) -> Lap {
    let a = anchorage(
        code,
        grade,
        fck,
        d,
        bond,
        Ending::Straight,
        1.0,
        compression,
    );
    match code {
        BarCode::Nbr6118 => {
            if compression {
                return Lap {
                    length: a.required.max(0.6 * a.lb).max(15.0 * d).max(0.200),
                    clause: "NBR 6118 9.5.2.3",
                };
            }
            // Table 9.4
            let alpha = if share <= 0.20 {
                1.2
            } else if share <= 0.25 {
                1.4
            } else if share <= 0.34 {
                1.6
            } else if share <= 0.50 {
                1.8
            } else {
                2.0
            };
            Lap {
                length: (alpha * a.required)
                    .max(0.3 * alpha * a.lb)
                    .max(15.0 * d)
                    .max(0.200),
                clause: "NBR 6118 9.5.2.2",
            }
        }
        BarCode::Ec2 => {
            // 8.7.3: α6 = (ρ1/25)^0.5 between 1.0 and 1.5
            let alpha6 = if compression {
                1.0
            } else {
                (share * 100.0 / 25.0).sqrt().clamp(1.0, 1.5)
            };
            Lap {
                length: (alpha6 * a.required)
                    .max(0.3 * alpha6 * a.lb)
                    .max(15.0 * d)
                    .max(0.200),
                clause: "EN 1992-1-1 8.7.3",
            }
        }
        BarCode::Aci318 => {
            let (fy, mm) = (grade.fyk, d * 1e3);
            if compression {
                // 25.5.5.1
                let l = if fy <= 420.0 {
                    0.071 * fy * mm
                } else {
                    (0.13 * fy - 24.0) * mm
                };
                return Lap {
                    length: (l / 1e3).max(0.300),
                    clause: "ACI 318 25.5.5",
                };
            }
            // 25.5.2: Class B (1.3 ld) unless at most half the bars are lapped with twice the
            // steel required, which the program does not know
            Lap {
                length: (1.3 * a.lb).max(0.300),
                clause: "ACI 318 25.5.2 (Class B)",
            }
        }
        BarCode::Is456 => {
            // 26.2.5.1: tension Ld or 30 ϕ, compression Ld or 24 ϕ
            let k = if compression { 24.0 } else { 30.0 };
            Lap {
                length: a.lb.max(k * d),
                clause: "IS 456 26.2.5.1",
            }
        }
    }
}

/// The largest bar a code lets lap (m), with the clause.
pub fn max_lap_diameter(code: BarCode) -> (f64, &'static str) {
    match code {
        BarCode::Nbr6118 => (0.032, "NBR 6118 9.5.2"),
        BarCode::Aci318 => (0.0359, "ACI 318 25.5.1.1"),
        BarCode::Ec2 => (0.040, "EN 1992-1-1 8.7.2"),
        BarCode::Is456 => (0.036, "IS 456 26.2.5.1"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rebar::grade;

    /// ϕ16 CA-50 in C25, good bond, straight: fctm = 0.3·25^(2/3) = 2.565 MPa, fctd = 0.7·2.565
    /// / 1.4 = 1.282 MPa, fbd = 2.25·1.282 = 2.885 MPa, lb = 16/4 · 434.8/2.885 = 603 mm =
    /// 37.7 ϕ (the textbooks' 38 ϕ for C25, good bond).
    #[test]
    fn nbr_basic_anchorage_of_a_16_mm_bar() {
        let ca50 = grade("CA-50").unwrap();
        let fbd = fbd(BarCode::Nbr6118, ca50, 25e6, 0.016, Bond::Good);
        assert!((fbd / 1e6 - 2.885).abs() < 0.002, "{fbd}");
        let a = anchorage(
            BarCode::Nbr6118,
            ca50,
            25e6,
            0.016,
            Bond::Good,
            Ending::Straight,
            1.0,
            false,
        );
        assert!((a.lb - 0.603).abs() < 0.002, "{}", a.lb);
        assert!((a.lb / 0.016 - 37.7).abs() < 0.1);
        // a hook takes 30 %; poor bond adds 1/0.7; the minimum is 0.3 lb, 10 ϕ, 100 mm
        let h = anchorage(
            BarCode::Nbr6118,
            ca50,
            25e6,
            0.016,
            Bond::Good,
            Ending::Hooked,
            1.0,
            false,
        );
        assert!((h.required - 0.7 * a.lb).abs() < 1e-9);
        let p = anchorage(
            BarCode::Nbr6118,
            ca50,
            25e6,
            0.016,
            Bond::Poor,
            Ending::Straight,
            1.0,
            false,
        );
        assert!((p.lb - a.lb / 0.7).abs() < 1e-9);
        let small = anchorage(
            BarCode::Nbr6118,
            ca50,
            25e6,
            0.016,
            Bond::Good,
            Ending::Straight,
            0.1,
            false,
        );
        assert!((small.required - (0.3 * a.lb).max(0.16).max(0.1)).abs() < 1e-9);
    }

    #[test]
    fn nbr_laps_by_the_share_lapped() {
        let ca50 = grade("CA-50").unwrap();
        let a = anchorage(
            BarCode::Nbr6118,
            ca50,
            25e6,
            0.016,
            Bond::Good,
            Ending::Straight,
            1.0,
            false,
        );
        for (share, alpha) in [(0.2, 1.2), (0.5, 1.8), (1.0, 2.0)] {
            let l = lap(
                BarCode::Nbr6118,
                ca50,
                25e6,
                0.016,
                Bond::Good,
                share,
                false,
            );
            assert!((l.length - alpha * a.required).abs() < 1e-9, "{share}");
        }
        let c = lap(BarCode::Nbr6118, ca50, 25e6, 0.016, Bond::Good, 1.0, true);
        assert!((c.length - a.lb).abs() < 1e-9);
    }

    #[test]
    fn bond_zones_at_their_boundaries() {
        // NBR: a 50 cm beam's bars within 30 cm of the bottom are in good bond
        assert_eq!(bond(BarCode::Nbr6118, 0.50, 0.04, 0.0), Bond::Good);
        assert_eq!(bond(BarCode::Nbr6118, 0.50, 0.46, 0.0), Bond::Poor);
        assert_eq!(bond(BarCode::Nbr6118, 0.30, 0.26, 0.0), Bond::Good);
        // at 60 cm the rule turns to 30 cm below the top
        assert_eq!(bond(BarCode::Nbr6118, 0.60, 0.30, 0.0), Bond::Good);
        assert_eq!(bond(BarCode::Nbr6118, 0.60, 0.31, 0.0), Bond::Poor);
        assert_eq!(bond(BarCode::Ec2, 0.25, 0.20, 0.0), Bond::Good);
        assert_eq!(bond(BarCode::Ec2, 0.40, 0.30, 0.0), Bond::Poor);
        assert_eq!(bond(BarCode::Aci318, 0.80, 0.75, 0.0), Bond::Poor);
        // vertical bars always in good bond
        assert_eq!(bond(BarCode::Nbr6118, 3.0, 2.9, 90.0), Bond::Good);
    }

    #[test]
    fn other_codes() {
        // ACI: #6 (19 mm) Grade 60 in 28 MPa: ld = 420/(2.1·√28)·19.1 = 722 mm
        let g60 = grade("Grade 60").unwrap();
        let a = anchorage(
            BarCode::Aci318,
            g60,
            28e6,
            0.0191,
            Bond::Good,
            Ending::Straight,
            1.0,
            false,
        );
        assert!((a.lb - 0.722).abs() < 0.003, "{}", a.lb);
        let top = anchorage(
            BarCode::Aci318,
            g60,
            28e6,
            0.0191,
            Bond::Poor,
            Ending::Straight,
            1.0,
            false,
        );
        assert!((top.lb - 1.3 * a.lb).abs() < 1e-9);
        // EC2: ϕ16 B500 in C30/37, good bond: fbd = 2.25·0.7·2.896/1.5 = 3.04 MPa, lb,rqd =
        // 4·434.8/3.04 = 572 mm
        let b500 = grade("B500").unwrap();
        let e = anchorage(
            BarCode::Ec2,
            b500,
            30e6,
            0.016,
            Bond::Good,
            Ending::Straight,
            1.0,
            false,
        );
        assert!((e.lb - 0.572).abs() < 0.003, "{}", e.lb);
        // IS 456: Fe 500 in M25: τbd = 1.4·1.6 = 2.24 MPa, Ld = 0.87·500/(4·2.24) ϕ = 48.5 ϕ
        let fe = grade("Fe 500").unwrap();
        let i = anchorage(
            BarCode::Is456,
            fe,
            25e6,
            0.016,
            Bond::Good,
            Ending::Straight,
            1.0,
            false,
        );
        assert!((i.lb / 0.016 - 48.5).abs() < 0.1, "{}", i.lb / 0.016);
        let l = lap(BarCode::Is456, fe, 25e6, 0.016, Bond::Good, 0.5, false);
        assert!((l.length - i.lb).abs() < 1e-9);
        assert_eq!(max_lap_diameter(BarCode::Nbr6118).0, 0.032);
    }
}
