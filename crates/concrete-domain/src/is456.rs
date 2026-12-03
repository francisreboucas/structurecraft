//! IS 456:2000 (limit state method) — subset with calculation records. Beams: flexure of the
//! bottom (sagging) and top (hogging) bars (Annex G-1.1, xu ≤ xu,max of 38.1), minimum tension
//! steel (26.5.1.1), shear with τc of Table 19 (closed form of SP 16) and vertical stirrups
//! (40.4) up to τc,max (Table 20), deflection L/250 (23.2). Columns: axial strength (39.3) and
//! biaxial bending (39.6) with Mu1 from strain compatibility (38.1 stress block), the minimum
//! eccentricity (25.4), the additional moments of slender columns (39.7) and αn from Pu/Puz. Fe 500 reinforcement; classes "M25" → fck = 25 MPa.

use core_bim::{LimitState, MaterialFamily, MemberKind, SectionRef};
use design_codes::{CheckContext, CheckResult, CheckStep as S, DesignCode};
use i18n::Quantity;

use crate::{material, reinforcement, section, slab, slender};

const ID: &str = "is456:2000";
pub const FY: f64 = 500e6;
const ES: f64 = 200e9;
/// xu,max/d for Fe 500 (38.1, note).
pub const XU_MAX: f64 = 0.46;

pub struct Is456;

/// Flexural strength of a singly reinforced rectangle (G-1.1) with its record.
pub fn flexure(b: f64, d: f64, ast: f64, fck: f64, fy: f64) -> (f64, Vec<S>) {
    let xu = 0.87 * fy * ast / (0.36 * fck * b);
    let mu_lim = 0.36 * fck * b * XU_MAX * d * (d - 0.42 * XU_MAX * d);
    let mu = if xu <= XU_MAX * d {
        0.87 * fy * ast * d * (1.0 - ast * fy / (b * d * fck))
    } else {
        mu_lim
    };
    let steps = vec![
        S::q("Ast", "step.as_prov", "", ast, Quantity::Area),
        S::q(
            "xu",
            "step.neutral_axis",
            "0.87·fy·Ast / (0.36·fck·b)",
            xu,
            Quantity::SectionLength,
        ),
        S::number("xu/d", "step.x_over_d", "≤ 0.46 (Fe 500)", xu / d, 3),
        S::q(
            "Mu,lim",
            "step.mlim",
            "0.36·fck·b·xu,max·(d − 0.42·xu,max)",
            mu_lim,
            Quantity::Moment,
        ),
        S::q(
            "Mu,R",
            "step.mrd",
            "0.87·fy·Ast·d·(1 − Ast·fy/(b·d·fck)), ≤ Mu,lim",
            mu,
            Quantity::Moment,
        ),
    ];
    (mu, steps)
}

/// Design shear strength of concrete τc (Table 19, closed form used in SP 16) for pt in %.
pub fn tau_c(fck: f64, pt: f64) -> f64 {
    let f = fck / 1e6;
    let beta = (0.8 * f / (6.89 * pt.max(0.15))).max(1.0);
    0.85 * (0.8 * f).sqrt() * ((1.0 + 5.0 * beta).sqrt() - 1.0) / (6.0 * beta) * 1e6
}

/// Maximum shear stress τc,max (Table 20).
pub fn tau_c_max(fck: f64) -> f64 {
    let f = fck / 1e6;
    let t = [
        (20.0, 2.8),
        (25.0, 3.1),
        (30.0, 3.5),
        (35.0, 3.7),
        (40.0, 4.0),
    ];
    t.iter()
        .rev()
        .find(|(g, _)| f >= *g)
        .map_or(2.8, |(_, v)| *v)
        * 1e6
}

/// Exponent αn of 39.6 from Pu/Puz (1.0 at ≤ 0.2, 2.0 at ≥ 0.8, linear between).
pub fn alpha_n(ratio: f64) -> f64 {
    (1.0 + (ratio - 0.2) / 0.6).clamp(1.0, 2.0)
}

