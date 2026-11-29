//! The `structurecraft` app (egui/eframe).
//!
//! Golden rule: the UI only produces `app_api::Command`s and consumes the `Session`. Every change
//! goes through the same pipeline as the CLI and MCP (plan → validate → commit → journal), with
//! authorship `human:<user>` and origin `Gui`. Agent proposals show up as a "ghost" in the viewport
//! and only enter the model when the user clicks Apply.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use app_api::core_bim::{
    Author, ElementKind, GridDirection, Id, MaterialFamily, MemberKind, Model, Origin, SectionRef,
    Severity, TxKind, now_ms,
};
use app_api::i18n::{Formatter, Locale, Quantity, UnitSystem};
use app_api::{ApiError, CheckResult, CheckStatus, Command, ExecContext, Session, concrete_domain};
use egui::{Color32, Key, KeyboardShortcut, Modifiers, RichText, Ui};

use crate::icons::{self, Icon};
use crate::ribbon::{self, Action};
use crate::view2d::{self, Cam2D, Tool, ViewKind};
use crate::viewport::{self, Camera, ColorMode, ViewOptions};
use app_api::session::ProposalInfo;
use app_api::workspace::Workspace;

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
    /// Section rotation (degrees) and pinned ends for new members.
    rotation: f64,
    pinned: bool,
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
            rotation: 0.0,
            pinned: false,
        }
    }
}

/// Grid window: spacing text per direction.
struct GridForm {
    open: bool,
    x: String,
    y: String,
}

impl Default for GridForm {
    fn default() -> Self {
        Self {
            open: false,
            x: "0 3*6".into(),
            y: "0 2*5".into(),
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
    direction: app_api::core_bim::LoadDirection,
    /// Concentrated load at a joint instead of a member load.
    nodal: bool,
    /// Joint position (m) and force components (user force units).
    position: [f64; 3],
    force: [f64; 3],
    /// New load case being created from the window.
    new_case: String,
    new_nature: Option<app_api::core_bim::LoadNature>,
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
    ribbon_tab: ribbon::Tab,
    /// Rotation being edited in the properties panel.
    rot_buf: (Option<Id>, f64),
    /// Workspace for new projects (the welcome screen choice).
    new_workspace: String,
    /// Check whose calculation record is open: (element, code, check key).
    report_check: Option<(Id, String, String)>,
    /// Checks tab ratio filter: 0 = all, 1 = ratio > 0.9, 2 = failing.
    ratio_filter: u8,
    /// Coordinates being edited in the properties panel: element, start, end, and the axis
    /// they were loaded from.
    axis_buf: AxisBuf,
    view_kind: ViewKind,
    cam2d: Cam2D,
    tool: Tool,
    /// First point of a two-click placement.
    pending: Option<[f64; 3]>,
    hover: Option<[f64; 3]>,
    grid_form: GridForm,
    /// Every selected element; `selected` is the primary one (last clicked).
    multi: BTreeSet<Id>,
    /// Tab to return to when the selection is cleared (contextual Selection tab).
    tab_before_selection: Option<ribbon::Tab>,
    results: Option<app_api::AnalysisResults>,
    errors: BTreeSet<Id>,
    checks_filter: Option<&'static str>,
    help_open: bool,
    connect_open: bool,
    /// A grip being dragged in the 3D view.
    grip3d: Option<viewport::GripDrag>,
    /// The app hosting MCP for the open project (agents relay through `stcad mcp`).
    mcp_host: Option<mcp_server::host::Host>,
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
            .unwrap_or_default()
            .into_iter()
            .map(|p| match p.to_str().and_then(|t| t.strip_prefix(r"\\?\")) {
                Some(t) => PathBuf::from(t),
                None => p,
            })
            .collect::<Vec<_>>();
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
            ribbon_tab: ribbon::Tab::default(),
            rot_buf: (None, 0.0),
            new_workspace: get("workspace")
                .filter(|w| app_api::workspace::find(w).is_some())
                .unwrap_or_else(|| app_api::core_bim::DEFAULT_WORKSPACE.to_string()),
            report_check: None,
            ratio_filter: 0,
            axis_buf: (None, [0.0; 3], [0.0; 3], ([0.0; 3], [0.0; 3])),
            view_kind: ViewKind::ThreeD,
            cam2d: Cam2D::default(),
            tool: Tool::Select,
            pending: None,
            hover: None,
            grid_form: GridForm::default(),
            multi: BTreeSet::new(),
            tab_before_selection: None,
            results: None,
            errors: BTreeSet::new(),
            checks_filter: None,
            help_open: false,
            connect_open: false,
            mcp_host: None,
            grip3d: None,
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
        // Windows canonical paths carry the verbatim prefix; show the usual form
        let p = match p.to_str().and_then(|t| t.strip_prefix(r"\\?\")) {
            Some(t) => PathBuf::from(t),
            None => p,
        };
        self.recent.retain(|r| r != &p);
        self.recent.insert(0, p);
        self.recent.truncate(RECENT_MAX);
    }

    /// Selects `id` (or clears with `None`). `additive` (Ctrl/Shift) toggles it in the set.
    fn select(&mut self, id: Option<Id>, additive: bool) {
        match (id, additive) {
            (Some(id), true) => {
                if !self.multi.insert(id) {
                    self.multi.remove(&id);
                    self.selected = self.multi.iter().next_back().copied();
                } else {
                    self.selected = Some(id);
                }
            }
            (Some(id), false) => {
                self.multi = BTreeSet::from([id]);
                self.selected = Some(id);
            }
            (None, true) => {}
            (None, false) => {
                self.multi.clear();
                self.selected = None;
            }
        }
    }

    fn select_many(&mut self, ids: BTreeSet<Id>) {
        self.selected = ids.iter().next().copied();
        self.multi = ids;
    }

    /// Same kind and section as the primary selection ("select similar").
    fn select_similar(&mut self, same_section: bool) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let Some(e) = self.selected.and_then(|id| m.elements.get(&id)) else {
            return;
        };
        let (kind, section) = (e.member_kind(), e.section().cloned());
        let ids = m
            .elements
            .values()
            .filter(|o| {
                o.member_kind() == kind && (!same_section || o.section().cloned() == section)
            })
            .map(|o| o.id)
            .collect();
        let primary = self.selected;
        self.select_many(ids);
        self.selected = primary;
    }

    /// Opens the contextual Selection tab when something gets selected and goes back when
    /// the selection is cleared.
    fn follow_selection(&mut self) {
        self.multi.retain(|id| {
            self.session
                .as_ref()
                .is_some_and(|s| s.model().elements.contains_key(id))
        });
        if self.selected.is_some_and(|id| !self.multi.contains(&id)) {
            self.selected = self.multi.iter().next().copied();
        }
        let has = !self.multi.is_empty();
        if has && self.ribbon_tab != ribbon::Tab::Selection && self.tab_before_selection.is_none() {
            self.tab_before_selection = Some(self.ribbon_tab);
            self.ribbon_tab = ribbon::Tab::Selection;
        } else if !has {
            if self.ribbon_tab == ribbon::Tab::Selection {
                self.ribbon_tab = self.tab_before_selection.unwrap_or_default();
            }
            self.tab_before_selection = None;
        }
    }

    fn fit_selection(&mut self) {
        let Some(s) = &self.session else { return };
        let mut sub_model = s.model().clone();
        sub_model.elements.retain(|id, _| self.multi.contains(id));
        if let Some((min, max)) = viewport::bounds(&sub_model) {
            self.cam.fit(min, max);
        }
    }

    fn set_view(&mut self, kind: ViewKind) {
        if kind != self.view_kind {
            self.view_kind = kind;
            self.cam2d.fitted = None;
            self.pending = None;
            if kind == ViewKind::ThreeD {
                self.tool = Tool::Select;
            }
        }
    }

    /// Next/previous level (plans) or grid line (elevations) for PageUp/PageDown.
    fn step_view(&mut self, up: bool) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let next = match self.view_kind {
            ViewKind::Plan(id) => {
                let mut v: Vec<_> = m.levels.values().collect();
                v.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
                let i = v.iter().position(|l| l.id == id).unwrap_or(0);
                let j = if up {
                    (i + 1).min(v.len().saturating_sub(1))
                } else {
                    i.saturating_sub(1)
                };
                v.get(j).map(|l| ViewKind::Plan(l.id))
            }
            ViewKind::Elevation(id) => {
                let g = m.grids.get(&id).map(|g| g.direction);
                let v = g.map(|d| m.grid_lines(d)).unwrap_or_default();
                let i = v.iter().position(|l| l.id == id).unwrap_or(0);
                let j = if up {
                    (i + 1).min(v.len().saturating_sub(1))
                } else {
                    i.saturating_sub(1)
                };
                v.get(j).map(|l| ViewKind::Elevation(l.id))
            }
            ViewKind::ThreeD => None,
        };
        if let Some(k) = next {
            self.set_view(k);
        }
    }

    /// Beam/column/brace buttons: in a 2D view they start the click placement tool, in 3D
    /// they open the placement form.
    fn member_action(&mut self, kind: MemberKind) {
        if self.view_kind == ViewKind::ThreeD {
            self.open_member_form(kind);
        } else {
            self.open_member_form(kind);
            self.member_form.open = false;
            self.tool = Tool::Place(kind);
            self.pending = None;
        }
    }

    /// A placement click at a snapped world point.
    fn place_point(&mut self, p: [f64; 3]) {
        let marks = self.ws().marks;
        let Tool::Place(kind) = self.tool else { return };
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let mut levels: Vec<_> = m.levels.values().cloned().collect();
        levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let (start, end) = match (kind, self.view_kind) {
            (MemberKind::Column, ViewKind::Plan(lid)) => {
                // columns placed in a plan rise from the level below up to this level
                let i = levels.iter().position(|l| l.id == lid).unwrap_or(0);
                let (base, top) = if i > 0 {
                    (&levels[i - 1], &levels[i])
                } else if let Some(next) = levels.get(1) {
                    (&levels[0], next)
                } else {
                    return self.error(tr(self.locale, "ui.err.column_two_levels"));
                };
                ([p[0], p[1], base.elevation], [p[0], p[1], top.elevation])
            }
            (MemberKind::Brace, ViewKind::Plan(_)) => {
                return self.error(tr(self.locale, "ui.err.brace_in_elevation"));
            }
            _ => match self.pending.take() {
                None => {
                    self.pending = Some(p);
                    return;
                }
                Some(a) => (a, p),
            },
        };
        let len = ((end[0] - start[0]).powi(2)
            + (end[1] - start[1]).powi(2)
            + (end[2] - start[2]).powi(2))
        .sqrt();
        if len < 1e-3 {
            self.pending = Some(p);
            return;
        }
        let base_z = start[2].min(end[2]);
        let level = levels
            .iter()
            .find(|l| (l.elevation - base_z).abs() < 0.02)
            .map(|l| l.name.clone());
        let f = &self.member_form;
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
        let name = next_mark(&m, kind, marks);
        let intent = tra(self.locale, "ui.intent.member", &[("element", &name)]);
        let cmd = Command::CreateMember {
            kind,
            start,
            end,
            material,
            section,
            name: Some(name),
            level,
            rotation: self.member_form.rotation,
            releases: self
                .member_form
                .pinned
                .then_some(app_api::core_bim::Releases::PINNED),
        };
        if self.run(&intent, vec![cmd]) && kind == MemberKind::Beam {
            // beams chain: the end point starts the next one (Esc stops)
            self.pending = Some(end);
        }
    }

    /// Runs the new axes of a direct edit as one transaction.
    fn apply_axes(&mut self, edits: Vec<view2d::AxisEdit>) {
        if edits.is_empty() {
            return;
        }
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        let label = if edits.len() == 1 {
            m.elements
                .get(&edits[0].0)
                .map(|e| e.label())
                .unwrap_or_default()
        } else {
            tra(
                self.locale,
                "ui.sel.count",
                &[("n", &edits.len().to_string())],
            )
        };
        let intent = tra(self.locale, "ui.intent.move", &[("element", &label)]);
        let cmds = edits
            .into_iter()
            .map(|(id, start, end)| Command::SetAxis {
                element: id.to_string(),
                start,
                end,
            })
            .collect();
        self.run(&intent, cmds);
    }

    /// Workspace of the open project, or the one chosen for new projects.
    fn ws(&self) -> &'static Workspace {
        match &self.session {
            Some(s) => s.workspace(),
            None => app_api::workspace::workspace(&self.new_workspace),
        }
    }

