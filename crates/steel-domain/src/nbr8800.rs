//! ABNT NBR 8800:2008 — MVP subset. Assumptions are declared in `notes`.
//!
//! Implemented: bending (compact section, laterally braced), shear (compact web),
//! compression with flexural buckling (Q = 1, K = 1), deflection (Annex C).
//! Pending (Phase 2): FLT/FLM/FLA (lateral-torsional, flange and web local buckling; full Annex G),
//! combined axial and bending (5.5.1.2), local buckling (Annex F), tension, connections (6.x).

use core_bim::{LimitState, MaterialFamily, MemberKind};
use design_codes::{CheckContext, CheckResult, CheckStep as S, DesignCode, ParamSpec};
use i18n::Quantity;

use crate::material;
use crate::shape::IShape;

/// γa1, the resistance factor of yielding and instability (Table 3, normal combinations): a
/// parameter an environment may set (RFC 0014).
pub const GAMMA_A1: ParamSpec = ParamSpec {
    id: "gamma_a1",
    symbol: "γa1",
    default: 1.10,
    min: 1.0,
    max: 1.5,
    clause: "4.8.2 Table 3",
};
const ID: &str = "nbr8800:2008";

/// A deflection divisor as written in a limit: 350, 287.5.
fn fmt_div(d: f64) -> String {
    if d.fract() == 0.0 {
        format!("{d:.0}")
    } else {
        format!("{d}")
    }
}

pub struct Nbr8800;

/// Global buckling reduction factor χ (5.3.3).
pub fn chi(lambda0: f64) -> f64 {
    if lambda0 <= 1.5 {
        0.658_f64.powf(lambda0 * lambda0)
    } else {
        0.877 / (lambda0 * lambda0)
    }
}

/// Plastic modulus about the minor axis of an I shape: Zy = bf²·tf/2 + (d − 2tf)·tw²/4, with
/// tf from the catalog or the parametric section, or estimated from the area.
fn z_minor(s: &core_bim::SectionProperties) -> f64 {
    IShape::from(s)
        .map(|i| i.zy)
        .unwrap_or(s.width * s.width * s.depth / 4.0)
}

