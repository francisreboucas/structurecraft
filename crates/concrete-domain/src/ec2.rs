//! EN 1992-1-1:2004 (Eurocode 2), recommended values — subset with calculation records.
//! Beams: bending with the provided bottom (sagging) and top (hogging) bars, rectangular stress
//! block (λ = 0.8, η = 1, fck ≤ 50 MPa), ductility x/d ≤ 0.45 (5.6.3), minimum reinforcement
//! (9.2.1.1), shear VRd,c (6.2.2) or with stirrups VRd,s ≤ VRd,max (6.2.3, best 1 ≤ cot θ ≤ 2.5), deflection
//! L/250 (7.4.1). Columns: axial resistance and N–M by strain compatibility (6.1) with the
//! minimum eccentricity e0 (6.1(4)), imperfections (5.2), second-order effects by nominal curvature
//! (5.8.8) and the biaxial criterion (5.39), using the provided bars
//! ("concrete.column_reinforcement") or 0.2 % of Ac (9.5.2). γc = 1.5, γs = 1.15, αcc = 1.0,
//! B500 reinforcement. Classes "C30/37" are read as fck = 30 MPa.

use core_bim::{LimitState, MaterialFamily, MemberKind, SectionRef};
use design_codes::{CheckContext, CheckResult, CheckStep as S, DesignCode};
use i18n::Quantity;

use crate::{material, reinforcement, section, slab, slender};

const ID: &str = "en1992-1-1:2004";
pub const GAMMA_C: f64 = 1.5;
pub const FYK: f64 = 500e6;
pub const FYD: f64 = FYK / 1.15;
const ES: f64 = 200e9;

pub struct Ec2;

/// Exponent of the biaxial bending criterion (5.39) from NEd/NRd, interpolated linearly.
pub fn biaxial_exponent(n_ratio: f64) -> f64 {
    if n_ratio <= 0.1 {
        1.0
    } else if n_ratio <= 0.7 {
        1.0 + 0.5 * (n_ratio - 0.1) / 0.6
    } else {
        (1.5 + 0.5 * (n_ratio - 0.7) / 0.3).min(2.0)
    }
}

