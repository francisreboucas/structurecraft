//! ANSI/AISC 360-22 (LRFD) — subset for doubly symmetric I shapes, rolled or built-up (welded
//! flanges use λrf = 0.95√(kc·E/FL) of Table B4.1b case 11), with calculation
//! records. Implemented: flexure about the major axis (F2 yielding and lateral-torsional
//! buckling, F3 flange local buckling), shear (G2.1), compression (E3, flexural buckling about
//! the minor axis, K = 1), combined forces (H1.1) and deflection (L/360). Lb and Cb come from
//! the `steel.design` extension like the NBR 8800 checks. Slender elements (E7) and slender
//! webs (F4/F5) are not covered and are reported.

use core_bim::{LimitState, MaterialFamily, MemberKind};
use design_codes::{CheckContext, CheckResult, CheckStep as S, DesignCode};
use i18n::Quantity;

use crate::material;
use crate::nbr8800::bracing;
use crate::shape::IShape;

const ID: &str = "aisc360:2022";
pub const PHI_B: f64 = 0.90;
pub const PHI_C: f64 = 0.90;

pub struct Aisc360;

/// Nominal major-axis flexural strength Mn (F2/F3) and the governing limit state.
pub fn flexure(s: &IShape, fy: f64, e: f64, lb: f64, cb: f64) -> (f64, &'static str, Vec<S>) {
    let mp = fy * s.zx;
    let sx = s.wx;
    let ho = s.d - s.tf;
    let rts = ((s.iy * s.cw).sqrt() / sx).sqrt();
    let lp = 1.76 * s.ry * (e / fy).sqrt();
    let jc = s.j / (sx * ho);
    let lr = 1.95 * rts * e / (0.7 * fy)
        * (jc + (jc * jc + 6.76 * (0.7 * fy / e).powi(2)).sqrt()).sqrt();
    let mn_ltb = if lb <= lp {
        mp
    } else if lb <= lr {
        (cb * (mp - (mp - 0.7 * fy * sx) * (lb - lp) / (lr - lp))).min(mp)
    } else {
        let x = lb / rts;
        let fcr =
            cb * std::f64::consts::PI.powi(2) * e / (x * x) * (1.0 + 0.078 * jc * x * x).sqrt();
        (fcr * sx).min(mp)
    };
    let lf = s.bf / (2.0 * s.tf);
    let lpf = 0.38 * (e / fy).sqrt();
    // kc = 4/√(h/tw) within 0.35…0.76; FL = 0.7·Fy for doubly symmetric sections
    let kc = (4.0 / (s.h / s.tw).sqrt()).clamp(0.35, 0.76);
    let lrf = if s.welded {
        0.95 * (kc * e / (0.7 * fy)).sqrt()
    } else {
        1.0 * (e / fy).sqrt()
    };
    let mn_flb = if lf <= lpf {
        mp
    } else if lf <= lrf {
        mp - (mp - 0.7 * fy * sx) * (lf - lpf) / (lrf - lpf)
    } else {
        // slender flange (F3-2)
        0.9 * e * kc * sx / (lf * lf)
    };
    let (mn, mode) = if mn_ltb <= mn_flb {
        (mn_ltb, "LTB")
    } else {
        (mn_flb, "FLB")
    };
    let steps = vec![
        S::fixed("Zx", "step.zx", "", s.zx, 1e6, "cm³", 1),
        S::q("Fy", "step.fy", "", fy, Quantity::Stress),
        S::q("Mp", "step.mpl", "Fy · Zx", mp, Quantity::Moment),
        S::q("Lb", "step.lb", "", lb, Quantity::Length),
        S::number("Cb", "step.cb", "", cb, 2),
        S::q("Lp", "step.lp", "1.76 · ry · √(E/Fy)", lp, Quantity::Length),
        S::q(
            "Lr",
            "step.lr",
            "1.95·rts·E/(0.7Fy)·√(Jc/(Sx·ho) + √((Jc/(Sx·ho))² + 6.76(0.7Fy/E)²))",
            lr,
            Quantity::Length,
        ),
        S::q(
            "Mn,LTB",
            "step.m_flt",
            "F2-1 … F2-4",
            mn_ltb,
            Quantity::Moment,
        ),
        S::number(
            "bf/2tf",
            "step.lambda_flange",
            if s.welded {
                "λpf = 0.38√(E/Fy), λrf = 0.95√(kc·E/FL), FL = 0.7Fy (built-up)"
            } else {
                "λpf = 0.38√(E/Fy), λrf = 1.0√(E/Fy)"
            },
            lf,
            2,
        ),
        S::q(
            "Mn,FLB",
            "step.m_flm",
            "F3-1 / F3-2",
            mn_flb,
            Quantity::Moment,
        ),
        S::number("φb", "step.phi", "", PHI_B, 2),
    ];
    (mn, mode, steps)
}

