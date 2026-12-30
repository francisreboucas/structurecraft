//! Strip footings (RFC 0006): a continuous footing under the walls and columns whose bases lie
//! on its axis. Their base forces are added per combination and spread over the footing's
//! length (rigid strip): soil pressure under the service combinations, transverse flexure per
//! metre at the face of the narrowest member as a cantilever, and one-way shear at d from that
//! face. Bending along the strip between columns is not checked (said so in a note).
//! Uplift and sliding are checked for the whole strip (RFC 0022); overturning is not.
//! Design data in `concrete.strip_footing`: allowable soil pressure, friction with the soil,
//! transverse bars and cover.

use std::collections::BTreeMap;

use core_bim::{Element, ElementKind, LimitState};
use design_codes::{CheckContext, CheckResult, CheckStep as S};
use i18n::Quantity;
use serde::{Deserialize, Serialize};

use crate::footing::{
    CONCRETE_WEIGHT, Family, Sliding, as_min, base, base_shear, default_cover, gamma_g_favourable,
    sliding, strength, uplift,
};
use crate::slab::BarLayer;
use crate::{ec2, material};

pub const EXT_KEY: &str = "concrete.strip_footing";

/// Strip footing design data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StripFootingDesign {
    /// Allowable soil pressure under service loads (Pa).
    pub soil_pressure: f64,
    /// Transverse bars (across the strip), per metre of its length.
    #[serde(default)]
    pub bars: Option<BarLayer>,
    #[serde(default = "default_cover")]
    pub cover: f64,
    /// Reinforcing steel grade ("CA-50"); the workspace's when omitted (RFC 0011).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<String>,
    /// Friction coefficient between the footing and the soil (tan δ, characteristic), for the
    /// sliding check (RFC 0022).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friction: Option<f64>,
}

pub fn design(e: &Element) -> Option<StripFootingDesign> {
    e.ext
        .get(EXT_KEY)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
}

/// The characteristic (rare) service combinations when the analysis has them, the
/// serviceability ones otherwise.
pub(crate) fn service_state<'a>(
    mut results: impl Iterator<Item = &'a CheckContext<'a>>,
) -> LimitState {
    if results.any(|c| {
        c.results
            .iter()
            .any(|r| r.limit_state == LimitState::Characteristic)
    }) {
        LimitState::Characteristic
    } else {
        LimitState::Sls
    }
}

/// Sum of the base axial forces (compression +) of `on` per combination of `ls`.
pub(crate) fn axial_by_combination(on: &[CheckContext], ls: LimitState) -> BTreeMap<String, f64> {
    let mut out: BTreeMap<String, f64> = BTreeMap::new();
    for c in on {
        for r in c.results.iter().filter(|r| r.limit_state == ls) {
            *out.entry(r.combination.clone()).or_default() += base(r).0;
        }
    }
    out
}

/// Sum of the horizontal forces (global X and Y) at the bases of `on` per combination of `ls`.
fn shear_by_combination(on: &[CheckContext], ls: LimitState) -> BTreeMap<String, (f64, f64)> {
    let mut out: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    for c in on {
        for r in c.results.iter().filter(|r| r.limit_state == ls) {
            let (x, y) = base_shear(r, c.element.rotation());
            let sum = out.entry(r.combination.clone()).or_default();
            *sum = (sum.0 + x, sum.1 + y);
        }
    }
    out
}

