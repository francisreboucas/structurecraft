//! Workspace: the dockable panels around the viewport.
//!
//! Every panel is a tab of an `egui_dock` tree. Panels can be dragged to another edge, grouped as
//! tabs, floated in their own window, closed with ×, and reopened from the ribbon (View → Panels),
//! the palette or Ctrl+1…8 — in the group they were in when they were closed. The layout is saved
//! with the app settings; "Restore default layout" is always one click away.
//!
//! The groups beside the viewport show their tabs in a vertical strip on their outer edge
//! (icon and name, turned on their side); the others keep a tab bar on top, icon beside the
//! name. Any group switches between the two from its context menu ("hide tab bar" in
//! `egui_dock`'s terms: a hidden tab bar is a vertical strip here).
//!
//! The dock tree is taken out of the app while it is drawn (the tabs need `&mut StructureApp`),
//! so panel changes requested from inside a tab are queued in `panel_ops` and applied after.

use egui::Rect;
use egui_dock::{DockArea, DockState, NodeIndex, TabViewer};
use serde::{Deserialize, Serialize};

use super::*;

/// A dockable panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Panel {
    /// The model view (3D or 2D); the central document, never closed.
    Viewport,
    /// The project tree: views, levels, grid lines, elements and load cases.
    Navigator,
    /// Former Views panel, now a branch of the navigator. Kept so that saved layouts naming it
    /// still load (`load` drops it); never shown.
    Views,
    Properties,
    Checks,
    Analysis,
    Issues,
    History,
    Proposals,
    /// Applications and components: the visual catalog of connections and assemblies.
    Components,
    /// Python scripts on the project (RFC 0009).
    Script,
}

/// Where a panel lives by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Home {
    Left,
    Right,
    Bottom,
}

impl Panel {
    /// The panels people can show and hide, in the order of the ribbon and of Ctrl+1…8.
    pub const TOGGLABLE: [Panel; 9] = [
        Panel::Navigator,
        Panel::Properties,
        Panel::Checks,
        Panel::Analysis,
        Panel::Issues,
        Panel::History,
        Panel::Proposals,
        Panel::Components,
        Panel::Script,
    ];

    /// i18n key of the tab title.
    pub fn label(self) -> &'static str {
        match self {
            Panel::Viewport => "ui.panel.viewport",
            Panel::Navigator => "ui.panel.navigator",
            Panel::Views => "ui.panel.views",
            Panel::Properties => "ui.panel.properties",
            Panel::Checks => "ui.panel.checks",
            Panel::Analysis => "ui.panel.analysis",
            Panel::Issues => "ui.panel.issues",
            Panel::History => "ui.panel.history",
            Panel::Proposals => "ui.panel.proposals",
            Panel::Components => "ui.panel.components",
            Panel::Script => "ui.panel.script",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Panel::Viewport => Icon::ViewIso,
            Panel::Navigator => Icon::Level,
            Panel::Views => Icon::PlanView,
            Panel::Properties => Icon::Properties,
            Panel::Checks => Icon::Utilization,
            Panel::Analysis => Icon::Analyze,
            Panel::Issues => Icon::Validate,
            Panel::History => Icon::History,
            Panel::Proposals => Icon::Agent,
            Panel::Components => Icon::Connect,
            Panel::Script => Icon::Script,
        }
    }

    fn home(self) -> Home {
        match self {
            Panel::Navigator | Panel::Views | Panel::Viewport => Home::Left,
            Panel::Properties | Panel::Proposals | Panel::Components => Home::Right,
            _ => Home::Bottom,
        }
    }
}

/// Named layouts (View → Panels → Layout).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// Navigator and properties beside the model; results below.
    Modeling,
    /// A tall results area with checks and forces side by side.
    Analysis,
    /// Agent proposals and history up front, for reviewing what an agent did.
    Review,
}

impl Layout {
    pub const ALL: [Layout; 3] = [Layout::Modeling, Layout::Analysis, Layout::Review];

