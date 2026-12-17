//! Drawing sheets in the app (RFC 0017 §8): the sheet on screen, what is placed on it with the
//! mouse or from the navigator, and its menus. The dialogs are in `windows/sheets.rs` and the
//! properties in `panels/sheet_props.rs`. Each change is one command, undone like any other.

use super::*;
use crate::sheet_view::{self, Ghost};
use app_api::core_bim::{Sheet, SheetContent, SheetItem, SheetTable, ViewRef};
use app_api::deliverables::drawing::Rect;
use app_api::deliverables::sheets::{self as drawn, Composed};
use app_api::{ContentInput, SheetFields, SheetItemField};

/// Scales tried, from the largest, when a drawing does not fit the sheet at its own.
const VIEW_SCALES: [u32; 6] = [20, 25, 50, 75, 100, 200];
const DETAIL_SCALES: [u32; 5] = [10, 20, 25, 50, 100];

/// What a row of the navigator carries when it is dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TreeDrag {
    View(ViewRef),
    Element(Id),
    Sheet(Id),
}

/// A content with the drawing that follows the pointer until it is placed.
pub(crate) struct Placing {
    pub content: ContentInput,
    pub ghost: Ghost,
}

/// What is picked and the revision they were read at, then the texts and the numbers by field.
pub(crate) type Buffers = (
    Option<(panels::TreeNode, u64)>,
    BTreeMap<String, String>,
    BTreeMap<String, f64>,
);

/// What the composed sheet on screen was made for.
type Key = (u64, Id, Locale, UnitSystem);

#[derive(Default)]
pub(crate) struct SheetState {
    cam: sheet_view::Cam,
    composed: Option<(Key, Composed)>,
    pub textures: sheet_view::Textures,
    /// Placed by the next click on the sheet.
    pub placing: Option<Placing>,
    /// Dragged from the navigator, with its ghost (`None`: it cannot be drawn).
    drop: Option<(TreeDrag, Option<Placing>)>,
    /// The view being cropped with a window.
    pub crop: Option<Id>,
    /// Colours of the layers instead of black, on screen and in the next export.
    pub color: bool,
    /// The view shown before the sheet, and the ribbon's tab.
    pub back: Option<ViewKind>,
    pub tab_back: Option<ribbon::Tab>,
    /// Item the open context menu is about.
    menu: Option<Id>,
    /// Fields being edited in the properties, and the node and revision they were read from.
    pub buf: Buffers,
    pub dialogs: windows::sheets::Dialogs,
}

impl SheetState {
    /// Shows the whole sheet again.
    pub(crate) fn fit(&mut self) {
        self.cam.fitted = None;
    }
}

/// The fields of a `set_sheet_item` to change; `cmd` makes the command.
#[derive(Default)]
pub(crate) struct ItemPatch {
    pub at: Option<[f64; 2]>,
    pub caption: Option<String>,
    pub scale: Option<u32>,
    pub crop: Option<[[f64; 2]; 2]>,
    pub rows: Option<[u32; 2]>,
    pub text: Option<String>,
    pub width: Option<f64>,
    pub text_height: Option<f64>,
    pub clear: Vec<SheetItemField>,
}

impl ItemPatch {
    pub(crate) fn cmd(self, sheet: Id, item: Id) -> Command {
        Command::SetSheetItem {
            sheet: sheet.to_string(),
            item: item.to_string(),
            at: self.at,
            caption: self.caption,
            scale: self.scale,
            crop: self.crop,
            rows: self.rows,
            text: self.text,
            width: self.width,
            text_height: self.text_height,
            clear: self.clear,
        }
    }
}

impl StructureApp {
    // ------------------------------------------------------------------------ what is open

    pub(crate) fn sheet(&self, id: Id) -> Option<&Sheet> {
        self.session.as_ref()?.model().sheets.get(&id)
    }

    /// The sheet on screen.
    pub(crate) fn open_sheet(&self) -> Option<Id> {
        match self.view_kind {
            ViewKind::Sheet(id) => self.sheet(id).map(|s| s.id),
            _ => None,
        }
    }

    /// The sheet or the item picked in the navigator or the sheet, while no element is
    /// selected.
    pub(crate) fn sheet_selected(&self) -> Option<(Id, Option<Id>)> {
        if !self.multi.is_empty() {
            return None;
        }
        match self.tree_node {
            panels::TreeNode::Sheet(id) => self.sheet(id).map(|s| (s.id, None)),
            panels::TreeNode::SheetItem(id, item) => self
                .sheet(id)
                .filter(|s| s.items.iter().any(|i| i.id == item))
                .map(|s| (s.id, Some(item))),
            _ => None,
        }
    }

