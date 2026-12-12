//! Workflow stages (RFC 0015): the steps of the structural design process, the same for every
//! domain, and the status of each one, derived from the model, its issues, its results and its
//! checks (never stored).
//!
//! The stages are the **frame**; the domains (`Discipline`: steel, concrete, and whatever a
//! plugin adds) **fill it**. A stage's status is the sum of its common facts and of one line
//! per domain in use, so a pure concrete building shows no steel lines and a mixed one shows
//! both, in the order of [`Discipline::ALL`].
//!
//! Nothing here changes the model: the desktop app, the CLI and the MCP server all read the
//! same list.

use std::collections::{BTreeMap, BTreeSet};

use core_bim::{ElementKind, Issue, MaterialFamily, MemberKind, Model, Severity};
use design_codes::{CheckResult, CheckStatus};
use serde::Serialize;

use crate::components::Discipline;
use crate::session::Session;

/// A stage of the design process, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StageId {
    /// What is built, where: building, grids, levels, elements of every domain.
    Structure,
    /// What acts on it: load cases, loads, combinations.
    Loads,
    /// How it behaves: nodes, releases, supports, end behaviour.
    Analytical,
    /// Does every element pass: solver, results, design checks.
    Analysis,
    /// Is every detail designed: steel connections, concrete reinforcement…
    Detailing,
    /// What goes out: calculation record, bills, schedules, exchange files.
    Documents,
}

impl StageId {
    pub const ALL: [StageId; 6] = [
        StageId::Structure,
        StageId::Loads,
        StageId::Analytical,
        StageId::Analysis,
        StageId::Detailing,
        StageId::Documents,
    ];

    /// Position in the process, from 0.
    pub fn index(self) -> usize {
        self as usize
    }

    /// Stable id for files, settings and the CLI ("structure", "loads"…).
    pub fn id(self) -> &'static str {
        match self {
            StageId::Structure => "structure",
            StageId::Loads => "loads",
            StageId::Analytical => "analytical",
            StageId::Analysis => "analysis",
            StageId::Detailing => "detailing",
            StageId::Documents => "documents",
        }
    }

    pub fn from_id(id: &str) -> Option<StageId> {
        StageId::ALL.into_iter().find(|s| s.id() == id)
    }

    /// i18n key of the name ("Estrutura").
    pub fn label(self) -> &'static str {
        match self {
            StageId::Structure => "stage.structure",
            StageId::Loads => "stage.loads",
            StageId::Analytical => "stage.analytical",
            StageId::Analysis => "stage.analysis",
            StageId::Detailing => "stage.detailing",
            StageId::Documents => "stage.documents",
        }
    }

    /// i18n key of the question the stage answers ("O que é construído, e onde?").
    pub fn question(self) -> &'static str {
        match self {
            StageId::Structure => "stage.structure.q",
            StageId::Loads => "stage.loads.q",
            StageId::Analytical => "stage.analytical.q",
            StageId::Analysis => "stage.analysis.q",
            StageId::Detailing => "stage.detailing.q",
            StageId::Documents => "stage.documents.q",
        }
    }

    pub fn next(self) -> Option<StageId> {
        StageId::ALL.get(self.index() + 1).copied()
    }

    pub fn previous(self) -> Option<StageId> {
        self.index().checked_sub(1).map(|i| StageId::ALL[i])
    }
}

/// Where a stage stands. Ordered from the calmest to the most urgent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StageState {
    /// Nothing to show yet (no elements, no loads, nothing to detail).
    Empty,
    /// Started, not complete (some elements detailed, others not).
    InProgress,
    /// Complete and passing.
    Done,
    /// What it shows belongs to an older revision, or is being recomputed.
    Stale,
    /// Something needs the engineer: an error, a failing check, a failed analysis.
    Attention,
}

impl StageState {
    pub fn id(self) -> &'static str {
        match self {
            StageState::Empty => "empty",
            StageState::InProgress => "in_progress",
            StageState::Done => "done",
            StageState::Stale => "stale",
            StageState::Attention => "attention",
        }
    }
}

/// One line of a stage's status: a common fact (`discipline: None`) or a domain's.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatusLine {
    pub discipline: Option<Discipline>,
    /// i18n key with `{ $name }` arguments.
    pub key: &'static str,
    pub args: Vec<(&'static str, String)>,
    /// The line explains why the stage needs attention.
    pub warn: bool,
}

