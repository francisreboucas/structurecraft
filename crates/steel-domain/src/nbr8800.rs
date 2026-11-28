//! ABNT NBR 8800:2008 — MVP subset. Assumptions are declared in `notes`.
//!
//! Implemented: bending (compact section, laterally braced), shear (compact web),
//! compression with flexural buckling (Q = 1, K = 1), deflection (Annex C).
//! Pending (Phase 2): FLT/FLM/FLA (lateral-torsional, flange and web local buckling; full Annex G),
//! combined axial and bending (5.5.1.2), local buckling (Annex F), tension, connections (6.x).

use core_bim::{LimitState, MaterialFamily, MemberKind};
use design_codes::{CheckContext, CheckResult, CheckStep as S, DesignCode};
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

/// Plastic modulus about the minor axis of an I shape, from its area and web (flange thickness
/// estimated like the frame solver does): Zy = bf²·tf/2 + (d − 2tf)·tw²/4.
fn z_minor(s: &core_bim::SectionProperties) -> f64 {
    match s.web_thickness {
        Some(tw) if s.width > tw => {
            let tf = ((s.area - s.depth * tw) / (2.0 * (s.width - tw))).clamp(0.002, s.depth / 4.0);
            s.width * s.width * tf / 2.0 + (s.depth - 2.0 * tf) * tw * tw / 4.0
        }
        _ => s.width * s.width * s.depth / 4.0,
    }
}

