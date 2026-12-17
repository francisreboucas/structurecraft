//! The annotation tools (RFC 0016): dimensions, texts and tags in plans and elevations, their
//! selection, editing and deletion, and the scale of the 2D views. Each change is one command
//! or one transaction, so it is undone like any other.

use super::*;
use crate::annot2d::{self, NotePick, NoteTool};
use app_api::core_bim::{
    Anchor, AnchorTarget, Annotation, AnnotationKind, AnnotationState, DimensionDirection, End,
    ViewRef,
};

/// The scales offered; any other can be typed.
const SCALES: [u32; 6] = [20, 25, 50, 75, 100, 200];

/// The annotation tool on and the points it has picked.
#[derive(Debug, Clone)]
pub(crate) struct NoteToolState {
    pub tool: NoteTool,
    pub points: Vec<Anchor>,
}

/// A text being typed over the view: a new one, or the one of `edit`.
#[derive(Debug, Clone)]
pub(crate) struct NoteText {
    view: ViewRef,
    at: [f64; 2],
    leader: Option<Anchor>,
    edit: Option<Id>,
    text: String,
    /// Put the keyboard in the field on the next frame.
    focus: bool,
}

impl StructureApp {
    /// The annotation picked in the navigator or a view, while no element is selected.
    pub(crate) fn annotation_selected(&self) -> Option<Id> {
        let panels::TreeNode::Annotation(id) = self.tree_node else {
            return None;
        };
        (self.multi.is_empty() && self.annotation(id).is_some()).then_some(id)
    }

    fn annotation(&self, id: Id) -> Option<&Annotation> {
        self.session.as_ref()?.model().annotations.get(&id)
    }

    /// Picks an annotation: no element selected, its properties in the panel.
    pub(crate) fn pick_annotation(&mut self, id: Id) {
        self.select(None, false);
        self.tree_node = panels::TreeNode::Annotation(id);
    }

    /// Shows the view of an annotation.
    pub(crate) fn open_annotation_view(&mut self, view: ViewRef) {
        self.set_view(match view {
            ViewRef::Plan(id) => ViewKind::Plan(id),
            ViewRef::Elevation(id) => ViewKind::Elevation(id),
        });
    }

    /// Turns an annotation tool on, or off when it was on. The tag tool with elements selected
    /// tags those that show in the view, in one transaction.
    pub(crate) fn start_note(&mut self, tool: NoteTool) {
        let l = self.locale;
        let Some(view) = annot2d::view_ref(self.view_kind) else {
            return self.error(tr(l, "ui.cmd.need_2d"));
        };
        if self.note_tool.as_ref().is_some_and(|t| t.tool == tool) {
            self.note_tool = None;
            return;
        }
        if tool == NoteTool::Tag && !self.multi.is_empty() {
            return self.tag_selection(view);
        }
        self.roof_tool = None;
        self.comp_tool = None;
        self.found_tool = None;
        self.tool = Tool::Select;
        self.pending = None;
        self.align = None;
        self.grid_tool = None;
        self.note_tool = Some(NoteToolState {
            tool,
            points: vec![],
        });
    }

    fn tag_selection(&mut self, view: ViewRef) {
        let l = self.locale;
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        let cmds: Vec<Command> = self
            .multi
            .iter()
            .filter_map(|id| m.elements.get(id))
            .filter(|e| app_api::core_bim::annotation::tag_point(m, view, e).is_some())
            .map(|e| tag_command(view, e.id))
            .collect();
        if cmds.is_empty() {
            return self.info(tr(l, "ui.note.none_in_view"));
        }
        let intent = tra(l, "ui.intent.note_tags", &[("n", &cmds.len().to_string())]);
        self.run(&intent, cmds);
    }

    /// One step back (Esc): the text being typed, the points picked, then the tool.
    pub(crate) fn note_back(&mut self) -> bool {
        if self.note_text.take().is_some() {
            return true;
        }
        match self.note_tool.as_mut() {
            Some(t) if !t.points.is_empty() => {
                t.points.pop();
                true
            }
            Some(_) => {
                self.note_tool = None;
                true
            }
            None => false,
        }
    }

