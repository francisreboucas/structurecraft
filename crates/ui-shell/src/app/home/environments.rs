//! The window of the standards and libraries (RFC 0014's environments), reached from Home and
//! from the New project dialog. It explains what a set of standards is, lists the ones this
//! app can use with where each comes from, makes an editable copy of one, and says which
//! folders were not loaded and why. Choosing the standards of a project stays in New project.

use super::*;
use crate::app::dialog::{self, Choice, Footer, Spec};

/// The design codes of an environment, the way an engineer names them ("NBR8800 · NBR6118"),
/// or that they are still to come.
pub(crate) fn codes_text(w: &app_api::workspace::Workspace, l: Locale) -> String {
    if w.codes.is_empty() {
        return tr(l, "ui.envs.no_codes");
    }
    w.codes
        .iter()
        .map(|c| c.split(':').next().unwrap_or(c).to_uppercase())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Where an environment comes from, in words.
pub(crate) fn origin_text(w: &app_api::workspace::Workspace, l: Locale) -> String {
    use app_api::environment::files::Origin;
    match &w.environment.origin {
        Origin::BuiltIn => tr(l, "ui.envs.builtin"),
        Origin::Folder(_) => tr(l, "ui.envs.folder"),
        Origin::Plugin(pkg, _) => tra(l, "ui.envs.plugin", &[("id", pkg)]),
        Origin::Snapshot => tr(l, "ui.envs.snapshot"),
    }
}

/// The units of an environment, in words ("kN, m").
pub(crate) fn units_text(w: &app_api::workspace::Workspace, l: Locale) -> String {
    tr(l, units_key(units_tag(w.units)))
}

impl StructureApp {
    pub(crate) fn environments_window(&mut self, ctx: &egui::Context) {
        if !self.home.envs_open {
            return;
        }
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let title = t("ui.envs.title");
        let subtitle = t("ui.envs.subtitle");
        let spec = Spec {
            id: "environments-window",
            title: &title,
            subtitle: &subtitle,
            width: 620.0,
            modal: true,
        };
        let mut copy: Option<String> = None;
        let mut open_dir: Option<PathBuf> = None;
        let note = self.home.env_note.clone();
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            ui.add(egui::Label::new(RichText::new(t("ui.envs.intro")).color(tk.text_weak)).wrap());
            ui.add_space(10.0);
            egui::ScrollArea::vertical()
                .max_height(420.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for w in app_api::workspace::all() {
                        egui::Frame::new()
                            .fill(tk.bg_input)
                            .stroke(egui::Stroke::new(1.0, tk.border))
                            .corner_radius(8)
                            .inner_margin(egui::Margin::same(12))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(w.title_in(l.tag()))
                                            .strong()
                                            .size(14.0)
                                            .color(tk.text),
                                    );
                                    ui.label(
                                        RichText::new(origin_text(w, l))
                                            .small()
                                            .color(tk.text_faint),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .button(t("ui.envs.copy"))
                                                .on_hover_text(t("ui.envs.copy_tip"))
                                                .clicked()
                                            {
                                                copy = Some(w.id.to_string());
                                            }
                                        },
                                    );
                                });
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(w.description_in(l.tag()))
                                            .small()
                                            .color(tk.text_weak),
                                    )
                                    .wrap(),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{}   ·   {}",
                                        codes_text(w, l),
                                        units_text(w, l)
                                    ))
                                    .small()
                                    .color(tk.accent),
                                );
                            });
                        ui.add_space(6.0);
                    }
                    let refused = app_api::environment::files::refused();
                    if !refused.is_empty() {
                        dialog::section(ui, &t("ui.envs.refused"));
                        for (dir, why) in refused {
                            ui.label(RichText::new(dir.to_string()).small().color(tk.warn));
                            for r in why {
                                ui.label(
                                    RichText::new(format!("   {r}")).small().color(tk.text_weak),
                                );
                            }
                        }
                    }
                });
            if let Some((text, bad)) = &note {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let c = if *bad { tk.warn } else { tk.text_weak };
                    ui.label(RichText::new(text).small().color(c));
                });
            }
            Footer {
                primary: t("ui.close"),
                ready: Ok(()),
                note: Some(t("ui.envs.footer")),
                cancel: None,
                danger: false,
            }
        });
        if let Some(from) = copy {
            self.home.env_note = Some(match based_on(&from) {
                Ok(dir) => {
                    open_dir = Some(dir.clone());
                    (
                        tra(l, "ui.envs.made", &[("dir", &dir.display().to_string())]),
                        false,
                    )
                }
                Err(e) => (e, true),
            });
        }
        if let Some(d) = open_dir {
            reveal(&d);
        }
        if matches!(choice, Choice::Primary | Choice::Cancel) {
            self.home.envs_open = false;
            self.home.env_note = None;
        }
    }
}
