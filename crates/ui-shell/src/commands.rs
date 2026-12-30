//! Command registry: one place that knows every UI command's name, icon, shortcut and when it is
//! available. The ribbon, the command palette, context menus and keyboard shortcuts all read
//! from it, so a command looks and behaves the same wherever it is reached.
//!
//! A command only *names* an [`Action`]; the app runs it, and every model change still goes
//! through the session's command pipeline.

use std::path::PathBuf;
use std::sync::LazyLock;

use app_api::core_bim::{Id, MaterialFamily, MemberKind};
use app_api::i18n::{Locale, UnitSystem};
use egui::{Key, KeyboardShortcut, Modifiers, ThemePreference};

use crate::app::{Layout, Panel};
use crate::icons::Icon;
use crate::viewport::{ColorMode, Diagram, View};

/// Something the user asked for, from any surface (ribbon, palette, shortcut, context menu).
/// A foundation of the Concrete group (RFC 0006), made under the selected columns or walls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Foundation {
    Footing,
    StripFooting,
    PileCap,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Show the Home screen over the open project, or go back to the project.
    Home,
    New,
    Open,
    OpenRecent(PathBuf),
    Example,
    SaveAs,
    Close,
    Quit,
    Undo,
    Redo,
    Delete,
    Palette,
    Level,
    /// A grid tool that works by clicking in a plan (line, parallel, perpendicular, arc).
    GridTool(crate::view2d::GridTool),
    /// Open the sector (radial) grid wizard.
    SectorGrid,
    /// Grid lines from the straight lines of a DXF/DWG layer.
    GridFromDxf,
    /// An annotation tool of the 2D views (RFC 0016).
    Annotate(crate::annot2d::NoteTool),
    /// Import a DXF or DWG as the reference drawing of a level (the current plan's, or the
    /// one selected in the navigator).
    ImportUnderlay,
    /// Open the building window (RFC 0013): *New building* until the building is set up,
    /// then *Edit building*.
    Building,
    /// Open the truss wizard (the Steel group).
    Truss,
    /// The roof tool (RFC 0015).
    Roof,
    /// Place a member of this kind and material (the Steel and Concrete groups of the Model tab).
    Member(MemberKind, MaterialFamily),
    /// The steel brace tool in one pattern (single, X, K, V or inverted V).
    Brace(crate::bracing::BracePattern),
    /// Show a foundation tool (the Concrete group); it acts on the selection.
    Foundation(Foundation),
    Load,
    /// Open the support displacement dialog (RFC 0008: settlements and rotations of column
    /// bases).
    SupportDisplacement,
    /// Open the load combination settings (NBR 8681 workspace).
    CombinationSettings,
    /// Open the roof wind dialog (RFC 0015 phase 2).
    RoofWind,
    ShowAnalysis,
    /// Checks tab, filtered by design code (`None`: all codes).
    ShowChecks(Option<&'static str>),
    ShowIssues,
    ShowHistory,
    ShowScript,
    ShowProposals,
    ConnectAgent,
    View(View),
    Fit,
    Color(ColorMode),
    ToggleGrid,
    ToggleLoads,
    ToggleLabels,
    /// Switch the 3D view between detailed and schematic connections (RFC 0010 §8).
    ToggleDetail,
    /// Show or hide the reinforcement in the 3D view (RFC 0011 §8).
    ToggleRebar,
    ToggleConnections,
    /// Draw the members as lines (the analysis model) instead of their sections.
    ToggleWireframe,
    /// Show or hide the deformed shape.
    ToggleDeformed,
    Language(Locale),
    Units(UnitSystem),
    Theme(ThemePreference),
    Help,
    /// Open the About window (version, authors, license).
    About,
    SelectSimilar,
    SelectSameKind,
    ClearSelection,
    ZoomSelection,
    Diagram(Diagram),
    Grids,
    ExportReport,
    ExportIfc,
    ExportDxf,
    Solver(app_api::SolverKind),
    Slabs(app_api::SlabModel),
    ThreeD,
    Plan(Id),
    Elevation(Id),
    /// Drawing sheets (RFC 0017): opens one, or makes, numbers and writes them.
    Sheet(Id),
    NewSheet,
    GenerateSheets,
    RenumberSheets,
    /// Title blocks, images and variables.
    SheetLibrary,
    SheetRevision,
    ExportSheets,
    /// Placed on the sheet on screen.
    SheetView(app_api::core_bim::ViewRef),
    SheetDetail,
    SheetTable(app_api::core_bim::SheetTable),
    SheetNote,
    /// An image of the project; `None` brings one from a file.
    SheetImage(Option<String>),
    ToggleSheetColor,
    /// Hide the selected elements from the views (view state, not a model change).
    Hide,
    /// Hide everything except the selection.
    Isolate,
    /// Show every hidden element again.
    ShowAll,
    /// Add the command with this label key to the quick access toolbar, or remove it.
    ToggleQuickAccess(&'static str),
    /// Collapse the ribbon to its tab titles, or expand it again.
    ToggleRibbon,
    /// Open the Type Properties dialog (on the selected member's type).
    TypeProperties,
    /// Give every member without a type one (files from before types existed).
    AssignTypes,
    /// Show the File page (backstage), or leave it.
    FileMenu,
    /// Open the Preferences window.
    Preferences,
    /// Edit the mark of the selected element (F2).
    Rename,
    /// Open the calculation record of the selection's governing check.
    CheckReport,
    /// Bring a panel to the front (opening it if closed).
    ShowPanel(Panel),
    /// Drop the first point of a two-click placement.
    CancelPoint,
    /// Show the panel if hidden, hide it if shown.
    TogglePanel(Panel),
    /// Rearrange the panels (`Layout::Modeling` is the default one).
    Layout(Layout),
    /// The level above / below the current plan (or the 3D view's active level).
    LevelUp,
    LevelDown,
}

/// What a command needs before it can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    Nothing,
    Project,
    Selection,
    /// Something is hidden.
    Hidden,
    /// A plan or an elevation is shown.
    View2D,
    /// A sheet on screen.
    Sheet,
    /// A project with sheets.
    Sheets,
}

