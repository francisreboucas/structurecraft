//! Ribbon: the title row (app icon, quick access toolbar, window title, window buttons), then
//! the File button, the tabs and the command search, then the groups of the active tab.
//!
//! Conventions (so every tab reads the same way):
//! - **Large buttons** (32 px icon over the label) are the main actions of a group; **stacks**
//!   of small buttons (16 px icon beside the label, three per column) are secondary ones.
//! - A button that opens a menu shows a chevron ▾ under (large) or beside (small) its label.
//! - On/off options (show grid, panels…) are **check rows**: a check box, not a filled button,
//!   so "on" never looks like "pressed by mistake". A filled tint marks the *current* choice
//!   among exclusive options (the active view, the diagram shown).
//! - A group whose commands have a full dialog shows a **launcher** ↘ beside its caption.
//! - Tooltips give the name, the shortcut and, for a disabled button, why it is disabled.
//! - Preferences (language, units, theme) live in File → Preferences, not on a tab.
//!
//! The ribbon only reports an [`Action`]; the app runs it, so every change still goes through
//! the session's command pipeline.

use std::path::PathBuf;

use app_api::core_bim::{Id, MaterialFamily, MemberKind, SheetTable, ViewRef};
use app_api::i18n::{Locale, UnitSystem};
use egui::{Align, Color32, Layout, Response, RichText, Sense, Stroke, Ui, vec2};

use crate::app::{Layout as DockLayout, Panel, table_key};
use crate::commands;
use crate::icons::{self, Badge, Icon, IconSize, Tones};
use crate::view2d::ViewKind;
use crate::viewport::{ColorMode, Diagram, View, ViewOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    /// Building, levels, steel and concrete members, types and editing.
    Model,
    /// Loads, support displacements and combinations.
    Loads,
    Analyze,
    View,
    Collaborate,
    /// Contextual tab, shown while elements are selected.
    Selection,
    /// Contextual tab, shown while a drawing sheet is on screen.
    Sheet,
}

pub use crate::commands::Action;

/// What the ribbon needs to know about the app to draw itself.
pub struct State<'a> {
    pub locale: Locale,
    /// Facts for command availability (tooltips explain disabled buttons).
    pub cmd: commands::Context,
    pub units: UnitSystem,
    pub theme: egui::ThemePreference,
    /// The project has analysis results / design checks (diagrams, calculation record).
    pub has_results: bool,
    pub has_checks: bool,
    pub properties_open: bool,
    /// Commands the user added to the quick access toolbar (registry label keys).
    pub quick_access: &'a [&'static str],
    /// Only the tab titles are shown.
    pub collapsed: bool,
    /// The File page (backstage) is open over the window.
    pub backstage: bool,
    /// The Home screen is shown: only the title row is drawn (Home has its own commands).
    pub home: bool,
    /// Panels currently open (their check rows show checked).
    pub open_panels: Vec<Panel>,
    pub has_session: bool,
    pub has_selection: bool,
    pub view: &'a ViewOptions,
    pub proposals: usize,
    pub issues: usize,
    pub recent: &'a [PathBuf],
    pub checks_filter: Option<&'static str>,
    /// Number of selected elements (the Selection tab shows while it is not zero).
    pub selection: usize,
    /// The project combines its loads by NBR 8681 (combination settings available).
    pub nbr8681: bool,
    /// The model's building has been set up (RFC 0013): *Edit building* instead of *New*.
    pub has_building: bool,
    /// Connections are drawn in detail (holes, washers, cuts), not schematically.
    pub detailed: bool,
    /// Design codes of the project's workspace ("nbr8800:2008").
    pub codes: Vec<&'static str>,
    pub solver: app_api::SolverKind,
    pub slabs: app_api::SlabModel,
    pub view_kind: ViewKind,
    /// Levels (bottom to top) and grid lines, for the 2D view menus.
    pub levels: Vec<(Id, String)>,
    pub grids: Vec<(Id, String)>,
    /// The drawing sheets in the order of the set, and the project's images.
    pub sheets: Vec<(Id, String)>,
    pub images: Vec<String>,
    /// Sheets in the layers' colours instead of black.
    pub sheet_color: bool,
    /// The annotation tool on.
    pub annotating: Option<crate::annot2d::NoteTool>,
    /// A placement tool is active (member buttons start click placement in 2D views).
    pub placing: bool,
    /// The window title, centered in the title row.
    pub title: &'a str,
    /// The app icon at the start of the title row.
    pub logo: Option<egui::TextureId>,
}

const BIG_H: f32 = 68.0;
const SMALL_H: f32 = 22.0;
const RADIUS: f32 = 4.0;
const LABEL_SIZE: f32 = 12.0;

fn tr(l: Locale, key: &str) -> String {
    app_api::i18n::tr(l, key, &[])
}

fn accent(ui: &Ui) -> Color32 {
    crate::theme::of(ui).accent
}

/// Paints the button ground for its state and returns the icon tones. `current` marks the
/// chosen option among exclusive ones: a quiet tint, never a heavy fill.
fn ground(ui: &Ui, rect: egui::Rect, r: &Response, enabled: bool, current: bool) -> Tones {
    let p = ui.painter();
    let t = crate::theme::of(ui);
    let dark = ui.visuals().dark_mode;
    if current {
        p.rect_filled(
            rect,
            RADIUS,
            t.accent.gamma_multiply(if dark { 0.22 } else { 0.14 }),
        );
    }
    if enabled && r.hovered() {
        let fill = if r.is_pointer_button_down_on() {
            ui.visuals().widgets.active.weak_bg_fill
        } else {
            ui.visuals().widgets.hovered.weak_bg_fill
        };
        p.rect_filled(rect, RADIUS, fill);
    }
    Tones::of(ui.visuals(), enabled, current)
}

fn text_color(ui: &Ui, enabled: bool) -> Color32 {
    if enabled {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color().gamma_multiply(0.7)
    }
}

fn finish(r: Response, enabled: bool) -> Response {
    if enabled {
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        r
    }
}

/// A small chevron pointing down (a button that opens a menu).
pub(crate) fn chevron(ui: &Ui, c: egui::Pos2, col: Color32) {
    let pts = vec![
        egui::pos2(c.x - 3.5, c.y - 1.5),
        egui::pos2(c.x, c.y + 2.0),
        egui::pos2(c.x + 3.5, c.y - 1.5),
    ];
    ui.painter()
        .add(egui::Shape::line(pts, Stroke::new(1.3, col)));
}

const TIP_KEY: &str = "ribbon-command-tips";
const QAT_KEY: &str = "ribbon-quick-access";