    /// What the tool on waits for, for the status bar.
    pub(crate) fn note_hint(&self) -> Option<(&'static str, &'static str)> {
        let t = self.note_tool.as_ref()?;
        Some(match t.tool {
            NoteTool::Dimension => (
                "ui.note.dimension",
                match t.points.len() {
                    0 => "ui.status.first_point",
                    1 => "ui.status.second_point",
                    _ => "ui.note.hint.line",
                },
            ),
            NoteTool::Text => ("ui.note.text", "ui.note.hint.text"),
            NoteTool::Tag => ("ui.note.tag", "ui.note.hint.tag"),
            NoteTool::Reattach { .. } if self.note_picks_element() => {
                ("ui.note.reattach", "ui.note.hint.tag")
            }
            NoteTool::Reattach { .. } => ("ui.note.reattach", "ui.note.hint.reattach"),
        })
    }

    /// The tool on picks an element instead of a point.
    pub(crate) fn note_picks_element(&self) -> bool {
        match self.note_tool.as_ref().map(|t| t.tool) {
            Some(NoteTool::Tag) => true,
            Some(NoteTool::Reattach { annotation, .. }) => self
                .annotation(annotation)
                .is_some_and(|a| matches!(a.kind, AnnotationKind::Tag { .. })),
            _ => false,
        }
    }

    /// A click of the annotation tool on.
    pub(crate) fn note_pick(&mut self, pick: NotePick) {
        let l = self.locale;
        let Some(view) = annot2d::view_ref(self.view_kind) else {
            return;
        };
        let Some(t) = self.note_tool.as_mut() else {
            return;
        };
        match (t.tool, pick) {
            (NoteTool::Dimension, NotePick::Point(p)) => t.points.push(p),
            (NoteTool::Dimension, NotePick::Line { direction, offset }) => {
                let [a, b] = t.points[..] else { return };
                t.points.clear();
                self.run(
                    &tr(l, "ui.intent.note_dimension"),
                    vec![Command::CreateDimension {
                        view: view.into(),
                        a: a.into(),
                        b: b.into(),
                        direction,
                        offset,
                        text_height: None,
                    }],
                );
            }
            (NoteTool::Text, NotePick::Text { at, leader }) => {
                // a click elsewhere keeps what was typed
                self.finish_note_text();
                self.note_text = Some(NoteText {
                    view,
                    at,
                    leader,
                    edit: None,
                    text: String::new(),
                    focus: true,
                });
            }
            (NoteTool::Tag, NotePick::Element(id)) => {
                let name = self.element_label(id);
                let intent = tra(l, "ui.intent.note_tag", &[("name", &name)]);
                self.run(&intent, vec![tag_command(view, id)]);
            }
            (NoteTool::Reattach { annotation, point }, pick) => {
                self.note_tool = None;
                self.reattach(annotation, point, pick);
            }
            _ => {}
        }
    }

    fn element_label(&self, id: Id) -> String {
        self.session
            .as_ref()
            .and_then(|s| s.model().elements.get(&id))
            .map(|e| e.label())
            .unwrap_or_default()
    }

    /// Gives a loose point a new target. A tag is made again on the element picked, with the
    /// same looks, in one transaction.
    fn reattach(&mut self, id: Id, point: usize, pick: NotePick) {
        let Some(a) = self.annotation(id).cloned() else {
            return;
        };
        let intent = tr(self.locale, "ui.intent.note_reattach");
        match (pick, &a.kind) {
            (NotePick::Point(p), _) => {
                let mut after = a.clone();
                match &mut after.kind {
                    AnnotationKind::Dimension { a: pa, b: pb, .. } => {
                        *(if point == 0 { pa } else { pb }) = p;
                    }
                    AnnotationKind::Text { leader, .. } => *leader = Some(p),
                    AnnotationKind::Tag { .. } => return,
                }
                if let Some(cmd) = annot2d::edit(&a, &after) {
                    self.run(&intent, vec![cmd]);
                }
            }
            (
                NotePick::Element(element),
                AnnotationKind::Tag {
                    offset,
                    fields,
                    leader,
                    ..
                },
            ) => {
                let before: BTreeSet<Id> = self.annotation_ids();
                let ok = self.run(
                    &intent,
                    vec![
                        Command::DeleteAnnotation {
                            annotation: id.to_string(),
                        },
                        Command::CreateTag {
                            view: a.view.into(),
                            element: element.to_string(),
                            offset: Some(*offset),
                            fields: Some(fields.clone()),
                            leader: *leader,
                            text_height: Some(a.text_height),
                        },
                    ],
                );
                if ok && let Some(new) = self.annotation_ids().difference(&before).next() {
                    self.pick_annotation(*new);
                }
            }
            _ => {}
        }
    }

