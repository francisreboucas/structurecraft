//! Automatic reinforcement design: for every concrete beam, column, slab and footing, bar
//! arrangements are tried from the lightest up, each verified with the workspace's design code
//! itself (the same checks the user sees), until every check the bars influence passes. Beams get
//! bottom and top bars and stirrups, columns longitudinal bars and ties, slabs four layers and
//! footings two. The result is a list of `set_extension` commands, applied as one transaction or
//! offered as a proposal; what cannot be made to pass is reported.

use concrete_domain::reinforcement::{BarSet, BeamReinforcement, ColumnReinforcement};
use concrete_domain::slab::{BarLayer, SlabReinforcement};
use core_bim::{Element, ElementKind, MaterialFamily, MemberKind, SectionRef};
use design_codes::CheckResult;
use serde::Serialize;

use crate::command::Command;
use crate::error::ApiError;
use crate::session::{Session, element_checks};

/// Longitudinal bar diameters (m).
const BARS: [f64; 6] = [0.010, 0.0125, 0.016, 0.020, 0.025, 0.032];
/// Stirrup and tie diameters (m).
const STIRRUPS: [f64; 4] = [0.005, 0.0063, 0.008, 0.010];
/// Stirrup spacings (m), widest first.
const SPACINGS: [f64; 7] = [0.30, 0.25, 0.20, 0.175, 0.15, 0.125, 0.10];
/// Slab and footing bar diameters and spacings (m).
const MESH_BARS: [f64; 6] = [0.0063, 0.008, 0.010, 0.0125, 0.016, 0.020];
const MESH_SPACINGS: [f64; 6] = [0.25, 0.20, 0.175, 0.15, 0.125, 0.10];
/// Checks the bars do not change (elastic deflection, soil pressure, stability).
const IGNORED: [&str; 5] = [
    "check.deflection",
    "check.soil_bearing",
    "check.footing_uplift",
    "check.footing_overturning",
    "check.footing_sliding",
];

#[derive(Debug, Clone, Default, Serialize)]
pub struct Detailing {
    pub commands: Vec<Command>,
    /// One line per designed element: "B1: 3 ϕ16 bottom, 2 ϕ12.5 top, ϕ6.3 c/15".
    pub designed: Vec<String>,
    /// Elements no arrangement could make pass.
    pub unresolved: Vec<String>,
}

fn passes(checks: &[CheckResult]) -> bool {
    checks
        .iter()
        .filter(|c| !IGNORED.contains(&c.check.as_str()))
        .all(|c| c.utilization <= 1.0)
}

/// Every mesh of bars from `smallest` up, lightest (area per metre) first.
fn meshes(smallest: f64) -> Vec<BarLayer> {
    let mut mesh: Vec<BarLayer> = MESH_BARS
        .iter()
        .filter(|d| **d >= smallest - 1e-9)
        .flat_map(|d| MESH_SPACINGS.iter().map(move |s| BarLayer::bars(*d, *s)))
        .collect();
    mesh.sort_by(|a, b| a.area().total_cmp(&b.area()));
    mesh
}

/// The welded mesh series a slab is designed with (RFC 0011 §7): the series of the mesh it
/// already has, else the series of the workspace's region when the project's `mesh_for_slabs`
/// is on; none for loose bars.
fn mesh_series_for(
    model: &core_bim::Model,
    e: &Element,
) -> Option<&'static concrete_domain::mesh::MeshSeries> {
    if let Some(m) = concrete_domain::slab::get(e).and_then(|r| r.bottom_x.mesh) {
        return Some(m.series());
    }
    if !model.detailing.concrete.mesh_for_slabs() {
        return None;
    }
    let ws = crate::workspace::of(model);
    let region = concrete_domain::rebar::series()
        .iter()
        .rev()
        .find(|s| s.grade(ws.rebar_grade).is_some())
        .map(|s| s.region.as_str())?;
    concrete_domain::mesh::series_of_region(region)
}