    pub(crate) fn pick_sheet(&mut self, id: Id, item: Option<Id>) {
        self.select(None, false);
        self.tree_node = match item {
            Some(i) => panels::TreeNode::SheetItem(id, i),
            None => panels::TreeNode::Sheet(id),
        };
    }

    /// How texts are written on the project's sheets: in its language, in the user's units.
    pub(crate) fn sheet_fmt(&self) -> Formatter {
        match &self.session {
            Some(s) => drawn::formatter(s.model(), self.units),
            None => self.fmt(),
        }
    }

    /// The view shown before the sheet.
    pub(crate) fn leave_sheet(&mut self) {
        self.set_view(self.sheets.back.unwrap_or(ViewKind::ThreeD));
    }

    /// Entering or leaving a sheet brings its tab of the ribbon and takes it away.
    pub(crate) fn follow_sheet(&mut self, from: ViewKind, to: ViewKind) {
        self.sheets.placing = None;
        self.sheets.crop = None;
        match (from, to) {
            (ViewKind::Sheet(_), ViewKind::Sheet(_)) => {}
            (_, ViewKind::Sheet(_)) => {
                self.sheets.back = Some(from);
                if self.ribbon_tab != ribbon::Tab::Selection {
                    self.sheets.tab_back = Some(self.ribbon_tab);
                    self.ribbon_tab = ribbon::Tab::Sheet;
                }
            }
            _ if self.ribbon_tab == ribbon::Tab::Sheet => {
                self.ribbon_tab = self.sheets.tab_back.take().unwrap_or_default();
            }
            _ => {}
        }
        if let ViewKind::Sheet(id) = to
            && self.sheet_selected().is_none_or(|(s, _)| s != id)
            && self.multi.is_empty()
        {
            self.tree_node = panels::TreeNode::Sheet(id);
        }
    }

    // ----------------------------------------------------------------------------- placing

    /// A content ready to place on the sheet: at its own scale, or the largest of the usual
    /// ones that fits inside the frame.
    fn placing(&self, sheet: Id, mut content: ContentInput) -> Result<Placing, String> {
        let m = self.session.as_ref().ok_or("")?.model();
        let s = m.sheets.get(&sheet).ok_or("")?;
        let fmt = self.sheet_fmt();
        let today = app_api::sheets::today();
        let cx = drawn::Context {
            fmt: &fmt,
            today: &today,
            images: true,
        };
        let mut shown = app_api::sheets::content(m, &content)?;
        let [lo, hi] = s.paper.frame();
        let room = [hi[0] - lo[0], hi[1] - lo[1]];
        let draw = |content: &SheetContent| {
            let item = SheetItem {
                id: Id::new(),
                at: [0.0; 2],
                content: content.clone(),
                caption: None,
            };
            drawn::item_drawing(m, s, &item, &cx)
        };
        let mut out = draw(&shown);
        let own = drawn::scale_of(m, &shown);
        let list: &[u32] = match &shown {
            SheetContent::View { .. } => &VIEW_SCALES,
            SheetContent::Detail { .. } => &DETAIL_SCALES,
            _ => &[],
        };
        for n in list.iter().copied().filter(|n| own.is_some_and(|o| *n > o)) {
            if out.1[0] <= room[0] && out.1[1] <= room[1] {
                break;
            }
            match &mut shown {
                SheetContent::View { scale, .. } => *scale = Some(n),
                SheetContent::Detail { scale, .. } => *scale = n,
                _ => {}
            }
            content.scale = Some(n);
            out = draw(&shown);
        }
        Ok(Placing {
            content,
            ghost: Ghost {
                drawing: out.0,
                size: out.1,
            },
        })
    }

    /// Starts placing something on the sheet on screen: it follows the pointer until a click.
    pub(crate) fn start_placing(&mut self, content: ContentInput) {
        let Some(sheet) = self.open_sheet() else {
            return self.error(tr(self.locale, "ui.cmd.need_sheet"));
        };
        self.sheets.crop = None;
        match self.placing(sheet, content) {
            Ok(p) => self.sheets.placing = Some(p),
            Err(e) => self.error(e),
        }
    }

