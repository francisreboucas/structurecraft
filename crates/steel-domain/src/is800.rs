//! IS 800:2007 (limit state method) — subset for doubly symmetric I shapes, rolled or welded
//! (welded flange limits of Table 2, αLT = 0.49 and the welded classes of Table 10), with
//! calculation records. Implemented: section classification (Table 2), design bending strength
//! of laterally supported beams (8.2.1.2, with the 1.2·Ze·fy/γm0 limit of simply supported
//! beams) and laterally unsupported beams (8.2.2, elastic Mcr of 8.2.2.1 and αLT = 0.21 for rolled
//! sections), shear (8.4), compression about the minor axis (7.1.2, buckling class b or c of
//! Table 10), a conservative linear P + M interaction (9.3.1) and deflection L/300 (Table 6).
//! Axes follow IS 800: z-z is the major axis and y-y the minor one. Slender sections are not
//! covered.

use core_bim::{LimitState, MaterialFamily, MemberKind};
use design_codes::{CheckContext, CheckResult, CheckStep as S, DesignCode, ParamSpec};
use i18n::Quantity;

use crate::material;
use crate::nbr8800::bracing;
use crate::shape::IShape;

const ID: &str = "is800:2007";
/// γm0, resistance governed by yielding: a parameter an environment may set (RFC 0014).
pub const GAMMA_M0: ParamSpec = ParamSpec {
    id: "gamma_m0",
    symbol: "γm0",
    default: 1.10,
    min: 1.0,
    max: 1.5,
    clause: "5.4.1 Table 5",
};
/// Shear modulus of steel (2.2.4.1).
const G_STEEL: f64 = 76.9e9;

pub struct Is800;

/// Section class (Table 2): 1 plastic, 2 compact, 3 semi-compact, 4 slender. Flange outstand
/// b/tf with b = bf/2 (rolled 9.4ε/10.5ε/15.7ε, welded 8.4ε/9.4ε/13.6ε), web d/tw with the
/// neutral axis at mid-depth.
pub fn class(s: &IShape, fy: f64) -> u8 {
    let eps = (250e6 / fy).sqrt();
    let f = (s.bf / 2.0) / s.tf;
    let w = s.h / s.tw;
    let limits = if s.welded {
        [8.4, 9.4, 13.6]
    } else {
        [9.4, 10.5, 15.7]
    };
    let flange = limits
        .iter()
        .position(|k| f <= k * eps)
        .map_or(4, |i| i as u8 + 1);
    let web = [84.0, 105.0, 126.0]
        .iter()
        .position(|k| w <= k * eps)
        .map_or(4, |i| i as u8 + 1);
    flange.max(web)
}

/// Stress reduction factor χ (7.1.2.1 / 8.2.2) for imperfection factor α and slenderness λ.
pub fn chi(alpha: f64, lambda: f64) -> f64 {
    let phi = 0.5 * (1.0 + alpha * (lambda - 0.2) + lambda * lambda);
    (1.0 / (phi + (phi * phi - lambda * lambda).max(0.0).sqrt())).min(1.0)
}

/// Design bending strength (8.2.1.2 and 8.2.2) and its record.
pub fn bending(s: &IShape, fy: f64, e: f64, llt: f64, cls: u8, gm0: f64) -> (f64, Vec<S>) {
    let beta_b = if cls <= 2 { 1.0 } else { s.wx / s.zx };
    let supported = (beta_b * s.zx * fy / gm0).min(1.2 * s.wx * fy / gm0);
    let pi2 = std::f64::consts::PI.powi(2);
    let mcr =
        (pi2 * e * s.iy / (llt * llt) * (G_STEEL * s.j + pi2 * e * s.cw / (llt * llt))).sqrt();
    let lambda = (beta_b * s.zx * fy / mcr).sqrt();
    let alpha_lt = if s.welded { 0.49 } else { 0.21 };
    let chi_lt = if lambda <= 0.4 {
        1.0
    } else {
        chi(alpha_lt, lambda)
    };
    let unsupported = beta_b * s.zx * chi_lt * fy / gm0;
    let md = supported.min(unsupported);
    let steps = vec![
        S::number(
            "class",
            "step.class",
            "Table 2 (1 plastic, 2 compact, 3 semi-compact)",
            cls as f64,
            0,
        ),
        S::number(
            "βb",
            "step.beta_b",
            "1.0 (plastic, compact) or Ze/Zp",
            beta_b,
            3,
        ),
        S::fixed("Zp", "step.zx", "", s.zx, 1e6, "cm³", 1),
        S::q("fy", "step.fy", "", fy, Quantity::Stress),
        S::q(
            "Md,s",
            "step.mpl",
            "βb·Zp·fy/γm0 ≤ 1.2·Ze·fy/γm0 (γm0 = 1.10)",
            supported,
            Quantity::Moment,
        ),
        S::q("LLT", "step.lb", "", llt, Quantity::Length),
        S::q(
            "Mcr",
            "step.mcr",
            "√[(π²EIy/LLT²)·(GIt + π²EIw/LLT²)] (8.2.2.1)",
            mcr,
            Quantity::Moment,
        ),
        S::number(
            "λLT",
            "step.lambda_ltb",
            "√(βb·Zp·fy/Mcr) (no LTB when ≤ 0.4)",
            lambda,
            3,
        ),
        S::number(
            "χLT",
            "step.chi",
            if s.welded {
                "αLT = 0.49 (welded)"
            } else {
                "αLT = 0.21 (rolled)"
            },
            chi_lt,
            3,
        ),
        S::q(
            "Md,LT",
            "step.mrd_ltb",
            "βb·Zp·χLT·fy/γm0",
            unsupported,
            Quantity::Moment,
        ),
        S::q("Md", "step.mrd", "min(Md,s; Md,LT)", md, Quantity::Moment),
    ];
    (md, steps)
}