impl StatusLine {
    fn common(key: &'static str, args: Vec<(&'static str, String)>) -> Self {
        Self {
            discipline: None,
            key,
            args,
            warn: false,
        }
    }

    fn of(d: Discipline, key: &'static str, args: Vec<(&'static str, String)>) -> Self {
        Self {
            discipline: Some(d),
            key,
            args,
            warn: false,
        }
    }

    fn warn(mut self) -> Self {
        self.warn = true;
        self
    }

    /// The text in a language.
    pub fn text(&self, locale: i18n::Locale) -> String {
        let args: Vec<(&str, &str)> = self.args.iter().map(|(k, v)| (*k, v.as_str())).collect();
        i18n::tr(locale, self.key, &args)
    }
}

/// The status of one stage.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StageStatus {
    pub stage: StageId,
    pub state: StageState,
    /// Common lines first, then each domain's in `Discipline::ALL` order.
    pub lines: Vec<StatusLine>,
}

/// What the status needs besides the session. The desktop app keeps these at hand already
/// (it recomputes them on every revision), so they are passed in rather than recomputed.
#[derive(Debug, Clone, Copy, Default)]
pub struct Facts<'a> {
    /// `Session::validate` of the current revision.
    pub issues: &'a [Issue],
    /// The checks of every active code for the current results (empty without results).
    pub checks: &'a [CheckResult],
    /// The analysis of the current revision is running now.
    pub running: bool,
}

/// The domain an element belongs to: its material's.
pub fn discipline_of_family(f: MaterialFamily) -> Discipline {
    match f {
        MaterialFamily::Steel => Discipline::Steel,
        MaterialFamily::Concrete => Discipline::Concrete,
    }
}

/// The domains the project uses, in `Discipline::ALL` order: those with elements in the model
/// and those whose design code the project's environment enables. `General` contributes
/// assemblies only and is never listed here.
pub fn disciplines(session: &Session) -> Vec<Discipline> {
    let m = session.model();
    let mut set: BTreeSet<Discipline> = m
        .elements
        .values()
        .map(|e| discipline_of_family(e.material.family))
        .collect();
    for id in session.active_codes() {
        if let Some(code) = session.codes().get(id) {
            set.insert(discipline_of_family(code.family()));
        }
    }
    Discipline::ALL
        .into_iter()
        .filter(|d| *d != Discipline::General && set.contains(d))
        .collect()
}

/// The domain of each design code the project uses ("nbr8800" → Steel), in the session's
/// order. The UI places each code's check button in its domain's group.
pub fn code_disciplines(session: &Session) -> Vec<(&'static str, Discipline)> {
    session
        .active_codes()
        .into_iter()
        .filter_map(|id| {
            let code = session.codes().get(id)?;
            Some((id, discipline_of_family(code.family())))
        })
        .collect()
}

/// Elements that are part of the structure (connections are details, not elements).
fn is_structural(k: &ElementKind) -> bool {
    !matches!(k, ElementKind::Connection { .. })
}

/// Concrete elements the reinforcement design covers, and the extension that holds theirs.
fn to_reinforce(e: &core_bim::Element) -> Option<&'static [&'static str]> {
    use concrete_domain::{footing, pile_cap, reinforcement, slab};
    if e.material.family != MaterialFamily::Concrete {
        return None;
    }
    if slab::is_slab_like(e) {
        return Some(&[slab::EXT_KEY]);
    }
    match (&e.kind, e.member_kind()) {
        (_, Some(MemberKind::Beam)) => Some(&[reinforcement::EXT_KEY]),
        (_, Some(MemberKind::Column)) => {
            Some(&[reinforcement::COLUMN_EXT_KEY, reinforcement::EXT_KEY])
        }
        (ElementKind::Footing { .. }, _) => Some(&[footing::EXT_KEY]),
        (ElementKind::PileCap { .. }, _) => Some(&[pile_cap::CAP_EXT]),
        _ => None,
    }
}

fn n(v: usize) -> String {
    v.to_string()
}

/// Worst ratio as "0,87"-agnostic text: two decimals with a point (the UI formats numbers it
/// shows; status lines carry plain values).
fn ratio(v: f64) -> String {
    format!("{v:.2}")
}