    fn place(&mut self, sheet: Id, content: ContentInput, at: [f64; 2]) {
        let l = self.locale;
        let number = self.sheet(sheet).map(|s| s.number.clone());
        let intent = tra(
            l,
            "ui.intent.sheet_place",
            &[("sheet", &number.unwrap_or_default())],
        );
        let cmd = Command::PlaceOnSheet {
            sheet: sheet.to_string(),
            content,
            at,
            caption: None,
        };
        if self.run(&intent, vec![cmd])
            && let Some(i) = self.sheet(sheet).and_then(|s| s.items.last()).map(|i| i.id)
        {
            self.pick_sheet(sheet, Some(i));
        }
    }

    /// The ribbon's *Detail*: the selected element, or one picked in a dialog.
    pub(crate) fn sheet_detail_action(&mut self) {
        if self.open_sheet().is_none() {
            return self.error(tr(self.locale, "ui.cmd.need_sheet"));
        }
        match self.selected.filter(|_| self.multi.len() == 1) {
            Some(id) => self.start_placing(detail_input(id)),
            None => self.open_detail_picker(),
        }
    }

    /// The ribbon's *Image*: one of the project, or a file brought to it.
    pub(crate) fn sheet_image_action(&mut self, name: Option<String>) {
        if self.open_sheet().is_none() {
            return self.error(tr(self.locale, "ui.cmd.need_sheet"));
        }
        let Some(name) = name.or_else(|| self.import_image(None)) else {
            return;
        };
        self.start_placing(ContentInput {
            image: Some(name),
            ..Default::default()
        });
    }