/// Design moment of a braced column about one axis (25.4, 39.7): the minimum eccentricity
/// emin = l/500 + D/30 ≥ 20 mm, and for lex/D > 12 the additional moment
/// Ma = Pu·D/2000·(lex/D)² (k = 1, conservative) added to the initial moment
/// max(0.4·M1 + 0.6·M2, 0.4·M2) (39.7.1, note 1). Returns (Mu, emin, record).
pub fn design_moment(
    pu: f64,
    end: slender::EndMoments,
    d: f64,
    l: f64,
    le: f64,
    axis: &str,
) -> (f64, f64, Vec<S>) {
    let s = |sym: &str| format!("{sym},{axis}");
    let emin = (l / 500.0 + d / 30.0).max(0.02);
    let ratio = le / d;
    let ma = if ratio > 12.0 {
        pu * d / 2000.0 * ratio * ratio
    } else {
        0.0
    };
    let mu = (end.equivalent() + ma)
        .max(end.ma)
        .max(end.envelope)
        .max(pu * emin);
    let steps = vec![
        S::q(
            &s("emin"),
            "step.e0",
            "max(l/500 + D/30; 20 mm) (25.4)",
            emin,
            Quantity::SectionLength,
        ),
        S::number(
            &s("lex/D"),
            "step.slenderness",
            "slender when > 12 (25.1.2)",
            ratio,
            1,
        ),
        S::q(
            &s("Ma"),
            "step.m2d",
            "Pu·D/2000·(lex/D)² (39.7.1, k = 1)",
            ma,
            Quantity::Moment,
        ),
        S::q(
            &s("Mu"),
            "step.md_tot",
            "max(0.4·M1 + 0.6·M2 ≥ 0.4·M2, + Ma; M2; Mmax; Pu·emin)",
            mu,
            Quantity::Moment,
        ),
    ];
    (mu, emin, steps)
}

