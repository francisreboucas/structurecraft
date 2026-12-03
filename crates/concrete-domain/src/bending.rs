//! Bends and hooks (RFC 0011 §2): the mandrel a bar is bent round and the hooks its ends take,
//! per code, grade, diameter and use. Diameters in metres.

use serde::{Deserialize, Serialize};

pub use crate::footing::Family as BarCode;
use crate::rebar::{RebarGrade, Surface};

/// What a bend is for: it sets the mandrel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BendUse {
    /// The hooks and bends of main bars.
    Hook,
    /// Stirrups and ties.
    Stirrup,
    /// Bent-up bars and frame corners.
    BentBar,
}

/// The angle of a hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HookKind {
    #[serde(rename = "90")]
    Deg90,
    #[serde(rename = "135")]
    Deg135,
    #[serde(rename = "180")]
    Deg180,
}

impl HookKind {
    pub fn degrees(self) -> f64 {
        match self {
            HookKind::Deg90 => 90.0,
            HookKind::Deg135 => 135.0,
            HookKind::Deg180 => 180.0,
        }
    }
}

/// A hook: its bend and the straight extension past the bend.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Hook {
    pub kind: HookKind,
    /// Inside diameter of the bend (m).
    pub mandrel: f64,
    /// Straight length past the bend (m).
    pub extension: f64,
}

impl Hook {
    /// Radius of the bend's centreline for a bar of diameter `d`.
    pub fn radius(&self, d: f64) -> f64 {
        self.mandrel / 2.0 + d / 2.0
    }
    /// Length of bar the hook takes beyond the point where it starts (centreline: the arc and
    /// the extension).
    pub fn length(&self, d: f64) -> f64 {
        self.radius(d) * self.kind.degrees().to_radians() + self.extension
    }
    /// How far the hook stands out of the straight bar's line, to the bar's outer face.
    pub fn reach(&self, d: f64) -> f64 {
        let t = self.kind.degrees().to_radians();
        self.radius(d) * (1.0 - t.cos()) + self.extension * t.sin() + d / 2.0
    }
}

/// Which column of NBR 6118's tables a grade falls in (CA-25, CA-50, CA-60), by its fyk.
fn nbr_column(g: &RebarGrade) -> usize {
    if g.fyk <= 250.0 {
        0
    } else if g.fyk <= 500.0 {
        1
    } else {
        2
    }
}

/// Inside diameter of a bend (m) of a bar of diameter `d` (m), with the clause.
pub fn mandrel(code: BarCode, grade: &RebarGrade, d: f64, use_: BendUse) -> (f64, &'static str) {
    let mm = d * 1e3;
    let (k, clause) = match code {
        // NBR 6118:2023 Tables 9.1 (hooks) and 9.2 (stirrups), 18.2.2 (bent bars)
        BarCode::Nbr6118 => {
            let c = nbr_column(grade);
            match use_ {
                BendUse::Hook => (
                    match (c, mm >= 20.0) {
                        (0, false) => 4.0,
                        (0, true) => 5.0,
                        (1, false) => 5.0,
                        (1, true) => 8.0,
                        _ => 6.0,
                    },
                    "NBR 6118 9.4.2.3 (Table 9.1)",
                ),
                BendUse::Stirrup => (
                    if mm <= 10.0 {
                        3.0
                    } else if mm < 20.0 {
                        [4.0, 5.0, 5.0][c]
                    } else {
                        [5.0, 8.0, 8.0][c]
                    },
                    "NBR 6118 9.4.6.1 (Table 9.2)",
                ),
                BendUse::BentBar => ([10.0, 15.0, 18.0][c], "NBR 6118 18.2.2"),
            }
        }
        // ACI 318-19 Tables 25.3.1 and 25.3.2
        BarCode::Aci318 => match use_ {
            BendUse::Stirrup => (if mm <= 16.0 { 4.0 } else { 6.0 }, "ACI 318 25.3.2"),
            _ => (
                if mm <= 25.5 {
                    6.0
                } else if mm <= 36.0 {
                    8.0
                } else {
                    10.0
                },
                "ACI 318 25.3.1",
            ),
        },
        // EN 1992-1-1 8.3, Table 8.1N; bent bars by Expression 8.1, taken at 15 ϕ
        BarCode::Ec2 => match use_ {
            BendUse::BentBar => (15.0, "EN 1992-1-1 8.3(3)"),
            _ => (
                if mm <= 16.0 { 4.0 } else { 7.0 },
                "EN 1992-1-1 8.3 (Table 8.1N)",
            ),
        },
        // IS 456 26.2.2.1 and IS 2502: radius 2 ϕ for mild steel, 4 ϕ for deformed bars
        BarCode::Is456 => (
            if grade.surface == Surface::Plain {
                4.0
            } else {
                8.0
            },
            "IS 456 26.2.2.1 / IS 2502",
        ),
    };
    (k * d, clause)
}