    fn set_session(&mut self, s: Session) {
        // load the project's workspace: units and the catalogs offered when placing members
        let ws = s.workspace();
        if app_api::workspace::find(&s.model().info.workspace).is_none() {
            let msg = tra(
                self.locale,
                "ui.ws.unknown",
                &[
                    ("id", &s.model().info.workspace),
                    ("fallback", &tr(self.locale, ws.name_key)),
                ],
            );
            self.error(msg);
        }
        self.units = ws.units;
        let f = &mut self.member_form;
        if !ws.steel_grades.contains(&f.steel_grade.as_str()) {
            f.steel_grade = ws.steel_grades[0].to_string();
        }
        if !ws.concrete_classes.contains(&f.concrete_class.as_str()) {
            f.concrete_class = ws.concrete_classes[0].to_string();
        }
        let profiles = ws.profiles();
        if !profiles.contains(&f.profile.as_str()) {
            f.profile = profiles
                .iter()
                .rev()
                .nth(1)
                .or(profiles.first())
                .map(|p| p.to_string())
                .unwrap_or_default();
        }
        self.checks_filter = None;
        self.session = Some(s);
        self.select(None, false);
        self.view_kind = ViewKind::ThreeD;
        self.tool = Tool::Select;
        self.pending = None;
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
        match Session::create_in(&p, name, self.locale.tag(), &self.new_workspace) {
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
        self.set_session(Session::new_in(
            &name,
            self.locale.tag(),
            &self.new_workspace,
        ));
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
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        let ids: Vec<Id> = self
            .multi
            .iter()
            .copied()
            .filter(|id| m.elements.contains_key(id))
            .collect();
        if ids.is_empty() {
            return;
        }
        let label = if ids.len() == 1 {
            m.elements[&ids[0]].label()
        } else {
            tra(
                self.locale,
                "ui.sel.count",
                &[("n", &ids.len().to_string())],
            )
        };
        let intent = tra(self.locale, "ui.intent.delete", &[("element", &label)]);
        let cmds = ids
            .iter()
            .map(|id| Command::DeleteElement {
                element: id.to_string(),
            })
            .collect();
        if self.run(&intent, cmds) {
            self.select(None, false);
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
        let marks = self.ws().marks;
        let Some(s) = &self.session else { return };
        let m = s.model();
        let mut levels: Vec<_> = m.levels.values().collect();
        levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let f = &mut self.member_form;
        f.kind = kind;
        f.pinned = kind == MemberKind::Brace;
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
        f.name = next_mark(m, kind, marks);
        f.open = true;
    }

    fn open_load_form(&mut self) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let member = self
            .selected
            .filter(|id| m.elements.get(id).and_then(|e| e.member_kind()).is_some())
            .or_else(|| {
                m.elements
                    .values()
                    .find(|e| e.member_kind() == Some(MemberKind::Beam))
                    .map(|e| e.id)
            });
        self.load_form.element = member;
        // a column selected suggests a horizontal load and its top joint
        if let Some(e) = member.and_then(|id| m.elements.get(&id))
            && let Some(a) = e.axis()
        {
            if e.member_kind() == Some(MemberKind::Column) {
                if self.load_form.direction == app_api::core_bim::LoadDirection::Gravity {
                    self.load_form.direction = app_api::core_bim::LoadDirection::X;
                }
                let top = if a.start.z > a.end.z { a.start } else { a.end };
                self.load_form.position = [top.x, top.y, top.z];
            } else {
                self.load_form.direction = app_api::core_bim::LoadDirection::Gravity;
                self.load_form.position = [a.end.x, a.end.y, a.end.z];
            }
        }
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
        self.results = Some(s.analyze().clone());
        self.errors = s
            .validate()
            .into_iter()
            .filter(|i| i.severity == Severity::Error)
            .filter_map(|i| i.entity)
            .collect();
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
            if self.pending.is_some() {
                self.pending = None;
            } else if self.tool != Tool::Select {
                self.tool = Tool::Select;
            } else {
                self.select(None, false);
                self.ghost = None;
            }
        }
        if press(Modifiers::NONE, Key::PageUp) {
            self.step_view(true);
        }
        if press(Modifiers::NONE, Key::PageDown) {
            self.step_view(false);
        }
        if press(Modifiers::NONE, Key::F) {
            self.fit();
        }
    }

    // -------------------------------------------------------------- ribbon

    fn ribbon(&mut self, ui: &mut Ui) {
        let (proposals, issues) = self
            .session
            .as_ref()
            .map(|s| (s.proposals().len(), s.validate().len()))
            .unwrap_or((0, 0));
        let state = ribbon::State {
            locale: self.locale,
            units: self.units,
            has_session: self.session.is_some(),
            has_selection: self.selected.is_some(),
            view: &self.view,
            proposals,
            issues,
            recent: &self.recent,
            checks_filter: self.checks_filter,
            selection: self.multi.len(),
            codes: self
                .session
                .as_ref()
                .map(|s| s.active_codes())
                .unwrap_or_default(),
            solver: self
                .session
                .as_ref()
                .map(|s| s.solver())
                .unwrap_or_default(),
            view_kind: self.view_kind,
            levels: self
                .session
                .as_ref()
                .map(|s| {
                    let mut v: Vec<_> = s.model().levels.values().collect();
                    v.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
                    v.into_iter().map(|l| (l.id, l.name.clone())).collect()
                })
                .unwrap_or_default(),
            grids: self
                .session
                .as_ref()
                .map(|s| {
                    let m = s.model();
                    [GridDirection::X, GridDirection::Y]
                        .into_iter()
                        .flat_map(|d| m.grid_lines(d))
                        .map(|g| (g.id, g.name.clone()))
                        .collect()
                })
                .unwrap_or_default(),
            placing: matches!(self.tool, Tool::Place(_)),
        };
        if let Some(action) = ribbon::show(ui, &mut self.ribbon_tab, &state) {
            let ctx = ui.ctx().clone();
            self.dispatch(&ctx, action);
        }
    }

