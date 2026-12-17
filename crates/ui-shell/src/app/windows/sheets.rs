//! The dialogs of the drawing sheets (RFC 0017 §8): new sheets, blank or generated from the
//! model; title blocks, images and variables; a revision; the export; and the small ones for a
//! note, a detail drawing and the numbers.

use super::*;
use crate::sheet_view;
use app_api::core_bim::{SheetContent, SheetTable};
use app_api::deliverables::{paper, sheets as drawn};
use app_api::environment::files::title_block::TitleBlock;
use app_api::sheets::{SheetFile, today};
use app_api::{ContentInput, Orientation, SheetFields};

/// Millimetres in an inch.
const INCH: f64 = 25.4;

/// Which dialog of the sheets is open.
#[derive(Default)]
pub(crate) struct Dialogs {
    new: Option<NewSheets>,
    library: Option<Library>,
    revision: Option<Revision>,
    export: Option<Export>,
    note: Option<Note>,
    detail: Option<Detail>,
    renumber: Option<(String, u32, String)>,
}

impl Dialogs {
    pub(crate) fn any(&self) -> bool {
        self.new.is_some()
            || self.library.is_some()
            || self.revision.is_some()
            || self.export.is_some()
            || self.note.is_some()
            || self.detail.is_some()
            || self.renumber.is_some()
    }
}

struct NewSheets {
    /// Sheets made from the model instead of a blank one.
    generate: bool,
    number: String,
    title: String,
    format: String,
    /// Of a custom sheet (mm).
    size: [f64; 2],
    portrait: bool,
    block: String,
    /// Generated: the numbers' pattern and what to make sheets of.
    pattern: String,
    plans: bool,
    elevations: bool,
    details: bool,
    tables: Vec<SheetTable>,
    /// The sheet as it would be, and the fields it was made for.
    preview: Option<(String, Preview)>,
    error: String,
}

/// The sheet composed, or why it cannot be.
type Preview = Result<(drawn::Composed, app_api::core_bim::Model), String>;

#[derive(Default)]
struct Library {
    /// A title block being edited as text.
    text: Option<(String, String)>,
    /// Values of the variables being edited: name → label, value.
    fields: BTreeMap<String, [String; 2]>,
    revision: u64,
    new: [String; 3],
    error: String,
}

struct Revision {
    sheets: BTreeSet<Id>,
    code: String,
    date: String,
    reference: String,
    description: String,
    by: String,
    error: String,
}

struct Export {
    sheets: BTreeSet<Id>,
    kind: SheetFile,
    /// What is wrong with each sheet, when the dialog opened.
    warnings: Vec<(Id, Vec<String>)>,
    error: String,
}

struct Note {
    sheet: Id,
    /// The note edited; a new one is placed afterwards.
    item: Option<Id>,
    text: String,
    width: f64,
    height: f64,
    error: String,
}

struct Detail {
    query: String,
    elements: Vec<(Id, String, String)>,
    picked: Option<Id>,
}

impl StructureApp {
    pub(crate) fn sheet_windows(&mut self, ctx: &egui::Context) {
        if self.session.is_none() {
            self.sheets.dialogs = Dialogs::default();
            return;
        }
        self.new_sheet_window(ctx);
        self.sheet_library_window(ctx);
        self.title_block_text_window(ctx);
        self.sheet_revision_window(ctx);
        self.sheet_export_window(ctx);
        self.sheet_note_window(ctx);
        self.sheet_detail_window(ctx);
        self.renumber_window(ctx);
    }

    /// Why the last command was refused, to show in the dialog that gave it.
    fn refusal(&self) -> String {
        self.status
            .as_ref()
            .filter(|s| s.error)
            .map(|s| s.text.clone())
            .unwrap_or_default()
    }

    // -------------------------------------------------------------------------- new sheets

    pub(crate) fn open_new_sheet(&mut self, generate: bool) {
        let number = self.next_number();
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        // like the last one, or as the project's environment says
        let (format, block) = paper::defaults(m);
        let mut f = NewSheets {
            generate,
            pattern: pattern(&number),
            number,
            title: String::new(),
            format: format.id.clone(),
            size: [1189.0, 420.0],
            portrait: format.id == "A4",
            block,
            plans: true,
            elevations: true,
            details: !self.multi.is_empty(),
            tables: vec![],
            preview: None,
            error: String::new(),
        };
        if let Some(s) = m.sheet_set().last() {
            f.format = s.paper.format.clone();
            f.size = [s.paper.width, s.paper.height];
            f.portrait = s.paper.width < s.paper.height;
            f.block = s.title_block.clone();
        }
        self.sheets.dialogs.new = Some(f);
    }

