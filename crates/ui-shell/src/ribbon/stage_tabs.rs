//! The task tab of each stage (RFC 0015 §3): the stage's **common** groups first, then one
//! group per **domain** in use, captioned with the domain's name ("Aço · Barras",
//! "Concreto · Armação"), in `Discipline::ALL` order. A domain that has nothing for a stage
//! adds nothing; a domain the project does not use is not shown at all.
//!
//! Every button names an existing [`Action`], so the stage tabs are only a new arrangement of
//! commands that the palette, the shortcuts and Free mode reach as well.

use super::*;
use app_api::stages::StageId;

pub(super) fn show(ui: &mut Ui, st: &State, stage: StageId, out: &mut Option<Action>) {
    match stage {
        StageId::Structure => structure(ui, st, out),
        StageId::Loads => loads(ui, st, out),
        StageId::Analytical => analytical(ui, st, out),
        StageId::Analysis => analysis(ui, st, out),
        StageId::Detailing => detailing(ui, st, out),
        StageId::Documents => documents(ui, st, out),
    }
}

/// A domain's group: its caption is "<domain> · <what>".
fn domain_group(ui: &mut Ui, st: &State, d: Discipline, caption: &str, add: impl FnOnce(&mut Ui)) {
    let title = format!(
        "{} · {}",
        tr(st.locale, d.short_label()),
        tr(st.locale, caption)
    );
    group(ui, &title, None, add);
}

fn has(st: &State, d: Discipline) -> bool {
    st.disciplines.contains(&d)
}

/// The members a domain places from the Structure stage.
fn members_of(d: Discipline) -> &'static [(Icon, &'static str, MemberKind)] {
    match d {
        Discipline::Steel => &[
            (Icon::Beam, "ui.rb.beam", MemberKind::Beam),
            (Icon::Column, "ui.rb.column", MemberKind::Column),
            (Icon::Brace, "ui.rb.brace", MemberKind::Brace),
        ],
        Discipline::Concrete => &[
            (Icon::Beam, "ui.rb.beam", MemberKind::Beam),
            (Icon::Column, "ui.rb.column", MemberKind::Column),
            (Icon::Wall, "ui.rb.wall", MemberKind::Wall),
        ],
        Discipline::General => &[],
    }
}

fn family(d: Discipline) -> Option<MaterialFamily> {
    match d {
        Discipline::Steel => Some(MaterialFamily::Steel),
        Discipline::Concrete => Some(MaterialFamily::Concrete),
        Discipline::General => None,
    }
}

/// Stage 1, Structure: building, grids and levels; then each domain's elements; then types,
/// assemblies and editing.
fn structure(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let t = |k: &str| tr(st.locale, k);
    let s = st.has_session;
    building_group(ui, st, out);
    levels_group(ui, st, out);
    for d in st.disciplines.iter().copied() {
        let Some(fam) = family(d) else { continue };
        domain_group(ui, st, d, "ui.ribbon.group.members", |ui| {
            for &(icon, key, kind) in members_of(d) {
                fire(
                    big(ui, icon, None, &t(key), s, false),
                    Action::Member(kind, fam),
                    out,
                );
            }
            if d == Discipline::Concrete {
                use crate::commands::Foundation as F;
                stack(
                    ui,
                    vec![
                        (
                            Icon::Footing,
                            t("ui.rb.footing"),
                            s,
                            false,
                            Action::Foundation(F::Footing),
                        ),
                        (
                            Icon::StripFooting,
                            t("ui.rb.strip_footing"),
                            s,
                            false,
                            Action::Foundation(F::StripFooting),
                        ),
                        (
                            Icon::PileCap,
                            t("ui.rb.pile_cap"),
                            s,
                            false,
                            Action::Foundation(F::PileCap),
                        ),
                    ],
                    out,
                );
            }
        });
    }
    group(ui, &t("ui.ribbon.group.types"), None, |ui| {
        fire(
            big(ui, Icon::Material, None, &t("ui.rb.types"), s, false),
            Action::TypeProperties,
            out,
        );
        fire(
            big(
                ui,
                Icon::Connect,
                None,
                &t("ui.rb.assemblies"),
                s,
                st.components_open,
            ),
            Action::TogglePanel(Panel::Components),
            out,
        );
    });
    edit_group(ui, st, out);
}

/// Stage 2, Loads: cases, loads and combinations, and what the view shows of them.
fn loads(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let t = |k: &str| tr(st.locale, k);
    let s = st.has_session;
    loads_group(ui, st, out);
    group(ui, &t("ui.ribbon.group.display"), None, |ui| {
        checks(
            ui,
            vec![
                (
                    t("ui.view.loads"),
                    s,
                    st.view.show_loads,
                    Action::ToggleLoads,
                ),
                (
                    t("ui.view.labels"),
                    s,
                    st.view.show_labels,
                    Action::ToggleLabels,
                ),
            ],
            out,
        );
    });
    edit_group(ui, st, out);
}

