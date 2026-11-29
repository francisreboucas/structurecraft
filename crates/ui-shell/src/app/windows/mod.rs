use super::*;

mod forms;

impl StructureApp {
    pub(crate) fn windows(&mut self, ctx: &egui::Context) {
        self.member_window(ctx);
        self.level_window(ctx);
        self.load_window(ctx);
        self.new_window(ctx);
        self.palette_window(ctx);
        self.report_window(ctx);
        self.grid_window(ctx);
        self.help_window(ctx);
        if self.connect_open {
            self.connect_window(ctx);
        }
    }

    pub(crate) fn help_window(&mut self, ctx: &egui::Context) {
        let mut open = self.help_open;
        egui::Window::new(tr(self.locale, "ui.menu.help"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                ui.label(tr(self.locale, "ui.help.navigation"));
                ui.separator();
                ui.label(RichText::new(tr(self.locale, "ui.help.shortcuts")).strong());
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        egui::Grid::new("shortcuts")
                            .num_columns(2)
                            .striped(true)
                            .spacing([24.0, 4.0])
                            .show(ui, |ui| {
                                for s in commands::all().iter().filter(|s| !s.keys.is_empty()) {
                                    ui.label(s.title(self.locale));
                                    let keys: Vec<String> =
                                        s.keys.iter().map(|k| ctx.format_shortcut(k)).collect();
                                    ui.monospace(keys.join("  ·  "));
                                    ui.end_row();
                                }
                                ui.label(tr(self.locale, "ui.cmd.cancel"));
                                ui.monospace("Esc");
                                ui.end_row();
                            });
                    });
                ui.separator();
                ui.label(tr(self.locale, "ui.help.agents"));
                ui.separator();
                ui.hyperlink_to(
                    tr(self.locale, "ui.help.repo"),
                    "https://github.com/francisreboucas/structurecraft",
                );
                ui.weak(format!(
                    "StructureCraft {} · GPL-3.0-or-later",
                    env!("CARGO_PKG_VERSION")
                ));
            });
        self.help_open = open;
    }

    pub(crate) fn connect_window(&mut self, ctx: &egui::Context) {
        let path = self
            .session
            .as_ref()
            .and_then(|s| s.path())
            .map(|p| p.display().to_string());
        let mut open = self.connect_open;
        let mut copied = false;
        let locale = self.locale;
        let hosting = self.mcp_host.as_ref().map(|h| h.clients());
        let mut toggle: Option<bool> = None;
        egui::Window::new(tr(locale, "ui.connect.title"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                ui.label(tr(locale, "ui.help.agents"));
                let Some(path) = &path else {
                    ui.colored_label(
                        crate::theme::of(ui).warn,
                        tr(locale, "ui.connect.save_first"),
                    );
                    return;
                };
                let cmd =
                    format!("claude mcp add structurecraft -- stcad mcp \"{path}\" --mode propose");
                ui.add(
                    egui::TextEdit::multiline(&mut cmd.as_str())
                        .code_editor()
                        .desired_rows(2),
                );
                if ui.button(tr(locale, "ui.connect.copy")).clicked() {
                    ui.ctx().copy_text(cmd.clone());
                    copied = true;
                }
                ui.weak(tr(locale, "ui.connect.modes"));
                ui.separator();
                let mut on = hosting.is_some();
                if ui
                    .checkbox(&mut on, tr(locale, "ui.connect.host"))
                    .changed()
                {
                    toggle = Some(on);
                }
                ui.weak(tr(locale, "ui.connect.host_hint"));
                if let Some(n) = hosting {
                    ui.label(app_api::i18n::tr(
                        locale,
                        "ui.connect.hosting",
                        &[("count", &n.to_string())],
                    ));
                }
            });
        match (toggle, path.as_ref()) {
            (Some(true), Some(p)) => match mcp_server::host::Host::start(Path::new(p)) {
                Ok(h) => self.mcp_host = Some(h),
                Err(e) => self.error(format!("{e}")),
            },
            (Some(false), _) => self.mcp_host = None,
            _ => {}
        }
        if copied {
            self.info(tr(locale, "ui.connect.copied"));
        }
        self.connect_open = open;
    }

    /// Command palette (Ctrl+K): every registered command, searchable in either language and by
    /// regional synonyms; arrows move, Enter runs, Esc closes. Commands that cannot run now are
    /// listed (greyed, with the reason) so people learn they exist.
    pub(crate) fn palette_window(&mut self, ctx: &egui::Context) {
        if !self.palette.open {
            return;
        }
        let c = self.cmd_context();
        let hits = commands::search(&self.palette.query, self.locale, &c);
        let (up, down, enter) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.key_pressed(Key::Enter),
            )
        });
        let n = hits.len();
        if n > 0 {
            if down {
                self.palette.cursor = (self.palette.cursor + 1) % n;
            }
            if up {
                self.palette.cursor = (self.palette.cursor + n - 1) % n;
            }
        }
        self.palette.cursor = self.palette.cursor.min(n.saturating_sub(1));
        let mut chosen: Option<Action> = None;
        let mut open = true;
        let hint = tr(self.locale, "ui.palette.hint");
        let t = crate::theme::of_ctx(ctx);
        egui::Window::new(tr(self.locale, "ui.action.palette"))
            .open(&mut open)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 80.0])
            .fixed_size([520.0, 360.0])
            .show(ctx, |ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.palette.query)
                        .hint_text(hint)
                        .desired_width(f32::INFINITY),
                );
                if r.changed() {
                    self.palette.cursor = 0;
                }
                if self.palette.focus {
                    r.request_focus();
                    self.palette.focus = false;
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (k, s) in hits.iter().enumerate() {
                            let avail = s.available(&c);
                            let current = k == self.palette.cursor;
                            let (rect, resp) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), crate::theme::space::FIELD),
                                egui::Sense::click(),
                            );
                            if current {
                                ui.scroll_to_rect(rect, None);
                            }
                            if current || resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    crate::theme::space::RADIUS,
                                    ui.visuals().selection.bg_fill,
                                );
                            }
                            let ink = if avail.is_ok() { t.text } else { t.text_weak };
                            if let Some(icon) = s.icon {
                                let tones = icons::Tones::of(ui.visuals(), avail.is_ok(), false);
                                icons::paint(
                                    ui.painter(),
                                    egui::pos2(rect.left() + 14.0, rect.center().y),
                                    icon,
                                    icons::IconSize::Small,
                                    tones,
                                    None,
                                );
                            }
                            ui.painter().text(
                                egui::pos2(rect.left() + 30.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                s.title(self.locale),
                                egui::TextStyle::Body.resolve(ui.style()),
                                ink,
                            );
                            let right = match avail {
                                Err(why) => tr(self.locale, why),
                                Ok(()) => s.shortcut_text(ctx).unwrap_or_default(),
                            };
                            ui.painter().text(
                                egui::pos2(rect.right() - 8.0, rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                right,
                                egui::TextStyle::Small.resolve(ui.style()),
                                t.text_weak,
                            );
                            if resp.clicked() && avail.is_ok() {
                                chosen = Some(s.action.clone());
                            }
                        }
                    });
            });
        if enter
            && let Some(s) = hits.get(self.palette.cursor)
            && s.available(&c).is_ok()
        {
            chosen = Some(s.action.clone());
        }
        if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.palette.open = false;
        }
        if let Some(a) = chosen {
            self.palette.open = false;
            self.dispatch(ctx, a);
        }
    }

    /// Calculation record of one check: inputs, formulas, intermediate values, ratio and
    /// assumptions, with the element's other checks one click away.
    pub(crate) fn report_window(&mut self, ctx: &egui::Context) {
        let Some((id, code, check)) = self.report_check.clone() else {
            return;
        };
        let l = self.locale;
        let f = self.fmt();
        let mine: Vec<CheckResult> = self
            .checks
            .iter()
            .filter(|c| c.element == id)
            .cloned()
            .collect();
        let Some(c) = mine
            .iter()
            .find(|c| c.code == code && c.check == check)
            .cloned()
        else {
            self.report_check = None;
            return;
        };
        let mut open = true;
        let mut switch = None;
        egui::Window::new(format!("{} — {}", tr(l, "report.records"), c.element_label))
            .id(egui::Id::new("check-report"))
            .open(&mut open)
            .collapsible(false)
            .default_width(620.0)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for o in &mine {
                        let sel = o.code == code && o.check == check;
                        let text = RichText::new(tr(l, &o.check))
                            .color(viewport::utilization_color(o.utilization));
                        if ui.selectable_label(sel, text).clicked() {
                            switch = Some((o.element, o.code.clone(), o.check.clone()));
                        }
                    }
                });
                ui.separator();
                ui.heading(tr(l, &c.check));
                ui.weak(format!(
                    "{} {} · {}: {}",
                    c.code.to_uppercase(),
                    c.clause,
                    tr(l, "report.combination"),
                    c.combination
                ));
                ui.add_space(6.0);
                if c.steps.is_empty() {
                    ui.weak(tr(l, "ui.report.no_steps"));
                }
                egui::Grid::new("steps")
                    .striped(true)
                    .num_columns(4)
                    .spacing([14.0, 5.0])
                    .show(ui, |ui| {
                        for st in &c.steps {
                            ui.label(RichText::new(&st.symbol).monospace().strong());
                            ui.label(tr(l, &st.label));
                            ui.label(RichText::new(&st.formula).monospace().weak());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(app_api::report::step_value(st, &f))
                                            .monospace(),
                                    );
                                },
                            );
                            ui.end_row();
                        }
                    });
                ui.separator();
                egui::Grid::new("result")
                    .num_columns(2)
                    .spacing([14.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(tr(l, "report.demand"));
                        ui.label(RichText::new(f.quantity(c.quantity, c.demand)).monospace());
                        ui.end_row();
                        ui.label(tr(l, "report.capacity"));
                        ui.label(RichText::new(f.quantity(c.quantity, c.capacity)).monospace());
                        ui.end_row();
                        ui.label(RichText::new(tr(l, "report.utilization")).strong());
                        ui.horizontal(|ui| {
                            ratio_bar(ui, c.utilization, 110.0);
                            let (k, col) = match c.status {
                                CheckStatus::Pass => ("status.pass", crate::theme::of(ui).ok),
                                CheckStatus::Fail => ("status.fail", crate::theme::of(ui).error),
                                CheckStatus::NotApplicable => {
                                    ("status.na", crate::theme::of(ui).text_weak)
                                }
                            };
                            ui.label(RichText::new(tr(l, k)).color(col).strong());
                        });
                        ui.end_row();
                    });
                if !c.notes.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr(l, "report.assumptions")).strong());
                    for n in &c.notes {
                        ui.label(format!("• {}", tr(l, n)));
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr(l, "ui.report.copy")).clicked() {
                        ui.ctx().copy_text(app_api::report::explain_text(&c, &f));
                    }
                    ui.weak(tr(l, "ui.report.hint"));
                });
            });
        if let Some(sw) = switch {
            self.report_check = Some(sw);
        } else if !open {
            self.report_check = None;
        }
    }
}