/// Design compressive strength about the minor axis (7.1.2) and its record.
pub fn compression(s: &IShape, fy: f64, e: f64, l: f64, gm0: f64) -> (f64, Vec<S>) {
    let r = s.ry;
    let fcc = std::f64::consts::PI.powi(2) * e / (l / r).powi(2);
    let lambda = (fy / fcc).sqrt();
    // Table 10, y-y: rolled class b (h/bf > 1.2) or c; welded class c (tf ≤ 40 mm) or d
    let (alpha, curve) = match (s.welded, s.d / s.bf > 1.2, s.tf <= 0.040) {
        (false, true, _) => (0.34, "class b (rolled, y-y, h/bf > 1.2)"),
        (false, false, _) => (0.49, "class c (rolled, y-y, h/bf ≤ 1.2)"),
        (true, _, true) => (0.49, "class c (welded, y-y, tf ≤ 40 mm)"),
        (true, _, false) => (0.76, "class d (welded, y-y, tf > 40 mm)"),
    };
    let x = chi(alpha, lambda);
    let pd = s.area * x * fy / gm0;
    let steps = vec![
        S::q("Ae", "step.area", "", s.area, Quantity::Area),
        S::number("KL/r", "step.slenderness", "K = 1, minor axis", l / r, 1),
        S::q("fcc", "step.fcc", "π²E/(KL/r)²", fcc, Quantity::Stress),
        S::number("λ", "step.lambda0", "√(fy/fcc)", lambda, 3),
        S::number("α", "step.alpha", curve, alpha, 2),
        S::number("χ", "step.chi", "1/(φ + √(φ² − λ²))", x, 3),
        S::q("Pd", "step.nrd", "Ae·χ·fy/γm0", pd, Quantity::Force),
    ];
    (pd, steps)
}

