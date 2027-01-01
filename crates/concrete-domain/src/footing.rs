//! Isolated footings under columns: soil bearing on the effective area (Meyerhof) under the
//! service combinations, flexure per metre in X and Y at the column faces and punching shear at
//! each code's control perimeter, with the soil reaction inside it deducted. Forces are the
//! reaction of the support under the column (the column whose lower end is at the footing's
//! position, with the braces that meet there), taken to the underside of the footing: the base
//! shear acts over its height and its weight joins the axial force. A footing pulled up by more
//! than its weight, whose resultant leaves its base or that slides fails a check of its own
//! (RFC 0022), with the safety factors of the building's criteria.
//! Design data in `concrete.footing`: allowable soil pressure, friction with the soil, bars per
//! direction and cover.

use analysis_engine::MemberResult;
use core_bim::{Element, ElementKind, LimitState};
use design_codes::{CheckContext, CheckResult, CheckStep as S};
use i18n::Quantity;
use serde::{Deserialize, Serialize};

use crate::slab::BarLayer;
use crate::strip_footing::service_state;
use crate::{aci318, ec2, is456, material};

pub const EXT_KEY: &str = "concrete.footing";
pub(crate) const CONCRETE_WEIGHT: f64 = 25e3;
const ECC_X: &str = "(M + V·H)/(N + γg·G) along X";
const ECC_Y: &str = "(M + V·H)/(N + γg·G) along Y";

pub(crate) fn default_cover() -> f64 {
    0.05
}

/// Footing design data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FootingDesign {
    /// Allowable soil pressure under service loads (Pa).
    pub soil_pressure: f64,
    #[serde(default)]
    pub bars_x: Option<BarLayer>,
    #[serde(default)]
    pub bars_y: Option<BarLayer>,
    #[serde(default = "default_cover")]
    pub cover: f64,
    /// Modulus of subgrade reaction ks (N/m³): the column above gets Winkler springs over the
    /// footing's area (RFC 0004).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subgrade_modulus: Option<f64>,
    /// Friction coefficient between the footing and the soil (tan δ, characteristic), for the
    /// sliding check (RFC 0022).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friction: Option<f64>,
    /// Reinforcing steel grade ("CA-50"); the workspace's when omitted (RFC 0011).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<String>,
}

pub fn design(e: &Element) -> Option<FootingDesign> {
    e.ext
        .get(EXT_KEY)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Nbr6118,
    Aci318,
    Ec2,
    Is456,
}

/// Plan dimensions of the column along X and Y and the eccentricities of its base forces:
/// the strong-axis moment acts along the section depth, which turns with the section rotation.
pub(crate) fn column_plan(col: &Element, depth: f64, width: f64) -> (f64, f64, f64, f64) {
    let (s, c) = col.rotation().to_radians().sin_cos();
    let (s, c) = (s.abs(), c.abs());
    (depth * s + width * c, depth * c + width * s, s, c)
}

/// Base forces of a column result: axial (compression +) and the two moments.
pub(crate) fn base(r: &MemberResult) -> (f64, f64, f64) {
    match r.stations.first() {
        Some(st) => (st.n, st.mz, st.my),
        None => (r.n, r.m_pos.abs().max(r.m_neg.abs()), r.m_minor),
    }
}

/// [`base`] at the underside of a foundation of height `h` below the column's base: the base
/// shear adds its moment over the height (the column's own diagrams, extrapolated).
pub(crate) fn base_under(r: &MemberResult, h: f64) -> (f64, f64, f64) {
    let (n, mz, my) = base(r);
    match r.stations.first() {
        Some(st) => (n, mz - st.vy * h, my + st.vz * h),
        None => (n, mz, my),
    }
}

/// Horizontal force at the base of a column or wall turned by `rotation` (degrees), along the
/// global X and Y (the solver's axes of a vertical member; none without stations).
pub(crate) fn base_shear(r: &MemberResult, rotation: f64) -> (f64, f64) {
    let (s, c) = rotation.to_radians().sin_cos();
    r.stations.first().map_or((0.0, 0.0), |st| {
        (-st.vy * s - st.vz * c, st.vy * c - st.vz * s)
    })
}

/// The factor of the foundation's weight at the ULS where it helps (holds down an uplift,
/// brings the resultant back to the centre).
pub(crate) fn gamma_g_favourable(f: Family) -> f64 {
    match f {
        Family::Nbr6118 | Family::Ec2 => 1.0,
        Family::Aci318 | Family::Is456 => 0.9,
    }
}