    /// Brings a PNG to the project, with a name or its file's; its name there.
    pub(crate) fn import_image(&mut self, name: Option<&str>) -> Option<String> {
        let path = rfd::FileDialog::new()
            .add_filter("PNG", &["png"])
            .pick_file()?;
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                self.error(format!("{}: {e}", path.display()));
                return None;
            }
        };
        let stem = path.file_stem()?.to_string_lossy().to_string();
        let name = name.map_or_else(|| image_name(&stem), String::from);
        let cmd = Command::ImportImage {
            name: name.clone(),
            data: app_api::deliverables::images::encode(&bytes),
        };
        let intent = tra(self.locale, "ui.intent.image", &[("name", &name)]);
        self.run(&intent, vec![cmd]).then_some(name)
    }

    // ----------------------------------------------------------------------------- editing

    pub(crate) fn set_sheet(
        &mut self,
        id: Id,
        number: Option<String>,
        position: Option<u32>,
        fields: SheetFields,
    ) -> bool {
        let name = self.sheet(id).map(|s| s.number.clone()).unwrap_or_default();
        let intent = tra(self.locale, "ui.intent.sheet_edit", &[("sheet", &name)]);
        let cmd = Command::SetSheet {
            sheet: id.to_string(),
            number,
            position,
            fields,
        };
        self.run(&intent, vec![cmd])
    }

    pub(crate) fn edit_item(&mut self, sheet: Id, item: Id, patch: ItemPatch) -> bool {
        let name = self
            .sheet(sheet)
            .map(|s| s.number.clone())
            .unwrap_or_default();
        let intent = tra(self.locale, "ui.intent.sheet_edit", &[("sheet", &name)]);
        self.run(&intent, vec![patch.cmd(sheet, item)])
    }

    /// Deletes the sheet picked, or takes the item picked off it.
    pub(crate) fn delete_sheet_selected(&mut self, sheet: Id, item: Option<Id>) {
        let l = self.locale;
        let Some(number) = self.sheet(sheet).map(|s| s.number.clone()) else {
            return;
        };
        let (key, cmd) = match item {
            Some(i) => (
                "ui.intent.sheet_remove",
                Command::RemoveFromSheet {
                    sheet: sheet.to_string(),
                    item: i.to_string(),
                },
            ),
            None => (
                "ui.intent.sheet_delete",
                Command::DeleteSheet {
                    sheet: sheet.to_string(),
                },
            ),
        };
        if self.run(&tra(l, key, &[("sheet", &number)]), vec![cmd]) {
            self.tree_node = match item {
                Some(_) => panels::TreeNode::Sheet(sheet),
                None => panels::TreeNode::Project,
            };
        }
    }

    pub(crate) fn duplicate_sheet(&mut self, id: Id) {
        let l = self.locale;
        let Some(s) = self.sheet(id) else { return };
        let (from, number) = (s.number.clone(), self.next_number());
        let intent = tra(l, "ui.intent.sheet_duplicate", &[("sheet", &from)]);
        let cmd = Command::DuplicateSheet {
            sheet: id.to_string(),
            number: number.clone(),
        };
        if self.run(&intent, vec![cmd])
            && let Some(new) = self
                .session
                .as_ref()
                .and_then(|s| s.model().resolve_sheet(&number).ok())
        {
            self.set_view(ViewKind::Sheet(new));
        }
    }

    /// The number after the last sheet's, not taken; with the language's prefix for the first.
    pub(crate) fn next_number(&self) -> String {
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return String::new();
        };
        let set = m.sheet_set();
        let mut n = match set.last() {
            Some(s) => after(&s.number),
            None => self.sheet_fmt().tr("sheet.prefix", &[]) + "001",
        };
        while set.iter().any(|s| s.number == n) {
            n = after(&n);
        }
        n
    }

    /// What a double click on an item opens: the view it shows, the text of a note.
    fn open_item(&mut self, sheet: Id, item: Id) {
        let Some(content) = self
            .sheet(sheet)
            .and_then(|s| s.items.iter().find(|i| i.id == item))
            .map(|i| i.content.clone())
        else {
            return;
        };
        match content {
            SheetContent::View { view, .. } => self.open_annotation_view(view),
            SheetContent::Detail { element, .. } => {
                let there = self
                    .session
                    .as_ref()
                    .is_some_and(|s| s.model().elements.contains_key(&element));
                if there {
                    self.set_view(ViewKind::ThreeD);
                    self.select(Some(element), false);
                    self.fit_selection();
                }
            }
            SheetContent::Note { .. } => self.open_note_form(sheet, Some(item)),
            _ => {}
        }
    }

    // ---------------------------------------------------------------------------- the view

    fn compose_sheet(&mut self, id: Id) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let Some(sheet) = m.sheets.get(&id) else {
            return;
        };
        let key = (m.revision, id, self.locale, self.units);
        if self
            .sheets
            .composed
            .as_ref()
            .is_some_and(|(k, _)| *k == key)
        {
            return;
        }
        let fmt = self.sheet_fmt();
        let today = app_api::sheets::today();
        let cx = drawn::Context {
            fmt: &fmt,
            today: &today,
            images: true,
        };
        self.sheets.composed = Some((key, drawn::compose(m, sheet, &cx)));
    }

    /// Nothing of a project being left stays.
    pub(crate) fn reset_sheets(&mut self) {
        self.sheets = SheetState {
            color: self.sheets.color,
            ..Default::default()
        };
    }

    pub(crate) fn sheet_panel(&mut self, ui: &mut Ui, id: Id) {
        if self.sheet(id).is_none() {
            return self.leave_sheet();
        }
        // a tool of the model was turned on: it works on the view shown before
        if self.tool != Tool::Select
            || self.align.is_some()
            || self.grid_tool.is_some()
            || self.comp_tool.is_some()
            || self.found_tool.is_some()
            || self.roof_tool.is_some()
        {
            let tool = self.tool;
            self.leave_sheet();
            self.tool = tool;
            ui.ctx().request_repaint();
            return;
        }
        self.compose_sheet(id);
        self.drag_over_sheet(ui, id);
        let selected = self.sheet_selected();
        let Some(s) = &self.session else { return };
        let m = s.model();
        let st = &mut self.sheets;
        let Some((_, composed)) = &st.composed else {
            return;
        };
        let dragged = st.drop.as_ref().and_then(|(_, p)| p.as_ref());
        let scene = sheet_view::Scene {
            id,
            composed,
            frame: m.sheets[&id].paper.frame(),
            selected: selected.filter(|(s, _)| *s == id).and_then(|(_, i)| i),
            ghost: dragged.or(st.placing.as_ref()).map(|p| &p.ghost),
            crop: st.crop,
            color: st.color,
        };
        let out = sheet_view::show(ui, &mut st.cam, &scene, &m.images, &mut st.textures);
        self.hover = None;
        let Some(r) = out.response else { return };
        // ---- a row of the navigator dropped here
        if r.dnd_release_payload::<TreeDrag>().is_some()
            && let Some((_, p)) = self.sheets.drop.take()
        {
            match (p, out.ghost_at) {
                (Some(p), Some(at)) => self.place(id, p.content, at),
                _ => self.error(tr(self.locale, "ui.sheet.cannot_place")),
            }
        }
        if let Some(at) = out.placed
            && let Some(p) = self.sheets.placing.take()
        {
            self.place(id, p.content, at);
        }
        if let Some(hit) = out.clicked {
            self.pick_sheet(id, hit);
        }
        if let Some((item, at)) = out.moved {
            let at = Some(at.map(|v| (v * 1000.0).round() / 1000.0));
            let patch = ItemPatch {
                at,
                ..Default::default()
            };
            self.edit_item(id, item, patch);
        }
        if let Some(w) = out.window
            && let Some(item) = self.sheets.crop.take()
        {
            self.crop_item(id, item, w);
        }
        if let Some(item) = out.opened {
            self.open_item(id, item);
        }
        if let Some(hit) = out.context {
            self.sheets.menu = hit;
            if hit.is_some() {
                self.pick_sheet(id, hit);
            }
        }
        r.context_menu(|ui| self.sheet_view_menu(ui, id));
        self.warnings_chip(ui, r.rect);
    }

    /// Keeps the ghost of what is dragged from the navigator while it is over the sheet.
    fn drag_over_sheet(&mut self, ui: &Ui, sheet: Id) {
        let Some(d) = egui::DragAndDrop::payload::<TreeDrag>(ui.ctx()) else {
            self.sheets.drop = None;
            return;
        };
        if self.sheets.drop.as_ref().is_some_and(|(k, _)| *k == *d) {
            return;
        }
        let content = match *d {
            TreeDrag::View(v) => Some(ContentInput::view(v)),
            TreeDrag::Element(e) => Some(detail_input(e)),
            TreeDrag::Sheet(_) => None,
        };
        let ghost = content.and_then(|c| self.placing(sheet, c).ok());
        self.sheets.drop = Some((*d, ghost));
    }

    /// Crops a view to a window drawn on the sheet; what stays does not move.
    fn crop_item(&mut self, sheet: Id, item: Id, w: [[f64; 2]; 2]) {
        let Some((area, seen)) = self.view_window(sheet, item) else {
            return;
        };
        let k = (seen[1][0] - seen[0][0]) / (area[1][0] - area[0][0]).max(1e-9);
        let mut crop = [[0.0; 2]; 2];
        let mut corner = [0.0; 2];
        for n in 0..2 {
            let a = w[0][n].clamp(area[0][n], area[1][n]);
            let b = w[1][n].clamp(area[0][n], area[1][n]);
            // a click, or a window beside the view
            if b - a < 3.0 {
                return;
            }
            let there = |p: f64| ((seen[0][n] + (p - area[0][n]) * k) * 1000.0).round() / 1000.0;
            crop[0][n] = there(a);
            crop[1][n] = there(b);
            corner[n] = a - area[0][n];
        }
        let Some(at) = self
            .sheet(sheet)
            .and_then(|s| s.items.iter().find(|i| i.id == item))
            .map(|i| i.at)
        else {
            return;
        };
        let patch = ItemPatch {
            at: Some([0, 1].map(|n| ((at[n] + corner[n]) * 100.0).round() / 100.0)),
            crop: Some(crop),
            ..Default::default()
        };
        self.edit_item(sheet, item, patch);
    }

    /// Where a view is on the sheet (mm) and the part of it that shows (m).
    pub(crate) fn view_window(&self, sheet: Id, item: Id) -> Option<(Rect, Rect)> {
        let m = self.session.as_ref()?.model();
        let s = m.sheets.get(&sheet)?;
        let i = s.items.iter().find(|i| i.id == item)?;
        let fmt = self.sheet_fmt();
        let cx = drawn::Context {
            fmt: &fmt,
            today: "",
            images: true,
        };
        drawn::window(m, s, i, &cx)
    }

    /// The warnings of the sheet, at the corner of its view.
    fn warnings_chip(&mut self, ui: &mut Ui, rect: egui::Rect) {
        let l = self.locale;
        let Some((_, c)) = &self.sheets.composed else {
            return;
        };
        if c.warnings.is_empty() {
            return;
        }
        let fmt = self.fmt();
        let n = c.warnings.len().to_string();
        let corner = egui::Rect::from_min_size(
            rect.left_bottom() + egui::vec2(8.0, -36.0),
            egui::vec2(220.0, 28.0),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(corner), |ui| {
            let t = crate::theme::of(ui);
            let text = RichText::new(tra(l, "ui.sheet.warnings", &[("n", &n)])).color(t.warn);
            let r = ui.add(
                egui::Button::new(text)
                    .fill(t.bg_panel)
                    .stroke(egui::Stroke::new(1.0, t.border_strong)),
            );
            egui::Popup::menu(&r)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_max_width(420.0);
                    for w in &c.warnings {
                        ui.add(egui::Label::new(w.text(&fmt)).wrap());
                    }
                });
        });
    }

    /// What a click does now, for the status bar.
    pub(crate) fn sheet_hint(&self) -> Option<&'static str> {
        self.open_sheet()?;
        if self.sheets.placing.is_some() {
            return Some("ui.sheet.hint.place");
        }
        self.sheets.crop.map(|_| "ui.sheet.hint.crop")
    }

    /// One step back (Esc).
    pub(crate) fn sheet_back(&mut self) -> bool {
        if self.open_sheet().is_none() {
            return false;
        }
        self.sheets.placing.take().is_some() || self.sheets.crop.take().is_some()
    }

    // ------------------------------------------------------------------------------- menus

    fn sheet_view_menu(&mut self, ui: &mut Ui, id: Id) {
        let l = self.locale;
        ui.set_min_width(200.0);
        let item = self.sheets.menu.filter(|i| {
            self.sheet(id)
                .is_some_and(|s| s.items.iter().any(|x| x.id == *i))
        });
        let Some(item) = item else {
            for a in [
                Action::SheetDetail,
                Action::SheetTable(SheetTable::BendingSchedule),
                Action::SheetTable(SheetTable::MaterialList),
                Action::SheetTable(SheetTable::SheetIndex),
                Action::SheetNote,
                Action::SheetImage(None),
            ] {
                self.menu_cmd(ui, a);
            }
            ui.separator();
            self.menu_cmd(ui, Action::Fit);
            self.menu_cmd(ui, Action::SheetRevision);
            self.menu_cmd(ui, Action::ExportSheets);
            return;
        };
        if ui
            .button(RichText::new(tr(l, "ui.panel.properties")).strong())
            .clicked()
        {
            ui.close();
            self.request_panel(PanelOp::Show(Panel::Properties));
        }
        let content = self
            .sheet(id)
            .and_then(|s| s.items.iter().find(|i| i.id == item))
            .map(|i| i.content.clone());
        let open = match content {
            Some(SheetContent::View { .. }) => Some("ui.sheet.open_view"),
            Some(SheetContent::Detail { .. }) => Some("ui.sheet.open_element"),
            Some(SheetContent::Note { .. }) => Some("ui.note.edit_text"),
            _ => None,
        };
        if let Some(key) = open
            && ui.button(tr(l, key)).clicked()
        {
            ui.close();
            self.open_item(id, item);
        }
        if matches!(content, Some(SheetContent::View { .. }))
            && ui.button(tr(l, "ui.sheet.crop_window")).clicked()
        {
            ui.close();
            self.sheets.crop = Some(item);
        }
        ui.separator();
        let del = RichText::new(tr(l, "ui.sheet.remove")).color(crate::theme::of(ui).error);
        if ui.button(del).clicked() {
            ui.close();
            self.delete_sheet_selected(id, Some(item));
        }
    }

    /// Context menu of a sheet in the navigator; of the branch without one.
    pub(crate) fn sheet_menu(&mut self, ui: &mut Ui, id: Option<Id>) {
        let l = self.locale;
        ui.set_min_width(200.0);
        let Some(id) = id else {
            for a in [
                Action::NewSheet,
                Action::GenerateSheets,
                Action::RenumberSheets,
                Action::SheetLibrary,
                Action::ExportSheets,
            ] {
                self.menu_cmd(ui, a);
            }
            return;
        };
        if ui
            .button(RichText::new(tr(l, "ui.sheet.open")).strong())
            .clicked()
        {
            ui.close();
            self.set_view(ViewKind::Sheet(id));
        }
        if ui.button(tr(l, "ui.sheet.duplicate")).clicked() {
            ui.close();
            self.duplicate_sheet(id);
        }
        let set: Vec<Id> = self
            .session
            .as_ref()
            .map(|s| s.model().sheet_set().iter().map(|s| s.id).collect())
            .unwrap_or_default();
        let at = set.iter().position(|s| *s == id).unwrap_or(0);
        for (key, to, can) in [
            ("ui.sheet.move_up", at, at > 0),
            ("ui.sheet.move_down", at + 2, at + 1 < set.len()),
        ] {
            let b = egui::Button::new(tr(l, key));
            if ui.add_enabled(can, b).clicked() {
                ui.close();
                self.set_sheet(id, None, Some(to as u32), SheetFields::default());
            }
        }
        ui.separator();
        self.menu_cmd(ui, Action::NewSheet);
        self.menu_cmd(ui, Action::RenumberSheets);
        self.menu_cmd(ui, Action::ExportSheets);
        ui.separator();
        let del = RichText::new(tr(l, "ui.sheet.delete")).color(crate::theme::of(ui).error);
        if ui.button(del).clicked() {
            ui.close();
            self.delete_sheet_selected(id, None);
        }
    }
}

