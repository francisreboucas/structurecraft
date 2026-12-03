//! Workspace: the dockable panels around the viewport.
//!
//! Every panel is a tab of an `egui_dock` tree. Panels can be dragged to another edge, grouped as
//! tabs, floated in their own window, closed with ×, and reopened from the ribbon (View → Panels),
//! the palette or Ctrl+1…8 — in the group they were in when they were closed. The layout is saved
//! with the app settings; "Restore default layout" is always one click away.
//!
//! The dock tree is taken out of the app while it is drawn (the tabs need `&mut StructureApp`),
//! so panel changes requested from inside a tab are queued in `panel_ops` and applied after.

use egui_dock::{DockArea, DockState, NodeIndex, TabViewer};
use serde::{Deserialize, Serialize};

use super::*;

/// A dockable panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Panel {
    /// The model view (3D or 2D); the central document, never closed.
    Viewport,
    Navigator,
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
    pub const TOGGLABLE: [Panel; 10] = [
        Panel::Navigator,
        Panel::Views,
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
                let [view, _] = t.split_left(NodeIndex::root(), 0.18, vec![P::Navigator, P::Views]);
                let [view, _] =
                    t.split_right(view, 0.78, vec![P::Properties, P::Proposals, P::Components]);
                t.split_below(
                    view,
                    0.72,
                    vec![P::Checks, P::Analysis, P::Issues, P::History, P::Script],
                );
            }
            Layout::Analysis => {
                let [view, _] = t.split_left(NodeIndex::root(), 0.16, vec![P::Navigator, P::Views]);
                let [view, _] = t.split_right(view, 0.8, vec![P::Properties, P::Components]);
                let [_, bottom] = t.split_below(view, 0.55, vec![P::Checks, P::Issues]);
                t.split_right(bottom, 0.5, vec![P::Analysis, P::History]);
            }
            Layout::Review => {
                let [view, _] = t.split_left(NodeIndex::root(), 0.18, vec![P::Navigator, P::Views]);
                let [view, _] =
                    t.split_right(view, 0.68, vec![P::Proposals, P::Properties, P::Components]);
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
}

/// Storage key of the saved layout; bump the suffix when `Panel` changes incompatibly.
pub const STORAGE_KEY: &str = "dock.v1";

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
    let d: DockState<Panel> = serde_json::from_str(json).ok()?;
    d.find_tab(&Panel::Viewport).is_some().then_some(d)
}

impl StructureApp {
    /// A proposal that just arrived brings the Proposals panel forward (opening it if closed).
    pub(crate) fn bring_new_proposals_forward(&mut self) {
        let n = self.session.as_ref().map_or(0, |s| s.proposals().len());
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
        let style = crate::theme::dock_style(ui.style());
        DockArea::new(&mut dock)
            .id(egui::Id::new("workspace"))
            .style(style)
            .show_leaf_close_all_buttons(false)
            .show_leaf_collapse_buttons(false)
            .tab_context_menus(true)
            .show_inside(
                ui,
                &mut Tabs {
                    dark: ui.visuals().dark_mode,
                    app: self,
                },
            );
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
                match p.home() {
                    Home::Left => t.split_left(view, 0.8, vec![p]),
                    Home::Right => t.split_right(view, 0.78, vec![p]),
                    Home::Bottom => t.split_below(view, 0.72, vec![p]),
                };
            }
        }
    }
    if let Some(path) = dock.find_tab(&p) {
        let _ = dock.set_active_tab(path);
        dock.set_focused_node_and_surface(path.node_path());
    }
}

struct Tabs<'a> {
    /// The theme the panels are drawn in.
    dark: bool,
    app: &'a mut StructureApp,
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
                let n = s.map(|s| s.validate().len()).unwrap_or(0);
                if n > 0 { format!("{base} ({n})") } else { base }
            }
            Panel::Proposals => {
                let n = s.map(|s| s.proposals().len()).unwrap_or(0);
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
                        0.0,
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
        egui::WidgetText::from(text)
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut Panel) {
        let app = &mut *self.app;
        if *tab == Panel::Viewport {
            return app.viewport_panel(ui);
        }
        let pad = crate::theme::space::PANEL as i8;
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(pad, pad / 2 + 2))
            .show(ui, |ui| match tab {
                Panel::Viewport => {}
                Panel::Navigator => app.navigator(ui),
                Panel::Views => app.views_panel(ui),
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
        match tab {
            Panel::Viewport | Panel::Navigator | Panel::Properties | Panel::Components => {
                [false, false]
            }
            Panel::Views | Panel::Proposals => [false, true],
            _ => [true, true],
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
