use super::*;
use crate::app::dialog::{self, Choice, Footer, Spec};

mod about;
pub(crate) mod building;
pub(crate) mod cases;
mod forms;
mod levels;
pub(crate) mod pickers;
pub(crate) mod sheets;
pub(crate) mod types;
pub(crate) mod wind;

impl StructureApp {
    pub(crate) fn windows(&mut self, ctx: &egui::Context) {
        self.level_window(ctx);
        self.load_window(ctx);
        self.panel_load_window(ctx);
        self.imposed_window(ctx);
        self.case_edit_window(ctx);
        self.combo_window(ctx);
        self.wind_window(ctx);
        self.new_window(ctx);
        self.environments_window(ctx);
        self.palette_window(ctx);
        self.report_window(ctx);
        self.grid_window(ctx);
        self.sector_window(ctx);
        self.truss_window(ctx);
        self.grid_dxf_window(ctx);
        self.help_window(ctx);
        self.about_window(ctx);
        self.preferences_window(ctx);
        self.building_window(ctx);
        self.type_window(ctx);
        self.profile_picker_window(ctx);
        self.material_picker_window(ctx);
        self.sheet_windows(ctx);
        if self.connect_open {
            self.connect_window(ctx);
        }
    }

    /// A dialog is open: Esc and single-key shortcuts belong to it.
    pub(crate) fn dialog_open(&self) -> bool {
        self.level_form.open
            || self.load_form.open
            || self.panel_form.open
            || self.imposed_form.open
            || self.case_form.case.is_some()
            || self.combo_form.open
            || self.new_form.open
            || self.home.envs_open
            || self.grid_form.open
            || self.sector_form.open
            || self.truss_form.open
            || self.grid_dxf.is_some()
            || self.help_open
            || self.about_open
            || self.connect_open
            || self.report_check.is_some()
            || self.prefs.is_some()
            || self.building.is_some()
            || self.type_form.ty.is_some()
            || self.sheets.dialogs.any()
    }