/// The detail drawing of an element, at the scale `place_on_sheet` gives it.
pub(crate) fn detail_input(element: Id) -> ContentInput {
    ContentInput {
        detail: Some(element.to_string()),
        ..Default::default()
    }
}

/// The next number: "EST-009" → "EST-010"; "Capa" → "Capa 2".
fn after(number: &str) -> String {
    let head = number.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &number[head.len()..];
    match digits.parse::<u64>() {
        Ok(n) => format!("{head}{:0w$}", n.saturating_add(1), w = digits.len()),
        Err(_) => format!("{number} 2"),
    }
}

/// A file's name as an image's: what `import_image` takes.
fn image_name(stem: &str) -> String {
    let clean: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    let clean = clean.trim_matches('_');
    if clean.is_empty() {
        "image".into()
    } else {
        clean.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::annotations::tests::Rig;
    use app_api::core_bim::ViewRef;

    impl Rig {
        /// Where a point of the sheet on screen is (mm from its lower left corner).
        fn on_sheet(&self, p: [f64; 2]) -> egui::Pos2 {
            let cam = &self.app.sheets.cam;
            let (dx, dy) = (p[0] - cam.center[0], p[1] - cam.center[1]);
            self.center() + egui::vec2((dx * cam.scale) as f32, -(dy * cam.scale) as f32)
        }

        fn drag_sheet(&mut self, a: [f64; 2], b: [f64; 2]) {
            let (a, b) = (self.on_sheet(a), self.on_sheet(b));
            self.drag_on_screen(a, b, Modifiers::NONE);
        }

        fn act(&mut self, a: Action) {
            let ctx = self.ctx.clone();
            self.app.dispatch(&ctx, a);
            self.frame(vec![], Modifiers::NONE);
        }

        /// The dialogs draw, with what the last frame left in them.
        fn dialogs(&mut self) {
            let app = &mut self.app;
            for _ in 0..2 {
                let mut full = self.ctx.run_ui(egui::RawInput::default(), |ui| {
                    app.sheet_windows(ui.ctx());
                });
                full.textures_delta.clear();
            }
        }
    }

    fn with_sheet() -> (Rig, Id) {
        let mut r = Rig::new();
        let cmd = Command::CreateSheet {
            number: "EST-001".into(),
            fields: SheetFields {
                title: Some("Plans".into()),
                format: Some("A1".into()),
                ..Default::default()
            },
        };
        assert!(r.app.run("sheet", vec![cmd]));
        let id = r.model().sheet_set()[0].id;
        r.act(Action::Sheet(id));
        (r, id)
    }

    #[test]
    fn a_view_is_placed_moved_cropped_and_removed() {
        let (mut r, id) = with_sheet();
        assert_eq!(r.app.ribbon_tab, ribbon::Tab::Sheet);
        r.panels();
        let level = r.model().levels.values().next_back().unwrap().id;
        r.act(Action::SheetView(ViewRef::Plan(level)));
        assert_eq!(r.app.sheet_hint(), Some("ui.sheet.hint.place"));
        r.drag_sheet([300.0, 300.0], [300.0, 300.0]);
        assert_eq!(r.model().sheets[&id].items.len(), 1);
        let item = r.model().sheets[&id].items[0].clone();
        assert_eq!(r.app.sheet_selected(), Some((id, Some(item.id))));
        r.panels();

        // dragged, and back with one undo
        let (area, seen) = r.app.view_window(id, item.id).unwrap();
        let mid = [0, 1].map(|n| (area[0][n] + area[1][n]) / 2.0);
        r.drag_sheet(mid, [mid[0] + 100.0, mid[1] + 60.0]);
        let moved = r.model().sheets[&id].items[0].at;
        assert!((moved[0] - item.at[0] - 100.0).abs() < 8.0, "{moved:?}");
        assert!((moved[1] - item.at[1] - 60.0).abs() < 8.0, "{moved:?}");
        r.act(Action::Undo);
        assert_eq!(r.model().sheets[&id].items[0].at, item.at);

        // cropped to its right half: what stays does not move
        r.app.sheets.crop = Some(item.id);
        r.frame(vec![], Modifiers::NONE);
        r.drag_sheet(
            [mid[0], area[0][1] - 2.0],
            [area[1][0] + 2.0, area[1][1] + 2.0],
        );
        let (now, part) = r.app.view_window(id, item.id).unwrap();
        assert!((now[0][0] - mid[0]).abs() < 1.0, "{now:?} {area:?}");
        assert!((now[1][0] - area[1][0]).abs() < 1.0, "{now:?} {area:?}");
        assert!((part[0][0] - (seen[0][0] + seen[1][0]) / 2.0).abs() < 0.1);
        r.panels();

        // Esc goes from the item to the sheet; Delete takes away what is picked
        r.app.pick_sheet(id, Some(item.id));
        r.key(egui::Key::Escape);
        assert_eq!(r.app.sheet_selected(), Some((id, None)));
        r.app.pick_sheet(id, Some(item.id));
        r.key(egui::Key::Delete);
        assert!(r.model().sheets[&id].items.is_empty());
        r.app.pick_sheet(id, None);
        r.key(egui::Key::Delete);
        assert!(r.model().sheets.is_empty());
        r.frame(vec![], Modifiers::NONE);
        assert!(r.app.open_sheet().is_none());
        assert_ne!(r.app.ribbon_tab, ribbon::Tab::Sheet);
    }

    #[test]
    fn tables_and_notes_go_on_the_sheet_and_show_their_properties() {
        let (mut r, id) = with_sheet();
        for table in SheetTable::ALL {
            r.act(Action::SheetTable(table));
            r.drag_sheet([60.0, 400.0], [60.0, 400.0]);
            r.panels();
        }
        r.app.start_placing(ContentInput {
            note: Some("NOTES\n{project.name}".into()),
            width: Some(100.0),
            ..Default::default()
        });
        r.frame(vec![], Modifiers::NONE);
        r.key(egui::Key::Escape);
        assert!(r.app.sheets.placing.is_none());
        assert_eq!(r.model().sheets[&id].items.len(), 3);
        let patch = ItemPatch {
            scale: Some(50),
            ..Default::default()
        };
        // a table has no scale: refused, and said so
        let item = r.model().sheets[&id].items[0].id;
        assert!(!r.app.edit_item(id, item, patch));
        assert!(r.app.status.as_ref().is_some_and(|s| s.error));
    }

    #[test]
    fn the_dialogs_draw() {
        let (mut r, id) = with_sheet();
        for a in [
            Action::NewSheet,
            Action::GenerateSheets,
            Action::RenumberSheets,
            Action::SheetLibrary,
            Action::SheetRevision,
            Action::ExportSheets,
            Action::SheetNote,
        ] {
            r.act(a.clone());
            assert!(r.app.sheets.dialogs.any(), "{a:?}");
            r.dialogs();
            assert!(r.app.sheets.dialogs.any(), "{a:?}");
            r.app.sheets.dialogs = Default::default();
        }
        r.app.duplicate_sheet(id);
        assert_eq!(r.model().sheets.len(), 2);
    }

    /// The place in the set follows a drag in the navigator, and Page Up and Down go through it.
    #[test]
    fn the_set_is_walked_in_order() {
        let (mut r, a) = with_sheet();
        r.app.duplicate_sheet(a);
        let b = r.model().sheet_set()[1].id;
        assert!(r.app.set_sheet(b, None, Some(1), SheetFields::default()));
        assert_eq!(r.model().sheet_set()[0].id, b);
        r.app.set_view(ViewKind::Sheet(b));
        r.app.step_view(false);
        assert_eq!(r.app.open_sheet(), Some(a));
        r.app.step_view(true);
        assert_eq!(r.app.open_sheet(), Some(b));
    }
}
