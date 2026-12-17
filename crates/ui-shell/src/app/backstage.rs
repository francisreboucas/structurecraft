//! The File tab as a page over the window (a backstage), after ConstructCraft's: the project
//! commands down the left, and the recent projects or the export formats on the right. It
//! closes with Esc, its back arrow, another tab or a command run.

use super::*;

/// The page shown on the right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Page {
    #[default]
    Recent,
    Export,
    /// The plugin packages (RFC 0009).
    Plugins,
}

/// What a side row shows before its label.
#[derive(Clone, Copy)]
enum Glyph {
    /// The back arrow (drawn, not an icon of the set).
    Back,
    Icon(Icon),
    None,
}

/// Width of the commands' column.
const SIDE_WIDTH: f32 = 240.0;

/// What a click on the page asks for, done once it is drawn.
enum Do {
    Run(Action),
    Page(Page),
    Open(PathBuf),
    Forget(PathBuf),
    Close,
    /// Switch a plugin package on or off.
    PluginEnable(String, bool),
    PluginRemove(String),
    PluginInstall,
    PluginFolder,
    /// Export with a plugin's exporter: package and exporter ids.
    PluginExport(String, String),
}

impl StructureApp {
    /// The page, from `top` (under the ribbon's tab titles) to the bottom of the window.
    pub(crate) fn backstage(&mut self, ctx: &egui::Context, top: f32) {
        let Some(page) = self.backstage else { return };
        let t = crate::theme::of_ctx(ctx);
        let screen = ctx.content_rect();
        let rect = egui::Rect::from_min_max(egui::pos2(screen.left(), top), screen.max);
        let mut todo = None;
        egui::Area::new(egui::Id::new("backstage"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                ui.set_min_size(rect.size());
                ui.painter().rect_filled(rect, 0.0, t.bg_panel);
                let side =
                    egui::Rect::from_min_size(rect.min, egui::vec2(SIDE_WIDTH, rect.height()));
                ui.painter().rect_filled(side, 0.0, t.bg_faint);
                ui.painter().vline(
                    side.right(),
                    side.y_range(),
                    egui::Stroke::new(1.0, t.border),
                );
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(side.shrink2(egui::vec2(12.0, 16.0))),
                    |ui| {
                        if let Some(d) = self.backstage_side(ui, page) {
                            todo = Some(d);
                        }
                    },
                );
                let body = egui::Rect::from_min_max(
                    egui::pos2(side.right() + 40.0, rect.top() + 28.0),
                    rect.max - egui::vec2(40.0, 20.0),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                    let picked = match page {
                        Page::Recent => self.recent_page(ui),
                        Page::Export => self.export_page(ui),
                        Page::Plugins => self.plugins_page(ui),
                    };
                    if picked.is_some() {
                        todo = picked;
                    }
                });
            });
        if ctx.input(|i| i.key_pressed(Key::Escape))
            && ctx.memory(|m| m.top_modal_layer()).is_none()
        {
            todo = Some(Do::Close);
        }
        match todo {
            Some(Do::Page(p)) => self.backstage = Some(p),
            Some(Do::Close) => self.backstage = None,
            Some(Do::Run(a)) => {
                self.backstage = None;
                self.dispatch(ctx, a);
            }
            Some(Do::Open(p)) => {
                self.backstage = None;
                self.open_path(&p);
            }
            Some(Do::Forget(p)) => self.recent.retain(|r| r != &p),
            Some(Do::PluginEnable(id, on)) => self.plugin_enable(&id, on),
            Some(Do::PluginRemove(id)) => self.plugin_remove(&id),
            Some(Do::PluginInstall) => self.plugin_install(),
            Some(Do::PluginFolder) => self.plugin_folder(),
            Some(Do::PluginExport(p, e)) => {
                self.backstage = None;
                self.plugin_export(&p, &e);
            }
            None => {}
        }
    }

    /// The back arrow, the project commands, the Recent and Export pages, preferences, help and
    /// About.
    fn backstage_side(&self, ui: &mut Ui, page: Page) -> Option<Do> {
        let l = self.locale;
        let c = self.cmd_context();
        let mut todo = None;
        ui.spacing_mut().item_spacing.y = 2.0;
        if side_row(ui, Glyph::Back, &tr(l, "ui.backstage.back"), true, false).clicked() {
            todo = Some(Do::Close);
        }
        ui.add_space(12.0);
        let mut commands = |ui: &mut Ui, list: &[Action]| {
            for a in list {
                let Some(spec) = commands::get(a) else {
                    continue;
                };
                let avail = spec.available(&c);
                let r = side_row(
                    ui,
                    spec.icon.map_or(Glyph::None, Glyph::Icon),
                    &spec.title(l),
                    avail.is_ok(),
                    false,
                );
                let r = match &avail {
                    Err(why) => r.on_hover_text(tr(l, why)),
                    Ok(()) => r,
                };
                if r.clicked() && avail.is_ok() {
                    todo = Some(Do::Run(a.clone()));
                }
            }
        };
        commands(
            ui,
            &[Action::Home, Action::New, Action::Open, Action::SaveAs],
        );
        if side_row(
            ui,
            Glyph::Icon(Icon::History),
            &tr(l, "ui.menu.recent"),
            true,
            page == Page::Recent,
        )
        .clicked()
        {
            todo = Some(Do::Page(Page::Recent));
        }
        if side_row(
            ui,
            Glyph::Icon(Icon::Export),
            &tr(l, "ui.menu.export"),
            true,
            page == Page::Export,
        )
        .clicked()
        {
            todo = Some(Do::Page(Page::Export));
        }
        if side_row(
            ui,
            Glyph::Icon(Icon::Connect),
            &tr(l, "ui.plugins.title"),
            true,
            page == Page::Plugins,
        )
        .clicked()
        {
            todo = Some(Do::Page(Page::Plugins));
        }
        let mut commands = |ui: &mut Ui, list: &[Action]| {
            for a in list {
                let Some(spec) = commands::get(a) else {
                    continue;
                };
                let avail = spec.available(&c);
                let r = side_row(
                    ui,
                    spec.icon.map_or(Glyph::None, Glyph::Icon),
                    &spec.title(l),
                    avail.is_ok(),
                    false,
                );
                if r.clicked() && avail.is_ok() {
                    todo = Some(Do::Run(a.clone()));
                }
            }
        };
        commands(ui, &[Action::Close]);
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);
        commands(
            ui,
            &[
                Action::Preferences,
                Action::Help,
                Action::About,
                Action::Quit,
            ],
        );
        todo
    }

    /// The recent projects, newest first: name and folder; a click opens one.
    fn recent_page(&self, ui: &mut Ui) -> Option<Do> {
        let l = self.locale;
        let t = crate::theme::of(ui);
        page_title(ui, &tr(l, "ui.menu.recent"));
        if self.recent.is_empty() {
            ui.label(RichText::new(tr(l, "ui.backstage.recent_empty")).color(t.text_weak));
            return None;
        }
        let mut todo = None;
        egui::ScrollArea::vertical()
            .id_salt("backstage-recent")
            .show(ui, |ui| {
                ui.set_max_width(640.0);
                for path in &self.recent {
                    // from the Home probe, off the UI thread (unknown counts as present)
                    let exists = !self.home.missing(path);
                    let name = path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let folder = path
                        .parent()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    let sense = if exists {
                        egui::Sense::click()
                    } else {
                        egui::Sense::hover()
                    };
                    let (rect, r) =
                        ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), sense);
                    if r.hovered() {
                        ui.painter().rect_filled(rect, 6.0, t.bg_faint);
                    }
                    let color = if exists { t.text } else { t.text_weak };
                    let left = rect.left() + 12.0;
                    let tones = icons::Tones::of(ui.visuals(), exists, false);
                    icons::paint(
                        ui.painter(),
                        egui::pos2(left + 10.0, rect.center().y),
                        Icon::Open,
                        icons::IconSize::Medium,
                        tones,
                        None,
                    );
                    ui.painter().text(
                        egui::pos2(left + 34.0, rect.top() + 14.0),
                        egui::Align2::LEFT_CENTER,
                        &name,
                        egui::FontId::proportional(14.0),
                        color,
                    );
                    let detail = if exists {
                        folder
                    } else {
                        format!("{folder} · {}", tr(l, "ui.backstage.missing"))
                    };
                    ui.painter().text(
                        egui::pos2(left + 34.0, rect.bottom() - 13.0),
                        egui::Align2::LEFT_CENTER,
                        detail,
                        egui::FontId::proportional(11.5),
                        if exists { t.text_weak } else { t.warn },
                    );
                    let r = r.on_hover_text(path.display().to_string());
                    if r.clicked() {
                        todo = Some(Do::Open(path.clone()));
                    }
                    r.context_menu(|ui| {
                        if ui.button(tr(l, "ui.backstage.forget")).clicked() {
                            todo = Some(Do::Forget(path.clone()));
                            ui.close();
                        }
                    });
                }
            });
        todo
    }

    /// The export formats: icon, name and what each writes (greyed with the reason when it
    /// cannot run now).
    fn export_page(&self, ui: &mut Ui) -> Option<Do> {
        let l = self.locale;
        let t = crate::theme::of(ui);
        page_title(ui, &tr(l, "ui.menu.export"));
        let c = self.cmd_context();
        let mut todo = None;
        ui.set_max_width(640.0);
        for (a, desc) in [
            (Action::ExportSheets, "ui.backstage.sheets"),
            (Action::ExportIfc, "ui.backstage.ifc"),
            (Action::ExportDxf, "ui.backstage.dxf"),
            (Action::ExportReport, "ui.backstage.report"),
        ] {
            let Some(spec) = commands::get(&a) else {
                continue;
            };
            let mut why = spec.available(&c).err().map(|k| tr(l, k));
            if a == Action::ExportDxf && why.is_none() && !self.view_kind.is_2d() {
                why = Some(tr(l, "ui.backstage.dxf_needs_2d"));
            }
            let enabled = why.is_none();
            let detail = why.unwrap_or_else(|| tr(l, desc));
            let icon = spec.icon.unwrap_or(Icon::Export);
            if export_row(ui, t, icon, &spec.title(l), detail, enabled) {
                todo = Some(Do::Run(a));
            }
        }
        // the plugins' formats, with their package's name
        let no_project = self
            .session
            .is_none()
            .then(|| tr(l, "ui.backstage.plugin_no_project"));
        let reg = app_api::plugins::registry();
        for (p, e) in reg.exporters() {
            let lt = l.tag();
            let title = format!("{}…", e.name.get(lt));
            let detail = no_project.clone().unwrap_or_else(|| {
                let d = e.description.as_ref().map(|d| d.get(lt).to_string());
                tra(
                    l,
                    "ui.backstage.plugin_format",
                    &[
                        ("description", d.as_deref().unwrap_or("")),
                        ("plugin", &p.name(lt)),
                    ],
                )
            });
            if export_row(ui, t, Icon::Connect, &title, detail, no_project.is_none()) {
                todo = Some(Do::PluginExport(p.id.clone(), e.id.clone()));
            }
        }
        todo
    }
}