/// The safety factor of the foundations' stability under the characteristic combinations when
/// the building's criteria do not give one (RFC 0022).
pub const STABILITY_SAFETY: f64 = 1.5;

/// The building's safety factor picked by `f`, else [`STABILITY_SAFETY`].
fn safety(ctx: &CheckContext, f: impl Fn(&core_bim::DesignCriteria) -> Option<f64>) -> f64 {
    ctx.building
        .and_then(|b| f(&b.criteria))
        .unwrap_or(STABILITY_SAFETY)
}

/// The safety factor of a limit state: the ultimate combinations carry theirs in the actions.
fn safety_in(ls: LimitState, fs: f64) -> f64 {
    match ls {
        LimitState::Uls => 1.0,
        _ => fs,
    }
}

/// The forces that make a foundation slide in a combination.
pub(crate) struct Sliding<'a> {
    pub comb: &'a str,
    pub ls: LimitState,
    /// Horizontal force, axial force of the structure (compression positive) and the weight
    /// of the foundation counted with it.
    pub v: f64,
    pub n: f64,
    pub g: f64,
}

/// Sliding of a foundation on the soil: the horizontal force against the friction of what
/// presses on it. Combinations that lift the foundation are left to [`uplift`]. Reported as
/// not covered when no `friction` is given; None when nothing pushes.
pub(crate) fn sliding<'a>(
    code: &str,
    ctx: &CheckContext,
    loads: impl Iterator<Item = Sliding<'a>>,
    friction: Option<f64>,
    foundation: &Element,
) -> Option<CheckResult> {
    let fs = safety(ctx, |c| c.sliding_safety);
    let per_mu = |s: &Sliding| (s.n + s.g) / safety_in(s.ls, fs);
    let s = loads
        .filter(|s| s.v > 1.0 && s.n + s.g > 0.0)
        .max_by(|a, b| (a.v / per_mu(a)).total_cmp(&(b.v / per_mu(b))))?;
    let Some(mu) = friction else {
        return Some(
            ctx.not_covered(code, "note.sliding_no_friction")
                .on(foundation),
        );
    };
    Some(
        ctx.result(
            code,
            "equilibrium",
            "check.footing_sliding",
            s.comb,
            Quantity::Force,
            s.v,
            mu * per_mu(&s),
            &["note.footing_weight_only", "note.sliding_friction"],
        )
        .with_steps(vec![
            S::q("H", "step.base_shear", "√(Hx² + Hy²)", s.v, Quantity::Force),
            S::q("N", "step.n_sd", "compression +", s.n, Quantity::Force),
            S::q("γg·G", "step.footing_weight", "", s.g, Quantity::Force),
            S::number("μ", "step.friction", "", mu, 2),
            S::number(
                "FS",
                "step.safety_factor",
                "1 at the ULS",
                safety_in(s.ls, fs),
                2,
            ),
            S::q(
                "Rh",
                "step.sliding_rd",
                "μ·(N + γg·G)/FS",
                mu * per_mu(&s),
                Quantity::Force,
            ),
        ])
        .on(foundation),
    )
}

/// Uplift of a foundation of weight `weight`: the largest pull of the structure (`loads`:
/// combination, limit state and axial force, compression positive) against the weight, under
/// the `service` combinations and the ultimate ones. None when nothing pulls.
pub(crate) fn uplift<'a>(
    f: Family,
    code: &str,
    ctx: &CheckContext,
    loads: impl Iterator<Item = (&'a str, LimitState, f64)>,
    service: LimitState,
    weight: f64,
    foundation: &Element,
) -> Option<CheckResult> {
    let fs = safety(ctx, |c| c.uplift_safety);
    let gamma = |ls| match ls {
        LimitState::Uls => gamma_g_favourable(f),
        _ => 1.0,
    };
    let factor = |ls| gamma(ls) / safety_in(ls, fs);
    let (comb, ls, n) = loads
        .filter(|(_, ls, n)| (*ls == service || *ls == LimitState::Uls) && *n < -1e-6)
        .max_by(|a, b| (-a.2 / factor(a.1)).total_cmp(&(-b.2 / factor(b.1))))?;
    let k = factor(ls);
    Some(
        ctx.result(
            code,
            "equilibrium",
            "check.footing_uplift",
            comb,
            Quantity::Force,
            -n,
            k * weight,
            &["note.footing_weight_only"],
        )
        .with_steps(vec![
            S::q("N", "step.n_sd", "compression +", n, Quantity::Force),
            S::q(
                "G",
                "step.footing_weight",
                "γc·volume",
                weight,
                Quantity::Force,
            ),
            S::number("γg", "step.gamma_g_favourable", "", gamma(ls), 2),
            S::number(
                "FS",
                "step.safety_factor",
                "1 at the ULS",
                safety_in(ls, fs),
                2,
            ),
            S::q(
                "Rv",
                "step.holding_down",
                "γg·G/FS",
                k * weight,
                Quantity::Force,
            ),
        ])
        .on(foundation),
    )
}

