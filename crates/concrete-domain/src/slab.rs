//! Design of slabs analysed by the grillage (one result row per direction and combination, with
//! moments per metre of width): flexure of the bottom and top reinforcement in X and Y, checked
//! per metre with each code's section strength, and deflection relative to the supports. The
//! bars come from `concrete.slab_reinforcement`; without them each code's minimum is assumed.

use analysis_engine::{MemberResult, grillage::StripDir};
use core_bim::{Element, ElementKind, LimitState};
use design_codes::{CheckContext, CheckResult, CheckStep as S};
use i18n::Quantity;
use serde::{Deserialize, Serialize};

pub const EXT_KEY: &str = "concrete.slab_reinforcement";

/// A layer of bars: diameter and spacing (m).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BarLayer {
    pub diameter: f64,
    pub spacing: f64,
}

impl BarLayer {
    /// Area per metre of width (m²/m).
    pub fn area(&self) -> f64 {
        std::f64::consts::PI * self.diameter.powi(2) / 4.0 / self.spacing
    }
}

/// Slab reinforcement: the X bars run along X (they carry the X-strip moments) and sit in the
/// outer layer; the Y bars sit on top of them (bottom) or under them (top).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlabReinforcement {
    pub bottom_x: BarLayer,
    pub bottom_y: BarLayer,
    #[serde(default)]
    pub top_x: Option<BarLayer>,
    #[serde(default)]
    pub top_y: Option<BarLayer>,
    pub cover: f64,
}

pub fn get(e: &Element) -> Option<SlabReinforcement> {
    e.ext
        .get(EXT_KEY)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
}

/// What a design code supplies to check a slab.
pub struct Rules<'a> {
    pub code: &'a str,
    pub flexure_clause: &'a str,
    /// Minimum reinforcement per metre for thickness h and effective depth d, with its formula.
    pub as_min: &'a dyn Fn(f64, f64) -> (f64, &'static str),
    /// Moment strength per metre for effective depth d and area per metre, with its record.
    pub strength: &'a dyn Fn(f64, f64) -> (f64, Vec<S>),
    pub deflection_ratio: f64,
    pub deflection_clause: &'a str,
}

/// Assumed distance from the face to the centre of the outer bars without reinforcement data.
const DEFAULT_COVER: f64 = 0.025;
const DEFAULT_BAR: f64 = 0.008;

pub fn check(ctx: &CheckContext, rules: &Rules) -> Vec<CheckResult> {
    let ElementKind::Slab { thickness: h, .. } = ctx.element.kind else {
        return vec![];
    };
    let rebar = get(ctx.element);
    let mut out = vec![];
    let row = |dir: StripDir, ls: LimitState, f: &dyn Fn(&MemberResult) -> f64| {
        ctx.results
            .iter()
            .filter(|r| r.limit_state == ls && r.strip.map(|s| s.dir) == Some(dir))
            .max_by(|a, b| f(a).total_cmp(&f(b)))
            .copied()
    };
    for (dir, top, key) in [
        (StripDir::X, false, "check.slab_bottom_x"),
        (StripDir::Y, false, "check.slab_bottom_y"),
        (StripDir::X, true, "check.slab_top_x"),
        (StripDir::Y, true, "check.slab_top_y"),
    ] {
        let pick = |r: &MemberResult| if top { -r.m_neg } else { r.m_pos };
        let Some(r) = row(dir, LimitState::Uls, &pick) else {
            continue;
        };
        let m = pick(r);
        if m <= 0.0 {
            continue;
        }
        // effective depth: X bars in the outer layer, Y bars next to them
        let (layer, other, cover) = match &rebar {
            Some(rb) => {
                let (l, o) = match (dir, top) {
                    (StripDir::X, false) => (Some(rb.bottom_x), None),
                    (StripDir::Y, false) => (Some(rb.bottom_y), Some(rb.bottom_x)),
                    (StripDir::X, true) => (rb.top_x, None),
                    (StripDir::Y, true) => (rb.top_y, rb.top_x),
                };
                (l, o, rb.cover)
            }
            None => (None, None, DEFAULT_COVER),
        };
        let dia = layer.map_or(DEFAULT_BAR, |l| l.diameter);
        let inner = if dir == StripDir::Y {
            other.map_or(DEFAULT_BAR, |o| o.diameter)
        } else {
            0.0
        };
        let d = h - cover - inner - dia / 2.0;
        let (as_min, min_formula) = (rules.as_min)(h, d);
        let mut notes: Vec<&str> = vec!["note.slab_grillage"];
        let (as_, label, formula) = match layer {
            Some(l) => {
                if l.area() < as_min {
                    notes.push("note.below_minimum_steel");
                }
                (l.area(), "step.as_slab", "π·ϕ²/4 / s")
            }
            None => {
                notes.push(if rebar.is_some() {
                    "note.no_bars_at_face"
                } else {
                    "note.slab_as_min_assumed"
                });
                (
                    if rebar.is_some() { 0.0 } else { as_min },
                    "step.as_min",
                    min_formula,
                )
            }
        };
        let (m_rd, rec) = if as_ > 0.0 {
            (rules.strength)(d, as_)
        } else {
            (0.0, vec![])
        };
        let mut steps = vec![
            S::q(
                "m",
                "step.m_slab",
                "per metre of width",
                m,
                Quantity::Moment,
            ),
            S::q("h", "step.height", "", h, Quantity::SectionLength),
            S::q("d", "step.effective_depth", "", d, Quantity::SectionLength),
            S::q("As,min", "step.as_min", min_formula, as_min, Quantity::Area),
            S::q("As", label, formula, as_, Quantity::Area),
        ];
        steps.extend(rec);
        out.push(
            ctx.result(
                rules.code,
                rules.flexure_clause,
                key,
                &r.combination,
                Quantity::Moment,
                m,
                m_rd,
                &notes,
            )
            .with_steps(steps),
        );
    }
    // deflection relative to the supports, the worse direction
    let worst = [StripDir::X, StripDir::Y]
        .into_iter()
        .filter_map(|dir| {
            row(dir, LimitState::Sls, &|r: &MemberResult| {
                r.deflection / r.length.max(1e-9)
            })
        })
        .max_by(|a, b| (a.deflection / a.length).total_cmp(&(b.deflection / b.length)));
    if let Some(r) = worst {
        let lim = r.length / rules.deflection_ratio;
        out.push(
            ctx.result(
                rules.code,
                rules.deflection_clause,
                "check.deflection",
                &r.combination,
                Quantity::Deflection,
                r.deflection,
                lim,
                &["note.elastic_uncracked", "note.slab_grillage"],
            )
            .with_steps(vec![
                S::q("L", "step.span", "strip span", r.length, Quantity::Length),
                S::q(
                    "δ",
                    "step.deflection",
                    "relative to the strip ends",
                    r.deflection,
                    Quantity::Deflection,
                ),
                S::q(
                    "δlim",
                    "step.deflection_limit",
                    "",
                    lim,
                    Quantity::Deflection,
                ),
            ]),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_area_per_metre() {
        // ϕ10 every 150 mm: 78.54/0.15 = 523.6 mm²/m
        let l = BarLayer {
            diameter: 0.010,
            spacing: 0.15,
        };
        assert!((l.area() - 523.6e-6).abs() < 1e-8);
    }
}
