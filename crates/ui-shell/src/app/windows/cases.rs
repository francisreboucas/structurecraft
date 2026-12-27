//! NBR 8681 load case fields (category, overrides, reversing actions) shared by the new-case
//! row of the load dialog and the Edit load case dialog, and the combination settings dialog
//! (RFC 0007). The fields and their commands are plain data so they can be tested without a
//! window.

use super::*;
use crate::app::dialog::{self, Choice, Footer, Spec};
use app_api::core_bim::{
    Approach, ExceptionalCompanions, LoadCase, LoadCategory, LoadNature, Nbr8681Settings,
    SpecialCompanions, TwinRule,
};
use app_api::report::{
    approach_key, category_key, exceptional_companions_key, special_companions_key, twins_key,
};
use app_api::{LoadCaseField, Nbr8681Patch};

/// The override fields, in the order they are shown.
const OVERRIDES: [(LoadCaseField, &str, bool); 5] = [
    (LoadCaseField::Gamma, "γ", false),
    (LoadCaseField::GammaFav, "γ fav", false),
    (LoadCaseField::Psi0, "ψ0", true),
    (LoadCaseField::Psi1, "ψ1", true),
    (LoadCaseField::Psi2, "ψ2", true),
];

/// The NBR 8681 fields of a load case as the dialog edits them: the overrides are text, empty
/// meaning the table value.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct CaseFields {
    pub category: Option<LoadCategory>,
    /// γ, γ fav, ψ0, ψ1, ψ2.
    pub overrides: [String; 5],
    pub reverses: bool,
    /// Exclusive group (RFC 0021), empty for none.
    pub group: String,
}

fn number_text(v: Option<f64>) -> String {
    v.map(|v| v.to_string()).unwrap_or_default()
}

impl CaseFields {
    pub(crate) fn of(c: &LoadCase) -> Self {
        CaseFields {
            category: c.category,
            overrides: [c.gamma, c.gamma_fav, c.psi0, c.psi1, c.psi2].map(number_text),
            reverses: c.reverses_permanent,
            group: c.exclusive_group.clone().unwrap_or_default(),
        }
    }

