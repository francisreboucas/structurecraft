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
            (Action::ExportIfc, "ui.backstage.ifc"),
            (Action::ExportDxf, "ui.backstage.dxf"),
            (Action::ExportReport, "ui.backstage.report"),
        ] {
            let Some(spec) = commands::get(&a) else {
                continue;
            };
            let mut why = spec.available(&c).err().map(|k| tr(l, k));
            if a == Action::ExportDxf && why.is_none() && self.view_kind == ViewKind::ThreeD {
                why = Some(tr(l, "ui.backstage.dxf_needs_2d"));
            }
            let enabled = why.is_none();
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
                spec.icon.unwrap_or(Icon::Export),
                icons::IconSize::Medium,
                tones,
                None,
            );
            let left = rect.left() + 48.0;
            ui.painter().text(
                egui::pos2(left, rect.top() + 17.0),
                egui::Align2::LEFT_CENTER,
                spec.title(l),
                egui::FontId::proportional(14.0),
                if enabled { t.text } else { t.text_weak },
            );
            let detail = why.clone().unwrap_or_else(|| tr(l, desc));
            let col = if enabled { t.text_weak } else { t.warn };
            let galley = ui.painter().layout(
                detail,
                egui::FontId::proportional(11.5),
                col,
                rect.width() - 56.0,
            );
            ui.painter()
                .galley(egui::pos2(left, rect.top() + 28.0), galley, col);
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && enabled {
                todo = Some(Do::Run(a));
            }
        }
        todo
    }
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
