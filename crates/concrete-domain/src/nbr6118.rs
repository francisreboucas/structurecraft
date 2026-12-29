//! ABNT NBR 6118:2023 — MVP subset. Assumptions are declared in `notes`.
//!
//! Beams: simple bending with ductility limit x/d ≤ 0.45 (14.6.4.3), required vs. provided
//! reinforcement (with As,min), shear by Model I (strut VRd2, stirrups VRd3 with the minimum
//! ratio and the maximum spacing), elastic deflection L/250, crack width of the bottom and top
//! bars under the frequent combination (17.3.3.2).
//! Columns: concentric compression and biaxial bending (17.2.5.2) with the minimum moment and
//! the local second-order effects of the approximate-curvature method (15.8.3.3.2).
//! Pending (Phase 2): Branson/creep in deflection,
//! columns with minimum eccentricities and second-order effects (15.x), slabs, punching shear,
//! foundations.

use core_bim::{LimitState, MaterialFamily, MemberKind, SectionRef};
use design_codes::{CheckContext, CheckResult, CheckStep as S, DesignCode};
use i18n::Quantity;

use crate::{material, reinforcement, section, slab, slender};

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

/// Distance from each face to the bars assumed in columns (cover + stirrup + half bar).
pub const COLUMN_D_PRIME: f64 = 0.04;
const ES: f64 = 210e9;
const EPS_CU: f64 = 0.0035;

/// Resisting moment of a rectangular section (width `b`, depth `h` in the bending plane)
/// with symmetric bars `as_face` at `d'` from each face, under the design axial force `nd`
/// (compression positive). Rectangular stress block (0.85·fcd over 0.8·x), εcu = 3.5 ‰,
/// elastic-perfectly plastic steel of design strength `fyd`. `None` when `nd` exceeds the
/// section's crushing load.
#[allow(clippy::too_many_arguments)]
pub fn m_rd(
    b: f64,
    h: f64,
    as_face: f64,
    d_prime: f64,
    fcd: f64,
    fyd: f64,
    nd: f64,
) -> Option<f64> {
    section::m_resist(
        b,
        h,
        as_face,
        d_prime,
        stress_block(fcd),
        rebar_steel(fyd),
        nd,
    )
}

fn stress_block(fcd: f64) -> section::Block {
    section::Block {
        stress: 0.85 * fcd,
        depth_factor: 0.8,
        eps_cu: EPS_CU,
    }
}

fn rebar_steel(fyd: f64) -> section::Steel {
    section::Steel { fy: fyd, es: ES }
}

/// Design moment of one axis of a braced column with the local second-order effects of the
/// standard column with approximate curvature (15.8.3.3.2), valid up to λ = 90:
/// Md,tot = αb·M1d,A + Nd·le²/10·(1/r) ≥ M1d,A, with 1/r = 0.005/(h·(ν + 0.5)) ≤ 0.005/h,
/// neglected when λ ≤ λ1 = (25 + 12.5·e1/h)/αb (35 ≤ λ1 ≤ 90). M1d,A ≥ M1d,min (11.3.3.4.3).
/// Returns (Md,tot, λ, λ1, M2d, record); `None` beyond λ = 90.
pub fn second_order(
    nd: f64,
    end: slender::EndMoments,
    h: f64,
    le: f64,
    nu: f64,
    axis: &str,
) -> Option<(f64, f64, f64, f64, Vec<S>)> {
    let m1_min = nd * (0.015 + 0.03 * h);
    let m1a = end.ma.max(m1_min);
    let alpha_b = if end.ma >= m1_min {
        (0.6 + 0.4 * end.ratio).clamp(0.4, 1.0)
    } else {
        1.0
    };
    let lambda = le * 12f64.sqrt() / h;
    let e1 = m1a / nd;
    let lambda1 = ((25.0 + 12.5 * e1 / h) / alpha_b).clamp(35.0, 90.0);
    let curvature = (0.005 / (h * (nu + 0.5))).min(0.005 / h);
    let m2 = if lambda > lambda1 {
        nd * le * le / 10.0 * curvature
    } else {
        0.0
    };
    let md = (alpha_b * m1a + m2).max(m1a).max(end.envelope);
    let s = |sym: &str| format!("{sym},{axis}");
    let steps = vec![
        S::q(
            &s("M1d,min"),
            "step.m1d_min",
            "Nd · (0.015 + 0.03 · h)",
            m1_min,
            Quantity::Moment,
        ),
        S::q(
            &s("M1d,A"),
            "step.m1d_a",
            "max(|MA|; M1d,min)",
            m1a,
            Quantity::Moment,
        ),
        S::number(
            &s("αb"),
            "step.alpha_b",
            "0.60 + 0.40·MB/MA ≥ 0.40 (1.0 below M1d,min)",
            alpha_b,
            2,
        ),
        S::number(&s("λ"), "step.slenderness", "le·√12 / h", lambda, 1),
        S::number(
            &s("λ1"),
            "step.lambda1",
            "(25 + 12.5·e1/h)/αb, 35 ≤ λ1 ≤ 90",
            lambda1,
            1,
        ),
        S::q(
            &s("M2d"),
            "step.m2d",
            "Nd·le²/10·(1/r) when λ > λ1",
            m2,
            Quantity::Moment,
        ),
        S::q(
            &s("Md,tot"),
            "step.md_tot",
            "max(αb·M1d,A + M2d; M1d,A; Mmax)",
            md,
            Quantity::Moment,
        ),
    ];
    (lambda <= 90.0).then_some((md, lambda, lambda1, m2, steps))
}