impl DesignCode for Is456 {
    fn id(&self) -> &'static str {
        ID
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["is456", "is-456"]
    }
    fn family(&self) -> MaterialFamily {
        MaterialFamily::Concrete
    }

    fn check_slab_punching(
        &self,
        ctx: &CheckContext,
        slab: &core_bim::Element,
        above: Option<&CheckContext>,
    ) -> Vec<CheckResult> {
        crate::slab::punching(crate::footing::Family::Is456, ID, ctx, slab, above)
    }

    fn check_strip_footing(
        &self,
        on: &[CheckContext],
        footing: &core_bim::Element,
    ) -> Vec<CheckResult> {
        crate::strip_footing::check(crate::footing::Family::Is456, ID, on, footing)
    }

    fn check_pile_cap(
        &self,
        ctx: &CheckContext,
        cap: &core_bim::Element,
        piles: &[&core_bim::Element],
    ) -> Vec<CheckResult> {
        crate::pile_cap::check(crate::footing::Family::Is456, ID, ctx, cap, piles)
    }

    fn check_footing(&self, ctx: &CheckContext, footing: &core_bim::Element) -> Vec<CheckResult> {
        crate::footing::check(crate::footing::Family::Is456, ID, ctx, footing)
    }

    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult> {
        if matches!(ctx.element.kind, core_bim::ElementKind::Slab { .. }) {
            let Some(c) = material::grade(&ctx.element.material.grade) else {
                return vec![];
            };
            let fck = c.fck;
            let fy = material::fyk_or(ctx.element, FY);
            return slab::check(
                ctx,
                &slab::Rules {
                    code: ID,
                    flexure_clause: "G-1.1 / 26.5.2.1",
                    as_min: &|h, _| (0.0012 * h, "0.12 %·b·D (26.5.2.1)"),
                    strength: &|d, as_, fy| flexure(1.0, d, as_, fck, fy),
                    fyk: fy,
                    deflection_ratio: 250.0,
                    deflection_clause: "23.2 (L/250)",
                },
            );
        }
        let Some(c) = material::grade(&ctx.element.material.grade) else {
            return vec![];
        };
        let Some(SectionRef::Rectangular { b, h }) = ctx.element.section().cloned() else {
            return vec![];
        };
        let fck = c.fck;
        // the element's bars (RFC 0011): Fe 500 unless its reinforcement names a grade
        let (fy, fyt) = (
            material::fyk_or(ctx.element, FY),
            material::fywk_or(ctx.element, FY),
        );
        let mut out = vec![];
        match ctx.element.member_kind() {
            Some(MemberKind::Beam) => {
                let rebar = reinforcement::get(ctx.element);
                let d = rebar.as_ref().map_or(h - 0.05, |r| r.effective_depth(h));
                let as_min = 0.85 / (fy / 1e6) * b * d;
                for (sagging, key, pick) in [
                    (
                        true,
                        "check.flexure_bottom",
                        (|r: &analysis_engine::MemberResult| r.m_pos)
                            as fn(&analysis_engine::MemberResult) -> f64,
                    ),
                    (
                        false,
                        "check.flexure_top",
                        |r: &analysis_engine::MemberResult| -r.m_neg,
                    ),
                ] {
                    let Some(r) = ctx.governing(LimitState::Uls, pick) else {
                        continue;
                    };
                    let mu = pick(r);
                    if mu <= 0.0 {
                        continue;
                    }
                    let bars = rebar
                        .as_ref()
                        .and_then(|rb| if sagging { Some(rb.bottom) } else { rb.top });
                    let d_bars = match (&rebar, sagging) {
                        (Some(rb), false) => rb
                            .top
                            .map(|t| h - rb.cover - rb.stirrup_diameter - t.diameter / 2.0)
                            .unwrap_or(d),
                        _ => d,
                    };
                    match bars {
                        Some(bs) => {
                            let (m_r, mut steps) = flexure(b, d_bars, bs.area(), fck, fy);
                            steps.insert(0, S::q("Mu", "step.md", "", mu, Quantity::Moment));
                            steps.insert(
                                1,
                                S::q(
                                    "d",
                                    "step.effective_depth",
                                    "",
                                    d_bars,
                                    Quantity::SectionLength,
                                ),
                            );
                            steps.insert(
                                2,
                                S::q(
                                    "As,min",
                                    "step.as_min",
                                    "0.85·b·d/fy (26.5.1.1)",
                                    as_min,
                                    Quantity::Area,
                                ),
                            );
                            let mut notes: Vec<&str> = vec!["note.single_reinforcement"];
                            if bs.area() < as_min {
                                notes.push("note.below_minimum_steel");
                            }
                            if 0.87 * fy * bs.area() / (0.36 * fck * b) > XU_MAX * d_bars {
                                notes.push("note.over_reinforced");
                            }
                            out.push(
                                ctx.result(
                                    ID,
                                    "G-1.1 / 38.1",
                                    key,
                                    &r.combination,
                                    Quantity::Moment,
                                    mu,
                                    m_r,
                                    &notes,
                                )
                                .with_steps(steps),
                            );
                        }
                        None => out.push(ctx.result(
                            ID,
                            "38.1",
                            key,
                            &r.combination,
                            Quantity::Moment,
                            mu,
                            0.0,
                            &["note.no_bars_at_face"],
                        )),
                    }
                }
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.v_max) {
                    let pt = rebar
                        .as_ref()
                        .map_or(0.0, |rb| 100.0 * rb.bottom.area() / (b * d));
                    let tc = tau_c(fck, pt);
                    let vc = tc * b * d;
                    let (asv, sv) = rebar.as_ref().map_or((0.0, 1.0), |rb| {
                        (
                            2.0 * std::f64::consts::PI * rb.stirrup_diameter.powi(2) / 4.0,
                            rb.stirrup_spacing,
                        )
                    });
                    let vus = 0.87 * fyt * asv * d / sv;
                    let v_max = tau_c_max(fck) * b * d;
                    let v_r = (vc + vus).min(v_max);
                    out.push(
                        ctx.result(
                            ID,
                            "40.2 / 40.4",
                            "check.shear",
                            &r.combination,
                            Quantity::Force,
                            r.v_max,
                            v_r,
                            &["note.tau_c_formula"],
                        )
                        .with_steps(vec![
                            S::number("pt", "step.rho", "100·Ast/(b·d) (%)", pt, 3),
                            S::q(
                                "τc",
                                "step.tau_c",
                                "Table 19 (SP 16 closed form)",
                                tc,
                                Quantity::Stress,
                            ),
                            S::q("Vc", "step.vc", "τc · b · d", vc, Quantity::Force),
                            S::q("Vus", "step.vs", "0.87·fy·Asv·d/sv", vus, Quantity::Force),
                            S::q(
                                "τc,max·b·d",
                                "step.vrd2",
                                "Table 20",
                                v_max,
                                Quantity::Force,
                            ),
                            S::q(
                                "VuR",
                                "step.vrd",
                                "min(Vc + Vus; τc,max·b·d)",
                                v_r,
                                Quantity::Force,
                            ),
                        ]),
                    );
                }
                if let Some(r) = ctx.governing(LimitState::Sls, |r| r.deflection) {
                    out.push(
                        ctx.result(
                            ID,
                            "23.2 (L/250)",
                            "check.deflection",
                            &r.combination,
                            Quantity::Deflection,
                            r.deflection,
                            r.length / 250.0,
                            &["note.elastic_uncracked"],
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
                                "L / 250",
                                r.length / 250.0,
                                Quantity::Deflection,
                            ),
                        ]),
                    );
                }
            }
            Some(MemberKind::Column | MemberKind::Wall) => {
                out.extend(crate::wall::check(crate::footing::Family::Is456, ID, ctx));
                let ag = b * h;
                let (asc, dp, provided) =
                    reinforcement::column_steel(ctx.element, 0.008 * ag, 0.05);
                out.extend(reinforcement::min_steel_check(
                    ctx,
                    ID,
                    "26.5.3.1",
                    0.008 * ag,
                    "0.8 %·Ag",
                ));
                let pu_r = 0.4 * fck * (ag - asc) + 0.67 * fy * asc;
                let puz = 0.45 * fck * (ag - asc) + 0.75 * fy * asc;
                let block = section::Block {
                    stress: 0.36 / 0.84 * fck,
                    depth_factor: 0.84,
                    eps_cu: 0.0035,
                };
                let steel = section::Steel {
                    fy: 0.87 * fy,
                    es: ES,
                };
                let bars = if provided {
                    "note.bars_lumped_faces"
                } else {
                    "note.as_assumed_is456"
                };
                let asc_step = if provided {
                    S::q("Asc", "step.as_column", "provided", asc, Quantity::Area)
                } else {
                    S::q(
                        "Asc",
                        "step.as_min_column",
                        "0.8 % · Ag (26.5.3.1)",
                        asc,
                        Quantity::Area,
                    )
                };
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.n) {
                    out.push(
                        ctx.result(
                            ID,
                            "39.3",
                            "check.axial",
                            &r.combination,
                            Quantity::Force,
                            r.n,
                            pu_r,
                            &["note.no_second_order", bars],
                        )
                        .with_steps(vec![
                            S::q("Ag", "step.ac", "b · D", ag, Quantity::Area),
                            asc_step.clone(),
                            S::q(
                                "Pu",
                                "step.nrd_concrete",
                                "0.4·fck·Ac + 0.67·fy·Asc (e ≤ 0.05D)",
                                pu_r,
                                Quantity::Force,
                            ),
                        ]),
                    );
                }
                let design = slender::ColumnDesign::get(ctx.element);
                let worst = ctx
                    .results
                    .iter()
                    .filter(|r| r.limit_state == LimitState::Uls && r.n > 0.0)
                    .map(|r| {
                        let (mx, _, sx) = design_moment(
                            r.n,
                            slender::end_moments(r, true),
                            h,
                            r.length,
                            design.le(r.length, true),
                            "x",
                        );
                        let (my, _, sy) = design_moment(
                            r.n,
                            slender::end_moments(r, false),
                            b,
                            r.length,
                            design.le(r.length, false),
                            "y",
                        );
                        let rx = section::m_resist(b, h, asc / 2.0, dp, block, steel, r.n);
                        let ry = section::m_resist(h, b, asc / 2.0, dp, block, steel, r.n);
                        let an = alpha_n(r.n / puz);
                        let ratio = match (rx, ry) {
                            (Some(x), Some(y)) if x > 0.0 && y > 0.0 => {
                                (mx / x).powf(an) + (my / y).powf(an)
                            }
                            _ => f64::INFINITY,
                        };
                        (r, ratio, rx.unwrap_or(0.0), ry.unwrap_or(0.0), an, sx, sy)
                    })
                    .max_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((r, ratio, rx, ry, an, sx, sy)) = worst {
                    let mut notes = vec![bars, "note.braced_column", "note.additional_moment_k1"];
                    if design.is_default() {
                        notes.push("note.k_equal_one");
                    }
                    let mut steps = vec![
                        S::q("Pu", "step.n_sd", "", r.n, Quantity::Force),
                        asc_step,
                        S::q("d'", "step.d_prime", "", dp, Quantity::SectionLength),
                    ];
                    steps.extend(sx);
                    steps.push(S::q(
                        "Mux1",
                        "step.mrd_x",
                        "at Pu (38.1: 0.36·fck·xu at 0.42·xu, εcu = 3.5 ‰)",
                        rx,
                        Quantity::Moment,
                    ));
                    steps.extend(sy);
                    steps.push(S::q(
                        "Muy1",
                        "step.mrd_y",
                        "at Pu (38.1)",
                        ry,
                        Quantity::Moment,
                    ));
                    steps.push(S::q(
                        "Puz",
                        "step.p0",
                        "0.45·fck·Ac + 0.75·fy·Asc",
                        puz,
                        Quantity::Force,
                    ));
                    steps.push(S::number(
                        "αn",
                        "step.biaxial_exponent",
                        "Pu/Puz: 0.2 → 1.0, 0.8 → 2.0",
                        an,
                        3,
                    ));
                    steps.push(S::number(
                        "η",
                        "step.interaction",
                        "(Mux/Mux1)^αn + (Muy/Muy1)^αn",
                        ratio,
                        3,
                    ));
                    steps.push(S::number("lim", "step.limit", "", 1.0, 2));
                    out.push(
                        ctx.result(
                            ID,
                            "39.6 / 39.7 / 25.4",
                            "check.oblique_bending",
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
            _ => {}
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SP 16 Table 61 style check: M25, pt = 0.50 % → τc ≈ 0.49 MPa (Table 19: 0.49).
    #[test]
    fn tau_c_matches_table_19() {
        assert!((tau_c(25e6, 0.50) / 1e6 - 0.49).abs() < 0.01);
        assert!((tau_c(20e6, 1.00) / 1e6 - 0.62).abs() < 0.01);
        assert_eq!(tau_c_max(32e6), 3.5e6);
    }

    /// b = 230, d = 450 mm, Ast = 942 mm² (3 ϕ20), M25, Fe 500:
    /// xu = 0.87·500·942/(0.36·25·230) = 198 mm < 0.46·450 = 207 mm (under-reinforced).
    #[test]
    fn flexure_under_reinforced() {
        let (mu, _) = flexure(0.23, 0.45, 942e-6, 25e6, FY);
        let expect = 0.87 * 500e6 * 942e-6 * 0.45 * (1.0 - 942e-6 * 500e6 / (0.23 * 0.45 * 25e6));
        assert!((mu - expect).abs() < 1e-6);
        assert!((alpha_n(0.5) - 1.5).abs() < 1e-12);
    }
}