/// A slab's lightest meshes of `series` that pass its checks: one at the bottom, and one at the
/// top where the slab needs it.
fn slab_mesh(
    out: &mut Detailing,
    e: &Element,
    series: &'static concrete_domain::mesh::MeshSeries,
    cover: f64,
    check: &dyn Fn(&Element) -> Vec<CheckResult>,
) {
    let key = concrete_domain::slab::EXT_KEY;
    let mut cands: Vec<BarLayer> = series
        .meshes
        .iter()
        .map(|m| BarLayer::of_mesh(concrete_domain::slab::MeshName::in_series(series, m)))
        .collect();
    cands.sort_by(|a, b| {
        let mass = |l: &BarLayer| l.mesh.map_or(0.0, |m| m.mesh().mass_per_m2());
        mass(a).total_cmp(&mass(b))
    });
    let Some(big) = cands.last().copied() else {
        return;
    };
    let mut r = SlabReinforcement {
        bottom_x: big,
        bottom_y: big,
        top_x: Some(big),
        top_y: Some(big),
        cover,
        grade: kept(e, key, "grade"),
        top_bars: e
            .ext
            .get(key)
            .and_then(|v| v.get("top_bars"))
            .and_then(|v| serde_json::from_value(v.clone()).ok()),
    };
    let try_r =
        |r: &SlabReinforcement| check(&with_ext(e, key, serde_json::to_value(r).expect("json")));
    let (b, ok1) = first_passing(&cands, |l| {
        try_r(&SlabReinforcement {
            bottom_x: *l,
            bottom_y: *l,
            ..r.clone()
        })
    });
    r.bottom_x = b;
    r.bottom_y = b;
    let tops: Vec<Option<BarLayer>> = std::iter::once(None)
        .chain(cands.iter().copied().map(Some))
        .collect();
    let (t, ok2) = first_passing(&tops, |l| {
        try_r(&SlabReinforcement {
            top_x: *l,
            top_y: *l,
            ..r.clone()
        })
    });
    r.top_x = t;
    r.top_y = t;
    let name = |l: Option<BarLayer>| l.and_then(|l| l.mesh).map_or("—", |m| m.name());
    let line = format!(
        "{}: bottom mesh {}, top mesh {}",
        e.label(),
        name(Some(b)),
        name(t)
    );
    let whole = passes(&check(&with_ext(
        e,
        key,
        serde_json::to_value(&r).expect("json"),
    )));
    if ok1 && ok2 && whole {
        out.designed.push(line);
    } else {
        out.unresolved.push(line);
    }
    out.commands.push(Command::SetExtension {
        element: e.id.to_string(),
        key: key.into(),
        value: serde_json::to_value(&r).expect("json"),
    });
}

/// A grade the element's reinforcement already names (`field` of extension `key`), kept when
/// its bars are designed again (RFC 0011).
fn kept(e: &Element, key: &str, field: &str) -> Option<String> {
    e.ext
        .get(key)
        .and_then(|v| v.get(field))
        .and_then(|g| g.as_str())
        .map(str::to_string)
}

fn with_ext(e: &Element, key: &str, value: serde_json::Value) -> Element {
    let mut c = e.clone();
    c.ext.insert(key.to_string(), value);
    c
}

fn mm(d: f64) -> String {
    let v = d * 1000.0;
    if (v - v.round()).abs() < 1e-6 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}