/// The forces at the underside of a footing in a combination.
struct Under<'a> {
    r: &'a MemberResult,
    /// Column load and the weight counted with it.
    n: f64,
    g: f64,
    ex: f64,
    ey: f64,
    /// Effective area B′·L′; none when nothing presses on the soil or the resultant falls
    /// outside the base.
    area: Option<f64>,
}

impl Under<'_> {
    fn total(&self) -> f64 {
        self.n + self.g
    }
}

pub(crate) struct Punch {
    pub cx: f64,
    pub cy: f64,
    pub d: f64,
    pub rho: f64,
    /// Net ultimate pressure inside the perimeter (Pa) and column load (N).
    pub q: f64,
    pub n: f64,
    pub fck: f64,
}

/// Punching: (demand stress, capacity stress, clause, record).
pub(crate) fn punching(f: Family, p: &Punch) -> (f64, f64, &'static str, Vec<S>) {
    let fck_mpa = p.fck / 1e6;
    let (cx, cy, d) = (p.cx, p.cy, p.d);
    match f {
        Family::Aci318 | Family::Is456 => {
            // critical section at d/2 from the column faces
            let b0 = 2.0 * (cx + cy) + 4.0 * d;
            let v = (p.n - p.q * (cx + d) * (cy + d)).max(0.0);
            let vu = v / (b0 * d);
            let beta = cx.max(cy) / cx.min(cy).max(1e-9);
            if f == Family::Aci318 {
                let ls = (2.0 / (1.0 + 0.004 * d * 1e3)).sqrt().min(1.0);
                let sq = fck_mpa.sqrt();
                let vc = (0.33 * sq)
                    .min(0.17 * (1.0 + 2.0 / beta) * sq)
                    .min(0.083 * (2.0 + 40.0 * d / b0) * sq)
                    * ls
                    * 1e6;
                let cap = 0.75 * vc;
                (
                    vu,
                    cap,
                    "22.6.5.2",
                    vec![
                        S::q(
                            "b0",
                            "step.perimeter",
                            "2·(c1 + c2) + 4·d (d/2 from the faces)",
                            b0,
                            Quantity::SectionLength,
                        ),
                        S::q(
                            "Vu",
                            "step.v_punch",
                            "Nu − qu·(c1 + d)·(c2 + d)",
                            v,
                            Quantity::Force,
                        ),
                        S::q("vu", "step.v_stress", "Vu/(b0·d)", vu, Quantity::Stress),
                        S::number("λs", "step.size_factor", "√(2/(1 + 0.004·d)) ≤ 1", ls, 3),
                        S::q(
                            "φvc",
                            "step.v_stress_rd",
                            "0.75·min(0.33; 0.17(1 + 2/β); 0.083(2 + αs·d/b0))·λs·√f'c",
                            cap,
                            Quantity::Stress,
                        ),
                    ],
                )
            } else {
                let ks = (0.5 + cx.min(cy) / cx.max(cy)).min(1.0);
                let cap = ks * 0.25 * fck_mpa.sqrt() * 1e6;
                (
                    vu,
                    cap,
                    "31.6.3",
                    vec![
                        S::q(
                            "b0",
                            "step.perimeter",
                            "2·(a + b) + 4·d (d/2 from the faces)",
                            b0,
                            Quantity::SectionLength,
                        ),
                        S::q(
                            "Vu",
                            "step.v_punch",
                            "Pu − qu·(a + d)·(b + d)",
                            v,
                            Quantity::Force,
                        ),
                        S::q("τv", "step.v_stress", "Vu/(b0·d)", vu, Quantity::Stress),
                        S::number("ks", "step.ks", "0.5 + βc ≤ 1", ks, 3),
                        S::q(
                            "ks·τc",
                            "step.v_stress_rd",
                            "ks·0.25·√fck",
                            cap,
                            Quantity::Stress,
                        ),
                    ],
                )
            }
        }
        Family::Ec2 | Family::Nbr6118 => {
            // control perimeter at 2d (rounded corners)
            let u1 = 2.0 * (cx + cy) + 4.0 * std::f64::consts::PI * d;
            let inside = cx * cy + 4.0 * d * (cx + cy) + std::f64::consts::PI * (2.0 * d).powi(2);
            let v = (p.n - p.q * inside).max(0.0);
            let ved = v / (u1 * d);
            let rho = p.rho.min(0.02);
            if f == Family::Ec2 {
                let k = (1.0 + (200.0 / (d * 1e3)).sqrt()).min(2.0);
                let cap = (0.18 / 1.5 * k * (100.0 * rho * fck_mpa).powf(1.0 / 3.0))
                    .max(0.035 * k.powf(1.5) * fck_mpa.sqrt())
                    * 1e6;
                (
                    ved,
                    cap,
                    "6.4.4",
                    vec![
                        S::q(
                            "u1",
                            "step.perimeter",
                            "2·(c1 + c2) + 4π·d (2d from the faces)",
                            u1,
                            Quantity::SectionLength,
                        ),
                        S::q(
                            "VEd,red",
                            "step.v_punch",
                            "NEd − σ·A(u1)",
                            v,
                            Quantity::Force,
                        ),
                        S::q(
                            "vEd",
                            "step.v_stress",
                            "VEd,red/(u1·d)",
                            ved,
                            Quantity::Stress,
                        ),
                        S::number("k", "step.k_size", "1 + √(200/d) ≤ 2", k, 3),
                        S::number("ρl", "step.rho", "√(ρx·ρy) ≤ 0.02", rho, 4),
                        S::q(
                            "vRd,c",
                            "step.v_stress_rd",
                            "0.18/γc·k·(100ρl·fck)^⅓ ≥ vmin",
                            cap,
                            Quantity::Stress,
                        ),
                    ],
                )
            } else {
                let d_cm = d * 100.0;
                let cap = 0.13
                    * (1.0 + (20.0 / d_cm).sqrt())
                    * (100.0 * rho * fck_mpa).powf(1.0 / 3.0)
                    * 1e6;
                (
                    ved,
                    cap,
                    "19.5.3.2",
                    vec![
                        S::q(
                            "u",
                            "step.perimeter",
                            "2·(c1 + c2) + 4π·d (contour C′, 2d)",
                            u1,
                            Quantity::SectionLength,
                        ),
                        S::q(
                            "FSd,red",
                            "step.v_punch",
                            "FSd − σ·A(C′)",
                            v,
                            Quantity::Force,
                        ),
                        S::q(
                            "τSd",
                            "step.v_stress",
                            "FSd,red/(u·d)",
                            ved,
                            Quantity::Stress,
                        ),
                        S::number("ρ", "step.rho", "√(ρx·ρy) ≤ 0.02", rho, 4),
                        S::q(
                            "τRd1",
                            "step.v_stress_rd",
                            "0.13·(1 + √(20/d))·(100·ρ·fck)^⅓",
                            cap,
                            Quantity::Stress,
                        ),
                    ],
                )
            }
        }
    }
}