/// Strut inclination giving the largest min(VRd,s; VRd,max) within 1 ≤ cot θ ≤ 2.5 (6.7N):
/// `vs1` = Asw/s·z·fywd and `vmax1` = bw·z·ν1·fcd (αcw = 1). Returns (cot θ, VRd,s, VRd,max).
pub fn strut_angle(vs1: f64, vmax1: f64) -> (f64, f64, f64) {
    let at = |c: f64| (c, vs1 * c, vmax1 / (c + 1.0 / c));
    // VRd,s grows and VRd,max falls with cot θ: the optimum is where they meet, clamped
    let (mut lo, mut hi) = (1.0, 2.5);
    if vs1 * hi <= vmax1 / (hi + 1.0 / hi) {
        return at(hi);
    }
    if vs1 * lo >= vmax1 / (lo + 1.0 / lo) {
        return at(lo);
    }
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        if vs1 * mid < vmax1 / (mid + 1.0 / mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at(0.5 * (lo + hi))
}

/// Bending resistance of a singly reinforced rectangle with its record (x from equilibrium).
pub fn bending(b: f64, d: f64, as_: f64, fck: f64, fyd: f64) -> (f64, f64, Vec<S>) {
    let fcd = fck / GAMMA_C;
    let x = as_ * fyd / (0.8 * fcd * b);
    let m = as_ * fyd * (d - 0.4 * x);
    let steps = vec![
        S::q("As", "step.as_prov", "", as_, Quantity::Area),
        S::q(
            "fcd",
            "step.fcd",
            "αcc·fck/γc (αcc = 1.0, γc = 1.5)",
            fcd,
            Quantity::Stress,
        ),
        S::q(
            "fyd",
            "step.fyd",
            "fyk/γs (γs = 1.15)",
            fyd,
            Quantity::Stress,
        ),
        S::q(
            "x",
            "step.neutral_axis",
            "As·fyd / (0.8·fcd·b)",
            x,
            Quantity::SectionLength,
        ),
        S::number("x/d", "step.x_over_d", "≤ 0.45 (5.6.3)", x / d, 3),
        S::q("MRd", "step.mrd", "As·fyd·(d − 0.4·x)", m, Quantity::Moment),
    ];
    (m, x / d, steps)
}

/// Design moment of a braced column about one axis by the nominal curvature method (5.8.8), with
/// the geometric imperfection ei = l0/400 (5.2(7)) and the minimum eccentricity e0 (6.1(4)).
/// Second-order effects are neglected when λ = l0/i ≤ λlim = 20·A·B·C/√n (5.8.3.1, A = 0.7,
/// B = 1.1, C = 1.7 − rm). Otherwise M2 = NEd·(1/r)·l0²/10 with 1/r = Kr·εyd/(0.45·d) (Kφ = 1).
/// `n` = NEd/(Ac·fcd), `omega` = As·fyd/(Ac·fcd). Returns (MEd, record).
#[allow(clippy::too_many_arguments)]
pub fn second_order(
    ned: f64,
    end: slender::EndMoments,
    h: f64,
    d_prime: f64,
    l0: f64,
    n: f64,
    omega: f64,
    fyd: f64,
    axis: &str,
) -> (f64, Vec<S>) {
    let s = |sym: &str| format!("{sym},{axis}");
    let lambda = l0 * 12f64.sqrt() / h;
    let lim = 20.0 * 0.7 * 1.1 * (1.7 - end.ratio) / n.max(1e-9).sqrt();
    let ei = l0 / 400.0;
    let e0 = (h / 30.0).max(0.02);
    let m02 = end.ma + ned * ei;
    let m0e = end.equivalent() + ned * ei;
    let (kr, m2) = if lambda > lim {
        let d = h - d_prime;
        let nu = 1.0 + omega;
        let kr = ((nu - n) / (nu - 0.4)).clamp(0.0, 1.0);
        (kr, ned * kr * (fyd / ES) / (0.45 * d) * l0 * l0 / 10.0)
    } else {
        (0.0, 0.0)
    };
    let med = (m0e + m2)
        .max(m02)
        .max(ned * e0)
        .max(end.envelope + ned * ei);
    let steps = vec![
        S::number(&s("λ"), "step.slenderness", "l0·√12 / h", lambda, 1),
        S::number(
            &s("λlim"),
            "step.lambda1",
            "20·A·B·C/√n, C = 1.7 − rm",
            lim,
            1,
        ),
        S::q(
            &s("ei"),
            "step.imperfection",
            "l0 / 400 (5.2(7))",
            ei,
            Quantity::SectionLength,
        ),
        S::q(
            &s("M0e"),
            "step.m1d_a",
            "max(0.6·M02 + 0.4·M01; 0.4·M02) + NEd·ei",
            m0e,
            Quantity::Moment,
        ),
        S::number(
            &s("Kr"),
            "step.kr",
            "(nu − n)/(nu − nbal) ≤ 1, Kφ = 1",
            kr,
            3,
        ),
        S::q(
            &s("M2"),
            "step.m2d",
            "NEd·(1/r)·l0²/10 when λ > λlim",
            m2,
            Quantity::Moment,
        ),
        S::q(
            &s("MEd"),
            "step.md_tot",
            "max(M0e + M2; M02; NEd·e0; Mmax + NEd·ei)",
            med,
            Quantity::Moment,
        ),
    ];
    (med, steps)
}

impl DesignCode for Ec2 {
    fn id(&self) -> &'static str {
        ID
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["ec2", "en1992", "en1992-1-1"]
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
        crate::slab::punching(crate::footing::Family::Ec2, ID, ctx, slab, above)
    }

    fn check_strip_footing(
        &self,
        on: &[CheckContext],
        footing: &core_bim::Element,
    ) -> Vec<CheckResult> {
        crate::strip_footing::check(crate::footing::Family::Ec2, ID, on, footing)
    }

    fn check_pile_cap(
        &self,
        ctx: &CheckContext,
        cap: &core_bim::Element,
        piles: &[&core_bim::Element],
    ) -> Vec<CheckResult> {
        crate::pile_cap::check(crate::footing::Family::Ec2, ID, ctx, cap, piles)
    }

    fn check_footing(&self, ctx: &CheckContext, footing: &core_bim::Element) -> Vec<CheckResult> {
        crate::footing::check(crate::footing::Family::Ec2, ID, ctx, footing)
    }

    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult> {
        if matches!(ctx.element.kind, core_bim::ElementKind::Slab { .. }) {
            let Some(c) = material::grade(&ctx.element.material.grade) else {
                return vec![];
            };
            let fck = c.fck;
            let fyk = material::fyk_or(ctx.element, FYK);
            let fctm = 0.30 * (fck / 1e6).powf(2.0 / 3.0) * 1e6;
            let ratio = (0.26 * fctm / fyk).max(0.0013);
            return slab::check(
                ctx,
                &slab::Rules {
                    code: ID,
                    flexure_clause: "6.1 / 9.3.1.1",
                    as_min: &|_, d| (ratio * d, "max(0.26·fctm/fyk; 0.0013)·b·d (9.2.1.1)"),
                    strength: &|d, as_, fyk| {
                        let (m, xd, mut steps) = bending(1.0, d, as_, fck, fyk / 1.15);
                        let used = if xd <= 0.45 { m } else { 0.0 };
                        steps.push(S::q(
                            "MRd",
                            "step.mrd",
                            "0 when x/d > 0.45",
                            used,
                            Quantity::Moment,
                        ));
                        (used, steps)
                    },
                    fyk,
                    deflection_ratio: 250.0,
                    deflection_clause: "7.4.1 (L/250)",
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
        let fcd = fck / GAMMA_C;
        // the element's bars (RFC 0011): B500 unless its reinforcement names a grade
        let fyk = material::fyk_or(ctx.element, FYK);
        let (fyd, fywd) = (fyk / 1.15, material::fywk_or(ctx.element, FYK) / 1.15);
        let mut out = vec![];
        match ctx.element.member_kind() {
            Some(MemberKind::Beam) => {
                let rebar = reinforcement::get(ctx.element);
                let d = rebar.as_ref().map_or(h - 0.05, |r| r.effective_depth(h));
                let fctm = 0.30 * (fck / 1e6).powf(2.0 / 3.0) * 1e6;
                let as_min = (0.26 * fctm / fyk).max(0.0013) * b * d;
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
                    let med = pick(r);
                    if med <= 0.0 {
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
                            let (m_rd, xd, mut steps) = bending(b, d_bars, bs.area(), fck, fyd);
                            steps.insert(0, S::q("MEd", "step.md", "", med, Quantity::Moment));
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
                                    "max(0.26·fctm/fyk; 0.0013)·bt·d",
                                    as_min,
                                    Quantity::Area,
                                ),
                            );
                            let mut notes: Vec<&str> = vec!["note.single_reinforcement"];
                            if bs.area() < as_min {
                                notes.push("note.below_minimum_steel");
                            }
                            if xd > 0.45 {
                                notes.push("note.ductility_exceeded");
                            }
                            out.push(
                                ctx.result(
                                    ID,
                                    "6.1 / 5.6.3",
                                    key,
                                    &r.combination,
                                    Quantity::Moment,
                                    med,
                                    if xd > 0.45 { 0.0 } else { m_rd },
                                    &notes,
                                )
                                .with_steps(steps),
                            );
                        }
                        None => out.push(ctx.result(
                            ID,
                            "6.1",
                            key,
                            &r.combination,
                            Quantity::Moment,
                            med,
                            0.0,
                            &["note.no_bars_at_face"],
                        )),
                    }
                }
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.v_max) {
                    let d_mm = d * 1e3;
                    let k = (1.0 + (200.0 / d_mm).sqrt()).min(2.0);
                    let rho = rebar
                        .as_ref()
                        .map_or(0.0, |rb| (rb.bottom.area() / (b * d)).min(0.02));
                    let fck_mpa = fck / 1e6;
                    let v_c = (0.18 / GAMMA_C * k * (100.0 * rho * fck_mpa).powf(1.0 / 3.0))
                        .max(0.035 * k.powf(1.5) * fck_mpa.sqrt())
                        * 1e6
                        * b
                        * d;
                    let z = 0.9 * d;
                    let (asw, s) = rebar.as_ref().map_or((0.0, 1.0), |rb| {
                        (
                            2.0 * std::f64::consts::PI * rb.stirrup_diameter.powi(2) / 4.0,
                            rb.stirrup_spacing,
                        )
                    });
                    let nu1 = 0.6 * (1.0 - fck_mpa / 250.0);
                    let (cot, v_s, v_max) = strut_angle(asw / s * z * fywd, b * z * nu1 * fcd);
                    let v_rd = if asw > 0.0 {
                        v_s.min(v_max).max(v_c)
                    } else {
                        v_c
                    };
                    out.push(
                        ctx.result(
                            ID,
                            "6.2.2 / 6.2.3",
                            "check.shear",
                            &r.combination,
                            Quantity::Force,
                            r.v_max,
                            v_rd,
                            &["note.theta_variable"],
                        )
                        .with_steps(vec![
                            S::number("k", "step.k_size", "1 + √(200/d) ≤ 2", k, 3),
                            S::number("ρl", "step.rho", "Asl/(bw·d) ≤ 0.02", rho, 4),
                            S::q(
                                "VRd,c",
                                "step.vc",
                                "[0.12·k·(100ρl·fck)^⅓]·bw·d ≥ vmin·bw·d",
                                v_c,
                                Quantity::Force,
                            ),
                            S::number("cot θ", "step.cot_theta", "1 ≤ cot θ ≤ 2.5 (6.7N)", cot, 3),
                            S::q(
                                "VRd,s",
                                "step.vs",
                                "Asw/s·z·fywd·cot θ (z = 0.9d)",
                                v_s,
                                Quantity::Force,
                            ),
                            S::q(
                                "VRd,max",
                                "step.vrd2",
                                "bw·z·ν1·fcd/(cot θ + tan θ)",
                                v_max,
                                Quantity::Force,
                            ),
                            S::q(
                                "VRd",
                                "step.vrd",
                                "max(VRd,c; min(VRd,s; VRd,max))",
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
                            "7.4.1 (L/250)",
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
            Some(MemberKind::Column | MemberKind::Wall) => {
                out.extend(crate::wall::check(crate::footing::Family::Ec2, ID, ctx));
                let ac = b * h;
                let (as_, dp, provided) =
                    reinforcement::column_steel(ctx.element, 0.002 * ac, 0.05);
                let n_max = ctx
                    .results
                    .iter()
                    .filter(|r| r.limit_state == LimitState::Uls)
                    .map(|r| r.n)
                    .fold(0.0, f64::max);
                out.extend(reinforcement::min_steel_check(
                    ctx,
                    ID,
                    "9.5.2(2)",
                    (0.10 * n_max / fyd).max(0.002 * ac),
                    "max(0.10·NEd/fyd; 0.002·Ac)",
                ));
                let block = section::Block {
                    stress: fcd,
                    depth_factor: 0.8,
                    eps_cu: 0.0035,
                };
                let steel = section::Steel { fy: fyd, es: ES };
                let n_rd = section::n_max(b, h, as_, block, steel);
                let bars = if provided {
                    "note.bars_lumped_faces"
                } else {
                    "note.as_assumed_ec2"
                };
                let as_step = if provided {
                    S::q("As", "step.as_column", "provided", as_, Quantity::Area)
                } else {
                    S::q(
                        "As",
                        "step.as_min_column",
                        "0.2 % · Ac (9.5.2)",
                        as_,
                        Quantity::Area,
                    )
                };
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.n) {
                    out.push(
                        ctx.result(
                            ID,
                            "6.1",
                            "check.axial",
                            &r.combination,
                            Quantity::Force,
                            r.n,
                            n_rd,
                            &["note.no_second_order", bars],
                        )
                        .with_steps(vec![
                            S::q("Ac", "step.ac", "b · h", ac, Quantity::Area),
                            as_step.clone(),
                            S::q(
                                "NRd",
                                "step.nrd_concrete",
                                "fcd·Ac + As·min(fyd; 2 ‰·Es)",
                                n_rd,
                                Quantity::Force,
                            ),
                        ]),
                    );
                }
                let design = slender::ColumnDesign::get(ctx.element);
                let omega = as_ * fyd / (ac * fcd);
                let worst = ctx
                    .results
                    .iter()
                    .filter(|r| r.limit_state == LimitState::Uls && r.n > 0.0)
                    .map(|r| {
                        let n = r.n / (ac * fcd);
                        let (my, sy) = second_order(
                            r.n,
                            slender::end_moments(r, true),
                            h,
                            dp,
                            design.le(r.length, true),
                            n,
                            omega,
                            fyd,
                            "y",
                        );
                        let (mz, sz) = second_order(
                            r.n,
                            slender::end_moments(r, false),
                            b,
                            dp,
                            design.le(r.length, false),
                            n,
                            omega,
                            fyd,
                            "z",
                        );
                        let ry = section::m_resist(b, h, as_ / 2.0, dp, block, steel, r.n);
                        let rz = section::m_resist(h, b, as_ / 2.0, dp, block, steel, r.n);
                        let a = biaxial_exponent(r.n / n_rd);
                        let ratio = match (ry, rz) {
                            (Some(y), Some(z)) if y > 0.0 && z > 0.0 => {
                                (my / y).powf(a) + (mz / z).powf(a)
                            }
                            _ => f64::INFINITY,
                        };
                        (r, ratio, ry.unwrap_or(0.0), rz.unwrap_or(0.0), a, sy, sz)
                    })
                    .max_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((r, ratio, ry, rz, a, sy, sz)) = worst {
                    let mut notes = vec![bars, "note.braced_column", "note.creep_not_included"];
                    if design.is_default() {
                        notes.push("note.k_equal_one");
                    }
                    let mut steps = vec![
                        S::q("NEd", "step.n_sd", "", r.n, Quantity::Force),
                        as_step,
                        S::q("d'", "step.d_prime", "", dp, Quantity::SectionLength),
                    ];
                    steps.extend(sy);
                    steps.push(S::q(
                        "MRd,y",
                        "step.mrd_x",
                        "at NEd (εcu2 = 3.5 ‰, λ = 0.8)",
                        ry,
                        Quantity::Moment,
                    ));
                    steps.extend(sz);
                    steps.push(S::q(
                        "MRd,z",
                        "step.mrd_y",
                        "at NEd (εcu2 = 3.5 ‰, λ = 0.8)",
                        rz,
                        Quantity::Moment,
                    ));
                    steps.push(S::number(
                        "a",
                        "step.biaxial_exponent",
                        "NEd/NRd: 0.1 → 1.0, 0.7 → 1.5, 1.0 → 2.0",
                        a,
                        3,
                    ));
                    steps.push(S::number(
                        "η",
                        "step.interaction",
                        "(MEd,y/MRd,y)^a + (MEd,z/MRd,z)^a",
                        ratio,
                        3,
                    ));
                    steps.push(S::number("lim", "step.limit", "", 1.0, 2));
                    out.push(
                        ctx.result(
                            ID,
                            "6.1 / 5.8.8 / 5.8.9 (5.39)",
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

    /// b = 300 mm, d = 450 mm, As = 1257 mm² (4 ϕ20), C30/37: fcd = 20 MPa, fyd = 434.8 MPa,
    /// x = 1257·434.8/(0.8·20·300) = 113.9 mm, MRd = 1257·434.8·(450 − 45.5) = 221.1 kN·m.
    #[test]
    fn rectangular_block_bending() {
        let (m, xd, _) = bending(0.30, 0.45, 1257e-6, 30e6, FYD);
        let x = 1257e-6 * FYD / (0.8 * 20e6 * 0.30);
        assert!((x - 0.11387).abs() < 1e-4, "{x}");
        assert!((m - 1257e-6 * FYD * (0.45 - 0.4 * x)).abs() < 1e-6);
        assert!(xd < 0.45);
    }

    #[test]
    fn strut_angle_limits() {
        // light stirrups: the strut can lie at cot θ = 2.5
        let (c, vs, vmax) = strut_angle(30e3, 1000e3);
        assert_eq!(c, 2.5);
        assert!((vs - 75e3).abs() < 1e-6 && vmax > vs);
        // heavy stirrups: θ = 45° and the strut governs
        let (c, _, vmax) = strut_angle(900e3, 1000e3);
        assert_eq!(c, 1.0);
        assert!((vmax - 500e3).abs() < 1e-6);
        assert!((biaxial_exponent(0.4) - 1.25).abs() < 1e-12);
    }
}
