use super::*;

impl StructureApp {
    pub(crate) fn welcome(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.12);
            let logo = self.logo.get_or_insert_with(|| {
                let icon = app_icon();
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [icon.width as usize, icon.height as usize],
                    &icon.rgba,
                );
                ui.ctx()
                    .load_texture("app-logo", image, egui::TextureOptions::LINEAR)
            });
            ui.add(egui::Image::new(&*logo).fit_to_exact_size(egui::vec2(128.0, 128.0)));
            ui.heading(RichText::new("StructureCraft").size(34.0).strong());
            ui.label(tr(self.locale, "ui.welcome.tagline"));
            // The start page only starts things: the region belongs to the project, so it is
            // chosen in the new-project dialog (its default lives in the preferences).
            ui.add_space(24.0);
            let big = |ui: &mut Ui, s: String| {
                ui.add_sized(
                    [260.0, 34.0],
                    egui::Button::new(RichText::new(s).size(16.0)),
                )
                .clicked()
            };
            if big(ui, tr(self.locale, "ui.action.new")) {
                self.new_form.open = true;
                self.new_form.focus = true;
            }
            if big(ui, tr(self.locale, "ui.action.open")) {
                self.action_open();
            }
            if big(ui, tr(self.locale, "ui.action.example")) {
                self.action_example();
            }
            if !self.recent.is_empty() {
                ui.add_space(20.0);
                ui.label(RichText::new(tr(self.locale, "ui.menu.recent")).strong());
                ui.add_space(4.0);
                for p in self.recent.clone() {
                    // the file name is the link; its folder sits under it in the weak colour
                    let name = p
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| p.display().to_string());
                    let dir = p
                        .parent()
                        .map(|d| d.display().to_string())
                        .unwrap_or_default();
                    if ui
                        .link(RichText::new(&name).strong())
                        .on_hover_text(p.display().to_string())
                        .clicked()
                    {
                        self.open_path(&p);
                    }
                    ui.weak(RichText::new(&dir).small());
                    ui.add_space(4.0);
                }
            }
            ui.add_space(16.0);
            ui.weak(tr(self.locale, "ui.welcome.drop"));
        });
    }

    /// Options of the active placement tool: material and section, and what to click next.
    pub(crate) fn tool_strip(&mut self, ui: &mut Ui) {
        let ws = self.ws();
        let Tool::Place(kind) = self.tool else { return };
        let l = self.locale;
        ui.horizontal(|ui| {
            let kind_key = match kind {
                MemberKind::Beam => "ui.kind.beam",
                MemberKind::Column => "ui.kind.column",
                MemberKind::Brace => "ui.kind.brace",
            };
            let f = &mut self.member_form;
            // the material came with the command (Steel or Concrete tab): shown, not switched
            let family_key = match f.family {
                MaterialFamily::Steel => "ui.form.steel",
                MaterialFamily::Concrete => "ui.form.concrete",
            };
            ui.label(
                RichText::new(format!("{} · {}", tr(l, kind_key), tr(l, family_key)))
                    .strong()
                    .color(crate::theme::of(ui).tool),
            );
            ui.separator();
            match f.family {
                MaterialFamily::Steel => {
                    egui::ComboBox::from_id_salt("ts-grade")
                        .selected_text(&f.steel_grade)
                        .show_ui(ui, |ui| {
                            for g in ws.steel_grades.iter().copied() {
                                ui.selectable_value(&mut f.steel_grade, g.to_string(), g);
                            }
                        });
                    egui::ComboBox::from_id_salt("ts-profile")
                        .selected_text(&f.profile)
                        .show_ui(ui, |ui| {
                            for d in ws.profiles() {
                                ui.selectable_value(&mut f.profile, d.to_string(), d);
                            }
                        });
                }
                MaterialFamily::Concrete => {
                    egui::ComboBox::from_id_salt("ts-class")
                        .selected_text(&f.concrete_class)
                        .show_ui(ui, |ui| {
                            for c in ws.concrete_classes {
                                ui.selectable_value(&mut f.concrete_class, c.to_string(), *c);
                            }
                        });
                    ui.add(
                        egui::DragValue::new(&mut f.b_cm)
                            .range(5.0..=300.0)
                            .suffix(" cm"),
                    );
                    ui.label("×");
                    ui.add(
                        egui::DragValue::new(&mut f.h_cm)
                            .range(5.0..=300.0)
                            .suffix(" cm"),
                    );
                }
            }
            ui.separator();
            let f = &mut self.member_form;
            ui.label(tr(l, "ui.props.rotation"));
            ui.add(
                egui::DragValue::new(&mut f.rotation)
                    .range(0.0..=359.9)
                    .speed(1.0)
                    .suffix("°"),
            );
            for q in [0.0, 90.0] {
                if ui
                    .selectable_label(f.rotation == q, format!("{q:.0}°"))
                    .clicked()
                {
                    f.rotation = q;
                }
            }
            ui.checkbox(&mut f.pinned, tr(l, "ui.form.pinned"));
            ui.separator();
            let hint = match (kind, self.pending.is_some()) {
                (MemberKind::Column, _) if matches!(self.view_kind, ViewKind::Plan(_)) => {
                    "ui.tool.hint_column"
                }
                (_, false) => "ui.tool.hint_start",
                (_, true) => "ui.tool.hint_end",
            };
            ui.weak(tr(l, hint));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr(l, "ui.tool.finish")).clicked() {
                    self.tool = Tool::Select;
                    self.pending = None;
                }
            });
        });
    }

    /// Status bar, in fixed zones: the last message (click for the log) · the active tool and
    /// its next step · the pointer coordinates — and on the right, clickable chips: revision,
    /// proposals, checks, hidden elements, units and the workspace.
    pub(crate) fn status_bar(&mut self, ui: &mut Ui) {
        let l = self.locale;
        let t = crate::theme::of(ui);
        let ctx = ui.ctx().clone();
        let mut act: Option<Action> = None;
        ui.horizontal(|ui| {
            ui.set_min_height(crate::theme::space::ROW);
            // message: info fades after 8 s, errors stay until the next message
            let shown = self
                .status
                .as_ref()
                .filter(|st| st.error || st.at.elapsed() < Duration::from_secs(8));
            let r = match shown {
                Some(st) => {
                    let col = if st.error { t.error } else { t.ok };
                    ui.add(
                        egui::Label::new(RichText::new(&st.text).color(col))
                            .truncate()
                            .sense(egui::Sense::click()),
                    )
                }
                None => ui.add(
                    egui::Label::new(RichText::new(tr(l, "ui.status.ready")).color(t.text_weak))
                        .sense(egui::Sense::click()),
                ),
            };
            let r = r.on_hover_text(tr(l, "ui.status.log_hint"));
            egui::Popup::menu(&r).show(|ui| {
                ui.set_min_width(360.0);
                if self.log.is_empty() {
                    ui.weak(tr(l, "ui.status.log_empty"));
                }
                for st in self.log.iter().rev() {
                    let col = if st.error { t.error } else { t.text };
                    ui.label(RichText::new(&st.text).color(col));
                }
            });
            if let Tool::Place(kind) = self.tool {
                let kind_key = match kind {
                    MemberKind::Beam => "ui.kind.beam",
                    MemberKind::Column => "ui.kind.column",
                    MemberKind::Brace => "ui.kind.brace",
                };
                let step = if self.pending.is_some() {
                    "ui.status.second_point"
                } else {
                    "ui.status.first_point"
                };
                ui.separator();
                ui.label(
                    RichText::new(format!("{}: {}", tr(l, kind_key), tr(l, step))).color(t.tool),
                );
            }
            if let Some(p) = self.hover {
                let f = self.fmt();
                ui.separator();
                ui.monospace(format!(
                    "x {}  y {}  z {}",
                    f.quantity(Quantity::Length, p[0]),
                    f.quantity(Quantity::Length, p[1]),
                    f.quantity(Quantity::Length, p[2])
                ));
            }
            if let Some(tok) = &self.ghost {
                ui.separator();
                ui.colored_label(t.agent, tra(l, "ui.status.previewing", &[("token", tok)]));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let Some(s) = &self.session else { return };
                ui.label(RichText::new(tr(l, s.workspace().name_key)).color(t.text_weak));
                let units = match self.units {
                    UnitSystem::SiKn => "SI",
                    UnitSystem::MksTf => "MKS",
                    UnitSystem::Imperial => "ft·kip",
                };
                let r = chip(ui, units, t.text).on_hover_text(tr(l, "ui.settings.units"));
                egui::Popup::menu(&r).show(|ui| {
                    for u in [UnitSystem::SiKn, UnitSystem::MksTf, UnitSystem::Imperial] {
                        let a = Action::Units(u);
                        let title = commands::get(&a).map(|c| c.title(l)).unwrap_or_default();
                        if ui.radio(self.units == u, title).clicked() {
                            act = Some(a);
                            ui.close();
                        }
                    }
                });
                if !self.hidden.is_empty() {
                    let n = self.hidden.len().to_string();
                    let text = tra(l, "ui.status.hidden", &[("n", &n)]);
                    let tip = commands::get(&Action::ShowAll)
                        .map(|c| c.title(l))
                        .unwrap_or_default();
                    if chip(ui, &text, t.warn).on_hover_text(tip).clicked() {
                        act = Some(Action::ShowAll);
                    }
                }
                if !self.checks.is_empty() {
                    let fails = self
                        .checks
                        .iter()
                        .filter(|c| c.status == CheckStatus::Fail)
                        .count();
                    let (text, col) = if fails > 0 {
                        let n = fails.to_string();
                        (tra(l, "ui.status.fails", &[("n", &n)]), t.error)
                    } else {
                        // checks that did not run (sections a code does not cover) are not OK
                        let unchecked = self
                            .checks
                            .iter()
                            .filter(|c| c.check == "check.not_covered")
                            .count();
                        let n = (self.checks.len() - unchecked).to_string();
                        if unchecked > 0 {
                            let u = unchecked.to_string();
                            (
                                tra(l, "ui.status.checks_ok_unchecked", &[("n", &n), ("u", &u)]),
                                t.warn,
                            )
                        } else {
                            (tra(l, "ui.status.checks_ok", &[("n", &n)]), t.ok)
                        }
                    };
                    if chip(ui, &text, col).clicked() {
                        act = Some(Action::ShowChecks(None));
                    }
                }
                let n = s.proposals().len();
                if n > 0 {
                    let text = tra(l, "ui.status.proposals", &[("n", &n.to_string())]);
                    if chip(ui, &text, t.agent).clicked() {
                        act = Some(Action::ShowProposals);
                    }
                }
                let file = s
                    .path()
                    .and_then(|p| p.file_name())
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_else(|| tr(l, "ui.status.unsaved"));
                let full = s
                    .path()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                ui.label(
                    RichText::new(format!("{file} · rev {}", s.model().revision))
                        .color(t.text_weak),
                )
                .on_hover_text(full);
            });
        });
        if let Some(a) = act {
            self.dispatch(&ctx, a);
        }
    }
}

/// A small clickable label with a tinted ground (status bar).
fn chip(ui: &mut Ui, text: &str, color: egui::Color32) -> egui::Response {
    let t = crate::theme::of(ui);
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        egui::TextStyle::Small.resolve(ui.style()),
        color,
    );
    let size = galley.size() + egui::vec2(14.0, 6.0);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    let fill = if r.hovered() { t.border } else { t.bg_faint };
    ui.painter().rect_filled(rect, 9.0, fill);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}