    fn new_sheet_window(&mut self, ctx: &egui::Context) {
        let Some(mut f) = self.sheets.dialogs.new.take() else {
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let inches = self.units == UnitSystem::Imperial;
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        let fields = f.fields(self.workspace_people());
        let key = format!("{}|{fields:?}|{}", f.number, m.revision);
        if f.preview.as_ref().is_none_or(|(k, _)| *k != key) {
            let fmt = self.sheet_fmt();
            let today = today();
            let cx = drawn::Context {
                fmt: &fmt,
                today: &today,
                images: true,
            };
            let made = app_api::sheets::draft(m, &f.number, &fields)
                .map(|(m, s)| (drawn::compose(&m, &s, &cx), m));
            f.preview = Some((key, made));
        }
        let selection: Vec<String> = self
            .multi
            .iter()
            .filter(|id| m.elements.contains_key(id))
            .map(Id::to_string)
            .collect();
        let blocks = block_names(m, l);
        let title = t("ui.sheet.new");
        let spec = Spec {
            id: "new-sheet-dialog",
            title: &title,
            subtitle: "",
            width: 760.0,
            modal: true,
        };
        let textures = &mut self.sheets.textures;
        let choice = dialog::show(ctx, &spec, |ui| {
            dialog::segmented(
                ui,
                &mut f.generate,
                &[
                    (false, Some(Icon::Sheet), t("ui.sheet.blank")),
                    (true, Some(Icon::Building), t("ui.sheet.generate")),
                ],
            );
            ui.add_space(10.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 24.0;
                ui.vertical(|ui| {
                    ui.set_width(330.0);
                    if f.generate {
                        dialog::field(
                            ui,
                            &t("ui.sheet.pattern"),
                            Some(&t("ui.sheet.pattern_hint")),
                            |ui| ui.text_edit_singleline(&mut f.pattern),
                        );
                    } else {
                        dialog::field(ui, &t("ui.sheet.number"), None, |ui| {
                            ui.text_edit_singleline(&mut f.number)
                        });
                        dialog::field(ui, &t("ui.sheet.title"), None, |ui| {
                            ui.text_edit_singleline(&mut f.title)
                        });
                    }
                    paper_fields(ui, &mut f, m, inches, l);
                    dialog::field(ui, &t("ui.sheet.title_block"), None, |ui| {
                        block_combo(ui, "new-sheet-block", 330.0, &mut f.block, &blocks, l);
                    });
                    if f.generate {
                        dialog::section(ui, &t("ui.sheet.from_model"));
                        ui.checkbox(&mut f.plans, t("ui.tree.plans"));
                        ui.checkbox(&mut f.elevations, t("ui.tree.elevations"));
                        let n = selection.len().to_string();
                        ui.add_enabled(
                            !selection.is_empty(),
                            egui::Checkbox::new(
                                &mut f.details,
                                tra(l, "ui.sheet.details_of", &[("n", &n)]),
                            ),
                        )
                        .on_disabled_hover_text(t("ui.sheet.details_hint"));
                        for table in SheetTable::ALL {
                            let mut on = f.tables.contains(&table);
                            if ui.checkbox(&mut on, t(table_key(table))).changed() {
                                f.tables.retain(|x| *x != table);
                                if on {
                                    f.tables.push(table);
                                }
                            }
                        }
                    }
                    error_line(ui, &f.error);
                });
                // ---- the sheet as it would be
                ui.vertical(|ui| {
                    let max = egui::vec2(340.0, 320.0);
                    let (rect, _) = ui.allocate_exact_size(max, egui::Sense::hover());
                    match &f.preview {
                        Some((_, Ok((c, m)))) => {
                            let size = [c.width, c.height];
                            let box_ = egui::Rect::from_center_size(
                                rect.center(),
                                sheet_view::preview_size(size, max),
                            );
                            let sc = sheet_view::Screen::fit(size, box_, 4.0);
                            let look = sheet_view::Look {
                                color: false,
                                tint: None,
                                files: &m.images,
                            };
                            let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                            sheet_view::paint_sheet(&p, &sc, c, &look, textures);
                        }
                        Some((_, Err(e))) => {
                            let t = crate::theme::of(ui);
                            let text = RichText::new(e).color(t.warn);
                            ui.put(rect, egui::Label::new(text).wrap());
                        }
                        None => {}
                    }
                    if !paper::margins_verified(m) {
                        let text = RichText::new(t("ui.sheet.unverified")).size(11.5);
                        let weak = crate::theme::of(ui).text_weak;
                        ui.add(egui::Label::new(text.color(weak)).wrap());
                    }
                });
            });
            let nothing = f.generate
                && !f.plans
                && !f.elevations
                && f.tables.is_empty()
                && !(f.details && !selection.is_empty());
            let refused = f.preview.as_ref().and_then(|(_, p)| p.as_ref().err());
            let ready = if let Some(e) = refused {
                Err(e.clone())
            } else if nothing {
                Err(t("ui.sheet.nothing_chosen"))
            } else if !f.generate && f.number.trim().is_empty() {
                Err(t("ui.sheet.needs_number"))
            } else {
                Ok(())
            };
            Footer {
                primary: t(if f.generate {
                    "ui.sheet.generate_button"
                } else {
                    "ui.sheet.create_button"
                }),
                ready,
                note: f.generate.then(|| t("ui.sheet.generate_note")),
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });
        match choice {
            Choice::Cancel => {}
            Choice::Stay => self.sheets.dialogs.new = Some(f),
            Choice::Primary => {
                let before: BTreeSet<Id> = m.sheets.keys().copied().collect();
                let none = |on: bool| if on { None } else { Some(vec![]) };
                let (key, cmd) = if f.generate {
                    (
                        "ui.intent.sheet_generate",
                        Command::GenerateSheets {
                            plans: none(f.plans),
                            elevations: none(f.elevations),
                            details: if f.details { selection } else { vec![] },
                            tables: f.tables.clone(),
                            scales: vec![],
                            detail_scales: vec![],
                            pattern: Some(f.pattern.trim().to_string()).filter(|p| !p.is_empty()),
                            fields,
                        },
                    )
                } else {
                    (
                        "ui.intent.sheet_new",
                        Command::CreateSheet {
                            number: f.number.clone(),
                            fields,
                        },
                    )
                };
                let intent = tra(l, key, &[("sheet", f.number.trim())]);
                if !self.run(&intent, vec![cmd]) {
                    f.error = self.refusal();
                    self.sheets.dialogs.new = Some(f);
                    return;
                }
                // the first of the new ones opens
                let new = self.session.as_ref().and_then(|s| {
                    let set = s.model().sheet_set();
                    set.iter().find(|s| !before.contains(&s.id)).map(|s| s.id)
                });
                match new {
                    Some(id) => {
                        self.set_view(ViewKind::Sheet(id));
                        self.pick_sheet(id, None);
                    }
                    None => self.info(t("ui.sheet.all_there")),
                }
            }
        }
    }

    /// Who designs, draws, checks and approves, as on the last sheet.
    fn workspace_people(&self) -> [String; 4] {
        self.session
            .as_ref()
            .and_then(|s| {
                let last = s.model().sheet_set().last().copied()?;
                Some([
                    last.designed_by.clone(),
                    last.drawn_by.clone(),
                    last.checked_by.clone(),
                    last.approved_by.clone(),
                ])
            })
            .unwrap_or_default()
    }

    // -------------------------------------------------- title blocks, images and variables

    pub(crate) fn open_sheet_library(&mut self) {
        self.sheets.dialogs.library = Some(Library::default());
    }

    fn sheet_library_window(&mut self, ctx: &egui::Context) {
        let Some(mut f) = self.sheets.dialogs.library.take() else {
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        if f.revision != m.revision {
            f.fields.clear();
            f.revision = m.revision;
        }
        let mut cmd: Option<(String, Command)> = None;
        let mut image: Option<Option<&str>> = None;
        let mut import = false;
        let mut save: Option<(String, String)> = None;
        let title = t("ui.sheet.library");
        let subtitle = t("ui.sheet.library_sub");
        let spec = Spec {
            id: "sheet-library-dialog",
            title: &title,
            subtitle: &subtitle,
            width: 680.0,
            modal: true,
        };
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            egui::ScrollArea::vertical()
                .max_height(500.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    // ---- title blocks
                    dialog::section(ui, &t("ui.sheet.title_blocks"));
                    for (b, text) in paper::title_blocks(m) {
                        let mine = m.title_blocks.contains_key(&b.id);
                        let used = m.sheets.values().filter(|s| s.title_block == b.id).count();
                        row(ui, |ui| {
                            ui.label(RichText::new(&b.id).family(crate::theme::semibold()));
                            let state = if used > 0 {
                                tra(l, "ui.sheet.used_on", &[("n", &used.to_string())])
                            } else if mine {
                                t("ui.sheet.in_project")
                            } else {
                                t("ui.sheet.installed")
                            };
                            let about = format!("{} · {state}", b.title.get(l.tag()));
                            ui.label(RichText::new(about).color(tk.text_weak));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button(t("ui.sheet.save_file")).clicked() {
                                        save = Some((b.id.clone(), text.clone()));
                                    }
                                    if ui.button(t("ui.sheet.edit_text")).clicked() {
                                        f.text = Some((b.id.clone(), text.clone()));
                                    }
                                    if let Some(new) = paper::title_block_update(m, &b.id)
                                        && ui
                                            .button(t("ui.sheet.update_block"))
                                            .on_hover_text(t("ui.sheet.update_block_tip"))
                                            .clicked()
                                    {
                                        let name =
                                            tra(l, "ui.intent.title_block", &[("name", &b.id)]);
                                        cmd = Some((name, Command::ImportTitleBlock { text: new }));
                                    }
                                },
                            );
                        });
                    }
                    ui.add_space(4.0);
                    import = ui.button(t("ui.sheet.import_block")).clicked();

                    // ---- images
                    dialog::section(ui, &t("ui.sheet.images"));
                    if m.images.is_empty() {
                        ui.label(RichText::new(t("ui.sheet.no_images")).color(tk.text_weak));
                    }
                    for i in m.images.values() {
                        row(ui, |ui| {
                            ui.label(RichText::new(&i.name).family(crate::theme::semibold()));
                            let size = format!("{} × {} px", i.width, i.height);
                            ui.label(RichText::new(size).color(tk.text_weak));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button(t("ui.action.delete_short")).clicked() {
                                        let intent =
                                            tra(l, "ui.intent.image_delete", &[("name", &i.name)]);
                                        let name = i.name.clone();
                                        cmd = Some((intent, Command::DeleteImage { name }));
                                    }
                                },
                            );
                        });
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui
                            .button(t("ui.sheet.import_logo"))
                            .on_hover_text(t("ui.sheet.import_logo_tip"))
                            .clicked()
                        {
                            image = Some(Some("logo"));
                        }
                        if ui.button(t("ui.sheet.import_image")).clicked() {
                            image = Some(None);
                        }
                    });

                    // ---- the project's own variables
                    dialog::section(ui, &t("ui.sheet.variables"));
                    let hint = RichText::new(t("ui.sheet.variables_hint"))
                        .size(11.5)
                        .color(tk.text_weak);
                    ui.add(egui::Label::new(hint).wrap());
                    ui.add_space(4.0);
                    egui::Grid::new("sheet-variables")
                        .num_columns(4)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            for k in [
                                "ui.sheet.var_name",
                                "ui.sheet.var_label",
                                "ui.sheet.var_value",
                            ] {
                                ui.label(RichText::new(t(k)).size(11.5).color(tk.text_weak));
                            }
                            ui.end_row();
                            crate::theme::framed(ui);
                            for v in m.variables.values() {
                                ui.monospace(format!("{{user.{}}}", v.name));
                                let e = f
                                    .fields
                                    .entry(v.name.clone())
                                    .or_insert_with(|| [v.label.clone(), v.value.clone()]);
                                let mut left = false;
                                for s in e.iter_mut() {
                                    let r = ui.add(
                                        egui::TextEdit::singleline(s)
                                            .desired_width(170.0)
                                            .min_size(egui::vec2(170.0, 0.0)),
                                    );
                                    left |= r.lost_focus();
                                }
                                if left && *e != [v.label.clone(), v.value.clone()] {
                                    let intent = tra(l, "ui.intent.variable", &[("name", &v.name)]);
                                    cmd = Some((
                                        intent,
                                        Command::SetVariable {
                                            name: v.name.clone(),
                                            label: Some(e[0].clone()),
                                            value: Some(e[1].clone()),
                                        },
                                    ));
                                }
                                if ui.button(t("ui.action.delete_short")).clicked() {
                                    let intent =
                                        tra(l, "ui.intent.variable_delete", &[("name", &v.name)]);
                                    let name = v.name.clone();
                                    cmd = Some((intent, Command::DeleteVariable { name }));
                                }
                                ui.end_row();
                            }
                            let widths = [130.0, 170.0, 170.0];
                            for (s, w) in f.new.iter_mut().zip(widths) {
                                ui.add(
                                    egui::TextEdit::singleline(s)
                                        .desired_width(w)
                                        .min_size(egui::vec2(w, 0.0)),
                                );
                            }
                            let can = !f.new[0].trim().is_empty();
                            let add = egui::Button::new(t("ui.sheet.add"));
                            if ui.add_enabled(can, add).clicked() {
                                let name = f.new[0].trim().to_string();
                                let intent = tra(l, "ui.intent.variable", &[("name", &name)]);
                                cmd = Some((
                                    intent,
                                    Command::SetVariable {
                                        name,
                                        label: Some(f.new[1].clone()),
                                        value: Some(f.new[2].clone()),
                                    },
                                ));
                            }
                            ui.end_row();
                        });
                    error_line(ui, &f.error);
                });
            Footer {
                primary: t("ui.sheet.done"),
                ready: Ok(()),
                note: None,
                cancel: None,
                danger: false,
            }
        });
        let mut add = false;
        if let Some((_, Command::SetVariable { name, .. })) = &cmd {
            add = *name == f.new[0].trim();
        }
        if import
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("TOML", &["toml"])
                .pick_file()
        {
            match std::fs::read_to_string(&path) {
                Ok(text) => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let intent = tra(l, "ui.intent.title_block", &[("name", &name)]);
                    cmd = Some((intent, Command::ImportTitleBlock { text }));
                }
                Err(e) => f.error = format!("{}: {e}", path.display()),
            }
        }
        if let Some((id, text)) = save
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("TOML", &["toml"])
                .set_file_name(format!("{id}.toml"))
                .save_file()
            && let Err(e) = std::fs::write(&path, text)
        {
            f.error = e.to_string();
        }
        if let Some(name) = image {
            f.error.clear();
            if self.import_image(name).is_none() {
                f.error = self.refusal();
            }
        }
        if let Some((intent, c)) = cmd {
            if self.run(&intent, vec![c]) {
                f.error.clear();
                if add {
                    f.new = Default::default();
                }
            } else {
                f.error = self.refusal();
                f.fields.clear();
            }
        }
        // under the text editor, the keys are the editor's
        if choice == Choice::Stay || f.text.is_some() {
            self.sheets.dialogs.library = Some(f);
        }
    }

    /// The text of a title block, over the window of the library.
    fn title_block_text_window(&mut self, ctx: &egui::Context) {
        let Some((id, mut text)) = self
            .sheets
            .dialogs
            .library
            .as_mut()
            .and_then(|f| f.text.take())
        else {
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let title = t("ui.sheet.title_block");
        let spec = Spec {
            id: "title-block-text",
            title: &title,
            subtitle: &id,
            width: 640.0,
            modal: true,
        };
        let choice = dialog::show(ctx, &spec, |ui| {
            egui::ScrollArea::vertical()
                .max_height(420.0)
                .show(ui, |ui| {
                    crate::theme::framed(ui);
                    ui.add(
                        egui::TextEdit::multiline(&mut text)
                            .code_editor()
                            .desired_rows(24)
                            .desired_width(f32::INFINITY),
                    );
                });
            Footer {
                primary: t("ui.sheet.apply"),
                ready: TitleBlock::parse(&text).map(|_| ()),
                note: Some(t("ui.sheet.block_text_note")),
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });
        let intent = tra(l, "ui.intent.title_block", &[("name", &id)]);
        let keep = match choice {
            Choice::Cancel => false,
            Choice::Stay => true,
            Choice::Primary => {
                let cmd = Command::ImportTitleBlock { text: text.clone() };
                !self.run(&intent, vec![cmd])
            }
        };
        let error = self.refusal();
        if let Some(f) = self.sheets.dialogs.library.as_mut() {
            if choice == Choice::Primary {
                f.error = if keep { error } else { String::new() };
            }
            f.text = keep.then_some((id, text));
        }
    }

    // --------------------------------------------------------------------------- revisions

    pub(crate) fn open_sheet_revision(&mut self) {
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        if m.sheets.is_empty() {
            return self.error(tr(self.locale, "ui.sheet.none"));
        }
        let here = self
            .open_sheet()
            .or(self.sheet_selected().map(|(id, _)| id));
        let sheets: BTreeSet<Id> = match here {
            Some(id) => BTreeSet::from([id]),
            None => m.sheets.keys().copied().collect(),
        };
        let last = sheets
            .iter()
            .filter_map(|id| m.sheets[id].revisions.last())
            .max_by(|a, b| a.date.cmp(&b.date));
        self.sheets.dialogs.revision = Some(Revision {
            code: last.map_or("0".into(), |r| next_code(&r.code)),
            by: last.map(|r| r.by.clone()).unwrap_or_default(),
            date: today(),
            reference: String::new(),
            description: String::new(),
            sheets,
            error: String::new(),
        });
    }

    fn sheet_revision_window(&mut self, ctx: &egui::Context) {
        let Some(mut f) = self.sheets.dialogs.revision.take() else {
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        let title = t("ui.sheet.revision");
        let spec = Spec {
            id: "sheet-revision-dialog",
            title: &title,
            subtitle: "",
            width: 460.0,
            modal: true,
        };
        let choice = dialog::show(ctx, &spec, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(120.0);
                    dialog::field(ui, &t("ui.sheet.rev_code"), None, |ui| {
                        ui.text_edit_singleline(&mut f.code)
                    });
                });
                ui.vertical(|ui| {
                    ui.set_width(280.0);
                    dialog::field(
                        ui,
                        &t("ui.sheet.date"),
                        Some(&t("ui.sheet.date_hint")),
                        |ui| ui.text_edit_singleline(&mut f.date),
                    );
                });
            });
            dialog::field(
                ui,
                &t("ui.sheet.rev_reference"),
                Some(&t("ui.sheet.rev_reference_hint")),
                |ui| ui.text_edit_singleline(&mut f.reference),
            );
            dialog::field(ui, &t("ui.sheet.rev_description"), None, |ui| {
                ui.text_edit_singleline(&mut f.description)
            });
            dialog::field(ui, &t("ui.sheet.rev_by"), None, |ui| {
                ui.text_edit_singleline(&mut f.by)
            });
            dialog::section(ui, &t("ui.sheet.sheets"));
            sheet_list(ui, m, &mut f.sheets, 180.0, |_| 0, l);
            error_line(ui, &f.error);
            let ready = if f.sheets.is_empty() {
                Err(t("ui.sheet.none_chosen"))
            } else if f.code.trim().is_empty() {
                Err(t("ui.sheet.needs_code"))
            } else if !drawn::valid_date(f.date.trim()) {
                Err(t("ui.sheet.date_hint"))
            } else {
                Ok(())
            };
            Footer {
                primary: t("ui.sheet.add"),
                ready,
                note: None,
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });
        match choice {
            Choice::Cancel => {}
            Choice::Stay => self.sheets.dialogs.revision = Some(f),
            Choice::Primary => {
                let intent = tra(l, "ui.intent.sheet_revision", &[("code", f.code.trim())]);
                let cmd = Command::AddSheetRevision {
                    sheets: f.sheets.iter().map(Id::to_string).collect(),
                    code: f.code.trim().into(),
                    date: f.date.trim().into(),
                    reference: f.reference.trim().into(),
                    description: f.description.trim().into(),
                    by: f.by.trim().into(),
                };
                if !self.run(&intent, vec![cmd]) {
                    f.error = self.refusal();
                    self.sheets.dialogs.revision = Some(f);
                }
            }
        }
    }

    // ------------------------------------------------------------------------------ export

    pub(crate) fn open_sheet_export(&mut self) {
        let fmt = self.sheet_fmt();
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        if m.sheets.is_empty() {
            return self.error(tr(self.locale, "ui.sheet.none"));
        }
        let today = today();
        let cx = drawn::Context {
            fmt: &fmt,
            today: &today,
            images: true,
        };
        let own = self.fmt();
        let warnings = m
            .sheet_set()
            .into_iter()
            .map(|s| {
                let c = drawn::compose(m, s, &cx);
                (s.id, c.warnings.iter().map(|w| w.text(&own)).collect())
            })
            .collect();
        self.sheets.dialogs.export = Some(Export {
            sheets: m.sheets.keys().copied().collect(),
            kind: SheetFile::Pdf,
            warnings,
            error: String::new(),
        });
    }

    fn sheet_export_window(&mut self, ctx: &egui::Context) {
        let Some(mut f) = self.sheets.dialogs.export.take() else {
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        let title = t("ui.sheet.export");
        let spec = Spec {
            id: "sheet-export-dialog",
            title: &title,
            subtitle: "",
            width: 560.0,
            modal: true,
        };
        let color = &mut self.sheets.color;
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            dialog::field(ui, &t("ui.sheet.files"), None, |ui| {
                dialog::segmented(
                    ui,
                    &mut f.kind,
                    &[
                        (SheetFile::Pdf, None, t("ui.sheet.pdf_one")),
                        (SheetFile::PdfEach, None, t("ui.sheet.pdf_each")),
                        (SheetFile::DxfEach, None, t("ui.sheet.dxf_each")),
                    ],
                )
            });
            let dxf = f.kind == SheetFile::DxfEach;
            ui.add_enabled(!dxf, egui::Checkbox::new(color, t("ui.sheet.in_color")));
            dialog::section(ui, &t("ui.sheet.sheets"));
            let count = |id: Id| {
                let of = |(i, w): &(Id, Vec<String>)| (*i == id).then_some(w.len());
                f.warnings.iter().find_map(of).unwrap_or(0)
            };
            sheet_list(ui, m, &mut f.sheets, 180.0, count, l);
            let shown: Vec<(String, &str)> = f
                .warnings
                .iter()
                .filter(|(id, _)| f.sheets.contains(id))
                .flat_map(|(id, w)| {
                    let n = m.sheets.get(id).map(|s| s.number.clone());
                    let n = n.unwrap_or_default();
                    w.iter().map(move |w| (n.clone(), w.as_str()))
                })
                .collect();
            if !shown.is_empty() {
                dialog::section(ui, &t("ui.sheet.check"));
                egui::ScrollArea::vertical()
                    .id_salt("sheet-export-warnings")
                    .max_height(130.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for (n, w) in &shown {
                            let text = RichText::new(format!("{n}: {w}")).color(tk.warn);
                            ui.add(egui::Label::new(text).wrap());
                        }
                    });
            }
            error_line(ui, &f.error);
            Footer {
                primary: t("ui.sheet.export_button"),
                ready: if f.sheets.is_empty() {
                    Err(t("ui.sheet.none_chosen"))
                } else {
                    Ok(())
                },
                note: Some(t("ui.sheet.export_note")),
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });
        match choice {
            Choice::Cancel => return,
            Choice::Stay => {
                self.sheets.dialogs.export = Some(f);
                return;
            }
            Choice::Primary => {}
        }
        let name = m.info.name.clone();
        let out = if f.kind == SheetFile::Pdf {
            rfd::FileDialog::new()
                .add_filter("PDF", &["pdf"])
                .set_file_name(format!("{}.pdf", drawn::file_name(&name)))
                .save_file()
        } else {
            rfd::FileDialog::new().pick_folder()
        };
        let Some(out) = out else {
            self.sheets.dialogs.export = Some(f);
            return;
        };
        let ids: Vec<Id> = f.sheets.iter().copied().collect();
        let fmt = self.sheet_fmt();
        match app_api::sheets::export(m, &ids, f.kind, self.sheets.color, &fmt, &out) {
            Ok(done) => {
                let n = done.files.len().to_string();
                let file = out.display().to_string();
                self.info(tra(l, "ui.sheet.exported", &[("n", &n), ("file", &file)]));
                if f.kind == SheetFile::Pdf {
                    let url = format!("file:///{}", file.replace('\\', "/"));
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                }
            }
            Err(e) => {
                f.error = e;
                self.sheets.dialogs.export = Some(f);
            }
        }
    }

    // ------------------------------------------------------------------------------- notes

    /// A new note for the sheet on screen, or the text of one.
    pub(crate) fn open_note_form(&mut self, sheet: Id, item: Option<Id>) {
        let found = self.sheet(sheet).and_then(|s| {
            let i = s.items.iter().find(|i| Some(i.id) == item)?;
            match &i.content {
                SheetContent::Note {
                    text,
                    width,
                    text_height,
                } => Some((text.clone(), *width, *text_height)),
                _ => None,
            }
        });
        let (text, width, height) = found.unwrap_or((String::new(), 120.0, 2.5));
        self.sheets.dialogs.note = Some(Note {
            sheet,
            item,
            text,
            width,
            height,
            error: String::new(),
        });
    }

    fn sheet_note_window(&mut self, ctx: &egui::Context) {
        let Some(mut f) = self.sheets.dialogs.note.take() else {
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let title = t("ui.sheet.note");
        let spec = Spec {
            id: "sheet-note-dialog",
            title: &title,
            subtitle: "",
            width: 480.0,
            modal: true,
        };
        let choice = dialog::show(ctx, &spec, |ui| {
            let hint = t("ui.sheet.note_hint");
            dialog::field(ui, &t("ui.note.content"), Some(&hint), |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut f.text)
                        .desired_rows(8)
                        .desired_width(f32::INFINITY),
                )
            });
            ui.horizontal_top(|ui| {
                for (key, v, range) in [
                    ("ui.sheet.width", &mut f.width, 5.0..=5000.0),
                    ("ui.note.text_height", &mut f.height, 1.0..=50.0),
                ] {
                    ui.vertical(|ui| {
                        ui.set_width(200.0);
                        dialog::field(ui, &t(key), None, |ui| {
                            ui.add_sized(
                                [120.0, crate::theme::space::FIELD],
                                egui::DragValue::new(v)
                                    .range(range)
                                    .speed(0.1)
                                    .suffix(" mm"),
                            )
                        });
                    });
                }
            });
            error_line(ui, &f.error);
            Footer {
                primary: t(if f.item.is_some() {
                    "ui.sheet.apply"
                } else {
                    "ui.sheet.place"
                }),
                ready: if f.text.trim().is_empty() {
                    Err(t("ui.sheet.needs_text"))
                } else {
                    Ok(())
                },
                note: None,
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });
        match choice {
            Choice::Cancel => return,
            Choice::Stay => {
                self.sheets.dialogs.note = Some(f);
                return;
            }
            Choice::Primary => {}
        }
        let ok = match f.item {
            Some(item) => {
                let patch = crate::app::sheets::ItemPatch {
                    text: Some(f.text.clone()),
                    width: Some(f.width),
                    text_height: Some(f.height),
                    ..Default::default()
                };
                self.edit_item(f.sheet, item, patch)
            }
            None => {
                self.start_placing(ContentInput {
                    note: Some(f.text.clone()),
                    width: Some(f.width),
                    text_height: Some(f.height),
                    ..Default::default()
                });
                self.sheets.placing.is_some()
            }
        };
        if !ok {
            f.error = self.refusal();
            self.sheets.dialogs.note = Some(f);
        }
    }

    // ----------------------------------------------------------------------------- details

    /// The elements with a detail drawing, to pick one.
    pub(crate) fn open_detail_picker(&mut self) {
        let l = self.locale;
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        let detail = app_api::deliverables::drawings::detail_drawing;
        let mut elements: Vec<(Id, String, String)> = m
            .elements
            .values()
            .filter(|e| detail(m, e, Some(20)).is_ok())
            .map(|e| {
                let about = match e.section() {
                    Some(s) => s.to_string(),
                    None => tr(l, panels::kind_key(e)),
                };
                (e.id, e.label(), about)
            })
            .collect();
        elements.sort_by(|a, b| a.1.cmp(&b.1));
        if elements.is_empty() {
            return self.error(tr(l, "ui.sheet.no_details"));
        }
        self.sheets.dialogs.detail = Some(Detail {
            query: String::new(),
            elements,
            picked: None,
        });
    }

    fn sheet_detail_window(&mut self, ctx: &egui::Context) {
        let Some(mut f) = self.sheets.dialogs.detail.take() else {
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let title = t("ui.sheet.detail");
        let subtitle = t("ui.sheet.detail_sub");
        let spec = Spec {
            id: "sheet-detail-dialog",
            title: &title,
            subtitle: &subtitle,
            width: 440.0,
            modal: true,
        };
        let mut now = false;
        let choice = dialog::show(ctx, &spec, |ui| {
            let weak = crate::theme::of(ui).text_weak;
            ui.scope(|ui| {
                crate::theme::framed(ui);
                ui.add(
                    egui::TextEdit::singleline(&mut f.query)
                        .hint_text(t("ui.tree.filter"))
                        .desired_width(f32::INFINITY),
                );
            });
            ui.add_space(6.0);
            let q = f.query.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .max_height(300.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (id, name, about) in &f.elements {
                        let text = format!("{name} {about}").to_lowercase();
                        if !text.contains(&q) {
                            continue;
                        }
                        let mut job = egui::text::LayoutJob::default();
                        let font = egui::FontId::proportional(crate::theme::text::BODY);
                        let ink = crate::theme::of(ui).text;
                        job.append(name, 0.0, egui::TextFormat::simple(font.clone(), ink));
                        job.append(about, 10.0, egui::TextFormat::simple(font, weak));
                        let r = ui.selectable_label(f.picked == Some(*id), job);
                        if r.clicked() {
                            f.picked = Some(*id);
                        }
                        now |= r.double_clicked();
                    }
                });
            Footer {
                primary: t("ui.sheet.place"),
                ready: f
                    .picked
                    .map(|_| ())
                    .ok_or_else(|| t("ui.sheet.detail_pick")),
                note: None,
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });
        match (choice, f.picked) {
            (Choice::Cancel, _) => {}
            (Choice::Primary, Some(id)) => self.start_placing(crate::app::sheets::detail_input(id)),
            (_, Some(id)) if now => self.start_placing(crate::app::sheets::detail_input(id)),
            _ => self.sheets.dialogs.detail = Some(f),
        }
    }

    // ----------------------------------------------------------------------------- numbers

    pub(crate) fn open_renumber(&mut self) {
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        let Some(first) = m.sheet_set().first().map(|s| s.number.clone()) else {
            return self.error(tr(self.locale, "ui.sheet.none"));
        };
        self.sheets.dialogs.renumber = Some((pattern(&first), 1, String::new()));
    }

    fn renumber_window(&mut self, ctx: &egui::Context) {
        let Some((mut pattern, mut start, mut error)) = self.sheets.dialogs.renumber.take() else {
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let title = t("ui.sheet.renumber");
        let spec = Spec {
            id: "sheet-renumber-dialog",
            title: &title,
            subtitle: "",
            width: 420.0,
            modal: true,
        };
        let choice = dialog::show(ctx, &spec, |ui| {
            dialog::field(
                ui,
                &t("ui.sheet.pattern"),
                Some(&t("ui.sheet.pattern_hint")),
                |ui| ui.text_edit_singleline(&mut pattern),
            );
            dialog::field(ui, &t("ui.sheet.start"), None, |ui| {
                ui.add_sized(
                    [90.0, crate::theme::space::FIELD],
                    egui::DragValue::new(&mut start).range(0..=99_999),
                )
            });
            error_line(ui, &error);
            let first = drawn::number(pattern.trim(), start);
            let note = first.as_ref().ok().map(|n| {
                let second = drawn::number(pattern.trim(), start + 1).unwrap_or_default();
                format!("{n}, {second}…")
            });
            Footer {
                primary: t("ui.sheet.apply"),
                ready: first.map(|_| ()),
                note,
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });
        let keep = match choice {
            Choice::Cancel => false,
            Choice::Stay => true,
            Choice::Primary => {
                let cmd = Command::RenumberSheets {
                    pattern: pattern.trim().into(),
                    start: Some(start),
                };
                let refused = !self.run(&t("ui.intent.sheet_renumber"), vec![cmd]);
                if refused {
                    error = self.refusal();
                }
                refused
            }
        };
        self.sheets.dialogs.renumber = keep.then_some((pattern, start, error));
    }
}

impl NewSheets {
    fn fields(&self, [designed_by, drawn_by, checked_by, approved_by]: [String; 4]) -> SheetFields {
        let custom = self.format == paper::CUSTOM;
        let some = |s: String| Some(s).filter(|s| !s.is_empty());
        SheetFields {
            title: some(self.title.trim().to_string()).filter(|_| !self.generate),
            format: (!custom).then(|| self.format.clone()),
            size: custom.then_some(self.size),
            orientation: (!custom).then_some(if self.portrait {
                Orientation::Portrait
            } else {
                Orientation::Landscape
            }),
            title_block: Some(self.block.clone()),
            designed_by: some(designed_by),
            drawn_by: some(drawn_by),
            checked_by: some(checked_by),
            approved_by: some(approved_by),
            ..Default::default()
        }
    }
}

// --------------------------------------------------------------------------------- widgets

/// "A1 · 594 × 841 mm" or "ARCH D · 24 × 36 in".
pub(crate) fn size_text([w, h]: [f64; 2], inches: bool) -> String {
    let (k, unit) = if inches { (INCH, "in") } else { (1.0, "mm") };
    let n = |v: f64| {
        let v = (v / k * 10.0).round() / 10.0;
        format!("{v}")
    };
    format!("{} × {} {unit}", n(w), n(h))
}

/// The paper formats, those of the project's environment first, then a custom one. Returns
/// whether it changed.
pub(crate) fn format_combo(
    ui: &mut Ui,
    id: &str,
    width: f32,
    value: &mut String,
    m: &app_api::core_bim::Model,
    inches: bool,
    l: Locale,
) -> bool {
    let before = value.clone();
    let name = match paper::format(value) {
        Some(f) => f.title.clone(),
        None => tr(l, "ui.sheet.custom"),
    };
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .height(340.0)
        .truncate()
        .selected_text(name)
        .show_ui(ui, |ui| {
            let mut series = "";
            for f in paper::formats_for(m) {
                if !series.is_empty() && series != f.series {
                    ui.separator();
                }
                series = &f.series;
                let text = format!("{} · {}", f.title, size_text(f.size, inches));
                ui.selectable_value(value, f.id.clone(), text);
            }
            ui.separator();
            let custom = tr(l, "ui.sheet.custom");
            ui.selectable_value(value, paper::CUSTOM.to_string(), custom);
        });
    *value != before
}

fn paper_fields(
    ui: &mut Ui,
    f: &mut NewSheets,
    m: &app_api::core_bim::Model,
    inches: bool,
    l: Locale,
) {
    let before = f.format.clone();
    dialog::field(ui, &tr(l, "ui.sheet.format"), None, |ui| {
        format_combo(ui, "new-sheet-format", 330.0, &mut f.format, m, inches, l);
    });
    if f.format != before {
        f.portrait = f.format == "A4";
    }
    if f.format == paper::CUSTOM {
        dialog::field(ui, &tr(l, "ui.sheet.size"), None, |ui| {
            size_fields(ui, &mut f.size, inches);
        });
    } else {
        dialog::field(ui, &tr(l, "ui.sheet.orientation"), None, |ui| {
            dialog::segmented(
                ui,
                &mut f.portrait,
                &[
                    (false, None, tr(l, "ui.sheet.landscape")),
                    (true, None, tr(l, "ui.sheet.portrait")),
                ],
            )
        });
    }
}

/// Width × height of a custom sheet.
fn size_fields(ui: &mut Ui, size: &mut [f64; 2], inches: bool) {
    let (k, unit) = if inches { (INCH, " in") } else { (1.0, " mm") };
    for (n, v) in size.iter_mut().enumerate() {
        if n == 1 {
            ui.label("×");
        }
        let mut shown = *v / k;
        let r = ui.add_sized(
            [110.0, crate::theme::space::FIELD],
            egui::DragValue::new(&mut shown)
                .range(paper::SIDES.start() / k..=paper::SIDES.end() / k)
                .max_decimals(2)
                .suffix(unit),
        );
        if r.changed() {
            *v = shown * k;
        }
    }
}

/// The title blocks a sheet can use: id and title.
pub(crate) fn block_names(m: &app_api::core_bim::Model, l: Locale) -> Vec<(String, String)> {
    paper::title_blocks(m)
        .into_iter()
        .map(|(b, _)| {
            let title = b.title.get(l.tag()).to_string();
            let title = if title.is_empty() {
                b.id.clone()
            } else {
                title
            };
            (b.id, title)
        })
        .collect()
}

pub(crate) fn block_combo(
    ui: &mut Ui,
    id: &str,
    width: f32,
    value: &mut String,
    blocks: &[(String, String)],
    l: Locale,
) -> bool {
    let before = value.clone();
    let none = tr(l, "ui.sheet.no_block");
    let name = match blocks.iter().find(|(id, _)| id == value) {
        Some((_, title)) => title.clone(),
        None if value.is_empty() => none.clone(),
        None => value.clone(),
    };
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .truncate()
        .selected_text(name)
        .show_ui(ui, |ui| {
            for (id, title) in blocks {
                ui.selectable_value(value, id.clone(), title);
            }
            ui.selectable_value(value, String::new(), none);
        });
    *value != before
}

/// The sheets of the set with a check box each, and a mark with what is wrong with them.
fn sheet_list(
    ui: &mut Ui,
    m: &app_api::core_bim::Model,
    on: &mut BTreeSet<Id>,
    height: f32,
    warnings: impl Fn(Id) -> usize,
    l: Locale,
) {
    let set = m.sheet_set();
    let tk = crate::theme::of(ui);
    if set.len() > 1 {
        let mut all = set.iter().all(|s| on.contains(&s.id));
        if ui.checkbox(&mut all, tr(l, "ui.sheet.all")).changed() {
            *on = if all {
                set.iter().map(|s| s.id).collect()
            } else {
                BTreeSet::new()
            };
        }
    }
    egui::ScrollArea::vertical()
        .id_salt("sheet-list")
        .max_height(height)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for s in set {
                ui.horizontal(|ui| {
                    let mut is = on.contains(&s.id);
                    if ui.checkbox(&mut is, &s.number).changed() {
                        if is {
                            on.insert(s.id);
                        } else {
                            on.remove(&s.id);
                        }
                    }
                    let title = RichText::new(&s.title).color(tk.text_weak);
                    ui.add(egui::Label::new(title).truncate());
                    let n = warnings(s.id);
                    if n > 0 {
                        ui.label(RichText::new(format!("⚠ {n}")).color(tk.warn));
                    }
                });
            }
        });
}

