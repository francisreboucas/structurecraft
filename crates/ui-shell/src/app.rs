//! The `structurecraft` app (egui/eframe).
//!
//! Golden rule: the UI only produces `app_api::Command`s and consumes the `Session`. Every change
//! goes through the same pipeline as the CLI and MCP (plan → validate → commit → journal), with
//! authorship `human:<user>` and origin `Gui`. Agent proposals show up as a "ghost" in the viewport
//! and only enter the model when the user clicks Apply.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use app_api::core_bim::{
    Author, Id, MaterialFamily, MemberKind, Model, Origin, SectionRef, Severity, TxKind, now_ms,
};
use app_api::i18n::{Formatter, Locale, Quantity, UnitSystem};
use app_api::{
    ApiError, CheckResult, CheckStatus, Command, ExecContext, Session, concrete_domain,
    steel_domain,
};
use egui::{Color32, Key, KeyboardShortcut, Modifiers, RichText, Ui};

use crate::viewport::{self, Camera, ColorMode, View, ViewOptions};
use app_api::session::ProposalInfo;

const EXAMPLE: &str = include_str!("../../../examples/mixed-frame.json");
/// Application icon (window, taskbar and welcome screen). The Windows executable embeds
/// `assets/icon/icon.ico` through `build.rs`.
pub const ICON_PNG: &[u8] = include_bytes!("../../../assets/icon/icon.png");

/// Window and taskbar icon.
pub fn app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(ICON_PNG).unwrap_or_default()
}
const RECENT_MAX: usize = 8;

// ------------------------------------------------------------------ state

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BottomTab {
    Checks,
    Analysis,
    Issues,
    History,
    Proposals,
}

struct Status {
    text: String,
    error: bool,
    at: Instant,
}

/// "Place member" form.
struct MemberForm {
    open: bool,
    kind: MemberKind,
    family: MaterialFamily,
    steel_grade: String,
    concrete_class: String,
    profile: String,
    b_cm: f64,
    h_cm: f64,
    start: [f64; 3],
    end: [f64; 3],
    base_level: Option<Id>,
    top_level: Option<Id>,
    level: Option<Id>,
    name: String,
}

impl Default for MemberForm {
    fn default() -> Self {
        Self {
            open: false,
            kind: MemberKind::Beam,
            family: MaterialFamily::Steel,
            steel_grade: "A572-50".into(),
            concrete_class: "C30".into(),
            profile: "W250x25.3".into(),
            b_cm: 20.0,
            h_cm: 50.0,
            start: [0.0, 0.0, 3.0],
            end: [6.0, 0.0, 3.0],
            base_level: None,
            top_level: None,
            level: None,
            name: String::new(),
        }
    }
}

#[derive(Default)]
struct LevelForm {
    open: bool,
    name: String,
    elevation: f64,
}

#[derive(Default)]
struct LoadForm {
    open: bool,
    element: Option<Id>,
    case: String,
    /// In user units.
    q: f64,
}

#[derive(Default)]
struct NewProjectForm {
    open: bool,
    name: String,
}

#[derive(Default)]
struct Palette {
    open: bool,
    query: String,
    focus: bool,
}

pub struct StructureApp {
    logo: Option<egui::TextureHandle>,
    session: Option<Session>,
    locale: Locale,
    units: UnitSystem,
    cam: Camera,
    view: ViewOptions,
    selected: Option<Id>,
    tab: BottomTab,
    /// Checks for all design codes, recomputed when the revision changes.
    checks: Vec<CheckResult>,
    utilization: HashMap<Id, f64>,
    checks_rev: Option<u64>,
    status: Option<Status>,
    member_form: MemberForm,
    level_form: LevelForm,
    load_form: LoadForm,
    new_form: NewProjectForm,
    palette: Palette,
    /// Proposal being previewed in the viewport.
    ghost: Option<String>,
    ghost_model: Option<(String, u64, Model)>,
    last_refresh: Instant,
    recent: Vec<PathBuf>,
    tree_filter: String,
    rename_buf: (Option<Id>, String),
    section_buf: (Option<Id>, f64, f64),
    load_buf: (String, f64),
    title: String,
    fit_pending: bool,
}

/// Command-line options: `structurecraft [project.stcad] [--lang pt-BR|en-US]`.
#[derive(Debug, Default, Clone)]
pub struct Args {
    pub file: Option<PathBuf>,
    pub lang: Option<Locale>,
}

impl Args {
    pub fn parse(args: impl Iterator<Item = String>) -> Self {
        let mut out = Args::default();
        let mut it = args.peekable();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--lang" => out.lang = it.next().as_deref().and_then(Locale::parse),
                s if s.starts_with("--lang=") => out.lang = Locale::parse(&s[7..]),
                s if !s.starts_with("--") => out.file = Some(PathBuf::from(s)),
                _ => {}
            }
        }
        out
    }
}

fn system_locale() -> Locale {
    for var in ["STCAD_LANG", "LANG", "LC_ALL"] {
        if let Some(l) = std::env::var(var)
            .ok()
            .as_deref()
            .and_then(|v| Locale::parse(v.split('.').next().unwrap_or(v)))
        {
            return l;
        }
    }
    Locale::EnUs
}

