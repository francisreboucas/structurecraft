//! Pile caps and piles (RFC 0006). The cap is rigid: each pile takes `N/n` plus the column's
//! moments as `N·ex·|xi|/Σx² + N·ey·|yi|/Σy²` with the adverse sign on every pile (said so),
//! plus its share of the cap's weight.
//!
//! - **Piles**: the service load against the allowable load of the geotechnical design
//!   (`concrete.pile.capacity`) and the ultimate load against the plain concrete section
//!   (reinforcement ignored).
//! - **Cap**: strut and tie from the column to each pile, with lever arm d and the column load
//!   taken at a quarter of its width from its centre (Blévot): the strut angle, the ties in X
//!   and Y across the column's centre lines against `bars_x`/`bars_y` (per metre, spread over
//!   the cap's width), and the strut stresses at the column (CCC node) and at the piles (CCT).
//!
//! Forces are the reaction of the support under the column (with the braces that meet there),
//! with the moment of the base shear over the cap's height. A pile that ends up in tension is
//! reported as not covered.

use analysis_engine::MemberResult;
use core_bim::{Element, ElementKind, LimitState};
use design_codes::{CheckContext, CheckResult, CheckStep as S};
use i18n::Quantity;
use serde::{Deserialize, Serialize};

use crate::footing::{
    CONCRETE_WEIGHT, Family, base, base_under, column_plan, default_cover, gamma_g_favourable,
};
use crate::slab::BarLayer;
use crate::strip_footing::service_state;
use crate::{ec2, material};

pub const CAP_EXT: &str = "concrete.pile_cap";
pub const PILE_EXT: &str = "concrete.pile";

/// Pile cap design data: the ties along X and along Y, per metre of the cap's width.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PileCapDesign {
    #[serde(default)]
    pub bars_x: Option<BarLayer>,
    #[serde(default)]
    pub bars_y: Option<BarLayer>,
    #[serde(default = "default_cover")]
    pub cover: f64,
    /// Reinforcing steel grade ("CA-50"); the workspace's when omitted (RFC 0011).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<String>,
}

/// Pile design data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PileDesign {
    /// Allowable service load from the geotechnical design (N).
    pub capacity: f64,
}