/// The app facts that decide availability.
#[derive(Debug, Clone, Copy, Default)]
pub struct Context {
    pub has_project: bool,
    pub selection: usize,
    /// Elements hidden from the views.
    pub hidden: usize,
    /// The central view is a plan or an elevation.
    pub view_2d: bool,
    /// The view is a sheet; the project has sheets.
    pub sheet: bool,
    pub sheets: bool,
}

/// One registered command.
#[derive(Debug, Clone)]
pub struct Spec {
    pub action: Action,
    /// i18n key of the full name ("Place beam…"), used by the palette, menus and tooltips.
    pub label: &'static str,
    pub icon: Option<Icon>,
    /// Shortcuts; the first one is the one shown.
    pub keys: Vec<KeyboardShortcut>,
    pub needs: Needs,
    /// The shortcut also works while a text field has focus (Ctrl+O, Ctrl+K…).
    pub global: bool,
    /// Id of the matching `app_api` command, whose regional aliases the palette also searches.
    pub model_command: Option<&'static str>,
}

impl Spec {
    /// `Ok` when the command can run now, else the i18n key of the reason.
    pub fn available(&self, c: &Context) -> Result<(), &'static str> {
        match self.needs {
            Needs::Nothing => Ok(()),
            Needs::Project if !c.has_project => Err("ui.cmd.need_project"),
            Needs::Selection if !c.has_project => Err("ui.cmd.need_project"),
            Needs::Selection if c.selection == 0 => Err("ui.cmd.need_selection"),
            Needs::Hidden if !c.has_project => Err("ui.cmd.need_project"),
            Needs::Hidden if c.hidden == 0 => Err("ui.cmd.need_hidden"),
            Needs::View2D if !c.has_project => Err("ui.cmd.need_project"),
            Needs::View2D if !c.view_2d => Err("ui.cmd.need_2d"),
            Needs::Sheet | Needs::Sheets if !c.has_project => Err("ui.cmd.need_project"),
            Needs::Sheet if !c.sheet => Err("ui.cmd.need_sheet"),
            Needs::Sheets if !c.sheets => Err("ui.sheet.none"),
            _ => Ok(()),
        }
    }

    pub fn title(&self, l: Locale) -> String {
        app_api::i18n::tr(l, self.label, &[])
    }

    /// Text of the first shortcut, in the platform's notation ("Ctrl+K").
    pub fn shortcut_text(&self, ctx: &egui::Context) -> Option<String> {
        self.keys.first().map(|k| ctx.format_shortcut(k))
    }

    /// Tooltip: name, shortcut and, when disabled, why.
    pub fn tooltip(&self, ctx: &egui::Context, l: Locale, c: &Context) -> String {
        let mut s = self.title(l);
        if let Some(k) = self.shortcut_text(ctx) {
            s.push_str(&format!("   ({k})"));
        }
        if let Err(why) = self.available(c) {
            s.push('\n');
            s.push_str(&app_api::i18n::tr(l, why, &[]));
        }
        s
    }
}