    /// The overrides as numbers, or the i18n key of the first invalid one.
    pub(crate) fn values(&self) -> Result<[Option<f64>; 5], &'static str> {
        let mut out = [None; 5];
        for (i, (_, _, psi)) in OVERRIDES.iter().enumerate() {
            let s = self.overrides[i].trim();
            if s.is_empty() {
                continue;
            }
            let v: f64 = s.replace(',', ".").parse().map_err(|_| {
                if *psi {
                    "ui.case.err.psi"
                } else {
                    "ui.case.err.gamma"
                }
            })?;
            let ok = if *psi {
                (0.0..=1.0).contains(&v)
            } else {
                v.is_finite() && v >= 0.0
            };
            if !ok {
                return Err(if *psi {
                    "ui.case.err.psi"
                } else {
                    "ui.case.err.gamma"
                });
            }
            out[i] = Some(v);
        }
        Ok(out)
    }

    /// Keeps only what fits `nature`: a category of another nature and the reversing flag of a
    /// case that is not variable are dropped.
    pub(crate) fn fit(&mut self, nature: LoadNature) {
        if self.category.is_some_and(|c| c.nature() != nature) {
            self.category = None;
        }
        if nature != LoadNature::Variable {
            self.reverses = false;
        }
        if !matches!(nature, LoadNature::Variable | LoadNature::Wind) {
            self.group.clear();
        }
    }

    /// The exclusive group as the commands take it: a name without spaces, or none.
    fn group(&self) -> Option<String> {
        let g = self.group.split_whitespace().collect::<Vec<_>>().join("-");
        (!g.is_empty()).then_some(g)
    }

    /// `create_load_case` for a new case `id` of `nature` with these fields.
    pub(crate) fn create(&self, id: &str, nature: LoadNature) -> Result<Command, &'static str> {
        let mut f = self.clone();
        f.fit(nature);
        let [gamma, gamma_fav, psi0, psi1, psi2] = f.values()?;
        Ok(Command::CreateLoadCase {
            id: id.to_string(),
            nature,
            description: String::new(),
            category: f.category,
            gamma,
            gamma_fav,
            psi0,
            psi1,
            psi2,
            reverses_permanent: f.reverses,
            exclusive_group: f.group(),
        })
    }

    /// `update_load_case` taking `before` to these fields (emptied fields cleared), or `None`
    /// when nothing changed.
    pub(crate) fn update(&self, before: &LoadCase) -> Result<Option<Command>, &'static str> {
        let mut f = self.clone();
        f.fit(before.nature);
        let now = f.values()?;
        let was = [
            before.gamma,
            before.gamma_fav,
            before.psi0,
            before.psi1,
            before.psi2,
        ];
        let mut clear = vec![];
        let mut set: [Option<f64>; 5] = [None; 5];
        for (i, (field, _, _)) in OVERRIDES.iter().enumerate() {
            match (was[i], now[i]) {
                (Some(_), None) => clear.push(*field),
                (a, Some(b)) if a != Some(b) => set[i] = Some(b),
                _ => {}
            }
        }
        let mut category = None;
        match (before.category, f.category) {
            (Some(_), None) => clear.insert(0, LoadCaseField::Category),
            (a, Some(b)) if a != Some(b) => category = Some(b),
            _ => {}
        }
        let reverses_permanent = (f.reverses != before.reverses_permanent).then_some(f.reverses);
        let mut exclusive_group = None;
        match (&before.exclusive_group, f.group()) {
            (Some(_), None) => clear.push(LoadCaseField::ExclusiveGroup),
            (a, Some(b)) if a.as_ref() != Some(&b) => exclusive_group = Some(b),
            _ => {}
        }
        if category.is_none()
            && exclusive_group.is_none()
            && clear.is_empty()
            && set.iter().all(Option::is_none)
            && reverses_permanent.is_none()
        {
            return Ok(None);
        }
        let [gamma, gamma_fav, psi0, psi1, psi2] = set;
        Ok(Some(Command::UpdateLoadCase {
            id: before.id.clone(),
            description: None,
            category,
            gamma,
            gamma_fav,
            psi0,
            psi1,
            psi2,
            reverses_permanent,
            exclusive_group,
            clear,
        }))
    }
}

/// Category, overrides and the reversing flag of a case of `nature` (NBR 8681 workspace). The
/// overrides start collapsed; `salt` keeps two forms apart.
pub(crate) fn case_fields_ui(
    ui: &mut Ui,
    f: &mut CaseFields,
    nature: LoadNature,
    l: Locale,
    salt: &str,
) {
    let t = |k: &str| tr(l, k);
    f.fit(nature);
    let cats: Vec<LoadCategory> = LoadCategory::of(nature).collect();
    if !cats.is_empty() {
        dialog::field(ui, &t("ui.case.category"), None, |ui| {
            egui::ComboBox::from_id_salt((salt, "category"))
                .width(280.0)
                .selected_text(t(&category_key(f.category)))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut f.category, None, t(&category_key(None)));
                    for c in cats {
                        ui.selectable_value(&mut f.category, Some(c), t(&category_key(Some(c))));
                    }
                });
        });
    }
    let hint = t("ui.case.table");
    egui::CollapsingHeader::new(t("ui.case.overrides"))
        .id_salt((salt, "overrides"))
        .default_open(false)
        .show(ui, |ui| {
            for (i, (_, label, _)) in OVERRIDES.iter().enumerate() {
                dialog::field(ui, label, None, |ui| {
                    ui.add_sized(
                        [96.0, crate::theme::space::FIELD],
                        egui::TextEdit::singleline(&mut f.overrides[i]).hint_text(&hint),
                    );
                });
            }
        });
    if nature == LoadNature::Variable {
        ui.checkbox(&mut f.reverses, t("load_category.reverses"));
    }
    if matches!(nature, LoadNature::Variable | LoadNature::Wind) {
        dialog::field(ui, &t("load_case.exclusive_group"), None, |ui| {
            ui.add_sized(
                [96.0, crate::theme::space::FIELD],
                egui::TextEdit::singleline(&mut f.group),
            )
            .on_hover_text(t("ui.case.exclusive_hint"));
        });
    }
    if let Err(k) = f.values() {
        let tk = crate::theme::of(ui);
        ui.label(RichText::new(t(k)).small().color(tk.error));
    }
}