/// One-way shear strength per metre of width without shear reinforcement (N/m), with the
/// clause and the record.
pub(crate) fn one_way_shear(f: Family, d: f64, rho: f64, fck: f64) -> (f64, &'static str, Vec<S>) {
    let fck_mpa = fck / 1e6;
    let rho = rho.min(0.02);
    match f {
        Family::Nbr6118 => {
            let fctd = 0.7 * 0.3 * fck_mpa.powf(2.0 / 3.0) / material::GAMMA_C * 1e6;
            let tau = 0.25 * fctd;
            let k = (1.6 - d).abs().max(1.0);
            let v = tau * k * (1.2 + 40.0 * rho) * d;
            (
                v,
                "19.4.1",
                vec![
                    S::q("τRd", "step.tau_rd", "0.25·fctd", tau, Quantity::Stress),
                    S::number("k", "step.k_size", "|1.6 − d| ≥ 1", k, 3),
                    S::number("ρ1", "step.rho", "As/(b·d) ≤ 0.02", rho, 4),
                    S::q(
                        "VRd1",
                        "step.v_rd",
                        "τRd·k·(1.2 + 40ρ1)·b·d",
                        v,
                        Quantity::Force,
                    ),
                ],
            )
        }
        Family::Aci318 => {
            let v = 0.75 * 0.17 * fck_mpa.sqrt() * 1e6 * d;
            (
                v,
                "22.5.5.1",
                vec![S::q(
                    "φVc",
                    "step.v_rd",
                    "0.75·0.17·√f'c·b·d",
                    v,
                    Quantity::Force,
                )],
            )
        }
        Family::Ec2 => {
            let k = (1.0 + (200.0 / (d * 1e3)).sqrt()).min(2.0);
            let v = (0.18 / ec2::GAMMA_C * k * (100.0 * rho * fck_mpa).powf(1.0 / 3.0))
                .max(0.035 * k.powf(1.5) * fck_mpa.sqrt())
                * 1e6
                * d;
            (
                v,
                "6.2.2",
                vec![
                    S::number("k", "step.k_size", "1 + √(200/d) ≤ 2", k, 3),
                    S::number("ρl", "step.rho", "As/(b·d) ≤ 0.02", rho, 4),
                    S::q(
                        "VRd,c",
                        "step.v_rd",
                        "0.18/γc·k·(100ρl·fck)^⅓·b·d ≥ vmin·b·d",
                        v,
                        Quantity::Force,
                    ),
                ],
            )
        }
        Family::Is456 => {
            // Table 19 (SP 16 expression)
            let beta = (0.8 * fck_mpa / (6.89 * 100.0 * rho.max(0.0015))).max(1.0);
            let tc =
                0.85 * (0.8 * fck_mpa).sqrt() * ((1.0 + 5.0 * beta).sqrt() - 1.0) / (6.0 * beta);
            let v = tc * 1e6 * d;
            (
                v,
                "34.2.4.1 / Table 19",
                vec![
                    S::number("ρ", "step.rho", "100·As/(b·d)", 100.0 * rho, 3),
                    S::q(
                        "τc",
                        "step.v_stress_rd",
                        "0.85·√(0.8fck)·(√(1 + 5β) − 1)/(6β)",
                        tc * 1e6,
                        Quantity::Stress,
                    ),
                    S::q("Vc", "step.v_rd", "τc·b·d", v, Quantity::Force),
                ],
            )
        }
    }
}

/// The dimension of a member across a strip running along `u` (plan unit vector).
fn across(c: &CheckContext, u: (f64, f64)) -> f64 {
    let (cx, cy, _, _) =
        crate::footing::column_plan(c.element, c.props.section.depth, c.props.section.width);
    u.0.abs() * cy + u.1.abs() * cx
}