    pub fn label(self) -> &'static str {
        match self {
            Layout::Modeling => "ui.layout.modeling",
            Layout::Analysis => "ui.layout.analysis",
            Layout::Review => "ui.layout.review",
        }
    }

    pub fn build(self) -> DockState<Panel> {
        use Panel as P;
        let mut d = DockState::new(vec![P::Viewport]);
        let t = d.main_surface_mut();
        match self {
            Layout::Modeling => {
                let [view, left] = t.split_left(NodeIndex::root(), 0.18, vec![P::Navigator]);
                let [view, right] =
                    t.split_right(view, 0.78, vec![P::Properties, P::Proposals, P::Components]);
                t[left].set_tab_bar_hidden(true);
                t[right].set_tab_bar_hidden(true);
                t.split_below(
                    view,
                    0.72,
                    vec![P::Checks, P::Analysis, P::Issues, P::History, P::Script],
                );
            }
            Layout::Analysis => {
                let [view, left] = t.split_left(NodeIndex::root(), 0.16, vec![P::Navigator]);
                let [view, right] = t.split_right(view, 0.8, vec![P::Properties, P::Components]);
                t[left].set_tab_bar_hidden(true);
                t[right].set_tab_bar_hidden(true);
                let [_, bottom] = t.split_below(view, 0.55, vec![P::Checks, P::Issues]);
                t.split_right(bottom, 0.5, vec![P::Analysis, P::History]);
            }
            Layout::Review => {
                let [view, left] = t.split_left(NodeIndex::root(), 0.18, vec![P::Navigator]);
                let [view, right] =
                    t.split_right(view, 0.68, vec![P::Proposals, P::Properties, P::Components]);
                t[left].set_tab_bar_hidden(true);
                t[right].set_tab_bar_hidden(true);
                t.split_below(
                    view,
                    0.7,
                    vec![P::History, P::Issues, P::Checks, P::Analysis],
                );
            }
        }
        d
    }
}

/// A queued change to the dock tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelOp {
    /// Open the panel if closed, bring it to the front and focus it.
    Show(Panel),
    /// Close it if open, else show it.
    Toggle(Panel),
    Layout(Layout),
    /// Shows the tabs of the panel's group in a vertical strip (true) or a tab bar on top.
    VerticalTabs(Panel, bool),
}

/// Storage key of the saved layout; bump the suffix when `Panel` changes incompatibly.
pub const STORAGE_KEY: &str = "dock.v2";
/// The layout saved before the side groups had vertical tabs (see [`migrate_v1`]).
pub const LEGACY_STORAGE_KEY: &str = "dock.v1";

/// The layout as JSON. Areas not laid out yet are NaN, which JSON cannot hold, so they are
/// zeroed (they are recomputed on the next frame anyway).
pub fn save(dock: &DockState<Panel>) -> Option<String> {
    let mut d = dock.clone();
    let fix = |r: egui::Rect| {
        if r.min.x.is_finite() && r.min.y.is_finite() && r.max.x.is_finite() && r.max.y.is_finite()
        {
            r
        } else {
            egui::Rect::ZERO
        }
    };
    for (_, node) in d.iter_all_nodes_mut() {
        if let Some(r) = node.rect() {
            node.set_rect(fix(r));
        }
        if let egui_dock::Node::Leaf(leaf) = node {
            leaf.viewport = fix(leaf.viewport);
        }
    }
    serde_json::to_string(&d).ok()
}

/// Saved layout, if it parses and still has the viewport.
pub fn load(json: &str) -> Option<DockState<Panel>> {
    let mut d: DockState<Panel> = serde_json::from_str(json).ok()?;
    // the Views panel became a branch of the navigator's tree
    while let Some(path) = d.find_tab(&Panel::Views) {
        d.remove_tab(path);
    }
    d.find_tab(&Panel::Viewport).is_some().then_some(d)
}

/// A layout saved before vertical tabs: the groups beside the viewport (taller than wide, or
/// holding only left and right panels when the size is not known) get vertical tabs.
pub fn migrate_v1(json: &str) -> Option<DockState<Panel>> {
    let mut d = load(json)?;
    for (_, leaf) in d.iter_leaves_mut() {
        let r = leaf.rect;
        let tall = if r.width() > 0.0 && r.height() > 0.0 {
            r.height() > r.width()
        } else {
            leaf.tabs.iter().all(|p| p.home() != Home::Bottom)
        };
        leaf.tab_bar_hidden = tall && !leaf.tabs.contains(&Panel::Viewport);
    }
    Some(d)
}