/// Combined axial force and bending (5.5.1.2), worst ULS combination:
/// NSd/NRd ≥ 0.2: NSd/NRd + 8/9·(Mx,Sd/Mx,Rd + My,Sd/My,Rd) ≤ 1;
/// otherwise NSd/(2·NRd) + (Mx,Sd/Mx,Rd + My,Sd/My,Rd) ≤ 1.
fn combined(ctx: &CheckContext, g: &material::SteelGrade) -> Option<CheckResult> {
    let s = &ctx.props.section;
    let ga1 = ctx.param(&GAMMA_A1);
    let worst = ctx
        .results
        .iter()
        .filter(|r| r.limit_state == LimitState::Uls)
        .filter(|r| r.m_pos.abs().max(r.m_neg.abs()) > 1e-6 || r.m_minor.abs() > 1e-6)
        .map(|r| {
            let ne = std::f64::consts::PI.powi(2) * g.e * s.i_minor / r.length.powi(2);
            let lambda0 = (s.area * g.fy / ne).sqrt();
            let n_rd = chi(lambda0) * s.area * g.fy / ga1;
            let mx_rd = bending_resistance(s, g, r.length, bracing(ctx.element), ga1)
                .map(|x| x.0)
                .unwrap_or(s.z_pl_major * g.fy / ga1);
            let my_rd = z_minor(s) * g.fy / ga1;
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

/// Lateral bracing data of a member (`steel.design` extension): unbraced length for lateral-
/// torsional buckling (m) and moment gradient factor Cb. Defaults: the member length and
/// Cb = 1.0 (conservative). The effective lengths K·L (m) of the compression checks of
/// cold-formed channels are here too (RFC 0020, 5.5); the other checks take K = 1.0.
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Deserialize)]
pub struct Bracing {
    #[serde(default)]
    pub lb: Option<f64>,
    #[serde(default)]
    pub cb: Option<f64>,
    /// Flexural buckling about the major axis.
    #[serde(default)]
    pub kx_lx: Option<f64>,
    /// Flexural buckling about the minor axis.
    #[serde(default)]
    pub ky_ly: Option<f64>,
    /// Torsional buckling.
    #[serde(default)]
    pub kz_lz: Option<f64>,
}

impl Bracing {
    /// KxLx, KyLy and KzLz of a member of `length`: those given, else the length (K = 1.0).
    pub fn effective_lengths(&self, length: f64) -> [f64; 3] {
        [self.kx_lx, self.ky_ly, self.kz_lz].map(|l| l.unwrap_or(length))
    }

    /// Whether any effective length was given.
    pub fn has_effective_lengths(&self) -> bool {
        self.kx_lx.is_some() || self.ky_ly.is_some() || self.kz_lz.is_some()
    }
}

pub const DESIGN_EXT: &str = "steel.design";

/// Bracing of an element from its `steel.design` extension.
pub fn bracing(e: &core_bim::Element) -> Bracing {
    e.ext
        .get(DESIGN_EXT)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

/// Design bending resistance about the major axis of a doubly symmetric I shape, rolled or
/// welded (Annex G): the least of lateral-torsional (FLT), flange local (FLM) and web local
/// (FLA) buckling, with its calculation record. Welded flanges use kc in FLM (Table G.1).
/// `None` for slender webs (Annex H, not covered).
pub fn bending_resistance(
    s: &core_bim::SectionProperties,
    g: &material::SteelGrade,
    length: f64,
    br: Bracing,
    ga1: f64,
) -> Option<(f64, Vec<design_codes::CheckStep>, &'static str)> {
    let i = IShape::from(s)?;
    let (e, fy) = (g.e, g.fy);
    let (tw, tf, h) = (i.tw, i.tf, i.h);
    let welded = s.fabrication == core_bim::Fabrication::Welded;
    let w = s.w_el_major;
    let mpl = s.z_pl_major * fy;
    let sigma_r = 0.3 * fy;
    let mr = (fy - sigma_r) * w;
    let iy = s.i_minor;
    let ry = (iy / s.area).sqrt();
    let (j, cw) = (i.j, i.cw);
    let lb = br.lb.unwrap_or(length).max(1e-3);
    let cb = br.cb.unwrap_or(1.0).clamp(1.0, 3.0);

    // FLT (G.2.1)
    let lam = lb / ry;
    let lam_p = 1.76 * (e / fy).sqrt();
    let beta1 = (fy - sigma_r) * w / (e * j);
    let lam_r = 1.38 * (iy * j).sqrt() / (ry * j * beta1)
        * (1.0 + (1.0 + 27.0 * cw * beta1 * beta1 / iy).sqrt()).sqrt();
    let mcr = cb * std::f64::consts::PI.powi(2) * e * iy / (lb * lb)
        * (cw / iy * (1.0 + 0.039 * j * lb * lb / cw)).sqrt();
    let m_flt = if lam <= lam_p {
        mpl
    } else if lam <= lam_r {
        (cb * (mpl - (mpl - mr) * (lam - lam_p) / (lam_r - lam_p))).min(mpl)
    } else {
        mcr.min(mpl)
    };
    // FLM (Table G.1): rolled λr = 0.83√(E/(fy − σr)), Mcr = 0.69·E·W/λ²; welded
    // λr = 0.95√(E/((fy − σr)/kc)), Mcr = 0.90·E·kc·W/λ², kc = 4/√(h/tw) in [0.35, 0.76]
    let lf = i.bf / (2.0 * tf);
    let lf_p = 0.38 * (e / fy).sqrt();
    let kc = (4.0 / (h / tw).sqrt()).clamp(0.35, 0.76);
    let lf_r = if welded {
        0.95 * (e / ((fy - sigma_r) / kc)).sqrt()
    } else {
        0.83 * (e / (fy - sigma_r)).sqrt()
    };
    let m_flm = if lf <= lf_p {
        mpl
    } else if lf <= lf_r {
        mpl - (mpl - mr) * (lf - lf_p) / (lf_r - lf_p)
    } else if welded {
        0.90 * e * kc * w / (lf * lf)
    } else {
        0.69 * e * w / (lf * lf)
    };
    // FLA (G.2.3)
    let lw = h / tw;
    let lw_p = 3.76 * (e / fy).sqrt();
    let lw_r = 5.70 * (e / fy).sqrt();
    if lw > lw_r {
        return None;
    }
    let m_fla = if lw <= lw_p {
        mpl
    } else {
        mpl - (mpl - fy * w) * (lw - lw_p) / (lw_r - lw_p)
    };
    let (mrk, mode) = [(m_flt, "FLT"), (m_flm, "FLM"), (m_fla, "FLA")]
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .expect("three modes");
    let m_rd = mrk / ga1;
    use design_codes::CheckStep as S;
    let steps = vec![
        S::fixed("Zx", "step.zx", "", s.z_pl_major, 1e6, "cm³", 1),
        S::q("fy", "step.fy", "", fy, Quantity::Stress),
        S::q("Mpl", "step.mpl", "Zx · fy", mpl, Quantity::Moment),
        S::q(
            "Mr",
            "step.mr",
            "(fy − σr) · Wx, σr = 0.3 fy",
            mr,
            Quantity::Moment,
        ),
        S::q(
            "Lb",
            "step.lb",
            if br.lb.is_some() {
                "steel.design.lb"
            } else {
                "member length"
            },
            lb,
            Quantity::Length,
        ),
        S::number(
            "Cb",
            "step.cb",
            if br.cb.is_some() {
                "steel.design.cb"
            } else {
                "1.0 (conservative)"
            },
            cb,
            2,
        ),
        S::number("λ", "step.lambda_ltb", "Lb / ry", lam, 1),
        S::number("λp", "step.lambda_p", "1.76 · √(E/fy)", lam_p, 1),
        S::number(
            "λr",
            "step.lambda_r",
            "1.38·√(Iy·J)/(ry·J·β1)·√(1 + √(1 + 27·Cw·β1²/Iy))",
            lam_r,
            1,
        ),
        S::q("MRk,FLT", "step.m_flt", "G.2.1", m_flt, Quantity::Moment),
        S::number(
            "bf/2tf",
            "step.lambda_flange",
            if welded {
                "λp = 0.38√(E/fy), λr = 0.95√(E·kc/(fy − σr)), kc = 4/√(h/tw)"
            } else {
                "λp = 0.38√(E/fy), λr = 0.83√(E/(fy − σr))"
            },
            lf,
            2,
        ),
        S::q("MRk,FLM", "step.m_flm", "G.2.2", m_flm, Quantity::Moment),
        S::number(
            "h/tw",
            "step.lambda_web",
            "λp = 3.76√(E/fy), λr = 5.70√(E/fy)",
            lw,
            1,
        ),
        S::q("MRk,FLA", "step.m_fla", "G.2.3", m_fla, Quantity::Moment),
        S::number("γa1", "step.gamma_a1", "", ga1, 2),
        S::q(
            "MRd",
            "step.mrd",
            &format!("min(MRk) / γa1 — governed by {mode}"),
            m_rd,
            Quantity::Moment,
        ),
    ];
    Some((m_rd, steps, mode))
}

/// Design shear resistance parallel to the flanges of an I or H shape (5.4.3.5): 5.4.3.1.1
/// with λ = bf/2tf, kv = 1.2 and Vpl = 0.60·Aw·fy, Aw = 2·bf·tf (5.4.3.1.2).
pub fn weak_axis_shear(s: &IShape, fy: f64, e: f64, ga1: f64) -> (f64, Vec<S>) {
    let kv = 1.2;
    let lambda = s.bf / (2.0 * s.tf);
    let lp = 1.10 * (kv * e / fy).sqrt();
    let lr = 1.37 * (kv * e / fy).sqrt();
    let aw = 2.0 * s.bf * s.tf;
    let v_pl = 0.6 * aw * fy;
    let (factor, formula) = if lambda <= lp {
        (1.0, "Vpl / γa1 (λ ≤ λp)")
    } else if lambda <= lr {
        (lp / lambda, "(λp/λ) · Vpl / γa1 (λp < λ ≤ λr)")
    } else {
        (
            1.24 * (lp / lambda).powi(2),
            "1.24 (λp/λ)² · Vpl / γa1 (λ > λr)",
        )
    };
    let v_rd = factor * v_pl / ga1;
    let steps = vec![
        S::q("bf", "step.bf", "", s.bf, Quantity::SectionLength),
        S::fixed("tf", "step.tf", "", s.tf, 1e3, "mm", 1),
        S::q("Aw", "step.aw", "2 · bf · tf", aw, Quantity::Area),
        S::number("λ", "step.lambda_flange", "bf / 2tf", lambda, 2),
        S::number("λp", "step.lambda_p", "1.10 √(kv·E/fy), kv = 1.2", lp, 2),
        S::number("λr", "step.lambda_r", "1.37 √(kv·E/fy)", lr, 2),
        S::q("Vpl", "step.vpl", "0.60 · Aw · fy", v_pl, Quantity::Force),
        S::q("VRd", "step.vrd", formula, v_rd, Quantity::Force),
    ];
    (v_rd, steps)
}

impl DesignCode for Nbr8800 {
    fn id(&self) -> &'static str {
        ID
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["nbr8800", "nbr-8800"]
    }
    fn parameters(&self) -> &'static [ParamSpec] {
        &[GAMMA_A1]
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
            crate::connection_checks::Family::Nbr8800,
            ID,
            ctx,
            connection,
        )
    }

    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult> {
        let Some(g) = material::grade(&ctx.element.material.grade) else {
            return vec![];
        };
        let ga1 = ctx.param(&GAMMA_A1);
        let s = &ctx.props.section;
        if IShape::from(s).is_none() {
            return vec![ctx.not_covered(ID, "note.section_not_covered")];
        }
        let mut out = Vec::new();
        match ctx.element.member_kind() {
            Some(MemberKind::Beam) => {
                if let Some(r) = ctx.governing(LimitState::Uls, |r| r.m_max) {
                    let br = bracing(ctx.element);
                    let notes: &[&str] = match (br.lb.is_some(), br.cb.is_some()) {
                        (false, false) => &["note.lb_member_length", "note.cb_one"],
                        (false, true) => &["note.lb_member_length"],
                        (true, false) => &["note.cb_one"],
                        (true, true) => &[],
                    };
                    match bending_resistance(s, &g, r.length, br, ga1) {
                        Some((m_rd, steps, _)) => out.push(
                            ctx.result(
                                ID,
                                "5.4.2.2 / Annex G",
                                "check.bending",
                                &r.combination,
                                Quantity::Moment,
                                r.m_max,
                                m_rd,
                                notes,
                            )
                            .with_steps(steps),
                        ),
                        None => out.push(ctx.result(
                            ID,
                            "Annex H",
                            "check.bending",
                            &r.combination,
                            Quantity::Moment,
                            r.m_max,
                            0.0,
                            &["note.slender_web"],
                        )),
                    }
                }
                if let (Some(r), Some(tw)) =
                    (ctx.governing(LimitState::Uls, |r| r.v_max), s.web_thickness)
                {
                    let aw = s.depth * tw;
                    let v_pl = 0.6 * aw * g.fy;
                    let v_rd = v_pl / ga1;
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
                    // the building's floor limit (RFC 0013), else Table C.1's L/350
                    let div = ctx
                        .building
                        .and_then(|b| b.criteria.floor_deflection)
                        .unwrap_or(350.0);
                    let lim = format!("L / {}", fmt_div(div));
                    out.push(
                        ctx.result(
                            ID,
                            &format!("Annex C, Table C.1 ({})", lim.replace(' ', "")),
                            "check.deflection",
                            &r.combination,
                            Quantity::Deflection,
                            r.deflection,
                            r.length / div,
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
                                &lim,
                                r.length / div,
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
                    let n_rd = x * s.area * g.fy / ga1;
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
        // Shear parallel to the flanges (I and H bent about the minor axis, 5.4.3.5): the
        // procedure of 5.4.3.1.1 with kv = 1.2, h = bf/2, tw = tf and Aw = 2·bf·tf.
        if let (Some(r), Some(i)) = (
            ctx.governing(LimitState::Uls, |r| r.v_minor),
            IShape::from(s),
        ) && r.v_minor > 0.0
        {
            let (v_rd, steps) = weak_axis_shear(&i, g.fy, g.e, ga1);
            out.push(
                ctx.result(
                    ID,
                    "5.4.3.5",
                    "check.shear_minor",
                    &r.combination,
                    Quantity::Force,
                    r.v_minor,
                    v_rd,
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
    use analysis_engine::MemberResult;
    use core_bim::{
        Element, ElementKind, Id, Line3, MaterialRef, MemberProperties, Point3, SectionRef,
    };

    fn beam() -> Element {
        Element {
            member_type: None,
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

    /// Benchmark: W250x25.3 / A572-50 braced at short intervals -> MRd = Zx*fy/ga1 =
    /// 311.1 cm3 * 345 MPa / 1.10 = 97.57 kN.m (compact flange and web).
    #[test]
    fn bending_capacity_benchmark() {
        let mut e = beam();
        // braced every 0.5 m: no lateral-torsional buckling, compact flange and web
        e.ext
            .insert(DESIGN_EXT.into(), serde_json::json!({ "lb": 0.5 }));
        let props = MemberProperties {
            section: crate::catalog::lookup("W250x25.3").unwrap(),
            e_modulus: 200e9,
            unit_weight: 77_000.0,
            thermal_expansion: 1.2e-5,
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
            v_minor: 0.0,
            stations: vec![],
            strip: None,
        };
        let ctx = CheckContext {
            element: &e,
            props: &props,
            results: vec![&r],
            building: None,
            params: &design_codes::Params::DEFAULTS,
        };
        let out = Nbr8800.check_member(&ctx);
        let bend = out.iter().find(|c| c.check == "check.bending").unwrap();
        assert!((bend.capacity - 97_572.0).abs() < 10.0, "{}", bend.capacity);
        assert!(bend.utilization < 1.0);

        // an environment setting γa1 = 1.25 (RFC 0014): the resistance follows and the
        // calculation record shows the value used
        let values = [("gamma_a1".to_string(), 1.25)].into();
        let params = design_codes::Params::of(&Nbr8800, &values).unwrap();
        assert!(params.modified(Nbr8800.parameters()));
        let ctx = CheckContext {
            params: &params,
            ..ctx
        };
        let out = Nbr8800.check_member(&ctx);
        let bend = out.iter().find(|c| c.check == "check.bending").unwrap();
        assert!(
            (bend.capacity - 97_572.0 * 1.10 / 1.25).abs() < 10.0,
            "{}",
            bend.capacity
        );
        assert!(
            bend.steps
                .iter()
                .any(|st| st.symbol == "γa1" && st.value == 1.25)
        );
        // a key the code does not declare, or a value out of its range, is refused
        let bad = [("gamma_x".to_string(), 1.2)].into();
        let err = design_codes::Params::of(&Nbr8800, &bad).unwrap_err();
        assert!(
            err.starts_with("ENV_PARAMETER") && err.contains("gamma_a1"),
            "{err}"
        );
        let far = [("gamma_a1".to_string(), 0.5)].into();
        assert!(design_codes::Params::of(&Nbr8800, &far).is_err());
    }

    /// The building's floor limit (RFC 0013) replaces Table C.1's L/350.
    #[test]
    fn deflection_limit_comes_from_the_building() {
        let e = beam();
        let props = MemberProperties {
            section: crate::catalog::lookup("W250x25.3").unwrap(),
            e_modulus: 200e9,
            unit_weight: 77_000.0,
            thermal_expansion: 1.2e-5,
        };
        let r = MemberResult {
            element: e.id,
            combination: "ELS1".into(),
            limit_state: LimitState::Sls,
            n: 0.0,
            v_max: 0.0,
            m_max: 0.0,
            deflection: 0.012,
            length: 6.0,
            m_pos: 0.0,
            m_neg: 0.0,
            m_minor: 0.0,
            v_minor: 0.0,
            stations: vec![],
            strip: None,
        };
        let mut b = core_bim::BuildingSettings::default();
        let limit = |b: Option<&core_bim::BuildingSettings>| {
            let ctx = CheckContext {
                element: &e,
                props: &props,
                results: vec![&r],
                building: b,
                params: &design_codes::Params::DEFAULTS,
            };
            let out = Nbr8800.check_member(&ctx);
            let d = out.iter().find(|c| c.check == "check.deflection").unwrap();
            (d.capacity, d.clause.clone())
        };
        let (cap, clause) = limit(None);
        assert!(
            (cap - 6.0 / 350.0).abs() < 1e-12 && clause.contains("L/350"),
            "{clause}"
        );
        assert_eq!(
            limit(Some(&b)).0,
            cap,
            "a building without the criterion keeps L/350"
        );
        b.criteria.floor_deflection = Some(500.0);
        let (cap, clause) = limit(Some(&b));
        assert!(
            (cap - 6.0 / 500.0).abs() < 1e-12 && clause.contains("L/500"),
            "{clause}"
        );
    }

    #[test]
    fn chi_is_continuous_at_1_5() {
        let (a, b) = (chi(1.5 - 1e-9), chi(1.5 + 1e-9));
        assert!((a - b).abs() < 2e-3, "{a} vs {b}");
    }

    /// Annex G regions: short bracing gives the plastic moment, 6 m unbraced is elastic LTB.
    #[test]
    fn lateral_torsional_buckling_regions() {
        let s = crate::catalog::lookup("W250x25.3").unwrap();
        let g = material::grade("A572-50").unwrap();
        let (short, _, mode) = bending_resistance(
            &s,
            &g,
            6.0,
            Bracing {
                lb: Some(0.5),
                cb: None,
                ..Default::default()
            },
            GAMMA_A1.default,
        )
        .unwrap();
        assert_eq!(mode, "FLT");
        assert!((short - s.z_pl_major * g.fy / GAMMA_A1.default).abs() < 1e-6);
        let (long, _, _) =
            bending_resistance(&s, &g, 6.0, Bracing::default(), GAMMA_A1.default).unwrap();
        assert!(long < 0.25 * short, "{long} vs {short}");
        // Cb raises the resistance, never above the plastic moment
        let (cb, _, _) = bending_resistance(
            &s,
            &g,
            6.0,
            Bracing {
                lb: Some(1.5),
                cb: Some(1.3),
                ..Default::default()
            },
            GAMMA_A1.default,
        )
        .unwrap();
        let (one, _, _) = bending_resistance(
            &s,
            &g,
            6.0,
            Bracing {
                lb: Some(1.5),
                cb: None,
                ..Default::default()
            },
            GAMMA_A1.default,
        )
        .unwrap();
        assert!(cb > one && cb <= short + 1e-6);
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

    /// FLM of a welded flange (Table G.1, λr = 0.95√(E·kc/(fy − σr))) by hand: λ = 12,
    /// λp = 9.149, λr = 19.70, MRd = 644.43 kN·m; the same geometry rolled (λr = 23.89) gives
    /// 664.46 kN·m.
    #[test]
    fn welded_flange_local_buckling() {
        let g = crate::material::grade("A572-50").unwrap();
        let br = Bracing {
            lb: Some(0.3),
            cb: None,
            ..Default::default()
        };
        let (w, _, mode) =
            bending_resistance(&ps_500x300(true), &g, 6.0, br, GAMMA_A1.default).unwrap();
        let (r, _, _) =
            bending_resistance(&ps_500x300(false), &g, 6.0, br, GAMMA_A1.default).unwrap();
        assert_eq!(mode, "FLM");
        assert!((w - 644_427.9).abs() / w < 1e-4, "{w}");
        assert!((r - 664_455.0).abs() / r < 1e-4, "{r}");
    }
    /// 5.4.3.5 by hand with fy = 345 MPa, E = 200 GPa: λp = 29.01, λr = 36.13; welded I with
    /// bf/2tf = 12, 31.25 and 41.67 → VRd = 1411.36, 1397.68 and 678.81 kN (0.6·fy·2·bf·tf /
    /// 1.10 times 1, λp/λ and 1.24(λp/λ)²).
    #[test]
    fn weak_axis_shear_follows_5_4_3_5() {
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
            (0.3, 0.0125, 1_411_363.64),
            (0.5, 0.008, 1_397_675.6),
            (0.5, 0.006, 678_813.7),
        ] {
            let (v_rd, steps) = weak_axis_shear(&welded(bf, tf), 345e6, 200e9, GAMMA_A1.default);
            assert!(
                (v_rd - expected).abs() / expected < 1e-6,
                "{bf}x{tf}: {v_rd}"
            );
            assert!((steps.last().unwrap().value - v_rd).abs() < 1e-6);
        }
    }

    /// A shear tab on `beam` with the given bolts (RFC 0010 §10 tests).
    fn shear_tab(beam: &Element, bolts: serde_json::Value) -> Element {
        let params = serde_json::from_value(serde_json::json!({
            "template": "shear_tab", "at": "start", "plate_thickness": 0.0095,
            "plate_height": 0.2, "bolts": bolts,
            "weld": {"type": "fillet", "throat": 0.005, "length": 0.2}}))
        .unwrap();
        Element {
            member_type: None,
            id: Id::new(),
            name: Some("CN1".into()),
            level: None,
            material: MaterialRef {
                family: MaterialFamily::Steel,
                grade: "A36".into(),
            },
            kind: ElementKind::Connection {
                template: "shear_tab".into(),
                members: vec![beam.id],
                params,
            },
            ext: Default::default(),
        }
    }

    /// RFC 0010 §10: slots running with the force need slip-critical bolts; threads excluded
    /// must end in the ply under the nut; a coped end is checked for buckling, flexure and
    /// block shear on what the cope leaves.
    #[test]
    fn connection_checks_of_holes_threads_and_copes() {
        let e = beam();
        let props = MemberProperties {
            section: crate::catalog::lookup("W250x25.3").unwrap(),
            e_modulus: 200e9,
            unit_weight: 77_000.0,
            thermal_expansion: 1.2e-5,
        };
        let r = MemberResult {
            element: e.id,
            combination: "ELU1".into(),
            limit_state: LimitState::Uls,
            n: 0.0,
            v_max: 60_000.0,
            m_max: 0.0,
            deflection: 0.0,
            length: 6.0,
            m_pos: 0.0,
            m_neg: 0.0,
            m_minor: 0.0,
            v_minor: 0.0,
            stations: vec![],
            strip: None,
        };
        let ctx = CheckContext {
            element: &e,
            props: &props,
            results: vec![&r],
            building: None,
            params: &design_codes::Params::DEFAULTS,
        };
        let bolts = |condition: &str, hole: serde_json::Value| {
            serde_json::json!({"bolt": {"standard": "ASTM A325", "diameter": 0.01905,
                "condition": condition}, "rows": 2, "cols": 1, "pitch": 0.075, "gauge": 0.0,
                "hole": hole})
        };
        let find = |out: &[CheckResult], k: &str| out.iter().find(|c| c.check == k).cloned();
        // a long slot up the plate (with the shear) in bearing fails; slip critical passes
        let slot = serde_json::json!({"type": "long_slot", "direction": "across"});
        let out = Nbr8800.check_connection(&ctx, &shear_tab(&e, bolts("N", slot.clone())));
        assert!(find(&out, "check.hole_type").unwrap().utilization > 1.0);
        let out = Nbr8800.check_connection(&ctx, &shear_tab(&e, bolts("SC", slot)));
        assert!(find(&out, "check.hole_type").unwrap().utilization < 1.0);
        // a short slot along the beam (across the force) is fine in bearing, but bears less
        // than a standard hole when it is long
        let std_out =
            Nbr8800.check_connection(&ctx, &shear_tab(&e, bolts("N", serde_json::Value::Null)));
        assert!(find(&std_out, "check.hole_type").is_none());
        let long = serde_json::json!({"type": "long_slot", "direction": "along"});
        let out = Nbr8800.check_connection(&ctx, &shear_tab(&e, bolts("N", long)));
        assert!(find(&out, "check.hole_type").is_none());
        let (a, b) = (
            find(&std_out, "check.bolt_bearing_plate").unwrap().capacity,
            find(&out, "check.bolt_bearing_plate").unwrap().capacity,
        );
        assert!(b < a, "{b} < {a}");
        // threads excluded: checked only for condition X
        assert!(find(&std_out, "check.bolt_threads_excluded").is_none());
        let x = Nbr8800.check_connection(&ctx, &shear_tab(&e, bolts("X", serde_json::Value::Null)));
        let t = find(&x, "check.bolt_threads_excluded").unwrap();
        assert!(t.capacity > 0.0 && t.demand >= 0.0);
        // a 35 × 90 mm top cope
        let cope = crate::cuts::CopeSize {
            depth: 0.035,
            length: 0.09,
        };
        let conn = shear_tab(&e, bolts("N", serde_json::Value::Null));
        let out = crate::connection_checks::coped_beam(
            crate::connection_checks::Family::Nbr8800,
            ID,
            &ctx,
            &conn,
            (Some(cope), None),
        );
        let fl = find(&out, "check.cope_flexure").unwrap();
        assert!((fl.demand - 60_000.0 * 0.09).abs() < 1e-6);
        let s = IShape::from(&props.section).unwrap();
        assert!(fl.capacity > 0.0 && fl.capacity < s.wx * 345e6 / 1.10);
        let bs = find(&out, "check.cope_block_shear").unwrap();
        assert!(bs.capacity > 0.0 && (bs.demand - 60_000.0).abs() < 1e-6);
        assert!(
            crate::connection_checks::coped_beam(
                crate::connection_checks::Family::Nbr8800,
                ID,
                &ctx,
                &conn,
                (None, None)
            )
            .is_empty()
        );
    }
}