/// The open Edit load case dialog.
#[derive(Debug, Clone, Default)]
pub(crate) struct CaseEditForm {
    /// The case being edited (`None`: closed).
    pub case: Option<String>,
    pub fields: CaseFields,
}

/// The open combination settings dialog: the settings being edited.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ComboForm {
    pub open: bool,
    pub settings: Nbr8681Settings,
}

/// The fields of `after` that differ from `before`.
pub(crate) fn settings_patch(before: Nbr8681Settings, after: Nbr8681Settings) -> Nbr8681Patch {
    Nbr8681Patch {
        approach: (after.approach != before.approach).then_some(after.approach),
        favourable_twins: (after.favourable_twins != before.favourable_twins)
            .then_some(after.favourable_twins),
        special: (after.special != before.special).then_some(after.special),
        special_companions: (after.special_companions != before.special_companions)
            .then_some(after.special_companions),
        exceptional_companions: (after.exceptional_companions != before.exceptional_companions)
            .then_some(after.exceptional_companions),
    }
}

/// The body of the combination settings dialog; `notes` are the i18n keys of the notes of the
/// combinations these settings give.
pub(crate) fn settings_ui(ui: &mut Ui, s: &mut Nbr8681Settings, notes: &[&str], l: Locale) {
    let t = |k: &str| tr(l, k);
    dialog::field(ui, &t("combo.approach"), None, |ui| {
        ui.vertical(|ui| {
            for a in [Approach::Separated, Approach::Grouped] {
                ui.radio_value(&mut s.approach, a, t(approach_key(a)));
            }
        });
    });
    dialog::field(ui, &t("combo.twins"), None, |ui| {
        egui::ComboBox::from_id_salt("combo-twins")
            .width(280.0)
            .selected_text(t(twins_key(s.favourable_twins)))
            .show_ui(ui, |ui| {
                for v in [TwinRule::Auto, TwinRule::All] {
                    ui.selectable_value(&mut s.favourable_twins, v, t(twins_key(v)));
                }
            });
    });
    dialog::field(ui, "", None, |ui| {
        ui.checkbox(&mut s.special, t("combo.special"));
    });
    dialog::field(ui, &t("combo.special_companions"), None, |ui| {
        egui::ComboBox::from_id_salt("combo-special-companions")
            .width(280.0)
            .selected_text(t(special_companions_key(s.special_companions)))
            .show_ui(ui, |ui| {
                for v in [SpecialCompanions::Psi0, SpecialCompanions::Psi2] {
                    ui.selectable_value(&mut s.special_companions, v, t(special_companions_key(v)));
                }
            });
    });
    dialog::field(ui, &t("combo.exc_companions"), None, |ui| {
        egui::ComboBox::from_id_salt("combo-exc-companions")
            .width(280.0)
            .selected_text(t(exceptional_companions_key(s.exceptional_companions)))
            .show_ui(ui, |ui| {
                for v in [
                    ExceptionalCompanions::Psi2,
                    ExceptionalCompanions::Psi0,
                    ExceptionalCompanions::Fire,
                ] {
                    ui.selectable_value(
                        &mut s.exceptional_companions,
                        v,
                        t(exceptional_companions_key(v)),
                    );
                }
            });
    });
    notes_ui(ui, notes, l);
}

