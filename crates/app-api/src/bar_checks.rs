//! The detailing checks of the bars as placed (RFC 0011 §10), in the four concrete codes:
//! clear spacing and fit across beams and columns, the largest spacing of slab, wall and column
//! bars, the spacing of column ties and the bars their corners protect, the smallest bar
//! diameters, and the anchorages and laps the bar generator could not make as the code asks.
//! Each is a `CheckResult` on the element, run with its other checks.

use analysis_engine::AnalysisResults;
use concrete_domain::bending::{self, BarCode};
use core_bim::{Element, ElementKind, MemberKind, Model, SectionRef};
use design_codes::{CheckResult, CheckStatus, CheckStep as S};
use i18n::Quantity;

struct Out<'a> {
    e: &'a Element,
    code: &'a str,
    list: Vec<CheckResult>,
}

impl Out<'_> {
    /// A geometric check: `demand` must not exceed `capacity`.
    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        clause: &str,
        check: &str,
        what: &str,
        demand: f64,
        capacity: f64,
        notes: &[&str],
        steps: Vec<S>,
    ) {
        let utilization = if capacity > 0.0 {
            demand.abs() / capacity
        } else {
            f64::INFINITY
        };
        self.list.push(CheckResult {
            element: self.e.id,
            element_label: self.e.label(),
            code: self.code.into(),
            clause: clause.into(),
            check: check.into(),
            combination: what.into(),
            quantity: Quantity::SectionLength,
            demand,
            capacity,
            utilization,
            status: if utilization <= 1.0 + 1e-9 {
                CheckStatus::Pass
            } else {
                CheckStatus::Fail
            },
            notes: notes.iter().map(|s| s.to_string()).collect(),
            steps,
        });
    }
}

fn len(sym: &str, label: &str, formula: &str, v: f64) -> S {
    S::q(sym, label, formula, v, Quantity::SectionLength)
}

/// The smallest tie diameter for column bars of diameter `d` (m), with its clause and formula.
pub(crate) fn min_tie(code: BarCode, d: f64) -> (f64, &'static str, &'static str) {
    match code {
        BarCode::Nbr6118 => ((0.005f64).max(d / 4.0), "18.4.3", "max(5 mm; ϕ/4)"),
        BarCode::Aci318 => (
            if d <= 0.0323 { 0.0095 } else { 0.0127 },
            "25.7.2.2",
            "No. 3 (No. 4 for bars over No. 10)",
        ),
        BarCode::Ec2 => ((0.006f64).max(d / 4.0), "9.5.3(1)", "max(6 mm; ϕ/4)"),
        BarCode::Is456 => ((0.006f64).max(d / 4.0), "26.5.3.2(c)", "max(6 mm; ϕ/4)"),
    }
}

/// The smallest clear spacing between parallel bars of diameter `d` side by side (m), with its
/// clause and formula.
pub(crate) fn min_clear(
    code: BarCode,
    d: f64,
    dmax: f64,
    column: bool,
) -> (f64, &'static str, &'static str) {
    match code {
        BarCode::Nbr6118 if column => (
            0.02f64.max(d).max(1.2 * dmax),
            "18.4.2.2",
            "max(20 mm; ϕ; 1.2·dmáx)",
        ),
        BarCode::Nbr6118 => (
            0.02f64.max(d).max(1.2 * dmax),
            "18.3.2.2",
            "max(20 mm; ϕ; 1.2·dmáx)",
        ),
        BarCode::Aci318 if column => (
            0.038f64.max(1.5 * d).max(4.0 / 3.0 * dmax),
            "25.2.3",
            "max(1.5 in; 1.5·db; 4/3·dagg)",
        ),
        BarCode::Aci318 => (
            0.025f64.max(d).max(4.0 / 3.0 * dmax),
            "25.2.1",
            "max(1 in; db; 4/3·dagg)",
        ),
        BarCode::Ec2 => (
            d.max(dmax + 0.005).max(0.02),
            "8.2",
            "max(ϕ; dg + 5 mm; 20 mm)",
        ),
        BarCode::Is456 => (d.max(dmax + 0.005), "26.3.2", "max(ϕ; dagg + 5 mm)"),
    }
}