/// The status of every stage, in order.
pub fn status(session: &Session, f: &Facts) -> Vec<StageStatus> {
    let m = session.model();
    let domains = disciplines(session);
    let results = session.current_analysis();
    let mut out = Vec::with_capacity(6);

    // ---- 1 Structure
    let structural: Vec<_> = m
        .elements
        .values()
        .filter(|e| is_structural(&e.kind))
        .collect();
    let element_errors = f
        .issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .filter(|i| i.entity.is_some_and(|id| m.elements.contains_key(&id)))
        .count();
    {
        let mut lines = vec![StatusLine::common(
            "stage.line.levels",
            vec![("levels", n(m.levels.len())), ("grids", n(m.grids.len()))],
        )];
        for d in &domains {
            let count = structural
                .iter()
                .filter(|e| discipline_of_family(e.material.family) == *d)
                .count();
            lines.push(StatusLine::of(
                *d,
                "stage.line.elements",
                vec![("count", n(count))],
            ));
        }
        if element_errors > 0 {
            lines.push(
                StatusLine::common("stage.line.errors", vec![("count", n(element_errors))]).warn(),
            );
        }
        let state = if structural.is_empty() {
            StageState::Empty
        } else if element_errors > 0 {
            StageState::Attention
        } else {
            StageState::Done
        };
        out.push(StageStatus {
            stage: StageId::Structure,
            state,
            lines,
        });
    }

    // ---- 2 Loads
    {
        let loads = m.member_loads.len()
            + m.nodal_loads.len()
            + m.panel_loads.len()
            + m.imposed_displacements.len();
        let mut lines = vec![StatusLine::common(
            "stage.line.loads",
            vec![("cases", n(m.load_cases.len())), ("loads", n(loads))],
        )];
        let combos = session.combinations().len();
        lines.push(StatusLine::common(
            "stage.line.combinations",
            vec![("count", n(combos))],
        ));
        let load_issues = f
            .issues
            .iter()
            .filter(|i| {
                i.entity.is_some_and(|id| {
                    m.member_loads.contains_key(&id)
                        || m.nodal_loads.contains_key(&id)
                        || m.panel_loads.contains_key(&id)
                        || m.imposed_displacements.contains_key(&id)
                }) || i.code == "issue.unknown_case"
            })
            .count();
        if load_issues > 0 {
            lines.push(
                StatusLine::common("stage.line.load_issues", vec![("count", n(load_issues))])
                    .warn(),
            );
        }
        let state = if loads == 0 {
            if structural.is_empty() {
                StageState::Empty
            } else {
                lines.push(StatusLine::common("stage.line.self_weight_only", vec![]).warn());
                StageState::InProgress
            }
        } else if load_issues > 0 {
            StageState::Attention
        } else {
            StageState::Done
        };
        out.push(StageStatus {
            stage: StageId::Loads,
            state,
            lines,
        });
    }

    // ---- 3 Analytical model
    {
        let members: Vec<_> = m
            .elements
            .values()
            .filter_map(|e| match &e.kind {
                ElementKind::Member { kind, releases, .. } => Some((e, *kind, *releases)),
                _ => None,
            })
            .collect();
        let hinged: usize = members
            .iter()
            .map(|(_, _, r)| usize::from(!r.start.is_rigid()) + usize::from(!r.end.is_rigid()))
            .sum();
        let bases = members.iter().filter(|(_, k, _)| k.is_vertical()).count();
        let custom = members
            .iter()
            .filter(|(e, k, _)| k.is_vertical() && e.ext.contains_key("analysis.support"))
            .count();
        let mut lines = vec![
            StatusLine::common(
                "stage.line.members",
                vec![("count", n(members.len())), ("hinged", n(hinged))],
            ),
            StatusLine::common(
                "stage.line.bases",
                vec![("count", n(bases)), ("custom", n(custom))],
            ),
        ];
        let failed = !members.is_empty() && results.is_none() && !f.running;
        if failed {
            lines.push(StatusLine::common("stage.line.not_solved", vec![]).warn());
        }
        let state = if members.is_empty() {
            StageState::Empty
        } else if failed {
            StageState::Attention
        } else {
            StageState::Done
        };
        out.push(StageStatus {
            stage: StageId::Analytical,
            state,
            lines,
        });
    }

    // ---- 4 Analysis and design
    let mut any_fail = false;
    {
        let mut lines = vec![];
        let state = if structural.is_empty() {
            StageState::Empty
        } else if f.running {
            lines.push(StatusLine::common("stage.line.running", vec![]));
            StageState::Stale
        } else if results.is_none() {
            lines.push(StatusLine::common("stage.line.no_results", vec![]).warn());
            StageState::Attention
        } else {
            lines.push(StatusLine::common(
                "stage.line.combinations",
                vec![("count", n(session.combinations().len()))],
            ));
            // per domain: elements checked, failing, worst ratio
            let mut per: BTreeMap<
                Discipline,
                (BTreeSet<core_bim::Id>, BTreeSet<core_bim::Id>, f64),
            > = BTreeMap::new();
            for c in f.checks {
                let Some(e) = m.elements.get(&c.element) else {
                    continue;
                };
                if c.status == CheckStatus::NotApplicable {
                    continue;
                }
                let slot = per
                    .entry(discipline_of_family(e.material.family))
                    .or_default();
                slot.0.insert(c.element);
                if c.status == CheckStatus::Fail {
                    slot.1.insert(c.element);
                }
                slot.2 = slot.2.max(c.utilization);
            }
            for d in &domains {
                let (checked, failing, worst) = per.remove(d).unwrap_or_default();
                if checked.is_empty() {
                    lines.push(StatusLine::of(*d, "stage.line.unchecked", vec![]));
                    continue;
                }
                let line = StatusLine::of(
                    *d,
                    "stage.line.checked",
                    vec![
                        ("count", n(checked.len())),
                        ("failing", n(failing.len())),
                        ("ratio", ratio(worst)),
                    ],
                );
                if failing.is_empty() {
                    lines.push(line);
                } else {
                    any_fail = true;
                    lines.push(line.warn());
                }
            }
            if any_fail {
                StageState::Attention
            } else {
                StageState::Done
            }
        };
        out.push(StageStatus {
            stage: StageId::Analysis,
            state,
            lines,
        });
    }

    // ---- 5 Detailing
    let reinforcement_issues = session.summary().reinforcement_issues.len();
    {
        let mut lines = vec![];
        let mut total = 0;
        let mut detailed = 0;
        for d in &domains {
            match d {
                Discipline::Steel => {
                    let steel: BTreeSet<_> = m
                        .elements
                        .values()
                        .filter(|e| {
                            e.material.family == MaterialFamily::Steel && e.member_kind().is_some()
                        })
                        .map(|e| e.id)
                        .collect();
                    let mut joined: BTreeSet<core_bim::Id> = BTreeSet::new();
                    let mut connections = 0;
                    for e in m.elements.values() {
                        if let ElementKind::Connection { members, .. } = &e.kind {
                            connections += 1;
                            joined.extend(members.iter().filter(|id| steel.contains(id)));
                        }
                    }
                    total += steel.len();
                    detailed += joined.len();
                    lines.push(StatusLine::of(
                        *d,
                        "stage.line.connections",
                        vec![
                            ("count", n(connections)),
                            ("joined", n(joined.len())),
                            ("members", n(steel.len())),
                        ],
                    ));
                }
                Discipline::Concrete => {
                    let mut count = 0;
                    let mut done = 0;
                    for e in m.elements.values() {
                        if let Some(keys) = to_reinforce(e) {
                            count += 1;
                            if keys.iter().any(|k| e.ext.contains_key(*k)) {
                                done += 1;
                            }
                        }
                    }
                    total += count;
                    detailed += done;
                    lines.push(StatusLine::of(
                        *d,
                        "stage.line.reinforced",
                        vec![("done", n(done)), ("count", n(count))],
                    ));
                    if reinforcement_issues > 0 {
                        lines.push(
                            StatusLine::of(
                                *d,
                                "stage.line.bar_issues",
                                vec![("count", n(reinforcement_issues))],
                            )
                            .warn(),
                        );
                    }
                }
                Discipline::General => {}
            }
        }
        let state = if total == 0 {
            StageState::Empty
        } else if reinforcement_issues > 0 {
            StageState::Attention
        } else if detailed == 0 {
            StageState::Empty
        } else if detailed < total {
            StageState::InProgress
        } else {
            StageState::Done
        };
        out.push(StageStatus {
            stage: StageId::Detailing,
            state,
            lines,
        });
    }

    // ---- 6 Documents
    {
        let mut lines = vec![];
        let analysis = &out[StageId::Analysis.index()];
        let state = if structural.is_empty() {
            StageState::Empty
        } else if analysis.state == StageState::Stale {
            lines.push(StatusLine::common("stage.line.wait_results", vec![]));
            StageState::Stale
        } else if any_fail || results.is_none() {
            lines.push(StatusLine::common("stage.line.record_failing", vec![]).warn());
            StageState::Attention
        } else {
            lines.push(StatusLine::common(
                "stage.line.record_ready",
                vec![("count", n(f.checks.len()))],
            ));
            if out[StageId::Detailing.index()].state == StageState::Done {
                StageState::Done
            } else {
                lines.push(StatusLine::common("stage.line.details_pending", vec![]));
                StageState::InProgress
            }
        };
        out.push(StageStatus {
            stage: StageId::Documents,
            state,
            lines,
        });
    }
    out
}