/// Notes of the combinations, in the muted style of the assumptions under the checks.
pub(crate) fn notes_ui(ui: &mut Ui, notes: &[&str], l: Locale) {
    if notes.is_empty() {
        return;
    }
    let tk = crate::theme::of(ui);
    ui.add_space(6.0);
    ui.label(
        RichText::new(tr(l, "report.assumptions"))
            .small()
            .strong()
            .color(tk.text_weak),
    );
    for n in notes {
        ui.add(
            egui::Label::new(
                RichText::new(format!("• {}", tr(l, n)))
                    .small()
                    .color(tk.text_weak),
            )
            .wrap(),
        );
    }
}

impl StructureApp {
    /// The project's environment combines its load cases by the NBR 8681 engine: load case
    /// categories and the combination settings apply.
    pub(crate) fn nbr8681(&self) -> bool {
        self.ws().combinations_engine == "nbr8681"
    }

    pub(crate) fn open_case_edit(&mut self, id: &str) {
        let Some(c) = self
            .session
            .as_ref()
            .and_then(|s| s.model().load_cases.get(id))
        else {
            return;
        };
        self.case_form = CaseEditForm {
            case: Some(c.id.clone()),
            fields: CaseFields::of(c),
        };
    }

    pub(crate) fn open_combo_settings(&mut self) {
        let Some(s) = &self.session else { return };
        if !self.nbr8681() {
            let msg = tr(self.locale, "ui.combo.only_nbr");
            self.info(msg);
            return;
        }
        self.combo_form = ComboForm {
            open: true,
            settings: s.model().combination_settings.nbr8681,
        };
    }

