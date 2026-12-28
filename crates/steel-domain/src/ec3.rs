//! EN 1993-1-1:2005 (Eurocode 3) — subset for doubly symmetric I shapes, rolled or welded
//! (buckling curves from Tables 6.2 and 6.4 by fabrication; the flange outstand c is taken as
//! (b − tw)/2 for both, conservative since neither the root radius nor the weld is deducted),
//! recommended
//! values (γM0 = γM1 = 1.0), with calculation records. Implemented: cross-section class
//! (flange and web in bending, 5.5), bending resistance (6.2.5) with lateral-torsional buckling
//! by the general method (6.3.2.2, C1 from Cb), shear (6.2.6), flexural buckling about the minor
//! axis (6.3.1), a conservative linear N + M interaction instead of the 6.3.3 k factors, and
//! deflection L/250. Class 3 sections use the elastic modulus; class 4 is not covered.

use core_bim::{LimitState, MaterialFamily, MemberKind};
use design_codes::{CheckContext, CheckResult, CheckStep as S, DesignCode, ParamSpec};
use i18n::Quantity;

use crate::material;
use crate::nbr8800::bracing;
use crate::shape::IShape;

const ID: &str = "en1993-1-1:2005";
/// γM0, resistance of cross-sections: a parameter an environment may set (RFC 0014).
pub const GAMMA_M0: ParamSpec = ParamSpec {
    id: "gamma_m0",
    symbol: "γM0",
    default: 1.0,
    min: 1.0,
    max: 1.3,
    clause: "6.1 (NDP)",
};
/// γM1, resistance of members to instability: a parameter an environment may set (RFC 0014).
pub const GAMMA_M1: ParamSpec = ParamSpec {
    id: "gamma_m1",
    symbol: "γM1",
    default: 1.0,
    min: 1.0,
    max: 1.3,
    clause: "6.1 (NDP)",
};
const G_STEEL: f64 = 81e9;

pub struct Ec3;

/// Cross-section class in bending (Table 5.2): flange outstand c/tf and web c/tw.
pub fn class(s: &IShape, fy: f64) -> u8 {
    let eps = (235e6 / fy).sqrt();
    let cf = ((s.bf - s.tw) / 2.0) / s.tf;
    let cw = s.h / s.tw;
    let flange = if cf <= 9.0 * eps {
        1
    } else if cf <= 10.0 * eps {
        2
    } else if cf <= 14.0 * eps {
        3
    } else {
        4
    };
    let web = if cw <= 72.0 * eps {
        1
    } else if cw <= 83.0 * eps {
        2
    } else if cw <= 124.0 * eps {
        3
    } else {
        4
    };
    flange.max(web)
}

/// Reduction factor χ for a buckling curve imperfection α and relative slenderness λ̄.
pub fn chi(alpha: f64, lambda: f64, plateau: f64) -> f64 {
    let phi = 0.5 * (1.0 + alpha * (lambda - plateau) + lambda * lambda);
    (1.0 / (phi + (phi * phi - lambda * lambda).max(0.0).sqrt())).min(1.0)
}

/// Lateral-torsional buckling resistance Mb,Rd (general case) and the record.
pub fn lateral_torsional(
    s: &IShape,
    fy: f64,
    e: f64,
    lb: f64,
    c1: f64,
    w: f64,
    gm1: f64,
) -> (f64, Vec<S>) {
    let pi2 = std::f64::consts::PI.powi(2);
    let mcr = c1 * pi2 * e * s.iy / (lb * lb)
        * (s.cw / s.iy + lb * lb * G_STEEL * s.j / (pi2 * e * s.iy)).sqrt();
    let lambda = (w * fy / mcr).sqrt();
    // Table 6.4 (general case): rolled I curve a (h/b ≤ 2) or b; welded I curve c or d
    let slender = s.d / s.bf > 2.0;
    let (alpha, curve) = match (s.welded, slender) {
        (false, false) => (0.21, "curve a (rolled, h/b ≤ 2)"),
        (false, true) => (0.34, "curve b (rolled, h/b > 2)"),
        (true, false) => (0.49, "curve c (welded, h/b ≤ 2)"),
        (true, true) => (0.76, "curve d (welded, h/b > 2)"),
    };
    let chi_lt = if lambda <= 0.2 {
        1.0
    } else {
        chi(alpha, lambda, 0.2)
    };
    let mb = chi_lt * w * fy / gm1;
    let steps = vec![
        S::q("Lcr", "step.lb", "", lb, Quantity::Length),
        S::number("C1", "step.cb", "from Cb", c1, 2),
        S::q(
            "Mcr",
            "step.mcr",
            "C1·π²EIz/L²·√(Iw/Iz + L²GIt/(π²EIz))",
            mcr,
            Quantity::Moment,
        ),
        S::number("λ̄LT", "step.lambda_ltb", "√(W·fy/Mcr)", lambda, 3),
        S::number("αLT", "step.alpha", curve, alpha, 2),
        S::number(
            "χLT",
            "step.chi",
            "1/(Φ + √(Φ² − λ̄²)), Φ = 0.5[1 + α(λ̄ − 0.2) + λ̄²]",
            chi_lt,
            3,
        ),
        S::q(
            "Mb,Rd",
            "step.mrd",
            "χLT · W · fy / γM1",
            mb,
            Quantity::Moment,
        ),
    ];
    (mb, steps)
}