/// A line of a list: names on the left, buttons on the right.
fn row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(crate::theme::space::FIELD);
        add(ui);
    });
}

fn error_line(ui: &mut Ui, text: &str) {
    if !text.is_empty() {
        ui.add_space(6.0);
        let text = RichText::new(text).color(crate::theme::of(ui).error);
        ui.add(egui::Label::new(text).wrap());
    }
}

/// The i18n key of a table's name.
pub(crate) fn table_key(t: SheetTable) -> &'static str {
    match t {
        SheetTable::BendingSchedule => "sheet.table.bending_schedule",
        SheetTable::MaterialList => "sheet.table.material_list",
        SheetTable::SheetIndex => "sheet.table.sheet_index",
    }
}

/// The pattern a number follows: "EST-007" → "EST-{seq:3}".
fn pattern(number: &str) -> String {
    let head = number.trim_end_matches(|c: char| c.is_ascii_digit());
    match number.len() - head.len() {
        0 => format!("{head}{{seq}}"),
        n => format!("{head}{{seq:{n}}}"),
    }
}

/// The code after another: "0" → "1", "B" → "C", "R09" → "R10".
fn next_code(code: &str) -> String {
    let head = code.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &code[head.len()..];
    if let Ok(n) = digits.parse::<u32>() {
        return format!("{head}{:0w$}", n.saturating_add(1), w = digits.len());
    }
    match code.chars().next_back() {
        Some(c @ ('A'..='Y' | 'a'..='y')) => {
            let next = char::from(c as u8 + 1);
            format!("{}{next}", &code[..code.len() - 1])
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_codes_go_on() {
        assert_eq!(pattern("EST-007"), "EST-{seq:3}");
        assert_eq!(pattern("Capa"), "Capa{seq}");
        for (a, b) in [("0", "1"), ("B", "C"), ("R09", "R10"), ("Z", ""), ("", "")] {
            assert_eq!(next_code(a), b);
        }
    }

    #[test]
    fn sizes_are_in_the_projects_units() {
        assert_eq!(size_text([594.0, 841.0], false), "594 × 841 mm");
        assert_eq!(size_text([609.6, 914.4], true), "24 × 36 in");
    }
}
