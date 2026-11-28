//! ABNT NBR 6118:2023 — MVP subset. Assumptions are declared in `notes`.
//!
//! Beams: simple bending with ductility limit x/d ≤ 0.45 (14.6.4.3), required vs. provided
//! reinforcement (with As,min), compression strut VRd2 (Model I), elastic deflection L/250.
//! Columns: simplified concentric compression.
//! Pending (Phase 2): Branson/creep in deflection, VRd3/stirrups, cracking (17.3),
//! columns with minimum eccentricities and second-order effects (15.x), slabs, punching shear,
//! foundations.

use core_bim::{LimitState, MaterialFamily, MemberKind, SectionRef};
use design_codes::{CheckContext, CheckResult, CheckStep as S, DesignCode};
use i18n::Quantity;

use crate::{material, reinforcement, section};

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
/// elastic-perfectly plastic steel. `None` when `nd` exceeds the section's crushing load.
pub fn m_rd(b: f64, h: f64, as_face: f64, d_prime: f64, fcd: f64, nd: f64) -> Option<f64> {
    section::m_resist(b, h, as_face, d_prime, stress_block(fcd), rebar_steel(), nd)
}

fn stress_block(fcd: f64) -> section::Block {
    section::Block {
        stress: 0.85 * fcd,
        depth_factor: 0.8,
        eps_cu: EPS_CU,
    }
}

fn rebar_steel() -> section::Steel {
    section::Steel {
        fy: material::fyd(),
        es: ES,
    }
}

/// Combined compression and biaxial bending of columns, simplified (17.2.5.2 with α = 1):
/// (MSd,x/MRd,x) + (MSd,y/MRd,y) ≤ 1, with each design moment at least the minimum first-order
/// moment M1d,min = Nd·(0.015 + 0.03·h) (11.3.3.4.3) and the minimum reinforcement (0.4 % of Ac,
/// half on each face) assumed. Worst ULS combination.
fn oblique_bending(ctx: &CheckContext, b: f64, h: f64, fcd: f64) -> Option<CheckResult> {
    let ac = b * h;
    let (as_total, d_prime, provided) =
        reinforcement::column_steel(ctx.element, 0.004 * ac, COLUMN_D_PRIME);
    let as_face = as_total / 2.0;
    let worst = ctx
        .results
        .iter()
        .filter(|r| r.limit_state == LimitState::Uls && r.n > 0.0)
        .map(|r| {
            let nd = r.n;
            // strong axis: depth h; weak axis: depth b
            let m1x = nd * (0.015 + 0.03 * h);
            let m1y = nd * (0.015 + 0.03 * b);
            let mx = r.m_pos.abs().max(r.m_neg.abs()).max(m1x);
            let my = r.m_minor.abs().max(m1y);
            let rx = m_rd(b, h, as_face, d_prime, fcd, nd);
            let ry = m_rd(h, b, as_face, d_prime, fcd, nd);
            let ratio = match (rx, ry) {
                (Some(x), Some(y)) if x > 0.0 && y > 0.0 => mx / x + my / y,
                _ => f64::INFINITY,
            };
            (
                r,
                ratio,
                nd,
                m1x,
                mx,
                rx.unwrap_or(0.0),
                m1y,
                my,
                ry.unwrap_or(0.0),
            )
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let (r, ratio, nd, m1x, mx, rx, m1y, my, ry) = worst;
    Some(
        ctx.result(
            ID,
            "17.2.5.2 / 11.3.3.4.3",
            "check.oblique_bending",
            &r.combination,
            Quantity::Ratio,
            ratio,
            1.0,
            &[
                "note.no_slenderness",
                if provided {
                    "note.bars_lumped_faces"
                } else {
                    "note.as_min_assumed"
                },
                "note.envelope_moments",
            ],
        )
        .with_steps(vec![
            S::q("Nd", "step.n_sd", "", nd, Quantity::Force),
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
            S::q(
                "M1d,min,x",
                "step.m1d_min",
                "Nd · (0.015 + 0.03 · h)",
                m1x,
                Quantity::Moment,
            ),
            S::q(
                "MSd,x",
                "step.mx_sd",
                "max(Mx; M1d,min,x)",
                mx,
                Quantity::Moment,
            ),
            S::q(
                "MRd,x",
                "step.mrd_x",
                "εcu = 3.5 ‰, 0.85·fcd over 0.8·x",
                rx,
                Quantity::Moment,
            ),
            S::q(
                "M1d,min,y",
                "step.m1d_min",
                "Nd · (0.015 + 0.03 · b)",
                m1y,
                Quantity::Moment,
            ),
            S::q(
                "MSd,y",
                "step.my_sd",
                "max(My; M1d,min,y)",
                my,
                Quantity::Moment,
            ),
            S::q(
                "MRd,y",
                "step.mrd_y",
                "εcu = 3.5 ‰, 0.85·fcd over 0.8·x",
                ry,
                Quantity::Moment,
            ),
            S::number(
                "η",
                "step.interaction",
                "MSd,x/MRd,x + MSd,y/MRd,y",
                ratio,
                3,
            ),
            S::number("lim", "step.limit", "", 1.0, 2),
        ]),
    )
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
                        let as_calc = md / (material::fyd() * z);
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
                                "fyk / γs (CA-50, γs = 1.15)",
                                material::fyd(),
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
                        let as_calc = md / (material::fyd() * z);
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
                                "fyk / γs (CA-50, γs = 1.15)",
                                material::fyd(),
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
            Some(MemberKind::Column) => {
                if let Some(c) = oblique_bending(ctx, b, h, fcd) {
                    out.push(c);
                }
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.n) {
                    let ac = b * h;
                    let (as_min, _, provided) =
                        reinforcement::column_steel(ctx.element, 0.004 * ac, COLUMN_D_PRIME);
                    let fsd = material::fyd().min(420e6);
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
        let m0 = m_rd(b, h, as_face, d, fcd, 0.0).unwrap();
        // bounded by the steel couple plus a small concrete contribution
        let steel = as_face * material::fyd() * (h - 2.0 * d);
        assert!(m0 > 0.9 * steel && m0 < 1.3 * steel, "{m0} vs {steel}");
        // moderate compression increases the moment (below the balance point)
        let m1 = m_rd(b, h, as_face, d, fcd, 300e3).unwrap();
        assert!(m1 > m0, "{m1} <= {m0}");
        // beyond the crushing load there is no capacity
        let n_max = 0.85 * fcd * b * h + 2.0 * as_face * 420e6;
        assert!(m_rd(b, h, as_face, d, fcd, n_max * 1.01).is_none());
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