    fn annotation_ids(&self) -> BTreeSet<Id> {
        self.session
            .as_ref()
            .map(|s| s.model().annotations.keys().copied().collect())
            .unwrap_or_default()
    }

    /// Starts the reattach tool on a point, in the annotation's view.
    pub(crate) fn start_reattach(&mut self, id: Id, point: usize) {
        let Some(view) = self.annotation(id).map(|a| a.view) else {
            return;
        };
        self.open_annotation_view(view);
        self.start_note(NoteTool::Reattach {
            annotation: id,
            point,
        });
    }

    /// Runs one edit of an annotation.
    pub(crate) fn edit_annotation(&mut self, cmd: Command) {
        self.run(&tr(self.locale, "ui.intent.note_edit"), vec![cmd]);
    }

    pub(crate) fn delete_annotation(&mut self, id: Id) {
        let ok = self.run(
            &tr(self.locale, "ui.intent.note_delete"),
            vec![Command::DeleteAnnotation {
                annotation: id.to_string(),
            }],
        );
        if ok {
            self.tree_node = panels::TreeNode::Project;
        }
    }

    /// Opens the field over a text annotation.
    pub(crate) fn edit_note_text(&mut self, id: Id) {
        let Some(a) = self.annotation(id) else {
            return;
        };
        let AnnotationKind::Text { at, text, leader } = &a.kind else {
            return;
        };
        let open = NoteText {
            view: a.view,
            at: *at,
            leader: *leader,
            edit: Some(id),
            text: text.clone(),
            focus: true,
        };
        self.open_annotation_view(open.view);
        self.note_text = Some(open);
    }

    /// Writes the text being typed; an empty one is dropped.
    pub(crate) fn finish_note_text(&mut self) {
        let l = self.locale;
        let Some(t) = self.note_text.take() else {
            return;
        };
        if t.text.trim().is_empty() {
            return;
        }
        match t.edit {
            Some(id) => {
                let Some(before) = self.annotation(id).cloned() else {
                    return;
                };
                let mut after = before.clone();
                if let AnnotationKind::Text { text, .. } = &mut after.kind {
                    *text = t.text.trim_end().to_string();
                }
                if let Some(cmd) = annot2d::edit(&before, &after) {
                    self.edit_annotation(cmd);
                }
            }
            None => {
                self.run(
                    &tr(l, "ui.intent.note_text"),
                    vec![Command::CreateText {
                        view: t.view.into(),
                        at: t.at,
                        text: t.text,
                        leader: t.leader.map(Into::into),
                        text_height: None,
                    }],
                );
            }
        }
    }