/// A format of the Export page: icon, title and a line under it (the reason in the warning
/// colour when `enabled` is false). True when clicked.
fn export_row(
    ui: &mut Ui,
    t: &crate::theme::Tokens,
    icon: Icon,
    title: &str,
    detail: String,
    enabled: bool,
) -> bool {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 56.0), sense);
    if enabled && r.hovered() {
        ui.painter().rect_filled(rect, 6.0, t.bg_faint);
    }
    let tones = icons::Tones::of(ui.visuals(), enabled, false);
    icons::paint(
        ui.painter(),
        egui::pos2(rect.left() + 22.0, rect.center().y),
        icon,
        icons::IconSize::Medium,
        tones,
        None,
    );
    let left = rect.left() + 48.0;
    ui.painter().text(
        egui::pos2(left, rect.top() + 17.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(14.0),
        if enabled { t.text } else { t.text_weak },
    );
    let col = if enabled { t.text_weak } else { t.warn };
    let galley = ui.painter().layout(
        detail,
        egui::FontId::proportional(11.5),
        col,
        rect.width() - 56.0,
    );
    ui.painter()
        .galley(egui::pos2(left, rect.top() + 28.0), galley, col);
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && enabled
}

impl StructureApp {
    /// Exports with exporter `exporter` of package `plugin`, to a file the user picks.
    fn plugin_export(&mut self, plugin: &str, exporter: &str) {
        let reg = app_api::plugins::registry();
        let Some(e) = reg
            .active_package(plugin)
            .and_then(|(_, m)| m.exporter(exporter))
        else {
            return;
        };
        let Some(s) = &mut self.session else { return };
        let ext = e.extensions[0].clone();
        let Some(path) = rfd::FileDialog::new()
            .add_filter(e.name.get(self.locale.tag()), &e.extensions)
            .set_file_name(format!("{}.{ext}", s.model().info.name))
            .save_file()
        else {
            return;
        };
        let ext = path
            .extension()
            .and_then(|x| x.to_str())
            .map_or(ext, str::to_string);
        let r = app_api::plugins::requests::export(s, plugin, exporter, &ext)
            .and_then(|bytes| std::fs::write(&path, bytes).map_err(|e| e.to_string()));
        match r {
            Ok(()) => self.info(tra(
                self.locale,
                "ui.status.saved",
                &[("file", &path.display().to_string())],
            )),
            Err(e) => self.error(e),
        }
    }
}

