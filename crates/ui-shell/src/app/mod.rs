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
use egui::{Key, KeyboardShortcut, Modifiers, RichText, Ui};

use crate::commands;
use crate::icons::{self, Icon};
use crate::ribbon::{self, Action};
use crate::view2d::{self, Cam2D, Tool, ViewKind};
use crate::viewport::{self, Camera, ColorMode, Diagram, View, ViewOptions};
use app_api::session::ProposalInfo;
use app_api::workspace::Workspace;

mod actions;
mod analysis_view;
mod annotations;
mod backstage;
mod chrome;
mod dialog;
mod grid_tools;
mod grid_wizard;
mod home;
mod menus;
mod panels;
mod placing;
mod preferences;
mod section_preview;
mod settings;
pub(crate) mod sheets;
mod table;
pub(crate) mod truss_wizard;
mod underlays;
mod windows;
pub mod workspace;

pub(crate) use windows::sheets::table_key;
pub use workspace::{Layout, Panel, PanelOp};

/// Application icon (window, taskbar and welcome screen). The Windows executable embeds
/// `assets/icon/icon.ico` through `build.rs`.
pub const ICON_PNG: &[u8] = include_bytes!("../../../../assets/icon/icon.png");

/// Window and taskbar icon.
pub fn app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(ICON_PNG).unwrap_or_default()
}
const RECENT_MAX: usize = 12;

// ------------------------------------------------------------------ state

#[derive(Clone)]
struct Status {
    text: String,
    error: bool,
    at: Instant,
}

/// Where the user's parametric profiles are remembered.
const USER_PROFILES_KEY: &str = "user_profiles.v1";

/// Set once the layout has met the Applications and components panel: a layout saved before
/// it existed gets the panel beside Properties once; closing it afterwards is remembered.
const COMPONENTS_SEEN_KEY: &str = "panels.components.v1";

/// How many status messages the log under the status bar keeps.
const LOG_MAX: usize = 50;

#[derive(Default)]
struct LevelForm {
    open: bool,
    /// The level picked in the section or the table.
    selected: Option<Id>,
    /// Transactions applied since the dialog opened (Cancel undoes them).
    applied: usize,
    /// Level waiting for the delete confirmation.
    delete: Option<Id>,
    /// Name of a level just added, to pick it once it exists.
    pick_name: Option<String>,
}

#[derive(Default)]
struct LoadForm {
    open: bool,
    element: Option<Id>,
    case: String,
    /// What the member load is (RFC 0008).
    kind: app_api::core_bim::MemberLoadKind,
    /// In user units: q (uniform), P (point), M (moment) or q1 at a (trapezoidal).
    q: f64,
    /// Trapezoidal: the value at b (user units).
    q2: f64,
    /// Positions along the member from its i end, as typed (user length units; empty: the
    /// member's start or end).
    a: String,
    b: String,
    direction: app_api::core_bim::LoadDirection,
    /// Per unit length of the member's projection (distributed loads in global directions).
    projected: bool,
    /// Concentrated load at a joint instead of a member load.
    nodal: bool,
    /// Joint position (m), force and moment components (user force and moment units).
    position: [f64; 3],
    force: [f64; 3],
    moment: [f64; 3],
    /// Temperature (RFC 0008): uniform change, difference across the depth (local y) and
    /// across the width (local z), in user temperature units.
    dt: [f64; 3],
    /// New load case being created from the window.
    new_case: String,
    new_nature: Option<app_api::core_bim::LoadNature>,
    /// The new-case row is shown.
    adding_case: bool,
    /// NBR 8681 category and overrides of the new case.
    new_fields: windows::cases::CaseFields,
    /// Stay open after applying, for loads in sequence.
    keep_open: bool,
}