/// Checks of a strip footing carrying the members of `on` (their bases on its axis).
pub fn check(f: Family, code: &str, on: &[CheckContext], footing: &Element) -> Vec<CheckResult> {
    let ElementKind::StripFooting { axis, b, h } = &footing.kind else {
        return vec![];
    };
    let (Some(ctx), Some(c), Some(des)) = (
        on.first(),
        material::grade(&footing.material.grade),
        design(footing),
    ) else {
        return vec![];
    };
    let (b, h, len) = (*b, *h, axis.length());
    if len < 1e-6 {
        return vec![];
    }
    let u = (
        (axis.end.x - axis.start.x) / len,
        (axis.end.y - axis.start.y) / len,
    );
    let fck = c.fck;
    let weight = CONCRETE_WEIGHT * b * h * len;
    let mut out = vec![];
    // soil: service combinations, uniform pressure
    let service = service_state(on.iter());
    let by_state = [service, LimitState::Uls].map(|ls| (ls, axial_by_combination(on, ls)));
    out.extend(uplift(
        f,
        code,
        ctx,
        by_state
            .iter()
            .flat_map(|(ls, m)| m.iter().map(|(c, n)| (c.as_str(), *ls, *n))),
        service,
        weight,
        footing,
    ));
    let shears = [service, LimitState::Uls].map(|ls| shear_by_combination(on, ls));
    out.extend(sliding(
        code,
        ctx,
        by_state.iter().zip(&shears).flat_map(|((ls, axial), v)| {
            let g = match ls {
                LimitState::Uls => gamma_g_favourable(f),
                _ => 1.0,
            } * weight;
            axial.iter().map(move |(comb, n)| {
                let (x, y) = v.get(comb).copied().unwrap_or_default();
                Sliding {
                    comb,
                    ls: *ls,
                    v: x.hypot(y),
                    n: *n,
                    g,
                }
            })
        }),
        des.friction,
        footing,
    ));
    if let Some((comb, n)) = axial_by_combination(on, service)
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
    {
        let sigma = (n + weight) / (b * len);
        out.push(
            ctx.result(
                code,
                "uniform pressure (rigid strip)",
                "check.soil_bearing",
                &comb,
                Quantity::Stress,
                sigma,
                des.soil_pressure,
                &["note.strip_uniform"],
            )
            .with_steps(vec![
                S::q(
                    "ΣN",
                    "step.n_sd",
                    "service, members on the strip",
                    n,
                    Quantity::Force,
                ),
                S::q(
                    "G",
                    "step.footing_weight",
                    "γc·B·H·L",
                    weight,
                    Quantity::Force,
                ),
                S::q("B·L", "step.area", "", b * len, Quantity::Area),
                S::q(
                    "σ",
                    "step.pressure",
                    "(ΣN + G)/(B·L)",
                    sigma,
                    Quantity::Stress,
                ),
                S::q(
                    "σadm",
                    "step.soil_allowable",
                    "concrete.strip_footing.soil_pressure",
                    des.soil_pressure,
                    Quantity::Stress,
                ),
            ])
            .on(footing),
        );
    }
    // ULS: net pressure, transverse cantilever from the narrowest member's face
    let Some((comb, nu)) = axial_by_combination(on, LimitState::Uls)
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
    else {
        return out;
    };
    if nu <= 0.0 {
        return out;
    }
    let q = nu / (b * len);
    let cw = on
        .iter()
        .map(|c| across(c, u))
        .fold(f64::INFINITY, f64::min);
    let a = ((b - cw) / 2.0).max(0.0);
    let dia = des.bars.map_or(0.0125, |l| l.diameter);
    let d = h - des.cover - dia / 2.0;
    let m = q * a * a / 2.0;
    let fyk = crate::footing::fyk_of(f, footing);
    let (amin, fmin) = as_min(f, h, d, fck, fyk);
    let (as_, notes): (f64, Vec<&str>) = match des.bars {
        Some(l) if l.area() < amin => (l.area(), vec!["note.below_minimum_steel"]),
        Some(l) => (l.area(), vec![]),
        None => (amin, vec!["note.slab_as_min_assumed"]),
    };
    let (m_rd, rec) = strength(f, d, as_, fck, fyk);
    let mut steps = vec![
        S::q("qu", "step.pressure", "ΣNu/(B·L)", q, Quantity::Stress),
        S::q(
            "a",
            "step.projection",
            "(B − c)/2 from the member's face",
            a,
            Quantity::SectionLength,
        ),
        S::q("m", "step.m_slab", "qu·a²/2 per metre", m, Quantity::Moment),
        S::q("d", "step.effective_depth", "", d, Quantity::SectionLength),
        S::q("As,min", "step.as_min", fmin, amin, Quantity::Area),
        S::q("As", "step.as_slab", "per metre", as_, Quantity::Area),
    ];
    steps.extend(rec);
    let mut flex_notes = notes.clone();
    flex_notes.push("note.strip_longitudinal");
    out.push(
        ctx.result(
            code,
            "transverse flexure at the face",
            "check.strip_flexure",
            &comb,
            Quantity::Moment,
            m,
            m_rd,
            &flex_notes,
        )
        .with_steps(steps)
        .on(footing),
    );
    // one-way shear at d from the face (none when the cantilever is shorter than d)
    if a > d {
        let v = q * (a - d);
        let (v_rd, clause, rec) = one_way_shear(f, d, as_ / d, fck);
        let mut steps = vec![
            S::q("qu", "step.pressure", "ΣNu/(B·L)", q, Quantity::Stress),
            S::q("V", "step.v_sd", "qu·(a − d) per metre", v, Quantity::Force),
        ];
        steps.extend(rec);
        out.push(
            ctx.result(
                code,
                clause,
                "check.one_way_shear",
                &comb,
                Quantity::Force,
                v,
                v_rd,
                &notes,
            )
            .with_steps(steps)
            .on(footing),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EN 1992 one-way shear of a 1 m strip, d = 0.35 m, C30, k = 1 + √(200/350) = 1.756:
    /// with ρ = 0.3 %, 0.12·k·(100·0.003·30)^⅓ = 0.438 MPa < vmin = 0.035·k^1.5·√30 = 0.446 MPa,
    /// so vmin governs: 156 kN/m; with ρ = 1 %, 0.12·k·30^⅓ = 0.654 MPa governs: 229 kN/m.
    #[test]
    fn ec2_one_way_shear_by_hand() {
        let k = 1.0 + (200.0f64 / 350.0).sqrt();
        let (v, _, _) = one_way_shear(Family::Ec2, 0.35, 0.003, 30e6);
        let vmin = 0.035 * k.powf(1.5) * 30f64.sqrt() * 1e6 * 0.35;
        assert!((v - vmin).abs() < 1.0, "{v} vs {vmin}");
        let (v, _, _) = one_way_shear(Family::Ec2, 0.35, 0.01, 30e6);
        let hand = 0.12 * k * 30f64.powf(1.0 / 3.0) * 1e6 * 0.35;
        assert!((v - hand).abs() < 1.0, "{v} vs {hand}");
        assert!((v - 229_000.0).abs() < 1_500.0, "{v}");
    }

    /// ACI 318: φVc = 0.75·0.17·√28 MPa·0.4 m = 269.9 kN/m.
    #[test]
    fn aci_one_way_shear_by_hand() {
        let (v, _, _) = one_way_shear(Family::Aci318, 0.4, 0.003, 28e6);
        assert!((v - 0.75 * 0.17 * 28f64.sqrt() * 0.4e6).abs() < 1.0);
    }
}
