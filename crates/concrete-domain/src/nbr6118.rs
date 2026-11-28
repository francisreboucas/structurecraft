//! ABNT NBR 6118:2023 — MVP subset. Assumptions are declared in `notes`.
//!
//! Beams: simple bending with ductility limit x/d ≤ 0.45 (14.6.4.3), required vs. provided
//! reinforcement (with As,min), compression strut VRd2 (Model I), elastic deflection L/250.
//! Columns: simplified concentric compression.
//! Pending (Phase 2): Branson/creep in deflection, VRd3/stirrups, cracking (17.3),
//! columns with minimum eccentricities and second-order effects (15.x), slabs, punching shear,
//! foundations.

use core_bim::{LimitState, MaterialFamily, MemberKind, SectionRef};
use design_codes::{CheckContext, CheckResult, CheckStep as S, DesignCode};
use i18n::Quantity;

use crate::{material, reinforcement};

const ID: &str = "nbr6118:2023";

pub struct Nbr6118;

/// Limiting moment for single reinforcement (x = 0.45 d, λ = 0.8, αc = 0.85 → 0.68).
pub fn m_lim(b: f64, d: f64, fcd: f64) -> f64 {
    let x = 0.45 * d;
    0.68 * b * fcd * x * (d - 0.4 * x)
}

/// Neutral axis depth for Md (smaller root of 0.272·b·fcd·x² − 0.68·b·fcd·d·x + Md = 0).
pub fn neutral_axis(md: f64, b: f64, d: f64, fcd: f64) -> Option<f64> {
    let a = 0.272 * b * fcd;
    let bq = -0.68 * b * fcd * d;
    let disc = bq * bq - 4.0 * a * md;
    (disc >= 0.0).then(|| (-bq - disc.sqrt()) / (2.0 * a))
}