/// `As,calc/As,ef` of the bars an issue anchors, from the forces of the element they carry
/// (RFC 0011 §10, `check.anchorage_force`): a beam's bottom bars at an end support anchor
/// `al·V/d` with `al = d` (NBR 6118 18.3.2.4: the force `V·al/d`), a column's starter bars the
/// compression its concrete does not take (`N − 0.85·fcd·Ac`). 1 without results.
fn force_ratio(
    model: &Model,
    e: &Element,
    results: Option<&AnalysisResults>,
    i: &crate::bars::Issue,
) -> (f64, Option<(f64, f64)>) {
    let (Some(results), Some(id)) = (results, i.force_from) else {
        return (1.0, None);
    };
    // the element being checked as given (auto design tries bars on a copy)
    let el = if id == e.id {
        e
    } else {
        let Some(el) = model.elements.get(&id) else {
            return (1.0, None);
        };
        el
    };
    let uls = || {
        results
            .for_element(id)
            .filter(|r| r.limit_state == core_bim::LimitState::Uls)
    };
    let fyd = concrete_domain::material::fyk_or(el, concrete_domain::material::FYK) / 1.15;
    let (calc, ef) = match i.role.as_str() {
        "bottom" => {
            let Some(r) = concrete_domain::reinforcement::get(el) else {
                return (1.0, None);
            };
            let v = uls().map(|r| r.v_max.abs()).fold(0.0, f64::max);
            (v / fyd, r.bottom.area())
        }
        "starters" => {
            let (Some(c), Some(SectionRef::Rectangular { b, h })) =
                (concrete_domain::reinforcement::column(el), el.section())
            else {
                return (1.0, None);
            };
            let fcd =
                concrete_domain::material::grade(&el.material.grade).map_or(0.0, |g| g.fck) / 1.4;
            let n = uls().map(|r| r.n.abs()).fold(0.0, f64::max);
            ((n - 0.85 * fcd * b * h).max(0.0) / fyd, c.bars.area())
        }
        _ => return (1.0, None),
    };
    if ef <= 0.0 {
        return (1.0, None);
    }
    ((calc / ef).min(1.0), Some((calc, ef)))
}