impl StructureApp {
    /// Packages switched off on disk: the choices of this session, which apply at the next
    /// start (the loaded registry keeps the state the app started with).
    fn plugins_disabled(&self) -> Vec<String> {
        self.plugin_disabled.clone().unwrap_or_else(|| {
            app_api::plugins::home()
                .map(|h| app_api::plugins::State::read(&h).disabled)
                .unwrap_or_default()
        })
    }

    /// The plugin packages: each with its name, version, what it provides and its status, a
    /// switch, and Remove for installed ones; Install from folder and the plugins folder above.
    fn plugins_page(&self, ui: &mut Ui) -> Option<Do> {
        let l = self.locale;
        let t = crate::theme::of(ui);
        let reg = app_api::plugins::registry();
        let disabled = self.plugins_disabled();
        page_title(ui, &tr(l, "ui.plugins.title"));
        let mut todo = None;
        ui.set_max_width(720.0);
        ui.label(RichText::new(tr(l, "ui.plugins.intro")).color(t.text_weak));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button(tr(l, "ui.plugins.install")).clicked() {
                todo = Some(Do::PluginInstall);
            }
            let home = app_api::plugins::home();
            let folder = home
                .as_ref()
                .map(|h| app_api::plugins::plugins_dir(h).display().to_string())
                .unwrap_or_default();
            if ui
                .add_enabled(
                    home.is_some(),
                    egui::Button::new(tr(l, "ui.plugins.folder")),
                )
                .on_hover_text(folder)
                .clicked()
            {
                todo = Some(Do::PluginFolder);
            }
        });
        if self.plugins_changed {
            ui.add_space(8.0);
            ui.label(RichText::new(tr(l, "ui.plugins.restart")).color(t.warn));
        }
        ui.add_space(12.0);
        if reg.packages.is_empty() {
            ui.label(RichText::new(tr(l, "ui.plugins.none")).color(t.text_weak));
            return todo;
        }
        egui::ScrollArea::vertical()
            .id_salt("backstage-plugins")
            .show(ui, |ui| {
                for p in &reg.packages {
                    if let Some(d) = plugin_card(ui, l, p, !disabled.contains(&p.id)) {
                        todo = Some(d);
                    }
                    ui.add_space(8.0);
                }
            });
        todo
    }

    fn plugin_enable(&mut self, id: &str, on: bool) {
        let Some(home) = app_api::plugins::home() else {
            return;
        };
        match app_api::plugins::set_enabled(&home, id, on) {
            Ok(()) => {
                self.plugin_disabled = Some(app_api::plugins::State::read(&home).disabled);
                self.plugins_changed = true;
            }
            Err(e) => self.error(e),
        }
    }

    fn plugin_remove(&mut self, id: &str) {
        let Some(home) = app_api::plugins::home() else {
            return;
        };
        match app_api::plugins::remove(&home, id) {
            Ok(()) => {
                self.plugins_changed = true;
                self.info(tra(self.locale, "ui.plugins.removed", &[("id", id)]));
            }
            Err(e) => self.error(e),
        }
    }

    fn plugin_install(&mut self) {
        let Some(home) = app_api::plugins::home() else {
            return self.error(tr(self.locale, "ui.plugins.no_home"));
        };
        let Some(dir) = rfd::FileDialog::new()
            .set_title(tr(self.locale, "ui.plugins.install"))
            .pick_folder()
        else {
            return;
        };
        let mut r = app_api::plugins::install(&home, &dir, false);
        if r.as_ref().is_err_and(|e| e.contains("already installed"))
            && rfd::MessageDialog::new()
                .set_title(tr(self.locale, "ui.plugins.install"))
                .set_description(tr(self.locale, "ui.plugins.replace"))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                == rfd::MessageDialogResult::Yes
        {
            r = app_api::plugins::install(&home, &dir, true);
        }
        match r {
            Ok(m) => {
                self.plugins_changed = true;
                self.plugin_disabled = Some(app_api::plugins::State::read(&home).disabled);
                let name = m.name.get(self.locale.tag()).to_string();
                self.info(tra(
                    self.locale,
                    "ui.plugins.installed_msg",
                    &[("name", &name), ("version", &m.version)],
                ));
            }
            Err(e) => self.error(e),
        }
    }

    /// Opens the plugins folder in the system's file manager (created if missing).
    fn plugin_folder(&mut self) {
        let Some(home) = app_api::plugins::home() else {
            return;
        };
        let dir = app_api::plugins::plugins_dir(&home);
        let _ = std::fs::create_dir_all(&dir);
        let opener = if cfg!(windows) {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        if let Err(e) = std::process::Command::new(opener).arg(&dir).spawn() {
            self.error(format!("{}: {e}", dir.display()));
        }
    }
}

