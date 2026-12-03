use super::*;

impl StructureApp {
    pub(crate) fn checks_tab(&mut self, ui: &mut Ui) {
        let ws = self.ws();
        if ws.codes.is_empty() {
            ui.colored_label(crate::theme::of(ui).warn, tr(self.locale, "ui.ws.none"));
            ui.weak(format!(
                "{}: {}",
                tr(self.locale, "ui.ws.planned"),
                ws.planned.join(", ")
            ));
            return;
        }
        if self.checks.is_empty() {
            ui.weak(tr(self.locale, "ui.checks.none"));
            return;
        }
        ui.horizontal(|ui| {
            let all = tr(self.locale, "ui.checks.all");
            ui.selectable_value(&mut self.checks_filter, None, all);
            let codes = self
                .session
                .as_ref()
                .map(|s| s.active_codes())
                .unwrap_or_default();
            for id in codes {
                let alias = id.split(':').next().unwrap_or(id);
                ui.selectable_value(&mut self.checks_filter, Some(alias), alias.to_uppercase());
            }
            ui.separator();
            ui.selectable_value(&mut self.ratio_filter, 0, tr(self.locale, "ui.checks.all"));
            ui.selectable_value(&mut self.ratio_filter, 1, tr(self.locale, "ui.checks.near"));
            ui.selectable_value(
                &mut self.ratio_filter,
                2,
                tr(self.locale, "ui.checks.failing"),
            );
            ui.separator();
            ui.weak(tr(self.locale, "ui.checks.click_hint"));
        });
        let f = self.fmt();
        let mut clicked = None;
        egui::Grid::new("checks")
            .striped(true)
            .num_columns(8)
            .spacing([14.0, 4.0])
            .show(ui, |ui| {
                for h in [
                    "report.element",
                    "report.check",
                    "report.demand",
                    "report.capacity",
                    "report.utilization",
                    "report.status",
                    "report.clause",
                    "ui.checks.combination",
                ] {
                    ui.label(RichText::new(tr(self.locale, h)).strong());
                }
                ui.end_row();
                let filter = self.checks_filter;
                let ratio = self.ratio_filter;
                let mut rows: Vec<_> = self
                    .checks
                    .iter()
                    .filter(|c| filter.is_none_or(|f| c.code.starts_with(f)))
                    .filter(|c| match ratio {
                        1 => c.utilization > 0.9,
                        2 => c.status == CheckStatus::Fail,
                        _ => true,
                    })
                    .cloned()
                    .collect();
                rows.sort_by(|a, b| b.utilization.total_cmp(&a.utilization));
                for c in rows {
                    let r = ui.selectable_label(self.selected == Some(c.element), &c.element_label);
                    if r.clicked() {
                        clicked = Some(c.element);
                    }
                    r.context_menu(|ui| self.check_menu(ui, c.element, &c.code, &c.check));
                    let r = ui.link(tr(self.locale, &c.check));
                    if r.clicked() {
                        self.report_check = Some((c.element, c.code.clone(), c.check.clone()));
                        clicked = Some(c.element);
                    }
                    r.context_menu(|ui| self.check_menu(ui, c.element, &c.code, &c.check));
                    if c.status == CheckStatus::NotApplicable && c.combination.is_empty() {
                        // not checked (a section the code does not cover): no numbers
                        ui.weak("—");
                        ui.weak("—");
                        ui.weak("—");
                    } else {
                        ui.label(f.quantity(c.quantity, c.demand));
                        ui.label(f.quantity(c.quantity, c.capacity));
                        ratio_bar(ui, c.utilization, 90.0);
                    }
                    let (k, col) = match c.status {
                        CheckStatus::Pass => ("status.pass", crate::theme::of(ui).ok),
                        CheckStatus::Fail => ("status.fail", crate::theme::of(ui).error),
                        CheckStatus::NotApplicable => ("status.na", crate::theme::of(ui).text_weak),
                    };
                    ui.label(RichText::new(tr(self.locale, k)).color(col).strong());
                    ui.label(format!("{} {}", c.code.to_uppercase(), c.clause));
                    ui.label(&c.combination);
                    ui.end_row();
                }
            });
        let notes: BTreeSet<_> = self
            .checks
            .iter()
            .flat_map(|c| c.notes.iter().cloned())
            .collect();
        if !notes.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(tr(self.locale, "report.assumptions")).strong());
            for n in notes {
                ui.label(format!("• {}", tr(self.locale, &n)));
            }
        }
        if clicked.is_some() {
            self.select(clicked, false);
        }
    }

    pub(crate) fn analysis_tab(&mut self, ui: &mut Ui) {
        let f = self.fmt();
        // the simplifications behind the combinations (NBR 8681 categories and settings)
        let notes = self
            .session
            .as_ref()
            .map(|s| s.combination_notes())
            .unwrap_or_default();
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let res = s.analyze().clone();
        let m = s.model().clone();
        ui.weak(format!(
            "{}: {}",
            tr(self.locale, "ui.ws.combinations"),
            self.ws().combinations_name
        ));
        ui.weak(tra(
            self.locale,
            "ui.analysis.header",
            &[
                ("solver", &res.solver),
                ("rev", &res.model_revision.to_string()),
            ],
        ));
        for w in &res.warnings {
            ui.colored_label(crate::theme::of(ui).warn, w.to_string());
        }
        crate::app::windows::cases::notes_ui(ui, &notes, self.locale);
        let mut clicked = None;
        egui::Grid::new("analysis")
            .striped(true)
            .num_columns(9)
            .spacing([14.0, 4.0])
            .show(ui, |ui| {
                for h in [
                    "report.element",
                    "ui.checks.combination",
                    "ui.analysis.n",
                    "ui.analysis.v",
                    "ui.analysis.m_pos",
                    "ui.analysis.m_neg",
                    "ui.analysis.m_minor",
                    "ui.analysis.deflection",
                    "ui.props.length",
                ] {
                    ui.label(RichText::new(tr(self.locale, h)).strong());
                }
                ui.end_row();
                for r in &res.members {
                    let label = m
                        .elements
                        .get(&r.element)
                        .map(|e| e.label())
                        .unwrap_or_else(|| r.element.short());
                    if ui
                        .selectable_label(self.selected == Some(r.element), label)
                        .clicked()
                    {
                        clicked = Some(r.element);
                    }
                    ui.label(&r.combination);
                    ui.label(f.quantity(Quantity::Force, r.n));
                    ui.label(f.quantity(Quantity::Force, r.shear()));
                    ui.label(f.quantity(Quantity::Moment, r.m_pos));
                    ui.label(f.quantity(Quantity::Moment, r.m_neg));
                    ui.label(f.quantity(Quantity::Moment, r.m_minor));
                    ui.label(f.quantity(Quantity::Deflection, r.deflection));
                    ui.label(f.quantity(Quantity::Length, r.length));
                    ui.end_row();
                }
            });
        if clicked.is_some() {
            self.select(clicked, false);
        }
    }

    pub(crate) fn issues_tab(&mut self, ui: &mut Ui) {
        let Some(s) = &self.session else { return };
        let issues = s.validate();
        if issues.is_empty() {
            ui.label(RichText::new(tr(self.locale, "issue.none")).color(crate::theme::of(ui).ok));
            return;
        }
        let m = s.model();
        let t = crate::theme::of(ui);
        let rows: Vec<(String, egui::Color32, Option<Id>)> = issues
            .iter()
            .map(|i| {
                let args: Vec<(&str, &str)> = i
                    .args
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                let col = match i.severity {
                    Severity::Error => t.error,
                    Severity::Warning => t.warn,
                };
                let target = i.entity.filter(|id| m.elements.contains_key(id));
                (app_api::i18n::tr(self.locale, &i.code, &args), col, target)
            })
            .collect();
        let mut clicked = None;
        for (text, col, target) in rows {
            let r = ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 14.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.0, col);
                ui.add(
                    egui::Label::new(RichText::new(&text).color(col)).sense(egui::Sense::click()),
                )
            });
            let r = r.inner;
            if r.clicked() {
                clicked = target;
            }
            r.context_menu(|ui| self.issue_menu(ui, target, &text));
        }
        if clicked.is_some() {
            self.select(clicked, false);
            self.fit_selection();
        }
    }

    pub(crate) fn history_tab(&mut self, ui: &mut Ui) {
        let Some(s) = &self.session else { return };
        let now = now_ms();
        egui::Grid::new("journal")
            .striped(true)
            .num_columns(6)
            .spacing([14.0, 4.0])
            .show(ui, |ui| {
                for h in [
                    "ui.history.when",
                    "ui.history.author",
                    "ui.history.proposed_by",
                    "ui.history.origin",
                    "ui.history.intent",
                    "ui.history.ops",
                ] {
                    ui.label(RichText::new(tr(self.locale, h)).strong());
                }
                ui.end_row();
                for tx in s.document().journal.iter().rev() {
                    let mins = now.saturating_sub(tx.meta.timestamp_ms) / 60_000;
                    let when = if mins < 1 {
                        tr(self.locale, "ui.history.now")
                    } else if mins < 60 {
                        tra(
                            self.locale,
                            "ui.history.minutes",
                            &[("n", &mins.to_string())],
                        )
                    } else if mins < 60 * 48 {
                        tra(
                            self.locale,
                            "ui.history.hours",
                            &[("n", &(mins / 60).to_string())],
                        )
                    } else {
                        tra(
                            self.locale,
                            "ui.history.days",
                            &[("n", &(mins / 1440).to_string())],
                        )
                    };
                    ui.label(when);
                    let author = tx.meta.author.to_string();
                    let col = if matches!(tx.meta.author, Author::Agent { .. }) {
                        crate::theme::of(ui).agent
                    } else {
                        ui.visuals().text_color()
                    };
                    ui.label(RichText::new(author).color(col));
                    match &tx.meta.proposed_by {
                        Some(p) => {
                            ui.label(RichText::new(p.to_string()).color(crate::theme::of(ui).agent))
                        }
                        None => ui.label("—"),
                    };
                    ui.label(format!("{:?}", tx.meta.origin));
                    let prefix = match tx.meta.kind {
                        TxKind::Normal => "",
                        TxKind::Undo { .. } => "↶ ",
                        TxKind::Redo { .. } => "↷ ",
                    };
                    ui.label(format!("{prefix}{}", tx.meta.intent));
                    ui.label(tx.ops.len().to_string());
                    ui.end_row();
                }
            });
    }

    pub(crate) fn proposals_tab(&mut self, ui: &mut Ui) {
        let Some(s) = &self.session else { return };
        let list: Vec<ProposalInfo> = s.proposals();
        if list.is_empty() {
            ui.weak(tr(self.locale, "ui.proposals.none"));
            return;
        }
        enum Act {
            Preview(String),
            Apply(String, String),
            Reject(String),
        }
        let mut act = None;
        for p in &list {
            let full = s.proposal(&p.token).cloned();
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&p.intent).strong());
                    ui.label(
                        RichText::new(format!("· {}", p.by)).color(crate::theme::of(ui).agent),
                    );
                    ui.weak(format!("· {} ops · rev {}", p.ops, p.base_revision));
                    if p.stale {
                        ui.colored_label(
                            crate::theme::of(ui).error,
                            tr(self.locale, "ui.proposals.stale"),
                        );
                    }
                });
                if let Some(full) = &full {
                    for d in &full.diff {
                        ui.monospace(d);
                    }
                    if !full.new_errors.is_empty() {
                        ui.colored_label(
                            crate::theme::of(ui).error,
                            tra(
                                self.locale,
                                "ui.proposals.errors",
                                &[("n", &full.new_errors.len().to_string())],
                            ),
                        );
                    }
                }
                ui.horizontal(|ui| {
                    let previewing = self.ghost.as_deref() == Some(p.token.as_str());
                    if ui
                        .selectable_label(
                            previewing,
                            format!("👁 {}", tr(self.locale, "ui.proposals.preview")),
                        )
                        .clicked()
                    {
                        act = Some(Act::Preview(p.token.clone()));
                    }
                    if ui
                        .add_enabled(
                            !p.stale,
                            egui::Button::new(format!(
                                "✔ {}",
                                tr(self.locale, "ui.proposals.apply")
                            )),
                        )
                        .clicked()
                    {
                        act = Some(Act::Apply(p.token.clone(), p.intent.clone()));
                    }
                    if ui
                        .button(format!("✖ {}", tr(self.locale, "ui.proposals.reject")))
                        .clicked()
                    {
                        act = Some(Act::Reject(p.token.clone()));
                    }
                    ui.weak(&p.token);
                });
            });
        }
        match act {
            Some(Act::Preview(t)) => {
                self.ghost = if self.ghost.as_deref() == Some(t.as_str()) {
                    None
                } else {
                    Some(t)
                };
            }
            Some(Act::Apply(t, intent)) => {
                let ctx = self.ctx(&intent);
                let Some(s) = self.session.as_mut() else {
                    return;
                };
                let _ = s.refresh();
                match s.commit_proposal(&t, &ctx) {
                    Ok(out) => {
                        self.ghost = None;
                        self.home.prefs.steps.proposal = true;
                        self.info(tra(
                            self.locale,
                            "ui.status.applied",
                            &[("rev", &out.revision.to_string()), ("intent", &intent)],
                        ));
                    }
                    Err(e) => self.api_error(&e),
                }
            }
            Some(Act::Reject(t)) => {
                let Some(s) = self.session.as_mut() else {
                    return;
                };
                match s.reject_proposal(&t) {
                    Ok(()) => {
                        self.home.prefs.steps.proposal = true;
                        if self.ghost.as_deref() == Some(t.as_str()) {
                            self.ghost = None;
                        }
                        self.info(tr(self.locale, "ui.status.rejected"));
                    }
                    Err(e) => self.api_error(&e),
                }
            }
            None => {}
        }
    }
}
