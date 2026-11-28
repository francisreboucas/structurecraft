//! Ribbon: quick access toolbar, tabs and groups of commands, in ConstructCraft's style.
//!
//! Large buttons carry a 32 px icon over their label, medium buttons a 24 px icon beside it
//! (stacks of two), small buttons a 16 px icon beside it (stacks of three) and the quick
//! access toolbar 16 px icons alone. The ribbon only reports an [`Action`]; the app runs it,
//! so every change still goes through the session's command pipeline.

use std::path::PathBuf;

use app_api::core_bim::Id;
use app_api::i18n::{Locale, UnitSystem};
use egui::{Align, Color32, Layout, Response, RichText, Sense, Stroke, StrokeKind, Ui, vec2};

use crate::icons::{self, Badge, Icon, IconSize, Tones};
use crate::view2d::ViewKind;
use crate::viewport::{ColorMode, Diagram, View, ViewOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Model,
    Analyze,
    View,
    Collaborate,
    /// Contextual tab, shown while elements are selected.
    Selection,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    New,
    Open,
    OpenRecent(PathBuf),
    Example,
    SaveAs,
    Close,
    Quit,
    Undo,
    Redo,
    Delete,
    Palette,
    Level,
    Beam,
    Column,
    Brace,
    Load,
    ShowAnalysis,
    /// Checks tab, filtered by design code (`None`: all codes).
    ShowChecks(Option<&'static str>),
    ShowIssues,
    ShowHistory,
    ShowProposals,
    ConnectAgent,
    View(View),
    Fit,
    Color(ColorMode),
    ToggleGrid,
    ToggleLoads,
    ToggleLabels,
    Language(Locale),
    Units(UnitSystem),
    Help,
    SelectSimilar,
    SelectSameKind,
    ClearSelection,
    ZoomSelection,
    Diagram(Diagram),
    Grids,
    ExportReport,
    ExportIfc,
    ExportDxf,
    Solver(app_api::SolverKind),
    ThreeD,
    Plan(Id),
    Elevation(Id),
}

/// What the ribbon needs to know about the app to draw itself.
pub struct State<'a> {
    pub locale: Locale,
    pub units: UnitSystem,
    pub has_session: bool,
    pub has_selection: bool,
    pub view: &'a ViewOptions,
    pub proposals: usize,
    pub issues: usize,
    pub recent: &'a [PathBuf],
    pub checks_filter: Option<&'static str>,
    /// Number of selected elements (the Selection tab shows while it is not zero).
    pub selection: usize,
    /// Design codes of the project's workspace ("nbr8800:2008").
    pub codes: Vec<&'static str>,
    pub solver: app_api::SolverKind,
    pub view_kind: ViewKind,
    /// Levels (bottom to top) and grid lines, for the 2D view menus.
    pub levels: Vec<(Id, String)>,
    pub grids: Vec<(Id, String)>,
    /// A placement tool is active (member buttons start click placement in 2D views).
    pub placing: bool,
}

const BIG_H: f32 = 66.0;
const MEDIUM_H: f32 = 31.0;
const SMALL_H: f32 = 21.0;
const RADIUS: f32 = 3.0;

fn tr(l: Locale, key: &str) -> String {
    app_api::i18n::tr(l, key, &[])
}

fn accent(ui: &Ui) -> Color32 {
    ui.visuals().selection.bg_fill
}

/// Paints the button ground for its state and returns the icon tones.
fn ground(ui: &Ui, rect: egui::Rect, r: &Response, enabled: bool, selected: bool) -> Tones {
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, RADIUS, accent(ui).gamma_multiply(0.35));
        p.rect_stroke(
            rect,
            RADIUS,
            Stroke::new(1.0, accent(ui)),
            StrokeKind::Inside,
        );
    } else if enabled && r.hovered() {
        let fill = if r.is_pointer_button_down_on() {
            ui.visuals().widgets.active.weak_bg_fill
        } else {
            ui.visuals().widgets.hovered.weak_bg_fill
        };
        p.rect_filled(rect, RADIUS, fill);
    }
    Tones::of(ui.visuals(), enabled, selected)
}

