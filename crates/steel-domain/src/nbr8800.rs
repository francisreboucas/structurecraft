//! ABNT NBR 8800:2008 — MVP subset. Assumptions are declared in `notes`.
//!
//! Implemented: bending (compact section, laterally braced), shear (compact web),
//! compression with flexural buckling (Q = 1, K = 1), deflection (Annex C).
//! Pending (Phase 2): FLT/FLM/FLA (lateral-torsional, flange and web local buckling; full Annex G),
//! combined axial and bending (5.5.1.2), local buckling (Annex F), tension, connections (6.x).

use core_bim::{LimitState, MaterialFamily, MemberKind};
use design_codes::{CheckContext, CheckResult, DesignCode};
use i18n::Quantity;

use crate::material;

pub const GAMMA_A1: f64 = 1.10;
const ID: &str = "nbr8800:2008";

pub struct Nbr8800;

/// Global buckling reduction factor χ (5.3.3).
pub fn chi(lambda0: f64) -> f64 {
    if lambda0 <= 1.5 {
        0.658_f64.powf(lambda0 * lambda0)
    } else {
        0.877 / (lambda0 * lambda0)
    }
}

impl DesignCode for Nbr8800 {
    fn id(&self) -> &'static str {
        ID
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["nbr8800", "nbr-8800"]
    }
    fn family(&self) -> MaterialFamily {
        MaterialFamily::Steel
    }

    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult> {
        let Some(g) = material::grade(&ctx.element.material.grade) else {
            return vec![];
        };
        let s = &ctx.props.section;
        let mut out = Vec::new();
        match ctx.element.member_kind() {
            Some(MemberKind::Beam) => {
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.m_max) {
                    let m_rd = s.z_pl_major * g.fy / GAMMA_A1;
                    out.push(ctx.result(
                        ID,
                        "5.4.2.2 / Annex G",
                        "check.bending",
                        &r.combination,
                        Quantity::Moment,
                        r.m_max,
                        m_rd,
                        &["note.braced_compact"],
                    ));
                }
                if let (Some(r), Some(tw)) =
                    (ctx.governing(LimitState::Uls, |r| r.v_max), s.web_thickness)
                {
                    let v_rd = 0.6 * s.depth * tw * g.fy / GAMMA_A1;
                    out.push(ctx.result(
                        ID,
                        "5.4.3.1.1",
                        "check.shear",
                        &r.combination,
                        Quantity::Force,
                        r.v_max,
                        v_rd,
                        &["note.web_compact"],
                    ));
                }
                if let Some(r) = ctx.governing(LimitState::Sls, |r| r.deflection) {
                    out.push(ctx.result(
                        ID,
                        "Annex C, Table C.1 (L/350)",
                        "check.deflection",
                        &r.combination,
                        Quantity::Deflection,
                        r.deflection,
                        r.length / 350.0,
                        &[],
                    ));
                }
            }
            Some(MemberKind::Column) => {
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.n) {
                    let ne = std::f64::consts::PI.powi(2) * g.e * s.i_minor / r.length.powi(2);
                    let lambda0 = (s.area * g.fy / ne).sqrt();
                    let n_rd = chi(lambda0) * s.area * g.fy / GAMMA_A1;
                    out.push(ctx.result(
                        ID,
                        "5.3.2 / 5.3.3",
                        "check.compression",
                        &r.combination,
                        Quantity::Force,
                        r.n,
                        n_rd,
                        &["note.q_equal_one", "note.k_equal_one"],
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
    use analysis_engine::MemberResult;
    use core_bim::{
        Element, ElementKind, Id, Line3, MaterialRef, MemberProperties, Point3, SectionRef,
    };

    fn beam() -> Element {
        Element {
            id: Id::new(),
            name: Some("B1".into()),
            level: None,
            material: MaterialRef {
                family: MaterialFamily::Steel,
                grade: "A572-50".into(),
            },
            kind: ElementKind::Member {
                kind: MemberKind::Beam,
                axis: Line3::new(Point3::new(0.0, 0.0, 3.0), Point3::new(6.0, 0.0, 3.0)),
                section: SectionRef::Catalog {
                    designation: "W250x25.3".into(),
                },
            },
            ext: Default::default(),
        }
    }

    /// Benchmark: W250x25.3 / A572-50 -> MRd = Zx*fy/ga1 = 311.1 cm3 * 345 MPa / 1.10 = 97.57 kN.m.
    #[test]
    fn bending_capacity_benchmark() {
        let e = beam();
        let props = MemberProperties {
            section: crate::catalog::lookup("W250x25.3").unwrap(),
            e_modulus: material::E_STEEL,
            unit_weight: crate::UNIT_WEIGHT,
        };
        let r = MemberResult {
            element: e.id,
            combination: "ELU1".into(),
            limit_state: LimitState::Uls,
            n: 0.0,
            v_max: 30_000.0,
            m_max: 50_000.0,
            deflection: 0.0,
            length: 6.0,
        };
        let ctx = CheckContext {
            element: &e,
            props: &props,
            results: vec![&r],
        };
        let out = Nbr8800.check_member(&ctx);
        let bend = out.iter().find(|c| c.check == "check.bending").unwrap();
        assert!((bend.capacity - 97_572.0).abs() < 10.0, "{}", bend.capacity);
        assert!(bend.utilization < 1.0);
    }

    #[test]
    fn chi_is_continuous_at_1_5() {
        let (a, b) = (chi(1.5 - 1e-9), chi(1.5 + 1e-9));
        assert!((a - b).abs() < 2e-3, "{a} vs {b}");
    }
}