/// The panel load dialog (RFC 0008): a load on a slab or a wall. Values in user units;
/// points and levels in SI (m), panel coordinates: [x, y] on a slab, [s, z] on a wall.
#[derive(Default)]
struct PanelForm {
    open: bool,
    element: Option<Id>,
    case: String,
    kind: app_api::core_bim::PanelLoadKind,
    /// P (point), q (line), p (pressure) or p0 (hydrostatic), in user units.
    q: f64,
    /// Point: its position; line: its two ends.
    at: [f64; 2],
    from: [f64; 2],
    to: [f64; 2],
    /// Pressure and hydrostatic: the polygon as typed, "x,y x,y …" in user length units, used
    /// when `partial` (the "Whole panel" box unticked).
    polygon: String,
    partial: bool,
    /// Hydrostatic: unit weight (user units) and the level of the free surface (m).
    gamma: f64,
    z0: f64,
    /// Temperature: uniform change and gradient through the thickness (user units).
    dt: [f64; 2],
    /// On a roof (RFC 0015): 0 gravity on the sloped area, 1 gravity on the plan projection,
    /// 2 normal to the roof (wind).
    roof_dir: u8,
    /// Stay open after applying.
    keep_open: bool,
}

/// The support displacement dialog (RFC 0008): a settlement or rotation of a column base.
#[derive(Default)]
struct ImposedForm {
    open: bool,
    case: String,
    /// The column whose base moves, when picked; `position` follows it.
    base: Option<Id>,
    /// The base's position (m).
    position: [f64; 3],
    /// Translations (m) and rotations (rad), global.
    translation: [f64; 3],
    rotation: [f64; 3],
    /// Stay open after applying.
    keep_open: bool,
}

#[derive(Default)]
struct NewProjectForm {
    open: bool,
    /// Put the keyboard in the name field on the next frame.
    focus: bool,
    name: String,
    /// Office template whose settings the new project takes (its region with them).
    template: Option<PathBuf>,
}

#[derive(Default)]
struct Palette {
    open: bool,
    query: String,
    focus: bool,
    /// Highlighted row (arrow keys move it, Enter runs it).
    cursor: usize,
}