/// Shows the registry tooltip of `a` and reports a click. A right click offers to add the
/// command to (or remove it from) the quick access toolbar.
fn fire(r: Response, a: Action, out: &mut Option<Action>) {
    let r = with_tip(r, &a);
    if let Some(spec) = commands::get(&a).filter(|s| s.icon.is_some()) {
        let facts = r
            .ctx
            .data(|d| d.get_temp::<(Locale, commands::Context)>(egui::Id::new(TIP_KEY)));
        let quick = r
            .ctx
            .data(|d| d.get_temp::<Vec<&'static str>>(egui::Id::new(QAT_KEY)))
            .unwrap_or_default();
        if let Some((l, _)) = facts {
            let key = if quick.contains(&spec.label) {
                "ui.qat.remove"
            } else {
                "ui.qat.add"
            };
            r.context_menu(|ui| {
                if ui.button(tr(l, key)).clicked() {
                    *out = Some(Action::ToggleQuickAccess(spec.label));
                    ui.close();
                }
            });
        }
    }
    if r.clicked() {
        *out = Some(a);
    }
}

/// Rich tooltip of a registered command: name and shortcut, then why it is disabled.
fn with_tip(r: Response, a: &Action) -> Response {
    let Some(spec) = commands::get(a) else {
        return r;
    };
    let facts = r
        .ctx
        .data(|d| d.get_temp::<(Locale, commands::Context)>(egui::Id::new(TIP_KEY)));
    let Some((l, c)) = facts else { return r };
    let ctx = r.ctx.clone();
    let show = |ui: &mut Ui| tip_ui(ui, &ctx, spec, l, &c);
    r.on_hover_ui(show)
        .on_disabled_hover_ui(|ui| tip_ui(ui, &ctx, spec, l, &c))
}

fn tip_ui(
    ui: &mut Ui,
    ctx: &egui::Context,
    spec: &commands::Spec,
    l: Locale,
    c: &commands::Context,
) {
    let t = crate::theme::of(ui);
    ui.set_max_width(280.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(spec.title(l)).strong().color(t.text));
        if let Some(k) = spec.shortcut_text(ctx) {
            ui.label(RichText::new(k).monospace().size(11.0).color(t.text_weak));
        }
    });
    if let Err(why) = spec.available(c) {
        ui.label(RichText::new(tr(l, why)).color(t.warn));
    }
}

/// Plain tooltip for buttons that are not registry commands (menus).
fn plain_tip(r: Response, text: &str) -> Response {
    r.on_hover_text(text)
}

/// Large button: 32 px icon over a label of one or two lines (`|` breaks the line); `menu`
/// adds a chevron under the label.
fn big_ex(
    ui: &mut Ui,
    icon: Icon,
    badge: Option<Badge>,
    label: &str,
    enabled: bool,
    current: bool,
    menu: bool,
) -> Response {
    let font = egui::FontId::proportional(LABEL_SIZE);
    let color = text_color(ui, enabled);
    let galleys: Vec<_> = label
        .split('|')
        .map(|l| {
            ui.painter()
                .layout_no_wrap(l.to_string(), font.clone(), color)
        })
        .collect();
    let text_w = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max);
    // a menu button keeps room for the chevron beside its last line
    let last_w = galleys.last().map_or(0.0, |g| g.size().x);
    let extra = if menu {
        ((last_w + 14.0) - text_w).max(0.0)
    } else {
        0.0
    };
    let width = (text_w + 14.0 + extra).max(52.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(vec2(width, BIG_H), sense);
    if ui.is_rect_visible(rect) {
        let tones = ground(ui, rect, &r, enabled, current);
        let c = egui::pos2(rect.center().x, rect.top() + 6.0 + 16.0);
        icons::paint(ui.painter(), c, icon, IconSize::Large, tones, badge);
        let mut y = rect.top() + 6.0 + 32.0 + 4.0;
        let n = galleys.len();
        for (i, g) in galleys.into_iter().enumerate() {
            let s = g.size();
            let shift = if menu && i + 1 == n { 6.0 } else { 0.0 };
            let x = rect.center().x - s.x / 2.0 - shift;
            if menu && i + 1 == n {
                chevron(ui, egui::pos2(x + s.x + 8.0, y + s.y / 2.0), color);
            }
            ui.painter().galley(egui::pos2(x, y), g, color);
            y += s.y - 1.0;
        }
    }
    finish(r, enabled)
}

fn big(
    ui: &mut Ui,
    icon: Icon,
    badge: Option<Badge>,
    label: &str,
    enabled: bool,
    current: bool,
) -> Response {
    big_ex(ui, icon, badge, label, enabled, current, false)
}

/// Small button: 16 px icon beside the label; `menu` adds a chevron on the right.
fn row_ex(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    width: f32,
    enabled: bool,
    current: bool,
    menu: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(vec2(width, SMALL_H), sense);
    if ui.is_rect_visible(rect) {
        let tones = ground(ui, rect, &r, enabled, current);
        let c = egui::pos2(rect.left() + 5.0 + 8.0, rect.center().y);
        icons::paint(ui.painter(), c, icon, IconSize::Small, tones, None);
        let col = text_color(ui, enabled);
        ui.painter().text(
            egui::pos2(rect.left() + 5.0 + 16.0 + 6.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(LABEL_SIZE),
            col,
        );
        if menu {
            chevron(ui, egui::pos2(rect.right() - 8.0, rect.center().y), col);
        }
    }
    finish(r, enabled)
}

/// An on/off option: a check box and the label (show grid, show a panel…).
fn check_row(ui: &mut Ui, label: &str, width: f32, enabled: bool, on: bool) -> Response {
    let t = crate::theme::of(ui);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(vec2(width, SMALL_H), sense);
    if ui.is_rect_visible(rect) {
        ground(ui, rect, &r, enabled, false);
        let b = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 5.0 + 7.0, rect.center().y),
            vec2(13.0, 13.0),
        );
        let p = ui.painter();
        if on {
            p.rect_filled(b, 3.0, if enabled { t.accent } else { t.text_weak });
            let pts = vec![
                egui::pos2(b.left() + 3.0, b.center().y),
                egui::pos2(b.left() + 5.5, b.bottom() - 3.5),
                egui::pos2(b.right() - 3.0, b.top() + 3.5),
            ];
            p.add(egui::Shape::line(pts, Stroke::new(1.6, Color32::WHITE)));
        } else {
            p.rect_stroke(
                b,
                3.0,
                Stroke::new(1.2, t.text_weak),
                egui::StrokeKind::Inside,
            );
        }
        p.text(
            egui::pos2(rect.left() + 5.0 + 16.0 + 6.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(LABEL_SIZE),
            text_color(ui, enabled),
        );
    }
    finish(r, enabled)
}