/// Flexural buckling resistance about the minor axis Nb,Rd and the record.
pub fn buckling(s: &IShape, fy: f64, e: f64, l: f64, gm1: f64) -> (f64, Vec<S>) {
    let ncr = std::f64::consts::PI.powi(2) * e * s.iy / (l * l);
    let lambda = (s.area * fy / ncr).sqrt();
    // Table 6.2, z-z: rolled I curve b (h/b > 1.2) or c; welded I curve c (tf ≤ 40 mm) or d
    let (alpha, curve) = match (s.welded, s.d / s.bf > 1.2, s.tf <= 0.040) {
        (false, true, _) => (0.34, "curve b (rolled, z-z, h/b > 1.2)"),
        (false, false, _) => (0.49, "curve c (rolled, z-z, h/b ≤ 1.2)"),
        (true, _, true) => (0.49, "curve c (welded, z-z, tf ≤ 40 mm)"),
        (true, _, false) => (0.76, "curve d (welded, z-z, tf > 40 mm)"),
    };
    let x = if lambda <= 0.2 {
        1.0
    } else {
        chi(alpha, lambda, 0.2)
    };
    let nb = x * s.area * fy / gm1;
    let steps = vec![
        S::q("A", "step.area", "", s.area, Quantity::Area),
        S::q("Ncr", "step.ne", "π²EIz/L²", ncr, Quantity::Force),
        S::number("λ̄", "step.lambda0", "√(A·fy/Ncr)", lambda, 3),
        S::number("α", "step.alpha", curve, alpha, 2),
        S::number("χ", "step.chi", "1/(Φ + √(Φ² − λ̄²))", x, 3),
        S::q("Nb,Rd", "step.nrd", "χ · A · fy / γM1", nb, Quantity::Force),
    ];
    (nb, steps)
}

