//! `stcad` — the StructureCraft CLI. A thin adapter over `app-api`.
//!
//! Conventions: command-line inputs in m and kN/m (the most common in practice);
//! command files (`apply`) and MCP in pure SI (m, N/m). `--json` on any
//! subcommand for pipelines; stable exit codes for CI:
//! 0 ok · 1 error · 3 check failed (`check --fail-on-error`).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use app_api::core_bim::{MemberKind, Origin, SectionRef};
use app_api::i18n::{self, Formatter, Locale, UnitSystem};
use app_api::{AgentMode, ApiError, CheckStatus, Command, ExecContext, Session, report};
use clap::{Parser, Subcommand, ValueEnum};

// First, so that its `println!` and the like replace the standard ones in every module.
#[macro_use]
mod output;

mod buckling;
mod env;
mod modal;
mod plugin;
mod script;
mod sheet;
mod truss;

#[derive(Parser)]
#[command(
    name = "stcad",
    version,
    about = "StructureCraft — BIM structural modeling, analysis and design"
)]
struct Cli {
    /// Output language (pt-BR, en-US). Default: the project's language.
    #[arg(long, global = true, env = "STCAD_LANG")]
    lang: Option<String>,
    /// Display units: si | mks | imperial.
    #[arg(long, global = true, default_value = "si")]
    units: String,
    /// Structured JSON output.
    #[arg(long, global = true)]
    json: bool,
    /// Solver: frame (3D frame, fixed bases; default), frame-pinned, frame-pdelta and
    /// frame-pinned-pdelta (second order), simple (didactic).
    #[arg(long, global = true, default_value = "frame")]
    solver: String,
    /// How slabs are analysed: grillage (strips; default) or shell (plate elements).
    #[arg(long, global = true, default_value = "grillage")]
    slabs: String,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Creates a new project (.stcad; the extension is added if missing).
    New {
        file: PathBuf,
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "en-US")]
        locale: String,
        /// The environment (see `stcad env list`; older ids are accepted too). Default: the
        /// first of the list.
        #[arg(long, conflicts_with = "template")]
        workspace: Option<String>,
        /// Office template: start from this project's settings (workspace, member types, load
        /// cases, combinations) without its geometry.
        #[arg(long)]
        template: Option<PathBuf>,
    },
    /// Lists the regional workspaces (design codes, combinations, units, catalogs); the same
    /// as `stcad env list`.
    Workspaces,
    /// The environments the workspaces are built from (RFC 0014): list, show, validate, new.
    #[command(subcommand)]
    Env(env::EnvCmd),
    /// A project's environment (`stcad project env update FILE --to ID`).
    #[command(subcommand)]
    Project(env::ProjectCmd),
    /// Exports IFC4 (physical model), DXF (a plan or an elevation) or a plugin's format
    /// (chosen by the extension, or with --exporter).
    Export {
        file: PathBuf,
        /// Output file: .ifc, .dxf or an extension a plugin exporter writes
        out: PathBuf,
        /// A plugin exporter, `<package>:<exporter>` (`stcad plugin list` shows them).
        #[arg(long)]
        exporter: Option<String>,
        /// DXF plan of a level (name).
        #[arg(long)]
        plan: Option<String>,
        /// DXF elevation along a grid line (name).
        #[arg(long)]
        elevation: Option<String>,
    },
    /// Prints the JSON Schema of the commands accepted by `apply` and MCP `propose_changes`.
    Schema,
    /// Runs the reference benchmarks (models with known results and their sources).
    /// Exits with code 4 when one fails.
    Bench {
        #[arg(default_value = "benchmarks")]
        dir: PathBuf,
    },
    /// Model summary (revision, levels, counts, proposals, last change).
    Info {
        file: PathBuf,
    },
    /// Imports an IFC file (storeys, beams, columns, members with I or rectangle profiles,
    /// slabs) into a project as one transaction; what cannot be mapped is listed.
    Import {
        file: PathBuf,
        ifc: PathBuf,
        /// Plan and validate only; print the diff without changing the file.
        #[arg(long)]
        dry_run: bool,
    },
    /// Designs the reinforcement of every concrete beam, column, wall, slab, footing, strip footing
    /// and pile cap with a concrete code (lightest bars that pass its checks) and applies it as one
    /// transaction.
    Design {
        file: PathBuf,
        #[arg(long)]
        code: String,
        /// Plan and validate only; print the diff without changing the file.
        #[arg(long)]
        dry_run: bool,
    },
    /// Bar schedule: marks, diameters, counts, lengths and mass of every element's bars.
    Schedule {
        file: PathBuf,
    },
    /// Bending schedule (RFC 0011 §9): one mark per identical bar of the project (or per
    /// element), with its shape code, dimensions, count, cut length, mass and the elements it
    /// goes in; with --summary the steel by grade and diameter and the stock bars to buy.
    Bars {
        file: PathBuf,
        /// Only this element's marks (mark, UUID or prefix).
        #[arg(long)]
        element: Option<String>,
        /// text, csv, html or dxf (a sheet of the shapes' sketches).
        #[arg(long, default_value = "text")]
        format: String,
        /// Add the steel summary by grade and diameter.
        #[arg(long)]
        summary: bool,
        /// Waste allowance on the summary's mass (%).
        #[arg(long, default_value_t = 0.0)]
        waste: f64,
        /// Marks restart in each element, whatever the project's setting.
        #[arg(long)]
        per_element: bool,
        /// Write to this file instead of the terminal.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Detail drawing of one element as DXF: reinforcement of a concrete beam, column, slab or
    /// footing, or the shop drawing of a steel member (with its holes) or connection plate.
    Drawing {
        file: PathBuf,
        /// Element mark, UUID or prefix.
        element: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Drawing sheets (RFC 0017): lists them, or writes them as PDF or DXF. They are made with
    /// `stcad apply` (create_sheet, place_on_sheet, generate_sheets…).
    #[command(subcommand)]
    Sheet(sheet::SheetCmd),
    /// Merges another copy of the project into this one: brings in its transactions (author,
    /// proposer and intent kept) and lists those that touch entities changed here too, which
    /// are skipped unless --prefer theirs. Exits with 6 when there are conflicts.
    Merge {
        file: PathBuf,
        theirs: PathBuf,
        /// ours (default: skip conflicting transactions) | theirs (apply them over local changes)
        #[arg(long, default_value = "ours")]
        prefer: String,
    },
    /// Material list: steel by profile, concrete by class, reinforcement by diameter,
    /// connection plates and bolts (net quantities).
    Bom {
        file: PathBuf,
    },
    /// Clashes within the structure: elements whose solids share space when they should not.
    Clash {
        file: PathBuf,
        /// Overlaps no deeper than this are contacts (mm)
        #[arg(long, default_value_t = app_api::clash::DEFAULT_TOLERANCE * 1e3)]
        tolerance: f64,
        /// Exits with code 3 when there are clashes (CI)
        #[arg(long)]
        fail_on_error: bool,
    },
    /// Lists elements.
    Ls {
        file: PathBuf,
    },
    #[command(subcommand)]
    Level(LevelCmd),
    /// Structural grid (axes).
    #[command(subcommand)]
    Grid(GridCmd),
    #[command(subcommand)]
    Member(MemberCmd),
    #[command(subcommand)]
    Load(LoadCmd),
    /// Load combinations (RFC 0007): shows the project's combination settings, its load cases
    /// with their NBR 8681 categories and the combinations generated; the options change the
    /// settings first (the others keep their value).
    Combinations {
        file: PathBuf,
        /// separated (γ per category, NBR 8681 Tables 1 and 4; the default) | grouped (one γ
        /// for the permanent actions and one for the variable ones, Tables 2 and 5).
        #[arg(long)]
        approach: Option<String>,
        /// Twins with favourable permanent actions: auto (when a reversing action leads) | all.
        #[arg(long)]
        favourable_twins: Option<String>,
        /// Special (ELU-ESP) combinations even without a construction case: true | false.
        #[arg(long)]
        special: Option<bool>,
        /// ψ0,ef of the companions in special combinations: psi0 | psi2 (the leading action
        /// lasts a very short time).
        #[arg(long)]
        special_companions: Option<String>,
        /// ψ0,ef of the companions in exceptional combinations: psi2 (explosion, impact) |
        /// psi0 | fire (0.7·ψ2).
        #[arg(long)]
        exceptional_companions: Option<String>,
    },
    /// Detailing settings (RFC 0010, 0011): shows the bolt system, the default bolt and anchor
    /// rod, the level of detail, the detailing table and the concrete detailing in effect; the
    /// options change them first ("default" returns one to the workspace's).
    Detailing {
        file: PathBuf,
        /// inch | metric | default.
        #[arg(long)]
        bolt_system: Option<String>,
        /// Default structural bolt standard ("ASTM A325") | default.
        #[arg(long)]
        bolt: Option<String>,
        /// Default anchor rod standard ("F1554 Gr36") | default.
        #[arg(long)]
        anchor: Option<String>,
        /// schematic | detailed.
        #[arg(long)]
        level_of_detail: Option<String>,
        /// Concrete detailing keys to change, as JSON (`null` returns one to its default):
        /// '{"marks": "per_element", "slab_top_bars": {"rule": "fixed", "length": 1.5}}'.
        #[arg(long)]
        concrete: Option<String>,
    },
    /// The building (RFC 0013): shows its settings (project data, structural system, material
    /// classes, durability, actions, design criteria, fabrication); the options set it up or
    /// change it first.
    Building {
        file: PathBuf,
        /// Renames the project.
        #[arg(long)]
        name: Option<String>,
        /// Settings to change, as a JSON merge patch (`null` clears one):
        /// '{"identification": {"client": "ACME"}, "criteria": {"floor_deflection": 350}}'.
        #[arg(long)]
        set: Option<String>,
        /// Sets the building up with the workspace's suggested settings (when it has none).
        #[arg(long)]
        init: bool,
    },
    /// Isolated footings under columns.
    #[command(subcommand)]
    Footing(FootingCmd),
    /// Structural concrete walls, analysed as equivalent columns.
    #[command(subcommand)]
    Wall(WallCmd),
    /// Strip footings under walls and columns.
    #[command(subcommand)]
    StripFooting(StripFootingCmd),
    /// Pile caps with their piles under columns.
    #[command(subcommand)]
    PileCap(PileCapCmd),
    /// Concrete slabs analysed by the grillage analogy.
    #[command(subcommand)]
    Slab(SlabCmd),
    /// Steel connections (shear tab, end plate, base plate) checked with the steel code.
    #[command(subcommand)]
    Connection(ConnectionCmd),
    /// Applies a JSON command file (same contract as MCP). SI units.
    Apply {
        file: PathBuf,
        commands: PathBuf,
        #[arg(long, default_value = "batch apply")]
        intent: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// Geometric/referential consistency.
    Validate {
        file: PathBuf,
    },
    /// Structural analysis (all combinations).
    Analyze {
        file: PathBuf,
    },
    /// Modal analysis of the 3D frame (periods, frequencies, mass participation); with
    /// --spectrum, a response spectrum analysis (NBR 15421, Eurocode 8, ASCE 7 or a table)
    /// combined with CQC or SRSS. Exit status 1 when no mode is found.
    Modal(modal::ModalArgs),
    /// Linear buckling of the 3D frame: the factors by which the loads of each ultimate
    /// combination would have to grow to reach the elastic critical load, and where the structure
    /// buckles. Flexural buckling only, with the gross stiffness. Exit status 1 when it cannot run.
    Buckling(buckling::BucklingArgs),
    /// Design code checks.
    Check {
        file: PathBuf,
        /// One code of the environment (nbr8800); without it, each code checks its own members.
        #[arg(long)]
        code: Option<String>,
        /// Exits with code 3 if any check fails (CI).
        #[arg(long)]
        fail_on_error: bool,
        /// Prints the calculation record of one element's checks (mark or id).
        #[arg(long)]
        explain: Option<String>,
    },
    /// Writes an HTML design report (summary + calculation records) for every code.
    Report {
        file: PathBuf,
        /// Output file (.html).
        #[arg(long, required_unless_present = "verify")]
        out: Option<PathBuf>,
        /// Checks that a report was computed from this project as it is now (same model
        /// fingerprint); exits with 5 when it was not.
        #[arg(long, conflicts_with = "out")]
        verify: Option<PathBuf>,
    },
    /// Audit journal (author, origin, intent).
    Log {
        file: PathBuf,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    Undo {
        file: PathBuf,
    },
    Redo {
        file: PathBuf,
    },
    /// Pending proposals (usually created by agents via MCP).
    #[command(subcommand)]
    Proposal(ProposalCmd),
    /// The sections, steel grades, concrete classes, rebar, plates and bolts an environment
    /// offers.
    Catalog {
        /// The environment (or a project's workspace id); the first one when not given.
        #[arg(long = "env", value_name = "ID")]
        env: Option<String>,
        /// Loads a catalog file (shapes or plate series) with the same parser and checks the
        /// application uses (format, positive values, properties against dimensions) and
        /// prints a summary; fails on the first bad row.
        #[arg(long, value_name = "FILE")]
        check: Option<PathBuf>,
    },
    /// Starts the MCP server (stdio) on a model. When the structurecraft app hosts agents for
    /// this project, relays to it instead, so the app stays the only writer.
    Mcp {
        file: PathBuf,
        /// read-only | propose | autonomous
        #[arg(long, default_value = "propose")]
        mode: String,
    },
    /// Localization tools.
    #[command(subcommand)]
    I18n(I18nCmd),
    /// Plugins: packages that add design codes, catalogs, components, generators and exporters.
    #[command(subcommand)]
    Plugin(plugin::PluginCmd),
    /// Python scripts on a project, with the embedded interpreter (`import structurecraft`).
    #[command(subcommand)]
    Script(script::ScriptCmd),
    /// Nonlinear truss analysis with path following (large displacements, plasticity) on a
    /// standalone JSON model.
    #[command(subcommand)]
    Truss(truss::TrussCmd),
}

#[derive(Subcommand)]
enum LevelCmd {
    Add {
        file: PathBuf,
        #[arg(long)]
        name: String,
        /// Elevation (m).
        #[arg(long)]
        elevation: f64,
    },
    /// Renames a level, moves it (`--elevation`, m) or sets the height up to the next level
    /// (`--height`, m; the levels above move). What lies on a level that moves goes with it.
    Set {
        file: PathBuf,
        /// Level name or id.
        level: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        elevation: Option<f64>,
        #[arg(long)]
        height: Option<f64>,
    },
    /// Deletes a level (refused while elements use it).
    Rm {
        file: PathBuf,
        /// Level name or id.
        level: String,
    },
}

#[derive(Subcommand)]
enum GridCmd {
    /// Adds grid lines from spacing text: the first number is the start, then spacings;
    /// `n*s` repeats. X lines are numbered (1, 2…), Y lines lettered (A, B…).
    /// Example: `stcad grid add obra.stcad --x "0 3*6" --y "0 5 5"` (m).
    Add {
        file: PathBuf,
        #[arg(long, default_value = "")]
        x: String,
        #[arg(long, default_value = "")]
        y: String,
        /// Plan and validate only; print the diff without changing the file.
        #[arg(long)]
        dry_run: bool,
    },
    /// Lists grid lines.
    Ls { file: PathBuf },
    /// Deletes a grid line by name ("A", "3").
    Rm { file: PathBuf, grid: String },
}

/// "x,y" → [x, y].
fn xy(s: &str) -> Result<[f64; 2], String> {
    let v: Vec<f64> = s
        .split(',')
        .map(|t| {
            t.trim()
                .parse::<f64>()
                .map_err(|_| format!("bad number in '{s}'"))
        })
        .collect::<Result<_, _>>()?;
    match v.as_slice() {
        [x, y] => Ok([*x, *y]),
        _ => Err(format!("expected x,y, got '{s}'")),
    }
}

#[derive(Subcommand)]
enum WallCmd {
    /// Adds a wall along its base line: `--from 0,0 --to 4,0 --base 0 --top 3 --t 0.2` (m).
    Add {
        file: PathBuf,
        #[arg(long, value_parser = xy, allow_hyphen_values = true)]
        from: [f64; 2],
        #[arg(long, value_parser = xy, allow_hyphen_values = true)]
        to: [f64; 2],
        #[arg(long, allow_hyphen_values = true)]
        base: f64,
        #[arg(long, allow_hyphen_values = true)]
        top: f64,
        /// Thickness (m).
        #[arg(long)]
        t: f64,
        #[arg(long)]
        material: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        level: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum StripFootingCmd {
    /// Adds a strip footing: `--from -0.5,0 --to 4.5,0 --z 0 --b 0.8 --h 0.4` (m), `--soil 200`
    /// (kPa, allowable).
    Add {
        file: PathBuf,
        #[arg(long, value_parser = xy, allow_hyphen_values = true)]
        from: [f64; 2],
        #[arg(long, value_parser = xy, allow_hyphen_values = true)]
        to: [f64; 2],
        /// Elevation of its top (m).
        #[arg(long, allow_hyphen_values = true)]
        z: f64,
        #[arg(long)]
        b: f64,
        #[arg(long)]
        h: f64,
        #[arg(long)]
        material: String,
        /// Allowable soil pressure (kPa).
        #[arg(long)]
        soil: f64,
        /// Coefficient of friction with the soil, for the sliding check (0.5).
        #[arg(long)]
        friction: Option<f64>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        level: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum PileCapCmd {
    /// Adds a pile cap under a column with its piles: `--b 1.6 --l 0.6 --h 0.7` (m),
    /// `--pile -0.5,0 --pile 0.5,0` (centres from the column, m), `--diameter 0.4 --length 12`
    /// (m), `--capacity 600` (kN, allowable per pile).
    Add {
        file: PathBuf,
        #[arg(long)]
        column: String,
        #[arg(long)]
        b: f64,
        #[arg(long)]
        l: f64,
        #[arg(long)]
        h: f64,
        #[arg(long)]
        material: String,
        #[arg(long = "pile", value_parser = xy, required = true, allow_hyphen_values = true)]
        piles: Vec<[f64; 2]>,
        #[arg(long)]
        diameter: f64,
        #[arg(long)]
        length: f64,
        /// Allowable service load per pile (kN).
        #[arg(long)]
        capacity: f64,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum FootingCmd {
    /// Adds a footing under a column: `--b 1.6 --l 1.6 --h 0.5` (m), `--soil 200` (kPa, allowable).
    Add {
        file: PathBuf,
        #[arg(long)]
        column: String,
        #[arg(long)]
        b: f64,
        #[arg(long)]
        l: f64,
        #[arg(long)]
        h: f64,
        #[arg(long)]
        material: String,
        /// Allowable soil pressure (kPa).
        #[arg(long)]
        soil: f64,
        /// Coefficient of friction with the soil, for the sliding check (0.5).
        #[arg(long)]
        friction: Option<f64>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum SlabCmd {
    /// Adds a slab at a level. `--outline "0,0 5,0 5,4 0,4"` (m, plan points).
    Add {
        file: PathBuf,
        #[arg(long)]
        level: String,
        #[arg(long)]
        outline: String,
        /// Thickness (m).
        #[arg(long)]
        thickness: f64,
        #[arg(long)]
        material: String,
        #[arg(long)]
        name: Option<String>,
        /// Area loads per case in kPa, e.g. "G=1.5 Q=2".
        #[arg(long, default_value = "")]
        loads: String,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum ConnectionCmd {
    /// Adds a connection on the end of a member. `--spec` is the template JSON, e.g.
    /// '{"template":"base_plate","plate_thickness":0.025,"b":0.35,"l":0.40,
    ///   "anchors":{"bolt":{"standard":"F1554 Gr36","diameter":0.019},"rows":2,"cols":2,
    ///   "pitch":0.30,"gauge":0.25}}' (SI units). The first member is the supported one.
    Add {
        file: PathBuf,
        /// Supported member first, then the members it connects to: "SB1,SC2".
        #[arg(long)]
        members: String,
        /// Plate steel grade.
        #[arg(long)]
        material: String,
        #[arg(long)]
        spec: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Lists connections.
    Ls { file: PathBuf },
    /// Shows a connection's values, marking those that follow the supported member (RFC 0019).
    Show {
        file: PathBuf,
        /// Connection mark, UUID or prefix.
        connection: String,
    },
    /// Changes a connection in place. `--params` is merged into its values (JSON Merge Patch):
    /// a number fixes a value, "auto" makes it follow the beam again, e.g.
    /// '{"bolts":{"rows":4},"plate_thickness":"auto"}' (SI units).
    Set {
        file: PathBuf,
        connection: String,
        #[arg(long)]
        params: String,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum KindArg {
    Beam,
    Column,
    Brace,
}

#[derive(Subcommand)]
enum MemberCmd {
    /// Places a member. Section: "W250x25.3" (steel) or "20x50" in cm (concrete).
    Add {
        file: PathBuf,
        #[arg(long, value_enum)]
        kind: KindArg,
        /// "x,y,z" in m (or "x;y;z" with a decimal comma).
        #[arg(long)]
        from: String,
        #[arg(long)]
        to: String,
        #[arg(long)]
        material: String,
        #[arg(long)]
        section: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        level: Option<String>,
        /// Section rotation about the member axis (degrees).
        #[arg(long, default_value_t = 0.0)]
        rotation: f64,
        /// Pinned ends (both moments released at both ends).
        #[arg(long)]
        pinned: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Rotates a member's section about its axis (degrees).
    Rotate {
        file: PathBuf,
        element: String,
        degrees: f64,
    },
    /// Sets end releases: rigid | pinned | pinned-start | pinned-end.
    Release {
        file: PathBuf,
        element: String,
        mode: String,
    },
    /// Moves a member's end points ("x,y,z" in m).
    Move {
        file: PathBuf,
        element: String,
        #[arg(long)]
        from: String,
        #[arg(long)]
        to: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// Changes an element's section (by mark or id).
    SetSection {
        file: PathBuf,
        element: String,
        section: String,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum LoadCmd {
    /// Load on a member (RFC 0008): uniform (kN/m, the default), point (kN at --a), moment
    /// (kN·m at --a, about --dir) or trapezoidal (kN/m from --q at --a to --q2 at --b). Positions
    /// in m from the member's i end (the start of beams, the base of columns).
    Add {
        file: PathBuf,
        #[arg(long)]
        element: String,
        #[arg(long, default_value = "Q")]
        case: String,
        /// uniform | point | moment | trapezoidal
        #[arg(long, default_value = "uniform")]
        kind: String,
        /// kN/m (uniform, trapezoidal at a), kN (point) or kN·m (moment).
        #[arg(long, allow_hyphen_values = true)]
        q: f64,
        #[arg(long)]
        a: Option<f64>,
        #[arg(long)]
        b: Option<f64>,
        /// Trapezoidal: the value at b (default --q).
        #[arg(long, allow_hyphen_values = true)]
        q2: Option<f64>,
        /// gravity | x | y | z | local-x | local-y | local-z. For forces `z` still means gravity
        /// (deprecated: use `gravity`, or `gravity` with a negative value for an upward load);
        /// for moments it is the +Z axis.
        #[arg(long, default_value = "gravity")]
        dir: String,
        /// Global distributed load per unit length of the member's projection (per horizontal
        /// length for gravity), e.g. snow on a rafter.
        #[arg(long)]
        projected: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Temperature load on a member (RFC 0008), in K: a uniform change (positive warming) and
    /// the differences across the section's depth (T(+y) − T(−y)) and width (T(+z) − T(−z)).
    /// α comes from the material (steel 1.2·10⁻⁵/K, concrete 1.0·10⁻⁵/K).
    Temp {
        file: PathBuf,
        #[arg(long)]
        element: String,
        #[arg(long, default_value = "T")]
        case: String,
        /// Uniform change (K), positive warming.
        #[arg(long, allow_hyphen_values = true)]
        dt: Option<f64>,
        /// T(+y face) − T(−y face) across the depth (K).
        #[arg(long, allow_hyphen_values = true)]
        dt_y: Option<f64>,
        /// T(+z face) − T(−z face) across the width (K).
        #[arg(long, allow_hyphen_values = true)]
        dt_z: Option<f64>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Support movement at a column base (RFC 0008): translations in mm and rotations in mrad,
    /// global axes (a settlement is a negative --uz).
    Settle {
        file: PathBuf,
        /// "x,y,z" in m (a column base).
        #[arg(long)]
        at: String,
        #[arg(long, default_value = "R")]
        case: String,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        ux: f64,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        uy: f64,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        uz: f64,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        rx: f64,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        ry: f64,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        rz: f64,
        #[arg(long)]
        dry_run: bool,
    },
    /// Load on a slab or a wall (RFC 0008): point (kN at --at), line (kN/m from --q at the
    /// first point of --polygon to --q2 at the second), pressure (kPa over --polygon, or the
    /// whole panel), hydrostatic (p = --q + --gamma·(--z0 − z) below --z0: kPa, kN/m³, m) or
    /// temperature (--dt uniform, --dt-t through the thickness, K). Points are panel
    /// coordinates in m: "x,y" in plan on a slab, "s,z" on a wall (s along its base line from
    /// its start, z the elevation).
    Panel {
        file: PathBuf,
        #[arg(long)]
        element: String,
        #[arg(long, default_value = "Q")]
        case: String,
        /// point | line | pressure | hydrostatic | temperature
        #[arg(long, default_value = "pressure")]
        kind: String,
        /// kN (point), kN/m (line) or kPa (pressure, p0 of hydrostatic).
        #[arg(long, allow_hyphen_values = true)]
        q: Option<f64>,
        /// Line: the value at the second point (default --q).
        #[arg(long, allow_hyphen_values = true)]
        q2: Option<f64>,
        /// Point: "x,y" (slab) or "s,z" (wall).
        #[arg(long)]
        at: Option<String>,
        /// Line: two points; pressure and hydrostatic: a polygon (none: the whole panel), as
        /// "x,y x,y …".
        #[arg(long)]
        polygon: Option<String>,
        /// Hydrostatic: unit weight (kN/m³).
        #[arg(long, allow_hyphen_values = true)]
        gamma: Option<f64>,
        /// Hydrostatic: the level of the free surface (m).
        #[arg(long, allow_hyphen_values = true)]
        z0: Option<f64>,
        /// Temperature: uniform change (K), positive warming.
        #[arg(long, allow_hyphen_values = true)]
        dt: Option<f64>,
        /// Temperature: gradient through the thickness (K): top minus bottom on a slab, the
        /// +z face minus the −z face on a wall.
        #[arg(long, allow_hyphen_values = true)]
        dt_t: Option<f64>,
        /// normal (default: down on a slab, the wall's local z) | gravity | x | y | z
        #[arg(long, default_value = "normal")]
        dir: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// Lists the loads of every family with their ids (for `load rm`).
    Ls {
        file: PathBuf,
        /// Only the loads on this member, slab or wall (mark, UUID or prefix).
        #[arg(long)]
        element: Option<String>,
        /// Only the loads of this case.
        #[arg(long)]
        case: Option<String>,
    },
    /// Concentrated load at a joint: force components in kN (and moments in kN·m).
    Node {
        file: PathBuf,
        /// "x,y,z" in m (a member end).
        #[arg(long)]
        at: String,
        #[arg(long, default_value = "Q")]
        case: String,
        #[arg(long, default_value_t = 0.0)]
        fx: f64,
        #[arg(long, default_value_t = 0.0)]
        fy: f64,
        #[arg(long, default_value_t = 0.0)]
        fz: f64,
        #[arg(long, default_value_t = 0.0)]
        mx: f64,
        #[arg(long, default_value_t = 0.0)]
        my: f64,
        #[arg(long, default_value_t = 0.0)]
        mz: f64,
    },
    /// Creates a load case: nature permanent | variable | wind | accidental, with an optional
    /// NBR 8681 category and overrides of the table factors (RFC 0007). With --update, edits an
    /// existing case instead (its nature cannot change).
    Case {
        file: PathBuf,
        id: String,
        /// permanent | variable (default) | wind | accidental.
        #[arg(long)]
        nature: Option<String>,
        #[arg(long)]
        description: Option<String>,
        /// Row of the NBR 8681:2025 tables. Permanent: self_weight_steel, equipment,
        /// self_weight_precast, self_weight_timber, self_weight_cast, industrialized,
        /// industrialized_in_situ, general, indirect, prestress. Variable: residential,
        /// commercial, storage, temperature, truncated, silo_reservoir, construction,
        /// footbridge, road_bridge, rail_bridge, crane_runway.
        #[arg(long)]
        category: Option<String>,
        /// Override of the unfavourable γ (≥ 0).
        #[arg(long)]
        gamma: Option<f64>,
        /// Override of the favourable γ of a permanent action (≥ 0).
        #[arg(long)]
        gamma_fav: Option<f64>,
        /// Overrides of the combination factors ψ0, ψ1, ψ2 (0 to 1).
        #[arg(long)]
        psi0: Option<f64>,
        #[arg(long)]
        psi1: Option<f64>,
        #[arg(long)]
        psi2: Option<f64>,
        /// A variable action that can reverse the permanent ones (earth or liquid pressure).
        #[arg(long, num_args = 0..=1, default_missing_value = "true", value_name = "BOOL")]
        reverses_permanent: Option<bool>,
        /// Group of variable or wind cases that never act together, e.g. `wind` for its
        /// directions.
        #[arg(long)]
        exclusive_group: Option<String>,
        /// Edits the existing case instead of creating one.
        #[arg(long)]
        update: bool,
        /// With --update: fields to clear (category, gamma, gamma_fav, psi0, psi1, psi2,
        /// exclusive_group).
        #[arg(long, value_delimiter = ',', requires = "update")]
        clear: Vec<String>,
    },
    /// Deletes a load of any family by id (at least 4 characters; see `load ls`).
    Rm { file: PathBuf, load: String },
}

#[derive(Subcommand)]
enum ProposalCmd {
    List {
        file: PathBuf,
    },
    Show {
        file: PathBuf,
        token: String,
    },
    /// Approves and applies (the human becomes `author`, the agent stays as `proposed_by`).
    Apply {
        file: PathBuf,
        token: String,
    },
    Reject {
        file: PathBuf,
        token: String,
    },
}

#[derive(Subcommand)]
enum I18nCmd {
    /// Checks key parity across languages.
    Check,
}

/// A snake_case setting value ("separated", "large-bridge") of a `combinations` option.
fn parse_setting<T: serde::de::DeserializeOwned>(
    option: &str,
    value: &Option<String>,
) -> Result<Option<T>, ApiError> {
    value
        .as_deref()
        .map(|v| {
            let key = v.trim().to_ascii_lowercase().replace('-', "_");
            serde_json::from_value(serde_json::Value::String(key))
                .map_err(|e| ApiError::Other(format!("invalid --{option} '{v}': {e}")))
        })
        .transpose()
}

fn parse_point(s: &str) -> Result<[f64; 3], ApiError> {
    let parts: Vec<String> = if s.contains(';') {
        s.split(';').map(|p| p.trim().replace(',', ".")).collect()
    } else {
        s.split(',').map(|p| p.trim().to_string()).collect()
    };
    let v: Result<Vec<f64>, _> = parts.iter().map(|p| p.parse::<f64>()).collect();
    match v {
        Ok(v) if v.len() == 3 => Ok([v[0], v[1], v[2]]),
        _ => Err(ApiError::Other(format!(
            "invalid point '{s}', expected x,y,z"
        ))),
    }
}

/// "W250x25.3" → catalog section; "PS 500x250x8x16", "RHS 200x100x8", "CHS 168.3x6.4",
/// "FB 100x12.5", "RB 25" (mm) → parametric steel section when not in the catalogs;
/// "20x50" (cm) → rectangular, depending on the material.
fn parse_section(material: Option<&str>, s: &str) -> Result<SectionRef, ApiError> {
    let is_concrete =
        material.is_some_and(|m| app_api::concrete_domain::material::grade(m).is_some());
    if !is_concrete
        && !app_api::steel_domain::catalog::contains(s)
        && let Some(p) = app_api::core_bim::ParametricSection::parse(s)
    {
        return Ok(SectionRef::Parametric(p));
    }
    let looks_rect = s.chars().next().is_some_and(|c| c.is_ascii_digit());
    if is_concrete || (material.is_none() && looks_rect) {
        let (b, h) = s
            .to_lowercase()
            .split_once('x')
            .and_then(|(b, h)| {
                Some((
                    b.trim().replace(',', ".").parse::<f64>().ok()?,
                    h.trim().replace(',', ".").parse::<f64>().ok()?,
                ))
            })
            .ok_or_else(|| {
                ApiError::Other(format!(
                    "invalid rectangular section '{s}', expected BxH in cm"
                ))
            })?;
        Ok(SectionRef::Rectangular {
            b: b / 100.0,
            h: h / 100.0,
        })
    } else {
        Ok(SectionRef::Catalog {
            designation: s.to_string(),
        })
    }
}

struct Out {
    json: bool,
    fmt: Formatter,
}

impl Out {
    fn print<T: serde::Serialize>(&self, value: &T, text: impl FnOnce() -> String) {
        if self.json {
            println!(
                "{}",
                serde_json::to_string_pretty(value).unwrap_or_default()
            );
        } else {
            print!("{}", text());
        }
    }
}

fn formatter(cli: &Cli, project_locale: Option<&str>) -> Formatter {
    let locale = cli
        .lang
        .as_deref()
        .or(project_locale)
        .and_then(Locale::parse)
        .unwrap_or(Locale::EnUs);
    Formatter::new(
        locale,
        UnitSystem::parse(&cli.units).unwrap_or(UnitSystem::SiKn),
    )
}

fn open(cli: &Cli, file: &Path) -> Result<(Session, Out), ApiError> {
    let mut s = Session::open(file)?;
    s.set_solver(
        cli.solver
            .parse::<app_api::SolverKind>()
            .map_err(ApiError::Other)?,
    );
    s.set_slab_model(
        cli.slabs
            .parse::<app_api::SlabModel>()
            .map_err(ApiError::Other)?,
    );
    let fmt = formatter(cli, Some(&s.model().info.locale.clone()));
    Ok((
        s,
        Out {
            json: cli.json,
            fmt,
        },
    ))
}

/// Executes, or only previews, a human's commands via the CLI.
fn run_commands(
    s: &mut Session,
    out: &Out,
    cmds: Vec<Command>,
    intent: &str,
    dry_run: bool,
) -> Result<(), ApiError> {
    let ctx = ExecContext::local_human(Origin::Cli, intent);
    if dry_run {
        let p = s.preview(&cmds, &ctx)?;
        out.print(&p, || {
            format!(
                "dry-run (proposal {}):\n{}\n{}",
                p.token,
                p.diff.join("\n"),
                report::issues_text(&p.new_errors, &out.fmt)
            )
        });
    } else {
        let r = s.execute(&cmds, &ctx)?;
        out.print(&r, || {
            let mut t = format!("rev {} · {}\n{}\n", r.revision, r.author, r.diff.join("\n"));
            if !r.warnings.is_empty() {
                t += &report::issues_text(&r.warnings, &out.fmt);
            }
            t
        });
    }
    Ok(())
}

fn run(cli: &Cli) -> Result<ExitCode, ApiError> {
    // the plugins hand their catalogs over before anything looks a section up
    app_api::plugins::registry();
    match &cli.cmd {
        Cmd::Plugin(plugin::PluginCmd::Run {
            file,
            generator,
            params,
            select,
            dry_run,
        }) => {
            let cmd = plugin::generate_command(generator, params, select)?;
            let (mut s, out) = open(cli, file)?;
            run_commands(
                &mut s,
                &out,
                vec![cmd],
                &format!("plugin {generator}"),
                *dry_run,
            )?;
        }
        Cmd::Script(c) => return script::run(c),
        Cmd::Truss(c) => return truss::run(c, cli.json),
        Cmd::Plugin(p) => return plugin::run(p, cli.lang.as_deref().unwrap_or("en-US"), cli.json),
        Cmd::Env(c) => return env::run(c, cli.lang.as_deref().unwrap_or("en-US"), cli.json),
        Cmd::Project(c) => return env::run_project(c, cli.json),
        Cmd::Export {
            file,
            out: dest,
            exporter,
            plan,
            elevation,
        } => {
            let (mut s, out) = open(cli, file)?;
            let ext = dest
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            // a plugin's exporter: the one named, or the first writing an extension that is not
            // built in
            let reg = app_api::plugins::registry();
            let plugin = match exporter {
                Some(x) => Some(
                    x.split_once(':')
                        .map(|(p, e)| (p.to_string(), e.to_string()))
                        .ok_or_else(|| {
                            ApiError::Other(format!("--exporter {x}: write <package>:<exporter>"))
                        })?,
                ),
                None if !matches!(ext.as_str(), "ifc" | "dxf" | "abs") => reg
                    .exporter_for(&ext)
                    .map(|(p, e)| (p.id.clone(), e.id.clone())),
                None => None,
            };
            if let Some((p, e)) = plugin {
                let bytes = app_api::plugins::requests::export(&mut s, &p, &e, &ext)
                    .map_err(ApiError::Other)?;
                std::fs::write(dest, bytes).map_err(|e| ApiError::Other(e.to_string()))?;
                println!("{}", dest.display());
                return Ok(ExitCode::SUCCESS);
            }
            let m = s.model();
            let text = match ext.as_str() {
                "ifc" => app_api::export::ifc(m, &format!("stcad {}", env!("CARGO_PKG_VERSION"))),
                // BVBS for bending machines (RFC 0011 §9)
                "abs" => app_api::schedule::bvbs(
                    &app_api::schedule::bending_schedule(m, false),
                    &m.info.name,
                    "1",
                ),
                "dxf" => {
                    let view = match (plan, elevation) {
                        (Some(l), None) => app_api::ViewInput::Plan(l.clone()),
                        (None, Some(g)) => app_api::ViewInput::Elevation(g.clone()),
                        _ => {
                            return Err(ApiError::Other(
                                "DXF needs --plan <level> or --elevation <grid line>".into(),
                            ));
                        }
                    };
                    let view = app_api::resolve_view(m, &view).map_err(ApiError::Other)?;
                    let dxf = app_api::export::dxf(m, view, &out.fmt).map_err(ApiError::Other)?;
                    if dxf.loose > 0 {
                        eprintln!(
                            "{}",
                            out.fmt
                                .tr("note.dxf_loose", &[("n", &dxf.loose.to_string())])
                        );
                    }
                    dxf.text
                }
                other => {
                    let mut known = vec![
                        ".ifc".to_string(),
                        ".dxf".to_string(),
                        ".abs (BVBS)".to_string(),
                    ];
                    for (p, e) in reg.exporters() {
                        for x in &e.extensions {
                            known.push(format!(".{x} ({}:{})", p.id, e.id));
                        }
                    }
                    return Err(ApiError::Other(format!(
                        "unknown export format '.{other}' (formats: {})",
                        known.join(", ")
                    )));
                }
            };
            std::fs::write(dest, text).map_err(|e| ApiError::Other(e.to_string()))?;
            println!("{}", dest.display());
        }
        Cmd::Schema => {
            let schema = serde_json::json!({
                "$schema": "http://json-schema.org/draft-07/schema#",
                "title": "StructureCraft command batch",
                "type": "array",
                "items": app_api::command_schema(),
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&schema).unwrap_or_default()
            );
        }
        Cmd::Bench { dir } => {
            let reports = app_api::bench::run_dir(dir)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&reports).unwrap_or_default()
                );
            } else {
                for r in &reports {
                    println!("{} {}", if r.passed() { "PASS" } else { "FAIL" }, r.name);
                    if let Some(e) = &r.error {
                        println!("     error: {e}");
                    }
                    for o in &r.outcomes {
                        let got = o
                            .got
                            .map(|g| format!("{g:.6e}"))
                            .unwrap_or_else(|| "—".into());
                        println!(
                            "     {} {:<48} expected {:.6e}  got {got}  (tol {})",
                            if o.pass { "ok " } else { "BAD" },
                            o.label,
                            o.expected,
                            o.tol
                        );
                    }
                    println!("     source: {}", r.source);
                }
                let failed = reports.iter().filter(|r| !r.passed()).count();
                println!("\n{} benchmarks, {failed} failing", reports.len());
            }
            if reports.iter().any(|r| !r.passed()) {
                return Ok(ExitCode::from(4));
            }
        }
        Cmd::Workspaces => {
            let f = formatter(cli, None);
            for w in app_api::workspace::all() {
                let codes = if w.codes.is_empty() {
                    "—".to_string()
                } else {
                    w.codes.join(", ")
                };
                println!(
                    "{:<8} {}\n         {}\n         codes: {codes} · planned: {} · combinations: {} · units: {:?}\n",
                    w.id,
                    w.title_in(f.locale.tag()),
                    w.description_in(f.locale.tag()),
                    w.planned.join(", "),
                    w.combinations_name,
                    w.units
                );
            }
        }
        Cmd::New {
            file,
            name,
            locale,
            workspace,
            template,
        } => {
            let s = match template {
                Some(t) => Session::create_from_template(file, name, locale, t)?,
                None => Session::create_in(
                    file,
                    name,
                    locale,
                    workspace
                        .as_deref()
                        .unwrap_or(app_api::workspace::default_id()),
                )?,
            };
            let path = s
                .path()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            println!("created {path} (rev {})", s.model().revision);
        }
        Cmd::Import { file, ifc, dry_run } => {
            let (mut s, out) = open(cli, file)?;
            let text = std::fs::read_to_string(ifc)
                .map_err(|e| ApiError::Other(format!("{}: {e}", ifc.display())))?;
            let ws = s.workspace();
            let (steel, concrete) = (
                ws.steel_grades.first().copied().unwrap_or("A36"),
                ws.concrete_classes.first().copied().unwrap_or("C25"),
            );
            let defaults = app_api::ifc_import::Defaults {
                steel,
                concrete,
                is_steel_grade: &|g| app_api::steel_domain::material::grade(g).is_some(),
                is_concrete_class: &|g| app_api::concrete_domain::material::grade(g).is_some(),
                is_profile: &|p| app_api::steel_domain::catalog::contains(p),
            };
            let imp = app_api::ifc_import::import(&text, &defaults).map_err(ApiError::Other)?;
            for msg in &imp.skipped {
                eprintln!("skipped: {msg}");
            }
            for msg in &imp.notes {
                eprintln!("note: {msg}");
            }
            if imp.commands.is_empty() {
                return Err(ApiError::Other("nothing to import".into()));
            }
            let name = ifc
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            run_commands(
                &mut s,
                &out,
                imp.commands,
                &format!("import {name}"),
                *dry_run,
            )?;
        }
        Cmd::Design {
            file,
            code,
            dry_run,
        } => {
            let (mut s, out) = open(cli, file)?;
            let d = app_api::detailing::design(&mut s, code)?;
            for l in &d.designed {
                eprintln!("designed: {l}");
            }
            for l in &d.unresolved {
                eprintln!("NOT RESOLVED: {l}");
            }
            if d.commands.is_empty() {
                return Err(ApiError::Other("no concrete element to design".into()));
            }
            run_commands(
                &mut s,
                &out,
                d.commands,
                &format!("design reinforcement ({code})"),
                *dry_run,
            )?;
            if !d.unresolved.is_empty() {
                return Ok(ExitCode::from(1));
            }
        }
        Cmd::Schedule { file } => {
            let (s, out) = open(cli, file)?;
            let rows = app_api::drawings::bar_schedule(s.model());
            out.print(&rows, || app_api::drawings::schedule_text(&rows));
        }
        Cmd::Bars {
            file,
            element,
            format,
            summary,
            waste,
            per_element,
            out: dest,
        } => {
            let (s, out) = open(cli, file)?;
            let m = s.model();
            let rows = match element {
                Some(el) => {
                    let id = m.resolve(el)?;
                    app_api::schedule::element_schedule(m, &m.elements[&id], *per_element)
                }
                None => app_api::schedule::bending_schedule(m, *per_element),
            };
            let sum = if *summary {
                app_api::schedule::steel_summary(m, &rows, waste / 100.0)
            } else {
                vec![]
            };
            let text = match format.as_str() {
                "text" => None,
                "csv" => Some(app_api::schedule::schedule_csv(&rows)),
                "html" => {
                    let t = |k: &str| out.fmt.tr(k, &[]);
                    Some(format!(
                        "<!DOCTYPE html><meta charset=\"utf-8\"><title>{}</title><style>table{{border-collapse:collapse}}td,th{{border:1px solid #ccc;padding:2px 6px}}.n{{text-align:right}}</style>{}",
                        m.info.name,
                        app_api::schedule::schedule_html(&rows, &sum, &t)
                    ))
                }
                "dxf" => Some(app_api::schedule::schedule_dxf(&rows)),
                other => {
                    return Err(ApiError::Other(format!(
                        "--format {other}: text, csv, html or dxf"
                    )));
                }
            };
            match (dest, text) {
                (Some(path), text) => {
                    let text =
                        text.unwrap_or_else(|| app_api::schedule::schedule_text(&rows, &sum));
                    std::fs::write(path, text).map_err(|e| ApiError::Other(e.to_string()))?;
                    println!("{}", path.display());
                }
                (None, Some(text)) => print!("{text}"),
                (None, None) => out
                    .print(&serde_json::json!({"marks": rows, "summary": sum}), || {
                        app_api::schedule::schedule_text(&rows, &sum)
                    }),
            }
        }
        Cmd::Drawing {
            file,
            element,
            out: dest,
        } => {
            let (s, _) = open(cli, file)?;
            let id = s.model().resolve(element)?;
            let e = &s.model().elements[&id];
            let dxf = app_api::drawings::detail_dxf(s.model(), e).map_err(ApiError::Other)?;
            std::fs::write(dest, dxf).map_err(|e| ApiError::Other(e.to_string()))?;
            println!("{}", dest.display());
        }
        Cmd::Sheet(c) => sheet::run(cli, c)?,
        Cmd::Merge {
            file,
            theirs,
            prefer,
        } => {
            let prefer_theirs = match prefer.as_str() {
                "ours" => false,
                "theirs" => true,
                other => {
                    return Err(ApiError::Other(format!(
                        "--prefer ours|theirs, not '{other}'"
                    )));
                }
            };
            let (mut s, out) = open(cli, file)?;
            let ctx = ExecContext::local_human(Origin::Cli, "merge");
            let r = s.merge(theirs, prefer_theirs, &ctx)?;
            out.print(&r, || {
                let mut t = format!(
                    "{} transaction(s) merged
",
                    r.applied.len()
                );
                for i in &r.applied {
                    t += &format!(
                        "  + {i}
"
                    );
                }
                for i in &r.overridden {
                    t += &format!(
                        "  ! applied over local changes: {i}
"
                    );
                }
                for c in &r.conflicts {
                    t += &format!(
                        "  x conflict: {} ({}) touches {}
",
                        c.intent,
                        c.author,
                        c.entities.join(", ")
                    );
                }
                t
            });
            if !r.conflicts.is_empty() {
                return Ok(ExitCode::from(6));
            }
        }
        Cmd::Bom { file } => {
            let (s, out) = open(cli, file)?;
            let m = app_api::bom::material_list(s.model());
            out.print(&m, || app_api::bom::material_text(&m, &out.fmt));
        }
        Cmd::Clash {
            file,
            tolerance,
            fail_on_error,
        } => {
            if !(tolerance.is_finite() && *tolerance >= 0.0) {
                return Err(ApiError::Other("the tolerance must be zero or more".into()));
            }
            let (s, out) = open(cli, file)?;
            let r = app_api::clash::clashes(s.model(), tolerance / 1e3);
            out.print(&r, || app_api::clash::clash_text(&r, &out.fmt));
            if *fail_on_error && !r.clashes.is_empty() {
                return Ok(ExitCode::from(3));
            }
        }
        Cmd::Info { file } => {
            let (s, out) = open(cli, file)?;
            let sum = s.summary();
            out.print(&sum, || {
                let mut t = format!("{} · rev {} · {}\n", sum.name, sum.revision, sum.locale);
                for (n, z) in &sum.levels {
                    t += &format!("  level {n} @ {z:.3} m\n");
                }
                for (k, v) in &sum.element_counts {
                    t += &format!("  {k}: {v}\n");
                }
                t += &format!(
                    "  load cases: {} · member loads: {} · nodal loads: {}\n",
                    sum.load_cases.join(", "),
                    sum.member_loads,
                    sum.nodal_loads
                );
                if sum.imposed_displacements + sum.panel_loads > 0 {
                    t += &format!(
                        "  imposed displacements: {} · panel loads: {}\n",
                        sum.imposed_displacements, sum.panel_loads
                    );
                }
                t += &format!("  design codes: {}\n", sum.design_codes.join(", "));
                for (c, b) in &sum.base_supports {
                    t += &format!("  base of {c}: {b}\n");
                }
                if let Some(l) = &sum.last_change {
                    t += &format!("  last change: {l}\n");
                }
                for p in &sum.pending_proposals {
                    t += &format!(
                        "  pending proposal {} by {} ({} ops{}): {}\n",
                        p.token,
                        p.by,
                        p.ops,
                        if p.stale { ", STALE" } else { "" },
                        p.intent
                    );
                }
                t
            });
        }
        Cmd::Ls { file } => {
            let (s, out) = open(cli, file)?;
            let items = s.elements();
            out.print(&items, || {
                items
                    .iter()
                    .map(|e| {
                        format!(
                            "{}  {:<8} {:<8} {:<10} {:<10} {}\n",
                            e.short_id,
                            e.name.as_deref().unwrap_or("-"),
                            e.category,
                            e.material,
                            e.section.as_deref().unwrap_or("-"),
                            e.length
                                .map(|l| out.fmt.quantity(i18n::Quantity::Length, l))
                                .unwrap_or_default()
                        )
                    })
                    .collect()
            });
        }
        Cmd::Level(LevelCmd::Add {
            file,
            name,
            elevation,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::CreateLevel {
                name: name.clone(),
                elevation: *elevation,
            };
            run_commands(
                &mut s,
                &out,
                vec![cmd],
                &format!("create level {name}"),
                false,
            )?;
        }
        Cmd::Level(LevelCmd::Set {
            file,
            level,
            name,
            elevation,
            height,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::SetLevel {
                level: level.clone(),
                name: name.clone(),
                elevation: *elevation,
                height: *height,
            };
            run_commands(
                &mut s,
                &out,
                vec![cmd],
                &format!("edit level {level}"),
                false,
            )?;
        }
        Cmd::Level(LevelCmd::Rm { file, level }) => {
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::DeleteLevel {
                level: level.clone(),
            };
            run_commands(
                &mut s,
                &out,
                vec![cmd],
                &format!("delete level {level}"),
                false,
            )?;
        }
        Cmd::Grid(GridCmd::Add {
            file,
            x,
            y,
            dry_run,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let cmds = app_api::grid_commands(x, y).map_err(ApiError::Other)?;
            if cmds.is_empty() {
                return Err(ApiError::Other("give --x and/or --y spacing".into()));
            }
            run_commands(&mut s, &out, cmds, "create grid", *dry_run)?;
        }
        Cmd::Footing(FootingCmd::Add {
            file,
            column,
            b,
            l,
            h,
            material,
            soil,
            friction,
            name,
            dry_run,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::CreateFooting {
                column: column.clone(),
                b: *b,
                l: *l,
                h: *h,
                material: material.clone(),
                soil_pressure: soil * 1000.0,
                friction: *friction,
                name: name.clone(),
            };
            run_commands(&mut s, &out, vec![cmd], "create footing", *dry_run)?;
        }
        Cmd::Wall(WallCmd::Add {
            file,
            from,
            to,
            base,
            top,
            t,
            material,
            name,
            level,
            dry_run,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::CreateWall {
                start: *from,
                end: *to,
                base: *base,
                top: *top,
                thickness: *t,
                material: material.clone(),
                name: name.clone(),
                level: level.clone(),
            };
            run_commands(&mut s, &out, vec![cmd], "create wall", *dry_run)?;
        }
        Cmd::StripFooting(StripFootingCmd::Add {
            file,
            from,
            to,
            z,
            b,
            h,
            material,
            soil,
            friction,
            name,
            level,
            dry_run,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::CreateStripFooting {
                start: *from,
                end: *to,
                z: *z,
                b: *b,
                h: *h,
                material: material.clone(),
                soil_pressure: soil * 1000.0,
                friction: *friction,
                name: name.clone(),
                level: level.clone(),
            };
            run_commands(&mut s, &out, vec![cmd], "create strip footing", *dry_run)?;
        }
        Cmd::PileCap(PileCapCmd::Add {
            file,
            column,
            b,
            l,
            h,
            material,
            piles,
            diameter,
            length,
            capacity,
            name,
            dry_run,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::CreatePileCap {
                column: column.clone(),
                b: *b,
                l: *l,
                h: *h,
                material: material.clone(),
                piles: piles.clone(),
                pile_diameter: *diameter,
                pile_length: *length,
                pile_capacity: capacity * 1000.0,
                name: name.clone(),
            };
            run_commands(&mut s, &out, vec![cmd], "create pile cap", *dry_run)?;
        }
        Cmd::Slab(SlabCmd::Add {
            file,
            level,
            outline,
            thickness,
            material,
            name,
            loads,
            dry_run,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let pts = outline
                .split_whitespace()
                .map(|p| {
                    let v: Vec<f64> = p.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    (v.len() == 2).then(|| [v[0], v[1]]).ok_or_else(|| {
                        ApiError::Other(format!("bad outline point '{p}' (use x,y)"))
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let label = name.clone().unwrap_or_else(|| "slab".into());
            let mut cmds = vec![Command::CreateSlab {
                level: level.clone(),
                outline: pts,
                thickness: *thickness,
                material: material.clone(),
                name: Some(label.clone()),
            }];
            let mut map = serde_json::Map::new();
            for kv in loads.split_whitespace() {
                let (k, v) = kv
                    .split_once('=')
                    .ok_or_else(|| ApiError::Other(format!("bad load '{kv}' (use CASE=kPa)")))?;
                let q: f64 = v
                    .parse()
                    .map_err(|_| ApiError::Other(format!("bad load value '{v}'")))?;
                map.insert(k.to_string(), serde_json::json!(q * 1000.0));
            }
            if !map.is_empty() {
                cmds.push(Command::SetExtension {
                    element: label,
                    key: "slab.loads".into(),
                    value: serde_json::Value::Object(map),
                });
            }
            run_commands(&mut s, &out, cmds, "create slab", *dry_run)?;
        }
        Cmd::Connection(ConnectionCmd::Add {
            file,
            members,
            material,
            spec,
            name,
            dry_run,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let spec: serde_json::Value = serde_json::from_str(spec)
                .map_err(|e| ApiError::Other(format!("--spec is not JSON: {e}")))?;
            let cmd = Command::CreateConnection {
                members: members.split(',').map(|m| m.trim().to_string()).collect(),
                material: material.clone(),
                spec,
                name: name.clone(),
            };
            run_commands(&mut s, &out, vec![cmd], "create connection", *dry_run)?;
        }
        Cmd::Connection(ConnectionCmd::Set {
            file,
            connection,
            params,
            dry_run,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let params: serde_json::Value = serde_json::from_str(params)
                .map_err(|e| ApiError::Other(format!("--params is not JSON: {e}")))?;
            let cmd = Command::SetConnection {
                connection: connection.clone(),
                params,
            };
            run_commands(&mut s, &out, vec![cmd], "set connection", *dry_run)?;
        }
        Cmd::Connection(ConnectionCmd::Show { file, connection }) => {
            let (s, out) = open(cli, file)?;
            let m = s.model();
            let id = m
                .resolve(connection)
                .map_err(|e| ApiError::Other(e.to_string()))?;
            let e = &m.elements[&id];
            let app_api::core_bim::ElementKind::Connection {
                template,
                members,
                params,
            } = &e.kind
            else {
                return Err(ApiError::Other(format!(
                    "{} is not a connection",
                    e.label()
                )));
            };
            let value = serde_json::Value::Object(params.clone().into_iter().collect());
            let auto = app_api::connection_auto::listed(&value);
            let members: Vec<String> = members
                .iter()
                .map(|id| m.elements.get(id).map_or(id.short(), |x| x.label()))
                .collect();
            let doc = serde_json::json!({
                "name": e.label(), "template": template, "material": e.material.grade,
                "members": members, "params": value, "auto": auto,
            });
            out.print(&doc, || {
                let mut leaves = vec![];
                connection_leaves("", &value, &mut leaves);
                let mut text = format!(
                    "{} {} {} — {}\n",
                    e.label(),
                    template,
                    e.material.grade,
                    members.join(", ")
                );
                for (path, v) in leaves {
                    let tag = if auto.contains(&path) { "  (auto)" } else { "" };
                    text.push_str(&format!("  {path:<24} {v}{tag}\n"));
                }
                text
            });
        }
        Cmd::Connection(ConnectionCmd::Ls { file }) => {
            let (s, out) = open(cli, file)?;
            let m = s.model();
            let rows: Vec<serde_json::Value> = m
                .elements
                .values()
                .filter_map(|e| match &e.kind {
                    app_api::core_bim::ElementKind::Connection {
                        template, members, ..
                    } => Some(serde_json::json!({
                        "id": e.id.to_string(),
                        "name": e.label(),
                        "template": template,
                        "material": e.material.grade,
                        "members": members
                            .iter()
                            .map(|id| m.elements.get(id).map_or(id.short(), |x| x.label()))
                            .collect::<Vec<_>>(),
                    })),
                    _ => None,
                })
                .collect();
            out.print(&rows, || {
                rows.iter()
                    .map(|r| {
                        format!(
                            "{:<8} {:<18} {:<8} {}\n",
                            r["name"].as_str().unwrap_or(""),
                            r["template"].as_str().unwrap_or(""),
                            r["material"].as_str().unwrap_or(""),
                            r["members"]
                                .as_array()
                                .map(|a| a
                                    .iter()
                                    .filter_map(|x| x.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", "))
                                .unwrap_or_default()
                        )
                    })
                    .collect()
            });
        }
        Cmd::Grid(GridCmd::Ls { file }) => {
            let (s, out) = open(cli, file)?;
            let sum = s.summary();
            out.print(&sum.grids, || {
                sum.grids
                    .iter()
                    .map(|(n, d, o)| {
                        format!(
                            "{n:>4}  {d}  {o:.3} m
"
                        )
                    })
                    .collect()
            });
        }
        Cmd::Grid(GridCmd::Rm { file, grid }) => {
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::DeleteGridLine { grid: grid.clone() };
            run_commands(
                &mut s,
                &out,
                vec![cmd],
                &format!("delete grid line {grid}"),
                false,
            )?;
        }
        Cmd::Member(MemberCmd::Add {
            rotation,
            pinned,
            file,
            kind,
            from,
            to,
            material,
            section,
            name,
            level,
            dry_run,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let kind = match kind {
                KindArg::Beam => MemberKind::Beam,
                KindArg::Column => MemberKind::Column,
                KindArg::Brace => MemberKind::Brace,
            };
            let cmd = Command::CreateMember {
                member_type: None,
                kind,
                start: parse_point(from)?,
                end: parse_point(to)?,
                material: material.clone(),
                section: parse_section(Some(material), section)?,
                name: name.clone(),
                level: level.clone(),
                rotation: *rotation,
                releases: pinned.then_some(app_api::core_bim::Releases::PINNED),
            };
            let intent =
                format!("create {kind:?} {}", name.as_deref().unwrap_or("")).to_lowercase();
            run_commands(&mut s, &out, vec![cmd], intent.trim(), *dry_run)?;
        }
        Cmd::Member(MemberCmd::SetSection {
            file,
            element,
            section,
            dry_run,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let id = s.model().resolve(element)?;
            let mat = s.model().elements[&id].material.grade.clone();
            let cmd = Command::SetSection {
                element: element.clone(),
                section: parse_section(Some(&mat), section)?,
            };
            run_commands(
                &mut s,
                &out,
                vec![cmd],
                &format!("set section of {element} to {section}"),
                *dry_run,
            )?;
        }
        Cmd::Member(MemberCmd::Rotate {
            file,
            element,
            degrees,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::SetRotation {
                element: element.clone(),
                degrees: *degrees,
            };
            run_commands(&mut s, &out, vec![cmd], &format!("rotate {element}"), false)?;
        }
        Cmd::Member(MemberCmd::Release {
            file,
            element,
            mode,
        }) => {
            use app_api::core_bim::{EndRelease, Releases};
            let releases = match mode.as_str() {
                "rigid" => Releases::default(),
                "pinned" => Releases::PINNED,
                "pinned-start" => Releases {
                    start: EndRelease::PINNED,
                    end: EndRelease::RIGID,
                },
                "pinned-end" => Releases {
                    start: EndRelease::RIGID,
                    end: EndRelease::PINNED,
                },
                other => {
                    return Err(ApiError::Other(format!(
                        "unknown release mode '{other}' (rigid, pinned, pinned-start, pinned-end)"
                    )));
                }
            };
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::SetReleases {
                element: element.clone(),
                releases,
            };
            run_commands(
                &mut s,
                &out,
                vec![cmd],
                &format!("set releases of {element}"),
                false,
            )?;
        }
        Cmd::Member(MemberCmd::Move {
            file,
            element,
            from,
            to,
            dry_run,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::SetAxis {
                element: element.clone(),
                start: parse_point(from)?,
                end: parse_point(to)?,
            };
            run_commands(
                &mut s,
                &out,
                vec![cmd],
                &format!("move {element}"),
                *dry_run,
            )?;
        }
        Cmd::Load(LoadCmd::Add {
            file,
            element,
            case,
            kind,
            q,
            a,
            b,
            q2,
            dir,
            projected,
            dry_run,
        }) => {
            use app_api::core_bim::{LoadDirection, MemberLoadKind};
            let (mut s, out) = open(cli, file)?;
            let kind = match kind.to_ascii_lowercase().as_str() {
                "uniform" | "u" => MemberLoadKind::Uniform,
                "point" | "p" => MemberLoadKind::Point,
                "moment" | "m" => MemberLoadKind::Moment,
                "trapezoidal" | "trapezoid" | "t" => MemberLoadKind::Trapezoidal,
                other => {
                    return Err(ApiError::Other(format!(
                        "unknown kind '{other}' (uniform, point, moment, trapezoidal; temperature with `stcad load temp`)"
                    )));
                }
            };
            let direction = match dir.to_ascii_lowercase().replace('_', "-").as_str() {
                "gravity" | "g" => LoadDirection::Gravity,
                // `z` meant gravity before RFC 0008: kept for forces for one minor release
                "z" if kind != MemberLoadKind::Moment => {
                    eprintln!(
                        "warning: --dir z means gravity here for compatibility and will mean +Z (as in JSON) in a later release; use --dir gravity (negative values for upward loads)"
                    );
                    LoadDirection::Gravity
                }
                "x" => LoadDirection::X,
                "y" => LoadDirection::Y,
                "z" => LoadDirection::Z,
                "local-x" | "lx" => LoadDirection::LocalX,
                "local-y" | "ly" => LoadDirection::LocalY,
                "local-z" | "lz" => LoadDirection::LocalZ,
                other => {
                    return Err(ApiError::Other(format!(
                        "unknown direction '{other}' (gravity, x, y, z, local-x, local-y, local-z)"
                    )));
                }
            };
            let unit = match kind {
                MemberLoadKind::Point => "kN",
                MemberLoadKind::Moment => "kN·m",
                _ => "kN/m",
            };
            let cmd = Command::AddMemberLoad {
                element: element.clone(),
                case: case.clone(),
                q: Some(q * 1000.0),
                direction,
                kind,
                a: *a,
                b: *b,
                q2: q2.map(|v| v * 1000.0),
                projected: *projected,
                dt: None,
                dt_y: None,
                dt_z: None,
            };
            run_commands(
                &mut s,
                &out,
                vec![cmd],
                &format!("load {case} {} {q} {unit} on {element}", kind.name()),
                *dry_run,
            )?;
        }
        Cmd::Load(LoadCmd::Temp {
            file,
            element,
            case,
            dt,
            dt_y,
            dt_z,
            dry_run,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::AddMemberLoad {
                element: element.clone(),
                case: case.clone(),
                q: None,
                direction: Default::default(),
                kind: app_api::core_bim::MemberLoadKind::Temperature,
                a: None,
                b: None,
                q2: None,
                projected: false,
                dt: *dt,
                dt_y: *dt_y,
                dt_z: *dt_z,
            };
            run_commands(
                &mut s,
                &out,
                vec![cmd],
                &format!("temperature {case} on {element}"),
                *dry_run,
            )?;
        }
        Cmd::Load(LoadCmd::Settle {
            file,
            at,
            case,
            ux,
            uy,
            uz,
            rx,
            ry,
            rz,
            dry_run,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::AddImposedDisplacement {
                position: parse_point(at)?,
                case: case.clone(),
                translation: [ux * 1e-3, uy * 1e-3, uz * 1e-3],
                rotation: [rx * 1e-3, ry * 1e-3, rz * 1e-3],
            };
            run_commands(
                &mut s,
                &out,
                vec![cmd],
                &format!("support displacement {case} at {at}"),
                *dry_run,
            )?;
        }
        Cmd::Load(LoadCmd::Panel {
            file,
            element,
            case,
            kind,
            q,
            q2,
            at,
            polygon,
            gamma,
            z0,
            dt,
            dt_t,
            dir,
            dry_run,
        }) => {
            use app_api::core_bim::{PanelLoadDirection, PanelLoadKind};
            let (mut s, out) = open(cli, file)?;
            let kind = PanelLoadKind::ALL
                .into_iter()
                .find(|k| k.name() == kind.to_ascii_lowercase())
                .ok_or_else(|| {
                    ApiError::Other(format!(
                        "unknown kind '{kind}' (point, line, pressure, hydrostatic, temperature)"
                    ))
                })?;
            let direction = PanelLoadDirection::ALL
                .into_iter()
                .find(|d| d.name() == dir.to_ascii_lowercase())
                .ok_or_else(|| {
                    ApiError::Other(format!(
                        "unknown direction '{dir}' (normal, gravity, x, y, z)"
                    ))
                })?;
            let pair = |t: &str| -> Result<[f64; 2], ApiError> {
                let v: Vec<f64> = t
                    .split(',')
                    .map(|x| x.trim().parse::<f64>())
                    .collect::<Result<_, _>>()
                    .map_err(|_| ApiError::Other(format!("'{t}' is not a point \"x,y\"")))?;
                match v[..] {
                    [a, b] => Ok([a, b]),
                    _ => Err(ApiError::Other(format!("'{t}' is not a point \"x,y\""))),
                }
            };
            let mut points = vec![];
            if let Some(a) = at {
                points.push(pair(a)?);
            }
            if let Some(p) = polygon {
                for t in p.split_whitespace() {
                    points.push(pair(t)?);
                }
            }
            let unit = match kind {
                PanelLoadKind::Point => "kN",
                PanelLoadKind::Line => "kN/m",
                PanelLoadKind::Temperature => "K",
                _ => "kPa",
            };
            let cmd = Command::AddPanelLoad {
                element: element.clone(),
                case: case.clone(),
                kind,
                direction,
                q: q.map(|v| v * 1e3),
                q2: q2.map(|v| v * 1e3),
                points,
                gamma: gamma.map(|v| v * 1e3),
                z0: *z0,
                dt: *dt,
                dt_t: *dt_t,
                projected: false,
            };
            let value = q.map_or_else(String::new, |v| format!(" {v} {unit}"));
            run_commands(
                &mut s,
                &out,
                vec![cmd],
                &format!("panel load {case} {}{value} on {element}", kind.name()),
                *dry_run,
            )?;
        }
        Cmd::Load(LoadCmd::Ls {
            file,
            element,
            case,
        }) => {
            let (s, out) = open(cli, file)?;
            let id = element
                .as_deref()
                .map(|e| s.model().resolve(e))
                .transpose()
                .map_err(|e| ApiError::Other(e.to_string()))?;
            let views = report::load_views(s.model(), id, case.as_deref(), &out.fmt);
            out.print(&views, || report::loads_table(&views, &out.fmt));
        }
        Cmd::Load(LoadCmd::Node {
            file,
            at,
            case,
            fx,
            fy,
            fz,
            mx,
            my,
            mz,
        }) => {
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::AddNodalLoad {
                position: parse_point(at)?,
                case: case.clone(),
                force: [fx * 1e3, fy * 1e3, fz * 1e3],
                moment: [mx * 1e3, my * 1e3, mz * 1e3],
            };
            run_commands(
                &mut s,
                &out,
                vec![cmd],
                &format!("nodal load {case} at {at}"),
                false,
            )?;
        }
        Cmd::Load(LoadCmd::Case {
            file,
            id,
            nature,
            description,
            category,
            gamma,
            gamma_fav,
            psi0,
            psi1,
            psi2,
            reverses_permanent,
            exclusive_group,
            update,
            clear,
        }) => {
            use app_api::core_bim::{LoadCategory, LoadNature};
            let category = category
                .as_deref()
                .map(str::parse::<LoadCategory>)
                .transpose()
                .map_err(ApiError::Other)?;
            let (cmd, intent) = if *update {
                if nature.is_some() {
                    return Err(ApiError::Other(
                        "the nature of a load case cannot change: delete the case and create it \
                         again"
                            .into(),
                    ));
                }
                let clear = clear
                    .iter()
                    .map(|f| f.parse::<app_api::LoadCaseField>())
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(ApiError::Other)?;
                let cmd = Command::UpdateLoadCase {
                    id: id.clone(),
                    description: description.clone(),
                    category,
                    gamma: *gamma,
                    gamma_fav: *gamma_fav,
                    psi0: *psi0,
                    psi1: *psi1,
                    psi2: *psi2,
                    reverses_permanent: *reverses_permanent,
                    exclusive_group: exclusive_group.clone(),
                    clear,
                };
                (cmd, format!("update load case {id}"))
            } else {
                let nature = match nature
                    .as_deref()
                    .unwrap_or("variable")
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "permanent" | "g" => LoadNature::Permanent,
                    "variable" | "q" | "live" => LoadNature::Variable,
                    "wind" | "w" => LoadNature::Wind,
                    "accidental" => LoadNature::Accidental,
                    other => return Err(ApiError::Other(format!("unknown nature '{other}'"))),
                };
                let cmd = Command::CreateLoadCase {
                    id: id.clone(),
                    nature,
                    description: description.clone().unwrap_or_default(),
                    category,
                    gamma: *gamma,
                    gamma_fav: *gamma_fav,
                    psi0: *psi0,
                    psi1: *psi1,
                    psi2: *psi2,
                    reverses_permanent: reverses_permanent.unwrap_or(false),
                    exclusive_group: exclusive_group.clone(),
                };
                (cmd, format!("create load case {id}"))
            };
            let (mut s, out) = open(cli, file)?;
            run_commands(&mut s, &out, vec![cmd], &intent, false)?;
        }
        Cmd::Building {
            file,
            name,
            set,
            init,
        } => {
            let (mut s, out) = open(cli, file)?;
            let mut settings = match set {
                None => None,
                Some(text) => match serde_json::from_str::<serde_json::Value>(text) {
                    Ok(serde_json::Value::Object(m)) => Some(m),
                    _ => return Err(ApiError::Other("--set takes a JSON object".into())),
                },
            };
            if *init && s.model().building.is_none() {
                let suggested = app_api::building::suggested(s.workspace());
                let mut base = serde_json::to_value(suggested).unwrap_or_default();
                if let Some(p) = &settings {
                    app_api::building::merge_patch(
                        &mut base,
                        &serde_json::Value::Object(p.clone()),
                    );
                }
                settings = base.as_object().cloned();
            }
            let change = if name.is_some() || settings.is_some() || *init {
                let ctx = ExecContext::local_human(Origin::Cli, "set the building");
                let cmd = Command::SetBuilding {
                    name: name.clone(),
                    settings,
                };
                Some(s.execute(&[cmd], &ctx)?)
            } else {
                None
            };
            let m = s.model();
            let value = serde_json::json!({
                "change": change,
                "name": m.info.name,
                "building": m.building,
            });
            out.print(&value, || {
                let mut t = String::new();
                if let Some(r) = &change {
                    t += &format!(
                        "rev {} · {}
{}
",
                        r.revision,
                        r.author,
                        r.diff.join(
                            "
"
                        )
                    );
                }
                t += &format!(
                    "{}
",
                    m.info.name
                );
                match &m.building {
                    None => {
                        t += "no building yet: stcad building <file> --init
"
                    }
                    Some(b) => {
                        let f = formatter(cli, Some(&m.info.locale));
                        for (page, rows) in app_api::building::rows(b, &f) {
                            t += &format!(
                                "{page}
"
                            );
                            for (k, v) in rows {
                                t += &format!(
                                    "  {k}: {v}
"
                                );
                            }
                        }
                    }
                }
                t
            });
        }
        Cmd::Detailing {
            file,
            bolt_system,
            bolt,
            anchor,
            level_of_detail,
            concrete,
        } => {
            let (mut s, out) = open(cli, file)?;
            let concrete = match concrete {
                None => None,
                Some(text) => match serde_json::from_str::<serde_json::Value>(text) {
                    Ok(serde_json::Value::Object(m)) => Some(m),
                    _ => return Err(ApiError::Other("--concrete takes a JSON object".into())),
                },
            };
            let nullable = |v: &Option<String>| -> Option<Option<String>> {
                v.as_deref().map(|v| {
                    (!v.trim().eq_ignore_ascii_case("default")).then(|| v.trim().to_string())
                })
            };
            let system = match nullable(bolt_system) {
                None => None,
                Some(None) => Some(None),
                Some(Some(v)) => Some(parse_setting("bolt-system", &Some(v))?),
            };
            let patch = app_api::DetailingPatch {
                bolt_system: system,
                bolt: nullable(bolt),
                anchor: nullable(anchor),
                level_of_detail: parse_setting("level-of-detail", level_of_detail)?,
                concrete,
            };
            let change = if patch.is_empty() {
                None
            } else {
                let ctx = ExecContext::local_human(Origin::Cli, "set detailing settings");
                Some(s.execute(&[Command::SetDetailingSettings(patch)], &ctx)?)
            };
            let det = app_api::components::Detailing::of_model(s.model());
            let ws = s.workspace();
            let bolt = det.bolt(ws, false, 0.019);
            let anchor = det.bolt(ws, true, 0.019);
            let value = serde_json::json!({
                "change": change,
                "settings": s.model().detailing,
                "detailing": det,
                "default_bolt": bolt,
                "default_anchor": anchor,
            });
            out.print(&value, || {
                let mut t = String::new();
                if let Some(r) = &change {
                    t += &format!("rev {} · {}\n{}\n", r.revision, r.author, r.diff.join("\n"));
                }
                let id = |v: serde_json::Value| v.as_str().unwrap_or_default().to_string();
                t += &format!(
                    "bolt system {} · bolt {} · anchor rod {} · level of detail {} · table {}\n",
                    id(serde_json::json!(det.bolt_system)),
                    bolt.standard,
                    anchor.standard,
                    id(serde_json::json!(det.level_of_detail)),
                    det.table.unwrap_or("—"),
                );
                let c = &s.model().detailing.concrete;
                t += &format!(
                    "concrete: stock length {} · aggregate {} mm · laps {} · column splice {} · \
                     stirrup hooks {}° · marks {} · slab top bars {} · mesh for slabs {}\n",
                    c.stock_length
                        .map(|v| format!("{v} m"))
                        .unwrap_or_else(|| "series".into()),
                    c.aggregate() * 1e3,
                    id(serde_json::json!(c.lap_stagger())),
                    id(serde_json::json!(c.column_splice())),
                    id(serde_json::json!(c.stirrup_hooks())),
                    id(serde_json::json!(c.marks())),
                    serde_json::json!(c.slab_top_bars()),
                    c.mesh_for_slabs(),
                );
                if let Some(table) = det.rows {
                    t += "  d       pitch  edge  gauge  plate  clip angle\n";
                    for z in table.sizes() {
                        t += &format!(
                            "  {:<7} {:<6} {:<5} {:<6} {:<6} L{}×{}\n",
                            z.d, z.pitch, z.edge, z.gauge, z.plate, z.angle_leg, z.angle_t
                        );
                    }
                }
                t
            });
        }
        Cmd::Combinations {
            file,
            approach,
            favourable_twins,
            special,
            special_companions,
            exceptional_companions,
        } => {
            let (mut s, out) = open(cli, file)?;
            let patch = app_api::Nbr8681Patch {
                approach: parse_setting("approach", approach)?,
                favourable_twins: parse_setting("favourable-twins", favourable_twins)?,
                special: *special,
                special_companions: parse_setting("special-companions", special_companions)?,
                exceptional_companions: parse_setting(
                    "exceptional-companions",
                    exceptional_companions,
                )?,
            };
            let change = if patch.is_empty() {
                None
            } else {
                let ctx = ExecContext::local_human(Origin::Cli, "set combination settings");
                Some(s.execute(&[Command::SetCombinationSettings { nbr8681: patch }], &ctx)?)
            };
            let settings = s.model().combination_settings;
            let cases: Vec<_> = s.model().load_cases.values().cloned().collect();
            let combinations = s.combinations();
            let notes: Vec<serde_json::Value> = s
                .combination_notes()
                .into_iter()
                .map(|k| serde_json::json!({"key": k, "text": out.fmt.tr(k, &[])}))
                .collect();
            let value = serde_json::json!({
                "change": change,
                "rule_set": s.workspace().combinations_name,
                "settings": settings,
                "load_cases": cases,
                "combinations": combinations,
                "notes": notes,
            });
            out.print(&value, || {
                let mut t = String::new();
                if let Some(r) = &change {
                    t += &format!("rev {} · {}\n{}\n", r.revision, r.author, r.diff.join("\n"));
                }
                let n = &settings.nbr8681;
                let id = |v: serde_json::Value| v.as_str().unwrap_or_default().to_string();
                t += &format!(
                    "{} · NBR 8681 settings: approach {} · favourable twins {} · special {} · \
                     special companions {} · exceptional companions {}\n",
                    s.workspace().combinations_name,
                    id(serde_json::json!(n.approach)),
                    id(serde_json::json!(n.favourable_twins)),
                    n.special,
                    id(serde_json::json!(n.special_companions)),
                    id(serde_json::json!(n.exceptional_companions)),
                );
                for c in &cases {
                    let mut extra = vec![c.nature.id().to_string()];
                    extra.push(
                        c.category
                            .map_or("no category".into(), |c| c.id().to_string()),
                    );
                    for (k, v) in [
                        ("γ", c.gamma),
                        ("γfav", c.gamma_fav),
                        ("ψ0", c.psi0),
                        ("ψ1", c.psi1),
                        ("ψ2", c.psi2),
                    ] {
                        if let Some(v) = v {
                            extra.push(format!("{k}={v}"));
                        }
                    }
                    if c.reverses_permanent {
                        extra.push("reverses permanent".into());
                    }
                    if let Some(g) = &c.exclusive_group {
                        extra.push(format!("exclusive group {g}"));
                    }
                    t += &format!("  case {}: {}\n", c.id, extra.join(", "));
                }
                for c in &combinations {
                    t += &format!("  {:<15} {}\n", format!("{:?}", c.limit_state), c.name);
                }
                for n in &notes {
                    t += &format!("  • {}\n", n["text"].as_str().unwrap_or_default());
                }
                t
            });
        }
        Cmd::Load(LoadCmd::Rm { file, load }) => {
            let (mut s, out) = open(cli, file)?;
            let cmd = Command::DeleteLoad { load: load.clone() };
            run_commands(
                &mut s,
                &out,
                vec![cmd],
                &format!("delete load {load}"),
                false,
            )?;
        }
        Cmd::Apply {
            file,
            commands,
            intent,
            dry_run,
        } => {
            let (mut s, out) = open(cli, file)?;
            let text =
                std::fs::read_to_string(commands).map_err(|e| ApiError::Other(e.to_string()))?;
            let cmds: Vec<Command> = serde_json::from_str(&text)
                .map_err(|e| ApiError::Other(format!("commands file: {e}")))?;
            run_commands(&mut s, &out, cmds, intent, *dry_run)?;
        }
        Cmd::Validate { file } => {
            let (s, out) = open(cli, file)?;
            let issues = s.validate();
            out.print(&issues, || report::issues_text(&issues, &out.fmt));
        }
        Cmd::Modal(a) => {
            let (s, out) = open(cli, &a.file)?;
            return modal::run(&s, a, out.json);
        }
        Cmd::Buckling(a) => {
            let (s, out) = open(cli, &a.file)?;
            return buckling::run(&s, a, out.json);
        }
        Cmd::Analyze { file } => {
            let (mut s, out) = open(cli, file)?;
            let r = s.analyze().clone();
            out.print(&r, || report::analysis_table(&r, s.model(), &out.fmt));
        }
        Cmd::Check {
            file,
            code,
            fail_on_error,
            explain,
        } => {
            let (mut s, out) = open(cli, file)?;
            if let Some(element) = explain {
                let checks = s.explain(element, code.as_deref())?;
                out.print(&checks, || {
                    checks
                        .iter()
                        .map(|c| report::explain_text(c, &out.fmt))
                        .collect::<Vec<_>>()
                        .join("\n")
                });
                return Ok(ExitCode::SUCCESS);
            }
            let checks = match code {
                Some(c) => s.check(c)?,
                None => s.check_all(),
            };
            out.print(&checks, || report::checks_table(&checks, &out.fmt));
            if *fail_on_error && checks.iter().any(|c| c.status == CheckStatus::Fail) {
                return Ok(ExitCode::from(3));
            }
        }
        Cmd::Report {
            file,
            verify: Some(report_file),
            ..
        } => {
            let (s, _) = open(cli, file)?;
            let html = std::fs::read_to_string(report_file)
                .map_err(|e| ApiError::Other(format!("{}: {e}", report_file.display())))?;
            let Some(tr) = report::read_trace(&html) else {
                return Err(ApiError::Other(
                    "the report has no StructureCraft trace".into(),
                ));
            };
            let now = report::model_fingerprint(s.model());
            if tr.fingerprint == now {
                println!(
                    "match: {} was computed from rev {} of '{}' ({})",
                    report_file.display(),
                    tr.revision,
                    tr.project,
                    &now[..16]
                );
            } else {
                eprintln!(
                    "mismatch: the report was computed from rev {} ({}…); the project is now rev {} ({}…)",
                    tr.revision,
                    &tr.fingerprint[..16.min(tr.fingerprint.len())],
                    s.model().revision,
                    &now[..16]
                );
                std::process::exit(5);
            }
        }
        Cmd::Report { out: None, .. } => unreachable!("clap requires --out or --verify"),
        Cmd::Report {
            file,
            out: Some(dest),
            ..
        } => {
            let (mut s, out) = open(cli, file)?;
            let checks = s.check_all();
            let generator = format!("stcad {}", env!("CARGO_PKG_VERSION"));
            let html =
                report::html_report(s.model(), &checks, &out.fmt, &report::trace(&s, &generator));
            std::fs::write(dest, html).map_err(|e| ApiError::Other(e.to_string()))?;
            println!("{} ({} checks)", dest.display(), checks.len());
        }
        Cmd::Log { file, limit } => {
            let (s, out) = open(cli, file)?;
            let j: Vec<_> = s.document().journal.iter().rev().take(*limit).collect();
            out.print(&j, || {
                j.iter()
                    .map(|t| {
                        let by = t
                            .meta
                            .proposed_by
                            .as_ref()
                            .map(|p| format!(" ← proposed by {p}"))
                            .unwrap_or_default();
                        format!(
                            "{} {:<20} {:?}{} · {} ({} ops)\n",
                            t.meta.id.short(),
                            t.meta.author.to_string(),
                            t.meta.origin,
                            by,
                            t.meta.intent,
                            t.ops.len()
                        )
                    })
                    .collect()
            });
        }
        Cmd::Undo { file } | Cmd::Redo { file } => {
            let (mut s, _out) = open(cli, file)?;
            let ctx = ExecContext::local_human(Origin::Cli, "");
            let msg = if matches!(cli.cmd, Cmd::Undo { .. }) {
                s.undo(&ctx)?
            } else {
                s.redo(&ctx)?
            };
            println!("{msg} → rev {}", s.model().revision);
        }
        Cmd::Proposal(p) => match p {
            ProposalCmd::List { file } => {
                let (s, out) = open(cli, file)?;
                let items = s.proposals();
                out.print(&items, || {
                    if items.is_empty() {
                        return "no pending proposals\n".into();
                    }
                    items
                        .iter()
                        .map(|p| {
                            format!(
                                "{}  {:<28} {} ops{}  {}\n",
                                p.token,
                                p.by,
                                p.ops,
                                if p.stale { " STALE" } else { "" },
                                p.intent
                            )
                        })
                        .collect()
                });
            }
            ProposalCmd::Show { file, token } => {
                let (s, out) = open(cli, file)?;
                let p = s
                    .proposal(token)
                    .ok_or_else(|| ApiError::ProposalNotFound(token.clone()))?;
                out.print(p, || {
                    format!(
                        "{} by {} (base rev {})\nintent: {}\n{}\n{}",
                        p.token,
                        p.proposed_by,
                        p.base_revision,
                        p.intent,
                        p.diff.join("\n"),
                        report::issues_text(&p.new_errors, &out.fmt)
                    )
                });
            }
            ProposalCmd::Apply { file, token } => {
                let (mut s, out) = open(cli, file)?;
                let intent = s
                    .proposal(token)
                    .map(|p| p.intent.clone())
                    .unwrap_or_default();
                let r = s.commit_proposal(token, &ExecContext::local_human(Origin::Cli, intent))?;
                out.print(&r, || {
                    format!(
                        "applied {token} → rev {} · approved by {}\n{}\n",
                        r.revision,
                        r.author,
                        r.diff.join("\n")
                    )
                });
            }
            ProposalCmd::Reject { file, token } => {
                let (mut s, _) = open(cli, file)?;
                s.reject_proposal(token)?;
                println!("rejected {token}");
            }
        },
        Cmd::Catalog {
            check: Some(path), ..
        } => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| ApiError::Other(format!("{}: {e}", path.display())))?;
            let c = app_api::steel_domain::catalog::parse(&text)
                .map_err(|e| ApiError::Other(format!("{}: {e}", path.display())))?;
            use app_api::steel_domain::catalog::CatalogKind;
            let what = match c.kind {
                CatalogKind::Shapes => format!("{} shapes", c.shapes.len()),
                CatalogKind::PlateSeries => format!(
                    "plate series '{}', {} thicknesses",
                    c.id,
                    c.thicknesses.len()
                ),
                CatalogKind::BoltSeries => {
                    format!("bolt series '{}', {} bolts", c.id, c.bolts.len())
                }
                CatalogKind::PanelSeries => {
                    format!("panel series '{}', {} panels", c.id, c.panels.len())
                }
                CatalogKind::Detailing => format!(
                    "detailing table '{}', {} bolt sizes, {} angle gauges",
                    c.id,
                    c.detail_sizes.len(),
                    c.angles.len()
                ),
                CatalogKind::RebarSeries => {
                    let r = app_api::concrete_domain::rebar::parse(&text)
                        .map_err(|e| ApiError::Other(format!("{}: {e}", path.display())))?;
                    format!(
                        "rebar series '{}', grades {}",
                        r.id,
                        r.grades
                            .iter()
                            .map(|g| format!("{} ({} diameters)", g.name, g.diameters.len()))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
                CatalogKind::MeshSeries => {
                    let m = app_api::concrete_domain::mesh::parse(&text)
                        .map_err(|e| ApiError::Other(format!("{}: {e}", path.display())))?;
                    format!("mesh series '{}', {} meshes", m.id, m.meshes.len())
                }
            };
            println!(
                "{}: ok, format {}, {what}, status {} ({})",
                path.display(),
                c.format,
                c.status,
                c.source
            );
        }
        Cmd::Catalog { check: None, env } => {
            let ws = match env {
                Some(id) => app_api::workspace::find(id).ok_or_else(|| {
                    ApiError::Other(format!("ENV_UNKNOWN: no environment '{id}'"))
                })?,
                None => &app_api::workspace::all()[0],
            };
            let v = app_api::workspace::catalog_json(ws);
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        }
        Cmd::Mcp { file, mode } => {
            if let Some((info, stream)) = mcp_server::host::find(file) {
                eprintln!(
                    "relaying to the structurecraft app hosting {} (its agent policy applies)",
                    file.display()
                );
                mcp_server::host::bridge(&info, stream)
                    .map_err(|e| ApiError::Other(e.to_string()))?;
                return Ok(ExitCode::SUCCESS);
            }
            let mut s = Session::open(file)?;
            s.policy.agent_mode = mode.parse::<AgentMode>().map_err(ApiError::Other)?;
            let fmt = formatter(cli, Some(&s.model().info.locale.clone()));
            mcp_server::McpServer::new(s, fmt)
                .run_stdio()
                .map_err(|e| ApiError::Other(e.to_string()))?;
        }
        Cmd::I18n(I18nCmd::Check) => {
            let mut ok = true;
            for l in Locale::ALL {
                let missing = i18n::missing_keys(l);
                println!(
                    "{}: {} keys, {} missing",
                    l.tag(),
                    i18n::keys(l).len(),
                    missing.len()
                );
                for k in &missing {
                    println!("  - {k}");
                }
                ok &= missing.is_empty();
            }
            if !ok {
                return Ok(ExitCode::from(1));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    // The derived parser of the whole command tree and `run` need more stack than the 1 MB of
    // the Windows main thread in debug builds, so the CLI runs on a thread with a larger one.
    std::thread::Builder::new()
        .name("stcad".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let cli = Cli::parse();
            match run(&cli) {
                Ok(code) => code,
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::from(1)
                }
            }
        })
        .expect("cannot start the CLI thread")
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// The values of a connection's parameters by their dotted path (the `auto` list aside).
fn connection_leaves(prefix: &str, v: &serde_json::Value, out: &mut Vec<(String, String)>) {
    match v {
        serde_json::Value::Object(o) => {
            for (k, x) in o {
                if prefix.is_empty() && k == "auto" {
                    continue;
                }
                let path = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                connection_leaves(&path, x, out);
            }
        }
        serde_json::Value::String(s) => out.push((prefix.to_string(), s.clone())),
        other => out.push((prefix.to_string(), other.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_points_and_sections() {
        assert_eq!(parse_point("0,0,3").unwrap(), [0.0, 0.0, 3.0]);
        assert_eq!(parse_point("1,5; 0; 3,2").unwrap(), [1.5, 0.0, 3.2]);
        assert_eq!(
            parse_section(Some("C30"), "20x50").unwrap(),
            SectionRef::Rectangular { b: 0.2, h: 0.5 }
        );
        assert!(matches!(
            parse_section(Some("A572-50"), "W250x25.3").unwrap(),
            SectionRef::Catalog { .. }
        ));
    }

    /// The load case and combinations options of RFC 0007.
    #[test]
    fn parses_load_case_categories_and_combination_settings() {
        let cli = Cli::try_parse_from([
            "stcad",
            "load",
            "case",
            "p.stcad",
            "E1",
            "--category",
            "storage",
            "--psi2",
            "0.8",
            "--gamma-fav",
            "0.9",
            "--reverses-permanent",
        ])
        .unwrap();
        let Cmd::Load(LoadCmd::Case {
            category,
            psi2,
            gamma_fav,
            reverses_permanent,
            update,
            ..
        }) = cli.cmd
        else {
            panic!("not load case")
        };
        assert_eq!(category.as_deref(), Some("storage"));
        assert_eq!((psi2, gamma_fav), (Some(0.8), Some(0.9)));
        assert_eq!(reverses_permanent, Some(true));
        assert!(!update);
        let cli = Cli::try_parse_from([
            "stcad",
            "load",
            "case",
            "p.stcad",
            "E1",
            "--update",
            "--clear",
            "psi2,gamma",
            "--reverses-permanent",
            "false",
        ])
        .unwrap();
        let Cmd::Load(LoadCmd::Case {
            clear,
            reverses_permanent,
            ..
        }) = cli.cmd
        else {
            panic!("not load case")
        };
        assert_eq!(clear, ["psi2", "gamma"]);
        assert_eq!(reverses_permanent, Some(false));
        assert!(
            Cli::try_parse_from(["stcad", "load", "case", "p.stcad", "E1", "--clear", "psi2"])
                .is_err(),
            "--clear needs --update"
        );
        assert!(
            Cli::try_parse_from([
                "stcad",
                "combinations",
                "p.stcad",
                "--approach",
                "separated",
                "--special",
                "true"
            ])
            .is_ok()
        );
        use app_api::core_bim::{Approach, ExceptionalCompanions};
        assert_eq!(
            parse_setting::<Approach>("approach", &Some("Separated".into())).unwrap(),
            Some(Approach::Separated)
        );
        assert_eq!(
            parse_setting::<ExceptionalCompanions>("exceptional-companions", &Some("Fire".into()))
                .unwrap(),
            Some(ExceptionalCompanions::Fire)
        );
        assert_eq!(parse_setting::<Approach>("approach", &None).unwrap(), None);
        let e = parse_setting::<Approach>("approach", &Some("mixed".into()))
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("invalid --approach 'mixed'") && e.contains("separated"),
            "{e}"
        );
    }
}
