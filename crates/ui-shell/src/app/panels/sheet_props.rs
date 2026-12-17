//! Properties of a drawing sheet and of what is placed on it (RFC 0017 §8). A field applies on
//! Enter or when it loses the focus, as one command.

use super::properties::{Filter, category, label, number, value, value_width};
use super::*;
use crate::app::sheets::ItemPatch;
use crate::app::windows::sheets::{block_combo, block_names, format_combo, size_text, table_key};
use app_api::core_bim::{Margins, Sheet, SheetContent};
use app_api::deliverables::{paper, sheets as drawn};
use app_api::{Orientation, SheetFields, SheetItemField};

/// Fields being edited, by name; read from the project again when it changes.
type Texts = BTreeMap<String, String>;
type Numbers = BTreeMap<String, f64>;

/// A text field; the new text when it was changed.
fn text_field(ui: &mut Ui, buf: &mut Texts, key: &str, now: &str, hint: &str) -> Option<String> {
    let s = buf.entry(key.into()).or_insert_with(|| now.to_string());
    let r = ui.add(
        egui::TextEdit::singleline(s)
            .hint_text(hint)
            .desired_width(value_width(ui)),
    );
    if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
        *s = now.to_string();
        r.surrender_focus();
        return None;
    }
    (r.lost_focus() && s.trim() != now).then(|| s.trim().to_string())
}

/// A number field in millimetres (or `unit`); the new value when it was changed.
fn number_field(
    ui: &mut Ui,
    buf: &mut Numbers,
    key: &str,
    now: f64,
    range: std::ops::RangeInclusive<f64>,
    unit: &str,
) -> Option<f64> {
    let v = buf.entry(key.into()).or_insert(now);
    let r = number(
        ui,
        egui::DragValue::new(v)
            .range(range)
            .speed(if unit == " mm" { 0.5 } else { 0.05 })
            .max_decimals(3)
            .suffix(unit),
    );
    ((r.drag_stopped() || r.lost_focus()) && (*v - now).abs() > 1e-6).then_some(*v)
}

impl StructureApp {
    /// Gives the fields' texts again when the project or what is picked has changed.
    fn sheet_buffers(&mut self) -> (Texts, Numbers) {
        let rev = self.session.as_ref().map_or(0, |s| s.model().revision);
        let key = (self.tree_node.clone(), rev);
        if self.sheets.buf.0.as_ref() != Some(&key) {
            self.sheets.buf = (Some(key), Texts::new(), Numbers::new());
        }
        (
            std::mem::take(&mut self.sheets.buf.1),
            std::mem::take(&mut self.sheets.buf.2),
        )
    }