fn text_color(ui: &Ui, enabled: bool) -> Color32 {
    if enabled {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color().gamma_multiply(0.7)
    }
}

fn finish(r: Response, enabled: bool, label: &str, tip: Option<&str>) -> Response {
    let r = r.on_hover_text(tip.unwrap_or(label));
    if enabled {
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        r
    }
}

/// Large button: 32 px icon over a label of one or two lines (`|` breaks the line).
fn big(
    ui: &mut Ui,
    icon: Icon,
    badge: Option<Badge>,
    label: &str,
    enabled: bool,
    selected: bool,
) -> Response {
    let font = egui::FontId::proportional(12.0);
    let color = text_color(ui, enabled);
    let galleys: Vec<_> = label
        .split('|')
        .map(|l| {
            ui.painter()
                .layout_no_wrap(l.to_string(), font.clone(), color)
        })
        .collect();
    let text_w = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max);
    let width = (text_w + 12.0).max(50.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(vec2(width, BIG_H), sense);
    if ui.is_rect_visible(rect) {
        let tones = ground(ui, rect, &r, enabled, selected);
        let c = egui::pos2(rect.center().x, rect.top() + 5.0 + 16.0);
        icons::paint(ui.painter(), c, icon, IconSize::Large, tones, badge);
        let mut y = rect.top() + 5.0 + 32.0 + 3.0;
        for g in galleys {
            let s = g.size();
            ui.painter()
                .galley(egui::pos2(rect.center().x - s.x / 2.0, y), g, color);
            y += s.y - 1.0;
        }
    }
    finish(r, enabled, &label.replace('|', " "), None)
}

/// Medium (24 px) or small (16 px) button with the label beside the icon.
fn row(
    ui: &mut Ui,
    size: IconSize,
    icon: Icon,
    label: &str,
    width: f32,
    enabled: bool,
    selected: bool,
) -> Response {
    let h = if size == IconSize::Medium {
        MEDIUM_H
    } else {
        SMALL_H
    };
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(vec2(width, h), sense);
    if ui.is_rect_visible(rect) {
        let tones = ground(ui, rect, &r, enabled, selected);
        let side = size.points();
        let c = egui::pos2(rect.left() + 4.0 + side / 2.0, rect.center().y);
        icons::paint(ui.painter(), c, icon, size, tones, None);
        ui.painter().text(
            egui::pos2(rect.left() + 4.0 + side + 6.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(12.0),
            text_color(ui, enabled),
        );
    }
    finish(r, enabled, label, None)
}

/// Width of a stack: the widest label plus icon and padding.
fn stack_width(ui: &Ui, size: IconSize, labels: &[&str]) -> f32 {
    let font = egui::FontId::proportional(12.0);
    let w = labels
        .iter()
        .map(|l| {
            ui.painter()
                .layout_no_wrap(l.to_string(), font.clone(), Color32::WHITE)
                .size()
                .x
        })
        .fold(0.0, f32::max);
    w + size.points() + 18.0
}

/// One entry of a stack: icon, label, enabled, selected, action.
type Entry = (Icon, String, bool, bool, Action);

fn stack(ui: &mut Ui, size: IconSize, entries: Vec<Entry>, out: &mut Option<Action>) {
    let labels: Vec<&str> = entries.iter().map(|e| e.1.as_str()).collect();
    let width = stack_width(ui, size, &labels);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = if size == IconSize::Medium { 2.0 } else { 1.0 };
        ui.set_min_height(BIG_H);
        for (icon, label, enabled, selected, action) in entries {
            if row(ui, size, icon, &label, width, enabled, selected).clicked() {
                *out = Some(action);
            }
        }
    });
}