const fn key(k: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::NONE, k)
}
const fn shift(k: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::SHIFT, k)
}
const fn ctrl(k: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::COMMAND, k)
}
const fn ctrl_shift(k: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), k)
}

struct B(Spec);

fn cmd(action: Action, label: &'static str) -> B {
    B(Spec {
        action,
        label,
        icon: None,
        keys: Vec::new(),
        needs: Needs::Project,
        global: false,
        model_command: None,
    })
}

impl B {
    fn icon(mut self, i: Icon) -> Self {
        self.0.icon = Some(i);
        self
    }
    fn keys(mut self, k: &[KeyboardShortcut]) -> Self {
        self.0.keys = k.to_vec();
        self
    }
    fn always(mut self) -> Self {
        self.0.needs = Needs::Nothing;
        self
    }
    fn on_selection(mut self) -> Self {
        self.0.needs = Needs::Selection;
        self
    }
    fn needs(mut self, n: Needs) -> Self {
        self.0.needs = n;
        self
    }
    fn global(mut self) -> Self {
        self.0.global = true;
        self
    }
    fn model(mut self, id: &'static str) -> Self {
        self.0.model_command = Some(id);
        self
    }
}

static REGISTRY: LazyLock<Vec<Spec>> = LazyLock::new(|| {
    use crate::annot2d::NoteTool;
    use Action as A;
    use MaterialFamily as MF;
    use MemberKind as MK;
    use app_api::core_bim::SheetTable;
    [
        // project
        cmd(A::Home, "ui.action.home")
            .icon(Icon::Home)
            .keys(&[ctrl_shift(Key::H)])
            .global(),
        cmd(A::New, "ui.action.new")
            .icon(Icon::New)
            .keys(&[ctrl(Key::N)])
            .always()
            .global(),
        cmd(A::Open, "ui.action.open")
            .icon(Icon::Open)
            .keys(&[ctrl(Key::O)])
            .always()
            .global(),
        cmd(A::Example, "ui.action.example")
            .icon(Icon::Example)
            .always(),
        cmd(A::SaveAs, "ui.action.save_as")
            .icon(Icon::SaveAs)
            .keys(&[ctrl_shift(Key::S)])
            .global(),
        cmd(A::Close, "ui.action.close").icon(Icon::Close),
        cmd(A::Quit, "ui.action.quit").icon(Icon::Quit).always(),
        cmd(A::ExportReport, "ui.cmd.export_report").icon(Icon::Report),
        cmd(A::ExportIfc, "ui.action.export_ifc").icon(Icon::Export),
        cmd(A::ExportDxf, "ui.action.export_dxf").icon(Icon::Export),
        // edit
        cmd(A::Undo, "ui.action.undo")
            .icon(Icon::Undo)
            .keys(&[ctrl(Key::Z)]),
        cmd(A::Redo, "ui.action.redo")
            .icon(Icon::Redo)
            .keys(&[ctrl(Key::Y), ctrl_shift(Key::Z)]),
        cmd(A::Delete, "ui.action.delete")
            .icon(Icon::Delete)
            .keys(&[key(Key::Delete)])
            .on_selection()
            .model("delete_element"),
        cmd(A::Palette, "ui.action.palette")
            .icon(Icon::Search)
            .keys(&[ctrl(Key::K)])
            .always()
            .global(),
        // model
        cmd(A::Level, "ui.action.level")
            .icon(Icon::Level)
            .model("create_level"),
        cmd(A::Grids, "ui.cmd.grids").icon(Icon::Axes),
        cmd(
            A::GridTool(crate::view2d::GridTool::Line),
            "ui.grid.tool.line",
        )
        .icon(Icon::Axes)
        .model("create_grid_curve"),
        cmd(
            A::GridTool(crate::view2d::GridTool::Parallel),
            "ui.grid.tool.parallel",
        )
        .icon(Icon::Axes),
        cmd(
            A::GridTool(crate::view2d::GridTool::Perpendicular),
            "ui.grid.tool.perpendicular",
        )
        .icon(Icon::Axes),
        cmd(
            A::GridTool(crate::view2d::GridTool::Arc),
            "ui.grid.tool.arc",
        )
        .icon(Icon::Axes),
        cmd(A::SectorGrid, "ui.grid.tool.sector").icon(Icon::Axes),
        cmd(A::GridFromDxf, "ui.grid.tool.dxf").icon(Icon::Axes),
        cmd(A::ImportUnderlay, "ui.action.import_underlay")
            .icon(Icon::PlanView)
            .model("create_underlay"),
        cmd(A::Annotate(NoteTool::Dimension), "ui.action.note_dimension")
            .icon(Icon::Dimension)
            .needs(Needs::View2D)
            .model("create_dimension"),
        cmd(A::Annotate(NoteTool::Text), "ui.action.note_text")
            .icon(Icon::Note)
            .needs(Needs::View2D)
            .model("create_text"),
        cmd(A::Annotate(NoteTool::Tag), "ui.action.note_tag")
            .icon(Icon::Labels)
            .needs(Needs::View2D)
            .model("create_tag"),
        cmd(A::Member(MK::Beam, MF::Steel), "ui.action.steel_beam")
            .icon(Icon::SteelBeam)
            .keys(&[key(Key::B)])
            .model("create_member"),
        cmd(A::Member(MK::Column, MF::Steel), "ui.action.steel_column")
            .icon(Icon::SteelColumn)
            .keys(&[key(Key::C)])
            .model("create_member"),
        cmd(A::Member(MK::Brace, MF::Steel), "ui.action.steel_brace")
            .icon(Icon::Brace)
            .keys(&[key(Key::D)])
            .model("create_member"),
        cmd(A::Truss, "ui.action.truss")
            .icon(Icon::Truss)
            .model("create_member"),
        cmd(A::Roof, "ui.action.roof")
            .icon(Icon::Roof)
            .model("create_roof"),
        cmd(A::Member(MK::Beam, MF::Concrete), "ui.action.concrete_beam")
            .icon(Icon::ConcreteBeam)
            .keys(&[shift(Key::B)])
            .model("create_member"),
        cmd(
            A::Member(MK::Column, MF::Concrete),
            "ui.action.concrete_column",
        )
        .icon(Icon::ConcreteColumn)
        .keys(&[shift(Key::C)])
        .model("create_member"),
        cmd(A::Member(MK::Wall, MF::Concrete), "ui.action.concrete_wall")
            .icon(Icon::Wall)
            .keys(&[shift(Key::W)])
            .model("create_wall"),
        cmd(A::Foundation(Foundation::Footing), "ui.action.footing")
            .icon(Icon::Footing)
            .model("create_footing"),
        cmd(
            A::Foundation(Foundation::StripFooting),
            "ui.action.strip_footing",
        )
        .icon(Icon::StripFooting)
        .model("create_strip_footing"),
        cmd(A::Foundation(Foundation::PileCap), "ui.action.pile_cap")
            .icon(Icon::PileCap)
            .model("create_pile_cap"),
        cmd(A::Load, "ui.action.load")
            .icon(Icon::Load)
            .keys(&[key(Key::L)])
            .model("add_member_load"),
        cmd(A::SupportDisplacement, "ui.action.support_displacement")
            .icon(Icon::Load)
            .model("add_imposed_displacement"),
        cmd(A::Building, "ui.action.building")
            .icon(Icon::Building)
            .model("set_building"),
        cmd(A::CombinationSettings, "ui.action.combination_settings")
            .icon(Icon::Combinations)
            .model("set_combination_settings"),
        cmd(A::RoofWind, "ui.action.roof_wind")
            .icon(Icon::Roof)
            .model("generate_roof_wind"),
        // drawing sheets
        cmd(A::NewSheet, "ui.action.sheet_new")
            .icon(Icon::Sheet)
            .model("create_sheet"),
        cmd(A::GenerateSheets, "ui.action.sheet_generate")
            .icon(Icon::Sheet)
            .model("generate_sheets"),
        cmd(A::RenumberSheets, "ui.action.sheet_renumber")
            .icon(Icon::Sheet)
            .needs(Needs::Sheets)
            .model("renumber_sheets"),
        cmd(A::SheetLibrary, "ui.action.sheet_library")
            .icon(Icon::TitleBlock)
            .model("import_title_block"),
        cmd(A::SheetRevision, "ui.action.sheet_revision")
            .icon(Icon::Revision)
            .needs(Needs::Sheets)
            .model("add_sheet_revision"),
        cmd(A::ExportSheets, "ui.action.sheet_export")
            .icon(Icon::Export)
            .keys(&[ctrl(Key::P)])
            .needs(Needs::Sheets),
        cmd(A::SheetDetail, "ui.action.sheet_detail")
            .icon(Icon::Beam)
            .needs(Needs::Sheet)
            .model("place_on_sheet"),
        cmd(
            A::SheetTable(SheetTable::BendingSchedule),
            "ui.action.sheet_bending",
        )
        .icon(Icon::Table)
        .needs(Needs::Sheet)
        .model("place_on_sheet"),
        cmd(
            A::SheetTable(SheetTable::MaterialList),
            "ui.action.sheet_materials",
        )
        .icon(Icon::Table)
        .needs(Needs::Sheet)
        .model("place_on_sheet"),
        cmd(
            A::SheetTable(SheetTable::SheetIndex),
            "ui.action.sheet_index",
        )
        .icon(Icon::Table)
        .needs(Needs::Sheet)
        .model("place_on_sheet"),
        cmd(A::SheetNote, "ui.action.sheet_note")
            .icon(Icon::Note)
            .needs(Needs::Sheet)
            .model("place_on_sheet"),
        cmd(A::SheetImage(None), "ui.action.sheet_image")
            .icon(Icon::Image)
            .needs(Needs::Sheet)
            .model("import_image"),
        cmd(A::ToggleSheetColor, "ui.action.sheet_color").icon(Icon::Theme),
        // selection
        cmd(A::SelectSimilar, "ui.cmd.select_similar")
            .icon(Icon::SelectSimilar)
            .on_selection(),
        cmd(A::SelectSameKind, "ui.cmd.select_kind")
            .icon(Icon::SelectSimilar)
            .on_selection(),
        cmd(A::ClearSelection, "ui.cmd.select_clear")
            .icon(Icon::SelectClear)
            .on_selection(),
        cmd(A::ZoomSelection, "ui.cmd.zoom_selection")
            .icon(Icon::ZoomFit)
            .keys(&[key(Key::Z)])
            .on_selection(),
        cmd(A::Isolate, "ui.cmd.isolate")
            .icon(Icon::SelectSimilar)
            .keys(&[key(Key::I)])
            .on_selection(),
        cmd(A::Hide, "ui.cmd.hide")
            .icon(Icon::SelectClear)
            .keys(&[key(Key::H)])
            .on_selection(),
        cmd(A::ShowAll, "ui.cmd.show_all")
            .icon(Icon::ZoomFit)
            .keys(&[KeyboardShortcut::new(Modifiers::ALT, Key::H)])
            .needs(Needs::Hidden),
        cmd(A::Rename, "ui.cmd.rename")
            .keys(&[key(Key::F2)])
            .on_selection(),
        cmd(A::CheckReport, "ui.menu.check_report")
            .icon(Icon::Report)
            .on_selection(),
        // analysis and results
        cmd(A::Diagram(Diagram::Moment), "ui.cmd.diagram_moment").icon(Icon::DiagramMoment),
        cmd(A::Diagram(Diagram::Shear), "ui.cmd.diagram_shear").icon(Icon::DiagramShear),
        cmd(A::Diagram(Diagram::Axial), "ui.cmd.diagram_axial").icon(Icon::DiagramAxial),
        cmd(A::ToggleDeformed, "ui.cmd.toggle_deformed").icon(Icon::Deformed),
        cmd(A::Color(ColorMode::Utilization), "ui.cmd.color_utilization").icon(Icon::Utilization),
        cmd(A::Color(ColorMode::Material), "ui.cmd.color_material").icon(Icon::Material),
        // collaborate
        cmd(A::ConnectAgent, "ui.cmd.connect")
            .icon(Icon::Connect)
            .always(),
        // view
        cmd(A::ThreeD, "ui.cmd.view_3d").icon(Icon::ViewIso),
        cmd(A::View(View::Iso), "ui.cmd.view_iso").icon(Icon::ViewIso),
        cmd(A::View(View::Top), "ui.cmd.view_top").icon(Icon::ViewTop),
        cmd(A::View(View::Front), "ui.cmd.view_front").icon(Icon::ViewFront),
        cmd(A::View(View::Side), "ui.cmd.view_side").icon(Icon::ViewSide),
        cmd(A::Fit, "ui.cmd.fit")
            .icon(Icon::ZoomFit)
            .keys(&[key(Key::F)]),
        cmd(A::LevelUp, "ui.cmd.level_up").keys(&[key(Key::PageUp)]),
        cmd(A::LevelDown, "ui.cmd.level_down").keys(&[key(Key::PageDown)]),
        cmd(A::ToggleWireframe, "ui.cmd.toggle_wireframe")
            .icon(Icon::Wireframe)
            .keys(&[key(Key::W)]),
        cmd(A::ToggleGrid, "ui.cmd.toggle_grid").icon(Icon::Grid),
        cmd(A::ToggleLoads, "ui.cmd.toggle_loads").icon(Icon::Load),
        cmd(A::ToggleLabels, "ui.cmd.toggle_labels").icon(Icon::Labels),
        cmd(A::ToggleDetail, "ui.cmd.toggle_detail").icon(Icon::Labels),
        cmd(A::ToggleRebar, "ui.cmd.toggle_rebar").icon(Icon::Labels),
        cmd(A::ToggleConnections, "ui.cmd.toggle_connections").icon(Icon::Labels),
        // preferences
        cmd(A::Theme(ThemePreference::Dark), "ui.cmd.theme_dark")
            .icon(Icon::Theme)
            .always(),
        cmd(A::Theme(ThemePreference::Light), "ui.cmd.theme_light")
            .icon(Icon::Theme)
            .always(),
        cmd(A::Theme(ThemePreference::System), "ui.cmd.theme_system")
            .icon(Icon::Theme)
            .always(),
        cmd(A::Language(Locale::PtBr), "ui.cmd.lang_pt")
            .icon(Icon::Language)
            .always(),
        cmd(A::Language(Locale::EnUs), "ui.cmd.lang_en")
            .icon(Icon::Language)
            .always(),
        cmd(A::Units(UnitSystem::SiKn), "ui.cmd.units_si")
            .icon(Icon::Units)
            .always(),
        cmd(A::Units(UnitSystem::MksTf), "ui.cmd.units_mks")
            .icon(Icon::Units)
            .always(),
        cmd(A::Units(UnitSystem::Imperial), "ui.cmd.units_imperial")
            .icon(Icon::Units)
            .always(),
        cmd(A::TypeProperties, "ui.cmd.type_properties").icon(Icon::Material),
        cmd(A::AssignTypes, "ui.cmd.assign_types").icon(Icon::Material),
        cmd(A::Preferences, "ui.cmd.preferences")
            .icon(Icon::Settings)
            .keys(&[ctrl(Key::Comma)])
            .always()
            .global(),
        cmd(A::ToggleRibbon, "ui.cmd.toggle_ribbon")
            .keys(&[ctrl(Key::F1)])
            .always()
            .global(),
        cmd(A::Help, "ui.cmd.help")
            .icon(Icon::Help)
            .keys(&[key(Key::F1), ctrl(Key::Slash)])
            .always()
            .global(),
        cmd(A::About, "ui.cmd.about")
            .icon(Icon::Info)
            .always()
            .global(),
    ]
    .into_iter()
    .chain(panel_commands())
    .map(|b| b.0)
    .collect()
});