/// The bars' characteristic strength of an element under a code: its named grade (RFC 0011),
/// else the code's default bar.
pub(crate) fn fyk_of(f: Family, e: &Element) -> f64 {
    let default = match f {
        Family::Nbr6118 => material::FYK,
        Family::Aci318 => aci318::FY,
        Family::Ec2 => ec2::FYK,
        Family::Is456 => is456::FY,
    };
    material::fyk_or(e, default)
}

/// Moment strength per metre and the minimum steel of each code, for bars of strength `fyk`.
pub(crate) fn strength(f: Family, d: f64, as_: f64, fck: f64, fyk: f64) -> (f64, Vec<S>) {
    match f {
        Family::Aci318 => aci318::flexure(1.0, d, as_, fck, fyk),
        Family::Is456 => is456::flexure(1.0, d, as_, fck, fyk),
        Family::Ec2 => {
            let (m, xd, mut st) = ec2::bending(1.0, d, as_, fck, fyk / 1.15);
            let used = if xd <= 0.45 { m } else { 0.0 };
            st.push(S::q(
                "MRd",
                "step.mrd",
                "0 when x/d > 0.45",
                used,
                Quantity::Moment,
            ));
            (used, st)
        }
        Family::Nbr6118 => {
            let (fcd, fyd) = (fck / material::GAMMA_C, fyk / material::GAMMA_S);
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
                    S::q(
                        "MRd",
                        "step.mrd",
                        "As·fyd·(d − 0.4·x), 0 when x/d > 0.45",
                        used,
                        Quantity::Moment,
                    ),
                ],
            )
        }
    }
}