impl DesignCode for Ec3 {
    fn id(&self) -> &'static str {
        ID
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["ec3", "en1993", "en1993-1-1"]
    }
    fn parameters(&self) -> &'static [ParamSpec] {
        &[GAMMA_M0, GAMMA_M1]
    }
    fn family(&self) -> MaterialFamily {
        MaterialFamily::Steel
    }

    fn check_connection(
        &self,
        ctx: &CheckContext,
        connection: &core_bim::Element,
    ) -> Vec<CheckResult> {
        crate::connection_checks::check(crate::connection_checks::Family::Ec3, ID, ctx, connection)
    }

    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult> {
        let Some(g) = material::grade(&ctx.element.material.grade) else {
            return vec![];
        };
        let (gm0, gm1) = (ctx.param(&GAMMA_M0), ctx.param(&GAMMA_M1));
        let Some(s) = IShape::from(&ctx.props.section) else {
            return vec![ctx.not_covered(ID, "note.section_not_covered")];
        };
        let (fy, e) = (g.fy, g.e);
        let cls = class(&s, fy);
        let mut out = vec![];
        if cls == 4 {
            out.push(ctx.result(
                ID,
                "5.5 / EN 1993-1-5",
                "check.bending",
                "—",
                Quantity::Moment,
                0.0,
                0.0,
                &["note.class4"],
            ));
            return out;
        }
        let w = if cls <= 2 { s.zx } else { s.wx };
        let br = bracing(ctx.element);
        let length = ctx.results.first().map(|r| r.length).unwrap_or(0.0);
        let lb = br.lb.unwrap_or(length).max(1e-3);
        let c1 = br.cb.unwrap_or(1.0).clamp(1.0, 3.0);
        let mc = w * fy / gm0;
        let (mb, lsteps) = lateral_torsional(&s, fy, e, lb, c1, w, gm1);
        let m_rd = mc.min(mb);
        let mut notes: Vec<&str> = vec![];
        if br.lb.is_none() {
            notes.push("note.lb_member_length");
        }
        if br.cb.is_none() {
            notes.push("note.cb_one");
        }
        let mut bsteps = vec![
            S::number(
                "class",
                "step.class",
                "Table 5.2 (flange c/tf, web c/tw)",
                cls as f64,
                0,
            ),
            S::fixed(
                if cls <= 2 { "Wpl" } else { "Wel" },
                "step.zx",
                "",
                w,
                1e6,
                "cm³",
                1,
            ),
            S::q("fy", "step.fy", "", fy, Quantity::Stress),
            S::q("Mc,Rd", "step.mpl", "W · fy / γM0", mc, Quantity::Moment),
        ];
        bsteps.extend(lsteps);
        bsteps.push(S::q(
            "MRd",
            "step.mrd",
            "min(Mc,Rd; Mb,Rd)",
            m_rd,
            Quantity::Moment,
        ));
        match ctx.element.member_kind() {
            Some(MemberKind::Beam) => {
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.m_max) {
                    out.push(
                        ctx.result(
                            ID,
                            "6.2.5 / 6.3.2",
                            "check.bending",
                            &r.combination,
                            Quantity::Moment,
                            r.m_max,
                            m_rd,
                            &notes,
                        )
                        .with_steps(bsteps.clone()),
                    );
                }
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.v_max) {
                    let av = (s.area - 2.0 * s.bf * s.tf + s.tw * s.tf).max(s.h * s.tw);
                    let v_rd = av * fy / (3f64.sqrt() * gm0);
                    out.push(
                        ctx.result(
                            ID,
                            "6.2.6",
                            "check.shear",
                            &r.combination,
                            Quantity::Force,
                            r.v_max,
                            v_rd,
                            &["note.web_compact"],
                        )
                        .with_steps(vec![
                            S::q(
                                "Av",
                                "step.aw",
                                "A − 2·b·tf + tw·tf ≥ hw·tw (r = 0)",
                                av,
                                Quantity::Area,
                            ),
                            S::q(
                                "Vpl,Rd",
                                "step.vrd",
                                "Av · fy / (√3 · γM0)",
                                v_rd,
                                Quantity::Force,
                            ),
                        ]),
                    );
                }
                if let Some(r) = ctx.governing(LimitState::Sls, |r| r.deflection) {
                    out.push(
                        ctx.result(
                            ID,
                            "National Annex (L/250)",
                            "check.deflection",
                            &r.combination,
                            Quantity::Deflection,
                            r.deflection,
                            r.length / 250.0,
                            &["note.deflection_national_annex"],
                        )
                        .with_steps(vec![
                            S::q("L", "step.span", "", r.length, Quantity::Length),
                            S::q(
                                "w",
                                "step.deflection",
                                "",
                                r.deflection,
                                Quantity::Deflection,
                            ),
                            S::q(
                                "wlim",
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
                let mz_rd = s.zy * fy / gm0;
                let worst = ctx
                    .results
                    .iter()
                    .filter(|r| r.limit_state == LimitState::Uls)
                    .map(|r| {
                        let (nb, _) = buckling(&s, fy, e, r.length, gm1);
                        let n = r.n.max(0.0);
                        let my = r.m_pos.abs().max(r.m_neg.abs());
                        let mz = r.m_minor.abs();
                        (r, n / nb + my / m_rd + mz / mz_rd, n, nb, my, mz)
                    })
                    .max_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((r, ratio, n, nb, my, mz)) = worst {
                    let (_, steps) = buckling(&s, fy, e, r.length, gm1);
                    out.push(
                        ctx.result(
                            ID,
                            "6.3.1",
                            "check.compression",
                            &r.combination,
                            Quantity::Force,
                            n,
                            nb,
                            &["note.k_equal_one"],
                        )
                        .with_steps(steps),
                    );
                    if my > 1e-6 || mz > 1e-6 {
                        let mut notes = notes.clone();
                        notes.push("note.linear_interaction");
                        out.push(
                            ctx.result(
                                ID,
                                "6.3.3 (conservative)",
                                "check.combined",
                                &r.combination,
                                Quantity::Ratio,
                                ratio,
                                1.0,
                                &notes,
                            )
                            .with_steps(vec![
                                S::q("NEd", "step.n_sd", "", n, Quantity::Force),
                                S::q("Nb,Rd", "step.nrd", "6.3.1", nb, Quantity::Force),
                                S::q("My,Ed", "step.mx_sd", "", my, Quantity::Moment),
                                S::q(
                                    "My,Rd",
                                    "step.mrd",
                                    "min(Mc,Rd; Mb,Rd)",
                                    m_rd,
                                    Quantity::Moment,
                                ),
                                S::q("Mz,Ed", "step.my_sd", "", mz, Quantity::Moment),
                                S::q(
                                    "Mz,Rd",
                                    "step.my_rd",
                                    "Wpl,z · fy / γM0",
                                    mz_rd,
                                    Quantity::Moment,
                                ),
                                S::number(
                                    "η",
                                    "step.interaction",
                                    "NEd/Nb,Rd + My,Ed/My,Rd + Mz,Ed/Mz,Rd",
                                    ratio,
                                    3,
                                ),
                                S::number("lim", "step.limit", "", 1.0, 2),
                            ]),
                        );
                    }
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

    #[test]
    fn ipe300_is_class_1_and_braced_bending_is_plastic() {
        let s = IShape::from(&crate::catalog::lookup("IPE300").unwrap()).unwrap();
        let g = material::grade("S355").unwrap();
        assert_eq!(class(&s, g.fy), 1);
        let (mb, _) = lateral_torsional(&s, g.fy, g.e, 0.3, 1.0, s.zx, 1.0);
        assert!((mb - s.zx * g.fy).abs() / mb < 1e-9);
        let (long, _) = lateral_torsional(&s, g.fy, g.e, 8.0, 1.0, s.zx, 1.0);
        assert!(long < 0.6 * mb);
    }

    #[test]
    fn chi_matches_the_curve_formula() {
        // λ̄ = 1.0, curve b (α = 0.34): Φ = 0.5·(1 + 0.34·0.8 + 1) = 1.136, χ = 0.5970
        assert!((chi(0.34, 1.0, 0.2) - 0.5970).abs() < 1e-4);
    }

    /// PS 500x300x8x12.5 (bf/2tf = 12, h/tw = 59.4, kc = 0.519) in A572-50, used by the
    /// welded-section benchmarks; `welded = false` gives the same geometry as a rolled row.
    fn ps_500x300(welded: bool) -> core_bim::SectionProperties {
        let mut s = crate::shape::parametric(&core_bim::ParametricSection::WeldedI {
            d: 0.5,
            bf: 0.3,
            tw: 0.008,
            tf: 0.0125,
        })
        .unwrap();
        if !welded {
            s.fabrication = core_bim::Fabrication::Rolled;
        }
        s
    }

    /// Flexural buckling about z-z, L = 4 m, by hand: λ̄ = 0.7494; welded I (Table 6.2,
    /// tf ≤ 40 mm) curve c, Nb,Rd = 2705.3 kN; rolled with h/b > 1.2 curve b, 2943.8 kN.
    #[test]
    fn welded_sections_use_their_buckling_curve() {
        let w = IShape::from(&ps_500x300(true)).unwrap();
        let r = IShape::from(&ps_500x300(false)).unwrap();
        let (nw, _) = buckling(&w, 345e6, 200e9, 4.0, 1.0);
        let (nr, _) = buckling(&r, 345e6, 200e9, 4.0, 1.0);
        assert!((nw - 2_705_254.5).abs() / nw < 1e-4, "{nw}");
        assert!((nr - 2_943_781.2).abs() / nr < 1e-4, "{nr}");
    }
}