impl StructureApp {
    /// A proposal that just arrived brings the Proposals panel forward (opening it if closed).
    pub(crate) fn bring_new_proposals_forward(&mut self) {
        let n = self.session.as_ref().map_or(0, |s| s.proposal_count());
        if n > self.proposals_seen {
            self.request_panel(PanelOp::Show(Panel::Proposals));
        }
        self.proposals_seen = n;
    }

    pub(crate) fn panel_open(&self, p: Panel) -> bool {
        self.dock.as_ref().is_some_and(|d| d.find_tab(&p).is_some())
    }

    pub(crate) fn request_panel(&mut self, op: PanelOp) {
        self.panel_ops.push(op);
    }

    /// Applies the queued panel changes (the dock must be in place).
    pub(crate) fn apply_panel_ops(&mut self) {
        let ops = std::mem::take(&mut self.panel_ops);
        let Some(dock) = self.dock.as_mut() else {
            return;
        };
        for op in ops {
            match op {
                PanelOp::Layout(l) => *dock = l.build(),
                PanelOp::Toggle(p) if p != Panel::Viewport => {
                    if let Some(path) = dock.find_tab(&p) {
                        remember_home(&mut self.panel_homes, dock, p);
                        dock.remove_tab(path);
                    } else {
                        show(dock, &self.panel_homes, p);
                    }
                }
                PanelOp::Toggle(_) => {}
                PanelOp::Show(p) => show(dock, &self.panel_homes, p),
                PanelOp::VerticalTabs(p, v) => {
                    if let Some(path) = dock.find_tab(&p)
                        && let Ok(leaf) = dock.leaf_mut(path.node_path())
                    {
                        leaf.tab_bar_hidden = v && !leaf.tabs.contains(&Panel::Viewport);
                    }
                }
            }
        }
    }

    /// Draws the workspace in the central area.
    pub(crate) fn workspace(&mut self, ui: &mut Ui) {
        let Some(mut dock) = self.dock.take() else {
            return;
        };
        // where each open panel sits, so a panel closed with × comes back to the same group
        for p in Panel::TOGGLABLE {
            if dock.find_tab(&p).is_some() {
                remember_home(&mut self.panel_homes, &dock, p);
            }
        }
        let l = self.locale;
        let menu = &mut dock.translations.tab_context_menu;
        menu.close_button = tr(l, "ui.close");
        menu.eject_button = tr(l, "ui.dock.float");
        menu.hide_tab_bar_button = tr(l, "ui.dock.vertical_tabs");
        menu.show_tab_bar_button = tr(l, "ui.dock.horizontal_tabs");
        let (strips, active) = strips(&dock);
        // egui_dock shows the tab bar again on a group a tab is dragged out of; a group that
        // had vertical tabs keeps them
        let before: HashMap<Panel, (bool, usize)> = dock
            .iter_leaves()
            .flat_map(|(_, leaf)| {
                let entry = (leaf.tab_bar_hidden, leaf.tabs.len());
                leaf.tabs.iter().map(move |p| (*p, entry))
            })
            .collect();
        let style = crate::theme::dock_style(ui.style());
        DockArea::new(&mut dock)
            .id(egui::Id::new("workspace"))
            .style(style)
            .show_leaf_close_all_buttons(false)
            .show_leaf_collapse_buttons(false)
            .tab_context_menus(true)
            .hidable_tab_bars(true)
            .show_inside(
                ui,
                &mut Tabs {
                    dark: ui.visuals().dark_mode,
                    strips,
                    active,
                    app: self,
                },
            );
        for (_, leaf) in dock.iter_leaves_mut() {
            if leaf.tabs.contains(&Panel::Viewport) {
                leaf.tab_bar_hidden = false;
            } else if !leaf.tab_bar_hidden
                && !leaf.tabs.is_empty()
                && leaf.tabs.iter().all(|p| {
                    before
                        .get(p)
                        .is_some_and(|&(hidden, n)| hidden && leaf.tabs.len() < n)
                })
            {
                leaf.tab_bar_hidden = true;
            }
        }
        self.dock = Some(dock);
        self.apply_panel_ops();
    }
}