/// The first candidate (in the given order) whose checks pass, judging only the checks this
/// component influences: those whose demand or capacity change across its candidates (so other,
/// not yet designed components do not interfere). Else the last candidate.
fn first_passing<T: Clone>(cands: &[T], checks_at: impl Fn(&T) -> Vec<CheckResult>) -> (T, bool) {
    // compare the lightest with samples across the range: the heaviest alone may be
    // over-reinforced and credited nothing, like no bars at all
    let lo = checks_at(&cands[0]);
    let n = cands.len();
    let differs = |a: f64, b: f64| (a - b).abs() > 1e-9 * a.abs().max(b.abs()).max(1.0);
    // results matched by check and case: some appear for some candidates only (an
    // anchorage that does not fit)
    let key = |r: &CheckResult| (r.check.clone(), r.combination.clone());
    let lo: std::collections::BTreeMap<(String, String), (f64, f64)> = lo
        .iter()
        .map(|r| (key(r), (r.demand, r.capacity)))
        .collect();
    let mut relevant: std::collections::BTreeSet<String> = Default::default();
    for k in [n / 4, n / 2, 3 * n / 4, n - 1] {
        let other = checks_at(&cands[k]);
        for b in &other {
            match lo.get(&key(b)) {
                Some((d, c)) if !differs(*c, b.capacity) && !differs(*d, b.demand) => {}
                _ => {
                    relevant.insert(b.check.clone());
                }
            }
        }
        for (check, case) in lo.keys() {
            if !other
                .iter()
                .any(|b| b.check == *check && b.combination == *case)
            {
                relevant.insert(check.clone());
            }
        }
    }
    for c in cands {
        let ok = checks_at(c)
            .iter()
            .filter(|r| relevant.contains(&r.check) && !IGNORED.contains(&r.check.as_str()))
            .all(|r| r.utilization <= 1.0);
        if ok {
            return (c.clone(), true);
        }
    }
    (cands.last().expect("candidates").clone(), false)
}

