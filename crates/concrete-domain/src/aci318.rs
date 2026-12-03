//! ACI 318-19 — subset with calculation records. Beams: flexure with the provided bottom
//! (sagging) and top (hogging) bars using the Whitney stress block and the strain-dependent φ
//! (21.2.2), minimum reinforcement (9.6.1.2), shear Vc (22.5.5.1, simplified) plus stirrups
//! (22.5.8.5) with the Vs limit (22.5.1.2), deflection L/360 (Table 24.2.2). Columns (tied):
//! maximum axial strength (22.4.2) and P–M by strain compatibility (22.2), with the moment
//! magnification of nonsway columns (6.6.4.5), combined biaxially with
//! a linear load contour, using the provided bars ("concrete.column_reinforcement") or 1 % of Ag
//! (10.6.1.1). Concrete classes
//! "C28" are read as f'c = 28 MPa; reinforcement Grade 60 (fy = 420 MPa).

use core_bim::{LimitState, MaterialFamily, MemberKind, SectionRef};
use design_codes::{CheckContext, CheckResult, CheckStep as S, DesignCode};
use i18n::Quantity;

use crate::{material, reinforcement, section, slab, slender};

const ID: &str = "aci318:2019";
pub const FY: f64 = 420e6;
const ES: f64 = 200e9;
const EPS_CU: f64 = 0.003;
/// Strength reduction factor of compression-controlled tied members (21.2.2).
const PHI_TIED: f64 = 0.65;

pub struct Aci318;

/// Whitney block depth factor β1 (Table 22.2.2.4.3).
pub fn beta1(fc: f64) -> f64 {
    let mpa = fc / 1e6;
    if mpa <= 28.0 {
        0.85
    } else {
        (0.85 - 0.05 * (mpa - 28.0) / 7.0).max(0.65)
    }
}

/// Design flexural strength φMn of a singly reinforced rectangle, with its record.
pub fn flexure(b: f64, d: f64, as_: f64, fc: f64, fy: f64) -> (f64, Vec<S>) {
    let a = as_ * fy / (0.85 * fc * b);
    let c = a / beta1(fc);
    let eps_t = EPS_CU * (d - c) / c.max(1e-9);
    let eps_y = fy / ES;
    let phi = if eps_t >= 0.005 {
        0.90
    } else if eps_t <= eps_y {
        0.65
    } else {
        0.65 + 0.25 * (eps_t - eps_y) / (0.005 - eps_y)
    };
    let mn = as_ * fy * (d - a / 2.0);
    let steps = vec![
        S::q("As", "step.as_prov", "", as_, Quantity::Area),
        S::q(
            "a",
            "step.block_depth",
            "As·fy / (0.85·f'c·b)",
            a,
            Quantity::SectionLength,
        ),
        S::number("β1", "step.beta1", "Table 22.2.2.4.3", beta1(fc), 3),
        S::number("εt", "step.eps_t", "0.003·(d − c)/c", eps_t, 4),
        S::number("φ", "step.phi", "21.2.2 (0.90 when εt ≥ 0.005)", phi, 3),
        S::q("Mn", "step.mpl", "As·fy·(d − a/2)", mn, Quantity::Moment),
        S::q("φMn", "step.mrd", "φ · Mn", phi * mn, Quantity::Moment),
    ];
    (phi * mn, steps)
}