pub fn cap_design(e: &Element) -> PileCapDesign {
    e.ext
        .get(CAP_EXT)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

pub fn pile_design(e: &Element) -> Option<PileDesign> {
    e.ext
        .get(PILE_EXT)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
}

/// Whether the head of `pile` is under `cap`: inside its plan and between its bottom and top.
pub fn under(cap: &Element, pile: &Element, tol: f64) -> bool {
    let (
        ElementKind::PileCap {
            position: c,
            b,
            l,
            h,
        },
        ElementKind::Pile { position: p, .. },
    ) = (&cap.kind, &pile.kind)
    else {
        return false;
    };
    (p.x - c.x).abs() <= b / 2.0 + tol
        && (p.y - c.y).abs() <= l / 2.0 + tol
        && p.z >= c.z - h - tol
        && p.z <= c.z + tol
}

/// The load factor of the permanent actions of each code (the cap's weight at the ULS).
fn gamma_g(f: Family) -> f64 {
    match f {
        Family::Nbr6118 => 1.4,
        Family::Aci318 => 1.2,
        Family::Ec2 => 1.35,
        Family::Is456 => 1.5,
    }
}

/// Plain concrete axial strength of a pile section of area `a` (N), with clause and formula.
fn pile_strength(f: Family, a: f64, fck: f64) -> (f64, &'static str, &'static str) {
    match f {
        Family::Nbr6118 => (
            0.85 * fck / 1.8 * a,
            "NBR 6122 Table 4",
            "0.85·fck/γc·Ac (bored pile, γc = 1.8)",
        ),
        Family::Aci318 => (
            0.55 * 0.85 * fck * a,
            "13.4.3.2",
            "φ·0.85·f'c·Ag (uncased, φ = 0.55)",
        ),
        Family::Ec2 => (
            0.8 * fck / ec2::GAMMA_C * a,
            "12.6.1",
            "αcc,pl·fck/γc·Ac (plain, αcc,pl = 0.8)",
        ),
        Family::Is456 => (0.4 * fck * a, "39.3", "0.4·fck·Ac"),
    }
}

/// Design yield strength of the ties: the cap's named grade (RFC 0011), else the code's bar.
fn tie_fy(f: Family, cap: &Element) -> (f64, &'static str) {
    let fyk = crate::footing::fyk_of(f, cap);
    match f {
        Family::Nbr6118 => (fyk / material::GAMMA_S, "fyk/γs"),
        Family::Aci318 => (0.75 * fyk, "φ·fy (φ = 0.75)"),
        Family::Ec2 => (fyk / material::GAMMA_S, "fyk/γs"),
        Family::Is456 => (0.87 * fyk, "0.87·fy"),
    }
}

/// Smallest strut angle (degrees), with the clause.
fn min_angle(f: Family) -> (f64, &'static str) {
    match f {
        Family::Nbr6118 => (45.0, "22.7 (Blévot: 45°–55°)"),
        Family::Aci318 => (25.0, "23.2.7"),
        Family::Ec2 => (26.57, "cot θ ≤ 2"),
        Family::Is456 => (26.57, "cot θ ≤ 2"),
    }
}

/// Strut stress limits at the column (CCC) and at the piles (CCT), with clauses.
fn node_limits(f: Family, fck: f64) -> (f64, f64, &'static str, &'static str) {
    let fck_mpa = fck / 1e6;
    match f {
        Family::Nbr6118 => {
            let av2 = 1.0 - fck_mpa / 250.0;
            let fcd = fck / material::GAMMA_C;
            (
                0.85 * av2 * fcd,
                0.72 * av2 * fcd,
                "22.3.2 (fcd1 = 0.85·αv2·fcd)",
                "22.3.2 (fcd3 = 0.72·αv2·fcd)",
            )
        }
        Family::Aci318 => (
            0.75 * 0.85 * fck,
            0.75 * 0.85 * 0.8 * fck,
            "23.9 (φ·0.85·βn·f'c, βn = 1.0)",
            "23.9 (φ·0.85·βn·f'c, βn = 0.8)",
        ),
        Family::Ec2 => {
            let nu = 1.0 - fck_mpa / 250.0;
            let fcd = fck / ec2::GAMMA_C;
            (
                nu * fcd,
                0.85 * nu * fcd,
                "6.5.4 (k1·ν′·fcd)",
                "6.5.4 (k2·ν′·fcd)",
            )
        }
        Family::Is456 => (0.45 * fck, 0.45 * fck, "34.4 (0.45·fck)", "34.4 (0.45·fck)"),
    }
}

/// The piles' plan offsets from the column's centre.
fn offsets(col_base: (f64, f64), piles: &[&Element]) -> Vec<(f64, f64, f64)> {
    piles
        .iter()
        .filter_map(|p| match &p.kind {
            ElementKind::Pile {
                position, diameter, ..
            } => Some((position.x - col_base.0, position.y - col_base.1, *diameter)),
            _ => None,
        })
        .collect()
}

/// The load of each pile under a column result (N), adverse sign of the moments on every pile.
fn pile_loads(r: &MemberResult, ecc: (f64, f64), at: &[(f64, f64, f64)], extra: f64) -> Vec<f64> {
    let (n, _, _) = base(r);
    let k = at.len() as f64;
    let sx: f64 = at.iter().map(|p| p.0 * p.0).sum();
    let sy: f64 = at.iter().map(|p| p.1 * p.1).sum();
    at.iter()
        .map(|p| {
            let mx = if sx > 1e-9 {
                n.abs() * ecc.0 * p.0.abs() / sx
            } else {
                0.0
            };
            let my = if sy > 1e-9 {
                n.abs() * ecc.1 * p.1.abs() / sy
            } else {
                0.0
            };
            (n + extra) / k + mx + my
        })
        .collect()
}

/// Checks of the cap `cap` under the column of `ctx` and of its `piles`; each result belongs
/// to the cap or to one pile.
pub fn check(
    f: Family,
    code: &str,
    ctx: &CheckContext,
    cap: &Element,
    piles: &[&Element],
) -> Vec<CheckResult> {
    let ElementKind::PileCap { b, l, h, .. } = cap.kind else {
        return vec![];
    };
    let Some(col_base) = ctx.element.axis().map(|a| a.lower()) else {
        return vec![];
    };
    let Some(c) = material::grade(&cap.material.grade) else {
        return vec![];
    };
    let at = offsets((col_base.x, col_base.y), piles);
    if at.is_empty() {
        return vec![];
    }
    let fck = c.fck;
    let des = cap_design(cap);
    let (cx, cy, s, co) = column_plan(
        ctx.element,
        ctx.props.section.depth,
        ctx.props.section.width,
    );
    let ecc = |r: &MemberResult| {
        let (n, mz, my) = base_under(r, h);
        let n = n.abs().max(1e-9);
        (
            (mz / n * s).abs() + (my / n * co).abs(),
            (mz / n * co).abs() + (my / n * s).abs(),
        )
    };
    let weight = CONCRETE_WEIGHT * b * l * h;
    let mut out = vec![];

    // ---- piles: service load against the allowable load
    let service = service_state(std::iter::once(ctx));
    let worst = |ls: LimitState, extra: f64| {
        ctx.results
            .iter()
            .filter(|r| r.limit_state == ls)
            .map(|r| (r, pile_loads(r, ecc(r), &at, extra)))
            .max_by(|a, b| {
                let ma = a.1.iter().copied().fold(f64::MIN, f64::max);
                let mb = b.1.iter().copied().fold(f64::MIN, f64::max);
                ma.total_cmp(&mb)
            })
    };
    if let Some((r, loads)) = worst(service, weight) {
        let (ex, ey) = ecc(r);
        for (pile, load) in piles.iter().zip(&loads) {
            let Some(pd) = pile_design(pile) else {
                continue;
            };
            out.push(
                ctx.result(
                    code,
                    "rigid cap",
                    "check.pile_load",
                    &r.combination,
                    Quantity::Force,
                    *load,
                    pd.capacity,
                    &["note.pile_moments_adverse"],
                )
                .with_steps(vec![
                    S::q("N", "step.n_sd", "service", base(r).0, Quantity::Force),
                    S::q(
                        "G",
                        "step.footing_weight",
                        "γc·B·L·H",
                        weight,
                        Quantity::Force,
                    ),
                    S::number("n", "step.pile_count", "", at.len() as f64, 0),
                    S::q(
                        "ex",
                        "step.eccentricity",
                        "(M + V·H)/N along X",
                        ex,
                        Quantity::SectionLength,
                    ),
                    S::q(
                        "ey",
                        "step.eccentricity",
                        "(M + V·H)/N along Y",
                        ey,
                        Quantity::SectionLength,
                    ),
                    S::q(
                        "Ri",
                        "step.pile_load",
                        "(N + G)/n + N·ex·|xi|/Σx² + N·ey·|yi|/Σy²",
                        *load,
                        Quantity::Force,
                    ),
                    S::q(
                        "Radm",
                        "step.pile_capacity",
                        "concrete.pile.capacity",
                        pd.capacity,
                        Quantity::Force,
                    ),
                ])
                .on(pile),
            );
        }
    }

    // ---- piles in tension under some combination: no check covers them
    for (i, pile) in piles.iter().enumerate() {
        let least = ctx
            .results
            .iter()
            .filter_map(|r| {
                let g = match r.limit_state {
                    LimitState::Uls => gamma_g_favourable(f),
                    ls if ls == service => 1.0,
                    _ => return None,
                } * weight;
                let mean = (base(r).0 + g) / at.len() as f64;
                // the moments with the sign that lifts the pile
                let least = 2.0 * mean - pile_loads(r, ecc(r), &at, g)[i];
                Some((r, least))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((r, load)) = least
            && load < -1e-6
        {
            let mut res = ctx
                .not_covered(code, "note.pile_tension")
                .with_steps(vec![S::q(
                    "Ri",
                    "step.pile_load",
                    "(N + γg·G)/n − N·ex·|xi|/Σx² − N·ey·|yi|/Σy²",
                    load,
                    Quantity::Force,
                )])
                .on(pile);
            res.combination = r.combination.clone();
            out.push(res);
        }
    }

    // ---- ultimate: the worst combination for the most loaded pile
    let Some((r, loads)) = worst(LimitState::Uls, gamma_g(f) * weight) else {
        return out;
    };
    let (nu, _, _) = base(r);
    if nu <= 0.0 {
        return out;
    }
    for ((pile, load), p) in piles.iter().zip(&loads).zip(&at) {
        let area = std::f64::consts::PI * p.2 * p.2 / 4.0;
        let (cap_n, clause, formula) = pile_strength(f, area, fck);
        out.push(
            ctx.result(
                code,
                clause,
                "check.pile_axial",
                &r.combination,
                Quantity::Force,
                *load,
                cap_n,
                &["note.pile_plain_concrete"],
            )
            .with_steps(vec![
                S::q(
                    "Rd",
                    "step.pile_load",
                    "rigid cap, ULS",
                    *load,
                    Quantity::Force,
                ),
                S::q("Ac", "step.ac", "π·D²/4", area, Quantity::Area),
                S::q("NRd", "step.nrd_concrete", formula, cap_n, Quantity::Force),
            ])
            .on(pile),
        );
    }

    // ---- cap: strut and tie
    let dia = des.bars_x.or(des.bars_y).map_or(0.016, |l| l.diameter);
    let d = h - des.cover - dia;
    if d <= 0.0 {
        return out;
    }
    // each pile: distance e from the point a quarter of the column's width from its centre
    let struts: Vec<(f64, f64, f64, f64)> = at
        .iter()
        .zip(&loads)
        .map(|(p, load)| {
            let a = (p.0 * p.0 + p.1 * p.1).sqrt();
            let (ux, uy) = if a > 1e-9 {
                (p.0 / a, p.1 / a)
            } else {
                (0.0, 0.0)
            };
            let width = ux.abs() * cx + uy.abs() * cy;
            let e = (a - width / 4.0).max(0.0);
            (e, ux, uy, *load)
        })
        .collect();
    let (theta_min, angle_clause) = min_angle(f);
    if let Some(&(e, _, _, _)) = struts.iter().max_by(|a, b| a.0.total_cmp(&b.0)) {
        let theta = d.atan2(e).to_degrees();
        let cot = e / d;
        let cot_lim = 1.0 / theta_min.to_radians().tan();
        let mut notes = vec![];
        if f == Family::Nbr6118 && theta > 55.0 {
            notes.push("note.strut_steep");
        }
        out.push(
            ctx.result(
                code,
                angle_clause,
                "check.strut_angle",
                &r.combination,
                Quantity::Ratio,
                cot,
                cot_lim,
                &notes,
            )
            .with_steps(vec![
                S::q(
                    "d",
                    "step.effective_depth",
                    "H − c − φ",
                    d,
                    Quantity::SectionLength,
                ),
                S::q(
                    "e",
                    "step.strut_reach",
                    "pile to a quarter of the column",
                    e,
                    Quantity::SectionLength,
                ),
                S::fixed("θ", "step.strut_angle", "atan(d/e)", theta, 1.0, "°", 1),
                S::number("cot θ", "step.cot_theta", "e/d", cot, 3),
                S::fixed("θmin", "step.strut_angle_min", "", theta_min, 1.0, "°", 1),
            ])
            .on(cap),
        );
    }
    // ties: the horizontal pull of the struts on one side of each centre line
    let (fyd, fy_formula) = tie_fy(f, cap);
    for (key, layer, width, pick) in [
        ("check.tie_x", des.bars_x, l, 0usize),
        ("check.tie_y", des.bars_y, b, 1usize),
    ] {
        let side = |sign: f64| -> f64 {
            struts
                .iter()
                .map(|&(e, ux, uy, load)| {
                    let comp = if pick == 0 { ux } else { uy };
                    if comp * sign > 1e-9 {
                        load * e / d * comp.abs()
                    } else {
                        0.0
                    }
                })
                .sum()
        };
        let t = side(1.0).max(side(-1.0));
        if t <= 0.0 {
            continue;
        }
        let need = t / fyd;
        let Some(layer) = layer else {
            out.push(
                ctx.not_covered(code, "note.cap_bars_missing")
                    .with_steps(vec![
                        S::q("T", "step.tie_force", "Σ Ri·e/d", t, Quantity::Force),
                        S::q("As,req", "step.as_req", "T/fyd", need, Quantity::Area),
                    ])
                    .on(cap),
            );
            continue;
        };
        let as_ = layer.area() * width;
        out.push(
            ctx.result(
                code,
                "strut and tie",
                key,
                &r.combination,
                Quantity::Force,
                t,
                as_ * fyd,
                &[],
            )
            .with_steps(vec![
                S::q(
                    "T",
                    "step.tie_force",
                    "Σ Ri·e/d on one side",
                    t,
                    Quantity::Force,
                ),
                S::q("As,req", "step.as_req", "T/fyd", need, Quantity::Area),
                S::q(
                    "As",
                    "step.as_provided",
                    "bars per metre × cap width",
                    as_,
                    Quantity::Area,
                ),
                S::q("fyd", "step.fyd", fy_formula, fyd, Quantity::Stress),
                S::q(
                    "TRd",
                    "step.tie_strength",
                    "As·fyd",
                    as_ * fyd,
                    Quantity::Force,
                ),
            ])
            .on(cap),
        );
    }
    // struts at the column (CCC) and at the most loaded pile (CCT)
    let (lim_col, lim_pile, cl_col, cl_pile) = node_limits(f, fck);
    let theta_of = |e: f64| d.atan2(e);
    if let Some(&(e, _, _, _)) = struts.iter().max_by(|a, b| a.0.total_cmp(&b.0)) {
        let sin2 = theta_of(e).sin().powi(2);
        let ac = cx * cy;
        let sigma = nu / (ac * sin2);
        out.push(
            ctx.result(
                code,
                cl_col,
                "check.node_column",
                &r.combination,
                Quantity::Stress,
                sigma,
                lim_col,
                &[],
            )
            .with_steps(vec![
                S::q("Nd", "step.n_sd", "", nu, Quantity::Force),
                S::q("Ac", "step.ac", "column", ac, Quantity::Area),
                S::number("sin²θ", "step.sin2_theta", "", sin2, 3),
                S::q(
                    "σ",
                    "step.strut_stress",
                    "Nd/(Ac·sin²θ)",
                    sigma,
                    Quantity::Stress,
                ),
            ])
            .on(cap),
        );
    }
    if let Some((&(e, _, _, load), p)) = struts
        .iter()
        .zip(&at)
        .max_by(|a, b| (a.0.3 / (a.1.2 * a.1.2)).total_cmp(&(b.0.3 / (b.1.2 * b.1.2))))
    {
        let sin2 = theta_of(e).sin().powi(2);
        let ap = std::f64::consts::PI * p.2 * p.2 / 4.0;
        let sigma = load / (ap * sin2);
        out.push(
            ctx.result(
                code,
                cl_pile,
                "check.node_pile",
                &r.combination,
                Quantity::Stress,
                sigma,
                lim_pile,
                &[],
            )
            .with_steps(vec![
                S::q("Rd", "step.pile_load", "", load, Quantity::Force),
                S::q("Ap", "step.ac", "π·D²/4", ap, Quantity::Area),
                S::number("sin²θ", "step.sin2_theta", "", sin2, 3),
                S::q(
                    "σ",
                    "step.strut_stress",
                    "Rd/(Ap·sin²θ)",
                    sigma,
                    Quantity::Stress,
                ),
            ])
            .on(cap),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two piles at ±0.6 m, N = 1000 kN, ex = 0.1 m: Σx² = 0.72,
    /// R = 500 + 1000·0.1·0.6/0.72 = 583.3 kN on each (adverse sign).
    #[test]
    fn rigid_cap_distribution() {
        let r: MemberResult = serde_json::from_value(serde_json::json!({
            "element": core_bim::Id::new(), "combination": "C1", "limit_state": "uls",
            "n": 1000e3, "v_max": 0.0, "m_max": 0.0, "deflection": 0.0, "length": 3.0
        }))
        .unwrap();
        let at = [(-0.6, 0.0, 0.4), (0.6, 0.0, 0.4)];
        let loads = pile_loads(&r, (0.1, 0.0), &at, 0.0);
        for l in loads {
            assert!((l - 583_333.3).abs() < 1.0, "{l}");
        }
    }

    /// NBR 6118 node limits for C30: αv2 = 0.88, fcd = 21.43 MPa → 16.03 and 13.58 MPa.
    #[test]
    fn nbr_node_limits() {
        let (c, p, _, _) = node_limits(Family::Nbr6118, 30e6);
        assert!((c - 0.85 * 0.88 * 30e6 / 1.4).abs() < 1.0);
        assert!((p - 0.72 * 0.88 * 30e6 / 1.4).abs() < 1.0);
    }
}