/// The stage to open a project at: the first one that is not done (Structure for an empty
/// project, Documents when every stage is done).
pub fn first_unfinished(status: &[StageStatus]) -> StageId {
    status
        .iter()
        .find(|s| s.state != StageState::Done)
        .map_or(StageId::Documents, |s| s.stage)
}

/// A model's element count per domain (used by tests and the CLI's summary).
pub fn element_counts(m: &Model) -> BTreeMap<Discipline, usize> {
    let mut out = BTreeMap::new();
    for e in m.elements.values().filter(|e| is_structural(&e.kind)) {
        *out.entry(discipline_of_family(e.material.family))
            .or_insert(0) += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ExecContext, Session};
    use core_bim::Origin;

    fn run(s: &mut Session, json: &str) {
        let cmds: Vec<crate::Command> = serde_json::from_str(json).unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Gui, "t"))
            .unwrap();
    }

    #[test]
    fn ids_round_trip_and_order() {
        for (i, s) in StageId::ALL.into_iter().enumerate() {
            assert_eq!(s.index(), i);
            assert_eq!(StageId::from_id(s.id()), Some(s));
        }
        assert_eq!(StageId::Structure.previous(), None);
        assert_eq!(StageId::Documents.next(), None);
        assert_eq!(StageId::Loads.next(), Some(StageId::Analytical));
    }

    #[test]
    fn empty_project_starts_at_structure() {
        let s = Session::new("t", "pt-BR");
        let st = status(&s, &Facts::default());
        assert_eq!(st.len(), 6);
        assert_eq!(st[0].state, StageState::Empty);
        assert_eq!(first_unfinished(&st), StageId::Structure);
    }

    #[test]
    fn a_steel_frame_fills_the_steel_lines_only() {
        let mut s = Session::new("t", "pt-BR");
        run(
            &mut s,
            r#"[
              {"op":"create_level","name":"L1","elevation":3.0},
              {"op":"create_member","kind":"column","start":[0,0,0],"end":[0,0,3],
               "section":{"type":"catalog","designation":"W250x73"},"material":"A572-50"},
              {"op":"create_member","kind":"column","start":[6,0,0],"end":[6,0,3],
               "section":{"type":"catalog","designation":"W250x73"},"material":"A572-50"},
              {"op":"create_member","kind":"beam","start":[0,0,3],"end":[6,0,3],
               "section":{"type":"catalog","designation":"W310x32.7"},"material":"A572-50"}
            ]"#,
        );
        s.analyze();
        let checks = s.check_all();
        let issues = s.validate();
        let st = status(
            &s,
            &Facts {
                issues: &issues,
                checks: &checks,
                running: false,
            },
        );
        assert_eq!(st[0].state, StageState::Done);
        let steel = st[0]
            .lines
            .iter()
            .find(|l| l.discipline == Some(Discipline::Steel))
            .expect("steel line");
        assert_eq!(steel.args, vec![("count", "3".to_string())]);
        // no loads yet: self-weight only, the flow is not finished
        assert_eq!(st[1].state, StageState::InProgress);
        assert_eq!(first_unfinished(&st), StageId::Loads);
        // the steel members carry no connection yet
        assert_eq!(st[4].state, StageState::Empty);
    }
}