/// Width of a column of small rows: the widest label plus icon, padding and a chevron.
fn stack_width(ui: &Ui, labels: &[&str]) -> f32 {
    let font = egui::FontId::proportional(LABEL_SIZE);
    let w = labels
        .iter()
        .map(|l| {
            ui.painter()
                .layout_no_wrap(l.to_string(), font.clone(), Color32::WHITE)
                .size()
                .x
        })
        .fold(0.0, f32::max);
    w + 16.0 + 24.0
}

/// One entry of a stack: icon, label, enabled, current, action.
type Entry = (Icon, String, bool, bool, Action);

/// A column of up to three small buttons.
fn stack(ui: &mut Ui, entries: Vec<Entry>, out: &mut Option<Action>) {
    let labels: Vec<&str> = entries.iter().map(|e| e.1.as_str()).collect();
    let width = stack_width(ui, &labels);
    column(ui, |ui| {
        for (icon, label, enabled, current, action) in entries {
            fire(
                row_ex(ui, icon, &label, width, enabled, current, false),
                action,
                out,
            );
        }
    });
}

/// A column of up to three check rows.
fn checks(ui: &mut Ui, entries: Vec<(String, bool, bool, Action)>, out: &mut Option<Action>) {
    let labels: Vec<&str> = entries.iter().map(|e| e.0.as_str()).collect();
    let width = stack_width(ui, &labels) - 4.0;
    column(ui, |ui| {
        for (label, enabled, on, action) in entries {
            fire(check_row(ui, &label, width, enabled, on), action, out);
        }
    });
}

fn column(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.set_min_height(BIG_H);
        add(ui);
    });
}

/// A group: its buttons over a caption, followed by a separator. With `launcher`, a small ↘
/// beside the caption opens the group's full dialog.
fn group(
    ui: &mut Ui,
    caption: &str,
    launcher: Option<Action>,
    add: impl FnOnce(&mut Ui),
) -> Option<Action> {
    let mut launched = None;
    let t = crate::theme::of(ui);
    let inner = ui.vertical(|ui| {
        let caption_w = ui
            .painter()
            .layout_no_wrap(
                caption.to_string(),
                egui::FontId::proportional(11.0),
                t.text,
            )
            .size()
            .x;
        ui.set_min_width(caption_w + if launcher.is_some() { 26.0 } else { 10.0 });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            add(ui);
        });
        let w = ui.min_rect().width();
        let (cap, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
        ui.painter().text(
            cap.center(),
            egui::Align2::CENTER_CENTER,
            caption,
            egui::FontId::proportional(11.0),
            t.text_weak,
        );
        if let Some(action) = launcher {
            let b = egui::Rect::from_center_size(
                egui::pos2(cap.right() - 7.0, cap.center().y),
                vec2(14.0, 14.0),
            );
            let r = ui.interact(b, ui.id().with(("launcher", caption)), Sense::click());
            let col = if r.hovered() { t.text } else { t.text_weak };
            if r.hovered() {
                ui.painter().rect_filled(b, 3.0, t.bg_faint);
            }
            let p = ui.painter();
            let (a, z) = (b.shrink(3.5).left_top(), b.shrink(3.5).right_bottom());
            p.line_segment([a, z], Stroke::new(1.2, col));
            p.line_segment([z, egui::pos2(z.x - 4.0, z.y)], Stroke::new(1.2, col));
            p.line_segment([z, egui::pos2(z.x, z.y - 4.0)], Stroke::new(1.2, col));
            let r = with_tip(r.on_hover_cursor(egui::CursorIcon::PointingHand), &action);
            if r.clicked() {
                launched = Some(action);
            }
        }
    });
    let h = inner.response.rect.height();
    let (r, _) = ui.allocate_exact_size(vec2(13.0, h), Sense::hover());
    ui.painter().vline(
        r.center().x,
        r.y_range().shrink(6.0),
        Stroke::new(1.0, t.border),
    );
    launched
}

/// Square 16 px icon button (quick access toolbar).
fn quick(ui: &mut Ui, icon: Icon, enabled: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(vec2(26.0, 26.0), sense);
    let tones = ground(ui, rect, &r, enabled, false);
    icons::paint(
        ui.painter(),
        rect.center(),
        icon,
        IconSize::Small,
        tones,
        None,
    );
    finish(r, enabled)
}

/// Chevron that collapses (pointing up) or expands (pointing down) the ribbon.
fn fold_button(ui: &mut Ui, collapsed: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
    ground(ui, rect, &r, true, false);
    let c = rect.center();
    let (dy, col) = (if collapsed { 2.5 } else { -2.5 }, text_color(ui, true));
    let pts = [
        egui::pos2(c.x - 5.0, c.y - dy),
        egui::pos2(c.x, c.y + dy),
        egui::pos2(c.x + 5.0, c.y - dy),
    ];
    ui.painter()
        .add(egui::Shape::line(pts.to_vec(), Stroke::new(1.5, col)));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A tab title; the active one is bold with an accent underline. A count shows as a pill.
fn tab_title(ui: &mut Ui, label: &str, count: usize, active: bool) -> Response {
    let t = crate::theme::of(ui);
    let font = egui::FontId::proportional(13.0);
    let ink = if active { t.text } else { t.text_weak };
    let g = ui.painter().layout_no_wrap(label.to_string(), font, ink);
    let pill = (count > 0).then(|| {
        ui.painter().layout_no_wrap(
            count.to_string(),
            egui::FontId::proportional(10.5),
            Color32::WHITE,
        )
    });
    let pill_w = pill.as_ref().map_or(0.0, |p| p.size().x + 12.0);
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 26.0 + pill_w, 28.0), Sense::click());
    let p = ui.painter();
    if r.hovered() && !active {
        p.rect_filled(rect, RADIUS, t.bg_faint);
    }
    let x = rect.left() + 13.0;
    p.galley(
        egui::pos2(x, rect.center().y - g.size().y / 2.0),
        g.clone(),
        ink,
    );
    if active {
        p.hline(
            egui::Rangef::new(rect.left() + 8.0, rect.right() - 8.0),
            rect.bottom() - 1.5,
            Stroke::new(2.5, accent(ui)),
        );
    }
    if let Some(pg) = pill {
        let pr = egui::Rect::from_min_size(
            egui::pos2(x + g.size().x + 6.0, rect.center().y - 8.0),
            vec2(pg.size().x + 10.0, 16.0),
        );
        p.rect_filled(pr, 8.0, t.agent);
        p.galley(pr.center() - pg.size() / 2.0, pg, Color32::WHITE);
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Contextual tab title (Selection): accent ground, like other CAD tools' selection tabs.
fn contextual_title(ui: &mut Ui, label: &str, active: bool) -> bool {
    let font = egui::FontId::proportional(13.0);
    let (fill, ink) = if active {
        (accent(ui), Color32::WHITE)
    } else {
        (accent(ui).gamma_multiply(0.18), accent(ui))
    };
    let g = ui.painter().layout_no_wrap(label.to_string(), font, ink);
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 26.0, 26.0), Sense::click());
    ui.painter().rect_filled(rect, RADIUS + 2.0, fill);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, ink);
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The File button: opens the File page (backstage) over the window.
fn file_button(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let t = crate::theme::of(ui);
    let label = RichText::new(tr(st.locale, "ui.menu.file"))
        .color(Color32::WHITE)
        .strong();
    let fill = if st.backstage {
        t.accent.gamma_multiply(0.8)
    } else {
        t.accent
    };
    let r = ui.add(
        egui::Button::new(label)
            .fill(fill)
            .corner_radius(RADIUS + 1.0)
            .min_size(vec2(72.0, 28.0)),
    );
    if r.clicked() {
        *out = Some(Action::FileMenu);
    }
}