/// Moment magnification of a nonsway column about one axis (6.6.4.5), with `h` the section depth
/// in the bending plane and `b` the other side. Slenderness is neglected when
/// k·lu/r ≤ 34 + 12·M1/M2 ≤ 40 (6.2.5.1, r = 0.3h). Otherwise Mc = δ·M2 with
/// δ = Cm/(1 − Pu/(0.75·Pc)) ≥ 1, Pc = π²(EI)eff/(k·lu)², (EI)eff = 0.4·Ec·Ig/(1 + βdns),
/// βdns = 0.6, Cm = 0.6 − 0.4·M1/M2 (1.0 when M2 < M2,min) and M2 ≥ M2,min = Pu·(15 + 0.03h) mm.
/// Returns (Mc, record); Mc is infinite when Pu ≥ 0.75·Pc.
pub fn magnified(
    pu: f64,
    end: slender::EndMoments,
    b: f64,
    h: f64,
    le: f64,
    fc: f64,
    axis: &str,
) -> (f64, Vec<S>) {
    let s = |sym: &str| format!("{sym},{axis}");
    let slenderness = le / (0.3 * h);
    // ACI's M1/M2 is negative in single curvature: the opposite sign of `end.ratio`
    let limit = (34.0 - 12.0 * end.ratio).min(40.0);
    let m2_min = pu * (0.015 + 0.03 * h);
    let mut steps = vec![
        S::number(
            &s("k·lu/r"),
            "step.slenderness",
            "r = 0.3·h",
            slenderness,
            1,
        ),
        S::number(&s("lim"), "step.lambda1", "34 + 12·M1/M2 ≤ 40", limit, 1),
    ];
    if slenderness <= limit {
        steps.push(S::q(
            &s("Mc"),
            "step.md_tot",
            "first-order envelope (slenderness neglected)",
            end.envelope,
            Quantity::Moment,
        ));
        return (end.envelope, steps);
    }
    let ec = 4700.0 * (fc / 1e6).sqrt() * 1e6;
    let ei = 0.4 * ec * b * h.powi(3) / 12.0 / 1.6;
    let pc = std::f64::consts::PI.powi(2) * ei / (le * le);
    let cm = if end.ma < m2_min {
        1.0
    } else {
        0.6 + 0.4 * end.ratio
    };
    let delta = if pu < 0.75 * pc {
        (cm / (1.0 - pu / (0.75 * pc))).max(1.0)
    } else {
        f64::INFINITY
    };
    let m2 = end.ma.max(m2_min);
    let mc = (delta * m2).max(end.envelope);
    steps.extend([
        S::fixed(
            &s("(EI)eff"),
            "step.ei_eff",
            "0.4·Ec·Ig/(1 + βdns), βdns = 0.6",
            ei,
            1e-3,
            "kN·m²",
            0,
        ),
        S::q(
            &s("Pc"),
            "step.ne",
            "π²(EI)eff/(k·lu)²",
            pc,
            Quantity::Force,
        ),
        S::number(
            &s("Cm"),
            "step.cm",
            "0.6 − 0.4·M1/M2 (1.0 when M2 < M2,min)",
            cm,
            3,
        ),
        S::number(&s("δ"), "step.delta", "Cm/(1 − Pu/(0.75·Pc)) ≥ 1", delta, 3),
        S::q(
            &s("M2,min"),
            "step.m1d_min",
            "Pu·(15 + 0.03·h) mm",
            m2_min,
            Quantity::Moment,
        ),
        S::q(
            &s("Mc"),
            "step.md_tot",
            "max(δ·max(M2; M2,min); Mmax)",
            mc,
            Quantity::Moment,
        ),
    ]);
    (mc, steps)
}