/// One package of the Plugins page; `on` is its switch as chosen this session.
fn plugin_card(ui: &mut Ui, l: Locale, p: &app_api::plugins::Package, on: bool) -> Option<Do> {
    let t = crate::theme::of(ui);
    let lt = l.tag();
    let mut todo = None;
    egui::Frame::new()
        .fill(t.bg_faint)
        .corner_radius(6.0)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let version = p
                    .manifest
                    .as_ref()
                    .map(|m| m.version.clone())
                    .unwrap_or_default();
                ui.label(RichText::new(p.name(lt)).size(15.0).strong().color(t.text));
                ui.label(RichText::new(format!("{} {version}", p.id)).color(t.text_weak));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if p.source == app_api::plugins::Source::Installed
                        && ui.button(tr(l, "ui.plugins.remove")).clicked()
                    {
                        todo = Some(Do::PluginRemove(p.id.clone()));
                    }
                    let mut v = on;
                    if p.manifest.is_some()
                        && ui.checkbox(&mut v, tr(l, "ui.plugins.enabled")).changed()
                    {
                        todo = Some(Do::PluginEnable(p.id.clone(), v));
                    }
                });
            });
            if let Some(m) = &p.manifest {
                if let Some(d) = &m.description {
                    ui.label(RichText::new(d.get(lt)).color(t.text));
                }
                let provides: Vec<String> = m
                    .provides()
                    .iter()
                    .map(|(k, n)| tra(l, &format!("ui.plugins.n_{k}"), &[("n", &n.to_string())]))
                    .collect();
                let mut who = vec![provides.join(" · ")];
                if !m.authors.is_empty() {
                    who.push(m.authors.join(", "));
                }
                if let Some(lic) = &m.license {
                    who.push(lic.clone());
                }
                ui.label(RichText::new(who.join("  —  ")).small().color(t.text_weak));
            }
            let source = match p.source {
                app_api::plugins::Source::Installed => tr(l, "ui.plugins.installed"),
                app_api::plugins::Source::Env => tr(l, "ui.plugins.from_env"),
            };
            ui.label(
                RichText::new(format!("{source} · {}", p.dir.display()))
                    .small()
                    .color(t.text_weak),
            );
            let status = match &p.error {
                Some(e) => Some(tra(l, "ui.plugins.broken", &[("error", e)])),
                None if p.active() != on => Some(tr(l, "ui.plugins.pending")),
                None => None,
            };
            if let Some(text) = status {
                ui.label(RichText::new(text).color(t.warn));
            }
        });
    todo
}