pub struct StructureApp {
    logo: Option<egui::TextureHandle>,
    /// The logo reduced for the title bar, and the pixel size it was made for.
    logo_small: Option<(u32, egui::TextureHandle)>,
    session: Option<Session>,
    locale: Locale,
    units: UnitSystem,
    theme: egui::ThemePreference,
    cam: Camera,
    view: ViewOptions,
    /// The combination whose deformed shape is shown (`None`: the service one that moves the
    /// most), and the shape with what it was made from.
    deformed_combo: Option<String>,
    deformed: Option<analysis_view::Cached>,
    selected: Option<Id>,
    /// Dockable panels around the viewport (taken out while drawn; see `workspace`).
    dock: Option<egui_dock::DockState<Panel>>,
    panel_ops: Vec<PanelOp>,
    /// For each panel, the tabs it shared a group with (to reopen it there).
    panel_homes: HashMap<Panel, Vec<Panel>>,
    /// The File page (backstage) shown over the window, and which page.
    backstage: Option<backstage::Page>,
    /// Plugin packages switched off on disk this session (`None`: as the app started).
    plugin_disabled: Option<Vec<String>>,
    /// A plugin was installed, removed or switched: the change applies at the next start.
    plugins_changed: bool,
    /// The Script panel's editor and last run (RFC 0009).
    script: panels::ScriptState,
    /// The Type Properties dialog.
    type_form: windows::types::TypeForm,
    /// The open Preferences window.
    prefs: Option<preferences::PrefsDialog>,
    /// The building window (RFC 0013), when open.
    building: Option<windows::building::BuildingDialog>,
    /// Commands added to the quick access toolbar (registry label keys).
    quick_access: Vec<&'static str>,
    /// The ribbon shows only its tab titles.
    ribbon_collapsed: bool,
    /// How the navigator groups elements.
    nav_group: panels::NavGroup,
    /// The project tree object whose properties show while no element is selected.
    tree_node: panels::TreeNode,
    /// Name, origin X and Y and rotation being edited in a reference drawing's properties.
    underlay_buf: (Option<Id>, String, [f64; 3]),
    /// The grid tool on, with what it has picked so far.
    grid_tool: Option<grid_tools::GridToolState>,
    /// The sector (radial) grid wizard.
    sector_form: grid_tools::SectorForm,
    /// The truss wizard.
    truss_form: truss_wizard::TrussForm,
    /// Grid lines from a DXF/DWG: the layers read, waiting for the user's choice.
    grid_dxf: Option<grid_tools::GridDxf>,
    /// Align tool on a reference drawing: the drawing and the points picked so far.
    align: Option<(Id, Vec<[f64; 2]>)>,
    /// The annotation tool on (RFC 0016), with the points it has picked.
    note_tool: Option<annotations::NoteToolState>,
    /// A text being typed over a 2D view.
    note_text: Option<annotations::NoteText>,
    /// An annotation's text and numbers being edited in its properties, and the annotation
    /// and revision they were read from.
    note_buf: (Option<(Id, u64)>, String, [f64; 3]),
    /// Annotation the open context menu of a 2D view is about.
    menu_note: Option<Id>,
    /// Drawing sheets (RFC 0017): the one on screen and its dialogs.
    sheets: sheets::SheetState,
    /// Name, elevation and height being edited in a level's properties.
    level_buf: (Option<Id>, String, f64, f64),
    /// Element the navigator should scroll to next frame (selected elsewhere).
    nav_scroll_to: Option<Id>,
    /// Primary selection the navigator last saw.
    nav_seen: Option<Id>,
    /// Field filter of the properties panel.
    props_filter: String,
    /// Put the keyboard in the Mark field next frame (F2 / Rename).
    focus_mark: bool,
    /// Recent status messages, oldest first (click the message to see them).
    log: Vec<Status>,
    /// Elements hidden from the views (Hide / Isolate; view state only).
    hidden: BTreeSet<Id>,
    /// The model without the hidden elements: (revision, hidden set, model).
    visible: Option<(u64, BTreeSet<Id>, Model)>,
    /// Element the open context menu of the model view is about (`None`: empty space).
    menu_target: Option<Id>,
    /// Proposal count last frame: a new proposal brings the Proposals panel forward.
    proposals_seen: usize,
    /// Checks for all design codes, recomputed when the revision changes.
    checks: Vec<CheckResult>,
    utilization: HashMap<Id, f64>,
    checks_rev: Option<u64>,
    /// Counts the times `checks` was computed (the checks table follows it).
    checks_gen: u64,
    /// The analysis of the current revision, running on its own thread.
    analysis_job: Option<std::sync::mpsc::Receiver<app_api::FinishedAnalysis>>,
    /// The model's problems (`Session::validate`) at `issues_rev`.
    issues: Vec<app_api::core_bim::Issue>,
    issues_rev: Option<u64>,
    /// The rows of the Checks and Analysis tables.
    check_rows: panels::CheckRows,
    analysis_rows: panels::AnalysisRows,
    status: Option<Status>,
    /// Placement tools: their settings and presets (side panel).
    placing: placing::Placing,
    /// The Applications and components panel.
    comps: panels::ComponentsState,
    /// The active component tool (its settings replace the properties panel).
    comp_tool: Option<panels::ComponentTool>,
    /// The roof tool (RFC 0015): the corners picked so far.
    roof_tool: Option<panels::RoofTool>,
    /// The active foundation tool of the Concrete group, and the settings of those tools.
    found_tool: Option<panels::FoundationTool>,
    found_settings: Option<panels::FoundationSettings>,
    /// The wgpu device and queue (render3d draws the 3D view and the thumbnails with them).
    render_state: Option<eframe::egui_wgpu::RenderState>,
    /// The 3D view's solids: renderer and meshes.
    view3d: crate::view3d::View3D,
    /// The open profile and material pickers.
    profile_picker: Option<windows::pickers::ProfilePicker>,
    material_picker: Option<windows::pickers::MaterialPicker>,
    /// Parametric profiles the user kept ("My profiles" in the profile picker).
    user_profiles: Vec<String>,
    level_form: LevelForm,
    load_form: LoadForm,
    panel_form: PanelForm,
    imposed_form: ImposedForm,
    /// The Edit load case dialog.
    case_form: windows::cases::CaseEditForm,
    /// The combination settings dialog (NBR 8681).
    combo_form: windows::cases::ComboForm,
    wind_form: windows::wind::WindForm,
    new_form: NewProjectForm,
    palette: Palette,
    /// Proposal being previewed in the viewport.
    ghost: Option<String>,
    ghost_model: Option<(String, u64, Model)>,
    last_refresh: Instant,
    recent: Vec<PathBuf>,
    /// The Home screen: its settings, probes of the recent projects and thumbnails.
    home: home::HomeState,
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
    /// Corners of the panel a brace pattern fills, picked so far (valid while `pending` is set).
    brace_pts: Vec<[f64; 3]>,
    hover: Option<[f64; 3]>,
    grid_form: grid_wizard::GridForm,
    /// Every selected element; `selected` is the primary one (last clicked).
    multi: BTreeSet<Id>,
    /// Tab to return to when the selection is cleared (contextual Selection tab).
    tab_before_selection: Option<ribbon::Tab>,
    results: Option<std::sync::Arc<app_api::AnalysisResults>>,
    errors: BTreeSet<Id>,
    checks_filter: Option<&'static str>,
    help_open: bool,
    /// The About window is open.
    about_open: bool,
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
        let theme = get("theme")
            .as_deref()
            .and_then(crate::theme::parse_pref)
            .unwrap_or(egui::ThemePreference::Dark);
        crate::theme::install(&cc.egui_ctx);
        cc.egui_ctx.set_theme(theme);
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
            logo_small: None,
            session: None,
            locale,
            units,
            theme,
            cam: Camera::default(),
            view: ViewOptions::default(),
            deformed_combo: None,
            deformed: None,
            selected: None,
            dock: Some(
                get(workspace::STORAGE_KEY)
                    .as_deref()
                    .and_then(workspace::load)
                    .or_else(|| {
                        get(workspace::LEGACY_STORAGE_KEY)
                            .as_deref()
                            .and_then(workspace::migrate_v1)
                    })
                    .unwrap_or_else(|| Layout::Modeling.build()),
            ),
            panel_ops: Vec::new(),
            panel_homes: HashMap::new(),
            proposals_seen: 0,
            hidden: BTreeSet::new(),
            log: Vec::new(),
            backstage: None,
            plugin_disabled: None,
            script: Default::default(),
            plugins_changed: false,
            prefs: None,
            building: None,
            type_form: Default::default(),
            quick_access: get("quick_access")
                .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
                .unwrap_or_default()
                .iter()
                .filter_map(|k| commands::by_label(k).map(|c| c.label))
                .collect(),
            ribbon_collapsed: get("ribbon_collapsed").as_deref() == Some("1"),
            nav_group: Default::default(),
            tree_node: Default::default(),
            align: None,
            grid_tool: None,
            note_tool: None,
            note_text: None,
            note_buf: (None, String::new(), [0.0; 3]),
            menu_note: None,
            sheets: Default::default(),
            sector_form: Default::default(),
            truss_form: Default::default(),
            grid_dxf: None,
            underlay_buf: (None, String::new(), [0.0; 3]),
            level_buf: (None, String::new(), 0.0, 0.0),
            nav_scroll_to: None,
            nav_seen: None,
            props_filter: String::new(),
            focus_mark: false,
            visible: None,
            menu_target: None,
            checks: vec![],
            utilization: HashMap::new(),
            checks_rev: None,
            checks_gen: 0,
            analysis_job: None,
            issues: vec![],
            issues_rev: None,
            check_rows: Default::default(),
            analysis_rows: Default::default(),
            status: None,
            placing: placing::Placing::load(get(placing::STORAGE_KEY)),
            comps: Default::default(),
            comp_tool: None,
            roof_tool: None,
            found_tool: None,
            found_settings: None,
            render_state: cc.wgpu_render_state.clone(),
            view3d: Default::default(),
            profile_picker: None,
            material_picker: None,
            user_profiles: get(USER_PROFILES_KEY)
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default(),
            level_form: LevelForm::default(),
            load_form: LoadForm::default(),
            panel_form: PanelForm::default(),
            imposed_form: ImposedForm::default(),
            case_form: Default::default(),
            combo_form: Default::default(),
            wind_form: Default::default(),
            new_form: NewProjectForm::default(),
            palette: Palette::default(),
            ghost: None,
            ghost_model: None,
            last_refresh: Instant::now(),
            recent,
            home: home::HomeState::load(get(home::STORAGE_KEY)),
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
                .unwrap_or_else(|| app_api::workspace::default_id().to_string()),
            report_check: None,
            ratio_filter: 0,
            axis_buf: (None, [0.0; 3], [0.0; 3], ([0.0; 3], [0.0; 3])),
            view_kind: ViewKind::ThreeD,
            cam2d: Cam2D::default(),
            tool: Tool::Select,
            pending: None,
            brace_pts: Vec::new(),
            hover: None,
            grid_form: Default::default(),
            multi: BTreeSet::new(),
            tab_before_selection: None,
            results: None,
            errors: BTreeSet::new(),
            checks_filter: None,
            help_open: false,
            about_open: false,
            connect_open: false,
            mcp_host: None,
            grip3d: None,
        };
        if let Some(f) = args.file {
            app.open_path(&f);
        } else if app.home.prefs.reopen_last
            && let Some(last) = app.recent.first().cloned()
            && last.exists()
        {
            app.open_path(&last);
        }
        let saved_layout =
            get(workspace::STORAGE_KEY).is_some() || get(workspace::LEGACY_STORAGE_KEY).is_some();
        if saved_layout && get(COMPONENTS_SEEN_KEY).is_none() {
            app.panel_ops.push(PanelOp::Show(Panel::Components));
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
        self.post(text.into(), false);
    }

    fn error(&mut self, text: impl Into<String>) {
        self.post(text.into(), true);
    }

    /// Shows a message in the status bar and keeps it in the log.
    fn post(&mut self, text: String, error: bool) {
        let st = Status {
            text,
            error,
            at: Instant::now(),
        };
        self.log.push(st.clone());
        if self.log.len() > LOG_MAX {
            self.log.remove(0);
        }
        self.status = Some(st);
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
                    msg += &format!(
                        " · {} {}",
                        out.warnings.len(),
                        tr(self.locale, "ui.status.warnings")
                    );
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
        // the oldest unpinned projects leave first; pinned ones stay
        while self.recent.len() > RECENT_MAX {
            match self.recent.iter().rposition(|r| !self.home.is_pinned(r)) {
                Some(i) => self.recent.remove(i),
                None => break,
            };
        }
    }

    /// Workspace of the open project, or the one chosen for new projects.
    fn ws(&self) -> &'static Workspace {
        match &self.session {
            Some(s) => s.workspace(),
            None => app_api::workspace::workspace(&self.new_workspace),
        }
    }

    fn set_session(&mut self, s: Session) {
        // the project being left keeps its thumbnail for Home
        self.home_snapshot();
        self.home.open = false;
        self.home.stale();
        // load the project's workspace: units and the catalogs offered when placing members
        // `Session::open` refuses a workspace this build does not have (RFC 0014)
        let ws = s.workspace();
        self.units = ws.units;
        self.checks_filter = None;
        self.session = Some(s);
        self.select(None, false);
        self.view_kind = ViewKind::ThreeD;
        self.tool = Tool::Select;
        self.pending = None;
        self.note_tool = None;
        self.note_text = None;
        self.reset_sheets();
        // nothing of the project being left stays on screen while the new one is analysed
        self.checks_rev = None;
        self.issues_rev = None;
        self.analysis_job = None;
        self.checks.clear();
        self.checks_gen += 1;
        self.utilization.clear();
        self.results = None;
        self.deformed = None;
        self.deformed_combo = None;
        self.ghost = None;
        self.ghost_model = None;
        self.fit_pending = true;
        self.building_applied();
    }

    /// Whether the analysis of the current revision is still running (results and checks on
    /// screen are those of the revision before).
    pub fn analyzing(&self) -> bool {
        self.analysis_job.is_some()
    }

    /// Brings what follows the model up to date when it changes. Its problems are found at
    /// once. The analysis runs on a thread of its own, so the window keeps drawing: until it
    /// arrives the results, checks and utilization on screen are those of the revision before;
    /// the design checks are then made from it here.
    fn sync_checks(&mut self, ctx: &egui::Context) {
        self.sync(Some(ctx));
    }

    /// The same without leaving anything for later: the analysis runs here if it has to (the
    /// project is being left and its summary is written).
    fn sync_checks_now(&mut self) {
        self.sync(None);
    }

    /// See [`Self::sync_checks`]; with a context the analysis runs on its own thread, which
    /// asks for a frame when it ends.
    fn sync(&mut self, background: Option<&egui::Context>) {
        use std::sync::mpsc::TryRecvError;
        let Some(s) = self.session.as_mut() else {
            self.analysis_job = None;
            return;
        };
        let rev = s.model().revision;
        if self.issues_rev != Some(rev) {
            self.issues = s.validate();
            self.errors = self
                .issues
                .iter()
                .filter(|i| i.severity == Severity::Error)
                .filter_map(|i| i.entity)
                .collect();
            self.issues_rev = Some(rev);
        }
        if self.checks_rev == Some(rev) {
            return;
        }
        if background.is_none() {
            // its outcome is no longer waited for
            self.analysis_job = None;
        }
        if let Some(job) = &self.analysis_job {
            match job.try_recv() {
                // refused when the model changed meanwhile: another job follows below
                Ok(done) => {
                    s.accept_analysis(done);
                }
                Err(TryRecvError::Empty) => return,
                // the thread died: the analysis runs here, where its failure shows
                Err(TryRecvError::Disconnected) => {
                    s.analyze();
                }
            }
            self.analysis_job = None;
        }
        if !s.analysis_is_current()
            && let Some(ctx) = background
        {
            let job = s.analysis_job();
            let (tx, rx) = std::sync::mpsc::channel();
            let wake = ctx.clone();
            let spawned = std::thread::Builder::new()
                .name("analysis".into())
                .spawn(move || {
                    let _ = tx.send(job.run());
                    wake.request_repaint();
                });
            if spawned.is_ok() {
                self.analysis_job = Some(rx);
                return;
            }
        }
        // not left to a thread (or none to be had): it runs here
        s.analyze();
        self.checks.clear();
        for code in s.active_codes() {
            if let Ok(mut c) = s.check(code) {
                self.checks.append(&mut c);
            }
        }
        self.checks_gen += 1;
        self.utilization.clear();
        for c in &self.checks {
            if c.status != CheckStatus::NotApplicable {
                let u = self.utilization.entry(c.element).or_insert(0.0);
                *u = u.max(c.utilization);
            }
        }
        self.results = s.current_analysis();
        self.checks_rev = Some(rev);
        self.home_summary();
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

    // -------------------------------------------------------------- ribbon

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

    // -------------------------------------------------------------- panels

    // -------------------------------------------------------------- windows

    // -------------------------------------------------------------- screens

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
    width: f32,
) -> bool {
    let current = RELEASE_PRESETS
        .iter()
        .find(|p| p.0 == *value)
        .map(|p| p.1)
        .unwrap_or("ui.rel.rigid");
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .truncate()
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
        // walls: "PAR" where columns are "P" (Brazil), "W" elsewhere
        MemberKind::Wall if marks[1] == "P" => "PAR",
        MemberKind::Wall => "W",
    };
    let used: BTreeSet<String> = m.elements.values().filter_map(|e| e.name.clone()).collect();
    (1..)
        .map(|i| format!("{prefix}{i}"))
        .find(|n| !used.contains(n))
        .expect("infinite")
}