/// Stage 3, Analytical model: the solver (how the frame is idealised), the model's problems and the
/// properties where releases and base conditions are set.
fn analytical(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let t = |k: &str| tr(st.locale, k);
    let s = st.has_session;
    group(ui, &t("ui.ribbon.group.analytical"), None, |ui| {
        solver_button(ui, st, out);
        fire(
            big(
                ui,
                Icon::Properties,
                None,
                &t("ui.rb.releases"),
                s,
                st.properties_open,
            ),
            Action::ShowPanel(Panel::Properties),
            out,
        );
        issues_button(ui, st, out);
    });
    group(ui, &t("ui.ribbon.group.select"), None, |ui| {
        stack(
            ui,
            vec![
                (
                    Icon::SelectSimilar,
                    t("ui.rb.select_similar"),
                    st.selection > 0,
                    false,
                    Action::SelectSimilar,
                ),
                (
                    Icon::SelectClear,
                    t("ui.rb.select_clear"),
                    st.selection > 0,
                    false,
                    Action::ClearSelection,
                ),
            ],
            out,
        );
    });
}

/// Stage 4, Analysis and design: results and diagrams (common), then each domain's design checks.
fn analysis(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let t = |k: &str| tr(st.locale, k);
    let s = st.has_session;
    group(ui, &t("ui.ribbon.group.analysis"), None, |ui| {
        solver_button(ui, st, out);
        fire(
            big(ui, Icon::Analyze, None, &t("ui.rb.results"), s, false),
            Action::ShowAnalysis,
            out,
        );
    });
    diagrams_group(ui, st, out);
    for d in st.disciplines.iter().copied() {
        let codes: Vec<&'static str> = st
            .code_disciplines
            .iter()
            .filter(|(_, cd)| *cd == d)
            .map(|(c, _)| *c)
            .collect();
        if codes.is_empty() {
            continue;
        }
        domain_group(ui, st, d, "ui.ribbon.group.design", |ui| {
            for c in codes {
                code_button(ui, st, c, out);
            }
        });
    }
    group(ui, &t("ui.ribbon.group.results"), None, |ui| {
        all_checks_button(ui, st, out);
        color_menu(ui, st, out);
        issues_button(ui, st, out);
    });
}

/// Stage 5, Detailing: the catalog of details (common), steel connections, concrete reinforcement.
fn detailing(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let t = |k: &str| tr(st.locale, k);
    let s = st.has_session;
    group(ui, &t("ui.ribbon.group.details"), None, |ui| {
        fire(
            big(
                ui,
                Icon::Connect,
                None,
                &t("ui.rb.catalog"),
                s,
                st.components_open,
            ),
            Action::TogglePanel(Panel::Components),
            out,
        );
        fire(
            big(
                ui,
                Icon::Utilization,
                None,
                &t("ui.rb.all_checks"),
                s,
                false,
            ),
            Action::ShowChecks(None),
            out,
        );
    });
    if has(st, Discipline::Steel) {
        domain_group(
            ui,
            st,
            Discipline::Steel,
            "ui.ribbon.group.connections",
            |ui| {
                fire(
                    big(
                        ui,
                        Icon::Connect,
                        None,
                        &t("ui.rb.connections"),
                        s,
                        st.components_open,
                    ),
                    Action::ShowPanel(Panel::Components),
                    out,
                );
                checks(
                    ui,
                    vec![(t("ui.view.detailed"), s, st.detailed, Action::ToggleDetail)],
                    out,
                );
            },
        );
    }
    if has(st, Discipline::Concrete) {
        domain_group(
            ui,
            st,
            Discipline::Concrete,
            "ui.ribbon.group.reinforcement",
            |ui| {
                fire(
                    big(
                        ui,
                        Icon::CheckConcrete,
                        None,
                        &t("ui.rb.design_reinforcement"),
                        s && st.has_results,
                        false,
                    ),
                    Action::DesignReinforcement,
                    out,
                );
                checks(
                    ui,
                    vec![(
                        t("ui.view.rebar"),
                        s,
                        st.view.show_rebar,
                        Action::ToggleRebar,
                    )],
                    out,
                );
            },
        );
    }
    group(ui, &t("ui.ribbon.group.review"), None, |ui| {
        let label = if st.proposals > 0 {
            format!("{}|({})", t("ui.rb.proposals"), st.proposals)
        } else {
            t("ui.rb.proposals")
        };
        fire(
            big(ui, Icon::Agent, None, &label, s, false),
            Action::ShowProposals,
            out,
        );
        issues_button(ui, st, out);
    });
}

/// Stage 6, Documents: what goes out, common first, then what each domain adds.
fn documents(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let t = |k: &str| tr(st.locale, k);
    let s = st.has_session;
    group(ui, &t("ui.ribbon.group.record"), None, |ui| {
        fire(
            big(ui, Icon::Report, None, &t("ui.rb.report"), s, false),
            Action::ExportReport,
            out,
        );
        fire(
            big(ui, Icon::Export, None, &t("ui.rb.material_list"), s, false),
            Action::ExportMaterialList,
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.exchange"), None, |ui| {
        fire(
            big(ui, Icon::Export, None, &t("ui.rb.ifc"), s, false),
            Action::ExportIfc,
            out,
        );
        fire(
            big(
                ui,
                Icon::PlanView,
                None,
                &t("ui.rb.dxf"),
                s && st.view_kind != ViewKind::ThreeD,
                false,
            ),
            Action::ExportDxf,
            out,
        );
    });
    if has(st, Discipline::Concrete) {
        domain_group(
            ui,
            st,
            Discipline::Concrete,
            "ui.ribbon.group.reinforcement",
            |ui| {
                fire(
                    big(ui, Icon::Report, None, &t("ui.rb.bar_schedule"), s, false),
                    Action::ExportBarSchedule,
                    out,
                );
            },
        );
    }
    group(ui, &t("ui.ribbon.group.check"), None, |ui| {
        issues_button(ui, st, out);
    });
}