/// Draws the ribbon and returns the action the user chose, if any.
pub fn show(ui: &mut Ui, tab: &mut Tab, st: &State) -> Option<Action> {
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(TIP_KEY), (st.locale, st.cmd)));
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(QAT_KEY), st.quick_access.to_vec()));
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    let mut out = None;

    // ---- on Home, the title row alone: logo · title · window buttons
    if st.home {
        crate::title_bar::row(ui, l, st.logo, st.title, |_| {});
        return out;
    }

    // ---- title row: icon · quick access toolbar · title (centered) · window buttons
    crate::title_bar::row(ui, l, st.logo, st.title, |ui| {
        let divider = |ui: &mut Ui| {
            let (div, _) = ui.allocate_exact_size(vec2(9.0, 18.0), Sense::hover());
            ui.painter().vline(
                div.center().x,
                div.y_range(),
                Stroke::new(1.0, crate::theme::of(ui).border),
            );
        };
        for (icon, action) in [
            (Icon::New, Action::New),
            (Icon::Open, Action::Open),
            (Icon::SaveAs, Action::SaveAs),
        ] {
            let enabled = commands::get(&action).is_none_or(|s| s.available(&st.cmd).is_ok());
            fire(quick(ui, icon, enabled), action, &mut out);
        }
        divider(ui);
        for (icon, action) in [(Icon::Undo, Action::Undo), (Icon::Redo, Action::Redo)] {
            let enabled = commands::get(&action).is_none_or(|s| s.available(&st.cmd).is_ok());
            fire(quick(ui, icon, enabled), action, &mut out);
        }
        // commands the user added (right click a ribbon button → Add to quick access)
        let added: Vec<_> = st
            .quick_access
            .iter()
            .filter_map(|key| commands::by_label(key))
            .filter_map(|spec| spec.icon.map(|icon| (icon, spec)))
            .collect();
        if !added.is_empty() {
            divider(ui);
        }
        for (icon, spec) in added {
            let enabled = spec.available(&st.cmd).is_ok();
            fire(quick(ui, icon, enabled), spec.action.clone(), &mut out);
        }
    });

    // ---- File · tabs · search, help, collapse
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        ui.add_space(4.0);
        file_button(ui, st, &mut out);
        ui.add_space(6.0);
        for (tb, key, count) in [
            (Tab::Model, "ui.ribbon.tab.model", 0),
            (Tab::Loads, "ui.ribbon.tab.loads", 0),
            (Tab::Analyze, "ui.ribbon.tab.analyze", 0),
            (Tab::View, "ui.ribbon.tab.view", 0),
            (Tab::Collaborate, "ui.ribbon.tab.collaborate", st.proposals),
        ] {
            let r = tab_title(
                ui,
                &t(key),
                count,
                *tab == tb && !st.collapsed && !st.backstage,
            );
            if r.double_clicked() {
                out = Some(Action::ToggleRibbon);
            } else if r.clicked() && st.backstage {
                out = Some(Action::FileMenu);
                *tab = tb;
            } else if r.clicked() {
                if st.collapsed {
                    out = Some(Action::ToggleRibbon);
                }
                *tab = tb;
            }
        }
        if matches!(st.view_kind, ViewKind::Sheet(_)) {
            ui.add_space(4.0);
            let on = *tab == Tab::Sheet && !st.collapsed;
            if contextual_title(ui, &t("ui.ribbon.tab.sheet"), on) {
                if st.collapsed {
                    out = Some(Action::ToggleRibbon);
                }
                *tab = Tab::Sheet;
            }
        }
        if st.selection > 0 {
            ui.add_space(4.0);
            let label = format!("{} ({})", t("ui.ribbon.tab.selection"), st.selection);
            if contextual_title(ui, &label, *tab == Tab::Selection && !st.collapsed) {
                if st.collapsed {
                    out = Some(Action::ToggleRibbon);
                }
                *tab = Tab::Selection;
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            fire(
                fold_button(ui, st.collapsed),
                Action::ToggleRibbon,
                &mut out,
            );
            fire(quick(ui, Icon::Help, true), Action::Help, &mut out);
            // the search box doubles as the command palette (Ctrl+K)
            let r = search_box(ui, &t("ui.ribbon.search"));
            fire(r, Action::Palette, &mut out);
        });
    });

    // ---- groups of the active tab (none under the File page)
    if st.collapsed || st.backstage {
        return out;
    }
    ui.add_space(4.0);
    egui::ScrollArea::horizontal()
        .id_salt("ribbon-body")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(BIG_H + 18.0);
                ui.add_space(4.0);
                match tab {
                    Tab::Model => model_tab(ui, st, &mut out),
                    Tab::Loads => loads_tab(ui, st, &mut out),
                    Tab::Analyze => analyze_tab(ui, st, &mut out),
                    Tab::View => view_tab(ui, st, &mut out),
                    Tab::Collaborate => collaborate_tab(ui, st, &mut out),
                    Tab::Selection => selection_tab(ui, st, &mut out),
                    Tab::Sheet => sheet_tab(ui, st, &mut out),
                }
            });
        });
    out
}