    /// The field of the text being typed, at its place in the view: Enter writes it, Shift and
    /// Enter break the line, Esc leaves it.
    pub(crate) fn note_text_field(&mut self, ui: &mut Ui, rect: egui::Rect) {
        let l = self.locale;
        let shown = annot2d::view_ref(self.view_kind);
        if self
            .note_text
            .as_ref()
            .is_some_and(|t| Some(t.view) != shown)
        {
            self.note_text = None;
        }
        let Some(t) = self.note_text.as_mut() else {
            return;
        };
        let at = view2d::to_screen(&self.cam2d, rect, t.at);
        let mut done = None;
        let opened = t.focus;
        let field = egui::Area::new(egui::Id::new("note-text"))
            .order(egui::Order::Foreground)
            .fixed_pos(at - egui::vec2(8.0, 24.0))
            .constrain_to(rect)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(260.0);
                    crate::theme::framed(ui);
                    let r = ui.add(
                        egui::TextEdit::multiline(&mut t.text)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY)
                            .char_limit(app_api::core_bim::annotation::MAX_TEXT)
                            .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                            .hint_text(tr(l, "ui.note.text_hint")),
                    );
                    if std::mem::take(&mut t.focus) {
                        r.request_focus();
                    }
                    let (enter, esc) = ui.input(|i| {
                        (
                            i.key_pressed(Key::Enter) && !i.modifiers.shift,
                            i.key_pressed(Key::Escape),
                        )
                    });
                    if esc {
                        done = Some(false);
                    } else if enter {
                        done = Some(true);
                    }
                    ui.horizontal(|ui| {
                        if ui.button(tr(l, "ui.ok")).clicked() {
                            done = Some(true);
                        }
                        if ui.button(tr(l, "ui.cancel")).clicked() {
                            done = Some(false);
                        }
                    });
                });
            });
        // a click elsewhere keeps what was typed, but not the click that opened the field
        if done.is_none() && !opened && field.response.clicked_elsewhere() {
            done = Some(true);
        }
        match done {
            Some(true) => self.finish_note_text(),
            Some(false) => self.note_text = None,
            None => {}
        }
    }

    /// The scale of the 2D view shown, at the corner of the view: it sizes the annotations
    /// and does not change the zoom.
    pub(crate) fn scale_selector(&mut self, ui: &mut Ui, rect: egui::Rect) {
        let l = self.locale;
        let (Some(view), Some(s)) = (annot2d::view_ref(self.view_kind), &self.session) else {
            return;
        };
        let now = s.model().view_scale(view);
        let mut new = None;
        let corner = egui::Rect::from_min_size(
            rect.left_bottom() + egui::vec2(8.0, -36.0),
            egui::vec2(90.0, 28.0),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(corner), |ui| {
            let t = crate::theme::of(ui);
            let r = ui
                .add(
                    egui::Button::new(format!("1:{now}      "))
                        .fill(t.bg_panel)
                        .stroke(egui::Stroke::new(1.0, t.border_strong)),
                )
                .on_hover_text(tr(l, "ui.note.scale_tip"));
            let at = egui::pos2(r.rect.right() - 13.0, r.rect.center().y);
            crate::ribbon::chevron(ui, at, t.text);
            egui::Popup::menu(&r)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_min_width(140.0);
                    for n in SCALES {
                        if ui.selectable_label(n == now, format!("1:{n}")).clicked() {
                            new = Some(n);
                            ui.close();
                        }
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        crate::theme::framed(ui);
                        ui.label("1:");
                        // kept while it is typed
                        let id = ui.id().with(("typed-scale", view.id()));
                        let mut v: u32 = ui.data(|d| d.get_temp(id)).unwrap_or(now);
                        let r = ui.add(
                            egui::DragValue::new(&mut v)
                                .range(1..=app_api::core_bim::annotation::MAX_SCALE),
                        );
                        if r.lost_focus() || r.drag_stopped() {
                            ui.data_mut(|d| d.remove_temp::<u32>(id));
                            new = Some(v);
                        } else {
                            ui.data_mut(|d| d.insert_temp(id, v));
                        }
                    });
                });
        });
        if let Some(scale) = new.filter(|n| *n != now) {
            let intent = tra(l, "ui.intent.view_scale", &[("n", &scale.to_string())]);
            self.run(
                &intent,
                vec![Command::SetViewScale {
                    view: view.into(),
                    scale,
                }],
            );
        }
    }

    /// Context menu of an annotation (a view or the navigator).
    pub(crate) fn annotation_menu(&mut self, ui: &mut Ui, id: Id) {
        let l = self.locale;
        let Some(a) = self.annotation(id).cloned() else {
            return;
        };
        ui.set_min_width(180.0);
        if ui
            .button(RichText::new(tr(l, "ui.panel.properties")).strong())
            .clicked()
        {
            ui.close();
            self.pick_annotation(id);
            self.request_panel(PanelOp::Show(Panel::Properties));
        }
        if matches!(a.kind, AnnotationKind::Text { .. })
            && ui.button(tr(l, "ui.note.edit_text")).clicked()
        {
            ui.close();
            self.pick_annotation(id);
            self.edit_note_text(id);
        }
        ui.separator();
        let del = RichText::new(tr(l, "ui.note.delete")).color(crate::theme::of(ui).error);
        if ui.button(del).clicked() {
            ui.close();
            self.delete_annotation(id);
        }
    }
}

fn tag_command(view: ViewRef, element: Id) -> Command {
    Command::CreateTag {
        view: view.into(),
        element: element.to_string(),
        offset: None,
        fields: None,
        leader: false,
        text_height: None,
    }
}