/// Combined axial force and bending (5.5.1.2), worst ULS combination:
/// NSd/NRd ≥ 0.2: NSd/NRd + 8/9·(Mx,Sd/Mx,Rd + My,Sd/My,Rd) ≤ 1;
/// otherwise NSd/(2·NRd) + (Mx,Sd/Mx,Rd + My,Sd/My,Rd) ≤ 1.
fn combined(ctx: &CheckContext, g: &material::SteelGrade) -> Option<CheckResult> {
    let s = &ctx.props.section;
    let worst = ctx
        .results
        .iter()
        .filter(|r| r.limit_state == LimitState::Uls)
        .filter(|r| r.m_pos.abs().max(r.m_neg.abs()) > 1e-6 || r.m_minor.abs() > 1e-6)
        .map(|r| {
            let ne = std::f64::consts::PI.powi(2) * g.e * s.i_minor / r.length.powi(2);
            let lambda0 = (s.area * g.fy / ne).sqrt();
            let n_rd = chi(lambda0) * s.area * g.fy / GAMMA_A1;
            let mx_rd = s.z_pl_major * g.fy / GAMMA_A1;
            let my_rd = z_minor(s) * g.fy / GAMMA_A1;
            let n_sd = r.n.max(0.0);
            let (mx, my) = (r.m_pos.abs().max(r.m_neg.abs()), r.m_minor.abs());
            let nr = n_sd / n_rd;
            let mr = mx / mx_rd + my / my_rd;
            let ratio = if nr >= 0.2 {
                nr + 8.0 / 9.0 * mr
            } else {
                nr / 2.0 + mr
            };
            (r, ratio, n_sd, n_rd, mx, mx_rd, my, my_rd, nr)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let (r, ratio, n_sd, n_rd, mx, mx_rd, my, my_rd, nr) = worst;
    let formula = if nr >= 0.2 {
        "NSd/NRd + 8/9·(Mx,Sd/Mx,Rd + My,Sd/My,Rd)"
    } else {
        "NSd/(2·NRd) + (Mx,Sd/Mx,Rd + My,Sd/My,Rd)"
    };
    Some(
        ctx.result(
            ID,
            "5.5.1.2",
            "check.combined",
            &r.combination,
            Quantity::Ratio,
            ratio,
            1.0,
            &[
                "note.braced_compact",
                "note.zy_estimated",
                "note.envelope_moments",
            ],
        )
        .with_steps(vec![
            S::q("NSd", "step.n_sd", "", n_sd, Quantity::Force),
            S::q(
                "NRd",
                "step.nrd",
                "χ · Q · Ag · fy / γa1",
                n_rd,
                Quantity::Force,
            ),
            S::number("NSd/NRd", "step.n_ratio", "", nr, 3),
            S::q("Mx,Sd", "step.mx_sd", "", mx, Quantity::Moment),
            S::q(
                "Mx,Rd",
                "step.mrd",
                "Zx · fy / γa1",
                mx_rd,
                Quantity::Moment,
            ),
            S::q("My,Sd", "step.my_sd", "", my, Quantity::Moment),
            S::fixed(
                "Zy",
                "step.zy",
                "bf²·tf/2 + (d − 2tf)·tw²/4",
                z_minor(s),
                1e6,
                "cm³",
                1,
            ),
            S::q(
                "My,Rd",
                "step.my_rd",
                "Zy · fy / γa1",
                my_rd,
                Quantity::Moment,
            ),
            S::number("η", "step.interaction", formula, ratio, 3),
            S::number("lim", "step.limit", "", 1.0, 2),
        ]),
    )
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
                    out.push(
                        ctx.result(
                            ID,
                            "5.4.2.2 / Annex G",
                            "check.bending",
                            &r.combination,
                            Quantity::Moment,
                            r.m_max,
                            m_rd,
                            &["note.braced_compact"],
                        )
                        .with_steps(vec![
                            S::fixed("Zx", "step.zx", "", s.z_pl_major, 1e6, "cm³", 1),
                            S::q("fy", "step.fy", "", g.fy, Quantity::Stress),
                            S::number("γa1", "step.gamma_a1", "", GAMMA_A1, 2),
                            S::q(
                                "Mpl",
                                "step.mpl",
                                "Zx · fy",
                                s.z_pl_major * g.fy,
                                Quantity::Moment,
                            ),
                            S::q("MRd", "step.mrd", "Mpl / γa1", m_rd, Quantity::Moment),
                        ]),
                    );
                }
                if let (Some(r), Some(tw)) =
                    (ctx.governing(LimitState::Uls, |r| r.v_max), s.web_thickness)
                {
                    let aw = s.depth * tw;
                    let v_pl = 0.6 * aw * g.fy;
                    let v_rd = v_pl / GAMMA_A1;
                    out.push(
                        ctx.result(
                            ID,
                            "5.4.3.1.1",
                            "check.shear",
                            &r.combination,
                            Quantity::Force,
                            r.v_max,
                            v_rd,
                            &["note.web_compact"],
                        )
                        .with_steps(vec![
                            S::q("d", "step.depth", "", s.depth, Quantity::SectionLength),
                            S::fixed("tw", "step.tw", "", tw, 1e3, "mm", 1),
                            S::q("Aw", "step.aw", "d · tw", aw, Quantity::Area),
                            S::q("fy", "step.fy", "", g.fy, Quantity::Stress),
                            S::q("Vpl", "step.vpl", "0.60 · Aw · fy", v_pl, Quantity::Force),
                            S::q("VRd", "step.vrd", "Vpl / γa1", v_rd, Quantity::Force),
                        ]),
                    );
                }
                if let Some(r) = ctx.governing(LimitState::Sls, |r| r.deflection) {
                    out.push(
                        ctx.result(
                            ID,
                            "Annex C, Table C.1 (L/350)",
                            "check.deflection",
                            &r.combination,
                            Quantity::Deflection,
                            r.deflection,
                            r.length / 350.0,
                            &[],
                        )
                        .with_steps(vec![
                            S::q("L", "step.span", "", r.length, Quantity::Length),
                            S::q(
                                "δ",
                                "step.deflection",
                                "5 q L⁴ / (384 E I)",
                                r.deflection,
                                Quantity::Deflection,
                            ),
                            S::q(
                                "δlim",
                                "step.deflection_limit",
                                "L / 350",
                                r.length / 350.0,
                                Quantity::Deflection,
                            ),
                        ]),
                    );
                }
            }
            Some(MemberKind::Column) => {
                if let Some(c) = combined(ctx, &g) {
                    out.push(c);
                }
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.n) {
                    let ne = std::f64::consts::PI.powi(2) * g.e * s.i_minor / r.length.powi(2);
                    let lambda0 = (s.area * g.fy / ne).sqrt();
                    let x = chi(lambda0);
                    let n_rd = x * s.area * g.fy / GAMMA_A1;
                    let chi_formula = if lambda0 <= 1.5 {
                        "0.658^(λ0²)"
                    } else {
                        "0.877 / λ0²"
                    };
                    out.push(
                        ctx.result(
                            ID,
                            "5.3.2 / 5.3.3",
                            "check.compression",
                            &r.combination,
                            Quantity::Force,
                            r.n,
                            n_rd,
                            &["note.q_equal_one", "note.k_equal_one"],
                        )
                        .with_steps(vec![
                            S::q("Ag", "step.area", "", s.area, Quantity::Area),
                            S::fixed("Iy", "step.i_minor", "", s.i_minor, 1e8, "cm⁴", 0),
                            S::q(
                                "KL",
                                "step.buckling_length",
                                "K · L (K = 1.0)",
                                r.length,
                                Quantity::Length,
                            ),
                            S::q("fy", "step.fy", "", g.fy, Quantity::Stress),
                            S::q("Ne", "step.ne", "π² · E · Iy / (KL)²", ne, Quantity::Force),
                            S::number("λ0", "step.lambda0", "√(Q · Ag · fy / Ne)", lambda0, 3),
                            S::number("χ", "step.chi", chi_formula, x, 3),
                            S::q(
                                "NRd",
                                "step.nrd",
                                "χ · Q · Ag · fy / γa1",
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
                rotation: 0.0,
                releases: Default::default(),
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
            m_pos: 50_000.0,
            m_neg: 0.0,
            m_minor: 0.0,
            stations: vec![],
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