/// One row of the side column: an icon and a label; `current` marks the page shown.
fn side_row(ui: &mut Ui, icon: Glyph, label: &str, enabled: bool, current: bool) -> egui::Response {
    let t = crate::theme::of(ui);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), sense);
    let painter = ui.painter();
    if current {
        painter.rect_filled(rect, 6.0, t.accent.gamma_multiply(0.16));
    } else if enabled && r.hovered() {
        painter.rect_filled(rect, 6.0, t.border.gamma_multiply(0.6));
    }
    let color = match (enabled, current) {
        (false, _) => t.text_weak,
        (true, true) => t.accent,
        (true, false) => t.text,
    };
    let c = egui::pos2(rect.left() + 20.0, rect.center().y);
    match icon {
        Glyph::Back => {
            let s = egui::Stroke::new(1.6, color);
            painter.line_segment([c + egui::vec2(-6.0, 0.0), c + egui::vec2(6.0, 0.0)], s);
            painter.line_segment([c + egui::vec2(-6.0, 0.0), c + egui::vec2(-1.5, -4.5)], s);
            painter.line_segment([c + egui::vec2(-6.0, 0.0), c + egui::vec2(-1.5, 4.5)], s);
        }
        Glyph::Icon(icon) => {
            let tones = icons::Tones::of(ui.visuals(), enabled, current);
            icons::paint(painter, c, icon, icons::IconSize::Small, tones, None);
        }
        Glyph::None => {}
    }
    painter.text(
        egui::pos2(rect.left() + 40.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(14.0),
        color,
    );
    if enabled {
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        r
    }
}

/// The page's title.
fn page_title(ui: &mut Ui, text: &str) {
    let t = crate::theme::of(ui);
    ui.label(RichText::new(text).size(20.0).strong().color(t.text));
    ui.add_space(16.0);
}
