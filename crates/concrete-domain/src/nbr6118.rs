//! ABNT NBR 6118:2023 — MVP subset. Assumptions are declared in `notes`.
//!
//! Beams: simple bending with ductility limit x/d ≤ 0.45 (14.6.4.3), required vs. provided
//! reinforcement (with As,min), compression strut VRd2 (Model I), elastic deflection L/250.
//! Columns: simplified concentric compression.
//! Pending (Phase 2): Branson/creep in deflection, VRd3/stirrups, cracking (17.3),
//! columns with minimum eccentricities and second-order effects (15.x), slabs, punching shear,
//! foundations.

use core_bim::{LimitState, MaterialFamily, MemberKind, SectionRef};
use design_codes::{CheckContext, CheckResult, DesignCode};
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
                    out.push(ctx.result(
                        ID,
                        "14.6.4.3 / 17.2.2",
                        "check.bending_ductility",
                        &r.combination,
                        Quantity::Moment,
                        md,
                        m_lim(b, d, fcd),
                        &["note.single_reinforcement"],
                    ));
                    if let Some(x) = neutral_axis(md, b, d, fcd).filter(|x| *x <= 0.45 * d) {
                        let as_req = (md / (material::fyd() * (d - 0.4 * x))).max(0.0015 * b * h);
                        match &rebar {
                            Some(rb) => out.push(ctx.result(
                                ID,
                                "17.3.5.2.1",
                                "check.reinforcement",
                                &r.combination,
                                Quantity::Area,
                                as_req,
                                rb.bottom.area(),
                                &[],
                            )),
                            None => out.push(ctx.result(
                                ID,
                                "17.3.5.2.1",
                                "check.reinforcement",
                                &r.combination,
                                Quantity::Area,
                                as_req,
                                as_req,
                                &["note.as_required_reported"],
                            )),
                        }
                    }
                }
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.v_max) {
                    let alpha_v2 = 1.0 - c.fck_mpa() / 250.0;
                    let v_rd2 = 0.27 * alpha_v2 * fcd * b * d;
                    out.push(ctx.result(
                        ID,
                        "17.4.2.2 (Model I)",
                        "check.shear_strut",
                        &r.combination,
                        Quantity::Force,
                        r.v_max,
                        v_rd2,
                        &[],
                    ));
                }
                if let Some(r) = ctx.governing(LimitState::Sls, |r| r.deflection) {
                    out.push(ctx.result(
                        ID,
                        "13.3, Table 13.3 (L/250)",
                        "check.deflection",
                        &r.combination,
                        Quantity::Deflection,
                        r.deflection,
                        r.length / 250.0,
                        &["note.elastic_uncracked"],
                    ));
                }
            }
            Some(MemberKind::Column) => {
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.n) {
                    let ac = b * h;
                    let as_min = 0.004 * ac;
                    let n_rd = 0.85 * fcd * ac + as_min * material::fyd().min(420e6);
                    out.push(ctx.result(
                        ID,
                        "17.2.4 / 17.3.5.3",
                        "check.axial",
                        &r.combination,
                        Quantity::Force,
                        r.n,
                        n_rd,
                        &["note.no_slenderness", "note.as_min_assumed"],
                    ));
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