const PANEL_KEYS: [Key; 9] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];

/// Show/hide each panel (Ctrl+1…8), the named layouts and "Restore default layout".
fn panel_commands() -> Vec<B> {
    let mut v: Vec<B> = Panel::TOGGLABLE
        .into_iter()
        .zip(PANEL_KEYS)
        .map(|(p, k)| {
            cmd(Action::TogglePanel(p), toggle_label(p))
                .icon(p.icon())
                .keys(&[ctrl(k)])
                .global()
        })
        .collect();
    v.push(cmd(Action::Layout(Layout::Modeling), "ui.layout.reset").icon(Icon::Panels));
    v.extend(
        [Layout::Analysis, Layout::Review]
            .into_iter()
            .map(|l| cmd(Action::Layout(l), l.label()).icon(Icon::Panels)),
    );
    v
}

fn toggle_label(p: Panel) -> &'static str {
    match p {
        Panel::Navigator => "ui.cmd.panel.navigator",
        Panel::Views => "ui.cmd.panel.views",
        Panel::Properties => "ui.cmd.panel.properties",
        Panel::Checks => "ui.cmd.panel.checks",
        Panel::Analysis => "ui.cmd.panel.analysis",
        Panel::Issues => "ui.cmd.panel.issues",
        Panel::History => "ui.cmd.panel.history",
        Panel::Proposals => "ui.cmd.panel.proposals",
        Panel::Components => "ui.cmd.panel.components",
        Panel::Script => "ui.cmd.panel.script",
        Panel::Viewport => "ui.panel.viewport",
    }
}