/// The checks of the bars of `e` under the concrete code `code_id`, the anchorages reduced by
/// the forces of `results` when given.
pub fn checks(
    model: &Model,
    code_id: &str,
    e: &Element,
    results: Option<&AnalysisResults>,
) -> Vec<CheckResult> {
    let Some(code) = bending::code_of(code_id) else {
        return vec![];
    };
    let mut out = Out {
        e,
        code: code_id,
        list: vec![],
    };
    let dmax = model.detailing.concrete.aggregate();
    match (&e.kind, e.member_kind()) {
        // slabs, and the one-way strips of stairs (RFC 0012) before the beams
        _ if concrete_domain::slab::is_slab_like(e) => {
            if let Some(r) = concrete_domain::slab::get(e) {
                let t = match (&e.kind, e.section()) {
                    (ElementKind::Slab { thickness, .. }, _) => *thickness,
                    (_, Some(SectionRef::Rectangular { h, .. })) => *h,
                    _ => 0.0,
                };
                let (max, clause, formula) = match code {
                    BarCode::Nbr6118 => ((2.0 * t).min(0.20), "20.1", "min(2·h; 20 cm)"),
                    BarCode::Aci318 => ((2.0 * t).min(0.45), "8.7.2.2", "min(2·h; 18 in)"),
                    BarCode::Ec2 => ((3.0 * t).min(0.40), "9.3.1.1(3)", "min(3·h; 400 mm)"),
                    BarCode::Is456 => ((3.0 * t).min(0.30), "26.3.3", "min(3·d; 300 mm)"),
                };
                for (what, l) in [
                    ("bottom X", Some(r.bottom_x)),
                    ("bottom Y", Some(r.bottom_y)),
                    ("top X", r.top_x),
                    ("top Y", r.top_y),
                ] {
                    let Some(l) = l.filter(|l| l.mesh.is_none()) else {
                        continue;
                    };
                    out.push(
                        clause,
                        "check.bar_max_spacing",
                        what,
                        l.spacing,
                        max,
                        &[],
                        vec![
                            len("s", "step.bar_spacing", "", l.spacing),
                            len("smax", "step.bar_spacing_max", formula, max),
                        ],
                    );
                }
            }
        }
        (
            ElementKind::Member {
                section: SectionRef::Rectangular { b, .. },
                ..
            },
            Some(MemberKind::Beam),
        ) => {
            if let Some(r) = concrete_domain::reinforcement::get(e) {
                let layers = [("bottom", Some(r.bottom)), ("top", r.top)];
                for (what, set) in layers {
                    let Some(set) = set else { continue };
                    beam_layer(&mut out, code, (*b, dmax), &r, what, set);
                }
            }
        }
        (
            ElementKind::Member {
                section: SectionRef::Rectangular { b, h },
                ..
            },
            Some(MemberKind::Column),
        ) => {
            if let Some(c) = concrete_domain::reinforcement::column(e) {
                column(&mut out, code, (*b, *h, dmax), &c);
            }
        }
        (
            ElementKind::Member {
                section: SectionRef::Rectangular { b, .. },
                ..
            },
            Some(MemberKind::Wall),
        ) => {
            if let Some(r) = concrete_domain::wall::reinforcement(e) {
                for (what, l) in [("vertical", r.vertical), ("horizontal", r.horizontal)] {
                    if l.mesh.is_some() {
                        continue;
                    }
                    let (max, clause, formula) = match code {
                        BarCode::Aci318 => ((3.0 * b).min(0.45), "11.7.2.1", "min(3·h; 18 in)"),
                        BarCode::Ec2 if what == "vertical" => {
                            ((3.0 * b).min(0.40), "9.6.2(3)", "min(3·h; 400 mm)")
                        }
                        BarCode::Ec2 => (0.40, "9.6.3(2)", "400 mm"),
                        BarCode::Is456 => ((3.0 * b).min(0.45), "32.5", "min(3·t; 450 mm)"),
                        BarCode::Nbr6118 => continue,
                    };
                    out.push(
                        clause,
                        "check.bar_max_spacing",
                        what,
                        l.spacing,
                        max,
                        &[],
                        vec![
                            len("s", "step.bar_spacing", "", l.spacing),
                            len("smax", "step.bar_spacing_max", formula, max),
                        ],
                    );
                }
            }
        }
        _ => {}
    }
    // what the bars could not do: anchorages short of the code's, laps of bars too thick
    let eb = crate::bars::element_bars(model, e);
    for i in &eb.issues {
        let what = if i.at.is_empty() {
            i.role.clone()
        } else {
            format!("{} {}", i.role, i.at)
        };
        match i.kind {
            "anchorage" => {
                let (ratio, areas) = force_ratio(model, e, results, i);
                let required = (i.required * ratio).max(i.minimum);
                let mut steps = vec![len("ϕ", "step.diameter", "", i.diameter)];
                if let Some((calc, ef)) = areas {
                    steps.push(S::q("As,calc", "step.as_calc", "", calc, Quantity::Area));
                    steps.push(S::q("As,ef", "step.as_ef", "", ef, Quantity::Area));
                }
                steps.push(len(
                    "lb,nec",
                    "step.anchorage_required",
                    "max(lb,nec·As,calc/As,ef; lb,min)",
                    required,
                ));
                steps.push(len("lb,disp", "step.anchorage_available", "", i.available));
                out.push(
                    i.clause,
                    "check.anchorage",
                    &what,
                    required,
                    i.available,
                    &["note.anchorage_room"],
                    steps,
                );
            }
            "lap_diameter" => out.push(
                i.clause,
                "check.lap_diameter",
                &what,
                i.required,
                i.available,
                &[],
                vec![
                    len("ϕ", "step.diameter", "", i.required),
                    len("ϕmax", "step.lap_diameter_max", "", i.available),
                ],
            ),
            _ => {}
        }
    }
    out.list
}

