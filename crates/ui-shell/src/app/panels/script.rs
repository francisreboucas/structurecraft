//! The Script panel (RFC 0009): a Python editor on the open project, Run (Ctrl+Enter), Open and
//! Save `.py`, and what the script printed with its traceback below. Each transaction it
//! makes shows in the History and undoes like any other.

use super::*;

/// What a new panel shows: an example to run as it is.
const EXAMPLE: &str = "import structurecraft as sc\n\n\
# the members and their sections\n\
for e in sc.elements():\n    print(e[\"name\"], e[\"category\"], e[\"section\"])\n";

/// The panel's editor and the last run.
pub(crate) struct ScriptState {
    pub source: String,
    /// The file it was opened from or saved to.
    pub path: Option<PathBuf>,
    pub output: String,
    pub error: Option<String>,
    /// Transactions the last run committed.
    pub commits: usize,
}

impl Default for ScriptState {
    fn default() -> Self {
        ScriptState {
            source: EXAMPLE.into(),
            path: None,
            output: String::new(),
            error: None,
            commits: 0,
        }
    }
}

impl StructureApp {
    pub(crate) fn script_panel(&mut self, ui: &mut Ui) {
        let l = self.locale;
        let t = crate::theme::of(ui);
        let has_session = self.session.is_some();
        let mut run = false;
        ui.horizontal(|ui| {
            run |= ui
                .add_enabled(has_session, egui::Button::new(tr(l, "ui.script.run")))
                .on_hover_text(tr(l, "ui.script.run_tip"))
                .clicked();
            if ui.button(tr(l, "ui.script.open")).clicked() {
                self.script_open();
            }
            if ui.button(tr(l, "ui.script.save")).clicked() {
                self.script_save();
            }
            if ui.button(tr(l, "ui.script.clear")).clicked() {
                self.script.output.clear();
                self.script.error = None;
            }
            if let Some(p) = &self.script.path {
                ui.weak(p.file_name().unwrap_or_default().to_string_lossy());
            }
        });
        ui.weak(tr(l, "ui.script.note"));
        let editor_h = (ui.available_height() * 0.6).max(80.0);
        egui::ScrollArea::vertical()
            .id_salt("script-editor")
            .max_height(editor_h)
            .show(ui, |ui| {
                let r = ui.add(
                    egui::TextEdit::multiline(&mut self.script.source)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(12)
                        .lock_focus(true),
                );
                // Ctrl+Enter runs while typing
                if r.has_focus()
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter))
                {
                    run = true;
                }
            });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("script-output")
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.script.output.is_empty() && self.script.error.is_none() {
                    ui.weak(tr(l, "ui.script.no_output"));
                }
                if !self.script.output.is_empty() {
                    ui.label(RichText::new(&self.script.output).monospace());
                }
                if let Some(e) = &self.script.error {
                    ui.label(RichText::new(e).monospace().color(t.error));
                }
            });
        if run && has_session {
            self.script_run();
        }
    }

    fn script_run(&mut self) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let _ = s.refresh();
        let name = self
            .script
            .path
            .as_ref()
            .map_or("<panel>".to_string(), |p| p.display().to_string());
        let r = app_api::scripting::run(s, &self.script.source, &name, vec![], &mut |_| {});
        self.script.output = r.output;
        self.script.commits = r.commits;
        let msg = tra(
            self.locale,
            "ui.script.done",
            &[("commits", &r.commits.to_string())],
        );
        match r.error {
            Some(e) => {
                let last = e.lines().last().unwrap_or_default().to_string();
                self.script.error = Some(e);
                self.error(format!("{msg} · {last}"));
            }
            None => {
                self.script.error = None;
                self.info(msg);
            }
        }
    }

    fn script_open(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Python", &["py"])
            .pick_file()
        else {
            return;
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                self.script.source = text;
                self.script.path = Some(path);
            }
            Err(e) => self.error(e.to_string()),
        }
    }

    fn script_save(&mut self) {
        let mut d = rfd::FileDialog::new().add_filter("Python", &["py"]);
        if let Some(p) = &self.script.path {
            if let Some(dir) = p.parent() {
                d = d.set_directory(dir);
            }
            if let Some(n) = p.file_name() {
                d = d.set_file_name(n.to_string_lossy());
            }
        } else {
            d = d.set_file_name("script.py");
        }
        let Some(path) = d.save_file() else { return };
        match std::fs::write(&path, &self.script.source) {
            Ok(()) => {
                self.info(tra(
                    self.locale,
                    "ui.status.saved",
                    &[("file", &path.display().to_string())],
                ));
                self.script.path = Some(path);
            }
            Err(e) => self.error(e.to_string()),
        }
    }
}