/// The hook of kind `kind` on a bar of diameter `d` (m) and use `use_`.
pub fn hook(code: BarCode, grade: &RebarGrade, d: f64, kind: HookKind, use_: BendUse) -> Hook {
    let (mandrel, _) = mandrel(code, grade, d, use_);
    let stirrup = use_ == BendUse::Stirrup;
    let mm = d * 1e3;
    let extension = match (code, stirrup, kind) {
        // NBR 6118 9.4.2.3 and 9.4.6.1
        (BarCode::Nbr6118, false, HookKind::Deg180) => 2.0 * d,
        (BarCode::Nbr6118, false, HookKind::Deg135) => 4.0 * d,
        (BarCode::Nbr6118, false, HookKind::Deg90) => 8.0 * d,
        (BarCode::Nbr6118, true, HookKind::Deg90) => (10.0 * d).max(0.070),
        (BarCode::Nbr6118, true, _) => (5.0 * d).max(0.050),
        // ACI 318 25.3.1 and 25.3.2
        (BarCode::Aci318, false, HookKind::Deg180) => (4.0 * d).max(0.065),
        (BarCode::Aci318, false, _) => 12.0 * d,
        (BarCode::Aci318, true, HookKind::Deg90) if mm > 16.0 => 12.0 * d,
        (BarCode::Aci318, true, HookKind::Deg90) => 6.0 * d,
        (BarCode::Aci318, true, _) => (6.0 * d).max(0.075),
        // EN 1992-1-1 8.5, Figures 8.1 and 8.5
        (BarCode::Ec2, false, _) => 5.0 * d,
        (BarCode::Ec2, true, _) => (10.0 * d).max(0.070),
        // IS 456 26.2.2.1, IS 2502
        (BarCode::Is456, false, _) => 4.0 * d,
        (BarCode::Is456, true, _) => (6.0 * d).max(0.065),
    };
    Hook {
        kind,
        mandrel,
        extension,
    }
}

/// The clause of a code's hook rules.
pub fn hook_clause(code: BarCode, use_: BendUse) -> &'static str {
    match (code, use_ == BendUse::Stirrup) {
        (BarCode::Nbr6118, false) => "NBR 6118 9.4.2.3",
        (BarCode::Nbr6118, true) => "NBR 6118 9.4.6.1",
        (BarCode::Aci318, false) => "ACI 318 25.3.1",
        (BarCode::Aci318, true) => "ACI 318 25.3.2",
        (BarCode::Ec2, _) => "EN 1992-1-1 8.5",
        (BarCode::Is456, _) => "IS 456 26.2.2.1",
    }
}