fn beam_layer(
    out: &mut Out,
    code: BarCode,
    (b, dmax): (f64, f64),
    r: &concrete_domain::reinforcement::BeamReinforcement,
    what: &str,
    set: concrete_domain::reinforcement::BarSet,
) {
    let (n, d, dt, c) = (set.count, set.diameter, r.stirrup_diameter, r.cover);
    let (smin, clause, formula) = min_clear(code, d, dmax, false);
    // one layer: the bars and the stirrup's legs across the width less the covers
    let need = 2.0 * dt + n as f64 * d + n.saturating_sub(1) as f64 * smin;
    let room = b - 2.0 * c;
    out.push(
        clause,
        "check.bars_fit",
        what,
        need,
        room,
        &["note.one_layer"],
        vec![
            len("smin", "step.bar_spacing_min", formula, smin),
            len(
                "bnec",
                "step.width_needed",
                "2·ϕt + n·ϕ + (n − 1)·smin",
                need,
            ),
            len("b − 2c", "step.width_available", "", room),
        ],
    );
    if n >= 2 {
        let s = (room - 2.0 * dt - n as f64 * d) / (n - 1) as f64;
        out.push(
            clause,
            "check.bar_clear_spacing",
            what,
            smin,
            s.max(0.0),
            &[],
            vec![
                len("smin", "step.bar_spacing_min", formula, smin),
                len(
                    "s",
                    "step.bar_spacing",
                    "(b − 2c − 2ϕt − n·ϕ)/(n − 1)",
                    s.max(0.0),
                ),
            ],
        );
    }
}