impl DesignCode for Is800 {
    fn id(&self) -> &'static str {
        ID
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["is800", "is-800"]
    }
    fn parameters(&self) -> &'static [ParamSpec] {
        &[GAMMA_M0]
    }
    fn family(&self) -> MaterialFamily {
        MaterialFamily::Steel
    }

    fn check_connection(
        &self,
        ctx: &CheckContext,
        connection: &core_bim::Element,
    ) -> Vec<CheckResult> {
        crate::connection_checks::check(
            crate::connection_checks::Family::Is800,
            ID,
            ctx,
            connection,
        )
    }

    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult> {
        let Some(g) = material::grade(&ctx.element.material.grade) else {
            return vec![];
        };
        let gm0 = ctx.param(&GAMMA_M0);
        let Some(s) = IShape::from(&ctx.props.section) else {
            return vec![ctx.not_covered(ID, "note.section_not_covered")];
        };
        let (fy, e) = (g.fy, g.e);
        let cls = class(&s, fy);
        let mut out = vec![];
        if cls == 4 {
            out.push(ctx.result(
                ID,
                "Table 2",
                "check.bending",
                "—",
                Quantity::Moment,
                0.0,
                0.0,
                &["note.slender_section"],
            ));
            return out;
        }
        let br = bracing(ctx.element);
        let length = ctx.results.first().map(|r| r.length).unwrap_or(0.0);
        let llt = br.lb.unwrap_or(length).max(1e-3);
        let (md, bsteps) = bending(&s, fy, e, llt, cls, gm0);
        let mut notes: Vec<&str> = vec![];
        if br.lb.is_none() {
            notes.push("note.lb_member_length");
        }
        match ctx.element.member_kind() {
            Some(MemberKind::Beam) => {
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.m_max) {
                    out.push(
                        ctx.result(
                            ID,
                            "8.2.1.2 / 8.2.2",
                            "check.bending",
                            &r.combination,
                            Quantity::Moment,
                            r.m_max,
                            md,
                            &notes,
                        )
                        .with_steps(bsteps.clone()),
                    );
                }
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.v_max) {
                    let av = s.d * s.tw;
                    let vd = av * fy / (3f64.sqrt() * gm0);
                    out.push(
                        ctx.result(
                            ID,
                            "8.4",
                            "check.shear",
                            &r.combination,
                            Quantity::Force,
                            r.v_max,
                            vd,
                            &["note.web_compact"],
                        )
                        .with_steps(vec![
                            S::q("Av", "step.aw", "h · tw", av, Quantity::Area),
                            S::q("Vd", "step.vrd", "Av·fyw/(√3·γm0)", vd, Quantity::Force),
                        ]),
                    );
                }
                if let Some(r) = ctx.governing(LimitState::Sls, |r| r.deflection) {
                    out.push(
                        ctx.result(
                            ID,
                            "Table 6 (L/300)",
                            "check.deflection",
                            &r.combination,
                            Quantity::Deflection,
                            r.deflection,
                            r.length / 300.0,
                            &[],
                        )
                        .with_steps(vec![
                            S::q("L", "step.span", "", r.length, Quantity::Length),
                            S::q(
                                "δ",
                                "step.deflection",
                                "",
                                r.deflection,
                                Quantity::Deflection,
                            ),
                            S::q(
                                "δlim",
                                "step.deflection_limit",
                                "L / 300",
                                r.length / 300.0,
                                Quantity::Deflection,
                            ),
                        ]),
                    );
                }
            }
            Some(MemberKind::Column) => {
                let ze_y = 2.0 * s.iy / s.bf;
                let mdy = (s.zy * fy / gm0).min(1.2 * ze_y * fy / gm0);
                let worst = ctx
                    .results
                    .iter()
                    .filter(|r| r.limit_state == LimitState::Uls)
                    .map(|r| {
                        let (pd, _) = compression(&s, fy, e, r.length, gm0);
                        let p = r.n.max(0.0);
                        let mz = r.m_pos.abs().max(r.m_neg.abs());
                        let my = r.m_minor.abs();
                        (r, p / pd + mz / md + my / mdy, p, pd, mz, my)
                    })
                    .max_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((r, ratio, p, pd, mz, my)) = worst {
                    let (_, steps) = compression(&s, fy, e, r.length, gm0);
                    out.push(
                        ctx.result(
                            ID,
                            "7.1.2",
                            "check.compression",
                            &r.combination,
                            Quantity::Force,
                            p,
                            pd,
                            &["note.k_equal_one"],
                        )
                        .with_steps(steps),
                    );
                    if mz > 1e-6 || my > 1e-6 {
                        let mut notes = notes.clone();
                        notes.push("note.linear_interaction_is800");
                        out.push(
                            ctx.result(
                                ID,
                                "9.3.1 (conservative)",
                                "check.combined",
                                &r.combination,
                                Quantity::Ratio,
                                ratio,
                                1.0,
                                &notes,
                            )
                            .with_steps(vec![
                                S::q("P", "step.n_sd", "", p, Quantity::Force),
                                S::q("Pd", "step.nrd", "7.1.2", pd, Quantity::Force),
                                S::q("Mz", "step.mx_sd", "", mz, Quantity::Moment),
                                S::q("Mdz", "step.mrd", "8.2.1.2 / 8.2.2", md, Quantity::Moment),
                                S::q("My", "step.my_sd", "", my, Quantity::Moment),
                                S::q(
                                    "Mdy",
                                    "step.my_rd",
                                    "Zp,y·fy/γm0 ≤ 1.2·Ze,y·fy/γm0 (8.2.1.2)",
                                    mdy,
                                    Quantity::Moment,
                                ),
                                S::number(
                                    "η",
                                    "step.interaction",
                                    "P/Pd + Mz/Mdz + My/Mdy",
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
    fn chi_matches_the_curve_formula() {
        // λ = 1.0, class b (α = 0.34): φ = 1.136, χ = 0.5970 (same curve family as Table 9)
        assert!((chi(0.34, 1.0) - 0.5970).abs() < 1e-4);
    }

    #[test]
    fn short_braced_beam_reaches_the_plastic_strength() {
        let s = IShape::from(&crate::catalog::lookup("ISMB300").unwrap()).unwrap();
        let g = material::grade("E250").unwrap();
        let cls = class(&s, g.fy);
        assert!(cls <= 2, "class {cls}");
        let (md, _) = bending(&s, g.fy, g.e, 0.3, cls, GAMMA_M0.default);
        let expect = (s.zx * g.fy / GAMMA_M0.default).min(1.2 * s.wx * g.fy / GAMMA_M0.default);
        assert!((md - expect).abs() / expect < 1e-9);
        let (long, _) = bending(&s, g.fy, g.e, 8.0, cls, GAMMA_M0.default);
        assert!(long < 0.6 * md);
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

    /// Table 2 flange outstand b/tf = 12 with ε = √(250/345) = 0.851: rolled limits 8.0, 8.9,
    /// 13.4 give semi-compact (3); welded limits 7.2, 8.0, 11.6 give slender (4).
    #[test]
    fn welded_flanges_have_tighter_limits() {
        let w = IShape::from(&ps_500x300(true)).unwrap();
        let r = IShape::from(&ps_500x300(false)).unwrap();
        assert_eq!(class(&r, 345e6), 3);
        assert_eq!(class(&w, 345e6), 4);
    }
}