/// The registered command whose label key is `key` (quick access toolbar entries are saved
/// by label key).
pub fn by_label(key: &str) -> Option<&'static Spec> {
    // entries saved before the Steel and Concrete tabs named the generic member commands
    let key = match key.strip_prefix("ui.action.") {
        Some("beam") => "ui.action.steel_beam",
        Some("column") => "ui.action.steel_column",
        Some("brace") => "ui.action.steel_brace",
        _ => key,
    };
    REGISTRY.iter().find(|s| s.label == key)
}

/// Every registered command, in a stable order (the palette's order for an empty query).
pub fn all() -> &'static [Spec] {
    &REGISTRY
}

/// The registered command for an action, if any.
pub fn get(a: &Action) -> Option<&'static Spec> {
    REGISTRY.iter().find(|s| &s.action == a)
}

/// Palette search: by localized name, by the English name (so either language works), and by
/// the regional aliases of the matching model command ("viga", "lançar"…). Commands that can
/// run now come first.
pub fn search(query: &str, l: Locale, c: &Context) -> Vec<&'static Spec> {
    let q = query.trim().to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    let mut hits: Vec<(usize, &'static Spec)> = REGISTRY
        .iter()
        .filter_map(|s| {
            if words.is_empty() {
                return Some((0, s));
            }
            let title = s.title(l).to_lowercase();
            let en = app_api::i18n::tr(Locale::EnUs, s.label, &[]).to_lowercase();
            let aliases: Vec<&str> = s
                .model_command
                .and_then(|id| app_api::COMMANDS.iter().find(|c| c.id == id))
                .map(|c| c.aliases.to_vec())
                .unwrap_or_default();
            let hay = format!("{title} {en} {}", aliases.join(" "));
            if !words.iter().all(|w| hay.contains(w)) {
                return None;
            }
            // rank: title starts with the query, then a word of the title does, then any match
            let rank = if title.starts_with(&q) {
                0
            } else if title.split_whitespace().any(|t| t.starts_with(words[0])) {
                1
            } else {
                2
            };
            Some((rank, s))
        })
        .collect();
    hits.sort_by_key(|(rank, s)| (s.available(c).is_err(), *rank));
    hits.into_iter().map(|(_, s)| s).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_label_is_translated() {
        for s in all() {
            for l in Locale::ALL {
                assert_ne!(
                    app_api::i18n::tr(l, s.label, &[]),
                    s.label,
                    "missing {} in {}",
                    s.label,
                    l.tag()
                );
            }
        }
    }

    #[test]
    fn labels_identify_commands() {
        for s in all() {
            assert_eq!(by_label(s.label).map(|x| &x.action), Some(&s.action));
        }
    }

    #[test]
    fn shortcuts_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for s in all() {
            for k in &s.keys {
                assert!(seen.insert((k.modifiers, k.logical_key)), "{:?}", s.action);
            }
        }
    }

    #[test]
    fn actions_are_registered_once() {
        for (i, a) in all().iter().enumerate() {
            assert!(
                all()[i + 1..].iter().all(|b| b.action != a.action),
                "{:?}",
                a.action
            );
        }
    }

    #[test]
    fn search_finds_regional_aliases_in_both_languages() {
        let c = Context {
            has_project: true,
            ..Context::default()
        };
        for (q, l) in [
            ("viga", Locale::PtBr),
            ("beam", Locale::PtBr),
            ("beam", Locale::EnUs),
        ] {
            let r = search(q, l, &c);
            assert!(
                r.iter()
                    .any(|s| s.action == Action::Member(MemberKind::Beam, MaterialFamily::Steel)),
                "query {q} in {}",
                l.tag()
            );
        }
    }

    #[test]
    fn availability_explains_why() {
        let none = Context::default();
        assert_eq!(
            get(&Action::Delete).unwrap().available(&none),
            Err("ui.cmd.need_project")
        );
        let open = Context {
            has_project: true,
            ..Context::default()
        };
        assert_eq!(
            get(&Action::Delete).unwrap().available(&open),
            Err("ui.cmd.need_selection")
        );
        assert!(get(&Action::Open).unwrap().available(&none).is_ok());
        let tag = get(&Action::Annotate(crate::annot2d::NoteTool::Tag)).unwrap();
        assert_eq!(tag.available(&open), Err("ui.cmd.need_2d"));
        let plan = Context {
            view_2d: true,
            ..open
        };
        assert!(tag.available(&plan).is_ok());
    }
}
