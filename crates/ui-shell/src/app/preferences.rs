//! The Preferences window, after ConstructCraft's: a sidebar of pages (General, Interface,
//! Files, Shortcuts) beside a page of settings. Changes show at once; Cancel brings back the
//! values the window opened with, OK keeps them, and *Restore defaults* resets the page shown.

use super::*;
use crate::app::settings::{self, Pane};

/// A page of the Preferences window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Section {
    #[default]
    General,
    Interface,
    Files,
    Shortcuts,
}

impl Section {
    const ALL: [Section; 4] = [
        Section::General,
        Section::Interface,
        Section::Files,
        Section::Shortcuts,
    ];

    fn label(self) -> &'static str {
        match self {
            Section::General => "ui.pref.general",
            Section::Interface => "ui.pref.interface",
            Section::Files => "ui.pref.files",
            Section::Shortcuts => "ui.pref.shortcuts",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Section::General => "ui.pref.general_desc",
            Section::Interface => "ui.pref.interface_desc",
            Section::Files => "ui.pref.files_desc",
            Section::Shortcuts => "ui.pref.shortcuts_desc",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Section::General => Icon::Settings,
            Section::Interface => Icon::ViewIso,
            Section::Files => Icon::Open,
            Section::Shortcuts => Icon::Labels,
        }
    }
}

/// Width and height of the window's body: the same on every page, so it does not jump.
const WIDTH: f32 = 880.0;
const HEIGHT: f32 = 500.0;

/// What Cancel brings back.
#[derive(Debug, Clone)]
struct Snapshot {
    locale: Locale,
    units: UnitSystem,
    theme: egui::ThemePreference,
    ribbon_collapsed: bool,
    new_workspace: String,
    quick_access: Vec<&'static str>,
    recent: Vec<PathBuf>,
    home: super::home::HomePrefs,
}

/// State of the open Preferences window.
#[derive(Debug, Clone)]
pub(crate) struct PrefsDialog {
    section: Section,
    snapshot: Snapshot,
    /// Search text of the Shortcuts page.
    filter: String,
}

impl StructureApp {
    /// Open the Preferences window (or show `section` in it if it is open).
    pub(crate) fn open_preferences(&mut self, section: Section) {
        if let Some(d) = &mut self.prefs {
            d.section = section;
            return;
        }
        let snapshot = Snapshot {
            locale: self.locale,
            units: self.units,
            theme: self.theme,
            ribbon_collapsed: self.ribbon_collapsed,
            new_workspace: self.new_workspace.clone(),
            quick_access: self.quick_access.clone(),
            recent: self.recent.clone(),
            home: self.home.prefs.clone(),
        };
        self.prefs = Some(PrefsDialog {
            section,
            snapshot,
            filter: String::new(),
        });
    }

    fn restore_prefs(&mut self, ctx: &egui::Context, s: Snapshot) {
        self.locale = s.locale;
        self.units = s.units;
        self.theme = s.theme;
        ctx.set_theme(s.theme);
        self.ribbon_collapsed = s.ribbon_collapsed;
        self.new_workspace = s.new_workspace;
        self.quick_access = s.quick_access;
        self.recent = s.recent;
        self.home.prefs = s.home;
    }

    /// Restore defaults of one page (the language and the recent files are left as they are).
    fn restore_page(&mut self, ctx: &egui::Context, section: Section) {
        match section {
            Section::General => {
                self.units = UnitSystem::SiKn;
                self.new_workspace = app_api::workspace::default_id().to_string();
            }
            Section::Interface => {
                self.theme = egui::ThemePreference::Dark;
                ctx.set_theme(self.theme);
                self.ribbon_collapsed = false;
                self.quick_access.clear();
                self.request_panel(PanelOp::Layout(Layout::Modeling));
            }
            Section::Files => {
                self.home.prefs.reopen_last = false;
                self.home.prefs.templates_dir = None;
            }
            Section::Shortcuts => {}
        }
    }