/// The code family of a design code id ("nbr6118:2023" → NBR 6118).
pub fn code_of(id: &str) -> Option<BarCode> {
    let id = id.to_ascii_lowercase();
    if id.starts_with("nbr6118") {
        Some(BarCode::Nbr6118)
    } else if id.starts_with("aci318") {
        Some(BarCode::Aci318)
    } else if id.starts_with("en1992") {
        Some(BarCode::Ec2)
    } else if id.starts_with("is456") {
        Some(BarCode::Is456)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rebar::grade;

    #[test]
    fn mandrels_at_the_table_boundaries() {
        let ca50 = grade("CA-50").unwrap();
        let ca60 = grade("CA-60").unwrap();
        let m = |c, g, d: f64, u| (mandrel(c, g, d * 1e-3, u).0 / (d * 1e-3) * 1e6).round() / 1e6;
        // NBR: ϕ16 and ϕ20 of CA-50 straddle Table 9.1's step
        assert_eq!(m(BarCode::Nbr6118, ca50, 16.0, BendUse::Hook), 5.0);
        assert_eq!(m(BarCode::Nbr6118, ca50, 20.0, BendUse::Hook), 8.0);
        assert_eq!(m(BarCode::Nbr6118, ca60, 8.0, BendUse::Hook), 6.0);
        assert_eq!(m(BarCode::Nbr6118, ca60, 5.0, BendUse::Stirrup), 3.0);
        assert_eq!(m(BarCode::Nbr6118, ca50, 12.5, BendUse::Stirrup), 5.0);
        assert_eq!(m(BarCode::Nbr6118, ca50, 16.0, BendUse::BentBar), 15.0);
        // ACI: #8 and #9
        let g60 = grade("Grade 60").unwrap();
        assert_eq!(m(BarCode::Aci318, g60, 25.4, BendUse::Hook), 6.0);
        assert_eq!(m(BarCode::Aci318, g60, 28.7, BendUse::Hook), 8.0);
        assert_eq!(m(BarCode::Aci318, g60, 43.0, BendUse::Hook), 10.0);
        assert_eq!(m(BarCode::Aci318, g60, 12.7, BendUse::Stirrup), 4.0);
        assert_eq!(m(BarCode::Aci318, g60, 19.1, BendUse::Stirrup), 6.0);
        // EC2: 16 and 20
        let b500 = grade("B500").unwrap();
        assert_eq!(m(BarCode::Ec2, b500, 16.0, BendUse::Hook), 4.0);
        assert_eq!(m(BarCode::Ec2, b500, 20.0, BendUse::Hook), 7.0);
        let fe500 = grade("Fe 500").unwrap();
        assert_eq!(m(BarCode::Is456, fe500, 12.0, BendUse::Stirrup), 8.0);
    }

    #[test]
    fn hooks_by_code() {
        let ca50 = grade("CA-50").unwrap();
        let ca60 = grade("CA-60").unwrap();
        // a ϕ5 CA-60 stirrup: 135° hook, 5 ϕ but at least 50 mm, round a 3 ϕ mandrel
        let h = hook(
            BarCode::Nbr6118,
            ca60,
            0.005,
            HookKind::Deg135,
            BendUse::Stirrup,
        );
        assert!((h.extension - 0.050).abs() < 1e-12);
        assert!((h.mandrel - 0.015).abs() < 1e-12);
        // its length: the arc (radius 10 mm, 135°) and the extension
        let arc = 0.010 * 135f64.to_radians();
        assert!((h.length(0.005) - (arc + 0.050)).abs() < 1e-12);
        // a ϕ16 CA-50 90° hook: 8 ϕ past a 5 ϕ bend; it stands out r + ext + ϕ/2
        let h = hook(
            BarCode::Nbr6118,
            ca50,
            0.016,
            HookKind::Deg90,
            BendUse::Hook,
        );
        assert!((h.extension - 0.128).abs() < 1e-12);
        assert!((h.reach(0.016) - (0.048 + 0.128 + 0.008)).abs() < 1e-12);
        // ACI: a #4 stirrup's 135° hook is 6 db, at least 75 mm
        let g60 = grade("Grade 60").unwrap();
        let h = hook(
            BarCode::Aci318,
            g60,
            0.0127,
            HookKind::Deg135,
            BendUse::Stirrup,
        );
        assert!((h.extension - 0.0762).abs() < 1e-9);
        let h = hook(
            BarCode::Aci318,
            g60,
            0.0095,
            HookKind::Deg135,
            BendUse::Stirrup,
        );
        assert!((h.extension - 0.075).abs() < 1e-12);
        assert_eq!(code_of("en1992-1-1:2004"), Some(BarCode::Ec2));
    }
}