fn column(
    out: &mut Out,
    code: BarCode,
    (b, h, dmax): (f64, f64, f64),
    c: &concrete_domain::reinforcement::ColumnReinforcement,
) {
    let (d, dt) = (c.bars.diameter, c.tie_diameter);
    let inset = c.d_prime();
    // the bars stand in two rows along b, on the faces at ±h/2 (as the bar generator lays them)
    let n = c.bars.count.div_ceil(2).max(2);
    let pitch = (b - 2.0 * inset) / (n - 1) as f64;
    let (smin, clause, formula) = min_clear(code, d, dmax, true);
    out.push(
        clause,
        "check.bar_clear_spacing",
        "longitudinal",
        smin,
        (pitch - d).max(0.0),
        &[],
        vec![
            len("smin", "step.bar_spacing_min", formula, smin),
            len(
                "s",
                "step.bar_spacing",
                "(b − 2d′)/(n − 1) − ϕ",
                (pitch - d).max(0.0),
            ),
        ],
    );
    let widest = pitch.max(h - 2.0 * inset);
    let small = b.min(h);
    let max = match code {
        BarCode::Nbr6118 => Some(((2.0 * small).min(0.40), "18.4.2.2", "min(2·b; 400 mm)")),
        BarCode::Is456 => Some((0.30, "26.5.3.1", "300 mm")),
        _ => None,
    };
    if let Some((max, clause, formula)) = max {
        out.push(
            clause,
            "check.bar_max_spacing",
            "longitudinal",
            widest,
            max,
            &[],
            vec![
                len(
                    "s",
                    "step.bar_spacing",
                    "axis to axis, the wider face",
                    widest,
                ),
                len("smax", "step.bar_spacing_max", formula, max),
            ],
        );
    }
    let (tmax, clause, formula) = match code {
        BarCode::Nbr6118 => (
            0.20f64.min(small).min(12.0 * d),
            "18.4.3",
            "min(200 mm; b; 12·ϕ (CA-50))",
        ),
        BarCode::Aci318 => (
            (16.0 * d).min(48.0 * dt).min(small),
            "25.7.2.1",
            "min(16·db; 48·dt; b)",
        ),
        BarCode::Ec2 => (
            (20.0 * d).min(small).min(0.40),
            "9.5.3(3)",
            "min(20·ϕ; b; 400 mm)",
        ),
        BarCode::Is456 => (
            small.min(16.0 * d).min(0.30),
            "26.5.3.2(c)",
            "min(b; 16·ϕ; 300 mm)",
        ),
    };
    out.push(
        clause,
        "check.tie_spacing",
        "ties",
        c.tie_spacing,
        tmax,
        &[],
        vec![
            len("st", "step.tie_spacing", "", c.tie_spacing),
            len("st,max", "step.tie_spacing_max", formula, tmax),
        ],
    );
    // the farthest bar a corner holds: the bars beyond the code's distance get cross ties
    let (limit, clause) = crate::bars::tie_protection(code, dt);
    let half = (b / 2.0 - inset).max(0.0);
    let farthest = (0..n)
        .map(|i| -half + 2.0 * half * i as f64 / (n - 1) as f64)
        .map(|x| half - x.abs())
        .filter(|dist| *dist <= limit + 1e-9)
        .fold(0.0, f64::max);
    out.push(
        clause.rsplit(' ').next().unwrap_or(clause),
        "check.tie_corner",
        "ties",
        farthest,
        limit,
        &["note.cross_ties"],
        vec![
            len("a", "step.distance_from_corner", "", farthest),
            len("amax", "step.distance_from_corner_max", "", limit),
        ],
    );
    let (dmin, clause, formula) = match code {
        BarCode::Nbr6118 => (0.010, "18.4.2.1", "10 mm"),
        BarCode::Aci318 => (0.0, "", ""),
        BarCode::Ec2 => (0.008, "9.5.2(1)", "8 mm"),
        BarCode::Is456 => (0.012, "26.5.3.1", "12 mm"),
    };
    if dmin > 0.0 {
        out.push(
            clause,
            "check.min_bar_diameter",
            "longitudinal",
            dmin,
            d,
            &[],
            vec![
                len("ϕmin", "step.diameter_min", formula, dmin),
                len("ϕ", "step.diameter", "", d),
            ],
        );
    }
    let (tmin, clause, formula) = min_tie(code, d);
    out.push(
        clause,
        "check.min_bar_diameter",
        "ties",
        tmin,
        dt,
        &[],
        vec![
            len("ϕt,min", "step.diameter_min", formula, tmin),
            len("ϕt", "step.diameter", "", dt),
        ],
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, ExecContext, Session};

    fn session(cmds: serde_json::Value) -> Session {
        let mut s = Session::new_in("t", "pt-BR", "br-abnt");
        let cmds: Vec<Command> = serde_json::from_value(cmds).unwrap();
        s.execute(&cmds, &ExecContext::local_human(core_bim::Origin::Cli, "t"))
            .unwrap();
        s
    }

    fn of<'a>(rows: &'a [CheckResult], check: &str, what: &str) -> &'a CheckResult {
        rows.iter()
            .find(|r| r.check == check && r.combination == what)
            .unwrap_or_else(|| panic!("{check} {what}: {rows:?}"))
    }

    /// RFC 0011 §10: five ϕ20 do not fit in one layer of a 15 cm beam; three ϕ10 do, with
    /// their clear spacing.
    #[test]
    fn beam_bars_fit_and_keep_their_clear_spacing() {
        let s = session(serde_json::json!([
            {"op": "create_member", "kind": "beam", "start": [0, 0, 3], "end": [5, 0, 3],
             "material": "C30", "section": {"type": "rectangular", "b": 0.15, "h": 0.50},
             "name": "V1"},
            {"op": "set_extension", "element": "V1", "key": "concrete.reinforcement",
             "value": {"bottom": {"count": 5, "diameter": 0.020},
                       "top": {"count": 3, "diameter": 0.010},
                       "stirrup_diameter": 0.005, "stirrup_spacing": 0.15, "cover": 0.025}}
        ]));
        let m = s.model();
        let e = m.elements.values().find(|e| e.label() == "V1").unwrap();
        let rows = checks(m, "nbr6118", e, None);
        let fit = of(&rows, "check.bars_fit", "bottom");
        assert_eq!(fit.status, CheckStatus::Fail);
        // 2·5 + 5·20 + 4·max(20, 20, 1.2·19) mm = 201.2 mm in 100 mm
        assert!((fit.demand - (0.010 + 0.100 + 4.0 * 0.0228)).abs() < 1e-9);
        assert!((fit.capacity - 0.10).abs() < 1e-9);
        let top = of(&rows, "check.bar_clear_spacing", "top");
        assert_eq!(top.status, CheckStatus::Pass);
        // (150 − 50 − 10 − 30)/2 = 30 mm ≥ 22.8 mm
        assert!((top.capacity - 0.030).abs() < 1e-9, "{}", top.capacity);
    }

    /// RFC 0011 §10: a column's ties and bars against NBR 6118 18.4.
    #[test]
    fn column_ties_and_bars() {
        let s = session(serde_json::json!([
            {"op": "create_member", "kind": "column", "start": [0, 0, 0], "end": [0, 0, 3],
             "material": "C30", "section": {"type": "rectangular", "b": 0.60, "h": 0.20},
             "name": "P1"},
            {"op": "set_extension", "element": "P1", "key": "concrete.column_reinforcement",
             "value": {"bars": {"count": 4, "diameter": 0.010}, "tie_diameter": 0.005,
                       "tie_spacing": 0.15, "cover": 0.03}}
        ]));
        let m = s.model();
        let e = m.elements.values().find(|e| e.label() == "P1").unwrap();
        let rows = checks(m, "nbr6118", e, None);
        // 12·ϕ10 = 120 mm < 150 mm
        let t = of(&rows, "check.tie_spacing", "ties");
        assert_eq!(t.status, CheckStatus::Fail);
        assert!((t.capacity - 0.12).abs() < 1e-9);
        // two bars 51 cm apart on the long faces: more than 40 cm
        let s = of(&rows, "check.bar_max_spacing", "longitudinal");
        assert_eq!(s.status, CheckStatus::Fail);
        assert_eq!(
            of(&rows, "check.min_bar_diameter", "longitudinal").status,
            CheckStatus::Pass
        );
        assert_eq!(
            of(&rows, "check.min_bar_diameter", "ties").status,
            CheckStatus::Pass
        );
        assert_eq!(
            of(&rows, "check.tie_corner", "ties").status,
            CheckStatus::Pass
        );
        // ACI asks for No. 3 ties
        let aci = checks(m, "aci318", e, None);
        assert_eq!(
            of(&aci, "check.min_bar_diameter", "ties").status,
            CheckStatus::Fail
        );
    }

    /// RFC 0011 §10: a hooked bar that cannot develop its full strength in a 20 cm column
    /// still passes when it only has the support's force to anchor (`al·V/d`, NBR 6118
    /// 18.3.2.4), never below r + 5.5 ϕ and 60 mm.
    #[test]
    fn end_anchorage_takes_the_support_force() {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap();
        s.execute(&cmds, &ExecContext::local_human(core_bim::Origin::Cli, "t"))
            .unwrap();
        let b1 = s
            .model()
            .elements
            .values()
            .find(|e| e.label() == "B1")
            .unwrap()
            .clone();
        let issue = crate::bars::element_bars(s.model(), &b1)
            .issues
            .into_iter()
            .find(|i| i.kind == "anchorage")
            .expect("the bottom bars do not anchor at full stress in 20 cm");
        assert!(issue.required > issue.available);
        let checks = s.check("nbr6118").unwrap();
        let a: Vec<_> = checks
            .iter()
            .filter(|c| c.element == b1.id && c.check == "check.anchorage")
            .collect();
        assert_eq!(a.len(), 2);
        for c in a {
            assert!(c.demand < issue.required && c.demand >= issue.minimum - 1e-12);
            assert_eq!(c.status, CheckStatus::Pass, "{c:?}");
        }
    }
}