/// `n` new marks for members of a kind, none of them used yet.
fn next_marks(m: &Model, kind: MemberKind, marks: [&str; 3], n: usize) -> Vec<String> {
    let first = next_mark(m, kind, marks);
    let prefix = first
        .trim_end_matches(|c: char| c.is_ascii_digit())
        .to_string();
    let used: BTreeSet<String> = m.elements.values().filter_map(|e| e.name.clone()).collect();
    (1..)
        .map(|i| format!("{prefix}{i}"))
        .filter(|n| !used.contains(n))
        .take(n)
        .collect()
}

fn ratio_bar(ui: &mut Ui, u: f64, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 14.0), egui::Sense::hover());
    let t = crate::theme::of(ui);
    let p = ui.painter();
    p.rect_filled(rect, 3.0, t.bg_faint);
    let mut fill = rect;
    fill.set_width(width * (u.min(1.0) as f32).max(0.02));
    p.rect_filled(fill, 3.0, viewport::utilization_color(u));
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        format!("{:.2}", u),
        egui::FontId::proportional(11.0),
        t.text,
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
        storage.set_string("theme", crate::theme::pref_tag(self.theme).into());
        storage.set_string(
            "quick_access",
            serde_json::to_string(&self.quick_access).unwrap_or_default(),
        );
        storage.set_string(
            "ribbon_collapsed",
            if self.ribbon_collapsed { "1" } else { "0" }.into(),
        );
        if let Some(d) = &self.dock
            && let Some(json) = workspace::save(d)
        {
            storage.set_string(workspace::STORAGE_KEY, json);
        }
        storage.set_string(COMPONENTS_SEEN_KEY, "1".into());
        storage.set_string("workspace", self.new_workspace.clone());
        storage.set_string(placing::STORAGE_KEY, self.placing.to_json());
        storage.set_string(
            USER_PROFILES_KEY,
            serde_json::to_string(&self.user_profiles).unwrap_or_default(),
        );
        storage.set_string(
            "recent",
            serde_json::to_string(&self.recent).unwrap_or_default(),
        );
        storage.set_string(home::STORAGE_KEY, self.home.to_json());
    }

    fn on_exit(&mut self) {
        self.home_snapshot();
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
        self.sync_checks(&ctx);
        self.sync_ghost();
        self.follow_selection();
        self.follow_selection_in_navigator();
        self.sync_title(&ctx);
        if self.fit_pending {
            self.fit();
            self.fit_pending = false;
        }

        let ribbon = egui::Panel::top("ribbon").show(ui, |ui| self.ribbon(ui));
        let tabs_bottom = ribbon.response.rect.bottom();
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        self.bring_new_proposals_forward();
        self.apply_panel_ops();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(crate::theme::of(ui).bg_app))
            .show(ui, |ui| {
                if self.session.is_none() || self.home.open {
                    self.home(ui);
                } else {
                    self.workspace(ui);
                }
            });
        if self.backstage.is_some() {
            self.home_probe(&ctx);
        }
        if self.report_check.is_some() {
            self.home.prefs.steps.report = true;
        }
        self.backstage(&ctx, tabs_bottom);
        self.windows(&ctx);
        crate::title_bar::resize_edges(&ctx);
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
        let cmds: Vec<Command> = serde_json::from_str(home::EXAMPLES[0].2[0]).unwrap();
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

    /// Every UI source file, scanned for `ui.*` i18n keys and hard-coded colors.
    pub(crate) const UI_SOURCES: &[&str] = &[
        include_str!("mod.rs"),
        include_str!("panels/components.rs"),
        include_str!("../view3d.rs"),
        include_str!("table.rs"),
        include_str!("actions.rs"),
        include_str!("annotations.rs"),
        include_str!("sheets.rs"),
        include_str!("windows/sheets.rs"),
        include_str!("panels/sheet_props.rs"),
        include_str!("../sheet_view.rs"),
        include_str!("../annot2d.rs"),
        include_str!("chrome.rs"),
        include_str!("home/mod.rs"),
        include_str!("home/store.rs"),
        include_str!("panels/mod.rs"),
        include_str!("panels/properties.rs"),
        include_str!("panels/results.rs"),
        include_str!("panels/tree.rs"),
        include_str!("windows/mod.rs"),
        include_str!("windows/forms.rs"),
        include_str!("windows/cases.rs"),
        include_str!("workspace.rs"),
        include_str!("menus.rs"),
        include_str!("backstage.rs"),
        include_str!("preferences.rs"),
        include_str!("settings.rs"),
        include_str!("windows/levels.rs"),
        include_str!("windows/types.rs"),
        include_str!("windows/building.rs"),
        include_str!("dialog.rs"),
        include_str!("panels/model_view.rs"),
        include_str!("../ribbon.rs"),
        include_str!("../commands.rs"),
        include_str!("../viewport.rs"),
        include_str!("../view2d.rs"),
        include_str!("../icons.rs"),
        include_str!("../lib.rs"),
    ];

    /// Phase-1 rule of the UI study: colors are design tokens (`theme.rs`), never literals.
    #[test]
    fn no_color_literals_outside_the_theme() {
        let calls = [
            "from_rgb(",
            "from_gray(",
            "from_rgba_premultiplied(",
            "from_rgba_unmultiplied(",
            "from_black_alpha(",
            "from_white_alpha(",
        ];
        for (k, src) in UI_SOURCES.iter().enumerate() {
            for call in calls {
                for (at, _) in src.match_indices(call) {
                    let next = src[at + call.len()..].trim_start().chars().next();
                    assert!(
                        !next.is_some_and(|c| c.is_ascii_digit()),
                        "color literal `{call}` in UI source #{k}: use crate::theme"
                    );
                }
            }
        }
    }

    #[test]
    fn example_builds_and_every_ui_key_is_translated() {
        let cmds: Vec<Command> = serde_json::from_str(home::EXAMPLES[0].2[0]).unwrap();
        assert!(!cmds.is_empty());
        let src = UI_SOURCES.concat();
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