/// Resistance factor for shear in the flanges (G1; φv = 1.0 of G2.1(a) is for webs only).
const PHI_V_FLANGES: f64 = 0.9;

/// Nominal shear strength parallel to the flanges of an I-shape (G6): each flange resists
/// 0.6·Fy·bf·tf·Cv2 with h/tw = bf / 2tf and kv = 1.2 (G2.2).
pub fn weak_axis_shear(s: &IShape, fy: f64, e: f64) -> (f64, Vec<S>) {
    let kv = 1.2;
    let lambda = s.bf / (2.0 * s.tf);
    let lp = 1.10 * (kv * e / fy).sqrt();
    let lr = 1.37 * (kv * e / fy).sqrt();
    let cv2 = if lambda <= lp {
        1.0
    } else if lambda <= lr {
        lp / lambda
    } else {
        1.51 * kv * e / (lambda * lambda * fy)
    };
    let aw = 2.0 * s.bf * s.tf;
    let vn = 0.6 * fy * aw * cv2;
    let steps = vec![
        S::q("bf", "step.bf", "", s.bf, Quantity::SectionLength),
        S::fixed("tf", "step.tf", "", s.tf, 1e3, "mm", 1),
        S::q(
            "Aw",
            "step.aw",
            "2 · bf · tf (both flanges)",
            aw,
            Quantity::Area,
        ),
        S::number("h/tw", "step.lambda_flange", "bf / 2tf", lambda, 2),
        S::number(
            "Cv2",
            "step.cv2",
            "kv = 1.2; 1.0 if h/tw ≤ 1.10√(kv·E/Fy)",
            cv2,
            3,
        ),
        S::q("Vn", "step.vpl", "0.6 · Fy · Aw · Cv2", vn, Quantity::Force),
        S::number("φv", "step.phi", "", PHI_V_FLANGES, 2),
        S::q(
            "φVn",
            "step.vrd",
            "φv · Vn",
            PHI_V_FLANGES * vn,
            Quantity::Force,
        ),
    ];
    (vn, steps)
}

/// Nominal compressive strength Pn (E3) about the minor axis, K = 1.
pub fn compression(s: &IShape, fy: f64, e: f64, l: f64) -> (f64, Vec<S>) {
    let slender = l / s.ry;
    let fe = std::f64::consts::PI.powi(2) * e / (slender * slender);
    let fcr = if fy / fe <= 2.25 {
        0.658_f64.powf(fy / fe) * fy
    } else {
        0.877 * fe
    };
    let pn = fcr * s.area;
    let steps = vec![
        S::q("Ag", "step.area", "", s.area, Quantity::Area),
        S::number("L/ry", "step.slenderness", "K = 1.0", slender, 1),
        S::q("Fe", "step.fe", "π²E / (L/r)²", fe, Quantity::Stress),
        S::q(
            "Fcr",
            "step.fcr",
            if fy / fe <= 2.25 {
                "0.658^(Fy/Fe) · Fy"
            } else {
                "0.877 · Fe"
            },
            fcr,
            Quantity::Stress,
        ),
        S::number("φc", "step.phi", "", PHI_C, 2),
    ];
    (pn, steps)
}