    pub(crate) fn case_edit_window(&mut self, ctx: &egui::Context) {
        let Some(id) = self.case_form.case.clone() else {
            return;
        };
        let Some(before) = self
            .session
            .as_ref()
            .and_then(|s| s.model().load_cases.get(&id).cloned())
        else {
            self.case_form.case = None;
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let title = tra(l, "ui.case.edit_title", &[("case", &id)]);
        let subtitle = tr(l, &format!("ui.nature.{}", before.nature.id()));
        let spec = Spec {
            id: "case-dialog",
            title: &title,
            subtitle: &subtitle,
            width: 480.0,
            modal: true,
        };
        let f = &mut self.case_form.fields;
        let choice = dialog::show(ctx, &spec, |ui| {
            case_fields_ui(ui, f, before.nature, l, "case-edit");
            Footer {
                primary: t("ui.ok"),
                ready: f.values().map(|_| ()).map_err(t),
                note: None,
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });
        match choice {
            Choice::Cancel => self.case_form.case = None,
            Choice::Primary => match self.case_form.fields.update(&before) {
                Ok(None) => self.case_form.case = None,
                Ok(Some(cmd)) => {
                    let intent = tra(l, "ui.intent.case_edit", &[("case", &id)]);
                    if self.run(&intent, vec![cmd]) {
                        self.case_form.case = None;
                    }
                }
                Err(_) => {}
            },
            Choice::Stay => {}
        }
    }

    pub(crate) fn combo_window(&mut self, ctx: &egui::Context) {
        if !self.combo_form.open {
            return;
        }
        let Some(s) = &self.session else {
            self.combo_form.open = false;
            return;
        };
        let before = s.model().combination_settings.nbr8681;
        let cases: Vec<LoadCase> = s.model().load_cases.values().cloned().collect();
        let ws = s.workspace();
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let title = t("ui.combo.title");
        let subtitle = t("ui.combo.subtitle");
        let spec = Spec {
            id: "combo-dialog",
            title: &title,
            subtitle: &subtitle,
            width: 520.0,
            modal: true,
        };
        let f = &mut self.combo_form;
        let choice = dialog::show(ctx, &spec, |ui| {
            // the notes of the combinations these settings would give
            let settings = app_api::core_bim::CombinationSettings {
                nbr8681: f.settings,
            };
            let notes = ws.combination_notes(&cases, &settings);
            settings_ui(ui, &mut f.settings, &notes, l);
            Footer {
                primary: t("ui.ok"),
                ready: Ok(()),
                note: None,
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });
        match choice {
            Choice::Cancel => self.combo_form.open = false,
            Choice::Primary => {
                let patch = settings_patch(before, self.combo_form.settings);
                // nothing changed: just close
                let done = patch.is_empty()
                    || self.run(
                        &t("ui.intent.combo_settings"),
                        vec![Command::SetCombinationSettings { nbr8681: patch }],
                    );
                if done {
                    self.combo_form.open = false;
                }
            }
            Choice::Stay => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(nature: LoadNature) -> LoadCase {
        LoadCase::new("Q9", nature, "")
    }

    /// Draws `add` in a headless frame (no window), twice so collapsed state settles.
    fn draw(mut add: impl FnMut(&mut Ui)) {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| add(ui));
            // no renderer: the font atlas uploads are dropped
            out.textures_delta.clear();
        }
    }

    #[test]
    fn the_case_fields_draw_for_every_nature_and_locale() {
        for l in Locale::ALL {
            for n in [
                LoadNature::Permanent,
                LoadNature::Variable,
                LoadNature::Wind,
                LoadNature::Accidental,
            ] {
                let mut f = CaseFields {
                    category: Some(LoadCategory::Residential),
                    overrides: [
                        "x".into(),
                        String::new(),
                        String::new(),
                        "2".into(),
                        "".into(),
                    ],
                    reverses: true,
                    group: "wind".into(),
                };
                draw(|ui| case_fields_ui(ui, &mut f, n, l, "t"));
                // what does not fit the nature is dropped
                assert_eq!(f.category.is_some(), n == LoadNature::Variable);
                assert_eq!(f.reverses, n == LoadNature::Variable);
                assert_eq!(
                    f.group.is_empty(),
                    !matches!(n, LoadNature::Variable | LoadNature::Wind)
                );
            }
        }
    }

    #[test]
    fn the_settings_dialog_body_draws() {
        for l in Locale::ALL {
            for approach in [Approach::Separated, Approach::Grouped] {
                let mut s = Nbr8681Settings {
                    approach,
                    ..Default::default()
                };
                draw(|ui| settings_ui(ui, &mut s, &["note.nbr8681_special_psi0"], l));
                assert_eq!(s.approach, approach);
            }
        }
    }

    #[test]
    fn every_category_and_setting_has_a_name() {
        let mut keys: Vec<String> = LoadCategory::ALL
            .into_iter()
            .map(|c| category_key(Some(c)))
            .collect();
        keys.push(category_key(None));
        keys.extend(
            [
                approach_key(Approach::Separated),
                approach_key(Approach::Grouped),
                twins_key(TwinRule::Auto),
                twins_key(TwinRule::All),
                special_companions_key(SpecialCompanions::Psi0),
                special_companions_key(SpecialCompanions::Psi2),
                exceptional_companions_key(ExceptionalCompanions::Psi2),
                exceptional_companions_key(ExceptionalCompanions::Psi0),
                exceptional_companions_key(ExceptionalCompanions::Fire),
                "combo.approach",
                "combo.twins",
                "combo.special",
                "combo.special_companions",
                "combo.exc_companions",
                "load_category.reverses",
            ]
            .map(String::from),
        );
        for k in keys {
            for l in Locale::ALL {
                assert_ne!(app_api::i18n::tr(l, &k, &[]), k, "{} {k}", l.tag());
            }
        }
        assert_eq!(
            app_api::i18n::tr(Locale::PtBr, "load_category.self_weight_steel", &[]),
            "Peso próprio de estruturas metálicas"
        );
    }

    #[test]
    fn overrides_parse_with_either_decimal_mark_and_check_ranges() {
        let mut f = CaseFields::default();
        f.overrides[0] = "1,35".into();
        f.overrides[4] = " 0.8 ".into();
        assert_eq!(f.values(), Ok([Some(1.35), None, None, None, Some(0.8)]));
        f.overrides[3] = "1.2".into();
        assert_eq!(f.values(), Err("ui.case.err.psi"));
        f.overrides[3].clear();
        f.overrides[1] = "-1".into();
        assert_eq!(f.values(), Err("ui.case.err.gamma"));
        f.overrides[1] = "abc".into();
        assert_eq!(f.values(), Err("ui.case.err.gamma"));
    }

    #[test]
    fn a_new_case_carries_its_category_and_overrides() {
        let f = CaseFields {
            category: Some(LoadCategory::Storage),
            overrides: [
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                "0.8".into(),
            ],
            reverses: true,
            group: " tank 1 ".into(),
        };
        let Command::CreateLoadCase {
            category,
            psi2,
            reverses_permanent,
            gamma,
            exclusive_group,
            ..
        } = f.create("Q2", LoadNature::Variable).unwrap()
        else {
            panic!()
        };
        assert_eq!(category, Some(LoadCategory::Storage));
        assert_eq!((psi2, gamma, reverses_permanent), (Some(0.8), None, true));
        assert_eq!(exclusive_group.as_deref(), Some("tank-1"));
        // a permanent case does not take a variable category nor the reversing flag
        let Command::CreateLoadCase {
            category,
            reverses_permanent,
            ..
        } = f.create("G2", LoadNature::Permanent).unwrap()
        else {
            panic!()
        };
        assert_eq!((category, reverses_permanent), (None, false));
    }

    #[test]
    fn an_edit_sends_only_what_changed_and_clears_emptied_fields() {
        let mut before = case(LoadNature::Variable);
        before.category = Some(LoadCategory::Commercial);
        before.psi2 = Some(0.5);
        before.gamma = Some(1.6);
        before.exclusive_group = Some("tank".into());
        let f = CaseFields::of(&before);
        assert_eq!(f.update(&before), Ok(None));
        let mut f2 = f.clone();
        f2.overrides[4].clear(); // ψ2 back to the table
        f2.overrides[2] = "0.6".into(); // new ψ0
        f2.category = None;
        f2.group.clear();
        let cmd = f2.update(&before).unwrap().unwrap();
        let Command::UpdateLoadCase {
            id,
            category,
            gamma,
            psi0,
            psi2,
            clear,
            reverses_permanent,
            ..
        } = cmd.clone()
        else {
            panic!()
        };
        assert_eq!(id, "Q9");
        assert_eq!((category, gamma, psi0, psi2), (None, None, Some(0.6), None));
        assert_eq!(
            clear,
            [
                LoadCaseField::Category,
                LoadCaseField::Psi2,
                LoadCaseField::ExclusiveGroup
            ]
        );
        assert_eq!(reverses_permanent, None);
        // the command applies
        let mut s = Session::new("t", "pt-BR");
        let ctx = ExecContext::local_human(app_api::core_bim::Origin::Gui, "t");
        let create = f.create(&before.id, before.nature).unwrap();
        s.execute(&[create], &ctx).unwrap();
        s.execute(&[cmd], &ctx).unwrap();
        let after = &s.model().load_cases["Q9"];
        assert_eq!(after.category, None);
        assert_eq!(
            (after.psi0, after.psi2, after.gamma),
            (Some(0.6), None, Some(1.6))
        );
    }

    #[test]
    fn settings_send_only_the_changed_fields() {
        let before = Nbr8681Settings::default();
        assert!(settings_patch(before, before).is_empty());
        let after = Nbr8681Settings {
            approach: Approach::Grouped,
            special: true,
            ..before
        };
        let p = settings_patch(before, after);
        assert_eq!(p.approach, Some(Approach::Grouped));
        assert_eq!(p.special, Some(true));
        assert_eq!(
            (
                p.favourable_twins,
                p.special_companions,
                p.exceptional_companions
            ),
            (None, None, None)
        );
        assert_eq!(p.apply(before), after);
    }
}