/// A search field look-alike that opens the command palette.
fn search_box(ui: &mut Ui, hint: &str) -> Response {
    let t = crate::theme::of(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(230.0, 26.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, 13.0, t.bg_input);
    p.rect_stroke(
        rect,
        13.0,
        Stroke::new(1.0, if r.hovered() { t.accent } else { t.border }),
        egui::StrokeKind::Inside,
    );
    let tones = Tones::of(ui.visuals(), true, false);
    icons::paint(
        p,
        egui::pos2(rect.left() + 15.0, rect.center().y),
        Icon::Search,
        IconSize::Small,
        tones,
        None,
    );
    p.text(
        egui::pos2(rect.left() + 30.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        hint,
        egui::FontId::proportional(12.0),
        t.text_weak,
    );
    p.text(
        egui::pos2(rect.right() - 12.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        "Ctrl+K",
        egui::FontId::monospace(10.5),
        t.text_weak,
    );
    r.on_hover_cursor(egui::CursorIcon::Text)
}

fn model_tab(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    let s = st.has_session;
    group(ui, &t("ui.ribbon.group.building"), None, |ui| {
        let (badge, label) = if st.has_building {
            (None, "ui.rb.edit_building")
        } else {
            (Some(Badge::New), "ui.rb.new_building")
        };
        fire(
            big(ui, Icon::Building, badge, &t(label), s, false),
            Action::Building,
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.levels"), None, |ui| {
        // the grid tools: a menu under the Axes button
        let r = big_ex(ui, Icon::Axes, None, &t("ui.rb.axes"), s, false, true);
        egui::Popup::menu(&r).show(|ui| {
            use crate::view2d::GridTool as G;
            ui.set_min_width(240.0);
            for (key, action) in [
                ("ui.grid.tool.line", Action::GridTool(G::Line)),
                ("ui.grid.tool.parallel", Action::GridTool(G::Parallel)),
                (
                    "ui.grid.tool.perpendicular",
                    Action::GridTool(G::Perpendicular),
                ),
                ("ui.grid.tool.rectangular", Action::Grids),
                ("ui.grid.tool.sector", Action::SectorGrid),
                ("ui.grid.tool.arc", Action::GridTool(G::Arc)),
                ("ui.grid.tool.dxf", Action::GridFromDxf),
            ] {
                if ui.button(t(key)).clicked() {
                    *out = Some(action);
                    ui.close();
                }
            }
        });
        fire(
            big(
                ui,
                Icon::Level,
                Some(Badge::New),
                &t("ui.rb.level"),
                s,
                false,
            ),
            Action::Level,
            out,
        );
        fire(
            big(ui, Icon::PlanView, None, &t("ui.rb.underlay"), s, false),
            Action::ImportUnderlay,
            out,
        );
    });
    material_group(ui, st, MaterialFamily::Steel, out);
    material_group(ui, st, MaterialFamily::Concrete, out);
    group(ui, &t("ui.ribbon.group.annotate"), None, |ui| {
        use crate::annot2d::NoteTool as N;
        for (icon, key, tool) in [
            (Icon::Dimension, "ui.rb.note_dimension", N::Dimension),
            (Icon::Note, "ui.rb.note_text", N::Text),
            (Icon::Labels, "ui.rb.note_tag", N::Tag),
        ] {
            let on = st.annotating == Some(tool);
            fire(
                big(ui, icon, None, &t(key), s && st.cmd.view_2d, on),
                Action::Annotate(tool),
                out,
            );
        }
    });
    group(ui, &t("ui.ribbon.group.types"), None, |ui| {
        fire(
            big(ui, Icon::Material, None, &t("ui.rb.types"), s, false),
            Action::TypeProperties,
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.edit"), None, |ui| {
        fire(
            big(
                ui,
                Icon::Delete,
                None,
                &t("ui.rb.delete"),
                st.cmd.selection > 0,
                false,
            ),
            Action::Delete,
            out,
        );
        stack(
            ui,
            vec![
                (
                    Icon::Labels,
                    t("ui.rb.rename"),
                    st.selection == 1,
                    false,
                    Action::Rename,
                ),
                (
                    Icon::SelectSimilar,
                    t("ui.rb.select_similar"),
                    st.selection > 0,
                    false,
                    Action::SelectSimilar,
                ),
                (
                    Icon::SelectClear,
                    t("ui.rb.select_clear"),
                    st.selection > 0,
                    false,
                    Action::ClearSelection,
                ),
            ],
            out,
        );
    });
}

/// The Loads tab: line loads, support displacements and the combination settings.
fn loads_tab(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    let s = st.has_session;
    group(ui, &t("ui.ribbon.group.loads"), None, |ui| {
        fire(
            big(ui, Icon::Load, None, &t("ui.rb.load"), s, false),
            Action::Load,
            out,
        );
        let mut entries = vec![(
            Icon::Load,
            t("ui.rb.support_displacement"),
            s,
            false,
            Action::SupportDisplacement,
        )];
        entries.push((Icon::Roof, t("ui.rb.roof_wind"), s, false, Action::RoofWind));
        if st.nbr8681 {
            entries.push((
                Icon::Combinations,
                t("ui.rb.combination_settings"),
                s,
                false,
                Action::CombinationSettings,
            ));
        }
        stack(ui, entries, out);
    });
}

/// One material's group on the Model tab: its members and, for concrete, the foundations.
/// Each group places only its own material, so a click never lands a member in the other one.
fn material_group(ui: &mut Ui, st: &State, family: MaterialFamily, out: &mut Option<Action>) {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    let s = st.has_session;
    let (caption, kinds): (&str, &[(Icon, &str, MemberKind)]) = match family {
        MaterialFamily::Steel => (
            "ui.ribbon.group.steel",
            &[
                (Icon::SteelBeam, "ui.rb.beam", MemberKind::Beam),
                (Icon::SteelColumn, "ui.rb.column", MemberKind::Column),
                (Icon::Brace, "ui.rb.brace", MemberKind::Brace),
            ],
        ),
        MaterialFamily::Concrete => (
            "ui.ribbon.group.concrete",
            &[
                (Icon::ConcreteBeam, "ui.rb.beam", MemberKind::Beam),
                (Icon::ConcreteColumn, "ui.rb.column", MemberKind::Column),
                (Icon::Wall, "ui.rb.wall", MemberKind::Wall),
            ],
        ),
    };
    group(ui, &t(caption), None, |ui| {
        for &(icon, key, kind) in kinds {
            if kind == MemberKind::Brace {
                // the bracing patterns: a menu under the button, so they are found
                let r = big_ex(ui, icon, None, &t(key), s, false, true);
                egui::Popup::menu(&r).show(|ui| {
                    ui.set_min_width(240.0);
                    for p in crate::bracing::BracePattern::ALL {
                        if ui.button(t(p.key())).clicked() {
                            *out = Some(Action::Brace(p));
                            ui.close();
                        }
                    }
                });
                continue;
            }
            fire(
                big(ui, icon, None, &t(key), s, false),
                Action::Member(kind, family),
                out,
            );
        }
        if family == MaterialFamily::Steel {
            fire(
                big(ui, Icon::Truss, None, &t("ui.rb.truss"), s, false),
                Action::Truss,
                out,
            );
            fire(
                big(ui, Icon::Roof, None, &t("ui.rb.roof"), s, false),
                Action::Roof,
                out,
            );
        }
        if family == MaterialFamily::Concrete {
            use crate::commands::Foundation as F;
            stack(
                ui,
                [
                    (Icon::Footing, "ui.rb.footing", F::Footing),
                    (Icon::StripFooting, "ui.rb.strip_footing", F::StripFooting),
                    (Icon::PileCap, "ui.rb.pile_cap", F::PileCap),
                ]
                .into_iter()
                .map(|(icon, key, kind)| (icon, t(key), s, false, Action::Foundation(kind)))
                .collect(),
                out,
            );
        }
    });
}

fn analyze_tab(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    let s = st.has_session;
    group(ui, &t("ui.ribbon.group.analysis"), None, |ui| {
        use app_api::SolverKind as K;
        let solvers = [
            (K::Frame, "ui.rb.solver_frame", "ui.rb.solver_frame_short"),
            (
                K::FramePinned,
                "ui.rb.solver_pinned",
                "ui.rb.solver_pinned_short",
            ),
            (
                K::FramePDelta,
                "ui.rb.solver_pdelta",
                "ui.rb.solver_pdelta_short",
            ),
            (
                K::FramePinnedPDelta,
                "ui.rb.solver_pinned_pdelta",
                "ui.rb.solver_pinned_pdelta_short",
            ),
            (
                K::SimpleSpan,
                "ui.rb.solver_simple",
                "ui.rb.solver_simple_short",
            ),
        ];
        let short = solvers
            .iter()
            .find(|(k, _, _)| *k == st.solver)
            .map_or(String::new(), |(_, _, s)| t(s));
        let r = big_ex(
            ui,
            Icon::Column,
            None,
            &format!("{}|{short}", t("ui.rb.solver")),
            s,
            false,
            true,
        );
        let r = plain_tip(r, &t("ui.rb.solver_tip"));
        egui::Popup::menu(&r).show(|ui| {
            ui.set_min_width(260.0);
            for (k, key, _) in solvers {
                if ui.radio(st.solver == k, t(key)).clicked() {
                    *out = Some(Action::Solver(k));
                    ui.close();
                }
            }
            ui.separator();
            for (k, key) in [
                (app_api::SlabModel::Grillage, "ui.rb.slabs_grillage"),
                (app_api::SlabModel::Shell, "ui.rb.slabs_shell"),
            ] {
                if ui.radio(st.slabs == k, t(key)).clicked() {
                    *out = Some(Action::Slabs(k));
                    ui.close();
                }
            }
        });
        fire(
            big(ui, Icon::Analyze, None, &t("ui.rb.results"), s, false),
            Action::ShowAnalysis,
            out,
        );
    });
    let launched = group(
        ui,
        &t("ui.ribbon.group.design"),
        Some(Action::ShowChecks(None)),
        |ui| {
            for id in &st.codes {
                let alias = id.split(':').next().unwrap_or(id);
                let (icon, label) = match alias {
                    "nbr8800" => (Icon::CheckSteel, t("ui.rb.check_steel")),
                    "nbr6118" => (Icon::CheckConcrete, t("ui.rb.check_concrete")),
                    other => (Icon::Utilization, other.to_uppercase()),
                };
                fire(
                    big(ui, icon, None, &label, s, st.checks_filter == Some(alias)),
                    Action::ShowChecks(Some(alias)),
                    out,
                );
            }
            fire(
                big(
                    ui,
                    Icon::Utilization,
                    None,
                    &t("ui.rb.all_checks"),
                    s,
                    st.checks_filter.is_none() && st.open_panels.contains(&Panel::Checks),
                ),
                Action::ShowChecks(None),
                out,
            );
        },
    );
    if launched.is_some() {
        *out = launched;
    }
    let launched = group(
        ui,
        &t("ui.ribbon.group.diagrams"),
        Some(Action::ShowAnalysis),
        |ui| {
            for (icon, key, d) in [
                (Icon::DiagramMoment, "ui.rb.moment", Diagram::Moment),
                (Icon::DiagramShear, "ui.rb.shear", Diagram::Shear),
                (Icon::DiagramAxial, "ui.rb.axial", Diagram::Axial),
            ] {
                fire(
                    big(
                        ui,
                        icon,
                        None,
                        &t(key),
                        s && st.has_results,
                        st.view.diagram == d,
                    ),
                    Action::Diagram(d),
                    out,
                );
            }
        },
    );
    if launched.is_some() {
        *out = launched;
    }
    group(ui, &t("ui.ribbon.group.results"), None, |ui| {
        fire(
            big(
                ui,
                Icon::Deformed,
                None,
                &t("ui.rb.deformed"),
                s && st.has_results,
                st.view.deformed,
            ),
            Action::ToggleDeformed,
            out,
        );
        color_menu(ui, st, out);
        let issues = if st.issues > 0 {
            format!("{}|({})", t("ui.rb.issues"), st.issues)
        } else {
            t("ui.rb.issues")
        };
        fire(
            big(ui, Icon::Validate, None, &issues, s, false),
            Action::ShowIssues,
            out,
        );
        fire(
            big(ui, Icon::Report, None, &t("ui.rb.report"), s, false),
            Action::ExportReport,
            out,
        );
    });
}

/// "Color by" as one button with a menu (two exclusive options).
fn color_menu(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    let (icon, current) = match st.view.color {
        ColorMode::Utilization => (Icon::Utilization, t("ui.view.color_ratio")),
        ColorMode::Material => (Icon::Material, t("ui.view.color_material")),
    };
    let r = big_ex(
        ui,
        icon,
        None,
        &format!("{}|{}", t("ui.rb.color_by"), current),
        st.has_session,
        false,
        true,
    );
    egui::Popup::menu(&r).show(|ui| {
        for (m, key) in [
            (ColorMode::Utilization, "ui.view.color_ratio"),
            (ColorMode::Material, "ui.view.color_material"),
        ] {
            if ui.radio(st.view.color == m, t(key)).clicked() {
                *out = Some(Action::Color(m));
                ui.close();
            }
        }
    });
}

fn view_tab(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    let s = st.has_session;
    group(ui, &t("ui.ribbon.group.views2d"), None, |ui| {
        let in_plan = matches!(st.view_kind, ViewKind::Plan(_));
        let plan = big_ex(
            ui,
            Icon::PlanView,
            None,
            &t("ui.rb.plan"),
            s && !st.levels.is_empty(),
            in_plan,
            true,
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
        let elev = big_ex(
            ui,
            Icon::ElevationView,
            None,
            &t("ui.rb.elevation"),
            s && !st.grids.is_empty(),
            in_elev,
            true,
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
        fire(
            big(
                ui,
                Icon::ViewIso,
                None,
                "3D",
                s,
                st.view_kind == ViewKind::ThreeD,
            ),
            Action::ThreeD,
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.sheets"), None, |ui| {
        let on = matches!(st.view_kind, ViewKind::Sheet(_));
        let r = big_ex(ui, Icon::Sheet, None, &t("ui.rb.sheets"), s, on, true);
        egui::Popup::menu(&r).show(|ui| {
            ui.set_min_width(160.0);
            for (id, number) in &st.sheets {
                if ui
                    .radio(st.view_kind == ViewKind::Sheet(*id), number)
                    .clicked()
                {
                    *out = Some(Action::Sheet(*id));
                    ui.close();
                }
            }
            if !st.sheets.is_empty() {
                ui.separator();
            }
            for a in [Action::NewSheet, Action::GenerateSheets] {
                if let Some(spec) = commands::get(&a)
                    && ui.button(spec.title(l)).clicked()
                {
                    *out = Some(a);
                    ui.close();
                }
            }
        });
        let any = s && !st.sheets.is_empty();
        let rows = [
            (Icon::Sheet, "ui.rb.sheet_new", s, Action::NewSheet),
            (
                Icon::TitleBlock,
                "ui.rb.sheet_library",
                s,
                Action::SheetLibrary,
            ),
            (
                Icon::Export,
                "ui.rb.sheet_export",
                any,
                Action::ExportSheets,
            ),
        ];
        let rows = rows.map(|(i, k, on, a)| (i, t(k), on, false, a));
        stack(ui, rows.into(), out);
    });
    group(ui, &t("ui.ribbon.group.camera"), None, |ui| {
        let in3d = s && st.view_kind == ViewKind::ThreeD;
        fire(
            big(ui, Icon::ViewIso, None, &t("ui.view.iso"), in3d, false),
            Action::View(View::Iso),
            out,
        );
        stack(
            ui,
            vec![
                (
                    Icon::ViewFront,
                    t("ui.view.front"),
                    in3d,
                    false,
                    Action::View(View::Front),
                ),
                (
                    Icon::ViewSide,
                    t("ui.view.side"),
                    in3d,
                    false,
                    Action::View(View::Side),
                ),
                (
                    Icon::ViewTop,
                    t("ui.view.top"),
                    in3d,
                    false,
                    Action::View(View::Top),
                ),
            ],
            out,
        );
        fire(
            big(ui, Icon::ZoomFit, None, &t("ui.rb.fit"), s, false),
            Action::Fit,
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.display"), None, |ui| {
        let mut rows = vec![
            (t("ui.view.grid"), s, st.view.show_grid, Action::ToggleGrid),
            (
                t("ui.view.loads"),
                s,
                st.view.show_loads,
                Action::ToggleLoads,
            ),
            (
                t("ui.view.labels"),
                s,
                st.view.show_labels,
                Action::ToggleLabels,
            ),
            (t("ui.view.detailed"), s, st.detailed, Action::ToggleDetail),
            (
                t("ui.view.rebar"),
                s,
                st.view.show_rebar,
                Action::ToggleRebar,
            ),
            (
                t("ui.view.connections"),
                s,
                st.view.show_connections,
                Action::ToggleConnections,
            ),
        ];
        // three rows a column, as the ribbon's height holds
        let rest = rows.split_off(3);
        fire(
            big(
                ui,
                Icon::Wireframe,
                None,
                &t("ui.rb.wireframe"),
                s,
                st.view.wireframe,
            ),
            Action::ToggleWireframe,
            out,
        );
        checks(ui, rows, out);
        checks(ui, rest, out);
        color_menu(ui, st, out);
        fire(
            big(
                ui,
                Icon::ZoomFit,
                None,
                &t("ui.rb.show_all"),
                st.cmd.hidden > 0,
                false,
            ),
            Action::ShowAll,
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.window"), None, |ui| {
        let panels = big_ex(ui, Icon::Panels, None, &t("ui.rb.panels"), s, false, true);
        egui::Popup::menu(&panels).show(|ui| {
            ui.set_min_width(260.0);
            for p in Panel::TOGGLABLE {
                let a = Action::TogglePanel(p);
                let mut on = st.open_panels.contains(&p);
                let key = commands::get(&a)
                    .and_then(|c| c.shortcut_text(ui.ctx()))
                    .unwrap_or_default();
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut on, t(p.label())).clicked() {
                        *out = Some(a.clone());
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.weak(key);
                    });
                });
            }
        });
        let layout = big_ex(ui, Icon::PlanView, None, &t("ui.rb.layout"), s, false, true);
        egui::Popup::menu(&layout).show(|ui| {
            ui.set_min_width(220.0);
            for lay in DockLayout::ALL {
                if ui.button(t(lay.label())).clicked() {
                    *out = Some(Action::Layout(lay));
                    ui.close();
                }
            }
            ui.separator();
            if ui.button(t("ui.layout.reset")).clicked() {
                *out = Some(Action::Layout(DockLayout::Modeling));
                ui.close();
            }
        });
    });
}

fn selection_tab(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    group(ui, &t("ui.ribbon.group.select"), None, |ui| {
        fire(
            big(
                ui,
                Icon::SelectSimilar,
                None,
                &t("ui.rb.select_similar"),
                true,
                false,
            ),
            Action::SelectSimilar,
            out,
        );
        stack(
            ui,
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
                (
                    Icon::ZoomFit,
                    t("ui.rb.zoom_selection").replace('|', " "),
                    true,
                    false,
                    Action::ZoomSelection,
                ),
            ],
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.visibility"), None, |ui| {
        stack(
            ui,
            vec![
                (
                    Icon::SelectSimilar,
                    t("ui.rb.isolate"),
                    true,
                    false,
                    Action::Isolate,
                ),
                (
                    Icon::SelectClear,
                    t("ui.rb.hide"),
                    true,
                    false,
                    Action::Hide,
                ),
                (
                    Icon::ZoomFit,
                    t("ui.rb.show_all"),
                    st.cmd.hidden > 0,
                    false,
                    Action::ShowAll,
                ),
            ],
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.inspect"), None, |ui| {
        fire(
            big(
                ui,
                Icon::Properties,
                None,
                &t("ui.rb.properties"),
                true,
                st.properties_open,
            ),
            Action::ShowPanel(Panel::Properties),
            out,
        );
        fire(
            big(
                ui,
                Icon::Material,
                None,
                &t("ui.rb.type_properties"),
                true,
                false,
            ),
            Action::TypeProperties,
            out,
        );
        fire(
            big(
                ui,
                Icon::Report,
                None,
                &t("ui.rb.check_report"),
                st.has_checks,
                false,
            ),
            Action::CheckReport,
            out,
        );
        stack(
            ui,
            [
                (Icon::DiagramMoment, "ui.rb.moment", Diagram::Moment),
                (Icon::DiagramShear, "ui.rb.shear", Diagram::Shear),
                (Icon::DiagramAxial, "ui.rb.axial", Diagram::Axial),
            ]
            .into_iter()
            .map(|(i, k, d)| {
                (
                    i,
                    t(k).replace('|', " "),
                    st.has_results,
                    st.view.diagram == d,
                    Action::Diagram(d),
                )
            })
            .collect(),
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.edit"), None, |ui| {
        fire(
            big(ui, Icon::Load, None, &t("ui.rb.load"), true, false),
            Action::Load,
            out,
        );
        fire(
            big(
                ui,
                Icon::Labels,
                None,
                &t("ui.rb.rename"),
                st.selection == 1,
                false,
            ),
            Action::Rename,
            out,
        );
        fire(
            big(ui, Icon::Delete, None, &t("ui.rb.delete"), true, false),
            Action::Delete,
            out,
        );
    });
}

/// The sheet on screen: what to place on it, its revision and the export.
fn sheet_tab(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    let one = |ui: &mut Ui, icon: Icon, key: &str, a: Action, out: &mut Option<Action>| {
        fire(big(ui, icon, None, &t(key), true, false), a, out);
    };
    group(ui, &t("ui.ribbon.group.place"), None, |ui| {
        let any = !st.levels.is_empty() || !st.grids.is_empty();
        let label = t("ui.rb.place_view");
        let r = big_ex(ui, Icon::PlanView, None, &label, any, false, true);
        egui::Popup::menu(&r).show(|ui| {
            ui.set_min_width(160.0);
            let plans = st
                .levels
                .iter()
                .rev()
                .map(|(id, n)| (ViewRef::Plan(*id), n));
            for (view, name) in plans {
                if ui.button(format!("{} {name}", t("ui.rb.plan"))).clicked() {
                    *out = Some(Action::SheetView(view));
                    ui.close();
                }
            }
            if !st.levels.is_empty() && !st.grids.is_empty() {
                ui.separator();
            }
            for (id, name) in &st.grids {
                let name = format!("{} {name}", t("ui.rb.elevation"));
                if ui.button(name).clicked() {
                    *out = Some(Action::SheetView(ViewRef::Elevation(*id)));
                    ui.close();
                }
            }
        });
        one(
            ui,
            Icon::Beam,
            "ui.rb.sheet_detail",
            Action::SheetDetail,
            out,
        );
        let label = t("ui.rb.sheet_table");
        let r = big_ex(ui, Icon::Table, None, &label, true, false, true);
        egui::Popup::menu(&r).show(|ui| {
            for table in SheetTable::ALL {
                if ui.button(t(table_key(table))).clicked() {
                    *out = Some(Action::SheetTable(table));
                    ui.close();
                }
            }
        });
        one(ui, Icon::Note, "ui.rb.sheet_note", Action::SheetNote, out);
        let label = t("ui.rb.sheet_image");
        let r = big_ex(ui, Icon::Image, None, &label, true, false, true);
        egui::Popup::menu(&r).show(|ui| {
            for name in &st.images {
                if ui.button(name).clicked() {
                    *out = Some(Action::SheetImage(Some(name.clone())));
                    ui.close();
                }
            }
            if !st.images.is_empty() {
                ui.separator();
            }
            if ui.button(t("ui.sheet.import_image")).clicked() {
                *out = Some(Action::SheetImage(None));
                ui.close();
            }
        });
    });
    group(ui, &t("ui.ribbon.group.sheet_set"), None, |ui| {
        one(
            ui,
            Icon::Revision,
            "ui.rb.sheet_revision",
            Action::SheetRevision,
            out,
        );
        let rows = [
            (Icon::Sheet, "ui.rb.sheet_new", Action::NewSheet),
            (
                Icon::TitleBlock,
                "ui.rb.sheet_library",
                Action::SheetLibrary,
            ),
            (Icon::Labels, "ui.rb.sheet_renumber", Action::RenumberSheets),
        ];
        let rows = rows.map(|(i, k, a)| (i, t(k), true, false, a));
        stack(ui, rows.into(), out);
    });
    group(ui, &t("ui.ribbon.group.output"), None, |ui| {
        one(
            ui,
            Icon::Export,
            "ui.rb.sheet_export",
            Action::ExportSheets,
            out,
        );
        one(ui, Icon::ZoomFit, "ui.rb.fit", Action::Fit, out);
        let color = t("ui.sheet.in_color");
        let a = Action::ToggleSheetColor;
        checks(ui, vec![(color, true, st.sheet_color, a)], out);
    });
}

fn collaborate_tab(ui: &mut Ui, st: &State, out: &mut Option<Action>) {
    let l = st.locale;
    let t = |k: &str| tr(l, k);
    let s = st.has_session;
    group(ui, &t("ui.ribbon.group.agents"), None, |ui| {
        let label = if st.proposals > 0 {
            format!("{}|({})", t("ui.rb.proposals"), st.proposals)
        } else {
            t("ui.rb.proposals")
        };
        fire(
            big(
                ui,
                Icon::Agent,
                None,
                &label,
                s,
                st.open_panels.contains(&Panel::Proposals),
            ),
            Action::ShowProposals,
            out,
        );
        fire(
            big(ui, Icon::Connect, None, &t("ui.rb.connect"), true, false),
            Action::ConnectAgent,
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.audit"), None, |ui| {
        fire(
            big(
                ui,
                Icon::History,
                None,
                &t("ui.rb.history"),
                s,
                st.open_panels.contains(&Panel::History),
            ),
            Action::ShowHistory,
            out,
        );
    });
    group(ui, &t("ui.ribbon.group.automation"), None, |ui| {
        fire(
            big(
                ui,
                Icon::Script,
                None,
                &t("ui.rb.script"),
                s,
                st.open_panels.contains(&Panel::Script),
            ),
            Action::ShowScript,
            out,
        );
    });
}