    pub(crate) fn preferences_window(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.prefs.take() else {
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let tk = crate::theme::of_ctx(ctx);
        let frame = egui::Frame::new()
            .fill(tk.bg_panel)
            .stroke(egui::Stroke::new(1.0, tk.border))
            .corner_radius(10)
            .shadow(egui::epaint::Shadow {
                offset: [0, 8],
                blur: 28,
                spread: 0,
                color: crate::theme::overlay::SHADOW,
            });
        #[derive(PartialEq)]
        enum Out {
            Stay,
            Ok,
            Cancel,
            Defaults,
        }
        let mut out = Out::Stay;
        let section = dialog.section;
        let id = egui::Id::new("preferences");
        let r = egui::Modal::new(id)
            .area(dialog::movable_area(ctx, id))
            .frame(frame)
            .backdrop_color(crate::theme::overlay::BACKDROP)
            .show(ctx, |ui| {
                ui.set_width(WIDTH);
                ui.spacing_mut().item_spacing.y = 0.0;
                settings::sidebar_layout(ui, id, &t("ui.pref.title"), HEIGHT, |ui, pane| {
                    if pane == Pane::Sidebar {
                        for s in Section::ALL {
                            if settings::nav_item(ui, s.icon(), &t(s.label()), dialog.section == s)
                                .clicked()
                            {
                                dialog.section = s;
                            }
                        }
                        return;
                    }
                    let s = dialog.section;
                    settings::page(
                        ui,
                        s as u8,
                        &t(s.label()),
                        &t(s.description()),
                        |ui| match s {
                            Section::General => self.pref_general(ui),
                            Section::Interface => self.pref_interface(ui),
                            Section::Files => self.pref_files(ui),
                            Section::Shortcuts => self.pref_shortcuts(ui, &mut dialog.filter),
                        },
                    );
                });
                // footer: Restore defaults on the left, Cancel and OK on the right
                let rr = ui.min_rect();
                ui.painter().hline(
                    rr.x_range(),
                    ui.cursor().top(),
                    egui::Stroke::new(1.0, tk.border),
                );
                egui::Frame::new()
                    .fill(tk.bg_faint)
                    .corner_radius(egui::CornerRadius {
                        sw: 10,
                        se: 10,
                        ..Default::default()
                    })
                    .inner_margin(egui::Margin::symmetric(18, 12))
                    .show(ui, |ui| {
                        ui.set_width(WIDTH - 36.0);
                        ui.horizontal(|ui| {
                            if !matches!(section, Section::Files | Section::Shortcuts)
                                && ui
                                    .add(
                                        egui::Button::new(t("ui.pref.restore"))
                                            .min_size(egui::vec2(84.0, 30.0)),
                                    )
                                    .clicked()
                            {
                                out = Out::Defaults;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if crate::app::dialog::primary_button(ui, &t("ui.ok"), true)
                                        .clicked()
                                    {
                                        out = Out::Ok;
                                    }
                                    if ui
                                        .add(
                                            egui::Button::new(t("ui.cancel"))
                                                .min_size(egui::vec2(84.0, 30.0)),
                                        )
                                        .clicked()
                                    {
                                        out = Out::Cancel;
                                    }
                                },
                            );
                        });
                    });
            });
        if out == Out::Stay && r.is_top_modal && ctx.input(|i| i.key_pressed(Key::Escape)) {
            out = Out::Cancel;
        }
        if out == Out::Stay && r.backdrop_response.clicked() {
            out = Out::Cancel;
        }
        match out {
            Out::Stay => self.prefs = Some(dialog),
            Out::Ok => {}
            Out::Cancel => self.restore_prefs(ctx, dialog.snapshot),
            Out::Defaults => {
                self.restore_page(ctx, section);
                self.prefs = Some(dialog);
            }
        }
    }