pub fn design(session: &mut Session, code: &str) -> Result<Detailing, ApiError> {
    let (code, model, results, tol) = session.check_parts(code)?;
    if code.family() != MaterialFamily::Concrete {
        return Err(ApiError::Other(format!(
            "{} is not a concrete code",
            code.id()
        )));
    }
    let check = |e: &Element| element_checks(code, model, results, &tol, e);
    let mut out = Detailing::default();
    let set = |out: &mut Detailing, e: &Element, key: &str, value: serde_json::Value| {
        out.commands.push(Command::SetExtension {
            element: e.id.to_string(),
            key: key.into(),
            value,
        });
    };
    for e in model
        .elements
        .values()
        .filter(|e| e.material.family == MaterialFamily::Concrete)
    {
        match (&e.kind, e.member_kind()) {
            // slabs, and the one-way strips of stairs (RFC 0012) before the beams
            _ if concrete_domain::slab::is_slab_like(e) => {
                let key = concrete_domain::slab::EXT_KEY;
                let cover = concrete_domain::slab::get(e).map_or(0.025, |r| r.cover);
                if let Some(series) = mesh_series_for(model, e) {
                    slab_mesh(&mut out, e, series, cover, &check);
                    continue;
                }
                let mut mesh: Vec<BarLayer> = MESH_BARS
                    .iter()
                    .flat_map(|d| MESH_SPACINGS.iter().map(move |s| BarLayer::bars(*d, *s)))
                    .collect();
                mesh.sort_by(|a, b| a.area().total_cmp(&b.area()));
                let big = *mesh.last().expect("mesh");
                let mut r = SlabReinforcement {
                    bottom_x: big,
                    bottom_y: big,
                    top_x: Some(big),
                    top_y: Some(big),
                    cover,
                    grade: kept(e, key, "grade"),
                    top_bars: e
                        .ext
                        .get(key)
                        .and_then(|v| v.get("top_bars"))
                        .and_then(|v| serde_json::from_value(v.clone()).ok()),
                };
                let try_r = |r: &SlabReinforcement| {
                    check(&with_ext(e, key, serde_json::to_value(r).expect("json")))
                };
                let (bx, ok1) = first_passing(&mesh, |l| {
                    try_r(&SlabReinforcement {
                        bottom_x: *l,
                        ..r.clone()
                    })
                });
                r.bottom_x = bx;
                let (by, ok2) = first_passing(&mesh, |l| {
                    try_r(&SlabReinforcement {
                        bottom_y: *l,
                        ..r.clone()
                    })
                });
                r.bottom_y = by;
                let tops: Vec<Option<BarLayer>> = std::iter::once(None)
                    .chain(mesh.iter().copied().map(Some))
                    .collect();
                let (tx, ok3) = first_passing(&tops, |l| {
                    try_r(&SlabReinforcement {
                        top_x: *l,
                        ..r.clone()
                    })
                });
                r.top_x = tx;
                let (ty, ok4) = first_passing(&tops, |l| {
                    try_r(&SlabReinforcement {
                        top_y: *l,
                        ..r.clone()
                    })
                });
                r.top_y = ty;
                let layer = |l: Option<BarLayer>| {
                    l.map_or("—".to_string(), |l| {
                        format!("ϕ{} @ {:.0}", mm(l.diameter), l.spacing * 1000.0)
                    })
                };
                let line = format!(
                    "{}: bottom X {}, bottom Y {}, top X {}, top Y {}",
                    e.label(),
                    layer(Some(r.bottom_x)),
                    layer(Some(r.bottom_y)),
                    layer(r.top_x),
                    layer(r.top_y)
                );
                let whole = passes(&check(&with_ext(
                    e,
                    key,
                    serde_json::to_value(&r).expect("json"),
                )));
                if ok1 && ok2 && ok3 && ok4 && whole {
                    out.designed.push(line);
                } else {
                    out.unresolved.push(line);
                }
                set(&mut out, e, key, serde_json::to_value(&r).expect("json"));
            }
            (
                ElementKind::Member {
                    section: SectionRef::Rectangular { b, .. },
                    ..
                },
                Some(MemberKind::Beam),
            ) => {
                let key = concrete_domain::reinforcement::EXT_KEY;
                let cover = concrete_domain::reinforcement::get(e).map_or(0.03, |r| r.cover);
                // bar sets that fit the width with the code's usual clear spacing
                let mut sets: Vec<BarSet> = vec![];
                let code_bars = concrete_domain::bending::code_of(code.id());
                for d in BARS {
                    // the code's clear spacing (RFC 0011 §10), else max(20 mm; ϕ)
                    let smin = code_bars.map_or(d.max(0.02), |c| {
                        crate::bar_checks::min_clear(
                            c,
                            d,
                            model.detailing.concrete.aggregate(),
                            false,
                        )
                        .0
                    });
                    for n in 2..=8u32 {
                        let clear = (b - 2.0 * (cover + 0.008) - n as f64 * d) / (n as f64 - 1.0);
                        if clear >= smin {
                            sets.push(BarSet {
                                count: n,
                                diameter: d,
                            });
                        }
                    }
                }
                if sets.is_empty() {
                    out.unresolved
                        .push(format!("{}: too narrow for two bars", e.label()));
                    continue;
                }
                sets.sort_by(|a, b| a.area().total_cmp(&b.area()));
                let mut stirrups: Vec<(f64, f64)> = STIRRUPS
                    .iter()
                    .flat_map(|d| SPACINGS.iter().map(move |s| (*d, *s)))
                    .collect();
                stirrups.sort_by(|a, b| (a.0 * a.0 / a.1).total_cmp(&(b.0 * b.0 / b.1)));
                let mut r = BeamReinforcement {
                    bottom: *sets.last().expect("sets"),
                    top: sets.last().copied(),
                    stirrup_diameter: 0.010,
                    stirrup_spacing: 0.10,
                    cover,
                    grade: kept(e, key, "grade"),
                    stirrup_grade: kept(e, key, "stirrup_grade"),
                };
                let try_r = |r: &BeamReinforcement| {
                    check(&with_ext(
                        e,
                        key,
                        concrete_domain::reinforcement::to_value(r),
                    ))
                };
                let (bottom, ok1) = first_passing(&sets, |s| {
                    try_r(&BeamReinforcement {
                        bottom: *s,
                        ..r.clone()
                    })
                });
                r.bottom = bottom;
                let (top, ok2) = first_passing(&sets, |s| {
                    try_r(&BeamReinforcement {
                        top: Some(*s),
                        ..r.clone()
                    })
                });
                r.top = Some(top);
                let (st, ok3) = first_passing(&stirrups, |(d, s)| {
                    try_r(&BeamReinforcement {
                        stirrup_diameter: *d,
                        stirrup_spacing: *s,
                        ..r.clone()
                    })
                });
                (r.stirrup_diameter, r.stirrup_spacing) = st;
                let line = format!(
                    "{}: {} ϕ{} bottom, {} ϕ{} top, ϕ{} @ {:.0} mm",
                    e.label(),
                    r.bottom.count,
                    mm(r.bottom.diameter),
                    top.count,
                    mm(top.diameter),
                    mm(r.stirrup_diameter),
                    r.stirrup_spacing * 1000.0
                );
                let whole = passes(&check(&with_ext(
                    e,
                    key,
                    concrete_domain::reinforcement::to_value(&r),
                )));
                if ok1 && ok2 && ok3 && whole {
                    out.designed.push(line);
                } else {
                    out.unresolved.push(line);
                }
                set(
                    &mut out,
                    e,
                    key,
                    concrete_domain::reinforcement::to_value(&r),
                );
            }
            (
                ElementKind::Member {
                    section: SectionRef::Rectangular { b, h },
                    ..
                },
                Some(MemberKind::Column),
            ) => {
                let key = concrete_domain::reinforcement::COLUMN_EXT_KEY;
                let old = concrete_domain::reinforcement::column(e);
                let cover = old.as_ref().map_or(0.03, |c| c.cover);
                let through = old.as_ref().is_none_or(|c| c.ties_through_joint);
                let face = b.max(*h);
                let code_bars = concrete_domain::bending::code_of(code.id());
                let mut cands: Vec<ColumnReinforcement> = vec![];
                for d in BARS.iter().copied().filter(|d| *d >= 0.0125) {
                    // the code's smallest tie and clear spacing (RFC 0011 §10)
                    let (tmin, smin) = code_bars.map_or((d / 4.0, d.max(0.02)), |c| {
                        (
                            crate::bar_checks::min_tie(c, d).0,
                            crate::bar_checks::min_clear(
                                c,
                                d,
                                model.detailing.concrete.aggregate(),
                                true,
                            )
                            .0,
                        )
                    });
                    let tie = STIRRUPS
                        .iter()
                        .copied()
                        .find(|t| *t >= tmin - 1e-9)
                        .unwrap_or(0.0125);
                    for n in [4u32, 6, 8, 10, 12] {
                        let per_face = (n / 2) as f64;
                        let clear = (face - 2.0 * (cover + tie) - per_face * d) / (per_face - 1.0);
                        if clear >= smin {
                            cands.push(ColumnReinforcement {
                                bars: BarSet {
                                    count: n,
                                    diameter: d,
                                },
                                tie_diameter: tie,
                                tie_spacing: (12.0 * d).min(b.min(*h)).min(0.20),
                                cover,
                                ties_through_joint: through,
                                grade: kept(e, key, "grade"),
                                tie_grade: kept(e, key, "tie_grade"),
                            });
                        }
                    }
                }
                if cands.is_empty() {
                    out.unresolved
                        .push(format!("{}: too small for four bars", e.label()));
                    continue;
                }
                cands.sort_by(|a, b| a.bars.area().total_cmp(&b.bars.area()));
                let (c, ok) = first_passing(&cands, |c| {
                    check(&with_ext(e, key, serde_json::to_value(c).expect("json")))
                });
                let line = format!(
                    "{}: {} ϕ{}, ties ϕ{} @ {:.0} mm",
                    e.label(),
                    c.bars.count,
                    mm(c.bars.diameter),
                    mm(c.tie_diameter),
                    c.tie_spacing * 1000.0
                );
                let whole = passes(&check(&with_ext(
                    e,
                    key,
                    serde_json::to_value(&c).expect("json"),
                )));
                if ok && whole {
                    out.designed.push(line);
                } else {
                    out.unresolved.push(line);
                }
                set(&mut out, e, key, serde_json::to_value(&c).expect("json"));
            }
            (ElementKind::Member { .. }, Some(MemberKind::Wall)) => {
                // the lightest mesh on both faces that passes the wall's checks
                let key = concrete_domain::wall::EXT_KEY;
                let cover = concrete_domain::wall::reinforcement(e).map_or(0.025, |r| r.cover);
                let mut mesh = meshes(0.0063);
                mesh.retain(|l| l.spacing >= 0.10);
                let try_w = |v: &BarLayer, h: &BarLayer| {
                    check(&with_ext(
                        e,
                        key,
                        serde_json::to_value(concrete_domain::wall::WallReinforcement {
                            vertical: *v,
                            horizontal: *h,
                            cover,
                            grade: kept(e, key, "grade"),
                        })
                        .expect("json"),
                    ))
                };
                let big = *mesh.last().expect("meshes");
                let (v, ok1) = first_passing(&mesh, |l| try_w(l, &big));
                let (h, ok2) = first_passing(&mesh, |l| try_w(&v, l));
                let r = concrete_domain::wall::WallReinforcement {
                    vertical: v,
                    horizontal: h,
                    cover,
                    grade: kept(e, key, "grade"),
                };
                let line = format!(
                    "{}: vertical ϕ{} @ {:.0}, horizontal ϕ{} @ {:.0} (each face)",
                    e.label(),
                    mm(v.diameter),
                    v.spacing * 1000.0,
                    mm(h.diameter),
                    h.spacing * 1000.0
                );
                let whole = passes(&check(&with_ext(
                    e,
                    key,
                    serde_json::to_value(&r).expect("json"),
                )));
                if ok1 && ok2 && whole {
                    out.designed.push(line);
                } else {
                    out.unresolved.push(line);
                }
                set(&mut out, e, key, serde_json::to_value(&r).expect("json"));
            }
            (ElementKind::StripFooting { .. }, _) => {
                let key = concrete_domain::strip_footing::EXT_KEY;
                let Some(d) = concrete_domain::strip_footing::design(e) else {
                    out.unresolved.push(format!(
                        "{}: no allowable soil pressure (concrete.strip_footing)",
                        e.label()
                    ));
                    continue;
                };
                let mesh = meshes(0.008);
                let with = |l: &BarLayer| concrete_domain::strip_footing::StripFootingDesign {
                    bars: Some(*l),
                    ..d.clone()
                };
                let (x, ok) = first_passing(&mesh, |l| {
                    check(&with_ext(
                        e,
                        key,
                        serde_json::to_value(with(l)).expect("json"),
                    ))
                });
                let d = with(&x);
                let line = format!(
                    "{}: ϕ{} @ {:.0} across",
                    e.label(),
                    mm(x.diameter),
                    x.spacing * 1000.0
                );
                let whole = passes(&check(&with_ext(
                    e,
                    key,
                    serde_json::to_value(&d).expect("json"),
                )));
                if ok && whole {
                    out.designed.push(line);
                } else {
                    out.unresolved.push(line);
                }
                set(&mut out, e, key, serde_json::to_value(&d).expect("json"));
            }
            (ElementKind::PileCap { .. }, _) => {
                let key = concrete_domain::pile_cap::CAP_EXT;
                let mut d = concrete_domain::pile_cap::cap_design(e);
                let mesh = meshes(0.010);
                let big = mesh.last().copied();
                d.bars_x = big;
                d.bars_y = big;
                let try_d = |d: &concrete_domain::pile_cap::PileCapDesign| {
                    check(&with_ext(e, key, serde_json::to_value(d).expect("json")))
                };
                let (x, ok1) = first_passing(&mesh, |l| {
                    try_d(&concrete_domain::pile_cap::PileCapDesign {
                        bars_x: Some(*l),
                        ..d.clone()
                    })
                });
                d.bars_x = Some(x);
                let (y, ok2) = first_passing(&mesh, |l| {
                    try_d(&concrete_domain::pile_cap::PileCapDesign {
                        bars_y: Some(*l),
                        ..d.clone()
                    })
                });
                d.bars_y = Some(y);
                let line = format!(
                    "{}: X ϕ{} @ {:.0}, Y ϕ{} @ {:.0}",
                    e.label(),
                    mm(x.diameter),
                    x.spacing * 1000.0,
                    mm(y.diameter),
                    y.spacing * 1000.0
                );
                let whole = passes(&check(&with_ext(
                    e,
                    key,
                    serde_json::to_value(&d).expect("json"),
                )));
                if ok1 && ok2 && whole {
                    out.designed.push(line);
                } else {
                    out.unresolved.push(line);
                }
                set(&mut out, e, key, serde_json::to_value(&d).expect("json"));
            }
            (ElementKind::Footing { .. }, _) => {
                let key = concrete_domain::footing::EXT_KEY;
                let Some(mut d) = concrete_domain::footing::design(e) else {
                    out.unresolved.push(format!(
                        "{}: no allowable soil pressure (concrete.footing)",
                        e.label()
                    ));
                    continue;
                };
                let mut mesh: Vec<BarLayer> = MESH_BARS
                    .iter()
                    .filter(|d| **d >= 0.010)
                    .flat_map(|d| MESH_SPACINGS.iter().map(move |s| BarLayer::bars(*d, *s)))
                    .collect();
                mesh.sort_by(|a, b| a.area().total_cmp(&b.area()));
                let big = mesh.last().copied();
                d.bars_x = big;
                d.bars_y = big;
                let try_d = |d: &concrete_domain::footing::FootingDesign| {
                    check(&with_ext(e, key, serde_json::to_value(d).expect("json")))
                };
                let (x, ok1) = first_passing(&mesh, |l| {
                    try_d(&concrete_domain::footing::FootingDesign {
                        bars_x: Some(*l),
                        ..d.clone()
                    })
                });
                d.bars_x = Some(x);
                let (y, ok2) = first_passing(&mesh, |l| {
                    try_d(&concrete_domain::footing::FootingDesign {
                        bars_y: Some(*l),
                        ..d.clone()
                    })
                });
                d.bars_y = Some(y);
                let line = format!(
                    "{}: X ϕ{} @ {:.0}, Y ϕ{} @ {:.0}",
                    e.label(),
                    mm(x.diameter),
                    x.spacing * 1000.0,
                    mm(y.diameter),
                    y.spacing * 1000.0
                );
                let whole = passes(&check(&with_ext(
                    e,
                    key,
                    serde_json::to_value(&d).expect("json"),
                )));
                if ok1 && ok2 && whole {
                    out.designed.push(line);
                } else {
                    out.unresolved.push(line);
                }
                set(&mut out, e, key, serde_json::to_value(&d).expect("json"));
            }
            _ => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ExecContext;
    use core_bim::Origin;

    /// Designing the slab floor from scratch (no bars) gives an arrangement that passes the code.
    #[test]
    fn designs_the_slab_floor() {
        let mut s = Session::new("t", "en-US");
        let mut cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap();
        // drop the example's bars so everything is designed
        cmds.retain(|c| !matches!(c, Command::SetExtension { key, .. } if key != "slab.loads" && key != "concrete.footing"));
        let ctx = ExecContext::local_human(Origin::Cli, "t");
        s.execute(&cmds, &ctx).unwrap();
        let d = design(&mut s, "nbr6118").unwrap();
        assert!(d.unresolved.is_empty(), "{:?}", d.unresolved);
        assert!(d.designed.len() >= 13, "{:?}", d.designed);
        s.execute(&d.commands, &ctx).unwrap();
        let checks = s.check("nbr6118").unwrap();
        let failing: Vec<_> = checks
            .iter()
            .filter(|c| c.utilization > 1.0 && !IGNORED.contains(&c.check.as_str()))
            .map(|c| format!("{} {}", c.element_label, c.check))
            .collect();
        assert!(failing.is_empty(), "{failing:?}");
    }

    /// The designed stirrups respect the maximum spacing of NBR 6118 18.3.3.2: the 20×50 beam of
    /// the portal benchmark (d ≈ 46 cm, low shear) used to get ϕ5 @ 300 mm, above 0.6·d.
    #[test]
    fn designed_stirrups_respect_the_maximum_spacing() {
        let bench: serde_json::Value = serde_json::from_str(include_str!(
            "../../../benchmarks/20-nbr8681-portal-gravity-wind.json"
        ))
        .unwrap();
        let cmds: Vec<Command> = serde_json::from_value(bench["commands"].clone()).unwrap();
        let mut s = Session::new("t", "en-US");
        let ctx = ExecContext::local_human(Origin::Cli, "t");
        s.execute(&cmds, &ctx).unwrap();
        let d = design(&mut s, "nbr6118").unwrap();
        assert!(d.unresolved.is_empty(), "{:?}", d.unresolved);
        s.execute(&d.commands, &ctx).unwrap();
        let m = s.model();
        let beam = m.elements.values().find(|e| e.label() == "V1").unwrap();
        let rb = concrete_domain::reinforcement::get(beam).unwrap();
        let d_eff = rb.effective_depth(0.50);
        assert!(
            rb.stirrup_spacing <= 0.6 * d_eff + 1e-9,
            "s = {} > 0.6·d = {}",
            rb.stirrup_spacing,
            0.6 * d_eff
        );
    }

    /// RFC 0011 §7: with `mesh_for_slabs` the slabs are designed with the lightest meshes of
    /// the region's series that pass, checked with the mesh's area and its CA-60 wires; the IFC
    /// has one IfcReinforcingMesh per sheet.
    #[test]
    fn designs_slabs_with_welded_mesh() {
        let mut s = Session::new("t", "en-US");
        let mut cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap();
        cmds.retain(|c| !matches!(c, Command::SetExtension { key, .. } if key == "concrete.slab_reinforcement"));
        cmds.extend(
            serde_json::from_value::<Vec<Command>>(serde_json::json!([
                {"op": "set_detailing_settings", "concrete": {"mesh_for_slabs": true}}
            ]))
            .unwrap(),
        );
        let ctx = ExecContext::local_human(Origin::Cli, "t");
        s.execute(&cmds, &ctx).unwrap();
        let d = design(&mut s, "nbr6118").unwrap();
        // the slabs; the example's footings are too shallow for the starter bars of its
        // columns' bars in compression (RFC 0011 §10), which their bars cannot fix
        assert!(
            d.unresolved.iter().all(|l| !l.contains("mesh")),
            "{:?}",
            d.unresolved
        );
        assert!(
            d.designed.iter().any(|l| l.contains("bottom mesh Q")),
            "{:?}",
            d.designed
        );
        s.execute(&d.commands, &ctx).unwrap();
        let checks = s.check("nbr6118").unwrap();
        let slab: Vec<_> = checks
            .iter()
            .filter(|c| c.check.starts_with("check.slab_bottom"))
            .collect();
        assert!(!slab.is_empty());
        for c in &slab {
            assert!(
                c.utilization <= 1.0,
                "{} {}",
                c.element_label,
                c.utilization
            );
            assert!(
                c.notes.iter().any(|n| n == "note.welded_mesh"),
                "{:?}",
                c.notes
            );
        }
        let m = s.model();
        let sheets: usize = m
            .elements
            .values()
            .map(|e| crate::bars::element_bars(m, e).sheets.len())
            .sum();
        assert!(sheets > 0);
        let ifc = crate::export::ifc(m, "t");
        assert_eq!(ifc.matches("=IFCREINFORCINGMESH(").count(), sheets);
        assert!(ifc.contains("IFCMATERIAL('CA-60',$,'steel')"));
    }
}
