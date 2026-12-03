//! Structural walls (RFC 0006): what is particular to a wall beyond the checks of its
//! equivalent column (the wall is a vertical member whose section is its thickness `b` by its
//! length `h`): the minimum thickness of each code, the slenderness limit where the code gives
//! a plain one, and the minimum distributed reinforcement when `concrete.wall_reinforcement`
//! gives the bars.

use core_bim::{Element, MemberKind, SectionRef};
use design_codes::{CheckContext, CheckResult, CheckStep as S};
use i18n::Quantity;
use serde::{Deserialize, Serialize};

use crate::footing::Family;
use crate::slab::BarLayer;

pub const EXT_KEY: &str = "concrete.wall_reinforcement";

/// Distributed wall reinforcement: the same layer on each face.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WallReinforcement {
    pub vertical: BarLayer,
    pub horizontal: BarLayer,
    #[serde(default = "default_cover")]
    pub cover: f64,
    /// Reinforcing steel grade ("CA-50"); the workspace's when omitted (RFC 0011).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<String>,
}

fn default_cover() -> f64 {
    0.025
}

/// A wall's reinforcement; a horizontal mesh layer is the mesh's cross wires (its long wires
/// run up the wall).
pub fn reinforcement(e: &Element) -> Option<WallReinforcement> {
    e.ext
        .get(EXT_KEY)
        .and_then(|v| serde_json::from_value::<WallReinforcement>(v.clone()).ok())
        .map(|mut r| {
            r.horizontal = r.horizontal.cross();
            r
        })
}

/// Thickness and height of a wall member, or None for other elements.
pub fn dims(e: &Element) -> Option<(f64, f64, f64)> {
    if e.member_kind() != Some(MemberKind::Wall) {
        return None;
    }
    let Some(SectionRef::Rectangular { b, h }) = e.section() else {
        return None;
    };
    Some((*b, *h, e.axis()?.length()))
}

/// Minimum thickness (m), clause and formula.
fn min_thickness(f: Family, height: f64) -> Option<(f64, &'static str, &'static str)> {
    match f {
        Family::Nbr6118 => Some((0.19, "13.2.3", "19 cm (pilar-parede)")),
        Family::Aci318 => Some(((height / 25.0).max(0.10), "11.3.1.1", "max(lu/25; 100 mm)")),
        Family::Ec2 => None,
        Family::Is456 => Some((0.10, "32.2", "100 mm")),
    }
}

/// Minimum vertical and horizontal ratios (of the gross section), with clause and formula.
fn min_ratios(f: Family, rho_v: f64) -> (f64, f64, &'static str, &'static str) {
    match f {
        Family::Nbr6118 => (
            0.004,
            0.25 * rho_v,
            "17.3.5.3.1 / 18.5",
            "ρv ≥ 0.4 %; ρh ≥ 25 % of ρv",
        ),
        Family::Aci318 => (0.0012, 0.0020, "11.6.1", "ρl ≥ 0.0012; ρt ≥ 0.0020"),
        Family::Ec2 => (
            0.002,
            (0.25 * rho_v).max(0.001),
            "9.6.2 / 9.6.3",
            "ρv ≥ 0.002; ρh ≥ max(25 % of ρv; 0.001)",
        ),
        Family::Is456 => (0.0012, 0.0020, "32.5", "ρv ≥ 0.0012; ρh ≥ 0.0020"),
    }
}

/// The wall checks of `ctx.element` (none when it is not a wall).
pub fn check(f: Family, code: &str, ctx: &CheckContext) -> Vec<CheckResult> {
    let Some((t, _, height)) = dims(ctx.element) else {
        return vec![];
    };
    let mut out = vec![];
    if let Some((t_min, clause, formula)) = min_thickness(f, height) {
        let mut notes = vec![];
        if f == Family::Nbr6118 {
            notes.push("note.wall_gamma_n");
        }
        // a geometric limit: the demand is the minimum, the capacity the thickness
        out.push(
            ctx.result(
                code,
                clause,
                "check.wall_thickness",
                "",
                Quantity::SectionLength,
                t_min,
                t,
                &notes,
            )
            .with_steps(vec![
                S::q("t", "step.wall_thickness", "", t, Quantity::SectionLength),
                S::q(
                    "tmin",
                    "step.wall_thickness_min",
                    formula,
                    t_min,
                    Quantity::SectionLength,
                ),
            ]),
        );
    }
    if f == Family::Is456 {
        let ratio = height / t;
        out.push(
            ctx.result(
                code,
                "32.2.3",
                "check.wall_slenderness",
                "",
                Quantity::Ratio,
                ratio,
                30.0,
                &["note.wall_effective_height"],
            )
            .with_steps(vec![
                S::q(
                    "Hwe",
                    "step.length",
                    "H (unbraced, conservative)",
                    height,
                    Quantity::SectionLength,
                ),
                S::q("t", "step.wall_thickness", "", t, Quantity::SectionLength),
                S::number("Hwe/t", "step.slenderness", "≤ 30", ratio, 1),
            ]),
        );
    }
    if let Some(r) = reinforcement(ctx.element) {
        // both faces, per metre of wall
        let rho_v = 2.0 * r.vertical.area() / t;
        let rho_h = 2.0 * r.horizontal.area() / t;
        let (v_min, h_min, clause, formula) = min_ratios(f, rho_v);
        for (key, rho, min) in [
            ("check.wall_vertical_steel", rho_v, v_min),
            ("check.wall_horizontal_steel", rho_h, h_min),
        ] {
            out.push(
                ctx.result(code, clause, key, "", Quantity::Ratio, min, rho, &[])
                    .with_steps(vec![
                        S::number("ρ", "step.rho", "2·As/(t·1 m), both faces", rho, 4),
                        S::number("ρmin", "step.rho_min", formula, min, 4),
                    ]),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aci_minimum_thickness_grows_with_height() {
        assert_eq!(min_thickness(Family::Aci318, 2.0).unwrap().0, 0.10);
        assert!((min_thickness(Family::Aci318, 5.0).unwrap().0 - 0.20).abs() < 1e-12);
        assert!(min_thickness(Family::Ec2, 5.0).is_none());
    }
}