impl StructureApp {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Args) -> Self {
        let get = |k: &str| cc.storage.and_then(|s| s.get_string(k));
        let locale = args
            .lang
            .or_else(|| get("locale").as_deref().and_then(Locale::parse))
            .unwrap_or_else(system_locale);
        let units = get("units")
            .as_deref()
            .and_then(UnitSystem::parse)
            .unwrap_or(UnitSystem::SiKn);
        let recent = get("recent")
            .and_then(|s| serde_json::from_str::<Vec<PathBuf>>(&s).ok())
            .unwrap_or_default();
        let mut app = Self {
            logo: None,
            session: None,
            locale,
            units,
            cam: Camera::default(),
            view: ViewOptions::default(),
            selected: None,
            tab: BottomTab::Checks,
            checks: vec![],
            utilization: HashMap::new(),
            checks_rev: None,
            status: None,
            member_form: MemberForm::default(),
            level_form: LevelForm::default(),
            load_form: LoadForm::default(),
            new_form: NewProjectForm::default(),
            palette: Palette::default(),
            ghost: None,
            ghost_model: None,
            last_refresh: Instant::now(),
            recent,
            tree_filter: String::new(),
            rename_buf: (None, String::new()),
            section_buf: (None, 0.0, 0.0),
            load_buf: ("G".into(), 0.0),
            title: String::new(),
            fit_pending: false,
        };
        if let Some(f) = args.file {
            app.open_path(&f);
        }
        app
    }

    // -------------------------------------------------------------- utilities

    fn fmt(&self) -> Formatter {
        Formatter::new(self.locale, self.units)
    }

    /// SI → user unit factor and label.
    fn unit(&self, q: Quantity) -> (&'static str, f64) {
        let (label, k, _) = self.units.unit(q);
        (label, k)
    }

    fn info(&mut self, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            error: false,
            at: Instant::now(),
        });
    }

    fn error(&mut self, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            error: true,
            at: Instant::now(),
        });
    }

    fn api_error(&mut self, e: &ApiError) {
        let msg = match e {
            ApiError::DiskConflict => tr(self.locale, "ui.err.disk_conflict"),
            other => other.to_string(),
        };
        self.error(msg);
    }

    fn ctx(&self, intent: &str) -> ExecContext {
        ExecContext::local_human(Origin::Gui, intent)
    }

    /// Executes commands as a human via the GUI. Reloads first to pick up changes from
    /// CLI/MCP and reduce file conflicts.
    fn run(&mut self, intent: &str, cmds: Vec<Command>) -> bool {
        let Some(s) = self.session.as_mut() else {
            return false;
        };
        let _ = s.refresh();
        let ctx = ExecContext::local_human(Origin::Gui, intent);
        match s.execute(&cmds, &ctx) {
            Ok(out) => {
                let mut msg = tra(
                    self.locale,
                    "ui.status.committed",
                    &[("rev", &out.revision.to_string()), ("intent", intent)],
                );
                if !out.warnings.is_empty() {
                    msg += &format!(" · ⚠ {}", out.warnings.len());
                }
                self.info(msg);
                true
            }
            Err(e) => {
                self.api_error(&e);
                false
            }
        }
    }

    fn remember(&mut self, p: &Path) {
        let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        self.recent.retain(|r| r != &p);
        self.recent.insert(0, p);
        self.recent.truncate(RECENT_MAX);
    }

    fn set_session(&mut self, s: Session) {
        self.session = Some(s);
        self.selected = None;
        self.checks_rev = None;
        self.ghost = None;
        self.ghost_model = None;
        self.fit_pending = true;
    }

    fn open_path(&mut self, p: &Path) {
        match Session::open(p) {
            Ok(s) => {
                self.set_session(s);
                self.remember(p);
                self.info(tra(
                    self.locale,
                    "ui.status.opened",
                    &[("file", &p.display().to_string())],
                ));
            }
            Err(e) => self.api_error(&e),
        }
    }

    fn file_dialog(&self) -> rfd::FileDialog {
        rfd::FileDialog::new().add_filter(
            tr(self.locale, "ui.file.filter"),
            &[app_api::core_bim::FILE_EXTENSION],
        )
    }

    fn action_open(&mut self) {
        if let Some(p) = self.file_dialog().pick_file() {
            self.open_path(&p);
        }
    }

    fn action_new(&mut self, name: &str) {
        let Some(p) = self
            .file_dialog()
            .set_file_name(format!("{name}.stcad"))
            .save_file()
        else {
            return;
        };
        let p = app_api::project_path(&p);
        if p.exists() {
            // the system dialog already confirmed the overwrite
            let _ = std::fs::remove_file(&p);
        }
        match Session::create(&p, name, self.locale.tag()) {
            Ok(s) => {
                self.set_session(s);
                self.remember(&p);
                self.info(tra(
                    self.locale,
                    "ui.status.created",
                    &[("file", &p.display().to_string())],
                ));
            }
            Err(e) => self.api_error(&e),
        }
    }

    fn action_save_as(&mut self) {
        let name = self
            .session
            .as_ref()
            .map(|s| s.model().info.name.clone())
            .unwrap_or_default();
        let Some(p) = self
            .file_dialog()
            .set_file_name(format!("{name}.stcad"))
            .save_file()
        else {
            return;
        };
        let Some(s) = self.session.as_mut() else {
            return;
        };
        match s.save_as(&p, true) {
            Ok(p) => {
                self.remember(&p);
                self.info(tra(
                    self.locale,
                    "ui.status.saved",
                    &[("file", &p.display().to_string())],
                ));
            }
            Err(e) => self.api_error(&e),
        }
    }

    fn action_example(&mut self) {
        let cmds: Vec<Command> = match serde_json::from_str(EXAMPLE) {
            Ok(c) => c,
            Err(e) => return self.error(e.to_string()),
        };
        let name = tr(self.locale, "ui.example.name");
        self.set_session(Session::new(&name, self.locale.tag()));
        let intent = tr(self.locale, "ui.example.intent");
        self.run(&intent, cmds);
        self.info(tr(self.locale, "ui.status.example"));
    }

    fn action_undo(&mut self) {
        let ctx = self.ctx("undo");
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let _ = s.refresh();
        match s.undo(&ctx) {
            Ok(m) => self.info(format!("↶ {m}")),
            Err(e) => self.api_error(&e),
        }
    }

    fn action_redo(&mut self) {
        let ctx = self.ctx("redo");
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let _ = s.refresh();
        match s.redo(&ctx) {
            Ok(m) => self.info(format!("↷ {m}")),
            Err(e) => self.api_error(&e),
        }
    }

    fn action_delete(&mut self) {
        let Some(id) = self.selected else { return };
        let label = self
            .session
            .as_ref()
            .and_then(|s| s.model().elements.get(&id).map(|e| e.label()))
            .unwrap_or_default();
        let intent = tra(self.locale, "ui.intent.delete", &[("element", &label)]);
        if self.run(
            &intent,
            vec![Command::DeleteElement {
                element: id.to_string(),
            }],
        ) {
            self.selected = None;
        }
    }

    fn fit(&mut self) {
        if let Some((min, max)) = self
            .session
            .as_ref()
            .and_then(|s| viewport::bounds(s.model()))
        {
            self.cam.fit(min, max);
        }
    }

    fn open_member_form(&mut self, kind: MemberKind) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let mut levels: Vec<_> = m.levels.values().collect();
        levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let f = &mut self.member_form;
        f.kind = kind;
        f.base_level = levels.first().map(|l| l.id);
        f.top_level = levels.get(1).or(levels.first()).map(|l| l.id);
        f.level = if kind == MemberKind::Column {
            f.base_level
        } else {
            f.top_level
        };
        if kind == MemberKind::Beam
            && let Some(top) = levels.get(1).or(levels.first())
        {
            f.start[2] = top.elevation;
            f.end[2] = top.elevation;
        }
        f.name = next_mark(m, kind);
        f.open = true;
    }

    fn open_load_form(&mut self) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let beam = self
            .selected
            .filter(|id| m.elements.get(id).and_then(|e| e.member_kind()) == Some(MemberKind::Beam))
            .or_else(|| {
                m.elements
                    .values()
                    .find(|e| e.member_kind() == Some(MemberKind::Beam))
                    .map(|e| e.id)
            });
        self.load_form.element = beam;
        if self.load_form.case.is_empty() {
            self.load_form.case = "Q".into();
        }
        self.load_form.open = true;
    }

    fn open_level_form(&mut self) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let top = m
            .levels
            .values()
            .map(|l| l.elevation)
            .fold(f64::NEG_INFINITY, f64::max);
        self.level_form.elevation = if top.is_finite() { top + 3.0 } else { 0.0 };
        self.level_form.name = if m.levels.is_empty() {
            tr(self.locale, "ui.level.ground")
        } else {
            format!("{} {}", tr(self.locale, "ui.level.floor"), m.levels.len())
        };
        self.level_form.open = true;
    }

    /// Recomputes checks and the utilization map when the model changes.
    fn sync_checks(&mut self) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let rev = s.model().revision;
        if self.checks_rev == Some(rev) {
            return;
        }
        self.checks.clear();
        for code in s.codes().ids() {
            if let Ok(mut c) = s.check(code) {
                self.checks.append(&mut c);
            }
        }
        self.utilization.clear();
        for c in &self.checks {
            if c.status != CheckStatus::NotApplicable {
                let u = self.utilization.entry(c.element).or_insert(0.0);
                *u = u.max(c.utilization);
            }
        }
        self.checks_rev = Some(rev);
    }

    /// Model with the previewed proposal applied (cached by token + revision).
    fn sync_ghost(&mut self) {
        let Some(s) = &self.session else {
            self.ghost_model = None;
            return;
        };
        let Some(token) = self.ghost.clone() else {
            self.ghost_model = None;
            return;
        };
        let rev = s.model().revision;
        if self
            .ghost_model
            .as_ref()
            .is_some_and(|(t, r, _)| *t == token && *r == rev)
        {
            return;
        }
        self.ghost_model = s.proposal(&token).and_then(|p| {
            let mut m = s.model().clone();
            m.apply_all(&p.ops).ok().map(|_| (token.clone(), rev, m))
        });
        if self.ghost_model.is_none() {
            self.ghost = None;
        }
    }

    fn refresh_from_disk(&mut self) {
        if self.last_refresh.elapsed() < Duration::from_millis(1000) {
            return;
        }
        self.last_refresh = Instant::now();
        let Some(s) = self.session.as_mut() else {
            return;
        };
        match s.refresh() {
            Ok(true) => {
                let rev = s.model().revision;
                self.info(tra(
                    self.locale,
                    "ui.status.reloaded",
                    &[("rev", &rev.to_string())],
                ));
            }
            Ok(false) => {}
            Err(e) => self.api_error(&e),
        }
    }

    // -------------------------------------------------------------- shortcuts

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.memory(|m| m.focused().is_some());
        let press = |m: Modifiers, k: Key| {
            ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)))
        };
        if press(Modifiers::COMMAND, Key::K) || (!typing && press(Modifiers::NONE, Key::F2)) {
            self.palette.open = !self.palette.open;
            self.palette.query.clear();
            self.palette.focus = true;
        }
        if press(Modifiers::COMMAND, Key::O) {
            self.action_open();
        }
        if press(Modifiers::COMMAND, Key::N) {
            self.new_form.open = true;
        }
        if self.session.is_none() {
            return;
        }
        if press(Modifiers::COMMAND | Modifiers::SHIFT, Key::S) {
            self.action_save_as();
        }
        if typing {
            return;
        }
        if press(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || press(Modifiers::COMMAND, Key::Y)
        {
            self.action_redo();
        } else if press(Modifiers::COMMAND, Key::Z) {
            self.action_undo();
        }
        if press(Modifiers::NONE, Key::Delete) {
            self.action_delete();
        }
        if press(Modifiers::NONE, Key::Escape) {
            self.selected = None;
            self.ghost = None;
        }
        if press(Modifiers::NONE, Key::F) {
            self.fit();
        }
    }

    // -------------------------------------------------------------- menus

    fn menu_bar(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(tr(self.locale, "ui.menu.file"), |ui| {
                if ui.button(tr(self.locale, "ui.action.new")).clicked() {
                    self.new_form.open = true;
                    ui.close();
                }
                if ui.button(tr(self.locale, "ui.action.open")).clicked() {
                    ui.close();
                    self.action_open();
                }
                ui.menu_button(tr(self.locale, "ui.menu.recent"), |ui| {
                    if self.recent.is_empty() {
                        ui.weak(tr(self.locale, "ui.recent.none"));
                    }
                    for p in self.recent.clone() {
                        if ui.button(p.display().to_string()).clicked() {
                            ui.close();
                            self.open_path(&p);
                        }
                    }
                });
                if ui.button(tr(self.locale, "ui.action.example")).clicked() {
                    ui.close();
                    self.action_example();
                }
                ui.separator();
                let has = self.session.is_some();
                if ui
                    .add_enabled(has, egui::Button::new(tr(self.locale, "ui.action.save_as")))
                    .clicked()
                {
                    ui.close();
                    self.action_save_as();
                }
                if ui
                    .add_enabled(has, egui::Button::new(tr(self.locale, "ui.action.close")))
                    .clicked()
                {
                    ui.close();
                    self.session = None;
                }
                ui.separator();
                if ui.button(tr(self.locale, "ui.action.quit")).clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            let has = self.session.is_some();
            ui.add_enabled_ui(has, |ui| {
                ui.menu_button(tr(self.locale, "ui.menu.edit"), |ui| {
                    if ui
                        .button(format!("{}  Ctrl+Z", tr(self.locale, "ui.action.undo")))
                        .clicked()
                    {
                        ui.close();
                        self.action_undo();
                    }
                    if ui
                        .button(format!("{}  Ctrl+Y", tr(self.locale, "ui.action.redo")))
                        .clicked()
                    {
                        ui.close();
                        self.action_redo();
                    }
                    ui.separator();
                    if ui
                        .add_enabled(
                            self.selected.is_some(),
                            egui::Button::new(format!(
                                "{}  Del",
                                tr(self.locale, "ui.action.delete")
                            )),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.action_delete();
                    }
                    if ui
                        .button(format!("{}  Ctrl+K", tr(self.locale, "ui.action.palette")))
                        .clicked()
                    {
                        ui.close();
                        self.palette.open = true;
                        self.palette.focus = true;
                    }
                });
                ui.menu_button(tr(self.locale, "ui.menu.model"), |ui| {
                    if ui.button(tr(self.locale, "ui.action.level")).clicked() {
                        ui.close();
                        self.open_level_form();
                    }
                    if ui.button(tr(self.locale, "ui.action.beam")).clicked() {
                        ui.close();
                        self.open_member_form(MemberKind::Beam);
                    }
                    if ui.button(tr(self.locale, "ui.action.column")).clicked() {
                        ui.close();
                        self.open_member_form(MemberKind::Column);
                    }
                    if ui.button(tr(self.locale, "ui.action.brace")).clicked() {
                        ui.close();
                        self.open_member_form(MemberKind::Brace);
                    }
                    ui.separator();
                    if ui.button(tr(self.locale, "ui.action.load")).clicked() {
                        ui.close();
                        self.open_load_form();
                    }
                });
                ui.menu_button(tr(self.locale, "ui.menu.analysis"), |ui| {
                    if ui.button(tr(self.locale, "ui.action.analyze")).clicked() {
                        ui.close();
                        self.tab = BottomTab::Analysis;
                    }
                    if ui.button(tr(self.locale, "ui.action.check")).clicked() {
                        ui.close();
                        self.tab = BottomTab::Checks;
                        self.view.color = ColorMode::Utilization;
                    }
                    if ui.button(tr(self.locale, "ui.action.validate")).clicked() {
                        ui.close();
                        self.tab = BottomTab::Issues;
                    }
                });
            });
            ui.menu_button(tr(self.locale, "ui.menu.view"), |ui| {
                for (v, k) in [
                    (View::Iso, "ui.view.iso"),
                    (View::Front, "ui.view.front"),
                    (View::Side, "ui.view.side"),
                    (View::Top, "ui.view.top"),
                ] {
                    if ui.button(tr(self.locale, k)).clicked() {
                        self.cam.set_view(v);
                        ui.close();
                    }
                }
                if ui
                    .button(format!("{}  F", tr(self.locale, "ui.view.fit")))
                    .clicked()
                {
                    self.fit();
                    ui.close();
                }
                ui.separator();
                ui.checkbox(&mut self.view.show_grid, tr(self.locale, "ui.view.grid"));
                ui.checkbox(&mut self.view.show_loads, tr(self.locale, "ui.view.loads"));
                ui.checkbox(
                    &mut self.view.show_labels,
                    tr(self.locale, "ui.view.labels"),
                );
                ui.separator();
                ui.radio_value(
                    &mut self.view.color,
                    ColorMode::Material,
                    tr(self.locale, "ui.view.color_material"),
                );
                ui.radio_value(
                    &mut self.view.color,
                    ColorMode::Utilization,
                    tr(self.locale, "ui.view.color_ratio"),
                );
            });
            ui.menu_button(tr(self.locale, "ui.menu.settings"), |ui| {
                ui.label(RichText::new(tr(self.locale, "ui.settings.language")).strong());
                ui.radio_value(&mut self.locale, Locale::PtBr, "Português (Brasil)");
                ui.radio_value(&mut self.locale, Locale::EnUs, "English (US)");
                ui.separator();
                ui.label(RichText::new(tr(self.locale, "ui.settings.units")).strong());
                ui.radio_value(&mut self.units, UnitSystem::SiKn, "SI (m, kN, MPa)");
                ui.radio_value(&mut self.units, UnitSystem::MksTf, "MKS (m, tf, kgf/cm²)");
                ui.radio_value(
                    &mut self.units,
                    UnitSystem::Imperial,
                    "Imperial (ft, kip, ksi)",
                );
            });
            ui.menu_button(tr(self.locale, "ui.menu.help"), |ui| {
                ui.label(tr(self.locale, "ui.help.navigation"));
                ui.separator();
                ui.label(tr(self.locale, "ui.help.agents"));
                ui.monospace(
                    "claude mcp add structurecraft -- stcad mcp <project.stcad> --mode propose",
                );
                ui.separator();
                ui.hyperlink_to(
                    tr(self.locale, "ui.help.repo"),
                    "https://github.com/francisreboucas/structurecraft",
                );
                ui.weak(format!(
                    "StructureCraft {} · GPL-3.0-or-later",
                    env!("CARGO_PKG_VERSION")
                ));
            });
        });
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let b =
                |ui: &mut Ui, icon: &str, tip: String| ui.button(icon).on_hover_text(tip).clicked();
            if b(ui, "🗋", tr(self.locale, "ui.action.new")) {
                self.new_form.open = true;
            }
            if b(ui, "🗁", tr(self.locale, "ui.action.open")) {
                self.action_open();
            }
            if self.session.is_none() {
                return;
            }
            if b(ui, "💾", tr(self.locale, "ui.action.save_as")) {
                self.action_save_as();
            }
            ui.separator();
            if b(ui, "↶", tr(self.locale, "ui.action.undo")) {
                self.action_undo();
            }
            if b(ui, "↷", tr(self.locale, "ui.action.redo")) {
                self.action_redo();
            }
            ui.separator();
            if ui.button(tr(self.locale, "ui.tool.level")).clicked() {
                self.open_level_form();
            }
            if ui.button(tr(self.locale, "ui.tool.beam")).clicked() {
                self.open_member_form(MemberKind::Beam);
            }
            if ui.button(tr(self.locale, "ui.tool.column")).clicked() {
                self.open_member_form(MemberKind::Column);
            }
            if ui.button(tr(self.locale, "ui.tool.load")).clicked() {
                self.open_load_form();
            }
            ui.separator();
            for (v, k, icon) in [
                (View::Iso, "ui.view.iso", "◈"),
                (View::Front, "ui.view.front", "▣"),
                (View::Side, "ui.view.side", "◧"),
                (View::Top, "ui.view.top", "⊞"),
            ] {
                if b(ui, icon, tr(self.locale, k)) {
                    self.cam.set_view(v);
                }
            }
            if b(ui, "⛶", tr(self.locale, "ui.view.fit")) {
                self.fit();
            }
            ui.separator();
            ui.selectable_value(
                &mut self.view.color,
                ColorMode::Material,
                tr(self.locale, "ui.view.color_material"),
            );
            ui.selectable_value(
                &mut self.view.color,
                ColorMode::Utilization,
                tr(self.locale, "ui.view.color_ratio"),
            );
            ui.separator();
            if ui
                .button(format!("🔍 {}", tr(self.locale, "ui.action.palette")))
                .on_hover_text("Ctrl+K")
                .clicked()
            {
                self.palette.open = true;
                self.palette.focus = true;
            }
        });
    }

    // -------------------------------------------------------------- panels

    fn tree(&mut self, ui: &mut Ui) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        ui.horizontal(|ui| {
            ui.heading(&m.info.name);
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.tree_filter)
                .hint_text(tr(self.locale, "ui.tree.filter")),
        );
        ui.separator();
        let filter = self.tree_filter.to_lowercase();
        let mut levels: Vec<_> = m.levels.values().collect();
        levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let mut groups: Vec<(String, Option<Id>)> = levels
            .iter()
            .map(|l| {
                (
                    format!(
                        "{} ({})",
                        l.name,
                        self.fmt().quantity(Quantity::Length, l.elevation)
                    ),
                    Some(l.id),
                )
            })
            .collect();
        groups.push((tr(self.locale, "ui.tree.no_level"), None));
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (title, lid) in groups {
                    let mut items: Vec<_> = m
                        .elements
                        .values()
                        .filter(|e| e.level == lid)
                        .filter(|e| {
                            filter.is_empty()
                                || e.label().to_lowercase().contains(&filter)
                                || e.section()
                                    .is_some_and(|s| s.to_string().to_lowercase().contains(&filter))
                        })
                        .collect();
                    if items.is_empty() && lid.is_none() {
                        continue;
                    }
                    items.sort_by_key(|e| e.label());
                    egui::CollapsingHeader::new(format!("{title}  ·  {}", items.len()))
                        .id_salt(("lvl", lid))
                        .default_open(true)
                        .show(ui, |ui| {
                            for e in items {
                                let icon = match e.member_kind() {
                                    Some(MemberKind::Column) => "▮",
                                    Some(MemberKind::Beam) => "━",
                                    Some(MemberKind::Brace) => "╱",
                                    None => "◇",
                                };
                                ui.horizontal(|ui| {
                                    let dot = match self.utilization.get(&e.id) {
                                        Some(u) => viewport::utilization_color(*u),
                                        None => Color32::from_gray(90),
                                    };
                                    ui.label(RichText::new("●").color(dot));
                                    let text = format!(
                                        "{icon} {}   {}",
                                        e.label(),
                                        e.section().map(|s| s.to_string()).unwrap_or_default()
                                    );
                                    if ui
                                        .selectable_label(self.selected == Some(e.id), text)
                                        .clicked()
                                    {
                                        clicked = Some(e.id);
                                    }
                                });
                            }
                        });
                }
            });
        if let Some(id) = clicked {
            self.selected = Some(id);
        }
    }

    fn properties(&mut self, ui: &mut Ui) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let f = self.fmt();
        let Some(e) = self.selected.and_then(|id| m.elements.get(&id)).cloned() else {
            // project summary
            let sum = s.summary();
            ui.heading(tr(self.locale, "ui.props.project"));
            egui::Grid::new("proj")
                .num_columns(2)
                .striped(true)
                .show(ui, |ui| {
                    ui.label(tr(self.locale, "ui.props.name"));
                    ui.label(&sum.name);
                    ui.end_row();
                    ui.label(tr(self.locale, "ui.props.file"));
                    ui.label(
                        s.path()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| tr(self.locale, "ui.status.unsaved")),
                    );
                    ui.end_row();
                    ui.label(tr(self.locale, "ui.props.revision"));
                    ui.label(sum.revision.to_string());
                    ui.end_row();
                    for (k, n) in &sum.element_counts {
                        ui.label(tr(
                            self.locale,
                            &format!("ui.kind.{}", k.split(':').next().unwrap_or(k)),
                        ));
                        ui.label(n.to_string());
                        ui.end_row();
                    }
                    ui.label(tr(self.locale, "ui.props.load_cases"));
                    ui.label(sum.load_cases.join(", "));
                    ui.end_row();
                    ui.label(tr(self.locale, "ui.props.codes"));
                    ui.label(sum.design_codes.join(", "));
                    ui.end_row();
                });
            ui.add_space(8.0);
            ui.weak(tr(self.locale, "ui.props.hint"));
            return;
        };
        let id = e.id;
        ui.heading(e.label());
        let kind_key = match e.member_kind() {
            Some(MemberKind::Beam) => "ui.kind.beam",
            Some(MemberKind::Column) => "ui.kind.column",
            Some(MemberKind::Brace) => "ui.kind.brace",
            None => "ui.kind.other",
        };
        ui.weak(format!("{} · {}", tr(self.locale, kind_key), e.id));
        ui.separator();

        let mut cmds: Vec<(String, Command)> = vec![];
        if self.rename_buf.0 != Some(id) {
            self.rename_buf = (Some(id), e.name.clone().unwrap_or_default());
        }
        let section = e.section().cloned();
        if self.section_buf.0 != Some(id) {
            let (b, h) = match &section {
                Some(SectionRef::Rectangular { b, h }) => (b * 100.0, h * 100.0),
                _ => (20.0, 50.0),
            };
            self.section_buf = (Some(id), b, h);
        }
        egui::Grid::new("props")
            .num_columns(2)
            .striped(true)
            .show(ui, |ui| {
                ui.label(tr(self.locale, "ui.props.mark"));
                let r = ui.text_edit_singleline(&mut self.rename_buf.1);
                if (r.lost_focus() || ui.input(|i| i.key_pressed(Key::Enter)) && r.has_focus())
                    && self.rename_buf.1.trim() != e.name.clone().unwrap_or_default()
                    && !self.rename_buf.1.trim().is_empty()
                {
                    let n = self.rename_buf.1.trim().to_string();
                    cmds.push((
                        tra(
                            self.locale,
                            "ui.intent.rename",
                            &[("element", &e.label()), ("name", &n)],
                        ),
                        Command::Rename {
                            element: id.to_string(),
                            name: n,
                        },
                    ));
                }
                ui.end_row();

                ui.label(tr(self.locale, "ui.props.material"));
                ui.label(&e.material.grade);
                ui.end_row();

                ui.label(tr(self.locale, "ui.props.section"));
                match (&section, e.material.family) {
                    (Some(SectionRef::Catalog { designation }), _) => {
                        let mut chosen = designation.clone();
                        egui::ComboBox::from_id_salt("sec")
                            .selected_text(&chosen)
                            .show_ui(ui, |ui| {
                                for d in steel_domain::catalog::designations() {
                                    ui.selectable_value(&mut chosen, d.to_string(), d);
                                }
                            });
                        if &chosen != designation {
                            cmds.push((
                                tra(
                                    self.locale,
                                    "ui.intent.section",
                                    &[("element", &e.label()), ("section", &chosen)],
                                ),
                                Command::SetSection {
                                    element: id.to_string(),
                                    section: SectionRef::Catalog {
                                        designation: chosen,
                                    },
                                },
                            ));
                        }
                    }
                    (Some(SectionRef::Rectangular { .. }), _) => {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut self.section_buf.1)
                                    .range(5.0..=300.0)
                                    .speed(1.0)
                                    .suffix(" cm"),
                            );
                            ui.label("×");
                            ui.add(
                                egui::DragValue::new(&mut self.section_buf.2)
                                    .range(5.0..=300.0)
                                    .speed(1.0)
                                    .suffix(" cm"),
                            );
                            if ui.button(tr(self.locale, "ui.apply")).clicked() {
                                let (b, h) =
                                    (self.section_buf.1 / 100.0, self.section_buf.2 / 100.0);
                                let sec = SectionRef::Rectangular { b, h };
                                cmds.push((
                                    tra(
                                        self.locale,
                                        "ui.intent.section",
                                        &[("element", &e.label()), ("section", &sec.to_string())],
                                    ),
                                    Command::SetSection {
                                        element: id.to_string(),
                                        section: sec,
                                    },
                                ));
                            }
                        });
                    }
                    (None, _) => {
                        ui.label("—");
                    }
                }
                ui.end_row();

                ui.label(tr(self.locale, "ui.props.level"));
                ui.label(
                    e.level
                        .and_then(|l| m.levels.get(&l))
                        .map(|l| l.name.clone())
                        .unwrap_or_else(|| "—".into()),
                );
                ui.end_row();

                if let Some(a) = e.axis() {
                    ui.label(tr(self.locale, "ui.props.length"));
                    ui.label(f.quantity(Quantity::Length, a.length()));
                    ui.end_row();
                    let p = |v: &app_api::core_bim::Point3| {
                        format!(
                            "({}; {}; {})",
                            f.quantity(Quantity::Length, v.x),
                            f.quantity(Quantity::Length, v.y),
                            f.quantity(Quantity::Length, v.z)
                        )
                    };
                    ui.label(tr(self.locale, "ui.props.start"));
                    ui.label(p(&a.start));
                    ui.end_row();
                    ui.label(tr(self.locale, "ui.props.end"));
                    ui.label(p(&a.end));
                    ui.end_row();
                }
            });

        // reinforcement (concrete)
        if let Some(r) = concrete_domain::reinforcement::get(&e) {
            ui.separator();
            ui.label(RichText::new(tr(self.locale, "ui.props.reinforcement")).strong());
            let bars = |b: &concrete_domain::reinforcement::BarSet| {
                format!("{} ϕ{:.0}", b.count, b.diameter * 1000.0)
            };
            ui.label(format!(
                "{}: {}",
                tr(self.locale, "ui.props.bottom"),
                bars(&r.bottom)
            ));
            if let Some(t) = &r.top {
                ui.label(format!("{}: {}", tr(self.locale, "ui.props.top"), bars(t)));
            }
            ui.label(format!(
                "{}: ϕ{:.1} c/{:.0} cm · {} {:.1} cm",
                tr(self.locale, "ui.props.stirrups"),
                r.stirrup_diameter * 1000.0,
                r.stirrup_spacing * 100.0,
                tr(self.locale, "ui.props.cover"),
                r.cover * 100.0
            ));
        }

        // loads
        ui.separator();
        ui.label(RichText::new(tr(self.locale, "ui.props.loads")).strong());
        let loads: Vec<_> = m
            .member_loads
            .values()
            .filter(|l| l.element == id)
            .collect();
        if loads.is_empty() {
            ui.weak(tr(self.locale, "ui.props.no_loads"));
        }
        for l in loads {
            ui.label(format!(
                "{}: {}",
                l.case,
                f.quantity(Quantity::LinearLoad, l.q)
            ));
        }
        if e.member_kind() == Some(MemberKind::Beam) {
            let (ul, k) = self.unit(Quantity::LinearLoad);
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("lcase")
                    .width(48.0)
                    .selected_text(&self.load_buf.0)
                    .show_ui(ui, |ui| {
                        for c in m.load_cases.keys() {
                            ui.selectable_value(&mut self.load_buf.0, c.clone(), c);
                        }
                    });
                ui.add(
                    egui::DragValue::new(&mut self.load_buf.1)
                        .speed(0.1)
                        .suffix(format!(" {ul}")),
                );
                if ui.button(tr(self.locale, "ui.add")).clicked() && self.load_buf.1 != 0.0 {
                    let q = self.load_buf.1 / k;
                    cmds.push((
                        tra(self.locale, "ui.intent.load", &[("element", &e.label())]),
                        Command::AddMemberLoad {
                            element: id.to_string(),
                            case: self.load_buf.0.clone(),
                            q,
                        },
                    ));
                }
            });
        }

        // element checks
        let mine: Vec<_> = self
            .checks
            .iter()
            .filter(|c| c.element == id)
            .cloned()
            .collect();
        if !mine.is_empty() {
            ui.separator();
            ui.label(RichText::new(tr(self.locale, "ui.props.checks")).strong());
            for c in &mine {
                ui.horizontal(|ui| {
                    ratio_bar(ui, c.utilization, 70.0);
                    ui.label(tr(self.locale, &c.check));
                })
                .response
                .on_hover_text(format!(
                    "{} / {} · {} · {}",
                    f.quantity(c.quantity, c.demand),
                    f.quantity(c.quantity, c.capacity),
                    c.clause,
                    c.combination
                ));
            }
        }

        ui.separator();
        let del = ui.add(egui::Button::new(
            RichText::new(tr(self.locale, "ui.action.delete"))
                .color(Color32::from_rgb(230, 90, 90)),
        ));
        if del.clicked() {
            self.action_delete();
        }

        for (intent, c) in cmds {
            self.run(&intent, vec![c]);
        }
    }

    fn bottom(&mut self, ui: &mut Ui) {
        let n_props = self
            .session
            .as_ref()
            .map(|s| s.proposals().len())
            .unwrap_or(0);
        let n_issues = self
            .session
            .as_ref()
            .map(|s| s.validate().len())
            .unwrap_or(0);
        ui.horizontal(|ui| {
            ui.selectable_value(
                &mut self.tab,
                BottomTab::Checks,
                tr(self.locale, "ui.tab.checks"),
            );
            ui.selectable_value(
                &mut self.tab,
                BottomTab::Analysis,
                tr(self.locale, "ui.tab.analysis"),
            );
            let issues = format!("{} ({n_issues})", tr(self.locale, "ui.tab.issues"));
            ui.selectable_value(&mut self.tab, BottomTab::Issues, issues);
            ui.selectable_value(
                &mut self.tab,
                BottomTab::History,
                tr(self.locale, "ui.tab.history"),
            );
            let label = if n_props > 0 {
                RichText::new(format!(
                    "{} ({n_props})",
                    tr(self.locale, "ui.tab.proposals")
                ))
                .color(Color32::from_rgb(255, 170, 60))
                .strong()
            } else {
                RichText::new(tr(self.locale, "ui.tab.proposals"))
            };
            ui.selectable_value(&mut self.tab, BottomTab::Proposals, label);
        });
        ui.separator();
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| match self.tab {
                BottomTab::Checks => self.checks_tab(ui),
                BottomTab::Analysis => self.analysis_tab(ui),
                BottomTab::Issues => self.issues_tab(ui),
                BottomTab::History => self.history_tab(ui),
                BottomTab::Proposals => self.proposals_tab(ui),
            });
    }

    fn checks_tab(&mut self, ui: &mut Ui) {
        if self.checks.is_empty() {
            ui.weak(tr(self.locale, "ui.checks.none"));
            return;
        }
        let f = self.fmt();
        let mut clicked = None;
        egui::Grid::new("checks")
            .striped(true)
            .num_columns(8)
            .spacing([14.0, 4.0])
            .show(ui, |ui| {
                for h in [
                    "report.element",
                    "report.check",
                    "report.demand",
                    "report.capacity",
                    "report.utilization",
                    "report.status",
                    "report.clause",
                    "ui.checks.combination",
                ] {
                    ui.label(RichText::new(tr(self.locale, h)).strong());
                }
                ui.end_row();
                let mut rows = self.checks.clone();
                rows.sort_by(|a, b| b.utilization.total_cmp(&a.utilization));
                for c in rows {
                    if ui
                        .selectable_label(self.selected == Some(c.element), &c.element_label)
                        .clicked()
                    {
                        clicked = Some(c.element);
                    }
                    ui.label(tr(self.locale, &c.check));
                    ui.label(f.quantity(c.quantity, c.demand));
                    ui.label(f.quantity(c.quantity, c.capacity));
                    ratio_bar(ui, c.utilization, 90.0);
                    let (k, col) = match c.status {
                        CheckStatus::Pass => ("status.pass", Color32::from_rgb(90, 190, 100)),
                        CheckStatus::Fail => ("status.fail", Color32::from_rgb(230, 70, 60)),
                        CheckStatus::NotApplicable => ("status.na", Color32::GRAY),
                    };
                    ui.label(RichText::new(tr(self.locale, k)).color(col).strong());
                    ui.label(format!("{} {}", c.code.to_uppercase(), c.clause));
                    ui.label(&c.combination);
                    ui.end_row();
                }
            });
        let notes: BTreeSet<_> = self
            .checks
            .iter()
            .flat_map(|c| c.notes.iter().cloned())
            .collect();
        if !notes.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(tr(self.locale, "report.assumptions")).strong());
            for n in notes {
                ui.label(format!("• {}", tr(self.locale, &n)));
            }
        }
        if clicked.is_some() {
            self.selected = clicked;
        }
    }

    fn analysis_tab(&mut self, ui: &mut Ui) {
        let f = self.fmt();
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let res = s.analyze().clone();
        let m = s.model().clone();
        ui.weak(tra(
            self.locale,
            "ui.analysis.header",
            &[
                ("solver", &res.solver),
                ("rev", &res.model_revision.to_string()),
            ],
        ));
        for w in &res.warnings {
            ui.colored_label(Color32::from_rgb(235, 170, 60), format!("⚠ {w}"));
        }
        let mut clicked = None;
        egui::Grid::new("analysis")
            .striped(true)
            .num_columns(7)
            .spacing([14.0, 4.0])
            .show(ui, |ui| {
                for h in [
                    "report.element",
                    "ui.checks.combination",
                    "ui.analysis.n",
                    "ui.analysis.v",
                    "ui.analysis.m",
                    "ui.analysis.deflection",
                    "ui.props.length",
                ] {
                    ui.label(RichText::new(tr(self.locale, h)).strong());
                }
                ui.end_row();
                for r in &res.members {
                    let label = m
                        .elements
                        .get(&r.element)
                        .map(|e| e.label())
                        .unwrap_or_else(|| r.element.short());
                    if ui
                        .selectable_label(self.selected == Some(r.element), label)
                        .clicked()
                    {
                        clicked = Some(r.element);
                    }
                    ui.label(&r.combination);
                    ui.label(f.quantity(Quantity::Force, r.n));
                    ui.label(f.quantity(Quantity::Force, r.v_max));
                    ui.label(f.quantity(Quantity::Moment, r.m_max));
                    ui.label(f.quantity(Quantity::Deflection, r.deflection));
                    ui.label(f.quantity(Quantity::Length, r.length));
                    ui.end_row();
                }
            });
        if clicked.is_some() {
            self.selected = clicked;
        }
    }

    fn issues_tab(&mut self, ui: &mut Ui) {
        let Some(s) = &self.session else { return };
        let issues = s.validate();
        if issues.is_empty() {
            ui.label(
                RichText::new(tr(self.locale, "issue.none")).color(Color32::from_rgb(90, 190, 100)),
            );
            return;
        }
        let m = s.model();
        let mut clicked = None;
        for i in issues {
            let args: Vec<(String, String)> =
                i.args.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            let a: Vec<(&str, &str)> = args.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            let (icon, col) = match i.severity {
                Severity::Error => ("⛔", Color32::from_rgb(230, 70, 60)),
                Severity::Warning => ("⚠", Color32::from_rgb(235, 170, 60)),
            };
            let text = format!("{icon} {}", app_api::i18n::tr(self.locale, &i.code, &a));
            if ui
                .add(egui::Label::new(RichText::new(text).color(col)).sense(egui::Sense::click()))
                .clicked()
            {
                clicked = i.entity.filter(|id| m.elements.contains_key(id));
            }
        }
        if clicked.is_some() {
            self.selected = clicked;
        }
    }

    fn history_tab(&mut self, ui: &mut Ui) {
        let Some(s) = &self.session else { return };
        let now = now_ms();
        egui::Grid::new("journal")
            .striped(true)
            .num_columns(6)
            .spacing([14.0, 4.0])
            .show(ui, |ui| {
                for h in [
                    "ui.history.when",
                    "ui.history.author",
                    "ui.history.proposed_by",
                    "ui.history.origin",
                    "ui.history.intent",
                    "ui.history.ops",
                ] {
                    ui.label(RichText::new(tr(self.locale, h)).strong());
                }
                ui.end_row();
                for tx in s.document().journal.iter().rev() {
                    let mins = now.saturating_sub(tx.meta.timestamp_ms) / 60_000;
                    let when = if mins < 1 {
                        tr(self.locale, "ui.history.now")
                    } else if mins < 60 {
                        tra(
                            self.locale,
                            "ui.history.minutes",
                            &[("n", &mins.to_string())],
                        )
                    } else if mins < 60 * 48 {
                        tra(
                            self.locale,
                            "ui.history.hours",
                            &[("n", &(mins / 60).to_string())],
                        )
                    } else {
                        tra(
                            self.locale,
                            "ui.history.days",
                            &[("n", &(mins / 1440).to_string())],
                        )
                    };
                    ui.label(when);
                    let author = tx.meta.author.to_string();
                    let col = if matches!(tx.meta.author, Author::Agent { .. }) {
                        Color32::from_rgb(255, 170, 60)
                    } else {
                        ui.visuals().text_color()
                    };
                    ui.label(RichText::new(author).color(col));
                    match &tx.meta.proposed_by {
                        Some(p) => ui.label(
                            RichText::new(p.to_string()).color(Color32::from_rgb(255, 170, 60)),
                        ),
                        None => ui.label("—"),
                    };
                    ui.label(format!("{:?}", tx.meta.origin));
                    let prefix = match tx.meta.kind {
                        TxKind::Normal => "",
                        TxKind::Undo { .. } => "↶ ",
                        TxKind::Redo { .. } => "↷ ",
                    };
                    ui.label(format!("{prefix}{}", tx.meta.intent));
                    ui.label(tx.ops.len().to_string());
                    ui.end_row();
                }
            });
    }

    fn proposals_tab(&mut self, ui: &mut Ui) {
        let Some(s) = &self.session else { return };
        let list: Vec<ProposalInfo> = s.proposals();
        if list.is_empty() {
            ui.weak(tr(self.locale, "ui.proposals.none"));
            return;
        }
        enum Act {
            Preview(String),
            Apply(String, String),
            Reject(String),
        }
        let mut act = None;
        for p in &list {
            let full = s.proposal(&p.token).cloned();
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&p.intent).strong());
                    ui.label(
                        RichText::new(format!("· {}", p.by)).color(Color32::from_rgb(255, 170, 60)),
                    );
                    ui.weak(format!("· {} ops · rev {}", p.ops, p.base_revision));
                    if p.stale {
                        ui.colored_label(
                            Color32::from_rgb(230, 70, 60),
                            tr(self.locale, "ui.proposals.stale"),
                        );
                    }
                });
                if let Some(full) = &full {
                    for d in &full.diff {
                        ui.monospace(d);
                    }
                    if !full.new_errors.is_empty() {
                        ui.colored_label(
                            Color32::from_rgb(230, 70, 60),
                            tra(
                                self.locale,
                                "ui.proposals.errors",
                                &[("n", &full.new_errors.len().to_string())],
                            ),
                        );
                    }
                }
                ui.horizontal(|ui| {
                    let previewing = self.ghost.as_deref() == Some(p.token.as_str());
                    if ui
                        .selectable_label(
                            previewing,
                            format!("👁 {}", tr(self.locale, "ui.proposals.preview")),
                        )
                        .clicked()
                    {
                        act = Some(Act::Preview(p.token.clone()));
                    }
                    if ui
                        .add_enabled(
                            !p.stale,
                            egui::Button::new(format!(
                                "✔ {}",
                                tr(self.locale, "ui.proposals.apply")
                            )),
                        )
                        .clicked()
                    {
                        act = Some(Act::Apply(p.token.clone(), p.intent.clone()));
                    }
                    if ui
                        .button(format!("✖ {}", tr(self.locale, "ui.proposals.reject")))
                        .clicked()
                    {
                        act = Some(Act::Reject(p.token.clone()));
                    }
                    ui.weak(&p.token);
                });
            });
        }
        match act {
            Some(Act::Preview(t)) => {
                self.ghost = if self.ghost.as_deref() == Some(t.as_str()) {
                    None
                } else {
                    Some(t)
                };
            }
            Some(Act::Apply(t, intent)) => {
                let ctx = self.ctx(&intent);
                let Some(s) = self.session.as_mut() else {
                    return;
                };
                let _ = s.refresh();
                match s.commit_proposal(&t, &ctx) {
                    Ok(out) => {
                        self.ghost = None;
                        self.info(tra(
                            self.locale,
                            "ui.status.applied",
                            &[("rev", &out.revision.to_string()), ("intent", &intent)],
                        ));
                    }
                    Err(e) => self.api_error(&e),
                }
            }
            Some(Act::Reject(t)) => {
                let Some(s) = self.session.as_mut() else {
                    return;
                };
                match s.reject_proposal(&t) {
                    Ok(()) => {
                        if self.ghost.as_deref() == Some(t.as_str()) {
                            self.ghost = None;
                        }
                        self.info(tr(self.locale, "ui.status.rejected"));
                    }
                    Err(e) => self.api_error(&e),
                }
            }
            None => {}
        }
    }

    // -------------------------------------------------------------- windows

    fn windows(&mut self, ctx: &egui::Context) {
        self.member_window(ctx);
        self.level_window(ctx);
        self.load_window(ctx);
        self.new_window(ctx);
        self.palette_window(ctx);
    }

    fn member_window(&mut self, ctx: &egui::Context) {
        if !self.member_form.open {
            return;
        }
        let Some(s) = &self.session else { return };
        let m = s.model().clone();
        let mut open = true;
        let mut submit = false;
        let (lu, lk) = self.unit(Quantity::Length);
        let mut levels: Vec<_> = m.levels.values().cloned().collect();
        levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let title = tr(self.locale, "ui.form.member.title");
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let f = &mut self.member_form;
        egui::Window::new(title)
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                egui::Grid::new("mform")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(t("ui.form.kind"));
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut f.kind, MemberKind::Beam, t("ui.kind.beam"));
                            ui.radio_value(&mut f.kind, MemberKind::Column, t("ui.kind.column"));
                            ui.radio_value(&mut f.kind, MemberKind::Brace, t("ui.kind.brace"));
                        });
                        ui.end_row();
                        ui.label(t("ui.props.material"));
                        ui.horizontal(|ui| {
                            ui.radio_value(
                                &mut f.family,
                                MaterialFamily::Steel,
                                t("ui.form.steel"),
                            );
                            ui.radio_value(
                                &mut f.family,
                                MaterialFamily::Concrete,
                                t("ui.form.concrete"),
                            );
                            match f.family {
                                MaterialFamily::Steel => {
                                    egui::ComboBox::from_id_salt("grade")
                                        .selected_text(&f.steel_grade)
                                        .show_ui(ui, |ui| {
                                            for g in steel_domain::material::grade_names() {
                                                ui.selectable_value(
                                                    &mut f.steel_grade,
                                                    g.to_string(),
                                                    g,
                                                );
                                            }
                                        });
                                }
                                MaterialFamily::Concrete => {
                                    egui::ComboBox::from_id_salt("class")
                                        .selected_text(&f.concrete_class)
                                        .show_ui(ui, |ui| {
                                            for c in concrete_domain::material::CLASSES {
                                                ui.selectable_value(
                                                    &mut f.concrete_class,
                                                    c.to_string(),
                                                    *c,
                                                );
                                            }
                                        });
                                }
                            }
                        });
                        ui.end_row();
                        ui.label(t("ui.props.section"));
                        match f.family {
                            MaterialFamily::Steel => {
                                egui::ComboBox::from_id_salt("profile")
                                    .selected_text(&f.profile)
                                    .show_ui(ui, |ui| {
                                        for d in steel_domain::catalog::designations() {
                                            ui.selectable_value(&mut f.profile, d.to_string(), d);
                                        }
                                    });
                            }
                            MaterialFamily::Concrete => {
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut f.b_cm)
                                            .range(5.0..=300.0)
                                            .suffix(" cm"),
                                    );
                                    ui.label("×");
                                    ui.add(
                                        egui::DragValue::new(&mut f.h_cm)
                                            .range(5.0..=300.0)
                                            .suffix(" cm"),
                                    );
                                });
                            }
                        }
                        ui.end_row();
                        let coord = |ui: &mut Ui, p: &mut [f64; 3], with_z: bool| {
                            ui.horizontal(|ui| {
                                let n = if with_z { 3 } else { 2 };
                                for (i, axis) in ["x", "y", "z"].iter().enumerate().take(n) {
                                    let mut v = p[i] * lk;
                                    ui.label(*axis);
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut v)
                                                .speed(0.05)
                                                .suffix(format!(" {lu}")),
                                        )
                                        .changed()
                                    {
                                        p[i] = v / lk;
                                    }
                                }
                            });
                        };
                        if f.kind == MemberKind::Column && !levels.is_empty() {
                            ui.label(t("ui.form.position"));
                            coord(ui, &mut f.start, false);
                            ui.end_row();
                            let pick = |ui: &mut Ui, id: &str, v: &mut Option<Id>| {
                                let sel = v
                                    .and_then(|i| levels.iter().find(|l| l.id == i))
                                    .map(|l| l.name.clone())
                                    .unwrap_or_default();
                                egui::ComboBox::from_id_salt(id).selected_text(sel).show_ui(
                                    ui,
                                    |ui| {
                                        for l in &levels {
                                            ui.selectable_value(v, Some(l.id), &l.name);
                                        }
                                    },
                                );
                            };
                            ui.label(t("ui.form.base"));
                            pick(ui, "base", &mut f.base_level);
                            ui.end_row();
                            ui.label(t("ui.form.top"));
                            pick(ui, "top", &mut f.top_level);
                            ui.end_row();
                        } else {
                            ui.label(t("ui.props.start"));
                            coord(ui, &mut f.start, true);
                            ui.end_row();
                            ui.label(t("ui.props.end"));
                            coord(ui, &mut f.end, true);
                            ui.end_row();
                            ui.label(t("ui.props.level"));
                            let sel = f
                                .level
                                .and_then(|i| levels.iter().find(|l| l.id == i))
                                .map(|l| l.name.clone())
                                .unwrap_or_else(|| "—".into());
                            egui::ComboBox::from_id_salt("lvl")
                                .selected_text(sel)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut f.level, None, "—");
                                    for l in &levels {
                                        ui.selectable_value(&mut f.level, Some(l.id), &l.name);
                                    }
                                });
                            ui.end_row();
                        }
                        ui.label(t("ui.props.mark"));
                        ui.text_edit_singleline(&mut f.name);
                        ui.end_row();
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new(t("ui.form.member.submit")).strong())
                        .clicked()
                    {
                        submit = true;
                    }
                    ui.weak(t("ui.form.member.hint"));
                });
            });
        self.member_form.open = open;
        if !submit {
            return;
        }
        let f = &self.member_form;
        let lvl = |id: Option<Id>| id.and_then(|i| m.levels.get(&i));
        let (start, end, level) = if f.kind == MemberKind::Column && !levels.is_empty() {
            let (Some(b), Some(tp)) = (lvl(f.base_level), lvl(f.top_level)) else {
                return;
            };
            if tp.elevation <= b.elevation {
                return self.error(tr(self.locale, "ui.err.column_levels"));
            }
            (
                [f.start[0], f.start[1], b.elevation],
                [f.start[0], f.start[1], tp.elevation],
                Some(b.name.clone()),
            )
        } else {
            (f.start, f.end, lvl(f.level).map(|l| l.name.clone()))
        };
        let (material, section) = match f.family {
            MaterialFamily::Steel => (
                f.steel_grade.clone(),
                SectionRef::Catalog {
                    designation: f.profile.clone(),
                },
            ),
            MaterialFamily::Concrete => (
                f.concrete_class.clone(),
                SectionRef::Rectangular {
                    b: f.b_cm / 100.0,
                    h: f.h_cm / 100.0,
                },
            ),
        };
        let name = Some(f.name.trim().to_string()).filter(|n| !n.is_empty());
        let label = name
            .clone()
            .unwrap_or_else(|| tr(self.locale, "ui.kind.member"));
        let intent = tra(self.locale, "ui.intent.member", &[("element", &label)]);
        let kind = f.kind;
        let cmd = Command::CreateMember {
            kind,
            start,
            end,
            material,
            section,
            name,
            level,
        };
        if self.run(&intent, vec![cmd]) {
            let model = self.session.as_ref().map(|s| s.model().clone());
            if let Some(m) = model {
                self.member_form.name = next_mark(&m, kind);
                // select the newly created one
                self.selected = m
                    .elements
                    .values()
                    .find(|e| Some(e.label()) == Some(label.clone()))
                    .map(|e| e.id);
            }
        }
    }

    fn level_window(&mut self, ctx: &egui::Context) {
        if !self.level_form.open {
            return;
        }
        let (lu, lk) = self.unit(Quantity::Length);
        let mut open = true;
        let mut submit = false;
        let title = tr(self.locale, "ui.form.level.title");
        let (ln, le, lb) = (
            tr(self.locale, "ui.props.name"),
            tr(self.locale, "ui.form.elevation"),
            tr(self.locale, "ui.form.level.submit"),
        );
        let f = &mut self.level_form;
        egui::Window::new(title)
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                egui::Grid::new("lform").num_columns(2).show(ui, |ui| {
                    ui.label(ln);
                    ui.text_edit_singleline(&mut f.name);
                    ui.end_row();
                    ui.label(le);
                    let mut v = f.elevation * lk;
                    if ui
                        .add(
                            egui::DragValue::new(&mut v)
                                .speed(0.05)
                                .suffix(format!(" {lu}")),
                        )
                        .changed()
                    {
                        f.elevation = v / lk;
                    }
                    ui.end_row();
                });
                if ui.button(RichText::new(lb).strong()).clicked() {
                    submit = true;
                }
            });
        self.level_form.open = open;
        if submit && !self.level_form.name.trim().is_empty() {
            let name = self.level_form.name.trim().to_string();
            let intent = tra(self.locale, "ui.intent.level", &[("name", &name)]);
            if self.run(
                &intent,
                vec![Command::CreateLevel {
                    name,
                    elevation: self.level_form.elevation,
                }],
            ) {
                self.level_form.open = false;
            }
        }
    }

    fn load_window(&mut self, ctx: &egui::Context) {
        if !self.load_form.open {
            return;
        }
        let Some(s) = &self.session else { return };
        let m = s.model().clone();
        let (lu, lk) = self.unit(Quantity::LinearLoad);
        let mut open = true;
        let mut submit = false;
        let title = tr(self.locale, "ui.form.load.title");
        let labels = (
            tr(self.locale, "ui.form.element"),
            tr(self.locale, "ui.form.case"),
            tr(self.locale, "ui.form.load.q"),
            tr(self.locale, "ui.form.load.submit"),
            tr(self.locale, "ui.form.load.hint"),
        );
        let f = &mut self.load_form;
        let mut beams: Vec<_> = m
            .elements
            .values()
            .filter(|e| e.member_kind() == Some(MemberKind::Beam))
            .collect();
        beams.sort_by_key(|e| e.label());
        egui::Window::new(title)
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                egui::Grid::new("ldform").num_columns(2).show(ui, |ui| {
                    ui.label(&labels.0);
                    let sel = f
                        .element
                        .and_then(|i| m.elements.get(&i))
                        .map(|e| e.label())
                        .unwrap_or_default();
                    egui::ComboBox::from_id_salt("lel")
                        .selected_text(sel)
                        .show_ui(ui, |ui| {
                            for b in &beams {
                                ui.selectable_value(&mut f.element, Some(b.id), b.label());
                            }
                        });
                    ui.end_row();
                    ui.label(&labels.1);
                    egui::ComboBox::from_id_salt("lc")
                        .selected_text(&f.case)
                        .show_ui(ui, |ui| {
                            for (k, c) in &m.load_cases {
                                ui.selectable_value(
                                    &mut f.case,
                                    k.clone(),
                                    format!("{k} — {}", c.description),
                                );
                            }
                        });
                    ui.end_row();
                    ui.label(&labels.2);
                    ui.add(
                        egui::DragValue::new(&mut f.q)
                            .speed(0.1)
                            .suffix(format!(" {lu}")),
                    );
                    ui.end_row();
                });
                ui.weak(&labels.4);
                if ui.button(RichText::new(&labels.3).strong()).clicked() {
                    submit = true;
                }
            });
        self.load_form.open = open;
        if submit
            && let Some(el) = self.load_form.element
            && self.load_form.q != 0.0
        {
            let label = m.elements.get(&el).map(|e| e.label()).unwrap_or_default();
            let intent = tra(self.locale, "ui.intent.load", &[("element", &label)]);
            let cmd = Command::AddMemberLoad {
                element: el.to_string(),
                case: self.load_form.case.clone(),
                q: self.load_form.q / lk,
            };
            self.run(&intent, vec![cmd]);
        }
    }

    fn new_window(&mut self, ctx: &egui::Context) {
        if !self.new_form.open {
            return;
        }
        if self.new_form.name.is_empty() {
            self.new_form.name = tr(self.locale, "ui.new.default_name");
        }
        let mut open = true;
        let mut submit = false;
        let (title, ln, lb) = (
            tr(self.locale, "ui.new.title"),
            tr(self.locale, "ui.props.name"),
            tr(self.locale, "ui.new.submit"),
        );
        let f = &mut self.new_form;
        egui::Window::new(title)
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(ln);
                    ui.text_edit_singleline(&mut f.name);
                });
                if ui.button(RichText::new(lb).strong()).clicked() {
                    submit = true;
                }
            });
        self.new_form.open = open && !submit;
        if submit {
            let name = self.new_form.name.trim().to_string();
            self.action_new(&name);
        }
    }

    fn palette_window(&mut self, ctx: &egui::Context) {
        if !self.palette.open {
            return;
        }
        let entries = crate::palette_search(&self.palette.query, self.locale);
        let mut chosen: Option<&'static str> = None;
        let mut open = true;
        let hint = tr(self.locale, "ui.palette.hint");
        egui::Window::new(tr(self.locale, "ui.action.palette"))
            .open(&mut open)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 80.0])
            .fixed_size([420.0, 300.0])
            .show(ctx, |ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.palette.query)
                        .hint_text(hint)
                        .desired_width(f32::INFINITY),
                );
                if self.palette.focus {
                    r.request_focus();
                    self.palette.focus = false;
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    chosen = entries.first().map(|e| e.id);
                }
                ui.separator();
                for e in &entries {
                    if ui
                        .selectable_label(false, format!("{}   ·   {}", e.title, e.id))
                        .clicked()
                    {
                        chosen = Some(e.id);
                    }
                }
            });
        if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.palette.open = false;
        }
        if let Some(id) = chosen {
            self.palette.open = false;
            match id {
                "create_level" => self.open_level_form(),
                "create_member" => self.open_member_form(MemberKind::Beam),
                "add_member_load" => self.open_load_form(),
                "delete_element" => self.action_delete(),
                _ => self.info(tr(self.locale, "ui.palette.select_first")),
            }
        }
    }

    // -------------------------------------------------------------- screens

    fn welcome(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.12);
            let logo = self.logo.get_or_insert_with(|| {
                let icon = app_icon();
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [icon.width as usize, icon.height as usize],
                    &icon.rgba,
                );
                ui.ctx()
                    .load_texture("app-logo", image, egui::TextureOptions::LINEAR)
            });
            ui.add(egui::Image::new(&*logo).fit_to_exact_size(egui::vec2(128.0, 128.0)));
            ui.heading(RichText::new("StructureCraft").size(34.0).strong());
            ui.label(tr(self.locale, "ui.welcome.tagline"));
            ui.add_space(20.0);
            let big = |ui: &mut Ui, s: String| {
                ui.add_sized(
                    [260.0, 34.0],
                    egui::Button::new(RichText::new(s).size(16.0)),
                )
                .clicked()
            };
            if big(ui, tr(self.locale, "ui.action.new")) {
                self.new_form.open = true;
            }
            if big(ui, tr(self.locale, "ui.action.open")) {
                self.action_open();
            }
            if big(ui, tr(self.locale, "ui.action.example")) {
                self.action_example();
            }
            if !self.recent.is_empty() {
                ui.add_space(16.0);
                ui.label(RichText::new(tr(self.locale, "ui.menu.recent")).strong());
                for p in self.recent.clone() {
                    if ui.link(p.display().to_string()).clicked() {
                        self.open_path(&p);
                    }
                }
            }
            ui.add_space(16.0);
            ui.weak(tr(self.locale, "ui.welcome.drop"));
        });
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if let Some(s) = &self.session {
                let file = s
                    .path()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| tr(self.locale, "ui.status.unsaved"));
                ui.weak(format!("{file} · rev {}", s.model().revision));
                if let Some(t) = &self.ghost {
                    ui.colored_label(
                        Color32::from_rgb(255, 170, 60),
                        tra(self.locale, "ui.status.previewing", &[("token", t)]),
                    );
                }
            }
            if let Some(st) = &self.status
                && st.at.elapsed() < Duration::from_secs(if st.error { 15 } else { 6 })
            {
                ui.separator();
                let col = if st.error {
                    Color32::from_rgb(235, 90, 80)
                } else {
                    Color32::from_rgb(120, 200, 130)
                };
                ui.colored_label(col, &st.text);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.weak(tr(self.locale, "ui.help.navigation_short"));
            });
        });
    }

    fn sync_title(&mut self, ctx: &egui::Context) {
        let title = match &self.session {
            Some(s) => {
                let file = s
                    .path()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| tr(self.locale, "ui.status.unsaved"));
                format!("{} — {file} — StructureCraft", s.model().info.name)
            }
            None => "StructureCraft".into(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

fn tr(l: Locale, key: &str) -> String {
    app_api::i18n::tr(l, key, &[])
}

fn tra(l: Locale, key: &str, args: &[(&str, &str)]) -> String {
    app_api::i18n::tr(l, key, args)
}

/// Next free mark: B1, B2… (beams), C1… (columns), BR1… (braces).
fn next_mark(m: &Model, kind: MemberKind) -> String {
    let prefix = match kind {
        MemberKind::Beam => "B",
        MemberKind::Column => "C",
        MemberKind::Brace => "BR",
    };
    let used: BTreeSet<String> = m.elements.values().filter_map(|e| e.name.clone()).collect();
    (1..)
        .map(|i| format!("{prefix}{i}"))
        .find(|n| !used.contains(n))
        .expect("infinite")
}

fn ratio_bar(ui: &mut Ui, u: f64, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 14.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 3.0, Color32::from_gray(50));
    let mut fill = rect;
    fill.set_width(width * (u.min(1.0) as f32).max(0.02));
    p.rect_filled(fill, 3.0, viewport::utilization_color(u));
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        format!("{:.2}", u),
        egui::FontId::proportional(11.0),
        Color32::WHITE,
    );
}