impl DesignCode for Nbr6118 {
    fn id(&self) -> &'static str {
        ID
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["nbr6118", "nbr-6118"]
    }
    fn family(&self) -> MaterialFamily {
        MaterialFamily::Concrete
    }

    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult> {
        let Some(c) = material::grade(&ctx.element.material.grade) else {
            return vec![];
        };
        let Some(SectionRef::Rectangular { b, h }) = ctx.element.section().cloned() else {
            return vec![];
        };
        let fcd = c.fcd();
        let mut out = Vec::new();

        match ctx.element.member_kind() {
            Some(MemberKind::Beam) => {
                let rebar = reinforcement::get(ctx.element);
                let d = rebar.as_ref().map_or(h - 0.05, |r| r.effective_depth(h));
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.m_max) {
                    let md = r.m_max.abs();
                    let base = vec![
                        S::q("bw", "step.width", "", b, Quantity::SectionLength),
                        S::q("h", "step.height", "", h, Quantity::SectionLength),
                        S::q(
                            "d",
                            "step.effective_depth",
                            "h − c − ϕt − ϕl/2",
                            d,
                            Quantity::SectionLength,
                        ),
                        S::q("fck", "step.fck", "", c.fck, Quantity::Stress),
                        S::q(
                            "fcd",
                            "step.fcd",
                            "fck / γc (γc = 1.4)",
                            fcd,
                            Quantity::Stress,
                        ),
                    ];
                    let mut lim = base.clone();
                    lim.push(S::q(
                        "xlim",
                        "step.xlim",
                        "0.45 · d",
                        0.45 * d,
                        Quantity::SectionLength,
                    ));
                    lim.push(S::q(
                        "Mlim",
                        "step.mlim",
                        "0.68 · bw · fcd · xlim · (d − 0.4 · xlim)",
                        m_lim(b, d, fcd),
                        Quantity::Moment,
                    ));
                    out.push(
                        ctx.result(
                            ID,
                            "14.6.4.3 / 17.2.2",
                            "check.bending_ductility",
                            &r.combination,
                            Quantity::Moment,
                            md,
                            m_lim(b, d, fcd),
                            &["note.single_reinforcement"],
                        )
                        .with_steps(lim),
                    );
                    // sagging moments use the bottom bars; with a frame solver, hogging moments
                    // at supports are checked against the top bars below
                    let md_pos = if r.m_pos > 0.0 || r.m_neg < 0.0 {
                        r.m_pos.max(0.0)
                    } else {
                        md
                    };
                    let md = md_pos;
                    if md > 0.0
                        && let Some(x) = neutral_axis(md, b, d, fcd).filter(|x| *x <= 0.45 * d)
                    {
                        let z = d - 0.4 * x;
                        let as_calc = md / (material::fyd() * z);
                        let as_min = 0.0015 * b * h;
                        let as_req = as_calc.max(as_min);
                        let mut steps = base.clone();
                        steps.extend([
                            S::q("Md", "step.md", "", md, Quantity::Moment),
                            S::q(
                                "x",
                                "step.neutral_axis",
                                "0.68·bw·fcd·x·(d − 0.4·x) = Md",
                                x,
                                Quantity::SectionLength,
                            ),
                            S::q(
                                "z",
                                "step.lever_arm",
                                "d − 0.4 · x",
                                z,
                                Quantity::SectionLength,
                            ),
                            S::q(
                                "fyd",
                                "step.fyd",
                                "fyk / γs (CA-50, γs = 1.15)",
                                material::fyd(),
                                Quantity::Stress,
                            ),
                            S::q(
                                "As,calc",
                                "step.as_calc",
                                "Md / (fyd · z)",
                                as_calc,
                                Quantity::Area,
                            ),
                            S::q(
                                "As,min",
                                "step.as_min",
                                "0.15 % · bw · h",
                                as_min,
                                Quantity::Area,
                            ),
                            S::q(
                                "As,req",
                                "step.as_req",
                                "max(As,calc; As,min)",
                                as_req,
                                Quantity::Area,
                            ),
                        ]);
                        match &rebar {
                            Some(rb) => {
                                steps.push(S::q(
                                    "As,prov",
                                    "step.as_prov",
                                    &format!(
                                        "{} ϕ{:.0}",
                                        rb.bottom.count,
                                        rb.bottom.diameter * 1000.0
                                    ),
                                    rb.bottom.area(),
                                    Quantity::Area,
                                ));
                                out.push(
                                    ctx.result(
                                        ID,
                                        "17.3.5.2.1",
                                        "check.reinforcement",
                                        &r.combination,
                                        Quantity::Area,
                                        as_req,
                                        rb.bottom.area(),
                                        &[],
                                    )
                                    .with_steps(steps),
                                )
                            }
                            None => out.push(
                                ctx.result(
                                    ID,
                                    "17.3.5.2.1",
                                    "check.reinforcement",
                                    &r.combination,
                                    Quantity::Area,
                                    as_req,
                                    as_req,
                                    &["note.as_required_reported"],
                                )
                                .with_steps(steps),
                            ),
                        }
                    }
                }
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.m_neg)
                    && r.m_neg < 0.0
                {
                    let md = -r.m_neg;
                    let d_top = rebar.as_ref().and_then(|rb| {
                        rb.top
                            .map(|t| h - rb.cover - rb.stirrup_diameter - t.diameter / 2.0)
                    });
                    let d = d_top.unwrap_or(d);
                    if let Some(x) = neutral_axis(md, b, d, fcd).filter(|x| *x <= 0.45 * d) {
                        let z = d - 0.4 * x;
                        let as_calc = md / (material::fyd() * z);
                        let as_min = 0.0015 * b * h;
                        let as_req = as_calc.max(as_min);
                        let mut steps = vec![
                            S::q("bw", "step.width", "", b, Quantity::SectionLength),
                            S::q(
                                "d'",
                                "step.effective_depth_top",
                                "h − c − ϕt − ϕl/2",
                                d,
                                Quantity::SectionLength,
                            ),
                            S::q(
                                "fcd",
                                "step.fcd",
                                "fck / γc (γc = 1.4)",
                                fcd,
                                Quantity::Stress,
                            ),
                            S::q("Md−", "step.md_neg", "", md, Quantity::Moment),
                            S::q(
                                "x",
                                "step.neutral_axis",
                                "0.68·bw·fcd·x·(d − 0.4·x) = Md",
                                x,
                                Quantity::SectionLength,
                            ),
                            S::q(
                                "z",
                                "step.lever_arm",
                                "d − 0.4 · x",
                                z,
                                Quantity::SectionLength,
                            ),
                            S::q(
                                "fyd",
                                "step.fyd",
                                "fyk / γs (CA-50, γs = 1.15)",
                                material::fyd(),
                                Quantity::Stress,
                            ),
                            S::q(
                                "As,calc",
                                "step.as_calc",
                                "Md− / (fyd · z)",
                                as_calc,
                                Quantity::Area,
                            ),
                            S::q(
                                "As,min",
                                "step.as_min",
                                "0.15 % · bw · h",
                                as_min,
                                Quantity::Area,
                            ),
                            S::q(
                                "As,req",
                                "step.as_req",
                                "max(As,calc; As,min)",
                                as_req,
                                Quantity::Area,
                            ),
                        ];
                        let top = rebar.as_ref().and_then(|rb| rb.top);
                        let (capacity, notes): (f64, &[&str]) = match top {
                            Some(t) => {
                                steps.push(S::q(
                                    "As,prov",
                                    "step.as_prov_top",
                                    &format!("{} ϕ{:.0}", t.count, t.diameter * 1000.0),
                                    t.area(),
                                    Quantity::Area,
                                ));
                                (t.area(), &[])
                            }
                            None => (as_req, &["note.as_required_reported"]),
                        };
                        out.push(
                            ctx.result(
                                ID,
                                "17.3.5.2.1",
                                "check.reinforcement_top",
                                &r.combination,
                                Quantity::Area,
                                as_req,
                                capacity,
                                notes,
                            )
                            .with_steps(steps),
                        );
                    }
                }
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.v_max) {
                    let alpha_v2 = 1.0 - c.fck_mpa() / 250.0;
                    let v_rd2 = 0.27 * alpha_v2 * fcd * b * d;
                    out.push(
                        ctx.result(
                            ID,
                            "17.4.2.2 (Model I)",
                            "check.shear_strut",
                            &r.combination,
                            Quantity::Force,
                            r.v_max,
                            v_rd2,
                            &[],
                        )
                        .with_steps(vec![
                            S::q("bw", "step.width", "", b, Quantity::SectionLength),
                            S::q("d", "step.effective_depth", "", d, Quantity::SectionLength),
                            S::q("fck", "step.fck", "", c.fck, Quantity::Stress),
                            S::q(
                                "fcd",
                                "step.fcd",
                                "fck / γc (γc = 1.4)",
                                fcd,
                                Quantity::Stress,
                            ),
                            S::number(
                                "αv2",
                                "step.alpha_v2",
                                "1 − fck / 250 (fck in MPa)",
                                alpha_v2,
                                3,
                            ),
                            S::q(
                                "VRd2",
                                "step.vrd2",
                                "0.27 · αv2 · fcd · bw · d",
                                v_rd2,
                                Quantity::Force,
                            ),
                        ]),
                    );
                }
                if let Some(r) = ctx.governing(LimitState::Sls, |r| r.deflection) {
                    out.push(
                        ctx.result(
                            ID,
                            "13.3, Table 13.3 (L/250)",
                            "check.deflection",
                            &r.combination,
                            Quantity::Deflection,
                            r.deflection,
                            r.length / 250.0,
                            &["note.elastic_uncracked"],
                        )
                        .with_steps(vec![
                            S::q("L", "step.span", "", r.length, Quantity::Length),
                            S::q("Ecs", "step.ecs", "", c.ecs(), Quantity::Stress),
                            S::q(
                                "δ",
                                "step.deflection",
                                "5 q L⁴ / (384 Ecs Ic)",
                                r.deflection,
                                Quantity::Deflection,
                            ),
                            S::q(
                                "δlim",
                                "step.deflection_limit",
                                "L / 250",
                                r.length / 250.0,
                                Quantity::Deflection,
                            ),
                        ]),
                    );
                }
            }
            Some(MemberKind::Column) => {
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.n) {
                    let ac = b * h;
                    let as_min = 0.004 * ac;
                    let fsd = material::fyd().min(420e6);
                    let n_rd = 0.85 * fcd * ac + as_min * fsd;
                    out.push(
                        ctx.result(
                            ID,
                            "17.2.4 / 17.3.5.3",
                            "check.axial",
                            &r.combination,
                            Quantity::Force,
                            r.n,
                            n_rd,
                            if r.m_max.abs() > 1e-6 {
                                &[
                                    "note.no_slenderness",
                                    "note.as_min_assumed",
                                    "note.bending_not_combined",
                                ]
                            } else {
                                &["note.no_slenderness", "note.as_min_assumed"]
                            },
                        )
                        .with_steps(vec![
                            S::q("Ac", "step.ac", "b · h", ac, Quantity::Area),
                            S::q(
                                "fcd",
                                "step.fcd",
                                "fck / γc (γc = 1.4)",
                                fcd,
                                Quantity::Stress,
                            ),
                            S::q(
                                "As,min",
                                "step.as_min_column",
                                "0.40 % · Ac",
                                as_min,
                                Quantity::Area,
                            ),
                            S::q(
                                "σs",
                                "step.sigma_s",
                                "min(fyd; 420 MPa) at εc = 2 ‰",
                                fsd,
                                Quantity::Stress,
                            ),
                            S::q(
                                "NRd",
                                "step.nrd_concrete",
                                "0.85 · fcd · Ac + As · σs",
                                n_rd,
                                Quantity::Force,
                            ),
                        ]),
                    );
                }
            }
            _ => {}
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hand-calculated benchmark: b = 20 cm, d = 45 cm, C30 → fcd = 21.43 MPa;
    /// Mlim = 0.68·0.20·21.43e6·0.2025·(0.45 − 0.081) ≈ 217.8 kN·m.
    #[test]
    fn m_lim_benchmark() {
        let fcd = 30e6 / 1.4;
        let m = m_lim(0.20, 0.45, fcd);
        assert!((m - 217_800.0).abs() < 500.0, "{m}");
        let x = neutral_axis(m, 0.20, 0.45, fcd).unwrap();
        assert!((x / 0.45 - 0.45).abs() < 1e-6);
    }

    #[test]
    fn grades() {
        assert_eq!(material::grade("c30").unwrap().fck, 30e6);
        assert!(material::grade("C90").is_none());
    }
}