impl DesignCode for Aisc360 {
    fn id(&self) -> &'static str {
        ID
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["aisc360", "aisc"]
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
            crate::connection_checks::Family::Aisc360,
            ID,
            ctx,
            connection,
        )
    }

    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult> {
        let Some(g) = material::grade(&ctx.element.material.grade) else {
            return vec![];
        };
        let Some(s) = IShape::from(&ctx.props.section) else {
            return vec![ctx.not_covered(ID, "note.section_not_covered")];
        };
        let (fy, e) = (g.fy, g.e);
        let br = bracing(ctx.element);
        let notes_lb: Vec<&str> = [
            (br.lb.is_none(), "note.lb_member_length"),
            (br.cb.is_none(), "note.cb_one"),
        ]
        .into_iter()
        .filter(|x| x.0)
        .map(|x| x.1)
        .collect();
        let mut out = vec![];
        let length = ctx.results.first().map(|r| r.length).unwrap_or(0.0);
        let lb = br.lb.unwrap_or(length).max(1e-3);
        let cb = br.cb.unwrap_or(1.0).clamp(1.0, 3.0);
        if s.h / s.tw > 5.70 * (e / fy).sqrt() {
            out.push(ctx.result(
                ID,
                "F4/F5",
                "check.bending",
                "—",
                Quantity::Moment,
                0.0,
                0.0,
                &["note.slender_web"],
            ));
            return out;
        }
        let (mn, mode, mut fsteps) = flexure(&s, fy, e, lb, cb);
        let m_c = PHI_B * mn;
        fsteps.push(S::q(
            "φMn",
            "step.mrd",
            &format!("φb · Mn — governed by {mode}"),
            m_c,
            Quantity::Moment,
        ));
        match ctx.element.member_kind() {
            Some(MemberKind::Beam) => {
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.m_max) {
                    out.push(
                        ctx.result(
                            ID,
                            "F2 / F3",
                            "check.bending",
                            &r.combination,
                            Quantity::Moment,
                            r.m_max,
                            m_c,
                            &notes_lb,
                        )
                        .with_steps(fsteps.clone()),
                    );
                }
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.v_max) {
                    let aw = s.d * s.tw;
                    let compact = s.h / s.tw <= 2.24 * (e / fy).sqrt();
                    let phi_v = if compact { 1.0 } else { 0.9 };
                    let vn = 0.6 * fy * aw;
                    out.push(
                        ctx.result(
                            ID,
                            "G2.1",
                            "check.shear",
                            &r.combination,
                            Quantity::Force,
                            r.v_max,
                            phi_v * vn,
                            &["note.web_compact"],
                        )
                        .with_steps(vec![
                            S::q("Aw", "step.aw", "d · tw", aw, Quantity::Area),
                            S::number(
                                "h/tw",
                                "step.lambda_web",
                                "≤ 2.24√(E/Fy): φv = 1.0, Cv1 = 1.0",
                                s.h / s.tw,
                                1,
                            ),
                            S::q("Vn", "step.vpl", "0.6 · Fy · Aw · Cv1", vn, Quantity::Force),
                            S::number("φv", "step.phi", "", phi_v, 2),
                            S::q("φVn", "step.vrd", "φv · Vn", phi_v * vn, Quantity::Force),
                        ]),
                    );
                }
                if let Some(r) = ctx.governing(LimitState::Sls, |r| r.deflection) {
                    out.push(
                        ctx.result(
                            ID,
                            "IBC 1604.3 (L/360)",
                            "check.deflection",
                            &r.combination,
                            Quantity::Deflection,
                            r.deflection,
                            r.length / 360.0,
                            &["note.deflection_total"],
                        )
                        .with_steps(vec![
                            S::q("L", "step.span", "", r.length, Quantity::Length),
                            S::q(
                                "Δ",
                                "step.deflection",
                                "",
                                r.deflection,
                                Quantity::Deflection,
                            ),
                            S::q(
                                "Δlim",
                                "step.deflection_limit",
                                "L / 360",
                                r.length / 360.0,
                                Quantity::Deflection,
                            ),
                        ]),
                    );
                }
            }
            Some(MemberKind::Column) => {
                let my_c = PHI_B * (fy * s.zy).min(1.6 * fy * s.wy);
                let worst = ctx
                    .results
                    .iter()
                    .filter(|r| r.limit_state == LimitState::Uls)
                    .map(|r| {
                        let (pn, _) = compression(&s, fy, e, r.length);
                        let pc = PHI_C * pn;
                        let pr = r.n.max(0.0);
                        let mx = r.m_pos.abs().max(r.m_neg.abs());
                        let my = r.m_minor.abs();
                        let pr_pc = pr / pc;
                        let mr = mx / m_c + my / my_c;
                        let ratio = if pr_pc >= 0.2 {
                            pr_pc + 8.0 / 9.0 * mr
                        } else {
                            pr_pc / 2.0 + mr
                        };
                        (r, ratio, pr, pc, mx, my)
                    })
                    .max_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((r, ratio, pr, pc, mx, my)) = worst {
                    let (_, csteps) = compression(&s, fy, e, r.length);
                    let mut steps = csteps.clone();
                    steps.push(S::q(
                        "φPn",
                        "step.nrd",
                        "φc · Fcr · Ag",
                        pc,
                        Quantity::Force,
                    ));
                    out.push(
                        ctx.result(
                            ID,
                            "E3",
                            "check.compression",
                            &r.combination,
                            Quantity::Force,
                            pr,
                            pc,
                            &["note.k_equal_one", "note.no_slender_elements"],
                        )
                        .with_steps(steps),
                    );
                    if mx > 1e-6 || my > 1e-6 {
                        let mut steps = vec![
                            S::q("Pr", "step.n_sd", "", pr, Quantity::Force),
                            S::q("Pc", "step.nrd", "φc · Pn", pc, Quantity::Force),
                            S::q("Mrx", "step.mx_sd", "", mx, Quantity::Moment),
                            S::q(
                                "Mcx",
                                "step.mrd",
                                &format!("φb · Mn — governed by {mode}"),
                                m_c,
                                Quantity::Moment,
                            ),
                            S::q("Mry", "step.my_sd", "", my, Quantity::Moment),
                            S::q(
                                "Mcy",
                                "step.my_rd",
                                "φb · min(Fy·Zy, 1.6·Fy·Sy)",
                                my_c,
                                Quantity::Moment,
                            ),
                        ];
                        let f = if pr / pc >= 0.2 {
                            "Pr/Pc + 8/9·(Mrx/Mcx + Mry/Mcy)"
                        } else {
                            "Pr/(2Pc) + (Mrx/Mcx + Mry/Mcy)"
                        };
                        steps.push(S::number("η", "step.interaction", f, ratio, 3));
                        steps.push(S::number("lim", "step.limit", "", 1.0, 2));
                        let mut notes = notes_lb.clone();
                        notes.push("note.envelope_moments");
                        out.push(
                            ctx.result(
                                ID,
                                "H1.1",
                                "check.combined",
                                &r.combination,
                                Quantity::Ratio,
                                ratio,
                                1.0,
                                &notes,
                            )
                            .with_steps(steps),
                        );
                    }
                }
            }
            _ => {}
        }
        // Shear parallel to the flanges (a member bent about its weak axis): the two flanges
        // resist it as plates of b = bf and h/tw = bf / 2tf, kv = 1.2 (G6, with G2.1 and G2.2).
        if let Some(r) = ctx.governing(LimitState::Uls, |r| r.v_minor)
            && r.v_minor > 0.0
        {
            let (vn, steps) = weak_axis_shear(&s, fy, e);
            out.push(
                ctx.result(
                    ID,
                    "G6",
                    "check.shear_minor",
                    &r.combination,
                    Quantity::Force,
                    r.v_minor,
                    PHI_V_FLANGES * vn,
                    &[],
                )
                .with_steps(steps),
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn braced_beam_reaches_the_plastic_moment_and_long_spans_buckle() {
        let s = IShape::from(&crate::catalog::lookup("W250x25.3").unwrap()).unwrap();
        let g = material::grade("A992").unwrap();
        let (mn, mode, _) = flexure(&s, g.fy, g.e, 0.5, 1.0);
        assert!((mn - g.fy * s.zx).abs() < 1e-6 && mode == "LTB");
        let (long, _, _) = flexure(&s, g.fy, g.e, 6.0, 1.0);
        assert!(long < 0.3 * mn, "{long} vs {mn}");
    }

    #[test]
    fn column_curve_is_continuous_at_the_limit() {
        let s = IShape::from(&crate::catalog::lookup("W200x46.1").unwrap()).unwrap();
        let g = material::grade("A992").unwrap();
        // Fy/Fe = 2.25 ↔ L/r = 4.71√(E/Fy)
        let l = 4.71 * (g.e / g.fy).sqrt() * s.ry;
        let (a, _) = compression(&s, g.fy, g.e, l * 0.999_999);
        let (b, _) = compression(&s, g.fy, g.e, l * 1.000_001);
        assert!((a - b).abs() / a < 1e-3);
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

    /// F3-1 with the built-up flange limit of Table B4.1b case 11 by hand: λ = 12, λpf = 9.149,
    /// λrf = 0.95√(kc·E/0.7Fy) = 19.70, Mn = 708.87 kN·m; rolled (λrf = 24.08) 731.61 kN·m.
    #[test]
    fn built_up_flange_local_buckling() {
        let w = IShape::from(&ps_500x300(true)).unwrap();
        let r = IShape::from(&ps_500x300(false)).unwrap();
        let (mw, mode, _) = flexure(&w, 345e6, 200e9, 0.3, 1.0);
        let (mr, _, _) = flexure(&r, 345e6, 200e9, 0.3, 1.0);
        assert_eq!(mode, "FLB");
        assert!((mw - 708_870.7).abs() / mw < 1e-4, "{mw}");
        assert!((mr - 731_612.9).abs() / mr < 1e-4, "{mr}");
    }
    /// G6 by hand with Fy = 345 MPa, kv = 1.2: λp = 1.10√(kv·E/Fy) = 29.01, λr = 36.13.
    /// bf/2tf = 12 → Cv2 = 1, Vn = 0.6·Fy·2·bf·tf = 1552.5 kN; 31.25 → Cv2 = λp/λ = 0.9284,
    /// 1537.4 kN; 41.67 → Cv2 = 1.51·kv·E/(λ²·Fy) = 0.6051, 751.5 kN.
    #[test]
    fn weak_axis_shear_follows_g6() {
        let welded = |bf: f64, tf: f64| {
            IShape::from(
                &crate::shape::parametric(&core_bim::ParametricSection::WeldedI {
                    d: 0.5,
                    bf,
                    tw: 0.008,
                    tf,
                })
                .unwrap(),
            )
            .unwrap()
        };
        for (bf, tf, expected) in [
            (0.3, 0.0125, 1_552_500.0),
            (0.5, 0.008, 1_537_443.2),
            (0.5, 0.006, 751_472.6),
        ] {
            let (vn, steps) = weak_axis_shear(&welded(bf, tf), 345e6, 200e9);
            assert!((vn - expected).abs() / expected < 1e-6, "{bf}x{tf}: {vn}");
            assert!((steps.last().unwrap().value - 0.9 * vn).abs() < 1e-6);
        }
    }
}