/// The i18n key of an annotation's kind, and its icon.
pub(crate) fn kind_of(a: &Annotation) -> (&'static str, Icon) {
    match a.kind {
        AnnotationKind::Dimension { .. } => ("ui.note.dimension", Icon::Dimension),
        AnnotationKind::Text { .. } => ("ui.note.text", Icon::Note),
        AnnotationKind::Tag { .. } => ("ui.note.tag", Icon::Labels),
    }
}

/// The i18n key of a state.
pub(crate) fn state_key(s: AnnotationState) -> &'static str {
    match s {
        AnnotationState::Free => "ui.note.state.free",
        AnnotationState::Attached => "ui.note.state.attached",
        AnnotationState::Loose => "ui.note.state.loose",
        AnnotationState::Hidden => "ui.note.state.hidden",
    }
}

pub(crate) fn direction_key(d: DimensionDirection) -> &'static str {
    match d {
        DimensionDirection::Aligned => "ui.note.direction.aligned",
        DimensionDirection::Horizontal => "ui.note.direction.horizontal",
        DimensionDirection::Vertical => "ui.note.direction.vertical",
    }
}

/// What a point holds on to, in words.
pub(crate) fn anchor_name(m: &Model, l: Locale, a: &Anchor) -> String {
    let grid = |id: &Id| {
        let name = m.grids.get(id).map_or("?", |g| &g.name);
        tra(l, "ui.tree.axis", &[("name", name)])
    };
    let level = |id: &Id| m.levels.get(id).map_or("?".to_string(), |v| v.name.clone());
    match &a.target {
        None => tr(l, "ui.note.on.free"),
        Some(AnchorTarget::MemberEnd { element, end }) => {
            let name = m
                .elements
                .get(element)
                .map_or("?".to_string(), |e| e.label());
            let key = match end {
                End::Start => "ui.note.on.start",
                End::End => "ui.note.on.end",
            };
            tra(l, key, &[("name", &name)])
        }
        Some(AnchorTarget::Grid { grid: g }) => grid(g),
        Some(AnchorTarget::GridCrossing { a, b }) => format!("{} × {}", grid(a), grid(b)),
        Some(AnchorTarget::GridLevel { grid: g, level: v }) => {
            format!("{} · {}", grid(g), level(v))
        }
        Some(AnchorTarget::Level { level: v }) => level(v),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use app_api::ExecContext;
    use egui::{Event, PointerButton, Pos2, Vec2};

    /// The app with a project in a 2D view, driven by the mouse and the keyboard without a
    /// window.
    pub(crate) struct Rig {
        pub(crate) app: StructureApp,
        pub(crate) ctx: egui::Context,
        rect: egui::Rect,
        time: f64,
    }

    impl Rig {
        pub(crate) fn new() -> Rig {
            let mut s = Session::new("t", "en-US");
            let mut cmds: Vec<Command> =
                serde_json::from_str(include_str!("../../../../examples/mixed-frame.json"))
                    .unwrap();
            // the beams can then be deleted
            cmds.retain(|c| !matches!(c, Command::CreateConnection { .. }));
            cmds.extend(app_api::grid_commands("0 6", "0 8").unwrap());
            s.execute(&cmds, &ExecContext::local_human(Origin::Gui, "t"))
                .unwrap();
            let ctx = egui::Context::default();
            let cc = eframe::CreationContext::_new_kittest(ctx.clone());
            let args = Args {
                file: None,
                lang: Some(Locale::EnUs),
            };
            let mut app = StructureApp::new(&cc, args);
            app.session = Some(s);
            let rect = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0));
            Rig {
                app,
                ctx,
                rect,
                time: 0.0,
            }
        }

        pub(crate) fn model(&self) -> &Model {
            self.app.session.as_ref().unwrap().model()
        }

        pub(crate) fn frame(&mut self, mut events: Vec<Event>, modifiers: Modifiers) {
            events.insert(0, Event::ModifiersChanged(modifiers));
            self.time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(self.rect),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let app = &mut self.app;
            let mut full = self.ctx.run_ui(input, |ui| {
                app.shortcuts(ui.ctx());
                app.viewport_panel(ui);
            });
            full.textures_delta.clear();
        }

        /// The annotation's properties and the navigator draw too.
        pub(crate) fn panels(&mut self) {
            let app = &mut self.app;
            let mut full = self.ctx.run_ui(egui::RawInput::default(), |ui| {
                app.properties(ui);
                app.navigator(ui);
            });
            full.textures_delta.clear();
        }

        pub(crate) fn center(&self) -> Pos2 {
            self.rect.center()
        }

        fn at(&self, v: [f64; 2]) -> Pos2 {
            view2d::to_screen(&self.app.cam2d, self.rect, v)
        }

        /// Presses at `a` and releases at `b`, in view coordinates.
        fn drag(&mut self, a: [f64; 2], b: [f64; 2], modifiers: Modifiers) {
            self.drag_on_screen(self.at(a), self.at(b), modifiers);
        }

        pub(crate) fn drag_on_screen(&mut self, a: Pos2, b: Pos2, modifiers: Modifiers) {
            // far enough from the last click not to be a double one
            self.time += 1.0;
            let button = |pos, pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers,
            };
            self.frame(vec![Event::PointerMoved(a)], modifiers);
            self.frame(vec![button(a, true)], modifiers);
            if a != b {
                self.frame(vec![Event::PointerMoved(a.lerp(b, 0.5))], modifiers);
                self.frame(vec![Event::PointerMoved(b)], modifiers);
            }
            self.frame(vec![button(b, false)], modifiers);
            self.frame(vec![], modifiers);
        }

        fn click(&mut self, p: [f64; 2]) {
            self.drag(p, p, Modifiers::NONE);
        }

        pub(crate) fn key(&mut self, key: Key) {
            let press = |pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![press(true)], Modifiers::NONE);
            self.frame(vec![press(false)], Modifiers::NONE);
        }

        fn only(&self) -> Annotation {
            assert_eq!(self.model().annotations.len(), 1);
            self.model().annotations.values().next().unwrap().clone()
        }
    }

    /// Each tool in a plan and in an elevation, then select, drag, undo and delete.
    #[test]
    fn the_tools_work_with_the_mouse() {
        let mut r = Rig::new();
        let level = r.model().resolve_level("Level 1").unwrap();
        let grid = r.model().resolve_grid("A").unwrap();
        // off the members and the labels, in view coordinates of each
        for (kind, y) in [
            (ViewKind::Plan(level), 0.0),
            (ViewKind::Elevation(grid), 3.0),
        ] {
            r.app.set_view(kind);
            r.frame(vec![], Modifiers::NONE);
            r.frame(vec![], Modifiers::NONE);

            // a dimension between the crossings on the two grid lines
            r.app
                .dispatch(&r.ctx.clone(), Action::Annotate(NoteTool::Dimension));
            r.click([0.0, y]);
            r.click([6.0, y]);
            assert_eq!(r.app.note_tool.as_ref().unwrap().points.len(), 2);
            let below = y - 0.8;
            r.click([3.0, below]);
            let d = r.only();
            assert_eq!(d.measured(r.model()), Some(6.0));
            assert_eq!(d.state(r.model()), AnnotationState::Attached);
            // Esc leaves the tool; a click on the line picks the dimension
            r.key(Key::Escape);
            assert!(r.app.note_tool.is_none());
            r.click([1.5, below]);
            assert_eq!(r.app.annotation_selected(), Some(d.id));
            r.panels();
            // dragging the line is one step, and undone in one
            r.drag([1.5, below], [1.5, below - 0.5], Modifiers::NONE);
            let offset = |a: &Annotation| match a.kind {
                AnnotationKind::Dimension { offset, .. } => offset,
                _ => unreachable!(),
            };
            let moved = offset(&r.only()).abs() - offset(&d).abs();
            assert!((moved - 0.5).abs() < 0.06, "{moved}");
            r.app.dispatch(&r.ctx.clone(), Action::Undo);
            assert_eq!(r.only(), d);
            r.app.pick_annotation(d.id);
            r.app.action_delete();
            assert!(r.model().annotations.is_empty());

            // a text with a leader from the crossing
            r.app
                .dispatch(&r.ctx.clone(), Action::Annotate(NoteTool::Text));
            r.drag([0.0, y], [2.0, y - 1.0], Modifiers::NONE);
            assert!(r.app.note_text.is_some());
            r.frame(
                vec![Event::Text("Viga de transição".into())],
                Modifiers::NONE,
            );
            r.key(Key::Enter);
            let t = r.only();
            let AnnotationKind::Text { text, leader, .. } = &t.kind else {
                panic!("{t:?}");
            };
            assert_eq!(text, "Viga de transição");
            assert!(leader.is_some_and(|l| l.target.is_some()));
            r.key(Key::Escape);
            r.app.pick_annotation(t.id);
            r.panels();
            r.app.action_delete();

            // a tag on the steel beam, on grid line A
            r.app
                .dispatch(&r.ctx.clone(), Action::Annotate(NoteTool::Tag));
            r.click([2.0, y]);
            let g = r.only();
            assert!(matches!(g.kind, AnnotationKind::Tag { .. }), "{g:?}");
            r.key(Key::Escape);
            r.app.pick_annotation(g.id);
            r.panels();
            r.app.action_delete();
            assert!(r.model().annotations.is_empty());
        }
    }

    /// With Shift, two points askew give the horizontal or the vertical distance.
    #[test]
    fn shift_measures_square_to_the_view() {
        let mut r = Rig::new();
        let level = r.model().resolve_level("Level 1").unwrap();
        r.app.set_view(ViewKind::Plan(level));
        r.frame(vec![], Modifiers::NONE);
        for (line, value) in [([3.0, -1.0], 6.0), ([-1.0, 4.0], 8.0)] {
            r.app.start_note(NoteTool::Dimension);
            r.click([0.0, 0.0]);
            r.click([6.0, 8.0]);
            r.drag(line, line, Modifiers::SHIFT);
            let d = r.only();
            assert_eq!(d.measured(r.model()), Some(value));
            r.app.note_tool = None;
            r.app.delete_annotation(d.id);
        }
    }

    /// Typed text survives a click elsewhere, and Esc drops it without leaving the tool.
    #[test]
    fn a_click_elsewhere_keeps_the_text() {
        let mut r = Rig::new();
        let level = r.model().resolve_level("Level 1").unwrap();
        r.app.set_view(ViewKind::Plan(level));
        r.frame(vec![], Modifiers::NONE);
        r.app.start_note(NoteTool::Text);
        r.click([2.0, 4.0]);
        r.frame(vec![Event::Text("dropped".into())], Modifiers::NONE);
        r.key(Key::Escape);
        assert!(r.app.note_text.is_none() && r.model().annotations.is_empty());
        assert!(r.app.note_tool.is_some());
        r.click([2.0, 4.0]);
        r.frame(vec![Event::Text("kept".into())], Modifiers::NONE);
        r.click([4.0, 1.0]);
        assert!(matches!(&r.only().kind, AnnotationKind::Text { text, .. } if text == "kept"));
    }

    /// Selected elements are tagged together, and an element deleted leaves a loose dimension
    /// that can be attached again.
    #[test]
    fn tags_of_a_selection_and_loose_points() {
        let mut r = Rig::new();
        let level = r.model().resolve_level("Level 1").unwrap();
        r.app.set_view(ViewKind::Plan(level));
        r.frame(vec![], Modifiers::NONE);
        let ids: Vec<Id> = r.model().elements.keys().copied().collect();
        let rev = r.model().revision;
        r.app.multi = ids.into_iter().collect();
        r.app.start_note(NoteTool::Tag);
        assert!(r.model().annotations.len() > 1);
        assert_eq!(r.model().revision, rev + 1);
        r.app.dispatch(&r.ctx.clone(), Action::Undo);
        r.app.multi.clear();

        let beam = r.model().resolve("SB1").unwrap();
        let (view, free) = (ViewRef::Plan(level), Anchor::free([1.0, 3.0]));
        let end = Anchor {
            target: Some(AnchorTarget::MemberEnd {
                element: beam,
                end: End::End,
            }),
            at: [6.0, 0.0],
        };
        r.app.run(
            "t",
            vec![
                Command::CreateDimension {
                    view: view.into(),
                    a: free.into(),
                    b: end.into(),
                    direction: DimensionDirection::Aligned,
                    offset: 0.5,
                    text_height: None,
                },
                Command::DeleteElement {
                    element: "SB1".into(),
                },
            ],
        );
        let d = r.only();
        assert_eq!(d.state(r.model()), AnnotationState::Loose);
        r.app.pick_annotation(d.id);
        r.panels();
        r.app.start_reattach(d.id, 1);
        r.click([6.0, 8.0]);
        assert_eq!(r.only().state(r.model()), AnnotationState::Attached);
        assert!(r.app.note_tool.is_none());
    }
}