/// Records the other tabs of the panel's group, to reopen it beside them later.
fn remember_home(homes: &mut HashMap<Panel, Vec<Panel>>, dock: &DockState<Panel>, p: Panel) {
    let Some(path) = dock.find_tab(&p) else {
        return;
    };
    if let Ok(leaf) = dock.leaf(path.node_path()) {
        let mates: Vec<Panel> = leaf.tabs.iter().copied().filter(|t| *t != p).collect();
        homes.insert(p, mates);
    }
}

/// Opens `p` where it was (beside a tab it shared a group with), else in its default group,
/// else in a new group on its default side of the viewport; then focuses it.
fn show(dock: &mut DockState<Panel>, homes: &HashMap<Panel, Vec<Panel>>, p: Panel) {
    if dock.find_tab(&p).is_none() {
        let remembered = homes.get(&p).cloned().unwrap_or_default();
        let same_home = Panel::TOGGLABLE
            .into_iter()
            .filter(|q| *q != p && q.home() == p.home());
        let mate = remembered
            .into_iter()
            .chain(same_home)
            .filter(|q| *q != Panel::Viewport)
            .find_map(|q| dock.find_tab(&q));
        match mate {
            Some(path) => {
                if let Ok(leaf) = dock.leaf_mut(path.node_path()) {
                    leaf.append_tab(p);
                }
            }
            None => {
                let Some(view) = dock.find_main_surface_tab(&Panel::Viewport).map(|(n, _)| n)
                else {
                    return;
                };
                let t = dock.main_surface_mut();
                let [_, new] = match p.home() {
                    Home::Left => t.split_left(view, 0.8, vec![p]),
                    Home::Right => t.split_right(view, 0.78, vec![p]),
                    Home::Bottom => t.split_below(view, 0.72, vec![p]),
                };
                t[new].set_tab_bar_hidden(p.home() != Home::Bottom);
            }
        }
    }
    if let Some(path) = dock.find_tab(&p) {
        let _ = dock.set_active_tab(path);
        dock.set_focused_node_and_surface(path.node_path());
    }
}

/// Which edge of its group a vertical tab strip sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    Left,
    Right,
}

/// The vertical tab strip of a group: its tabs, the active one and the edge it sits on.
#[derive(Debug, Clone)]
struct Strip {
    tabs: Vec<Panel>,
    edge: Edge,
}

/// Width of a vertical tab strip.
const STRIP_WIDTH: f32 = 30.0;
/// Top of a strip left free to drag the group's active panel by (`egui_dock`'s grab area).
const STRIP_GRAB: f32 = 6.0;

/// The strip of every panel shown in a group with vertical tabs, and the active panels.
fn strips(dock: &DockState<Panel>) -> (HashMap<Panel, Strip>, Vec<Panel>) {
    let view = dock
        .iter_leaves()
        .find(|(_, leaf)| leaf.tabs.contains(&Panel::Viewport))
        .map(|(_, leaf)| leaf.rect.center().x)
        .filter(|x| x.is_finite());
    let mut out = HashMap::new();
    let mut active = Vec::new();
    for (_, leaf) in dock.iter_leaves() {
        if let Some(p) = leaf.tabs.get(leaf.active.0) {
            active.push(*p);
        }
        if !leaf.tab_bar_hidden || leaf.tabs.contains(&Panel::Viewport) {
            continue;
        }
        // the strip goes on the edge away from the viewport
        let x = leaf.rect.center().x;
        let edge = match view {
            Some(v) if x.is_finite() => {
                if x < v {
                    Edge::Left
                } else {
                    Edge::Right
                }
            }
            _ => match leaf.tabs.first().map(|p| p.home()) {
                Some(Home::Right) => Edge::Right,
                _ => Edge::Left,
            },
        };
        let strip = Strip {
            tabs: leaf.tabs.clone(),
            edge,
        };
        for p in &leaf.tabs {
            out.insert(*p, strip.clone());
        }
    }
    (out, active)
}