/// A group: its buttons over a caption, followed by a separator.
fn group(ui: &mut Ui, caption: &str, add: impl FnOnce(&mut Ui)) {
    let inner = ui.vertical(|ui| {
        let caption_w = ui
            .painter()
            .layout_no_wrap(
                caption.to_string(),
                egui::FontId::proportional(11.0),
                Color32::WHITE,
            )
            .size()
            .x;
        ui.set_min_width(caption_w + 8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            add(ui);
        });
        let w = ui.min_rect().width();
        ui.allocate_ui_with_layout(vec2(w, 14.0), Layout::top_down(Align::Center), |ui| {
            ui.label(
                RichText::new(caption)
                    .size(11.0)
                    .color(ui.visuals().weak_text_color()),
            );
        });
    });
    let h = inner.response.rect.height();
    let (r, _) = ui.allocate_exact_size(vec2(11.0, h), Sense::hover());
    ui.painter().vline(
        r.center().x,
        r.y_range().shrink(4.0),
        Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
    );
}

/// Square 16 px icon button (quick access toolbar).
fn quick(ui: &mut Ui, icon: Icon, tip: &str, enabled: bool) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(vec2(24.0, 24.0), sense);
    let tones = ground(ui, rect, &r, enabled, false);
    icons::paint(
        ui.painter(),
        rect.center(),
        icon,
        IconSize::Small,
        tones,
        None,
    );
    finish(r, enabled, tip, None).clicked()
}

fn tab_title(ui: &mut Ui, label: &str, active: bool) -> bool {
    let font = egui::FontId::proportional(13.0);
    let g = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, ui.visuals().text_color());
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 24.0, 26.0), Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(rect, RADIUS, ui.visuals().widgets.inactive.weak_bg_fill);
        p.hline(
            rect.x_range().shrink(6.0),
            rect.bottom() - 1.0,
            Stroke::new(2.0, accent(ui)),
        );
    } else if r.hovered() {
        p.rect_filled(rect, RADIUS, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let color = if active {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    p.galley(rect.center() - g.size() / 2.0, g, color);
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The File button and its menu.
fn file_menu(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let l = st.locale;
    let label = RichText::new(tr(l, "ui.menu.file"))
        .color(Color32::WHITE)
        .strong();
    let r = ui.add(
        egui::Button::new(label)
            .fill(accent(ui))
            .min_size(vec2(64.0, 26.0)),
    );
    egui::Popup::menu(&r).show(|ui| {
        ui.set_min_width(240.0);
        let mut item = |ui: &mut Ui, icon: Icon, key: &str, enabled: bool, action: Action| {
            if row(
                ui,
                IconSize::Medium,
                icon,
                &tr(l, key),
                230.0,
                enabled,
                false,
            )
            .clicked()
            {
                *out = Some(action);
                ui.close();
            }
        };
        item(ui, Icon::New, "ui.action.new", true, Action::New);
        item(ui, Icon::Open, "ui.action.open", true, Action::Open);
        item(
            ui,
            Icon::Example,
            "ui.action.example",
            true,
            Action::Example,
        );
        item(
            ui,
            Icon::SaveAs,
            "ui.action.save_as",
            st.has_session,
            Action::SaveAs,
        );
        item(
            ui,
            Icon::Export,
            "ui.action.export_ifc",
            st.has_session,
            Action::ExportIfc,
        );
        item(
            ui,
            Icon::Export,
            "ui.action.export_dxf",
            st.has_session && st.view_kind != ViewKind::ThreeD,
            Action::ExportDxf,
        );
        ui.separator();
        ui.label(RichText::new(tr(l, "ui.menu.recent")).strong());
        if st.recent.is_empty() {
            ui.weak(tr(l, "ui.recent.none"));
        }
        for p in st.recent {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if ui
                .button(name)
                .on_hover_text(p.display().to_string())
                .clicked()
            {
                *out = Some(Action::OpenRecent(p.clone()));
                ui.close();
            }
        }
        ui.separator();
        if ui
            .add_enabled(st.has_session, egui::Button::new(tr(l, "ui.action.close")))
            .clicked()
        {
            *out = Some(Action::Close);
            ui.close();
        }
        if ui.button(tr(l, "ui.action.quit")).clicked() {
            *out = Some(Action::Quit);
            ui.close();
        }
    });
}

/// Draws the ribbon and returns the action the user chose, if any.
pub fn show(ui: &mut Ui, tab: &mut Tab, st: &State) -> Option<Action> {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    let s = st.has_session;
    let mut out = None;

    // ---- quick access toolbar + tabs
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (icon, key, enabled, action) in [
            (Icon::New, "ui.action.new", true, Action::New),
            (Icon::Open, "ui.action.open", true, Action::Open),
            (Icon::SaveAs, "ui.action.save_as", s, Action::SaveAs),
            (Icon::Undo, "ui.action.undo", s, Action::Undo),
            (Icon::Redo, "ui.action.redo", s, Action::Redo),
        ] {
            if quick(ui, icon, &t(key), enabled) {
                out = Some(action);
            }
        }
        ui.add_space(10.0);
        file_menu(ui, st, &mut out);
        ui.add_space(4.0);
        for (tb, key) in [
            (Tab::Model, "ui.ribbon.tab.model"),
            (Tab::Analyze, "ui.ribbon.tab.analyze"),
            (Tab::View, "ui.ribbon.tab.view"),
            (Tab::Collaborate, "ui.ribbon.tab.collaborate"),
        ] {
            let mut label = t(key);
            if tb == Tab::Collaborate && st.proposals > 0 {
                label = format!("{label} ({})", st.proposals);
            }
            if tab_title(ui, &label, *tab == tb) {
                *tab = tb;
            }
        }
        if st.selection > 0 {
            let label = format!("{} ({})", t("ui.ribbon.tab.selection"), st.selection);
            if contextual_title(ui, &label, *tab == Tab::Selection) {
                *tab = Tab::Selection;
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if quick(ui, Icon::Help, &t("ui.menu.help"), true) {
                out = Some(Action::Help);
            }
            if quick(
                ui,
                Icon::Search,
                &format!("{} (Ctrl+K)", t("ui.action.palette")),
                s,
            ) {
                out = Some(Action::Palette);
            }
        });
    });

    // ---- groups of the active tab
    ui.add_space(2.0);
    egui::ScrollArea::horizontal()
        .id_salt("ribbon-body")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(BIG_H + 16.0);
                match tab {
                    Tab::Model => model_tab(ui, st, &mut out),
                    Tab::Analyze => analyze_tab(ui, st, &mut out),
                    Tab::View => view_tab(ui, st, &mut out),
                    Tab::Collaborate => collaborate_tab(ui, st, &mut out),
                    Tab::Selection => selection_tab(ui, st, &mut out),
                }
            });
        });
    out
}