    pub(super) fn sheet_properties(&mut self, ui: &mut Ui, id: Id) {
        let l = self.locale;
        let inches = self.units == UnitSystem::Imperial;
        let (mut texts, mut numbers) = self.sheet_buffers();
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        let s: Sheet = m.sheets[&id].clone();
        let variables: Vec<_> = m.variables.values().cloned().collect();
        let blocks = block_names(m, l);
        let title = s.number.clone();
        self.props_header(ui, Icon::Sheet, &title, &s.title, "");
        let filter = Filter(self.props_filter.trim().to_lowercase());
        let mut f = SheetFields::default();
        let mut new_number = None;
        let mut act: Option<Action> = None;
        let mut open = false;
        let mut delete = false;
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // ---- identity and people
                let cat = tr(l, "ui.props.cat.identity");
                let rows = [
                    ("number", "ui.sheet.number", &s.number),
                    ("title", "ui.sheet.title", &s.title),
                    ("type", "ui.sheet.document_type", &s.document_type),
                    ("designed", "ui.sheet.designed_by", &s.designed_by),
                    ("drawn", "ui.sheet.drawn_by", &s.drawn_by),
                    ("checked", "ui.sheet.checked_by", &s.checked_by),
                    ("approved", "ui.sheet.approved_by", &s.approved_by),
                ];
                let names: Vec<String> = rows.iter().map(|r| tr(l, r.1)).collect();
                let date_t = tr(l, "ui.sheet.date");
                let usual = self.fmt().tr("sheet.document_type", &[]);
                let mut all: Vec<&str> = names.iter().map(String::as_str).collect();
                all.push(&date_t);
                if filter.shows(&cat, &all) {
                    category(ui, "sheet-identity", &cat, true, filter.active(), |ui| {
                        for ((key, _, now), name) in rows.iter().zip(&names) {
                            if !filter.row(&cat, name) {
                                continue;
                            }
                            label(ui, name);
                            let hint = if *key == "type" { &usual } else { "" };
                            if let Some(v) = text_field(ui, &mut texts, key, now, hint) {
                                match *key {
                                    "number" => new_number = Some(v),
                                    "title" => f.title = Some(v),
                                    "type" => f.document_type = Some(v),
                                    "designed" => f.designed_by = Some(v),
                                    "drawn" => f.drawn_by = Some(v),
                                    "checked" => f.checked_by = Some(v),
                                    _ => f.approved_by = Some(v),
                                }
                            }
                            ui.end_row();
                        }
                        if filter.row(&cat, &date_t) {
                            label(ui, &date_t);
                            let now = s.date.clone().unwrap_or_default();
                            let hint = tr(l, "ui.sheet.date_hint");
                            f.date = text_field(ui, &mut texts, "date", &now, &hint);
                            ui.end_row();
                        }
                    });
                }
                // ---- paper
                let cat = tr(l, "ui.sheet.paper");
                let names = [
                    "ui.sheet.format",
                    "ui.sheet.size",
                    "ui.sheet.orientation",
                    "ui.sheet.title_block",
                    "ui.sheet.margin_left",
                    "ui.sheet.margin_other",
                    "ui.sheet.reference_grid",
                ]
                .map(|k| tr(l, k));
                let all: Vec<&str> = names.iter().map(String::as_str).collect();
                if filter.shows(&cat, &all) {
                    category(ui, "sheet-paper", &cat, true, filter.active(), |ui| {
                        let shows = |n: usize| filter.row(&cat, &names[n]);
                        let p = &s.paper;
                        let w = value_width(ui);
                        if shows(0) {
                            label(ui, &names[0]);
                            let mut format = p.format.clone();
                            if format_combo(ui, "sheet-format", w, &mut format, m, inches, l) {
                                if format == paper::CUSTOM {
                                    f.size = Some([p.width, p.height]);
                                } else {
                                    f.format = Some(format);
                                }
                            }
                            ui.end_row();
                        }
                        if shows(1) {
                            if p.format == paper::CUSTOM {
                                for (n, key) in ["width", "height"].into_iter().enumerate() {
                                    label(ui, &tr(l, &format!("ui.sheet.{key}")));
                                    let now = [p.width, p.height];
                                    let range = paper::SIDES;
                                    let v =
                                        number_field(ui, &mut numbers, key, now[n], range, " mm");
                                    if let Some(v) = v {
                                        let mut size = now;
                                        size[n] = v;
                                        f.size = Some(size);
                                    }
                                    ui.end_row();
                                }
                            } else {
                                label(ui, &names[1]);
                                value(ui, size_text([p.width, p.height], inches));
                                ui.end_row();
                            }
                        }
                        if shows(2) {
                            label(ui, &names[2]);
                            let mut portrait = p.width < p.height;
                            let before = portrait;
                            let text = |p: bool| {
                                tr(
                                    l,
                                    if p {
                                        "ui.sheet.portrait"
                                    } else {
                                        "ui.sheet.landscape"
                                    },
                                )
                            };
                            egui::ComboBox::from_id_salt("sheet-orientation")
                                .width(w)
                                .selected_text(text(portrait))
                                .show_ui(ui, |ui| {
                                    for v in [false, true] {
                                        ui.selectable_value(&mut portrait, v, text(v));
                                    }
                                });
                            if portrait != before {
                                f.orientation = Some(if portrait {
                                    Orientation::Portrait
                                } else {
                                    Orientation::Landscape
                                });
                            }
                            ui.end_row();
                        }
                        if shows(3) {
                            label(ui, &names[3]);
                            let mut b = s.title_block.clone();
                            if block_combo(ui, "sheet-block", w, &mut b, &blocks, l) {
                                f.title_block = Some(b);
                            }
                            ui.end_row();
                        }
                        for (n, key, now) in
                            [(4, "left", p.margins.left), (5, "other", p.margins.other)]
                        {
                            if !shows(n) {
                                continue;
                            }
                            label(ui, &names[n]);
                            let range = 0.0..=200.0;
                            let v = number_field(ui, &mut numbers, key, now, range, " mm");
                            if let Some(v) = v {
                                f.margins = Some(if n == 4 {
                                    Margins {
                                        left: v,
                                        ..p.margins
                                    }
                                } else {
                                    Margins {
                                        other: v,
                                        ..p.margins
                                    }
                                });
                            }
                            ui.end_row();
                        }
                        if shows(6) {
                            label(ui, &names[6]);
                            let mut on = p.reference_grid;
                            if ui.checkbox(&mut on, "").changed() {
                                f.reference_grid = Some(on);
                            }
                            ui.end_row();
                        }
                    });
                }
                // ---- revisions
                let cat = tr(l, "ui.sheet.revisions");
                if filter.shows(&cat, &[]) {
                    category(ui, "sheet-revisions", &cat, true, filter.active(), |ui| {
                        let fmt = self.fmt();
                        for r in s.revisions.iter().rev() {
                            let by = if r.by.is_empty() {
                                String::new()
                            } else {
                                format!(" · {}", r.by)
                            };
                            let date = drawn::date_text(&r.date, &fmt);
                            label(ui, &r.code);
                            let text = [&r.reference, &r.description, &format!("{date}{by}")]
                                .into_iter()
                                .filter(|t| !t.is_empty())
                                .cloned()
                                .collect::<Vec<_>>();
                            value(ui, text.join("\n"));
                            ui.end_row();
                        }
                        label(ui, "");
                        if ui.button(tr(l, "ui.action.sheet_revision")).clicked() {
                            act = Some(Action::SheetRevision);
                        }
                        ui.end_row();
                    });
                }
                // ---- the project's own variables on this sheet
                let cat = tr(l, "ui.sheet.variables");
                let names: Vec<String> = variables
                    .iter()
                    .map(|v| {
                        if v.label.is_empty() {
                            v.name.clone()
                        } else {
                            v.label.clone()
                        }
                    })
                    .collect();
                let all: Vec<&str> = names.iter().map(String::as_str).collect();
                if !variables.is_empty() && filter.shows(&cat, &all) {
                    category(ui, "sheet-variables", &cat, true, filter.active(), |ui| {
                        for (v, name) in variables.iter().zip(&names) {
                            if !filter.row(&cat, name) {
                                continue;
                            }
                            label(ui, name);
                            let now = s.values.get(&v.name).cloned().unwrap_or_default();
                            let key = format!("user.{}", v.name);
                            // empty goes back to the project's value, shown faint
                            if let Some(n) = text_field(ui, &mut texts, &key, &now, &v.value) {
                                let n = Some(n).filter(|n| !n.is_empty());
                                f.values.insert(v.name.clone(), n);
                            }
                            ui.end_row();
                        }
                    });
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if self.view_kind != ViewKind::Sheet(id) {
                        open = ui.button(tr(l, "ui.sheet.open")).clicked();
                    }
                    for a in [Action::SheetLibrary, Action::ExportSheets] {
                        if let Some(spec) = commands::get(&a)
                            && ui.button(spec.title(l)).clicked()
                        {
                            act = Some(a);
                        }
                    }
                    delete = ui.button(tr(l, "ui.sheet.delete")).clicked();
                });
            });
        self.sheets.buf.1 = texts;
        self.sheets.buf.2 = numbers;
        if open {
            self.set_view(ViewKind::Sheet(id));
        }
        if delete {
            return self.delete_sheet_selected(id, None);
        }
        if f != SheetFields::default() || new_number.is_some() {
            // the fields read the project again, also when the edit is refused
            self.sheets.buf.0 = None;
            self.set_sheet(id, new_number, None, f);
        }
        if let Some(a) = act {
            let ctx = ui.ctx().clone();
            self.dispatch(&ctx, a);
        }
    }

    pub(super) fn sheet_item_properties(&mut self, ui: &mut Ui, sheet: Id, item: Id) {
        let l = self.locale;
        let (lu, lk) = self.unit(Quantity::Length);
        let lu = format!(" {lu}");
        let (mut texts, mut numbers) = self.sheet_buffers();
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        let s = &m.sheets[&sheet];
        let on = s.number.clone();
        let Some(i) = s.items.iter().find(|i| i.id == item).cloned() else {
            return;
        };
        let own_fmt = self.sheet_fmt();
        let name = drawn::content_name(m, &i.content, &own_fmt);
        let scale = drawn::scale_of(m, &i.content);
        let (kind, icon) = match &i.content {
            SheetContent::View { .. } => ("ui.sheet.view", Icon::PlanView),
            SheetContent::Detail { .. } => ("ui.sheet.detail", Icon::Beam),
            SheetContent::Table { table, .. } => (table_key(*table), Icon::Table),
            SheetContent::Note { .. } => ("ui.sheet.note", Icon::Note),
            SheetContent::Image { .. } => ("ui.sheet.image", Icon::Image),
        };
        let kind = tr(l, kind);
        self.props_header(ui, icon, &name, &format!("{kind} · {on}"), "");
        let filter = Filter(self.props_filter.trim().to_lowercase());
        let mut p = ItemPatch::default();
        let mut changed = false;
        let mut crop_now = false;
        let mut delete = false;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let cat = kind.clone();
                let t = |k: &str| tr(l, k);
                let open = |ui: &mut Ui, name: &str| {
                    let shown = filter.row(&cat, name);
                    if shown {
                        label(ui, name);
                    }
                    shown
                };
                category(ui, "sheet-item", &cat, true, filter.active(), |ui| {
                    for (n, axis) in ["X", "Y"].into_iter().enumerate() {
                        if open(ui, &format!("{} {axis}", t("ui.note.position"))) {
                            let range = -10_000.0..=10_000.0;
                            let v = number_field(ui, &mut numbers, axis, i.at[n], range, " mm");
                            if let Some(v) = v {
                                let mut at = i.at;
                                at[n] = v;
                                p.at = Some(at);
                                changed = true;
                            }
                            ui.end_row();
                        }
                    }
                    if let Some(now) = scale
                        && open(ui, &t("ui.sheet.scale"))
                    {
                        let own = match &i.content {
                            SheetContent::View { scale, .. } => scale.is_none(),
                            _ => false,
                        };
                        ui.vertical(|ui| {
                            let range = 1.0..=f64::from(app_api::core_bim::annotation::MAX_SCALE);
                            let v = numbers.entry("scale".into()).or_insert(f64::from(now));
                            let r = number(
                                ui,
                                egui::DragValue::new(v)
                                    .range(range)
                                    .speed(1.0)
                                    .max_decimals(0)
                                    .prefix("1:"),
                            );
                            let n = v.round() as u32;
                            if (r.drag_stopped() || r.lost_focus()) && n != now {
                                p.scale = Some(n);
                                changed = true;
                            }
                            if matches!(i.content, SheetContent::View { .. }) {
                                let mut own = own;
                                if ui.checkbox(&mut own, t("ui.sheet.own_scale")).changed() {
                                    if own {
                                        p.clear.push(SheetItemField::Scale);
                                    } else {
                                        p.scale = Some(now);
                                    }
                                    changed = true;
                                }
                            }
                        });
                        ui.end_row();
                    }
                    match &i.content {
                        SheetContent::View { crop, .. } => {
                            if open(ui, &t("ui.sheet.crop")) {
                                ui.vertical(|ui| {
                                    let w = value_width(ui);
                                    let b = egui::Button::new(t("ui.sheet.crop_window"));
                                    if ui.add_sized([w, 24.0], b).clicked() {
                                        crop_now = true;
                                    }
                                    if crop.is_some() {
                                        let b = egui::Button::new(t("ui.sheet.crop_clear"));
                                        if ui.add_sized([w, 24.0], b).clicked() {
                                            p.clear.push(SheetItemField::Crop);
                                            changed = true;
                                        }
                                    }
                                });
                                ui.end_row();
                            }
                            for (k, name) in [
                                (0, "ui.sheet.crop_left"),
                                (1, "ui.sheet.crop_bottom"),
                                (2, "ui.sheet.crop_right"),
                                (3, "ui.sheet.crop_top"),
                            ] {
                                let Some(r) = crop else { break };
                                if !open(ui, &t(name)) {
                                    continue;
                                }
                                let now = r[k / 2][k % 2] * lk;
                                let range = -1e6..=1e6;
                                let v = number_field(ui, &mut numbers, name, now, range, &lu);
                                if let Some(v) = v {
                                    let mut r = *r;
                                    r[k / 2][k % 2] = v / lk;
                                    p.crop = Some(r);
                                    changed = true;
                                }
                                ui.end_row();
                            }
                        }
                        SheetContent::Table { rows, .. } => {
                            if open(ui, &t("ui.sheet.rows")) {
                                let now = rows.map_or(String::new(), |[a, b]| {
                                    // counted from 1, both included
                                    format!("{}-{b}", a + 1)
                                });
                                let hint = t("ui.sheet.rows_all");
                                if let Some(v) = text_field(ui, &mut texts, "rows", &now, &hint) {
                                    changed = true;
                                    match rows_of(&v) {
                                        Some(r) => p.rows = Some(r),
                                        None if v.is_empty() => {
                                            p.clear.push(SheetItemField::Rows);
                                        }
                                        // refused, with the reason
                                        None => p.rows = Some([0, 0]),
                                    }
                                }
                                ui.end_row();
                            }
                        }
                        SheetContent::Note {
                            text,
                            width,
                            text_height,
                        } => {
                            if open(ui, &t("ui.note.content")) {
                                let s = texts.entry("text".into()).or_insert(text.clone());
                                let r = ui.add(
                                    egui::TextEdit::multiline(s)
                                        .desired_rows(5)
                                        .desired_width(value_width(ui)),
                                );
                                if r.lost_focus() && !s.trim().is_empty() && s.trim() != text {
                                    p.text = Some(s.trim().to_string());
                                    changed = true;
                                }
                                ui.end_row();
                            }
                            if open(ui, &t("ui.sheet.width")) {
                                let range = 5.0..=5000.0;
                                p.width =
                                    number_field(ui, &mut numbers, "width", *width, range, " mm");
                                changed |= p.width.is_some();
                                ui.end_row();
                            }
                            if open(ui, &t("ui.note.text_height")) {
                                let range = 1.0..=50.0;
                                let now = *text_height;
                                p.text_height =
                                    number_field(ui, &mut numbers, "height", now, range, " mm");
                                changed |= p.text_height.is_some();
                                ui.end_row();
                            }
                        }
                        SheetContent::Image { width, .. } => {
                            if open(ui, &t("ui.sheet.width")) {
                                let range = 5.0..=5000.0;
                                p.width =
                                    number_field(ui, &mut numbers, "width", *width, range, " mm");
                                changed |= p.width.is_some();
                                ui.end_row();
                            }
                        }
                        SheetContent::Detail { .. } => {}
                    }
                    let captioned = !matches!(
                        i.content,
                        SheetContent::Note { .. } | SheetContent::Image { .. }
                    ) || i.caption.is_some();
                    if captioned && open(ui, &t("ui.sheet.caption")) {
                        ui.vertical(|ui| {
                            let mut on = i.caption.as_deref() != Some("");
                            if ui.checkbox(&mut on, t("ui.sheet.caption_show")).changed() {
                                if on {
                                    p.clear.push(SheetItemField::Caption);
                                } else {
                                    p.caption = Some(String::new());
                                }
                                changed = true;
                            }
                            if !on {
                                return;
                            }
                            // empty: the name made from the content, shown faint
                            let now = i.caption.clone().unwrap_or_default();
                            if let Some(v) = text_field(ui, &mut texts, "caption", &now, &name) {
                                if v.is_empty() {
                                    p.clear.push(SheetItemField::Caption);
                                } else {
                                    p.caption = Some(v);
                                }
                                changed = true;
                            }
                        });
                        ui.end_row();
                    }
                });
                ui.add_space(6.0);
                delete = ui.button(t("ui.sheet.remove")).clicked();
            });
        self.sheets.buf.1 = texts;
        self.sheets.buf.2 = numbers;
        if delete {
            return self.delete_sheet_selected(sheet, Some(item));
        }
        if crop_now {
            self.set_view(ViewKind::Sheet(sheet));
            self.pick_sheet(sheet, Some(item));
            self.sheets.placing = None;
            self.sheets.crop = Some(item);
        }
        if changed {
            self.sheets.buf.0 = None;
            self.edit_item(sheet, item, p);
        }
    }
}

/// "3-12" as the rows from the third to the twelfth; `None` for every row.
fn rows_of(text: &str) -> Option<[u32; 2]> {
    let (a, b) = text.split_once(['-', '–'])?;
    let (a, b): (u32, u32) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (a >= 1 && b >= a).then(|| [a - 1, b])
}

#[cfg(test)]
mod tests {
    use super::rows_of;

    #[test]
    fn rows_are_counted_from_one() {
        assert_eq!(rows_of("3-12"), Some([2, 12]));
        assert_eq!(rows_of(" 1 – 1 "), Some([0, 1]));
        for bad in ["", "0-4", "5-2", "x"] {
            assert_eq!(rows_of(bad), None);
        }
    }
}