impl eframe::App for StructureApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string("locale", self.locale.tag().into());
        let units = match self.units {
            UnitSystem::SiKn => "si",
            UnitSystem::MksTf => "mks",
            UnitSystem::Imperial => "imperial",
        };
        storage.set_string("units", units.into());
        storage.set_string(
            "recent",
            serde_json::to_string(&self.recent).unwrap_or_default(),
        );
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // files dropped onto the window
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if let Some(p) = dropped
            .into_iter()
            .find(|p| p.extension().is_some_and(|e| e == "stcad"))
        {
            self.open_path(&p);
        }
        self.refresh_from_disk();
        self.shortcuts(&ctx);
        self.sync_checks();
        self.sync_ghost();
        self.sync_title(&ctx);
        if self.fit_pending {
            self.fit();
            self.fit_pending = false;
        }

        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        if self.session.is_some() {
            egui::Panel::left("tree")
                .resizable(true)
                .default_size(240.0)
                .show(ui, |ui| self.tree(ui));
            egui::Panel::right("props")
                .resizable(true)
                .default_size(300.0)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.properties(ui));
                });
            egui::Panel::bottom("results")
                .resizable(true)
                .default_size(220.0)
                .show(ui, |ui| self.bottom(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| {
            if self.session.is_none() {
                self.welcome(ui);
                return;
            }
            let fmt = self.fmt();
            let s = self.session.as_ref().expect("checked");
            let scene = viewport::Scene {
                model: s.model(),
                ghost: self.ghost_model.as_ref().map(|g| &g.2),
                utilization: &self.utilization,
                selected: self.selected,
                fmt: &fmt,
            };
            let out = viewport::show(ui, &mut self.cam, &self.view, &scene);
            if let Some(c) = out.clicked {
                self.selected = c;
            }
            if out.fit_requested {
                self.fit();
            }
        });
        self.windows(&ctx);
        // follow changes made by CLI/MCP to the same file
        ctx.request_repaint_after(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_icon_decodes() {
        let icon = app_icon();
        assert_eq!((icon.width, icon.height), (512, 512));
        assert_eq!(icon.rgba.len(), 512 * 512 * 4);
    }

    #[test]
    fn args_parse_file_and_lang() {
        let a = Args::parse(
            ["project.stcad", "--lang", "en-US"]
                .into_iter()
                .map(String::from),
        );
        assert_eq!(a.file, Some(PathBuf::from("project.stcad")));
        assert_eq!(a.lang, Some(Locale::EnUs));
    }

    #[test]
    fn marks_skip_used_names() {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> = serde_json::from_str(EXAMPLE).unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Gui, "ex"))
            .unwrap();
        assert_eq!(next_mark(s.model(), MemberKind::Beam), "B2");
        assert_eq!(next_mark(s.model(), MemberKind::Column), "C3");
        assert_eq!(next_mark(s.model(), MemberKind::Brace), "BR1");
    }

    #[test]
    fn example_builds_and_every_ui_key_is_translated() {
        let cmds: Vec<Command> = serde_json::from_str(EXAMPLE).unwrap();
        assert!(!cmds.is_empty());
        let src = include_str!("app.rs");
        for key in src.split('"').filter(|s| {
            s.starts_with("ui.") && s.len() > 3 && !s.contains([' ', '{']) && !s.ends_with('.')
        }) {
            for l in Locale::ALL {
                assert_ne!(
                    app_api::i18n::tr(l, key, &[]),
                    key,
                    "missing {key} in {}",
                    l.tag()
                );
            }
        }
    }

    #[test]
    fn element_kind_keys_exist() {
        for k in [
            "beam",
            "column",
            "brace",
            "slab",
            "footing",
            "plate",
            "connection",
            "member",
            "other",
        ] {
            let key = format!("ui.kind.{k}");
            for l in Locale::ALL {
                assert_ne!(app_api::i18n::tr(l, &key, &[]), key);
            }
        }
    }
}