    pub(crate) fn help_window(&mut self, ctx: &egui::Context) {
        if !self.help_open {
            return;
        }
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let title = t("ui.menu.help");
        let subtitle = format!("StructureCraft {}", env!("CARGO_PKG_VERSION"));
        let spec = Spec {
            id: "help-dialog",
            title: &title,
            subtitle: &subtitle,
            width: 600.0,
            modal: false,
        };
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            dialog::section(ui, &t("ui.help.mouse"));
            for (k, v) in [
                ("ui.help.orbit", "ui.help.orbit_how"),
                ("ui.help.pan", "ui.help.pan_how"),
                ("ui.help.zoom", "ui.help.zoom_how"),
                ("ui.help.select", "ui.help.select_how"),
                ("ui.help.menu", "ui.help.menu_how"),
            ] {
                dialog::field(ui, &t(k), None, |ui| {
                    ui.label(RichText::new(t(v)).color(tk.text));
                });
            }
            dialog::section(ui, &t("ui.help.shortcuts"));
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .show(ui, |ui| {
                    egui::Grid::new("shortcuts")
                        .num_columns(2)
                        .striped(true)
                        .spacing([24.0, 4.0])
                        .min_col_width(dialog::LABEL_W)
                        .show(ui, |ui| {
                            for s in commands::all().iter().filter(|s| !s.keys.is_empty()) {
                                ui.horizontal(|ui| {
                                    for k in &s.keys {
                                        key_cap(ui, &ctx.format_shortcut(k));
                                    }
                                });
                                ui.label(s.title(l));
                                ui.end_row();
                            }
                            key_cap(ui, "Esc");
                            ui.label(t("ui.cmd.cancel"));
                            ui.end_row();
                        });
                });
            dialog::section(ui, &t("ui.help.agents_title"));
            ui.add(egui::Label::new(RichText::new(t("ui.help.agents")).color(tk.text)).wrap());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.hyperlink_to(
                    t("ui.help.repo"),
                    "https://github.com/francisreboucas/structurecraft",
                );
                ui.label(RichText::new("· GPL-3.0-or-later").color(tk.text_weak));
            });
            Footer {
                primary: t("ui.close"),
                ready: Ok(()),
                note: None,
                cancel: None,
                danger: false,
            }
        });
        if choice != Choice::Stay {
            self.help_open = false;
        }
    }

    pub(crate) fn connect_window(&mut self, ctx: &egui::Context) {
        let path = self
            .session
            .as_ref()
            .and_then(|s| s.path())
            .map(|p| p.display().to_string());
        let mut copied = false;
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let hosting = self.mcp_host.as_ref().map(|h| h.clients());
        let mut toggle: Option<bool> = None;
        let title = t("ui.connect.title");
        let subtitle = t("ui.connect.subtitle");
        let spec = Spec {
            id: "connect-dialog",
            title: &title,
            subtitle: &subtitle,
            width: 600.0,
            modal: false,
        };
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            ui.add(egui::Label::new(RichText::new(t("ui.help.agents")).color(tk.text)).wrap());
            let Some(path) = &path else {
                return Footer {
                    primary: t("ui.close"),
                    ready: Err(t("ui.connect.save_first")),
                    note: None,
                    cancel: None,
                    danger: false,
                };
            };
            dialog::section(ui, &t("ui.connect.client"));
            let cmd =
                format!("claude mcp add structurecraft -- stcad mcp \"{path}\" --mode propose");
            egui::Frame::new()
                .fill(tk.bg_input)
                .stroke(egui::Stroke::new(1.0, tk.border))
                .corner_radius(6)
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(egui::Label::new(RichText::new(&cmd).monospace().color(tk.text)).wrap());
                });
            ui.horizontal(|ui| {
                if ui.button(t("ui.connect.copy")).clicked() {
                    ui.ctx().copy_text(cmd.clone());
                    copied = true;
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(t("ui.connect.modes"))
                            .small()
                            .color(tk.text_weak),
                    )
                    .wrap(),
                );
            });
            dialog::section(ui, &t("ui.connect.host_title"));
            let mut on = hosting.is_some();
            if ui.checkbox(&mut on, t("ui.connect.host")).changed() {
                toggle = Some(on);
            }
            ui.add(
                egui::Label::new(
                    RichText::new(t("ui.connect.host_hint"))
                        .small()
                        .color(tk.text_weak),
                )
                .wrap(),
            );
            Footer {
                primary: t("ui.close"),
                ready: Ok(()),
                note: hosting.map(|n| {
                    app_api::i18n::tr(l, "ui.connect.hosting", &[("count", &n.to_string())])
                }),
                cancel: None,
                danger: false,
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
            self.info(t("ui.connect.copied"));
        }
        if choice != Choice::Stay {
            self.connect_open = false;
        }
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
        let t = |k: &str| tr(l, k);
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
        let mut switch = None;
        let mut copied = false;
        let title = format!("{} · {}", t("report.records"), c.element_label);
        let subtitle = format!(
            "{} {} · {}: {}",
            c.code.to_uppercase(),
            c.clause,
            t("report.combination"),
            c.combination
        );
        let spec = Spec {
            id: "check-report",
            title: &title,
            subtitle: &subtitle,
            width: 680.0,
            modal: false,
        };
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            // the element's other checks, as chips colored by their ratio
            ui.horizontal_wrapped(|ui| {
                for o in &mine {
                    let sel = o.code == code && o.check == check;
                    let text = RichText::new(format!("{:.2}  {}", o.utilization, tr(l, &o.check)))
                        .color(if sel { tk.text } else { tk.text_weak });
                    let r = ui.add(
                        egui::Button::new(text)
                            .corner_radius(12)
                            .selected(sel)
                            .stroke(egui::Stroke::new(
                                1.0,
                                viewport::utilization_color(o.utilization),
                            )),
                    );
                    if r.clicked() && !sel {
                        switch = Some((o.element, o.code.clone(), o.check.clone()));
                    }
                }
            });
            ui.add_space(6.0);
            // verdict card
            egui::Frame::new()
                .fill(tk.bg_input)
                .stroke(egui::Stroke::new(1.0, tk.border))
                .corner_radius(8)
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(tr(l, &c.check))
                                    .strong()
                                    .size(15.0)
                                    .color(tk.text),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} {}  ·  {} {}",
                                    t("report.demand"),
                                    f.quantity(c.quantity, c.demand),
                                    t("report.capacity"),
                                    f.quantity(c.quantity, c.capacity)
                                ))
                                .color(tk.text_weak),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (k, col) = match c.status {
                                CheckStatus::Pass => ("status.pass", tk.ok),
                                CheckStatus::Fail => ("status.fail", tk.error),
                                CheckStatus::NotApplicable => ("status.na", tk.text_weak),
                            };
                            ui.label(RichText::new(tr(l, k)).color(col).strong());
                            ratio_bar(ui, c.utilization, 120.0);
                        });
                    });
                });
            dialog::section(ui, &t("report.steps"));
            if c.steps.is_empty() {
                ui.label(RichText::new(t("ui.report.no_steps")).color(tk.text_weak));
            }
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    egui::Grid::new("steps")
                        .striped(true)
                        .num_columns(4)
                        .spacing([14.0, 6.0])
                        .show(ui, |ui| {
                            for st in &c.steps {
                                ui.label(RichText::new(&st.symbol).monospace().strong());
                                ui.label(tr(l, &st.label));
                                ui.label(
                                    RichText::new(&st.formula).monospace().color(tk.text_weak),
                                );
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
                    if !c.notes.is_empty() {
                        dialog::section(ui, &t("report.assumptions"));
                        for n in &c.notes {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("• {}", tr(l, n))).color(tk.text),
                                )
                                .wrap(),
                            );
                        }
                    }
                });
            ui.add_space(4.0);
            if ui.button(t("ui.report.copy")).clicked() {
                ui.ctx().copy_text(app_api::report::explain_text(&c, &f));
                copied = true;
            }
            Footer {
                primary: t("ui.close"),
                ready: Ok(()),
                note: Some(t("ui.report.hint")),
                cancel: None,
                danger: false,
            }
        });
        if copied {
            self.info(t("ui.report.copied"));
        }
        if let Some(sw) = switch {
            self.report_check = Some(sw);
        } else if choice != Choice::Stay {
            self.report_check = None;
        }
    }
}

/// A keyboard key drawn as a key cap.
fn key_cap(ui: &mut Ui, text: &str) {
    let tk = crate::theme::of(ui);
    egui::Frame::new()
        .fill(tk.bg_input)
        .stroke(egui::Stroke::new(1.0, tk.border))
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).monospace().size(11.5).color(tk.text));
        });
}