impl DesignCode for Aci318 {
    fn id(&self) -> &'static str {
        ID
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["aci318", "aci"]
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
        crate::slab::punching(crate::footing::Family::Aci318, ID, ctx, slab, above)
    }

    fn check_strip_footing(
        &self,
        on: &[CheckContext],
        footing: &core_bim::Element,
    ) -> Vec<CheckResult> {
        crate::strip_footing::check(crate::footing::Family::Aci318, ID, on, footing)
    }

    fn check_pile_cap(
        &self,
        ctx: &CheckContext,
        cap: &core_bim::Element,
        piles: &[&core_bim::Element],
    ) -> Vec<CheckResult> {
        crate::pile_cap::check(crate::footing::Family::Aci318, ID, ctx, cap, piles)
    }

    fn check_footing(&self, ctx: &CheckContext, footing: &core_bim::Element) -> Vec<CheckResult> {
        crate::footing::check(crate::footing::Family::Aci318, ID, ctx, footing)
    }

    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult> {
        if matches!(ctx.element.kind, core_bim::ElementKind::Slab { .. }) {
            let Some(c) = material::grade(&ctx.element.material.grade) else {
                return vec![];
            };
            let fc = c.fck;
            let fy = material::fyk_or(ctx.element, FY);
            return slab::check(
                ctx,
                &slab::Rules {
                    code: ID,
                    flexure_clause: "22.2 / 7.6.1.1",
                    as_min: &|h, _| (0.0018 * h, "0.0018·b·h (7.6.1.1)"),
                    strength: &|d, as_, fy| flexure(1.0, d, as_, fc, fy),
                    fyk: fy,
                    deflection_ratio: 360.0,
                    deflection_clause: "Table 24.2.2 (L/360)",
                },
            );
        }
        let Some(c) = material::grade(&ctx.element.material.grade) else {
            return vec![];
        };
        let Some(SectionRef::Rectangular { b, h }) = ctx.element.section().cloned() else {
            return vec![];
        };
        let fc = c.fck;
        // the element's bars (RFC 0011): Grade 60 unless its reinforcement names a grade
        let (fy, fyt) = (
            material::fyk_or(ctx.element, FY),
            material::fywk_or(ctx.element, FY),
        );
        let mut out = vec![];
        match ctx.element.member_kind() {
            Some(MemberKind::Beam) => {
                let rebar = reinforcement::get(ctx.element);
                let d = rebar.as_ref().map_or(h - 0.06, |r| r.effective_depth(h));
                let as_min = (0.25 * (fc / 1e6).sqrt() / (fy / 1e6)).max(1.4 / (fy / 1e6)) * b * d;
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
                            let (phi_mn, mut steps) = flexure(b, d_bars, bs.area(), fc, fy);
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
                                    "max(0.25√f'c/fy; 1.4/fy)·b·d",
                                    as_min,
                                    Quantity::Area,
                                ),
                            );
                            let mut notes: Vec<&str> = vec!["note.single_reinforcement"];
                            if bs.area() < as_min {
                                notes.push("note.below_minimum_steel");
                            }
                            out.push(
                                ctx.result(
                                    ID,
                                    "22.2 / 21.2.2",
                                    key,
                                    &r.combination,
                                    Quantity::Moment,
                                    mu,
                                    phi_mn,
                                    &notes,
                                )
                                .with_steps(steps),
                            );
                        }
                        None => out.push(ctx.result(
                            ID,
                            "22.2",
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
                    let vc = 0.17 * (fc / 1e6).sqrt() * 1e6 * b * d;
                    let (av, s, dia) = rebar.as_ref().map_or((0.0, 1.0, 0.0), |rb| {
                        (
                            2.0 * std::f64::consts::PI * rb.stirrup_diameter.powi(2) / 4.0,
                            rb.stirrup_spacing,
                            rb.stirrup_diameter,
                        )
                    });
                    let vs = (av * fyt * d / s).min(0.66 * (fc / 1e6).sqrt() * 1e6 * b * d);
                    let phi_vn = 0.75 * (vc + vs);
                    out.push(
                        ctx.result(
                            ID,
                            "22.5",
                            "check.shear",
                            &r.combination,
                            Quantity::Force,
                            r.v_max,
                            phi_vn,
                            &["note.vc_simplified"],
                        )
                        .with_steps(vec![
                            S::q(
                                "Vc",
                                "step.vc",
                                "0.17·λ·√f'c·bw·d (λ = 1)",
                                vc,
                                Quantity::Force,
                            ),
                            S::fixed("ϕt", "step.stirrup", "", dia, 1e3, "mm", 1),
                            S::q("Av", "step.av", "2 legs", av, Quantity::Area),
                            S::q(
                                "Vs",
                                "step.vs",
                                "Av·fyt·d/s ≤ 0.66√f'c·bw·d",
                                vs,
                                Quantity::Force,
                            ),
                            S::number("φ", "step.phi", "", 0.75, 2),
                            S::q("φVn", "step.vrd", "φ·(Vc + Vs)", phi_vn, Quantity::Force),
                        ]),
                    );
                }
                if let Some(r) = ctx.governing(LimitState::Sls, |r| r.deflection) {
                    out.push(
                        ctx.result(
                            ID,
                            "Table 24.2.2 (L/360)",
                            "check.deflection",
                            &r.combination,
                            Quantity::Deflection,
                            r.deflection,
                            r.length / 360.0,
                            &["note.elastic_uncracked"],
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
            Some(MemberKind::Column | MemberKind::Wall) => {
                out.extend(crate::wall::check(crate::footing::Family::Aci318, ID, ctx));
                let ag = b * h;
                let (ast, dp, provided) = reinforcement::column_steel(ctx.element, 0.01 * ag, 0.06);
                out.extend(reinforcement::min_steel_check(
                    ctx,
                    ID,
                    "10.6.1.1",
                    0.01 * ag,
                    "0.01·Ag",
                ));
                let p0 = 0.85 * fc * (ag - ast) + fy * ast;
                let phi_pn = 0.80 * PHI_TIED * p0;
                let block = section::Block {
                    stress: 0.85 * fc,
                    depth_factor: beta1(fc),
                    eps_cu: EPS_CU,
                };
                let steel = section::Steel { fy, es: ES };
                let bars = if provided {
                    "note.bars_lumped_faces"
                } else {
                    "note.as_assumed_aci"
                };
                let ast_step = if provided {
                    S::q("Ast", "step.as_column", "provided", ast, Quantity::Area)
                } else {
                    S::q(
                        "Ast",
                        "step.as_min_column",
                        "1 % · Ag (10.6.1.1)",
                        ast,
                        Quantity::Area,
                    )
                };
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.n) {
                    out.push(
                        ctx.result(
                            ID,
                            "22.4.2",
                            "check.axial",
                            &r.combination,
                            Quantity::Force,
                            r.n,
                            phi_pn,
                            &["note.no_second_order", bars],
                        )
                        .with_steps(vec![
                            S::q("Ag", "step.ac", "b · h", ag, Quantity::Area),
                            ast_step.clone(),
                            S::q(
                                "Po",
                                "step.p0",
                                "0.85·f'c·(Ag − Ast) + fy·Ast",
                                p0,
                                Quantity::Force,
                            ),
                            S::q(
                                "φPn,max",
                                "step.nrd_concrete",
                                "0.80·φ·Po, φ = 0.65 (tied)",
                                phi_pn,
                                Quantity::Force,
                            ),
                        ]),
                    );
                }
                // design strength at Pu: nominal moment at Pn = Pu/φ, times φ (compression-controlled φ)
                let phi_m = |w: f64, d: f64, pu: f64| {
                    section::m_resist(w, d, ast / 2.0, dp, block, steel, pu / PHI_TIED)
                        .map(|m| PHI_TIED * m)
                };
                let design = slender::ColumnDesign::get(ctx.element);
                let worst = ctx
                    .results
                    .iter()
                    .filter(|r| r.limit_state == LimitState::Uls && r.n > 0.0)
                    .map(|r| {
                        let (mx, sx) = magnified(
                            r.n,
                            slender::end_moments(r, true),
                            b,
                            h,
                            design.le(r.length, true),
                            fc,
                            "x",
                        );
                        let (my, sy) = magnified(
                            r.n,
                            slender::end_moments(r, false),
                            h,
                            b,
                            design.le(r.length, false),
                            fc,
                            "y",
                        );
                        let (rx, ry) = (phi_m(b, h, r.n), phi_m(h, b, r.n));
                        let ratio = match (rx, ry) {
                            (Some(x), Some(y)) if x > 0.0 && y > 0.0 => mx / x + my / y,
                            _ => f64::INFINITY,
                        };
                        (r, ratio, rx.unwrap_or(0.0), ry.unwrap_or(0.0), sx, sy)
                    })
                    .max_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((r, ratio, rx, ry, sx, sy)) = worst {
                    let mut notes = vec![
                        bars,
                        "note.braced_column",
                        "note.phi_compression_controlled",
                        "note.linear_load_contour",
                    ];
                    if design.is_default() {
                        notes.push("note.k_equal_one");
                    }
                    let mut steps = vec![
                        S::q("Pu", "step.n_sd", "", r.n, Quantity::Force),
                        ast_step,
                        S::q("d'", "step.d_prime", "", dp, Quantity::SectionLength),
                    ];
                    steps.extend(sx);
                    steps.push(S::q(
                        "φMnx",
                        "step.mrd_x",
                        "φ·Mn at Pn = Pu/φ (εcu = 0.003, Whitney block)",
                        rx,
                        Quantity::Moment,
                    ));
                    steps.extend(sy);
                    steps.push(S::q(
                        "φMny",
                        "step.mrd_y",
                        "φ·Mn at Pn = Pu/φ (εcu = 0.003, Whitney block)",
                        ry,
                        Quantity::Moment,
                    ));
                    steps.push(S::number(
                        "η",
                        "step.interaction",
                        "Mcx/φMnx + Mcy/φMny",
                        ratio,
                        3,
                    ));
                    steps.push(S::number("lim", "step.limit", "", 1.0, 2));

                    out.push(
                        ctx.result(
                            ID,
                            "22.4 / 6.6.4.5 (load contour, α = 1)",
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

    /// Textbook check: b = 300 mm, d = 500 mm, As = 1500 mm², f'c = 28 MPa, fy = 420 MPa:
    /// a = 88.2 mm, Mn = 1500·420·(500 − 44.1) = 287.2 kN·m, tension-controlled (φ = 0.9).
    #[test]
    fn whitney_block_flexure() {
        let (phi_mn, _) = flexure(0.30, 0.50, 1500e-6, 28e6, FY);
        let a: f64 = 1500e-6 * 420e6 / (0.85 * 28e6 * 0.30);
        let mn = 1500e-6 * 420e6 * (0.50 - a / 2.0);
        assert!((a - 0.08824).abs() < 1e-4);
        assert!((phi_mn - 0.9 * mn).abs() < 1e-6, "{phi_mn}");
        assert!((beta1(42e6) - 0.75).abs() < 1e-12);
    }
}