fn model_tab(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    let s = st.has_session;
    group(ui, &t("ui.ribbon.group.project"), |ui| {
        if big(
            ui,
            Icon::New,
            Some(Badge::New),
            &t("ui.rb.new"),
            true,
            false,
        )
        .clicked()
        {
            *out = Some(Action::New);
        }
        if big(ui, Icon::Open, None, &t("ui.rb.open"), true, false).clicked() {
            *out = Some(Action::Open);
        }
        stack(
            ui,
            IconSize::Small,
            vec![
                (Icon::SaveAs, t("ui.rb.save_as"), s, false, Action::SaveAs),
                (
                    Icon::Example,
                    t("ui.rb.example"),
                    true,
                    false,
                    Action::Example,
                ),
            ],
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.levels"), |ui| {
        if big(
            ui,
            Icon::Level,
            Some(Badge::New),
            &t("ui.rb.level"),
            s,
            false,
        )
        .clicked()
        {
            *out = Some(Action::Level);
        }
        if big(ui, Icon::Axes, None, &t("ui.rb.axes"), s, false).clicked() {
            *out = Some(Action::Grids);
        }
    });
    group(ui, &t("ui.ribbon.group.members"), |ui| {
        for (icon, key, action) in [
            (Icon::Beam, "ui.rb.beam", Action::Beam),
            (Icon::Column, "ui.rb.column", Action::Column),
            (Icon::Brace, "ui.rb.brace", Action::Brace),
        ] {
            if big(ui, icon, None, &t(key), s, false).clicked() {
                *out = Some(action);
            }
        }
    });
    group(ui, &t("ui.ribbon.group.loads"), |ui| {
        if big(ui, Icon::Load, None, &t("ui.rb.load"), s, false).clicked() {
            *out = Some(Action::Load);
        }
    });
    group(ui, &t("ui.ribbon.group.edit"), |ui| {
        stack(
            ui,
            IconSize::Small,
            vec![
                (Icon::Undo, t("ui.action.undo"), s, false, Action::Undo),
                (Icon::Redo, t("ui.action.redo"), s, false, Action::Redo),
                (
                    Icon::Delete,
                    t("ui.rb.delete"),
                    s && st.has_selection,
                    false,
                    Action::Delete,
                ),
            ],
            out,
        );
        if big(ui, Icon::Search, None, &t("ui.rb.palette"), s, false).clicked() {
            *out = Some(Action::Palette);
        }
    });
}

fn analyze_tab(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    let s = st.has_session;
    group(ui, &t("ui.ribbon.group.analysis"), |ui| {
        if big(ui, Icon::Analyze, None, &t("ui.rb.results"), s, false).clicked() {
            *out = Some(Action::ShowAnalysis);
        }
        use app_api::SolverKind as K;
        stack(
            ui,
            IconSize::Small,
            vec![
                (
                    Icon::Column,
                    t("ui.rb.solver_frame"),
                    s,
                    st.solver == K::Frame,
                    Action::Solver(K::Frame),
                ),
                (
                    Icon::Brace,
                    t("ui.rb.solver_pinned"),
                    s,
                    st.solver == K::FramePinned,
                    Action::Solver(K::FramePinned),
                ),
                (
                    Icon::Beam,
                    t("ui.rb.solver_simple"),
                    s,
                    st.solver == K::SimpleSpan,
                    Action::Solver(K::SimpleSpan),
                ),
            ],
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.design"), |ui| {
        // one button per design code of the workspace
        for id in &st.codes {
            let alias = id.split(':').next().unwrap_or(id);
            let (icon, label) = match alias {
                "nbr8800" => (Icon::CheckSteel, t("ui.rb.check_steel")),
                "nbr6118" => (Icon::CheckConcrete, t("ui.rb.check_concrete")),
                other => (Icon::Utilization, other.to_uppercase()),
            };
            if big(ui, icon, None, &label, s, st.checks_filter == Some(alias)).clicked() {
                *out = Some(Action::ShowChecks(Some(alias)));
            }
        }
        if big(
            ui,
            Icon::Utilization,
            None,
            &t("ui.rb.all_checks"),
            s,
            false,
        )
        .clicked()
        {
            *out = Some(Action::ShowChecks(None));
        }
    });
    group(ui, &t("ui.ribbon.group.diagrams"), |ui| {
        for (icon, key, d) in [
            (Icon::DiagramMoment, "ui.rb.moment", Diagram::Moment),
            (Icon::DiagramShear, "ui.rb.shear", Diagram::Shear),
            (Icon::DiagramAxial, "ui.rb.axial", Diagram::Axial),
        ] {
            if big(ui, icon, None, &t(key), s, st.view.diagram == d).clicked() {
                *out = Some(Action::Diagram(d));
            }
        }
    });
    group(ui, &t("ui.ribbon.group.model_check"), |ui| {
        let label = format!("{}|({})", t("ui.rb.issues"), st.issues);
        if big(ui, Icon::Validate, None, &label, s, false).clicked() {
            *out = Some(Action::ShowIssues);
        }
    });
    group(ui, &t("ui.ribbon.group.report"), |ui| {
        if big(ui, Icon::Report, None, &t("ui.rb.report"), s, false).clicked() {
            *out = Some(Action::ExportReport);
        }
    });
    group(ui, &t("ui.ribbon.group.colors"), |ui| {
        stack(
            ui,
            IconSize::Medium,
            vec![
                (
                    Icon::Utilization,
                    t("ui.view.color_ratio"),
                    s,
                    st.view.color == ColorMode::Utilization,
                    Action::Color(ColorMode::Utilization),
                ),
                (
                    Icon::Material,
                    t("ui.view.color_material"),
                    s,
                    st.view.color == ColorMode::Material,
                    Action::Color(ColorMode::Material),
                ),
            ],
            out,
        );
    });
}

fn view_tab(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    let s = st.has_session;
    group(ui, &t("ui.ribbon.group.views2d"), |ui| {
        let in_plan = matches!(st.view_kind, ViewKind::Plan(_));
        let plan = big(
            ui,
            Icon::PlanView,
            None,
            &t("ui.rb.plan"),
            s && !st.levels.is_empty(),
            in_plan,
        );
        egui::Popup::menu(&plan).show(|ui| {
            for (id, name) in st.levels.iter().rev() {
                if ui
                    .radio(st.view_kind == ViewKind::Plan(*id), name)
                    .clicked()
                {
                    *out = Some(Action::Plan(*id));
                    ui.close();
                }
            }
        });
        let in_elev = matches!(st.view_kind, ViewKind::Elevation(_));
        let elev = big(
            ui,
            Icon::ElevationView,
            None,
            &t("ui.rb.elevation"),
            s && !st.grids.is_empty(),
            in_elev,
        );
        egui::Popup::menu(&elev).show(|ui| {
            for (id, name) in &st.grids {
                if ui
                    .radio(st.view_kind == ViewKind::Elevation(*id), name)
                    .clicked()
                {
                    *out = Some(Action::Elevation(*id));
                    ui.close();
                }
            }
        });
        if big(
            ui,
            Icon::ViewIso,
            None,
            "3D",
            s,
            st.view_kind == ViewKind::ThreeD,
        )
        .clicked()
        {
            *out = Some(Action::ThreeD);
        }
    });
    group(ui, &t("ui.ribbon.group.views"), |ui| {
        if big(ui, Icon::ViewIso, None, &t("ui.view.iso"), s, false).clicked() {
            *out = Some(Action::View(View::Iso));
        }
        stack(
            ui,
            IconSize::Small,
            vec![
                (
                    Icon::ViewFront,
                    t("ui.view.front"),
                    s,
                    false,
                    Action::View(View::Front),
                ),
                (
                    Icon::ViewSide,
                    t("ui.view.side"),
                    s,
                    false,
                    Action::View(View::Side),
                ),
                (
                    Icon::ViewTop,
                    t("ui.view.top"),
                    s,
                    false,
                    Action::View(View::Top),
                ),
            ],
            out,
        );
        if big(ui, Icon::ZoomFit, None, &t("ui.rb.fit"), s, false).clicked() {
            *out = Some(Action::Fit);
        }
    });
    group(ui, &t("ui.ribbon.group.display"), |ui| {
        stack(
            ui,
            IconSize::Small,
            vec![
                (
                    Icon::Grid,
                    t("ui.view.grid"),
                    s,
                    st.view.show_grid,
                    Action::ToggleGrid,
                ),
                (
                    Icon::Load,
                    t("ui.view.loads"),
                    s,
                    st.view.show_loads,
                    Action::ToggleLoads,
                ),
                (
                    Icon::Labels,
                    t("ui.view.labels"),
                    s,
                    st.view.show_labels,
                    Action::ToggleLabels,
                ),
            ],
            out,
        );
        stack(
            ui,
            IconSize::Medium,
            vec![
                (
                    Icon::Utilization,
                    t("ui.view.color_ratio"),
                    s,
                    st.view.color == ColorMode::Utilization,
                    Action::Color(ColorMode::Utilization),
                ),
                (
                    Icon::Material,
                    t("ui.view.color_material"),
                    s,
                    st.view.color == ColorMode::Material,
                    Action::Color(ColorMode::Material),
                ),
            ],
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.interface"), |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let width = 170.0;
            let lang = row(
                ui,
                IconSize::Medium,
                Icon::Language,
                &t("ui.settings.language"),
                width,
                true,
                false,
            );
            egui::Popup::menu(&lang).show(|ui| {
                for (loc, name) in [
                    (Locale::EnUs, "English (US)"),
                    (Locale::PtBr, "Português (Brasil)"),
                ] {
                    if ui.radio(st.locale == loc, name).clicked() {
                        *out = Some(Action::Language(loc));
                        ui.close();
                    }
                }
            });
            let units = row(
                ui,
                IconSize::Medium,
                Icon::Units,
                &t("ui.settings.units"),
                width,
                true,
                false,
            );
            egui::Popup::menu(&units).show(|ui| {
                for (u, name) in [
                    (UnitSystem::SiKn, "SI (m, kN, MPa)"),
                    (UnitSystem::MksTf, "MKS (m, tf, kgf/cm²)"),
                    (UnitSystem::Imperial, "Imperial (ft, kip, ksi)"),
                ] {
                    if ui.radio(st.units == u, name).clicked() {
                        *out = Some(Action::Units(u));
                        ui.close();
                    }
                }
            });
        });
    });
}

/// Contextual tab title, drawn on an accent ground like other CAD tools' selection tabs.
fn contextual_title(ui: &mut Ui, label: &str, active: bool) -> bool {
    let font = egui::FontId::proportional(13.0);
    let g = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::WHITE);
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 24.0, 26.0), Sense::click());
    let fill = if active {
        accent(ui)
    } else {
        accent(ui).gamma_multiply(0.55)
    };
    ui.painter().rect_filled(rect, RADIUS, fill);
    ui.painter()
        .galley(rect.center() - g.size() / 2.0, g, Color32::WHITE);
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn selection_tab(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    group(ui, &t("ui.ribbon.group.select"), |ui| {
        if big(
            ui,
            Icon::SelectSimilar,
            None,
            &t("ui.rb.select_similar"),
            true,
            false,
        )
        .clicked()
        {
            *out = Some(Action::SelectSimilar);
        }
        stack(
            ui,
            IconSize::Small,
            vec![
                (
                    Icon::SelectSimilar,
                    t("ui.rb.select_kind"),
                    true,
                    false,
                    Action::SelectSameKind,
                ),
                (
                    Icon::SelectClear,
                    t("ui.rb.select_clear"),
                    true,
                    false,
                    Action::ClearSelection,
                ),
            ],
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.navigate"), |ui| {
        if big(
            ui,
            Icon::ZoomFit,
            None,
            &t("ui.rb.zoom_selection"),
            true,
            false,
        )
        .clicked()
        {
            *out = Some(Action::ZoomSelection);
        }
    });
    group(ui, &t("ui.ribbon.group.edit"), |ui| {
        if big(ui, Icon::Delete, None, &t("ui.rb.delete"), true, false).clicked() {
            *out = Some(Action::Delete);
        }
        if big(ui, Icon::Load, None, &t("ui.rb.load"), true, false).clicked() {
            *out = Some(Action::Load);
        }
    });
}

fn collaborate_tab(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    let s = st.has_session;
    group(ui, &t("ui.ribbon.group.agents"), |ui| {
        let label = format!("{}|({})", t("ui.rb.proposals"), st.proposals);
        if big(ui, Icon::Agent, None, &label, s, st.proposals > 0).clicked() {
            *out = Some(Action::ShowProposals);
        }
        if big(ui, Icon::Connect, None, &t("ui.rb.connect"), s, false).clicked() {
            *out = Some(Action::ConnectAgent);
        }
    });
    group(ui, &t("ui.ribbon.group.audit"), |ui| {
        if big(ui, Icon::History, None, &t("ui.rb.history"), s, false).clicked() {
            *out = Some(Action::ShowHistory);
        }
    });
}