/// Room left before a tab title for its icon.
const TITLE_ICON_ROOM: f32 = 22.0;

struct Tabs<'a> {
    /// The theme the panels are drawn in.
    dark: bool,
    /// Panels in groups with vertical tabs.
    strips: HashMap<Panel, Strip>,
    /// The active panel of each group.
    active: Vec<Panel>,
    app: &'a mut StructureApp,
}

impl Tabs<'_> {
    /// The tab name with its count (problems, proposals), as the vertical strip shows it.
    fn short_title(&self, tab: Panel) -> String {
        let base = tr(self.app.locale, tab.label());
        let s = self.app.session.as_ref();
        let n = match tab {
            Panel::Issues => s.map_or(0, |_| self.app.issues.len()),
            Panel::Proposals => s.map_or(0, |s| s.proposal_count()),
            _ => 0,
        };
        if n > 0 { format!("{base} ({n})") } else { base }
    }

    /// The vertical strip of tabs on the group's outer edge, then the panel beside it.
    fn strip_ui(&mut self, ui: &mut Ui, tab: Panel, strip: &Strip) {
        let tk = crate::theme::for_dark(self.dark);
        let full = ui.available_rect_before_wrap();
        let (bar, content) = match strip.edge {
            Edge::Left => {
                let bar = Rect::from_min_size(full.min, egui::vec2(STRIP_WIDTH, full.height()));
                (
                    bar,
                    Rect::from_min_max(egui::pos2(bar.right(), full.top()), full.max),
                )
            }
            Edge::Right => {
                let bar = Rect::from_min_max(
                    egui::pos2(full.right() - STRIP_WIDTH, full.top()),
                    full.max,
                );
                (
                    bar,
                    Rect::from_min_max(full.min, egui::pos2(bar.left(), full.bottom())),
                )
            }
        };
        ui.allocate_rect(full, egui::Sense::hover());
        let painter = ui.painter_at(bar);
        painter.rect_filled(bar, 0.0, tk.bg_faint);
        let inner_x = match strip.edge {
            Edge::Left => bar.right() - 0.5,
            Edge::Right => bar.left() + 0.5,
        };
        painter.vline(inner_x, bar.y_range(), egui::Stroke::new(1.0, tk.border));

        let font = egui::FontId::proportional(crate::theme::text::BODY - 0.5);
        let icon = crate::icons::IconSize::Small.points();
        let (pad, gap) = (8.0, 6.0);
        let mut y = bar.top() + STRIP_GRAB;
        for &p in &strip.tabs {
            let galley = painter.layout_no_wrap(self.short_title(p), font.clone(), tk.text);
            let len = pad + icon + gap + galley.size().x + pad + 2.0;
            let rect = Rect::from_min_size(
                egui::pos2(bar.left(), y),
                egui::vec2(STRIP_WIDTH - 1.0, len),
            );
            let rect = match strip.edge {
                Edge::Left => rect,
                Edge::Right => rect.translate(egui::vec2(1.0, 0.0)),
            };
            y += len + 2.0;
            let resp = ui
                .interact(rect, ui.id().with(("strip", p)), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let current = p == tab;
            let bg = if current {
                tk.bg_panel
            } else if resp.hovered() {
                tk.hover
            } else {
                egui::Color32::TRANSPARENT
            };
            painter.rect_filled(rect, 3.0, bg);
            if current {
                let x = match strip.edge {
                    Edge::Left => rect.left() + 1.0,
                    Edge::Right => rect.right() - 1.0,
                };
                painter.vline(
                    x,
                    rect.shrink2(egui::vec2(0.0, 4.0)).y_range(),
                    egui::Stroke::new(2.0, tk.accent),
                );
            }
            let ink = if current || resp.hovered() {
                tk.text
            } else {
                tk.text_weak
            };
            let cx = rect.center().x;
            let (icon_y, text_shape) = match strip.edge {
                // read top to bottom: icon first, then the name turned clockwise
                Edge::Right => {
                    let top = rect.top() + pad + icon + gap;
                    let pos = egui::pos2(cx + galley.size().y / 2.0, top);
                    (
                        rect.top() + pad + icon / 2.0,
                        egui::epaint::TextShape::new(pos, galley, ink)
                            .with_angle(std::f32::consts::FRAC_PI_2),
                    )
                }
                // read bottom to top: the icon at the bottom, the name turned counterclockwise
                Edge::Left => {
                    let bottom = rect.bottom() - pad - icon - gap;
                    let pos = egui::pos2(cx - galley.size().y / 2.0, bottom);
                    (
                        rect.bottom() - pad - icon / 2.0,
                        egui::epaint::TextShape::new(pos, galley, ink)
                            .with_angle(-std::f32::consts::FRAC_PI_2),
                    )
                }
            };
            painter.add(text_shape);
            let tones = crate::icons::Tones {
                ink,
                tint: tk.accent.gamma_multiply(0.75),
            };
            crate::icons::paint(
                &painter,
                egui::pos2(cx, icon_y),
                p.icon(),
                crate::icons::IconSize::Small,
                tones,
                None,
            );
            if resp.clicked() && !current {
                self.app.request_panel(PanelOp::Show(p));
            }
            if resp.middle_clicked() {
                self.app.request_panel(PanelOp::Toggle(p));
            }
            resp.context_menu(|ui| {
                let l = self.app.locale;
                if ui.button(tr(l, "ui.dock.horizontal_tabs")).clicked() {
                    self.app.request_panel(PanelOp::VerticalTabs(p, false));
                    ui.close();
                }
                if ui.button(tr(l, "ui.close")).clicked() {
                    self.app.request_panel(PanelOp::Toggle(p));
                    ui.close();
                }
                ui.separator();
                if ui.button(tr(l, "ui.layout.reset")).clicked() {
                    self.app.request_panel(PanelOp::Layout(Layout::Modeling));
                    ui.close();
                }
            });
        }

        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(content.intersect(ui.clip_rect()));
        let [h, v] = scroll_bars(tab);
        if h || v {
            egui::ScrollArea::new([h, v])
                .id_salt(("strip-scroll", tab))
                .auto_shrink(false)
                .show(&mut child, |ui| self.panel_ui(ui, tab));
        } else {
            self.panel_ui(&mut child, tab);
        }
    }

    /// The panel's own content, in its frame.
    fn panel_ui(&mut self, ui: &mut Ui, tab: Panel) {
        let app = &mut *self.app;
        let pad = crate::theme::space::PANEL as i8;
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(pad, pad / 2 + 2))
            .show(ui, |ui| match tab {
                Panel::Viewport => {}
                Panel::Navigator => app.navigator(ui),
                // folded into the navigator's tree; dropped from saved layouts on load
                Panel::Views => {}
                Panel::Properties => app.properties(ui),
                Panel::Checks => app.checks_tab(ui),
                Panel::Analysis => app.analysis_tab(ui),
                Panel::Issues => app.issues_tab(ui),
                Panel::History => app.history_tab(ui),
                Panel::Proposals => app.proposals_tab(ui),
                Panel::Components => app.components_panel(ui),
                Panel::Script => app.script_panel(ui),
            });
    }
}