/// Combined compression and biaxial bending of columns, simplified (17.2.5.2 with α = 1):
/// (MSd,x/MRd,x) + (MSd,y/MRd,y) ≤ 1, with each design moment from [`second_order`] and the
/// provided bars (or the minimum reinforcement, 0.4 % of Ac, half on each face). Worst ULS
/// combination.
fn oblique_bending(ctx: &CheckContext, b: f64, h: f64, fcd: f64) -> Option<CheckResult> {
    let ac = b * h;
    let (as_total, d_prime, provided) =
        reinforcement::column_steel(ctx.element, 0.004 * ac, COLUMN_D_PRIME);
    let as_face = as_total / 2.0;
    let design = slender::ColumnDesign::get(ctx.element);
    let worst = ctx
        .results
        .iter()
        .filter(|r| r.limit_state == LimitState::Uls && r.n > 0.0)
        .map(|r| {
            let nd = r.n;
            let nu = nd / (ac * fcd);
            // strong axis: depth h; weak axis: depth b
            let sx = second_order(
                nd,
                slender::end_moments(r, true),
                h,
                design.le(r.length, true),
                nu,
                "x",
            );
            let sy = second_order(
                nd,
                slender::end_moments(r, false),
                b,
                design.le(r.length, false),
                nu,
                "y",
            );
            let fyd = material::fyd_of(ctx.element);
            let rx = m_rd(b, h, as_face, d_prime, fcd, fyd, nd);
            let ry = m_rd(h, b, as_face, d_prime, fcd, fyd, nd);
            let ratio = match (&sx, &sy, rx, ry) {
                (Some(x), Some(y), Some(cx), Some(cy)) if cx > 0.0 && cy > 0.0 => {
                    x.0 / cx + y.0 / cy
                }
                _ => f64::INFINITY,
            };
            (r, ratio, sx, sy, rx.unwrap_or(0.0), ry.unwrap_or(0.0))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let (r, ratio, sx, sy, rx, ry) = worst;
    let mut notes = vec![
        if provided {
            "note.bars_lumped_faces"
        } else {
            "note.as_min_assumed"
        },
        "note.braced_column",
    ];
    if design.is_default() {
        notes.push("note.k_equal_one");
    }
    if sx.is_none() || sy.is_none() {
        notes.push("note.slenderness_over_90");
    }
    let mut steps = vec![
        S::q("Nd", "step.n_sd", "", r.n, Quantity::Force),
        S::number("ν", "step.nu", "Nd / (Ac·fcd)", r.n / (ac * fcd), 3),
        S::q("h", "step.height", "", h, Quantity::SectionLength),
        S::q("b", "step.width", "", b, Quantity::SectionLength),
        S::q("d'", "step.d_prime", "", d_prime, Quantity::SectionLength),
        if provided {
            S::q(
                "As",
                "step.as_column",
                "provided (half on each face)",
                as_total,
                Quantity::Area,
            )
        } else {
            S::q(
                "As",
                "step.as_min_column",
                "0.40 % · Ac (half on each face)",
                as_total,
                Quantity::Area,
            )
        },
    ];
    if let Some(s) = sx {
        steps.extend(s.4);
    }
    steps.push(S::q(
        "MRd,x",
        "step.mrd_x",
        "εcu = 3.5 ‰, 0.85·fcd over 0.8·x",
        rx,
        Quantity::Moment,
    ));
    if let Some(s) = sy {
        steps.extend(s.4);
    }
    steps.push(S::q(
        "MRd,y",
        "step.mrd_y",
        "εcu = 3.5 ‰, 0.85·fcd over 0.8·x",
        ry,
        Quantity::Moment,
    ));
    steps.push(S::number(
        "η",
        "step.interaction",
        "Md,tot,x/MRd,x + Md,tot,y/MRd,y",
        ratio,
        3,
    ));
    steps.push(S::number("lim", "step.limit", "", 1.0, 2));
    Some(
        ctx.result(
            ID,
            "17.2.5.2 / 15.8.3.3.2",
            "check.oblique_bending",
            &r.combination,
            Quantity::Ratio,
            ratio,
            1.0,
            &notes,
        )
        .with_steps(steps),
    )
}

/// Crack width of the bottom (sagging) and top (hogging) bars under the frequent combination
/// (17.3.3.2), against the limit of Table 13.4 for the member's aggressiveness class.
fn crack_checks(
    ctx: &CheckContext,
    rb: &reinforcement::BeamReinforcement,
    b: f64,
    h: f64,
    fck: f64,
) -> Vec<CheckResult> {
    let (class, default) = crate::crack::exposure_class(ctx.element, ctx.building);
    let lim = crate::crack::wk_lim(class);
    let mut notes = vec!["note.crack_corner_bar"];
    if default {
        notes.push("note.exposure_default");
    }
    let faces = [
        (
            Some(rb.bottom),
            "bottom",
            ctx.governing(LimitState::Frequent, |r| r.m_pos.max(0.0))
                .map(|r| (r, r.m_pos.max(0.0))),
        ),
        (
            rb.top,
            "top",
            ctx.governing(LimitState::Frequent, |r| r.m_neg.min(0.0))
                .map(|r| (r, -r.m_neg.min(0.0))),
        ),
    ];
    let mut out = Vec::new();
    for (bars, face, gov) in faces {
        let (Some(bars), Some((r, m))) = (bars, gov) else {
            continue;
        };
        if m <= 0.0 || bars.count == 0 {
            continue;
        }
        let edge = rb.cover + rb.stirrup_diameter + bars.diameter / 2.0;
        let (wk, mut steps) = crate::crack::width(
            crate::crack::Section {
                b,
                h,
                d: h - edge,
                fck,
            },
            crate::crack::TensionBars {
                count: bars.count,
                diameter: bars.diameter,
                edge,
            },
            m,
        );
        steps.push(S::number(
            "CAA",
            "step.exposure_class",
            "Table 6.1",
            class as f64,
            0,
        ));
        steps.push(S::q(
            "wk,lim",
            "step.wk_lim",
            "Table 13.4",
            lim,
            Quantity::CrackWidth,
        ));
        let key = if face == "bottom" {
            "check.crack_width_bottom"
        } else {
            "check.crack_width_top"
        };
        out.push(
            ctx.result(
                ID,
                "17.3.3.2 / Table 13.4",
                key,
                &r.combination,
                Quantity::CrackWidth,
                wk,
                lim,
                &notes,
            )
            .with_steps(steps),
        );
    }
    out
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
    /// The formulas implemented are those of group I (fck ≤ 50 MPa).
    fn coverage(&self) -> design_codes::Coverage {
        design_codes::Coverage {
            max_fck: Some(50e6),
            ..Default::default()
        }
    }

    fn check_slab_punching(
        &self,
        ctx: &CheckContext,
        slab: &core_bim::Element,
        above: Option<&CheckContext>,
    ) -> Vec<CheckResult> {
        crate::slab::punching(crate::footing::Family::Nbr6118, ID, ctx, slab, above)
    }

    fn check_strip_footing(
        &self,
        on: &[CheckContext],
        footing: &core_bim::Element,
    ) -> Vec<CheckResult> {
        crate::strip_footing::check(crate::footing::Family::Nbr6118, ID, on, footing)
    }

    fn check_pile_cap(
        &self,
        ctx: &CheckContext,
        cap: &core_bim::Element,
        piles: &[&core_bim::Element],
    ) -> Vec<CheckResult> {
        crate::pile_cap::check(crate::footing::Family::Nbr6118, ID, ctx, cap, piles)
    }

    fn check_footing(&self, ctx: &CheckContext, footing: &core_bim::Element) -> Vec<CheckResult> {
        crate::footing::check(crate::footing::Family::Nbr6118, ID, ctx, footing)
    }

    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult> {
        if slab::is_slab_like(ctx.element) {
            let Some(c) = material::grade(&ctx.element.material.grade) else {
                return vec![];
            };
            let fcd = c.fcd();
            return slab::check(
                ctx,
                &slab::Rules {
                    code: ID,
                    flexure_clause: "17.2.2 / 19.3.3.2",
                    as_min: &|h, _| (0.67 * 0.0015 * h, "0.67·ρmin·b·h (19.3.3.2, ρmin = 0.15 %)"),
                    strength: &|d, as_, fyk| {
                        let fyd = fyk / material::GAMMA_S;
                        let x = as_ * fyd / (0.68 * fcd);
                        let m = as_ * fyd * (d - 0.4 * x);
                        let used = if x / d <= 0.45 { m } else { 0.0 };
                        (
                            used,
                            vec![
                                S::q(
                                    "x",
                                    "step.neutral_axis",
                                    "As·fyd/(0.68·fcd·b)",
                                    x,
                                    Quantity::SectionLength,
                                ),
                                S::number("x/d", "step.x_over_d", "≤ 0.45 (14.6.4.3)", x / d, 3),
                                S::q(
                                    "MRd",
                                    "step.mrd",
                                    "As·fyd·(d − 0.4·x), 0 when x/d > 0.45",
                                    used,
                                    Quantity::Moment,
                                ),
                            ],
                        )
                    },
                    fyk: material::fyk_or(ctx.element, material::FYK),
                    deflection_ratio: 250.0,
                    deflection_clause: "13.3, Table 13.3 (L/250)",
                },
            );
        }
        let Some(c) = material::grade(&ctx.element.material.grade) else {
            return vec![];
        };
        // the element's bars (RFC 0011): CA-50 unless its reinforcement names a grade
        let fyd = material::fyd_of(ctx.element);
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
                        let as_calc = md / (fyd * z);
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
                                "fyk / γs (γs = 1.15)",
                                fyd,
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
                        let as_calc = md / (fyd * z);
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
                                "fyk / γs (γs = 1.15)",
                                fyd,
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
                // Bars in the stirrups' corners at least as thick as the stirrup (18.3.3.2,
                // Amendment 1:2026); without top bars by design, hanger bars of the stirrup's
                // diameter go in the bar schedule.
                if let (Some(rb), Some(r)) = (&rebar, ctx.governing(LimitState::Uls, |r| r.v_max)) {
                    let top = rb.top.map_or(rb.stirrup_diameter, |t| t.diameter);
                    let corner = rb.bottom.diameter.min(top);
                    let notes: &[&str] = if rb.top.is_none() {
                        &["note.hangers_added"]
                    } else {
                        &[]
                    };
                    out.push(
                        ctx.result(
                            ID,
                            "18.3.3.2 (Amendment 1:2026)",
                            "check.stirrup_corner_bars",
                            &r.combination,
                            Quantity::SectionLength,
                            rb.stirrup_diameter,
                            corner,
                            notes,
                        )
                        .with_steps(vec![
                            S::fixed("ϕt", "step.stirrup", "", rb.stirrup_diameter, 1e3, "mm", 1),
                            S::fixed(
                                "ϕl,bottom",
                                "step.bar_bottom",
                                "",
                                rb.bottom.diameter,
                                1e3,
                                "mm",
                                1,
                            ),
                            S::fixed("ϕl,top", "step.bar_top", "", top, 1e3, "mm", 1),
                            S::fixed(
                                "ϕl,min",
                                "step.corner_bar",
                                "min(ϕl,bottom; ϕl,top) ≥ ϕt",
                                corner,
                                1e3,
                                "mm",
                                1,
                            ),
                        ]),
                    );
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
                    // Stirrups, Model I (17.4.2.2): VRd3 = Vc + Vsw, with Vc = Vc0 in bending
                    // (no axial force), the minimum ratio (17.4.1.1.1) and the maximum spacing
                    // (18.3.3.2). Vertical two-leg stirrups of the element's stirrup grade.
                    let fctm = 0.3 * c.fck_mpa().powf(2.0 / 3.0) * 1e6;
                    let fctd = 0.7 * fctm / material::GAMMA_C;
                    let vc0 = 0.6 * fctd * b * d;
                    let fywk = material::fywk_or(ctx.element, material::FYK);
                    let fywd = (fywk / material::GAMMA_S).min(435e6);
                    let rho_min = 0.2 * fctm / fywk;
                    let asw_s_min = rho_min * b;
                    let asw_s_calc = (r.v_max - vc0).max(0.0) / (0.9 * d * fywd);
                    let asw_s_req = asw_s_calc.max(asw_s_min);
                    let s_max = if r.v_max <= 0.67 * v_rd2 {
                        (0.6 * d).min(0.30)
                    } else {
                        (0.3 * d).min(0.20)
                    };
                    let shear_base = vec![
                        S::q("bw", "step.width", "", b, Quantity::SectionLength),
                        S::q("d", "step.effective_depth", "", d, Quantity::SectionLength),
                        S::q(
                            "fctm",
                            "step.fctm",
                            "0.3 · fck^(2/3) (fck in MPa)",
                            fctm,
                            Quantity::Stress,
                        ),
                        S::q(
                            "fctd",
                            "step.fctd",
                            "0.7 · fctm / γc",
                            fctd,
                            Quantity::Stress,
                        ),
                        S::q(
                            "Vc0",
                            "step.vc0",
                            "0.6 · fctd · bw · d",
                            vc0,
                            Quantity::Force,
                        ),
                        S::q(
                            "fywd",
                            "step.fywd",
                            "fyk / γs ≤ 435 MPa",
                            fywd,
                            Quantity::Stress,
                        ),
                    ];
                    let rho_step = S::fixed(
                        "ρsw,min",
                        "step.rho_sw_min",
                        "0.2 · fctm / fywk",
                        rho_min,
                        100.0,
                        "%",
                        3,
                    );
                    match &rebar {
                        Some(rb) => {
                            let asw =
                                2.0 * std::f64::consts::PI * rb.stirrup_diameter.powi(2) / 4.0;
                            let s = rb.stirrup_spacing;
                            let v_sw = asw / s * 0.9 * d * fywd;
                            let v_rd3 = vc0 + v_sw;
                            let rho = asw / (b * s);
                            let mut steps = shear_base.clone();
                            steps.extend([
                                S::fixed(
                                    "ϕt",
                                    "step.stirrup",
                                    "",
                                    rb.stirrup_diameter,
                                    1e3,
                                    "mm",
                                    1,
                                ),
                                S::q("Asw", "step.asw", "2 legs", asw, Quantity::Area),
                                S::fixed("s", "step.stirrup_spacing", "", s, 1e2, "cm", 1),
                                S::q(
                                    "Vsw",
                                    "step.vsw",
                                    "(Asw / s) · 0.9 · d · fywd",
                                    v_sw,
                                    Quantity::Force,
                                ),
                                S::q("VRd3", "step.vrd3", "Vc0 + Vsw", v_rd3, Quantity::Force),
                            ]);
                            out.push(
                                ctx.result(
                                    ID,
                                    "17.4.2.2 (Model I)",
                                    "check.shear_stirrups",
                                    &r.combination,
                                    Quantity::Force,
                                    r.v_max,
                                    v_rd3,
                                    &[],
                                )
                                .with_steps(steps),
                            );
                            out.push(
                                ctx.result(
                                    ID,
                                    "17.4.1.1.1",
                                    "check.shear_min_ratio",
                                    &r.combination,
                                    Quantity::Area,
                                    asw_s_min,
                                    asw / s,
                                    &["note.per_metre"],
                                )
                                .with_steps(vec![
                                    S::q("bw", "step.width", "", b, Quantity::SectionLength),
                                    S::q(
                                        "fctm",
                                        "step.fctm",
                                        "0.3 · fck^(2/3) (fck in MPa)",
                                        fctm,
                                        Quantity::Stress,
                                    ),
                                    rho_step.clone(),
                                    S::fixed(
                                        "Asw/s,min",
                                        "step.asw_s_min",
                                        "ρsw,min · bw",
                                        asw_s_min,
                                        1e4,
                                        "cm²/m",
                                        2,
                                    ),
                                    S::fixed(
                                        "ρsw",
                                        "step.rho_sw",
                                        "Asw / (bw · s)",
                                        rho,
                                        100.0,
                                        "%",
                                        3,
                                    ),
                                    S::q("Asw", "step.asw", "2 legs", asw, Quantity::Area),
                                    S::fixed("s", "step.stirrup_spacing", "", s, 1e2, "cm", 1),
                                    S::fixed(
                                        "Asw/s",
                                        "step.asw_s",
                                        "Asw / s",
                                        asw / s,
                                        1e4,
                                        "cm²/m",
                                        2,
                                    ),
                                ]),
                            );
                            out.push(
                                ctx.result(
                                    ID,
                                    "18.3.3.2",
                                    "check.stirrup_spacing",
                                    &r.combination,
                                    Quantity::SectionLength,
                                    s,
                                    s_max,
                                    &[],
                                )
                                .with_steps(vec![
                                    S::q("VSd", "step.v_sd", "", r.v_max, Quantity::Force),
                                    S::q("VRd2", "step.vrd2", "", v_rd2, Quantity::Force),
                                    S::q(
                                        "d",
                                        "step.effective_depth",
                                        "",
                                        d,
                                        Quantity::SectionLength,
                                    ),
                                    S::fixed("s", "step.stirrup_spacing", "", s, 1e2, "cm", 1),
                                    S::q(
                                        "smax",
                                        "step.s_max",
                                        "VSd ≤ 0.67·VRd2: 0.6·d ≤ 300 mm; else 0.3·d ≤ 200 mm",
                                        s_max,
                                        Quantity::SectionLength,
                                    ),
                                ]),
                            );
                        }
                        None => {
                            let v_rd3_req = vc0 + asw_s_req * 0.9 * d * fywd;
                            let mut steps = shear_base.clone();
                            steps.extend([
                                S::fixed(
                                    "Asw/s,calc",
                                    "step.asw_s_calc",
                                    "(VSd − Vc0) / (0.9 · d · fywd)",
                                    asw_s_calc,
                                    1e4,
                                    "cm²/m",
                                    2,
                                ),
                                rho_step,
                                S::fixed(
                                    "Asw/s,min",
                                    "step.asw_s_min",
                                    "ρsw,min · bw",
                                    asw_s_min,
                                    1e4,
                                    "cm²/m",
                                    2,
                                ),
                                S::fixed(
                                    "Asw/s",
                                    "step.asw_s_req",
                                    "max(Asw/s,calc; Asw/s,min)",
                                    asw_s_req,
                                    1e4,
                                    "cm²/m",
                                    2,
                                ),
                                S::q(
                                    "smax",
                                    "step.s_max",
                                    "VSd ≤ 0.67·VRd2: 0.6·d ≤ 300 mm; else 0.3·d ≤ 200 mm",
                                    s_max,
                                    Quantity::SectionLength,
                                ),
                                S::q(
                                    "VRd3",
                                    "step.vrd3",
                                    "Vc0 + (Asw/s) · 0.9 · d · fywd",
                                    v_rd3_req,
                                    Quantity::Force,
                                ),
                            ]);
                            out.push(
                                ctx.result(
                                    ID,
                                    "17.4.2.2 (Model I)",
                                    "check.shear_stirrups",
                                    &r.combination,
                                    Quantity::Force,
                                    r.v_max,
                                    v_rd3_req,
                                    &["note.stirrups_required_reported"],
                                )
                                .with_steps(steps),
                            );
                        }
                    }
                }
                if let Some(rb) = &rebar {
                    out.extend(crack_checks(ctx, rb, b, h, c.fck));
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
            Some(MemberKind::Column | MemberKind::Wall) => {
                out.extend(crate::wall::check(crate::footing::Family::Nbr6118, ID, ctx));
                let n_max = ctx
                    .results
                    .iter()
                    .filter(|r| r.limit_state == LimitState::Uls)
                    .map(|r| r.n)
                    .fold(0.0, f64::max);
                out.extend(reinforcement::min_steel_check(
                    ctx,
                    ID,
                    "17.3.5.3.1",
                    (0.15 * n_max / fyd).max(0.004 * b * h),
                    "max(0.15·Nd/fyd; 0.004·Ac)",
                ));
                if let Some(c) = oblique_bending(ctx, b, h, fcd) {
                    out.push(c);
                }
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.n) {
                    let ac = b * h;
                    let (as_min, _, provided) =
                        reinforcement::column_steel(ctx.element, 0.004 * ac, COLUMN_D_PRIME);
                    let fsd = fyd.min(420e6);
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
                            &[
                                "note.no_slenderness",
                                if provided {
                                    "note.column_bars_provided"
                                } else {
                                    "note.as_min_assumed"
                                },
                            ],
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
                                "As",
                                if provided {
                                    "step.as_column"
                                } else {
                                    "step.as_min_column"
                                },
                                if provided { "provided" } else { "0.40 % · Ac" },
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

    /// Pure bending of a doubly reinforced section must match the textbook balance:
    /// with Nd = 0 and the bars yielding, MRd ≈ As·fyd·(h − 2d') when the compression bars carry
    /// most of the couple; and MRd falls to zero at the crushing load.
    #[test]
    fn column_resisting_moment() {
        let (b, h, d) = (0.20, 0.40, 0.04);
        let fcd = 30e6 / 1.4;
        let as_face = 0.004 * b * h / 2.0;
        let m0 = m_rd(b, h, as_face, d, fcd, material::fyd(), 0.0).unwrap();
        // bounded by the steel couple plus a small concrete contribution
        let steel = as_face * material::fyd() * (h - 2.0 * d);
        assert!(m0 > 0.9 * steel && m0 < 1.3 * steel, "{m0} vs {steel}");
        // moderate compression increases the moment (below the balance point)
        let m1 = m_rd(b, h, as_face, d, fcd, material::fyd(), 300e3).unwrap();
        assert!(m1 > m0, "{m1} <= {m0}");
        // beyond the crushing load there is no capacity
        let n_max = 0.85 * fcd * b * h + 2.0 * as_face * 420e6;
        assert!(m_rd(b, h, as_face, d, fcd, material::fyd(), n_max * 1.01).is_none());
    }

    /// Approximate curvature by hand: 25×25 C30, Nd = 800 kN, le = 3 m, no first-order moment.
    /// M1d,min = 800·(0.015 + 0.03·0.25) = 18 kN·m, λ = 41.6 > λ1 = 35,
    /// ν = 0.597, 1/r = 0.005/(0.25·1.097), M2d = 800·3²/10·(1/r) = 13.13 kN·m.
    #[test]
    fn approximate_curvature_by_hand() {
        let fcd = 30e6 / 1.4;
        let nd = 800e3;
        let nu = nd / (0.0625 * fcd);
        let end = slender::EndMoments {
            ma: 0.0,
            ratio: 1.0,
            envelope: 0.0,
        };
        let (md, lambda, lambda1, m2, _) = second_order(nd, end, 0.25, 3.0, nu, "x").unwrap();
        let m1 = nd * (0.015 + 0.03 * 0.25);
        let m2_hand = nd * 9.0 / 10.0 * (0.005 / (0.25 * (nu + 0.5)));
        assert!((lambda - 41.569).abs() < 1e-3 && lambda1 == 35.0);
        assert!((m2 - m2_hand).abs() < 1e-6 && (md - (m1 + m2_hand)).abs() < 1e-6);
        assert!((m2 - 13_130.0).abs() < 20.0, "{m2}");
        // a short column needs no second-order moment
        let (_, _, _, m2s, _) = second_order(nd, end, 0.25, 1.5, nu, "x").unwrap();
        assert_eq!(m2s, 0.0);
    }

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