    fn dispatch(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::New => self.new_form.open = true,
            Action::Open => self.action_open(),
            Action::OpenRecent(p) => self.open_path(&p),
            Action::Example => self.action_example(),
            Action::SaveAs => self.action_save_as(),
            Action::Close => self.session = None,
            Action::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Action::Undo => self.action_undo(),
            Action::Redo => self.action_redo(),
            Action::Delete => self.action_delete(),
            Action::Palette => {
                self.palette.open = true;
                self.palette.focus = true;
            }
            Action::Level => self.open_level_form(),
            Action::Beam => self.member_action(MemberKind::Beam),
            Action::Column => self.member_action(MemberKind::Column),
            Action::Brace => self.member_action(MemberKind::Brace),
            Action::Grids => self.grid_form.open = true,
            Action::ThreeD => self.set_view(ViewKind::ThreeD),
            Action::Plan(id) => self.set_view(ViewKind::Plan(id)),
            Action::Elevation(id) => self.set_view(ViewKind::Elevation(id)),
            Action::Load => self.open_load_form(),
            Action::ShowAnalysis => self.tab = BottomTab::Analysis,
            Action::ShowChecks(code) => {
                self.tab = BottomTab::Checks;
                self.checks_filter = code;
                self.view.color = ColorMode::Utilization;
            }
            Action::ShowIssues => self.tab = BottomTab::Issues,
            Action::ShowHistory => self.tab = BottomTab::History,
            Action::ShowProposals => self.tab = BottomTab::Proposals,
            Action::ConnectAgent => self.connect_open = true,
            Action::View(v) => self.cam.set_view(v),
            Action::Fit => {
                if self.view_kind == ViewKind::ThreeD {
                    self.fit();
                } else {
                    self.cam2d.fitted = None;
                }
            }
            Action::Color(c) => self.view.color = c,
            Action::ToggleGrid => self.view.show_grid = !self.view.show_grid,
            Action::ToggleLoads => self.view.show_loads = !self.view.show_loads,
            Action::ToggleLabels => self.view.show_labels = !self.view.show_labels,
            Action::Language(l) => self.locale = l,
            Action::Units(u) => self.units = u,
            Action::Help => self.help_open = true,
            Action::Solver(k) => {
                if let Some(s) = self.session.as_mut() {
                    s.set_solver(k);
                    self.checks_rev = None;
                }
            }
            Action::ExportReport => self.export_report(ctx),
            Action::ExportIfc => self.export_ifc(),
            Action::ExportDxf => self.export_dxf(),
            Action::SelectSimilar => self.select_similar(true),
            Action::SelectSameKind => self.select_similar(false),
            Action::ClearSelection => self.select(None, false),
            Action::ZoomSelection => self.fit_selection(),
            Action::Diagram(d) => {
                self.view.diagram = if self.view.diagram == d {
                    viewport::Diagram::None
                } else {
                    d
                };
            }
        }
    }

    fn help_window(&mut self, ctx: &egui::Context) {
        let mut open = self.help_open;
        egui::Window::new(tr(self.locale, "ui.menu.help"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_max_width(460.0);
                ui.label(tr(self.locale, "ui.help.navigation"));
                ui.separator();
                ui.label(tr(self.locale, "ui.help.agents"));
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
        self.help_open = open;
    }

    /// Serves the agents connected to the hosted project; stops hosting when the project
    /// closes or changes.
    fn poll_agents(&mut self, ctx: &egui::Context) {
        let path = self
            .session
            .as_ref()
            .and_then(|s| s.path())
            .map(Path::to_path_buf);
        if self
            .mcp_host
            .as_ref()
            .is_some_and(|h| path.as_deref().is_none_or(|p| !h.serves(p)))
        {
            self.mcp_host = None;
        }
        let fmt = self.fmt();
        if let (Some(h), Some(s)) = (self.mcp_host.as_mut(), self.session.as_mut()) {
            if h.poll(s, &fmt) {
                self.checks_rev = None;
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn connect_window(&mut self, ctx: &egui::Context) {
        let path = self
            .session
            .as_ref()
            .and_then(|s| s.path())
            .map(|p| p.display().to_string());
        let mut open = self.connect_open;
        let mut copied = false;
        let locale = self.locale;
        let hosting = self.mcp_host.as_ref().map(|h| h.clients());
        let mut toggle: Option<bool> = None;
        egui::Window::new(tr(locale, "ui.connect.title"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                ui.label(tr(locale, "ui.help.agents"));
                let Some(path) = &path else {
                    ui.colored_label(
                        Color32::from_rgb(235, 170, 60),
                        tr(locale, "ui.connect.save_first"),
                    );
                    return;
                };
                let cmd =
                    format!("claude mcp add structurecraft -- stcad mcp \"{path}\" --mode propose");
                ui.add(
                    egui::TextEdit::multiline(&mut cmd.as_str())
                        .code_editor()
                        .desired_rows(2),
                );
                if ui.button(tr(locale, "ui.connect.copy")).clicked() {
                    ui.ctx().copy_text(cmd.clone());
                    copied = true;
                }
                ui.weak(tr(locale, "ui.connect.modes"));
                ui.separator();
                let mut on = hosting.is_some();
                if ui
                    .checkbox(&mut on, tr(locale, "ui.connect.host"))
                    .changed()
                {
                    toggle = Some(on);
                }
                ui.weak(tr(locale, "ui.connect.host_hint"));
                if let Some(n) = hosting {
                    ui.label(app_api::i18n::tr(
                        locale,
                        "ui.connect.hosting",
                        &[("count", &n.to_string())],
                    ));
                }
            });
        match (toggle, path.as_ref()) {
            (Some(true), Some(p)) => match mcp_server::host::Host::start(Path::new(p)) {
                Ok(h) => self.mcp_host = Some(h),
                Err(e) => self.error(format!("{e}")),
            },
            (Some(false), _) => self.mcp_host = None,
            _ => {}
        }
        if copied {
            self.info(tr(locale, "ui.connect.copied"));
        }
        self.connect_open = open;
    }

    // -------------------------------------------------------------- panels

    fn tree(&mut self, ui: &mut Ui) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        ui.horizontal(|ui| {
            ui.heading(&m.info.name);
        });
        let mut go = None;
        egui::CollapsingHeader::new(RichText::new(tr(self.locale, "ui.tree.views")).strong())
            .id_salt("views")
            .default_open(true)
            .show(ui, |ui| {
                if ui
                    .selectable_label(self.view_kind == ViewKind::ThreeD, "3D")
                    .clicked()
                {
                    go = Some(ViewKind::ThreeD);
                }
                let mut levels: Vec<_> = m.levels.values().collect();
                levels.sort_by(|a, b| b.elevation.total_cmp(&a.elevation));
                egui::CollapsingHeader::new(tr(self.locale, "ui.tree.plans"))
                    .id_salt("plans")
                    .default_open(true)
                    .show(ui, |ui| {
                        for l in levels {
                            let k = ViewKind::Plan(l.id);
                            if ui.selectable_label(self.view_kind == k, &l.name).clicked() {
                                go = Some(k);
                            }
                        }
                    });
                egui::CollapsingHeader::new(tr(self.locale, "ui.tree.elevations"))
                    .id_salt("elevations")
                    .default_open(false)
                    .show(ui, |ui| {
                        if m.grids.is_empty() {
                            ui.weak(tr(self.locale, "ui.tree.no_grids"));
                        }
                        for d in [GridDirection::X, GridDirection::Y] {
                            for g in m.grid_lines(d) {
                                let k = ViewKind::Elevation(g.id);
                                let label = tra(self.locale, "ui.tree.axis", &[("name", &g.name)]);
                                if ui.selectable_label(self.view_kind == k, label).clicked() {
                                    go = Some(k);
                                }
                            }
                        }
                    });
            });
        ui.separator();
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
                                    Some(MemberKind::Column) => Icon::Column,
                                    Some(MemberKind::Brace) => Icon::Brace,
                                    _ => Icon::Beam,
                                };
                                ui.horizontal(|ui| {
                                    // utilization dot (grey until checked) + kind icon
                                    let dot = match self.utilization.get(&e.id) {
                                        Some(u) => viewport::utilization_color(*u),
                                        None => Color32::from_gray(140),
                                    };
                                    let (r, _) = ui.allocate_exact_size(
                                        egui::vec2(10.0, 16.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(r.center(), 4.0, dot);
                                    let (r, _) = ui.allocate_exact_size(
                                        egui::vec2(16.0, 16.0),
                                        egui::Sense::hover(),
                                    );
                                    let tones = icons::Tones::of(ui.visuals(), true, false);
                                    icons::paint(
                                        ui.painter(),
                                        r.center(),
                                        icon,
                                        icons::IconSize::Small,
                                        tones,
                                        None,
                                    );
                                    let text = format!(
                                        "{}   {}",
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
            let additive = ui.input(|i| i.modifiers.command || i.modifiers.shift);
            self.select(Some(id), additive);
        }
        if let Some(k) = go {
            self.set_view(k);
        }
    }

    /// Properties of several selected elements: counts, and a section change applied to all
    /// of them in one transaction when they share a material family.
    fn multi_properties(&mut self, ui: &mut Ui) {
        let ws = self.ws();
        let Some(s) = &self.session else { return };
        let m = s.model();
        let sel: Vec<_> = self
            .multi
            .iter()
            .filter_map(|id| m.elements.get(id))
            .cloned()
            .collect();
        ui.heading(tra(
            self.locale,
            "ui.sel.count",
            &[("n", &sel.len().to_string())],
        ));
        let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
        for e in &sel {
            let k = match e.member_kind() {
                Some(MemberKind::Beam) => "ui.kind.beam",
                Some(MemberKind::Column) => "ui.kind.column",
                Some(MemberKind::Brace) => "ui.kind.brace",
                None => "ui.kind.other",
            };
            *kinds.entry(k).or_default() += 1;
        }
        for (k, n) in kinds {
            ui.label(format!("{}: {n}", tr(self.locale, k)));
        }
        ui.separator();
        let all_steel = sel
            .iter()
            .all(|e| matches!(e.section(), Some(SectionRef::Catalog { .. })));
        let all_rect = sel
            .iter()
            .all(|e| matches!(e.section(), Some(SectionRef::Rectangular { .. })));
        let sections: BTreeSet<String> = sel
            .iter()
            .filter_map(|e| e.section().map(|s| s.to_string()))
            .collect();
        let varies = tr(self.locale, "ui.sel.varies");
        let mut new_section: Option<SectionRef> = None;
        ui.label(RichText::new(tr(self.locale, "ui.props.section")).strong());
        if all_steel {
            let current = if sections.len() == 1 {
                sections.iter().next().cloned().unwrap_or_default()
            } else {
                varies.clone()
            };
            egui::ComboBox::from_id_salt("multi-sec")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for d in ws.profiles() {
                        if ui.selectable_label(false, d).clicked() {
                            new_section = Some(SectionRef::Catalog {
                                designation: d.to_string(),
                            });
                        }
                    }
                });
        } else if all_rect {
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut self.section_buf.1)
                        .range(5.0..=300.0)
                        .suffix(" cm"),
                );
                ui.label("×");
                ui.add(
                    egui::DragValue::new(&mut self.section_buf.2)
                        .range(5.0..=300.0)
                        .suffix(" cm"),
                );
                if ui.button(tr(self.locale, "ui.apply")).clicked() {
                    new_section = Some(SectionRef::Rectangular {
                        b: self.section_buf.1 / 100.0,
                        h: self.section_buf.2 / 100.0,
                    });
                }
            });
            if sections.len() > 1 {
                ui.weak(varies);
            }
        } else {
            ui.weak(tr(self.locale, "ui.sel.mixed"));
        }
        ui.separator();
        let mut batch: Option<(String, Vec<Command>)> = None;
        let label = tra(
            self.locale,
            "ui.sel.count",
            &[("n", &sel.len().to_string())],
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr(self.locale, "ui.sel.rotate90")).clicked() {
                batch = Some((
                    tra(
                        self.locale,
                        "ui.intent.rotate",
                        &[("element", &label), ("deg", "+90")],
                    ),
                    sel.iter()
                        .map(|e| Command::SetRotation {
                            element: e.id.to_string(),
                            degrees: e.rotation() + 90.0,
                        })
                        .collect(),
                ));
            }
            for (key, r) in [
                ("ui.sel.pin_all", app_api::core_bim::Releases::PINNED),
                ("ui.sel.rigid_all", app_api::core_bim::Releases::default()),
            ] {
                if ui.button(tr(self.locale, key)).clicked() {
                    batch = Some((
                        tra(self.locale, "ui.intent.releases", &[("element", &label)]),
                        sel.iter()
                            .map(|e| Command::SetReleases {
                                element: e.id.to_string(),
                                releases: r,
                            })
                            .collect(),
                    ));
                }
            }
        });
        if let Some((intent, cmds)) = batch {
            self.run(&intent, cmds);
            return;
        }
        ui.separator();
        let del = ui.add(egui::Button::new(
            RichText::new(tr(self.locale, "ui.action.delete"))
                .color(Color32::from_rgb(230, 90, 90)),
        ));
        if del.clicked() {
            self.action_delete();
            return;
        }
        if let Some(sec) = new_section {
            let label = tra(
                self.locale,
                "ui.sel.count",
                &[("n", &sel.len().to_string())],
            );
            let intent = tra(
                self.locale,
                "ui.intent.section",
                &[("element", &label), ("section", &sec.to_string())],
            );
            let cmds = sel
                .iter()
                .map(|e| Command::SetSection {
                    element: e.id.to_string(),
                    section: sec.clone(),
                })
                .collect();
            self.run(&intent, cmds);
        }
    }

    fn properties(&mut self, ui: &mut Ui) {
        let ws = self.ws();
        if self.multi.len() > 1 {
            return self.multi_properties(ui);
        }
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
                    ui.label(tr(self.locale, "ui.ws.title"));
                    ui.label(tr(self.locale, s.workspace().name_key));
                    ui.end_row();
                    ui.label(tr(self.locale, "ui.ws.combinations"));
                    ui.label(s.workspace().combinations_name);
                    ui.end_row();
                    ui.label(tr(self.locale, "ui.props.codes"));
                    if sum.design_codes.is_empty() {
                        ui.weak("—");
                    } else {
                        ui.label(sum.design_codes.join(", "));
                    }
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
            None if matches!(e.kind, ElementKind::Connection { .. }) => "ui.kind.connection",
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
                                for d in ws.profiles() {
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

                if e.axis().is_some() {
                    ui.label(tr(self.locale, "ui.props.rotation"));
                    ui.horizontal(|ui| {
                        if self.rot_buf.0 != Some(id) {
                            self.rot_buf = (Some(id), e.rotation());
                        }
                        let r = ui.add(
                            egui::DragValue::new(&mut self.rot_buf.1)
                                .range(0.0..=359.9)
                                .speed(1.0)
                                .max_decimals(1)
                                .suffix("°"),
                        );
                        let mut target = None;
                        if (r.drag_stopped() || r.lost_focus())
                            && (self.rot_buf.1 - e.rotation()).abs() > 1e-9
                        {
                            target = Some(self.rot_buf.1);
                        }
                        for q in [0.0, 90.0] {
                            if ui.small_button(format!("{q:.0}°")).clicked() {
                                target = Some(q);
                            }
                        }
                        if let Some(deg) = target {
                            self.rot_buf.1 = deg;
                            cmds.push((
                                tra(
                                    self.locale,
                                    "ui.intent.rotate",
                                    &[("element", &e.label()), ("deg", &format!("{deg:.0}"))],
                                ),
                                Command::SetRotation {
                                    element: id.to_string(),
                                    degrees: deg,
                                },
                            ));
                        }
                    });
                    ui.end_row();
                    let mut rel = e.releases();
                    let mut changed = false;
                    ui.label(tr(self.locale, "ui.props.release_start"));
                    changed |= release_combo(ui, "rel-start", self.locale, &mut rel.start);
                    ui.end_row();
                    ui.label(tr(self.locale, "ui.props.release_end"));
                    changed |= release_combo(ui, "rel-end", self.locale, &mut rel.end);
                    ui.end_row();
                    if changed {
                        cmds.push((
                            tra(
                                self.locale,
                                "ui.intent.releases",
                                &[("element", &e.label())],
                            ),
                            Command::SetReleases {
                                element: id.to_string(),
                                releases: rel,
                            },
                        ));
                    }
                    // steel: lateral bracing for lateral-torsional buckling (NBR 8800 Annex G)
                    if e.material.family == MaterialFamily::Steel {
                        let br = app_api::steel_domain::nbr8800::bracing(&e);
                        let mut cb = br.cb.unwrap_or(1.0);
                        let (lu, lk) = {
                            let (label, k, _) = self.units.unit(Quantity::Length);
                            (label, k)
                        };
                        ui.label(tr(self.locale, "ui.props.lb"));
                        let mut lb_user = br.lb.unwrap_or(0.0) * lk;
                        let r1 = ui
                            .add(
                                egui::DragValue::new(&mut lb_user)
                                    .range(0.0..=100.0)
                                    .speed(0.05)
                                    .suffix(format!(" {lu}"))
                                    .custom_formatter(|v, _| {
                                        if v == 0.0 {
                                            "L".into()
                                        } else {
                                            format!("{v:.2}")
                                        }
                                    }),
                            )
                            .on_hover_text(tr(self.locale, "ui.props.lb_hint"));
                        let lb = lb_user / lk;
                        ui.end_row();
                        ui.label("Cb");
                        let r2 = ui.add(egui::DragValue::new(&mut cb).range(1.0..=3.0).speed(0.01));
                        ui.end_row();
                        let done = |r: &egui::Response| r.drag_stopped() || r.lost_focus();
                        if (done(&r1) && (lb - br.lb.unwrap_or(0.0)).abs() > 1e-9)
                            || (done(&r2) && (cb - br.cb.unwrap_or(1.0)).abs() > 1e-9)
                        {
                            let mut v = serde_json::Map::new();
                            if lb > 0.0 {
                                v.insert("lb".into(), lb.into());
                            }
                            if cb != 1.0 {
                                v.insert("cb".into(), cb.into());
                            }
                            cmds.push((
                                tra(self.locale, "ui.intent.bracing", &[("element", &e.label())]),
                                Command::SetExtension {
                                    element: id.to_string(),
                                    key: app_api::steel_domain::nbr8800::DESIGN_EXT.into(),
                                    value: serde_json::Value::Object(v),
                                },
                            ));
                        }
                    }
                }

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
                    let _ = p;
                    // editable end points (user length units); Apply runs set_axis
                    let (s0, e0) = (
                        [a.start.x, a.start.y, a.start.z],
                        [a.end.x, a.end.y, a.end.z],
                    );
                    if self.axis_buf.0 != Some(id) || self.axis_buf.3 != (s0, e0) {
                        self.axis_buf = (Some(id), s0, e0, (s0, e0));
                    }
                    let (lu, lk) = {
                        let (label, k, _) = self.units.unit(Quantity::Length);
                        (label, k)
                    };
                    for (key, which) in [("ui.props.start", 0), ("ui.props.end", 1)] {
                        ui.label(tr(self.locale, key));
                        ui.horizontal(|ui| {
                            let pt = if which == 0 {
                                &mut self.axis_buf.1
                            } else {
                                &mut self.axis_buf.2
                            };
                            for v in pt.iter_mut() {
                                let mut x = *v * lk;
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut x)
                                            .speed(0.05)
                                            .max_decimals(3)
                                            .suffix(format!(" {lu}")),
                                    )
                                    .changed()
                                {
                                    *v = x / lk;
                                }
                            }
                        });
                        ui.end_row();
                    }
                    if (self.axis_buf.1, self.axis_buf.2) != (s0, e0) {
                        ui.label("");
                        ui.horizontal(|ui| {
                            if ui.button(tr(self.locale, "ui.apply")).clicked() {
                                cmds.push((
                                    tra(self.locale, "ui.intent.move", &[("element", &e.label())]),
                                    Command::SetAxis {
                                        element: id.to_string(),
                                        start: self.axis_buf.1,
                                        end: self.axis_buf.2,
                                    },
                                ));
                            }
                            if ui.button(tr(self.locale, "ui.cancel")).clicked() {
                                self.axis_buf.0 = None;
                            }
                        });
                        ui.end_row();
                    }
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
        if let ElementKind::Connection {
            template,
            members,
            params,
        } = &e.kind
        {
            ui.separator();
            ui.label(RichText::new(tr(self.locale, "ui.props.connection")).strong());
            ui.label(format!(
                "{}: {template}",
                tr(self.locale, "ui.props.template")
            ));
            let names: Vec<String> = members
                .iter()
                .map(|i| m.elements.get(i).map_or(i.short(), |x| x.label()))
                .collect();
            ui.label(format!(
                "{}: {}",
                tr(self.locale, "ui.props.connects"),
                names.join(", ")
            ));
            use app_api::steel_domain::connection::{ConnectionSpec, ConnectionTemplate as T};
            if let Ok(spec) = ConnectionSpec::from_params(params) {
                let (t, g) = match &spec.template {
                    T::ShearTab {
                        plate_thickness,
                        bolts,
                        ..
                    }
                    | T::EndPlate {
                        plate_thickness,
                        bolts,
                        ..
                    } => (*plate_thickness, bolts),
                    T::BasePlate {
                        plate_thickness,
                        anchors,
                        ..
                    } => (*plate_thickness, anchors),
                };
                ui.label(format!(
                    "{}: {} mm · {}: {} × ϕ{:.0} {}",
                    tr(self.locale, "ui.props.plate"),
                    (t * 1000.0).round(),
                    tr(self.locale, "ui.props.bolts"),
                    g.rows * g.cols,
                    g.bolt.diameter * 1000.0,
                    g.bolt.standard
                ));
            }
        }
        if let Some(c) = concrete_domain::reinforcement::column(&e) {
            ui.separator();
            ui.label(RichText::new(tr(self.locale, "ui.props.reinforcement")).strong());
            ui.label(format!(
                "{}: {} ϕ{:.0}",
                tr(self.locale, "ui.props.longitudinal"),
                c.bars.count,
                c.bars.diameter * 1000.0
            ));
            ui.label(format!(
                "{}: ϕ{:.1} c/{:.0} cm · {} {:.1} cm",
                tr(self.locale, "ui.props.ties"),
                c.tie_diameter * 1000.0,
                c.tie_spacing * 100.0,
                tr(self.locale, "ui.props.cover"),
                c.cover * 100.0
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
                            direction: Default::default(),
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
                    if ui.link(tr(self.locale, &c.check)).clicked() {
                        self.report_check = Some((c.element, c.code.clone(), c.check.clone()));
                    }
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
        let ws = self.ws();
        if ws.codes.is_empty() {
            ui.colored_label(
                Color32::from_rgb(235, 170, 60),
                tr(self.locale, "ui.ws.none"),
            );
            ui.weak(format!(
                "{}: {}",
                tr(self.locale, "ui.ws.planned"),
                ws.planned.join(", ")
            ));
            return;
        }
        if self.checks.is_empty() {
            ui.weak(tr(self.locale, "ui.checks.none"));
            return;
        }
        ui.horizontal(|ui| {
            let all = tr(self.locale, "ui.checks.all");
            ui.selectable_value(&mut self.checks_filter, None, all);
            let codes = self
                .session
                .as_ref()
                .map(|s| s.active_codes())
                .unwrap_or_default();
            for id in codes {
                let alias = id.split(':').next().unwrap_or(id);
                ui.selectable_value(&mut self.checks_filter, Some(alias), alias.to_uppercase());
            }
            ui.separator();
            ui.selectable_value(&mut self.ratio_filter, 0, tr(self.locale, "ui.checks.all"));
            ui.selectable_value(&mut self.ratio_filter, 1, tr(self.locale, "ui.checks.near"));
            ui.selectable_value(
                &mut self.ratio_filter,
                2,
                tr(self.locale, "ui.checks.failing"),
            );
            ui.separator();
            ui.weak(tr(self.locale, "ui.checks.click_hint"));
        });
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
                let filter = self.checks_filter;
                let ratio = self.ratio_filter;
                let mut rows: Vec<_> = self
                    .checks
                    .iter()
                    .filter(|c| filter.is_none_or(|f| c.code.starts_with(f)))
                    .filter(|c| match ratio {
                        1 => c.utilization > 0.9,
                        2 => c.status == CheckStatus::Fail,
                        _ => true,
                    })
                    .cloned()
                    .collect();
                rows.sort_by(|a, b| b.utilization.total_cmp(&a.utilization));
                for c in rows {
                    if ui
                        .selectable_label(self.selected == Some(c.element), &c.element_label)
                        .clicked()
                    {
                        clicked = Some(c.element);
                    }
                    if ui.link(tr(self.locale, &c.check)).clicked() {
                        self.report_check = Some((c.element, c.code.clone(), c.check.clone()));
                        clicked = Some(c.element);
                    }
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
            self.select(clicked, false);
        }
    }

    fn analysis_tab(&mut self, ui: &mut Ui) {
        let f = self.fmt();
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let res = s.analyze().clone();
        let m = s.model().clone();
        ui.weak(format!(
            "{}: {}",
            tr(self.locale, "ui.ws.combinations"),
            self.ws().combinations_name
        ));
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
            .num_columns(8)
            .spacing([14.0, 4.0])
            .show(ui, |ui| {
                for h in [
                    "report.element",
                    "ui.checks.combination",
                    "ui.analysis.n",
                    "ui.analysis.v",
                    "ui.analysis.m_pos",
                    "ui.analysis.m_neg",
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
                    ui.label(f.quantity(Quantity::Moment, r.m_pos));
                    ui.label(f.quantity(Quantity::Moment, r.m_neg));
                    ui.label(f.quantity(Quantity::Deflection, r.deflection));
                    ui.label(f.quantity(Quantity::Length, r.length));
                    ui.end_row();
                }
            });
        if clicked.is_some() {
            self.select(clicked, false);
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
            self.select(clicked, false);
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
        self.report_window(ctx);
        self.grid_window(ctx);
        self.help_window(ctx);
        if self.connect_open {
            self.connect_window(ctx);
        }
    }

    fn member_window(&mut self, ctx: &egui::Context) {
        let ws = self.ws();
        let marks = self.ws().marks;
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
                                            for g in ws.steel_grades.iter().copied() {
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
                                            for c in ws.concrete_classes {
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
                                        for d in ws.profiles() {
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
                        ui.label(t("ui.props.rotation"));
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut f.rotation)
                                    .range(0.0..=359.9)
                                    .speed(1.0)
                                    .suffix("°"),
                            );
                            for q in [0.0, 90.0] {
                                if ui
                                    .selectable_label(f.rotation == q, format!("{q:.0}°"))
                                    .clicked()
                                {
                                    f.rotation = q;
                                }
                            }
                            ui.checkbox(&mut f.pinned, t("ui.form.pinned"));
                        });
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
        let (rotation, pinned) = (f.rotation, f.pinned);
        let cmd = Command::CreateMember {
            kind,
            start,
            end,
            material,
            section,
            name,
            level,
            rotation,
            releases: pinned.then_some(app_api::core_bim::Releases::PINNED),
        };
        if self.run(&intent, vec![cmd]) {
            let model = self.session.as_ref().map(|s| s.model().clone());
            if let Some(m) = model {
                self.member_form.name = next_mark(&m, kind, marks);
                // select the newly created one
                let id = m
                    .elements
                    .values()
                    .find(|e| Some(e.label()) == Some(label.clone()))
                    .map(|e| e.id);
                self.select(id, false);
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
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        use app_api::core_bim::{LoadDirection, LoadNature};
        let l = self.locale;
        let (lu, lk) = self.unit(Quantity::LinearLoad);
        let (fu, fk) = self.unit(Quantity::Force);
        let (len_u, len_k) = self.unit(Quantity::Length);
        let mut open = true;
        let mut submit = false;
        let mut create_case = false;
        let f = &mut self.load_form;
        let mut members: Vec<_> = m
            .elements
            .values()
            .filter(|e| e.member_kind().is_some())
            .collect();
        members.sort_by_key(|e| e.label());
        egui::Window::new(tr(l, "ui.form.load.title"))
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut f.nodal, false, tr(l, "ui.load.member"));
                    ui.selectable_value(&mut f.nodal, true, tr(l, "ui.load.nodal"));
                });
                ui.separator();
                egui::Grid::new("ldform")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(tr(l, "ui.form.case"));
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("lc")
                                .selected_text(&f.case)
                                .show_ui(ui, |ui| {
                                    for (k, c) in &m.load_cases {
                                        let nature = match c.nature {
                                            LoadNature::Permanent => tr(l, "ui.nature.permanent"),
                                            LoadNature::Variable => tr(l, "ui.nature.variable"),
                                            LoadNature::Wind => tr(l, "ui.nature.wind"),
                                            LoadNature::Accidental => tr(l, "ui.nature.accidental"),
                                        };
                                        ui.selectable_value(
                                            &mut f.case,
                                            k.clone(),
                                            format!("{k} — {nature}"),
                                        );
                                    }
                                });
                        });
                        ui.end_row();
                        ui.label(tr(l, "ui.load.new_case"));
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut f.new_case)
                                    .desired_width(50.0)
                                    .hint_text("W1"),
                            );
                            let nature = f.new_nature.unwrap_or(LoadNature::Wind);
                            egui::ComboBox::from_id_salt("nature")
                                .selected_text(match nature {
                                    LoadNature::Permanent => tr(l, "ui.nature.permanent"),
                                    LoadNature::Variable => tr(l, "ui.nature.variable"),
                                    LoadNature::Wind => tr(l, "ui.nature.wind"),
                                    LoadNature::Accidental => tr(l, "ui.nature.accidental"),
                                })
                                .show_ui(ui, |ui| {
                                    for (n, k) in [
                                        (LoadNature::Permanent, "ui.nature.permanent"),
                                        (LoadNature::Variable, "ui.nature.variable"),
                                        (LoadNature::Wind, "ui.nature.wind"),
                                    ] {
                                        if ui.selectable_label(nature == n, tr(l, k)).clicked() {
                                            f.new_nature = Some(n);
                                        }
                                    }
                                });
                            if ui
                                .add_enabled(
                                    !f.new_case.trim().is_empty(),
                                    egui::Button::new(tr(l, "ui.add")),
                                )
                                .clicked()
                            {
                                create_case = true;
                            }
                        });
                        ui.end_row();
                        if !f.nodal {
                            ui.label(tr(l, "ui.form.element"));
                            let sel = f
                                .element
                                .and_then(|i| m.elements.get(&i))
                                .map(|e| e.label())
                                .unwrap_or_default();
                            egui::ComboBox::from_id_salt("lel")
                                .selected_text(sel)
                                .show_ui(ui, |ui| {
                                    for e in &members {
                                        ui.selectable_value(&mut f.element, Some(e.id), e.label());
                                    }
                                });
                            ui.end_row();
                            ui.label(tr(l, "ui.load.direction"));
                            ui.horizontal(|ui| {
                                ui.radio_value(
                                    &mut f.direction,
                                    LoadDirection::Gravity,
                                    tr(l, "ui.load.gravity"),
                                );
                                ui.radio_value(&mut f.direction, LoadDirection::X, "X");
                                ui.radio_value(&mut f.direction, LoadDirection::Y, "Y");
                            });
                            ui.end_row();
                            ui.label(tr(l, "ui.form.load.q"));
                            ui.add(
                                egui::DragValue::new(&mut f.q)
                                    .speed(0.1)
                                    .suffix(format!(" {lu}")),
                            );
                            ui.end_row();
                        } else {
                            ui.label(tr(l, "ui.load.position"));
                            ui.horizontal(|ui| {
                                for (i, axis) in ["x", "y", "z"].iter().enumerate() {
                                    let mut v = f.position[i] * len_k;
                                    ui.label(*axis);
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut v)
                                                .speed(0.05)
                                                .suffix(format!(" {len_u}")),
                                        )
                                        .changed()
                                    {
                                        f.position[i] = v / len_k;
                                    }
                                }
                            });
                            ui.end_row();
                            ui.label(tr(l, "ui.load.force"));
                            ui.horizontal(|ui| {
                                for (i, axis) in ["Fx", "Fy", "Fz"].iter().enumerate() {
                                    ui.label(*axis);
                                    ui.add(
                                        egui::DragValue::new(&mut f.force[i])
                                            .speed(0.1)
                                            .suffix(format!(" {fu}")),
                                    );
                                }
                            });
                            ui.end_row();
                        }
                    });
                ui.weak(tr(
                    l,
                    if f.nodal {
                        "ui.load.nodal_hint"
                    } else {
                        "ui.form.load.hint"
                    },
                ));
                if ui
                    .button(RichText::new(tr(l, "ui.form.load.submit")).strong())
                    .clicked()
                {
                    submit = true;
                }
            });
        self.load_form.open = open;
        if create_case {
            let id = self.load_form.new_case.trim().to_string();
            let nature = self.load_form.new_nature.unwrap_or(LoadNature::Wind);
            let intent = tra(l, "ui.intent.load_case", &[("case", &id)]);
            if self.run(
                &intent,
                vec![Command::CreateLoadCase {
                    id: id.clone(),
                    nature,
                    description: String::new(),
                }],
            ) {
                self.load_form.case = id;
                self.load_form.new_case.clear();
            }
        }
        if !submit {
            return;
        }
        let f = &self.load_form;
        if f.nodal {
            if f.force.iter().all(|v| *v == 0.0) {
                return;
            }
            let intent = tra(l, "ui.intent.nodal_load", &[("case", &f.case)]);
            let cmd = Command::AddNodalLoad {
                position: f.position,
                case: f.case.clone(),
                force: [f.force[0] / fk, f.force[1] / fk, f.force[2] / fk],
                moment: [0.0; 3],
            };
            self.run(&intent, vec![cmd]);
        } else if let Some(el) = f.element
            && f.q != 0.0
        {
            let label = m.elements.get(&el).map(|e| e.label()).unwrap_or_default();
            let intent = tra(l, "ui.intent.load", &[("element", &label)]);
            let cmd = Command::AddMemberLoad {
                element: el.to_string(),
                case: f.case.clone(),
                q: f.q / lk,
                direction: f.direction,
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
        let locale = self.locale;
        let lw = tr(locale, "ui.ws.title");
        let mut ws_choice = self.new_workspace.clone();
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
                ui.horizontal(|ui| {
                    ui.label(&lw);
                    let current = app_api::workspace::workspace(&ws_choice);
                    egui::ComboBox::from_id_salt("new-ws")
                        .selected_text(tr(locale, current.name_key))
                        .show_ui(ui, |ui| {
                            for w in app_api::workspace::WORKSPACES {
                                ui.selectable_value(
                                    &mut ws_choice,
                                    w.id.to_string(),
                                    tr(locale, w.name_key),
                                );
                            }
                        });
                });
                ui.weak(tr(
                    locale,
                    app_api::workspace::workspace(&ws_choice).description_key,
                ));
                if ui.button(RichText::new(lb).strong()).clicked() {
                    submit = true;
                }
            });
        self.new_workspace = ws_choice;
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
            ui.add_space(16.0);
            ui.label(RichText::new(tr(self.locale, "ui.ws.choose")).strong());
            ui.add_space(6.0);
            let width = 230.0;
            let n = app_api::workspace::WORKSPACES.len() as f32;
            ui.allocate_ui(egui::vec2((width + 8.0) * n, 120.0), |ui| {
                ui.horizontal(|ui| {
                    for w in app_api::workspace::WORKSPACES {
                        let selected = self.new_workspace == w.id;
                        let stroke = if selected {
                            egui::Stroke::new(2.0, ui.visuals().selection.bg_fill)
                        } else {
                            ui.visuals().widgets.noninteractive.bg_stroke
                        };
                        let r = egui::Frame::group(ui.style())
                            .stroke(stroke)
                            .show(ui, |ui| {
                                ui.set_width(width);
                                ui.set_min_height(104.0);
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(tr(self.locale, w.name_key)).strong());
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(tr(self.locale, w.description_key))
                                                .small(),
                                        )
                                        .wrap(),
                                    );
                                    let codes = if w.codes.is_empty() {
                                        tr(self.locale, "ui.ws.planned")
                                    } else {
                                        w.codes
                                            .iter()
                                            .map(|c| {
                                                c.split(':').next().unwrap_or(c).to_uppercase()
                                            })
                                            .collect::<Vec<_>>()
                                            .join(" · ")
                                    };
                                    ui.weak(RichText::new(codes).small());
                                });
                            })
                            .response
                            .interact(egui::Sense::click());
                        if r.clicked() {
                            self.new_workspace = w.id.to_string();
                        }
                        r.on_hover_cursor(egui::CursorIcon::PointingHand);
                    }
                });
            });
            ui.add_space(14.0);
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

    /// Options of the active placement tool: material and section, and what to click next.
    fn tool_strip(&mut self, ui: &mut Ui) {
        let ws = self.ws();
        let Tool::Place(kind) = self.tool else { return };
        let l = self.locale;
        ui.horizontal(|ui| {
            let kind_key = match kind {
                MemberKind::Beam => "ui.kind.beam",
                MemberKind::Column => "ui.kind.column",
                MemberKind::Brace => "ui.kind.brace",
            };
            ui.label(
                RichText::new(tr(l, kind_key))
                    .strong()
                    .color(Color32::from_rgb(80, 200, 240)),
            );
            ui.separator();
            let f = &mut self.member_form;
            ui.radio_value(&mut f.family, MaterialFamily::Steel, tr(l, "ui.form.steel"));
            ui.radio_value(
                &mut f.family,
                MaterialFamily::Concrete,
                tr(l, "ui.form.concrete"),
            );
            match f.family {
                MaterialFamily::Steel => {
                    egui::ComboBox::from_id_salt("ts-grade")
                        .selected_text(&f.steel_grade)
                        .show_ui(ui, |ui| {
                            for g in ws.steel_grades.iter().copied() {
                                ui.selectable_value(&mut f.steel_grade, g.to_string(), g);
                            }
                        });
                    egui::ComboBox::from_id_salt("ts-profile")
                        .selected_text(&f.profile)
                        .show_ui(ui, |ui| {
                            for d in ws.profiles() {
                                ui.selectable_value(&mut f.profile, d.to_string(), d);
                            }
                        });
                }
                MaterialFamily::Concrete => {
                    egui::ComboBox::from_id_salt("ts-class")
                        .selected_text(&f.concrete_class)
                        .show_ui(ui, |ui| {
                            for c in ws.concrete_classes {
                                ui.selectable_value(&mut f.concrete_class, c.to_string(), *c);
                            }
                        });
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
                }
            }
            ui.separator();
            let f = &mut self.member_form;
            ui.label(tr(l, "ui.props.rotation"));
            ui.add(
                egui::DragValue::new(&mut f.rotation)
                    .range(0.0..=359.9)
                    .speed(1.0)
                    .suffix("°"),
            );
            for q in [0.0, 90.0] {
                if ui
                    .selectable_label(f.rotation == q, format!("{q:.0}°"))
                    .clicked()
                {
                    f.rotation = q;
                }
            }
            ui.checkbox(&mut f.pinned, tr(l, "ui.form.pinned"));
            ui.separator();
            let hint = match (kind, self.pending.is_some()) {
                (MemberKind::Column, _) if matches!(self.view_kind, ViewKind::Plan(_)) => {
                    "ui.tool.hint_column"
                }
                (_, false) => "ui.tool.hint_start",
                (_, true) => "ui.tool.hint_end",
            };
            ui.weak(tr(l, hint));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr(l, "ui.tool.finish")).clicked() {
                    self.tool = Tool::Select;
                    self.pending = None;
                }
            });
        });
    }

    fn grid_window(&mut self, ctx: &egui::Context) {
        if !self.grid_form.open {
            return;
        }
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let l = self.locale;
        let mut open = true;
        let mut create = None;
        let mut delete = None;
        let f = &mut self.grid_form;
        egui::Window::new(tr(l, "ui.grid.title"))
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label(tr(l, "ui.grid.help"));
                egui::Grid::new("gridform")
                    .num_columns(3)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        for (key, text, dir) in [
                            ("ui.grid.x", &mut f.x, GridDirection::X),
                            ("ui.grid.y", &mut f.y, GridDirection::Y),
                        ] {
                            ui.label(tr(l, key));
                            ui.add(egui::TextEdit::singleline(text).desired_width(180.0));
                            match app_api::parse_spacing(text) {
                                Ok(v) if !v.is_empty() => {
                                    let first = app_api::grid_name(dir, 0);
                                    let last = app_api::grid_name(dir, v.len() - 1);
                                    ui.weak(format!(
                                        "{first}…{last}: {} → {:.2} m",
                                        v.len(),
                                        v.last().copied().unwrap_or(0.0)
                                    ));
                                }
                                Ok(_) => {
                                    ui.weak("—");
                                }
                                Err(e) => {
                                    ui.colored_label(Color32::from_rgb(235, 90, 80), e);
                                }
                            }
                            ui.end_row();
                        }
                    });
                if ui
                    .button(RichText::new(tr(l, "ui.grid.create")).strong())
                    .clicked()
                {
                    create = Some(app_api::grid_commands(&f.x, &f.y));
                }
                if !m.grids.is_empty() {
                    ui.separator();
                    ui.label(RichText::new(tr(l, "ui.grid.existing")).strong());
                    for d in [GridDirection::X, GridDirection::Y] {
                        ui.horizontal_wrapped(|ui| {
                            for g in m.grid_lines(d) {
                                let r = ui
                                    .button(format!("{}  {:.2}", g.name, g.offset))
                                    .on_hover_text(tr(l, "ui.grid.delete_hint"));
                                if r.clicked() {
                                    delete = Some(g.name.clone());
                                }
                            }
                        });
                    }
                }
            });
        self.grid_form.open = open;
        match create {
            Some(Ok(cmds)) if !cmds.is_empty() => {
                if self.run(&tr(l, "ui.intent.grid"), cmds) {
                    self.grid_form.open = false;
                }
            }
            Some(Err(e)) => self.error(e),
            _ => {}
        }
        if let Some(name) = delete {
            let intent = tra(l, "ui.intent.delete_grid", &[("name", &name)]);
            self.run(&intent, vec![Command::DeleteGridLine { grid: name }]);
        }
    }

    /// Calculation record of one check: inputs, formulas, intermediate values, ratio and
    /// assumptions, with the element's other checks one click away.
    fn report_window(&mut self, ctx: &egui::Context) {
        let Some((id, code, check)) = self.report_check.clone() else {
            return;
        };
        let l = self.locale;
        let f = self.fmt();
        let mine: Vec<CheckResult> = self
            .checks
            .iter()
            .filter(|c| c.element == id)
            .cloned()
            .collect();
        let Some(c) = mine
            .iter()
            .find(|c| c.code == code && c.check == check)
            .cloned()
        else {
            self.report_check = None;
            return;
        };
        let mut open = true;
        let mut switch = None;
        egui::Window::new(format!("{} — {}", tr(l, "report.records"), c.element_label))
            .id(egui::Id::new("check-report"))
            .open(&mut open)
            .collapsible(false)
            .default_width(620.0)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for o in &mine {
                        let sel = o.code == code && o.check == check;
                        let text = RichText::new(tr(l, &o.check))
                            .color(viewport::utilization_color(o.utilization));
                        if ui.selectable_label(sel, text).clicked() {
                            switch = Some((o.element, o.code.clone(), o.check.clone()));
                        }
                    }
                });
                ui.separator();
                ui.heading(tr(l, &c.check));
                ui.weak(format!(
                    "{} {} · {}: {}",
                    c.code.to_uppercase(),
                    c.clause,
                    tr(l, "report.combination"),
                    c.combination
                ));
                ui.add_space(6.0);
                if c.steps.is_empty() {
                    ui.weak(tr(l, "ui.report.no_steps"));
                }
                egui::Grid::new("steps")
                    .striped(true)
                    .num_columns(4)
                    .spacing([14.0, 5.0])
                    .show(ui, |ui| {
                        for st in &c.steps {
                            ui.label(RichText::new(&st.symbol).monospace().strong());
                            ui.label(tr(l, &st.label));
                            ui.label(RichText::new(&st.formula).monospace().weak());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(app_api::report::step_value(st, &f))
                                            .monospace(),
                                    );
                                },
                            );
                            ui.end_row();
                        }
                    });
                ui.separator();
                egui::Grid::new("result")
                    .num_columns(2)
                    .spacing([14.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(tr(l, "report.demand"));
                        ui.label(RichText::new(f.quantity(c.quantity, c.demand)).monospace());
                        ui.end_row();
                        ui.label(tr(l, "report.capacity"));
                        ui.label(RichText::new(f.quantity(c.quantity, c.capacity)).monospace());
                        ui.end_row();
                        ui.label(RichText::new(tr(l, "report.utilization")).strong());
                        ui.horizontal(|ui| {
                            ratio_bar(ui, c.utilization, 110.0);
                            let (k, col) = match c.status {
                                CheckStatus::Pass => {
                                    ("status.pass", Color32::from_rgb(90, 190, 100))
                                }
                                CheckStatus::Fail => {
                                    ("status.fail", Color32::from_rgb(230, 70, 60))
                                }
                                CheckStatus::NotApplicable => ("status.na", Color32::GRAY),
                            };
                            ui.label(RichText::new(tr(l, k)).color(col).strong());
                        });
                        ui.end_row();
                    });
                if !c.notes.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr(l, "report.assumptions")).strong());
                    for n in &c.notes {
                        ui.label(format!("• {}", tr(l, n)));
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr(l, "ui.report.copy")).clicked() {
                        ui.ctx().copy_text(app_api::report::explain_text(&c, &f));
                    }
                    ui.weak(tr(l, "ui.report.hint"));
                });
            });
        if let Some(sw) = switch {
            self.report_check = Some(sw);
        } else if !open {
            self.report_check = None;
        }
    }

    /// Saves the model as IFC4.
    fn export_ifc(&mut self) {
        let Some(s) = &self.session else { return };
        let name = s.model().info.name.clone();
        let Some(path) = rfd::FileDialog::new()
            .add_filter("IFC", &["ifc"])
            .set_file_name(format!("{name}.ifc"))
            .save_file()
        else {
            return;
        };
        let text = app_api::export::ifc(
            s.model(),
            &format!("StructureCraft {}", env!("CARGO_PKG_VERSION")),
        );
        match std::fs::write(&path, text) {
            Ok(()) => self.info(tra(
                self.locale,
                "ui.status.saved",
                &[("file", &path.display().to_string())],
            )),
            Err(e) => self.error(e.to_string()),
        }
    }

    /// Saves the current plan or elevation as DXF.
    fn export_dxf(&mut self) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let (view, label) = match self.view_kind {
            ViewKind::Plan(id) => match m.levels.get(&id) {
                Some(l) => (app_api::export::DxfView::Plan(l.elevation), l.name.clone()),
                None => return,
            },
            ViewKind::Elevation(id) => match m.grids.get(&id) {
                Some(g) => (
                    app_api::export::DxfView::Elevation(g.direction, g.offset),
                    g.name.clone(),
                ),
                None => return,
            },
            ViewKind::ThreeD => return self.error(tr(self.locale, "ui.err.dxf_needs_2d")),
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("DXF", &["dxf"])
            .set_file_name(format!("{} - {label}.dxf", m.info.name))
            .save_file()
        else {
            return;
        };
        match std::fs::write(&path, app_api::export::dxf(m, view)) {
            Ok(()) => self.info(tra(
                self.locale,
                "ui.status.saved",
                &[("file", &path.display().to_string())],
            )),
            Err(e) => self.error(e.to_string()),
        }
    }

    /// Saves the HTML design report (every code) and opens it in the browser.
    fn export_report(&mut self, ctx: &egui::Context) {
        let fmt = self.fmt();
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let name = s.model().info.name.clone();
        let Some(path) = rfd::FileDialog::new()
            .add_filter("HTML", &["html"])
            .set_file_name(format!("{name} - report.html"))
            .save_file()
        else {
            return;
        };
        let checks = s.check_all();
        let generator = format!("StructureCraft {}", env!("CARGO_PKG_VERSION"));
        let html = app_api::report::html_report(
            s.model(),
            &checks,
            &fmt,
            &app_api::report::trace(s, &generator),
        );
        match std::fs::write(&path, html) {
            Ok(()) => {
                self.info(tra(
                    self.locale,
                    "ui.status.saved",
                    &[("file", &path.display().to_string())],
                ));
                let url = format!("file:///{}", path.display().to_string().replace('\\', "/"));
                ctx.open_url(egui::OpenUrl::new_tab(url));
            }
            Err(e) => self.error(e.to_string()),
        }
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if let Some(s) = &self.session {
                let file = s
                    .path()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| tr(self.locale, "ui.status.unsaved"));
                ui.weak(format!("{file} · rev {}", s.model().revision));
                ui.separator();
                ui.label(
                    RichText::new(tr(self.locale, s.workspace().name_key))
                        .small()
                        .strong(),
                );
                if let Some(p) = self.hover {
                    let f = self.fmt();
                    ui.separator();
                    ui.monospace(format!(
                        "x {}  y {}  z {}",
                        f.quantity(Quantity::Length, p[0]),
                        f.quantity(Quantity::Length, p[1]),
                        f.quantity(Quantity::Length, p[2])
                    ));
                }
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

/// Release presets of one member end, for the combo boxes.
const RELEASE_PRESETS: [(app_api::core_bim::EndRelease, &str); 4] = [
    (
        app_api::core_bim::EndRelease {
            major: false,
            minor: false,
        },
        "ui.rel.rigid",
    ),
    (
        app_api::core_bim::EndRelease {
            major: true,
            minor: true,
        },
        "ui.rel.pinned",
    ),
    (
        app_api::core_bim::EndRelease {
            major: true,
            minor: false,
        },
        "ui.rel.major",
    ),
    (
        app_api::core_bim::EndRelease {
            major: false,
            minor: true,
        },
        "ui.rel.minor",
    ),
];

fn release_combo(
    ui: &mut Ui,
    id: &str,
    l: Locale,
    value: &mut app_api::core_bim::EndRelease,
) -> bool {
    let current = RELEASE_PRESETS
        .iter()
        .find(|p| p.0 == *value)
        .map(|p| p.1)
        .unwrap_or("ui.rel.rigid");
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .selected_text(tr(l, current))
        .show_ui(ui, |ui| {
            for (preset, key) in RELEASE_PRESETS {
                if ui.selectable_label(*value == preset, tr(l, key)).clicked() && *value != preset {
                    *value = preset;
                    changed = true;
                }
            }
        });
    changed
}

/// Coordinates being edited: element, start, end, and the axis they were loaded from.
type AxisBuf = (Option<Id>, [f64; 3], [f64; 3], ([f64; 3], [f64; 3]));

fn tr(l: Locale, key: &str) -> String {
    app_api::i18n::tr(l, key, &[])
}

fn tra(l: Locale, key: &str, args: &[(&str, &str)]) -> String {
    app_api::i18n::tr(l, key, args)
}

/// Next free mark: B1, B2… (beams), C1… (columns), BR1… (braces).
/// Next free mark with the workspace's prefixes (beam, column, brace): V1/P1 in Brazil,
/// B1/C1/BR1 elsewhere.
fn next_mark(m: &Model, kind: MemberKind, marks: [&str; 3]) -> String {
    let prefix = match kind {
        MemberKind::Beam => marks[0],
        MemberKind::Column => marks[1],
        MemberKind::Brace => marks[2],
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
        storage.set_string("workspace", self.new_workspace.clone());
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
        self.poll_agents(&ctx);
        self.shortcuts(&ctx);
        self.sync_checks();
        self.sync_ghost();
        self.follow_selection();
        self.sync_title(&ctx);
        if self.fit_pending {
            self.fit();
            self.fit_pending = false;
        }

        egui::Panel::top("ribbon").show(ui, |ui| self.ribbon(ui));
        if matches!(self.tool, Tool::Place(_)) && self.session.is_some() {
            egui::Panel::top("tool-strip").show(ui, |ui| self.tool_strip(ui));
        }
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
            let legend = viewport::Legend {
                utilization: tr(self.locale, "ui.legend.utilization"),
                not_checked: tr(self.locale, "ui.legend.not_checked"),
                moment: tr(self.locale, "ui.legend.moment"),
                shear: tr(self.locale, "ui.legend.shear"),
                axial: tr(self.locale, "ui.legend.axial"),
            };
            if self.view_kind != ViewKind::ThreeD {
                let scene = view2d::Scene2D {
                    model: s.model(),
                    kind: self.view_kind,
                    selection: &self.multi,
                    errors: &self.errors,
                    utilization: &self.utilization,
                    color: self.view.color,
                    fmt: &fmt,
                    tool: self.tool,
                    pending: self.pending,
                    diagram: self.view.diagram,
                    results: self.results.as_ref(),
                    legend: &legend,
                };
                let out = view2d::show(ui, &mut self.cam2d, &scene);
                if let Some(edits) = out.edit {
                    self.apply_axes(edits);
                }
                self.hover = out.hover;
                if let Some(c) = out.clicked {
                    let additive = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                    self.select(c, additive);
                }
                if let Some(p) = out.point {
                    self.place_point(p);
                }
                if out.fit_requested {
                    self.cam2d.fitted = None;
                }
                return;
            }
            self.hover = None;
            let scene = viewport::Scene {
                model: s.model(),
                ghost: self.ghost_model.as_ref().map(|g| &g.2),
                utilization: &self.utilization,
                selection: &self.multi,
                errors: &self.errors,
                results: self.results.as_ref(),
                fmt: &fmt,
                legend: viewport::Legend {
                    utilization: tr(self.locale, "ui.legend.utilization"),
                    not_checked: tr(self.locale, "ui.legend.not_checked"),
                    moment: tr(self.locale, "ui.legend.moment"),
                    shear: tr(self.locale, "ui.legend.shear"),
                    axial: tr(self.locale, "ui.legend.axial"),
                },
            };
            let out = viewport::show(ui, &mut self.cam, &self.view, &scene, &mut self.grip3d);
            if let Some(c) = out.clicked {
                let additive = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                self.select(c, additive);
            }
            if out.fit_requested {
                self.fit();
            }
            if let Some(edits) = out.edit {
                self.apply_axes(edits);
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
        let marks = ["B", "C", "BR"];
        assert_eq!(next_mark(s.model(), MemberKind::Beam, marks), "B2");
        assert_eq!(next_mark(s.model(), MemberKind::Column, marks), "C3");
        assert_eq!(next_mark(s.model(), MemberKind::Brace, marks), "BR1");
        assert_eq!(
            next_mark(s.model(), MemberKind::Beam, ["V", "P", "CV"]),
            "V1"
        );
    }

    #[test]
    fn example_builds_and_every_ui_key_is_translated() {
        let cmds: Vec<Command> = serde_json::from_str(EXAMPLE).unwrap();
        assert!(!cmds.is_empty());
        let src = [include_str!("app.rs"), include_str!("ribbon.rs")].concat();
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