/// The scroll bars a panel's content needs.
fn scroll_bars(tab: Panel) -> [bool; 2] {
    match tab {
        Panel::Viewport | Panel::Navigator | Panel::Properties | Panel::Components => {
            [false, false]
        }
        Panel::Views | Panel::Proposals => [false, true],
        _ => [true, true],
    }
}

impl TabViewer for Tabs<'_> {
    type Tab = Panel;

    fn id(&mut self, tab: &mut Panel) -> egui::Id {
        egui::Id::new(("panel", *tab))
    }

    fn title(&mut self, tab: &mut Panel) -> egui::WidgetText {
        let l = self.app.locale;
        let base = tr(l, tab.label());
        let s = self.app.session.as_ref();
        let text = match tab {
            Panel::Issues => {
                let n = s.map_or(0, |_| self.app.issues.len());
                if n > 0 { format!("{base} ({n})") } else { base }
            }
            Panel::Proposals => {
                let n = s.map_or(0, |s| s.proposal_count());
                if n > 0 { format!("{base} ({n})") } else { base }
            }
            Panel::Viewport => match self.app.view_kind {
                ViewKind::ThreeD => format!("{base} · 3D"),
                ViewKind::Plan(id) => s
                    .and_then(|s| s.model().levels.get(&id).map(|lv| lv.name.clone()))
                    .map(|n| format!("{base} · {n}"))
                    .unwrap_or(base),
                ViewKind::Elevation(id) => s
                    .and_then(|s| s.model().grids.get(&id).map(|g| g.name.clone()))
                    .map(|n| format!("{base} · {}", tra(l, "ui.tree.axis", &[("name", &n)])))
                    .unwrap_or(base),
                ViewKind::Sheet(id) => s
                    .and_then(|s| s.model().sheets.get(&id).map(|s| s.number.clone()))
                    .map(|n| format!("{base} · {n}"))
                    .unwrap_or(base),
            },
            // the navigator names the project beside its title, muted
            Panel::Navigator => {
                let name = s.map(|s| s.model().info.name.clone()).unwrap_or_default();
                if name.is_empty() {
                    base
                } else {
                    let tk = crate::theme::for_dark(self.dark);
                    let mut job = egui::text::LayoutJob::default();
                    let font = egui::FontId::proportional(crate::theme::text::BODY);
                    job.append(
                        &base,
                        TITLE_ICON_ROOM,
                        egui::TextFormat::simple(font.clone(), egui::Color32::PLACEHOLDER),
                    );
                    job.append(
                        &name,
                        8.0,
                        egui::TextFormat::simple(egui::FontId::proportional(12.0), tk.text_faint),
                    );
                    return egui::WidgetText::from(job);
                }
            }
            _ => base,
        };
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &text,
            TITLE_ICON_ROOM,
            egui::TextFormat::simple(
                egui::FontId::proportional(crate::theme::text::BODY),
                egui::Color32::PLACEHOLDER,
            ),
        );
        egui::WidgetText::from(job)
    }

    /// The icon before the title, in the room the title leaves for it.
    fn on_tab_button(&mut self, tab: &mut Panel, response: &egui::Response) {
        if self.strips.contains_key(tab) || !response.rect.is_positive() {
            return;
        }
        let ctx = response.ctx.clone();
        let egui::WidgetText::LayoutJob(job) = self.title(tab) else {
            return;
        };
        let mut job = (*job).clone();
        job.wrap.max_width = f32::INFINITY;
        let width = ctx.fonts_mut(|f| f.layout_job(job)).size().x;
        // where egui_dock puts the title: centered in the tab, less the close button
        let close = if self.is_closeable(tab) {
            24.0 // egui_dock's TAB_CLOSE_BUTTON_SIZE (the tab bar is taller)
        } else {
            0.0
        };
        let mut text = response.rect;
        text.set_width(text.width() - close);
        let left = text.center().x - width / 2.0;
        let tk = crate::theme::for_dark(self.dark);
        let current = self.active.contains(tab);
        let ink = if current || response.hovered() {
            tk.text
        } else {
            tk.text_weak
        };
        let tones = crate::icons::Tones {
            ink,
            tint: tk.accent.gamma_multiply(0.75),
        };
        let painter = ctx
            .layer_painter(response.layer_id)
            .with_clip_rect(response.rect);
        let size = crate::icons::IconSize::Small;
        crate::icons::paint(
            &painter,
            egui::pos2(left + size.points() / 2.0, response.rect.center().y),
            tab.icon(),
            size,
            tones,
            None,
        );
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut Panel) {
        if *tab == Panel::Viewport {
            return self.app.viewport_panel(ui);
        }
        if let Some(strip) = self.strips.get(tab).cloned() {
            return self.strip_ui(ui, *tab, &strip);
        }
        self.panel_ui(ui, *tab);
    }

    fn tab_style_override(
        &self,
        tab: &Panel,
        global: &egui_dock::TabStyle,
    ) -> Option<egui_dock::TabStyle> {
        (*tab == Panel::Viewport).then(|| {
            let mut s = global.clone();
            s.tab_body.inner_margin = egui::Margin::ZERO;
            s.tab_body.stroke = egui::Stroke::NONE;
            s
        })
    }

    fn is_closeable(&self, tab: &Panel) -> bool {
        *tab != Panel::Viewport
    }

    fn allowed_in_windows(&self, tab: &mut Panel) -> bool {
        *tab != Panel::Viewport
    }

    fn scroll_bars(&self, tab: &Panel) -> [bool; 2] {
        // a panel beside a vertical strip scrolls on its own, so the strip stays put
        if self.strips.contains_key(tab) {
            [false, false]
        } else {
            scroll_bars(*tab)
        }
    }

    fn clear_background(&self, tab: &Panel) -> bool {
        *tab != Panel::Viewport
    }

    fn context_menu(&mut self, ui: &mut Ui, _tab: &mut Panel, _path: egui_dock::NodePath) {
        if ui.button(tr(self.app.locale, "ui.layout.reset")).clicked() {
            self.app.request_panel(PanelOp::Layout(Layout::Modeling));
            ui.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layout_holds_the_viewport_and_round_trips() {
        for l in Layout::ALL {
            let d = l.build();
            assert!(d.find_tab(&Panel::Viewport).is_some());
            let json = save(&d).unwrap();
            let back: Result<DockState<Panel>, _> = serde_json::from_str(&json);
            assert!(back.is_ok(), "{l:?}: {:?}", back.err());
            assert!(load(&json).is_some(), "{l:?}");
        }
        assert!(load("{}").is_none());
    }

    #[test]
    fn modeling_layout_shows_every_panel() {
        let d = Layout::Modeling.build();
        for p in Panel::TOGGLABLE {
            assert!(d.find_tab(&p).is_some(), "{p:?}");
        }
    }

    #[test]
    fn side_groups_have_vertical_tabs() {
        for l in Layout::ALL {
            let d = l.build();
            for (_, leaf) in d.iter_leaves() {
                let side = leaf.tabs.iter().all(|p| p.home() != Home::Bottom)
                    && !leaf.tabs.contains(&Panel::Viewport);
                assert_eq!(leaf.tab_bar_hidden, side, "{l:?}: {:?}", leaf.tabs);
            }
        }
    }

    #[test]
    fn a_v1_layout_gets_vertical_side_tabs() {
        let mut d = Layout::Modeling.build();
        for (_, leaf) in d.iter_leaves_mut() {
            leaf.tab_bar_hidden = false;
        }
        let d = migrate_v1(&save(&d).unwrap()).unwrap();
        let hidden = |p| {
            let path = d.find_tab(&p).unwrap();
            d.leaf(path.node_path()).unwrap().tab_bar_hidden
        };
        assert!(hidden(Panel::Navigator) && hidden(Panel::Properties));
        assert!(!hidden(Panel::Checks) && !hidden(Panel::Viewport));
    }

    #[test]
    fn closed_panel_reopens_in_its_group() {
        let mut d = Layout::Modeling.build();
        let mut homes = HashMap::new();
        remember_home(&mut homes, &d, Panel::Issues);
        let path = d.find_tab(&Panel::Issues).unwrap();
        d.remove_tab(path);
        assert!(d.find_tab(&Panel::Issues).is_none());
        show(&mut d, &homes, Panel::Issues);
        let back = d.find_tab(&Panel::Issues).unwrap();
        let checks = d.find_tab(&Panel::Checks).unwrap();
        assert_eq!(back.node_path(), checks.node_path());
    }

    #[test]
    fn a_panel_whose_group_is_gone_gets_a_new_one() {
        let mut d = Layout::Modeling.build();
        let homes = HashMap::new();
        for p in [Panel::Properties, Panel::Proposals] {
            let path = d.find_tab(&p).unwrap();
            d.remove_tab(path);
        }
        show(&mut d, &homes, Panel::Properties);
        assert!(d.find_tab(&Panel::Properties).is_some());
    }
}