pub(crate) fn as_min(f: Family, h: f64, d: f64, fck: f64, fyk: f64) -> (f64, &'static str) {
    match f {
        Family::Nbr6118 => (0.0015 * h, "ρmin·b·h (Table 17.3)"),
        Family::Aci318 => (0.0018 * h, "0.0018·b·h (13.3.3.3 / 7.6.1.1)"),
        Family::Ec2 => {
            let fctm = 0.30 * (fck / 1e6).powf(2.0 / 3.0) * 1e6;
            (
                (0.26 * fctm / fyk).max(0.0013) * d,
                "max(0.26·fctm/fyk; 0.0013)·b·d",
            )
        }
        Family::Is456 => (0.0012 * h, "0.12 %·b·D (34.5)"),
    }
}

pub fn check(f: Family, code: &str, ctx: &CheckContext, footing: &Element) -> Vec<CheckResult> {
    let ElementKind::Footing { b, l, h, .. } = footing.kind else {
        return vec![];
    };
    let Some(c) = material::grade(&footing.material.grade) else {
        return vec![];
    };
    let Some(des) = design(footing) else {
        return vec![];
    };
    let fck = c.fck;
    let (cx, cy, s, co) = column_plan(
        ctx.element,
        ctx.props.section.depth,
        ctx.props.section.width,
    );
    let weight = CONCRETE_WEIGHT * b * l * h;
    let mut out = vec![];
    // characteristic (rare) service combinations; the serviceability ones when there are none
    let service = service_state(std::iter::once(ctx));
    let under = |r: &'_ MemberResult, g: f64| -> (f64, f64, Option<f64>) {
        let (n, mz, my) = base_under(r, h);
        let nt = n + g;
        if nt <= 0.0 {
            return (0.0, 0.0, None);
        }
        let ex = (mz / nt * s).abs() + (my / nt * co).abs();
        let ey = (mz / nt * co).abs() + (my / nt * s).abs();
        let inside = 2.0 * ex <= b && 2.0 * ey <= l;
        let area = (b - 2.0 * ex).max(1e-6) * (l - 2.0 * ey).max(1e-6);
        (ex, ey, inside.then_some(area))
    };
    let of = |ls: LimitState, g: f64| -> Vec<Under> {
        ctx.results
            .iter()
            .copied()
            .filter(|r| r.limit_state == ls)
            .map(|r| {
                let (ex, ey, area) = under(r, g);
                Under {
                    r,
                    n: base(r).0,
                    g,
                    ex,
                    ey,
                    area,
                }
            })
            .collect()
    };
    let in_service = of(service, weight);
    // the footing's weight spreads the load at the ULS too: taken where it helps, which gives
    // the larger net pressure
    let ultimate = of(LimitState::Uls, gamma_g_favourable(f) * weight);
    // with springs from the subgrade modulus (RFC 0004), a footing that lifts off under some
    // service combination is stiffer in the analysis than in reality
    let lifts_off = des.subgrade_modulus.is_some()
        && in_service
            .iter()
            .any(|u| u.total() <= 0.0 || u.ex > b / 6.0 || u.ey > l / 6.0);

    // ---- equilibrium: uplift, and a resultant outside the base
    out.extend(uplift(
        f,
        code,
        ctx,
        ctx.results
            .iter()
            .map(|r| (r.combination.as_str(), r.limit_state, base(r).0)),
        service,
        weight,
        footing,
    ));
    // the stabilizing moment over the overturning one about an edge is (B/2)/e
    let fs = safety(ctx, |c| c.overturning_safety);
    let reach = |u: &Under| (2.0 * u.ex / b).max(2.0 * u.ey / l) * safety_in(u.r.limit_state, fs);
    if let Some(u) = in_service
        .iter()
        .chain(&ultimate)
        .filter(|u| u.total() > 0.0 && reach(u) > 1e-6)
        .max_by(|a, b| reach(a).total_cmp(&reach(b)))
    {
        let k = safety_in(u.r.limit_state, fs);
        let (e, half) = if u.ex / b >= u.ey / l {
            (u.ex, b / 2.0)
        } else {
            (u.ey, l / 2.0)
        };
        let mut notes = vec!["note.footing_weight_only"];
        if lifts_off {
            notes.push("note.springs_lift_off");
        }
        out.push(
            ctx.result(
                code,
                "equilibrium",
                "check.footing_overturning",
                &u.r.combination,
                Quantity::SectionLength,
                e,
                half / k,
                &notes,
            )
            .with_steps(vec![
                S::q("N", "step.n_sd", "", u.n, Quantity::Force),
                S::q("γg·G", "step.footing_weight", "", u.g, Quantity::Force),
                S::q(
                    "ex",
                    "step.eccentricity",
                    ECC_X,
                    u.ex,
                    Quantity::SectionLength,
                ),
                S::q(
                    "ey",
                    "step.eccentricity",
                    ECC_Y,
                    u.ey,
                    Quantity::SectionLength,
                ),
                S::number("FS", "step.safety_factor", "1 at the ULS", k, 2),
                S::q(
                    "e,lim",
                    "step.eccentricity_limit",
                    "B/(2·FS) or L/(2·FS)",
                    half / k,
                    Quantity::SectionLength,
                ),
            ])
            .on(footing),
        );
    }
    out.extend(sliding(
        code,
        ctx,
        in_service.iter().chain(&ultimate).map(|u| {
            let (x, y) = base_shear(u.r, 0.0);
            Sliding {
                comb: &u.r.combination,
                ls: u.r.limit_state,
                v: x.hypot(y),
                n: u.n,
                g: u.g,
            }
        }),
        des.friction,
        footing,
    ));

    // ---- soil: service combinations, effective area
    if let Some((u, area, sigma)) = in_service
        .iter()
        .filter_map(|u| u.area.map(|a| (u, a, u.total() / a)))
        .max_by(|a, b| a.2.total_cmp(&b.2))
    {
        let mut notes = vec!["note.soil_meyerhof"];
        if lifts_off {
            notes.push("note.springs_lift_off");
        }
        out.push(
            ctx.result(
                code,
                "Meyerhof (effective area)",
                "check.soil_bearing",
                &u.r.combination,
                Quantity::Stress,
                sigma,
                des.soil_pressure,
                &notes,
            )
            .with_steps(vec![
                S::q("N", "step.n_sd", "service", u.n, Quantity::Force),
                S::q(
                    "G",
                    "step.footing_weight",
                    "γc·B·L·H",
                    weight,
                    Quantity::Force,
                ),
                S::q(
                    "ex",
                    "step.eccentricity",
                    ECC_X,
                    u.ex,
                    Quantity::SectionLength,
                ),
                S::q(
                    "ey",
                    "step.eccentricity",
                    ECC_Y,
                    u.ey,
                    Quantity::SectionLength,
                ),
                S::q(
                    "B′·L′",
                    "step.area",
                    "(B − 2ex)·(L − 2ey)",
                    area,
                    Quantity::Area,
                ),
                S::q(
                    "σ",
                    "step.pressure",
                    "(N + G)/(B′·L′)",
                    sigma,
                    Quantity::Stress,
                ),
                S::q(
                    "σadm",
                    "step.soil_allowable",
                    "concrete.footing.soil_pressure",
                    des.soil_pressure,
                    Quantity::Stress,
                ),
            ])
            .on(footing),
        );
    }

    // ---- ULS: net pressure (the footing's own weight does not bend it)
    let net: Vec<(&Under, f64)> = ultimate
        .iter()
        .filter_map(|u| u.area.map(|a| (u, u.total() / a - u.g / (b * l))))
        .filter(|(_, q)| *q > 0.0)
        .collect();
    let Some(&(u, q)) = net.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else {
        return out;
    };
    let r = u.r;
    let dia_x = des.bars_x.map_or(0.0125, |l| l.diameter);
    let dia_y = des.bars_y.map_or(0.0125, |l| l.diameter);
    let dx = h - des.cover - dia_x / 2.0;
    let dy = h - des.cover - dia_x - dia_y / 2.0;
    let mut rho = vec![];
    for (key, along, col, d, layer) in [
        ("check.footing_flexure_x", b, cx, dx, des.bars_x),
        ("check.footing_flexure_y", l, cy, dy, des.bars_y),
    ] {
        let a = ((along - col) / 2.0).max(0.0);
        let m = q * a * a / 2.0;
        let fyk = fyk_of(f, footing);
        let (amin, fmin) = as_min(f, h, d, fck, fyk);
        let (as_, notes): (f64, Vec<&str>) = match layer {
            Some(l) if l.area() < amin => (l.area(), vec!["note.below_minimum_steel"]),
            Some(l) => (l.area(), vec![]),
            None => (amin, vec!["note.slab_as_min_assumed"]),
        };
        rho.push(as_ / d);
        let (m_rd, rec) = strength(f, d, as_, fck, fyk);
        let mut steps = vec![
            S::q(
                "ex",
                "step.eccentricity",
                ECC_X,
                u.ex,
                Quantity::SectionLength,
            ),
            S::q(
                "ey",
                "step.eccentricity",
                ECC_Y,
                u.ey,
                Quantity::SectionLength,
            ),
            S::q(
                "qu",
                "step.pressure",
                "(Nu + γg·G)/(B′·L′) − γg·G/(B·L)",
                q,
                Quantity::Stress,
            ),
            S::q(
                "a",
                "step.projection",
                "(B − c)/2 from the column face",
                a,
                Quantity::SectionLength,
            ),
            S::q("m", "step.m_slab", "qu·a²/2 per metre", m, Quantity::Moment),
            S::q("d", "step.effective_depth", "", d, Quantity::SectionLength),
            S::q("As,min", "step.as_min", fmin, amin, Quantity::Area),
            S::q("As", "step.as_slab", "per metre", as_, Quantity::Area),
        ];
        steps.extend(rec);
        out.push(
            ctx.result(
                code,
                "flexure at the column face",
                key,
                &r.combination,
                Quantity::Moment,
                m,
                m_rd,
                &notes,
            )
            .with_steps(steps)
            .on(footing),
        );
    }
    let d = (dx + dy) / 2.0;
    let Some((u, (demand, cap, clause, mut steps))) = net
        .iter()
        .filter(|(u, _)| u.n > 0.0)
        .map(|&(u, q)| {
            let p = Punch {
                cx,
                cy,
                d,
                rho: (rho[0] * rho[1]).sqrt(),
                q,
                n: u.n,
                fck,
            };
            (u, punching(f, &p))
        })
        .max_by(|a, b| a.1.0.total_cmp(&b.1.0))
    else {
        return out;
    };
    steps.insert(0, S::q("N", "step.n_sd", "", u.n, Quantity::Force));
    steps.insert(
        1,
        S::q(
            "d",
            "step.effective_depth",
            "(dx + dy)/2",
            d,
            Quantity::SectionLength,
        ),
    );
    out.push(
        ctx.result(
            code,
            clause,
            "check.punching",
            &u.r.combination,
            Quantity::Stress,
            demand,
            cap,
            &["note.punching_centric"],
        )
        .with_steps(steps)
        .on(footing),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ACI punching of a 400 × 400 column on a footing with d = 450 mm, f'c = 28 MPa:
    /// b0 = 4·(0.4 + 0.45) = 3.4 m; vc = 0.33·√28 governs (β = 1); λs = √(2/2.8) = 0.845.
    #[test]
    fn aci_punching_by_hand() {
        let p = Punch {
            cx: 0.4,
            cy: 0.4,
            d: 0.45,
            rho: 0.003,
            q: 200e3,
            n: 1500e3,
            fck: 28e6,
        };
        let (vu, cap, _, _) = punching(Family::Aci318, &p);
        let v = 1500e3 - 200e3 * 0.85 * 0.85;
        assert!((vu - v / (3.4 * 0.45)).abs() < 1e-6);
        let ls = (2.0f64 / 2.8).sqrt();
        assert!(
            (cap - 0.75 * 0.33 * 28f64.sqrt() * ls * 1e6).abs() < 1.0,
            "{cap}"
        );
    }
}