    fn pref_general(&mut self, ui: &mut Ui) {
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        ui.add_space(8.0);
        settings::setting(
            ui,
            &t("ui.settings.language"),
            Some(&t("ui.pref.language_hint")),
            |ui| {
                let mut loc = self.locale;
                egui::ComboBox::from_id_salt("pref-lang")
                    .width(190.0)
                    .selected_text(match loc {
                        Locale::PtBr => "Português (Brasil)",
                        Locale::EnUs => "English (US)",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut loc, Locale::PtBr, "Português (Brasil)");
                        ui.selectable_value(&mut loc, Locale::EnUs, "English (US)");
                    });
                self.locale = loc;
            },
        );
        settings::setting(
            ui,
            &t("ui.settings.units"),
            Some(&t("ui.pref.units_hint")),
            |ui| {
                crate::app::dialog::segmented(
                    ui,
                    &mut self.units,
                    &[
                        (UnitSystem::SiKn, None, "SI".into()),
                        (UnitSystem::MksTf, None, "MKS".into()),
                        (UnitSystem::Imperial, None, "ft·kip".into()),
                    ],
                );
            },
        );
        settings::group(ui, &t("ui.pref.new_projects"));
        settings::setting(
            ui,
            &t("ui.ws.title"),
            Some(&t("ui.pref.workspace_hint")),
            |ui| {
                let current = app_api::workspace::workspace(&self.new_workspace);
                egui::ComboBox::from_id_salt("pref-ws")
                    .width(220.0)
                    .selected_text(current.title_in(l.tag()))
                    .show_ui(ui, |ui| {
                        for w in app_api::workspace::all() {
                            ui.selectable_value(
                                &mut self.new_workspace,
                                w.id.to_string(),
                                w.title_in(l.tag()),
                            );
                        }
                    });
            },
        );
    }

    fn pref_interface(&mut self, ui: &mut Ui) {
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        settings::group(ui, &t("ui.settings.theme"));
        ui.add_space(6.0);
        settings::note(ui, &t("ui.pref.theme_hint"));
        let labels = [
            t("ui.pref.theme_light"),
            t("ui.pref.theme_dark"),
            t("ui.pref.theme_system"),
        ];
        if settings::theme_cards(ui, &mut self.theme, [&labels[0], &labels[1], &labels[2]]) {
            ui.ctx().set_theme(self.theme);
        }
        settings::group(ui, &t("ui.pref.ribbon"));
        settings::switch_setting(
            ui,
            &t("ui.pref.ribbon_collapsed"),
            Some(&t("ui.pref.ribbon_collapsed_hint")),
            &mut self.ribbon_collapsed,
        );
        let n = self.quick_access.len();
        settings::setting(
            ui,
            &t("ui.pref.quick_access"),
            Some(&t("ui.pref.quick_access_hint")),
            |ui| {
                if ui
                    .add_enabled(
                        n > 0,
                        egui::Button::new(tra(
                            l,
                            "ui.pref.quick_access_clear",
                            &[("n", &n.to_string())],
                        )),
                    )
                    .clicked()
                {
                    self.quick_access.clear();
                }
            },
        );
        settings::group(ui, &t("ui.ribbon.group.window"));
        settings::setting(
            ui,
            &t("ui.pref.panels"),
            Some(&t("ui.pref.panels_hint")),
            |ui| {
                if ui.button(t("ui.layout.reset")).clicked() {
                    self.request_panel(PanelOp::Layout(Layout::Modeling));
                }
            },
        );
    }

    fn pref_files(&mut self, ui: &mut Ui) {
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        settings::group(ui, &t("ui.menu.recent"));
        let n = self.recent.len();
        settings::setting(
            ui,
            &tra(
                l,
                "ui.pref.recent_count",
                &[("n", &n.to_string()), ("max", &RECENT_MAX.to_string())],
            ),
            Some(&t("ui.pref.recent_hint")),
            |ui| {
                if ui
                    .add_enabled(n > 0, egui::Button::new(t("ui.pref.recent_clear")))
                    .clicked()
                {
                    self.recent.clear();
                }
            },
        );
        settings::switch_setting(
            ui,
            &t("ui.pref.reopen_last"),
            Some(&t("ui.pref.reopen_last_hint")),
            &mut self.home.prefs.reopen_last,
        );
        settings::group(ui, &t("ui.pref.templates"));
        let folder = self.home.prefs.templates_dir.clone();
        settings::setting(
            ui,
            &folder
                .as_ref()
                .map(|d| d.display().to_string())
                .unwrap_or_else(|| t("ui.pref.templates_none")),
            Some(&t("ui.pref.templates_hint")),
            |ui| {
                if ui
                    .add_enabled(
                        folder.is_some(),
                        egui::Button::new(t("ui.pref.templates_clear")),
                    )
                    .clicked()
                {
                    self.home.prefs.templates_dir = None;
                }
                if ui.button(t("ui.pref.templates_pick")).clicked()
                    && let Some(d) = rfd::FileDialog::new().pick_folder()
                {
                    self.home.prefs.templates_dir = Some(d);
                }
            },
        );
        settings::group(ui, &t("ui.pref.journal"));
        settings::note(ui, &t("ui.pref.journal_hint"));
    }

    fn pref_shortcuts(&mut self, ui: &mut Ui, filter: &mut String) {
        let l = self.locale;
        let tk = crate::theme::of(ui);
        ui.add_space(12.0);
        ui.add(
            egui::TextEdit::singleline(filter)
                .hint_text(tr(l, "ui.pref.shortcuts_search"))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(6.0);
        let q = filter.trim().to_lowercase();
        let ctx = ui.ctx().clone();
        let mut shown = 0;
        for s in commands::all().iter().filter(|s| !s.keys.is_empty()) {
            let title = s.title(l);
            let keys: Vec<String> = s.keys.iter().map(|k| ctx.format_shortcut(k)).collect();
            if !q.is_empty()
                && !title.to_lowercase().contains(&q)
                && !keys.join(" ").to_lowercase().contains(&q)
            {
                continue;
            }
            shown += 1;
            settings::list_row(ui, &title, |ui| {
                for k in keys.iter().rev() {
                    egui::Frame::new()
                        .fill(tk.bg_input)
                        .stroke(egui::Stroke::new(1.0, tk.border))
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(6, 1))
                        .show(ui, |ui| {
                            ui.label(RichText::new(k).monospace().size(11.5).color(tk.text));
                        });
                }
            });
        }
        if shown == 0 {
            settings::note(ui, &tr(l, "ui.pref.shortcuts_none"));
        }
    }
}
