use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::SystemTime;

use analysis_engine::frame3d::FrameSolver;
use analysis_engine::{AnalysisResults, PropertyResolver, SimpleSpanSolver, Solver};
use core_bim::{
    Author, Document, Element, ElementKind, Entity, GridDirection, GridLine, Id, Issue, Level,
    Line3, LoadCase, MaterialFamily, MaterialRef, MemberKind, MemberLoad, MemberType, Model, Op,
    Origin, Point3, SectionRef, Tolerance, TxKind, TxMeta, now_ms,
};
use design_codes::{CheckContext, CheckResult, CodeRegistry, DesignCode};
use serde::{Deserialize, Serialize};

use crate::resolver::DomainResolver;
use crate::{ApiError, Command};

/// How much an MCP agent may do. Set by whoever starts the server, never by the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentMode {
    /// Read-only + dry-run (the preview is not stored).
    ReadOnly,
    /// May create proposals; applying requires a human (`stcad proposal apply`, or the UI).
    Propose,
    /// May apply its own proposals, as long as they introduce no consistency errors.
    Autonomous,
}

impl FromStr for AgentMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "read-only" => Ok(Self::ReadOnly),
            "propose" => Ok(Self::Propose),
            "autonomous" => Ok(Self::Autonomous),
            _ => Err(format!(
                "invalid agent mode '{s}' (read-only | propose | autonomous)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Policy {
    pub agent_mode: AgentMode,
    pub max_ops_per_proposal: usize,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            agent_mode: AgentMode::Propose,
            max_ops_per_proposal: 500,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExecContext {
    pub author: Author,
    pub origin: Origin,
    pub intent: String,
}

impl ExecContext {
    /// Local OS user (local attribution only; never leaves the machine).
    pub fn local_human(origin: Origin, intent: impl Into<String>) -> Self {
        let user = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "user".into());
        Self {
            author: Author::Human { user },
            origin,
            intent: intent.into(),
        }
    }
}

/// A planned and validated change, not yet applied (dry-run / agent proposal).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposal {
    pub token: String,
    pub base_revision: u64,
    pub proposed_by: Author,
    pub origin: Origin,
    pub intent: String,
    pub created_ms: u64,
    pub commands: Vec<Command>,
    pub ops: Vec<Op>,
    /// Human-readable diff ("+ beam B101 W250x25.3 …").
    pub diff: Vec<String>,
    /// Consistency errors the change would introduce.
    pub new_errors: Vec<Issue>,
    /// `false` for a pure dry-run (read-only mode).
    pub stored: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommitOutcome {
    pub tx: Id,
    pub revision: u64,
    pub author: String,
    pub diff: Vec<String>,
    pub warnings: Vec<Issue>,
}

/// Events to keep the live UI, the MCP server and other observers in sync.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Committed {
        revision: u64,
        tx: Id,
        author: String,
        intent: String,
        touched: usize,
    },
    ProposalCreated {
        token: String,
        by: String,
        intent: String,
    },
    ProposalRemoved {
        token: String,
    },
    AnalysisCompleted {
        revision: u64,
    },
    ReloadedFromDisk {
        revision: u64,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct ElementView {
    pub id: Id,
    pub short_id: String,
    pub name: Option<String>,
    pub category: String,
    pub material: String,
    pub section: Option<String>,
    pub length: Option<f64>,
    pub level: Option<String>,
    /// A connection's parameters, with `auto` listing the values that follow the supported
    /// member (RFC 0019).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<BTreeMap<String, serde_json::Value>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProposalInfo {
    pub token: String,
    pub by: String,
    pub intent: String,
    pub ops: usize,
    pub base_revision: u64,
    pub stale: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelSummary {
    pub name: String,
    pub locale: String,
    pub revision: u64,
    pub levels: Vec<(String, f64)>,
    /// Orthogonal grid lines as (name, direction, offset in m), X lines first.
    pub grids: Vec<(String, String, f64)>,
    /// Free grid lines (any direction, arcs) with their shape.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub free_grids: Vec<(String, core_bim::GridShape)>,
    pub element_counts: BTreeMap<String, usize>,
    pub load_cases: Vec<String>,
    /// Each load case with its nature, NBR 8681 category and overrides (RFC 0007).
    pub load_case_details: Vec<LoadCase>,
    /// Load combination settings (RFC 0007).
    pub combination_settings: core_bim::CombinationSettings,
    /// Detailing settings in effect (RFC 0010): the bolt system, default bolt and anchor rod,
    /// level of detail and detailing table.
    pub detailing: crate::components::Detailing,
    /// The building's settings (RFC 0013); none until the building has been set up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub building: Option<core_bim::BuildingSettings>,
    /// i18n keys (`note.*`) of the simplifications behind the combinations (e.g. load cases
    /// without an NBR 8681 category combined with the simplified factors).
    pub combination_notes: Vec<&'static str>,
    pub member_loads: usize,
    /// Loads of the other families (RFC 0008).
    pub nodal_loads: usize,
    pub imposed_displacements: usize,
    pub panel_loads: usize,
    pub journal_len: usize,
    pub last_change: Option<String>,
    pub pending_proposals: Vec<ProposalInfo>,
    pub design_codes: Vec<&'static str>,
    /// The id of the project's environment.
    pub workspace: &'static str,
    pub analysis_up_to_date: bool,
    /// Columns whose base sets its own condition (RFC 0004): mark → "fixed", "pinned" or
    /// "springs kx/ky/kz/krx/kry/krz" (N/m, N·m/rad; "rigid" for a null). The other bases follow
    /// the solver (fixed, or pinned with the pinned-bases solver).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub base_supports: BTreeMap<String, String>,
    /// Reinforcement by grade and diameter (RFC 0011 §11): "CA-50 ϕ12.5" → kg, bars at their
    /// cut lengths; welded mesh by name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub steel_by_diameter: BTreeMap<String, f64>,
    /// Anchorages and laps the bars cannot make as the concrete code asks (with the forces of
    /// the analysis when it is up to date): "B1 bottom start: anchorage 0.30 m needed, 0.22 m
    /// available (18.3.2.4.1)".
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reinforcement_issues: Vec<String>,
}

pub struct Session {
    doc: Document,
    path: Option<PathBuf>,
    disk_mtime: Option<SystemTime>,
    proposals: BTreeMap<String, Proposal>,
    pub policy: Policy,
    codes: CodeRegistry,
    tol: Tolerance,
    /// The results of the last analysis, shared with whoever shows them.
    analysis: Option<Arc<AnalysisResults>>,
    /// Names what the analysis is computed from (model, solver, self-weight): a new value
    /// whenever one of them changes, never used by another session.
    analysis_epoch: u64,
    subscribers: Vec<Sender<Event>>,
    solver: SolverKind,
    slabs: SlabModel,
    self_weight: bool,
}

/// A fresh value for [`Session::analysis_epoch`], unique in the process.
fn next_epoch() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// An analysis to run away from the session (see [`Session::analysis_job`]).
pub struct AnalysisJob {
    model: Model,
    tol: Tolerance,
    solver: SolverKind,
    slabs: SlabModel,
    self_weight: bool,
    combinations: Vec<core_bim::Combination>,
    epoch: u64,
}

impl AnalysisJob {
    /// Derives the analytical model, collects the loads and solves every combination.
    pub fn run(self) -> FinishedAnalysis {
        let m = &self.model;
        let am = analysis_engine::derive_with(m, &DomainResolver, &self.tol, self.slabs);
        let loads = analysis_engine::collect_loads(m, &am, self.self_weight);
        let combos = &self.combinations;
        let results = match self.solver {
            SolverKind::Frame
            | SolverKind::FramePinned
            | SolverKind::FramePDelta
            | SolverKind::FramePinnedPDelta => FrameSolver {
                pinned_bases: matches!(
                    self.solver,
                    SolverKind::FramePinned | SolverKind::FramePinnedPDelta
                ),
                second_order: matches!(
                    self.solver,
                    SolverKind::FramePDelta | SolverKind::FramePinnedPDelta
                ),
            }
            .solve(&am, &loads, combos),
            SolverKind::SimpleSpan => SimpleSpanSolver.solve(&am, &loads, combos),
        };
        FinishedAnalysis {
            results,
            epoch: self.epoch,
        }
    }
}

/// The outcome of an [`AnalysisJob`], for [`Session::accept_analysis`].
pub struct FinishedAnalysis {
    results: AnalysisResults,
    epoch: u64,
}

pub use analysis_engine::shell::SlabModel;

/// Which solver `analyze` uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SolverKind {
    /// Linear 3D frame, fixed column bases (default).
    #[default]
    Frame,
    /// Linear 3D frame, pinned column bases.
    FramePinned,
    /// 3D frame with second-order effects (P-Delta), fixed column bases.
    #[serde(rename = "frame-pdelta")]
    FramePDelta,
    /// 3D frame with second-order effects (P-Delta), pinned column bases.
    #[serde(rename = "frame-pinned-pdelta")]
    FramePinnedPDelta,
    /// Simply supported beams and load take-down (didactic comparison).
    SimpleSpan,
}

impl std::str::FromStr for SolverKind {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "frame" | "frame3d" | "fixed" => Ok(Self::Frame),
            "frame-pinned" | "pinned" => Ok(Self::FramePinned),
            "frame-pdelta" | "pdelta" | "p-delta" => Ok(Self::FramePDelta),
            "frame-pinned-pdelta" => Ok(Self::FramePinnedPDelta),
            "simple" | "simple-span" => Ok(Self::SimpleSpan),
            other => Err(format!(
                "unknown solver '{other}' (frame, frame-pinned, frame-pdelta, frame-pinned-pdelta, simple)"
            )),
        }
    }
}

/// Whether a beam frames into (ends at or passes through) the point `p`.
fn beam_at(model: &core_bim::Model, p: &core_bim::Point3, tol: &Tolerance) -> bool {
    model.elements.values().any(|e| {
        e.member_kind() == Some(MemberKind::Beam)
            && e.axis().is_some_and(|a| {
                let (s, t) = (a.start, a.end);
                if s.approx_eq(p, tol) || t.approx_eq(p, tol) {
                    return true;
                }
                // on the segment
                let (dx, dy, dz) = (t.x - s.x, t.y - s.y, t.z - s.z);
                let l2 = dx * dx + dy * dy + dz * dz;
                if l2 <= 0.0 {
                    return false;
                }
                let k =
                    (((p.x - s.x) * dx + (p.y - s.y) * dy + (p.z - s.z) * dz) / l2).clamp(0.0, 1.0);
                let q = core_bim::Point3::new(s.x + k * dx, s.y + k * dy, s.z + k * dz);
                q.approx_eq(p, tol)
            })
    })
}

/// The column whose lower end stands at `p` (a footing's position).
pub fn footing_column<'a>(
    model: &'a core_bim::Model,
    p: &core_bim::Point3,
    tol: &Tolerance,
) -> Option<&'a Element> {
    model.elements.values().find(|e| {
        e.member_kind().is_some_and(MemberKind::is_vertical)
            && e.axis().is_some_and(|a| a.lower().approx_eq(p, tol))
    })
}

/// The design codes built into StructureCraft.
fn builtin_codes() -> Vec<Box<dyn DesignCode>> {
    vec![
        Box::new(steel_domain::nbr8800::Nbr8800),
        Box::new(cold_formed::nbr14762::Nbr14762),
        Box::new(concrete_domain::nbr6118::Nbr6118),
        Box::new(steel_domain::aisc360::Aisc360),
        Box::new(steel_domain::ec3::Ec3),
        Box::new(concrete_domain::aci318::Aci318),
        Box::new(concrete_domain::ec2::Ec2),
        Box::new(steel_domain::is800::Is800),
        Box::new(concrete_domain::is456::Is456),
    ]
}

/// Ids and aliases of the built-in codes, which plugin codes may not reuse.
pub(crate) fn builtin_code_ids() -> Vec<(&'static str, &'static [&'static str])> {
    builtin_codes()
        .iter()
        .map(|c| (c.id(), c.aliases()))
        .collect()
}

/// Built-in codes plus the plugins' (RFC 0009), with the workspaces each plugin code serves.
fn default_codes() -> CodeRegistry {
    let mut r = CodeRegistry::default();
    for c in builtin_codes() {
        r.register(c);
    }
    for p in crate::plugins::registry().codes() {
        r.register(Box::new(crate::plugins::SharedCode(p.clone())));
    }
    r
}

/// The modules an environment names that neither this build nor its plugins provide
/// (`ENV_MODULE_MISSING`, RFC 0014 §5): the environment is still served, and checking with
/// them is refused instead of being done with another code.
pub fn missing_modules(ws: &crate::workspace::Workspace) -> Vec<String> {
    let codes = default_codes();
    ws.codes
        .iter()
        .filter(|id| codes.get(id).is_none())
        .map(|id| {
            format!(
                "ENV_MODULE_MISSING: the environment '{}' names the code '{id}', which neither this build nor an enabled plugin provides",
                ws.id
            )
        })
        .collect()
}

/// The parameter values `code` runs with in workspace `ws`: those its environment gives,
/// checked against what the code declares (`ENV_PARAMETER`), the defaults for the others.
pub fn code_params(
    code: &dyn DesignCode,
    ws: &crate::workspace::Workspace,
) -> Result<design_codes::Params, ApiError> {
    match ws.parameters.get(code.id()) {
        Some(values) => design_codes::Params::of(code, values).map_err(ApiError::Other),
        None => Ok(design_codes::Params::default()),
    }
}

/// Why the parameters of `ws` cannot be used with the codes this build has: a code it gives
/// values to that it does not list or this build lacks, a parameter a code does not declare, a
/// value out of range (`ENV_PARAMETER`). Empty when they can.
pub fn parameter_refusals(ws: &crate::workspace::Workspace) -> Vec<String> {
    let codes = default_codes();
    let mut out = vec![];
    for (id, values) in ws.parameters {
        let Some(code) = codes.get(id).filter(|_| ws.codes.contains(&id.as_str())) else {
            out.push(format!(
                "ENV_PARAMETER: parameters of '{id}', which the environment does not list under [codes] or this build lacks"
            ));
            continue;
        };
        if let Err(e) = design_codes::Params::of(code, values) {
            out.push(e);
        }
    }
    out
}

/// What `Session::change_environment` did, or would do.
#[derive(Debug, Clone, serde::Serialize)]
pub struct EnvironmentChange {
    pub from: String,
    pub to: &'static str,
    pub diff: crate::workspace::Diff,
    /// Whether the project was changed (false: already current, or a dry run).
    pub applied: bool,
}

/// Makes `model` work in the environment it carries (RFC 0014 §4): its snapshot, whether or
/// not that environment is installed here. A file of format 14 or older carries none: it takes
/// the installed environment its workspace names, whose snapshot is written at the next save.
/// Refused when the snapshot cannot be served (edited, or giving a name another environment
/// gives with other values) or the workspace is unknown.
fn project_environment(model: &mut Model) -> Result<(), ApiError> {
    match &model.environment {
        Some(s) if s.id == model.info.workspace => crate::workspace::from_snapshot(s)
            .map(|_| ())
            .map_err(|e| {
                ApiError::Other(format!(
                    "{e}\nThe project carries its environment '{}' and it cannot be served with the environments installed here; `stcad project env update FILE --to ID` moves it to one of them.",
                    s.id
                ))
            }),
        Some(s) => Err(ApiError::Other(format!(
            "ENV_INVALID: the project names the workspace '{}' and carries the environment '{}'",
            model.info.workspace, s.id
        ))),
        None => {
            if model.info.workspace.is_empty() {
                // written before workspaces existed
                model.info.workspace = crate::workspace::default_id().to_string();
            }
            known_workspace(&model.info.workspace)?;
            let ws = crate::workspace::workspace(&model.info.workspace);
            model.info.workspace = ws.id.to_string();
            model.environment = Some(crate::workspace::snapshot(ws.environment));
            Ok(())
        }
    }
}

/// Refuses a workspace this build does not have (RFC 0014: no silent fallback).
fn known_workspace(id: &str) -> Result<(), ApiError> {
    if crate::workspace::find(id).is_some() {
        return Ok(());
    }
    let known: Vec<&str> = crate::workspace::all().iter().map(|w| w.id).collect();
    Err(ApiError::Other(format!(
        "ENV_UNKNOWN: unknown workspace '{id}' (this build has {})",
        known.join(", ")
    )))
}

/// The items a model uses that its environment does not offer (RFC 0014: an environment is
/// complete, and a project uses what its environment gives and nothing else): catalog
/// sections, steel grades, concrete classes and reinforcing steel, of elements and of member
/// types. Each is an error issue `issue.env_missing_item`.
pub fn env_missing_items(model: &Model) -> Vec<Issue> {
    let ws = crate::workspace::of(model);
    let issue = |entity: Option<Id>, owner: String, item: &str, what: &str| {
        let args = [
            ("element", owner),
            ("item", item.to_string()),
            ("what", what.to_string()),
            ("environment", ws.id.to_string()),
        ];
        Issue {
            severity: core_bim::Severity::Error,
            code: "issue.env_missing_item".into(),
            entity,
            args: args.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        }
    };
    // a material and a section, of a member type (no entity) or of an element
    let used: Vec<(
        Option<Id>,
        String,
        &core_bim::MaterialRef,
        Option<&SectionRef>,
    )> = model
        .member_types
        .values()
        .map(|t| (None, t.name.clone(), &t.material, Some(&t.section)))
        .chain(
            model
                .elements
                .values()
                .filter(|e| !matches!(e.kind, ElementKind::Connection { .. }))
                .map(|e| (Some(e.id), e.label(), &e.material, e.section())),
        )
        .collect();
    let mut out = vec![];
    for (entity, owner, material, section) in used {
        let offered = match material.family {
            MaterialFamily::Steel => ws.offers_steel(&material.grade),
            MaterialFamily::Concrete => ws.offers_concrete(&material.grade),
        };
        if !offered {
            out.push(issue(entity, owner.clone(), &material.grade, "material"));
        }
        if let Some(SectionRef::Catalog { designation }) = section
            && !ws.offers_profile(designation)
        {
            out.push(issue(entity, owner, designation, "section"));
        }
    }
    // the reinforcing steel named by any concrete extension (RFC 0011 §1.1)
    for e in model.elements.values() {
        let named = e
            .ext
            .iter()
            .filter(|(k, _)| k.starts_with("concrete."))
            .flat_map(|(_, v)| ["grade", "stirrup_grade", "tie_grade"].map(|k| v.get(k)))
            .filter_map(|g| g.and_then(|g| g.as_str()));
        for g in named {
            if !ws.offers_rebar(g) {
                out.push(issue(Some(e.id), e.label(), g, "rebar"));
            }
        }
    }
    out
}

/// The refusal of a model using items its environment lacks, with the way out.
fn missing_items_error(ws: &str, issues: &[Issue]) -> ApiError {
    let mut items: Vec<String> = issues
        .iter()
        .filter(|i| i.code == "issue.env_missing_item")
        .map(|i| format!("{} '{}'", i.args["what"], i.args["item"]))
        .collect();
    items.sort();
    items.dedup();
    ApiError::Other(format!(
        "ENV_MISSING_ITEM: the environment '{ws}' does not offer {}. Make an environment that \
         does (`stcad env new <id> --from {ws} --libraries <folder>`) and move the project to it \
         (`stcad project env update <file> --to <id>`)",
        items.join(", ")
    ))
}

/// Pending proposals live next to the project: `project.stcad` → `project.stcad.proposals.json`.
fn proposals_path(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".proposals.json");
    PathBuf::from(s)
}

/// How many agent proposals wait for review in a project, read from its sidecar alone (for
/// lists of projects that are not open). Zero when there is none or it cannot be read.
pub fn pending_proposal_count(project: &Path) -> usize {
    std::fs::read_to_string(proposals_path(project))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&t).ok())
        .map_or(0, |m| m.len())
}

/// Refuses a coefficient of friction with the soil that is not one (RFC 0022).
fn friction_ok(mu: Option<f64>) -> Result<(), String> {
    match mu {
        Some(v) if !(v.is_finite() && v > 0.0 && v <= 1.0) => Err(format!(
            "the friction coefficient must be above 0 and at most 1, got {v}"
        )),
        _ => Ok(()),
    }
}

/// The soil's part of a footing's design data.
fn soil_data(soil_pressure: f64, friction: Option<f64>) -> serde_json::Value {
    let mut v = serde_json::json!({ "soil_pressure": soil_pressure });
    if let Some(mu) = friction {
        v["friction"] = mu.into();
    }
    v
}

/// A new model named `name` with the settings of `template` and none of its geometry (see
/// [`Session::create_from_template`]).
pub fn template_settings(template: &Model, name: &str, locale: &str) -> Model {
    let mut m = Model::new(name, locale);
    m.info.workspace = template.info.workspace.clone();
    // the template's environment as it carries it (RFC 0014 §4), else the installed one
    m.environment = template
        .environment
        .clone()
        .filter(|s| s.id == template.info.workspace)
        .or_else(|| crate::workspace::installed_snapshot(&template.info.workspace));
    if let Some(s) = &m.environment {
        m.info.workspace = s.id.clone();
    }
    m.member_types = template.member_types.clone();
    m.load_cases = template.load_cases.clone();
    m.combination_settings = template.combination_settings;
    m
}

/// New project path: if it has no extension, `.stcad` is appended.
pub fn project_path(p: &Path) -> PathBuf {
    if p.extension().is_none() {
        p.with_extension(core_bim::FILE_EXTENSION)
    } else {
        p.to_path_buf()
    }
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl Session {
    pub fn new(name: &str, locale: &str) -> Self {
        Self::new_in(name, locale, crate::workspace::default_id())
    }

    /// New in-memory project in a workspace (see [`crate::workspace`]).
    pub fn new_in(name: &str, locale: &str, workspace: &str) -> Self {
        let mut m = Model::new(name, locale);
        let ws = crate::workspace::workspace(workspace);
        m.info.workspace = ws.id.to_string();
        m.environment = Some(crate::workspace::snapshot(ws.environment));
        Self::from_document(Document::new(m))
    }

    /// The project's workspace.
    pub fn workspace(&self) -> &'static crate::workspace::Workspace {
        crate::workspace::of(&self.doc.model)
    }

    /// Design codes available in the project's workspace.
    pub fn active_codes(&self) -> Vec<&'static str> {
        self.codes
            .ids()
            .into_iter()
            .filter(|c| self.code_allowed(c))
            .collect()
    }

    /// Whether a code may be used in the project's workspace: one its environment names, built
    /// in or from a plugin (RFC 0014, phase 7: the plugin manifest's `workspaces` is retired).
    fn code_allowed(&self, id: &str) -> bool {
        self.workspace().codes.contains(&id)
    }

    pub fn from_document(doc: Document) -> Self {
        let codes = default_codes();
        Self {
            doc,
            path: None,
            disk_mtime: None,
            proposals: BTreeMap::new(),
            policy: Policy::default(),
            codes,
            tol: Tolerance::default(),
            analysis: None,
            analysis_epoch: next_epoch(),
            subscribers: Vec::new(),
            solver: SolverKind::default(),
            slabs: SlabModel::default(),
            self_weight: true,
        }
    }

    pub fn open(path: &Path) -> Result<Self, ApiError> {
        let mut doc = Document::load(path)?;
        project_environment(&mut doc.model)?;
        let missing = env_missing_items(&doc.model);
        if !missing.is_empty() {
            return Err(missing_items_error(
                crate::workspace::of(&doc.model).id,
                &missing,
            ));
        }
        let mut s = Self::from_document(doc);
        s.path = Some(path.to_path_buf());
        s.disk_mtime = mtime(path);
        s.proposals = Self::load_proposals(path)?;
        Ok(s)
    }

    /// Updates the environment a project file carries, or moves it to another (RFC 0014 §4):
    /// `to` names an installed environment, the project's own id when `None` (take the
    /// installed version of it). The change is one transaction of the journal (undoable) that
    /// replaces the snapshot. The file need not open in its current environment, but it must in
    /// the new one: every section, material and bar it uses must be offered there, or nothing
    /// changes. With `dry_run`, only says what would change.
    pub fn change_environment(
        path: &Path,
        to: Option<&str>,
        dry_run: bool,
        ctx: &ExecContext,
    ) -> Result<EnvironmentChange, ApiError> {
        let mut doc = Document::load(path)?;
        let from = doc.model.info.workspace.clone();
        let to = to.unwrap_or(&from).to_string();
        known_workspace(&to)?;
        let target = crate::workspace::workspace(&to);
        let after_env = crate::workspace::snapshot(target.environment);
        let current = doc
            .model
            .environment
            .clone()
            .filter(|s| s.id == from)
            .and_then(|s| crate::workspace::from_snapshot(&s).ok())
            .or_else(|| crate::workspace::find(&from));
        let diff = current
            .map(|c| crate::workspace::diff(c, target))
            .unwrap_or_default();
        let mut moved = doc.model.clone();
        moved.info.workspace = target.id.to_string();
        moved.environment = Some(after_env.clone());
        let missing = env_missing_items(&moved);
        if !missing.is_empty() {
            return Err(missing_items_error(target.id, &missing));
        }
        let unchanged = from == target.id
            && doc
                .model
                .environment
                .as_ref()
                .is_some_and(|e| e.hash == after_env.hash);
        let change = EnvironmentChange {
            from,
            to: target.id,
            diff,
            applied: !unchanged && !dry_run,
        };
        if unchanged || dry_run {
            return Ok(change);
        }
        let mut ops = vec![];
        if doc.model.info.workspace != target.id {
            let before = doc.model.info.clone();
            let mut after = before.clone();
            after.workspace = target.id.to_string();
            ops.push(Op::Update {
                before: Entity::ProjectInfo(before),
                after: Entity::ProjectInfo(after),
            });
        }
        ops.push(match doc.model.environment.clone() {
            Some(before) => Op::Update {
                before: Entity::Environment(before),
                after: Entity::Environment(after_env),
            },
            None => Op::Insert {
                after: Entity::Environment(after_env),
            },
        });
        let meta = TxMeta {
            id: Id::new(),
            author: ctx.author.clone(),
            proposed_by: None,
            origin: ctx.origin,
            intent: if change.from == target.id {
                format!(
                    "Update the environment {} to the installed version",
                    target.id
                )
            } else {
                format!("Move the project to the environment {}", target.id)
            },
            timestamp_ms: now_ms(),
            base_revision: doc.model.revision,
            kind: TxKind::Normal,
            merged_by: None,
        };
        doc.commit(meta, ops)?;
        doc.save(path)?;
        Ok(change)
    }

    fn load_proposals(path: &Path) -> Result<BTreeMap<String, Proposal>, ApiError> {
        let pp = proposals_path(path);
        if !pp.exists() {
            return Ok(BTreeMap::new());
        }
        let text = std::fs::read_to_string(pp).map_err(core_bim::BimError::from)?;
        Ok(serde_json::from_str(&text).map_err(core_bim::BimError::from)?)
    }

    /// Keeps working in memory: changes are no longer saved to the project's file (dry runs).
    pub fn detach(&mut self) {
        self.path = None;
        self.disk_mtime = None;
    }

    /// Creates a new file (fails if it exists).
    pub fn create(path: &Path, name: &str, locale: &str) -> Result<Self, ApiError> {
        Self::create_in(path, name, locale, crate::workspace::default_id())
    }

    /// Creates a project file in a workspace.
    pub fn create_in(
        path: &Path,
        name: &str,
        locale: &str,
        workspace: &str,
    ) -> Result<Self, ApiError> {
        known_workspace(workspace)?;
        let path = &project_path(path);
        if path.exists() {
            return Err(ApiError::Other(format!(
                "{} already exists",
                path.display()
            )));
        }
        let mut s = Self::new_in(name, locale, workspace);
        s.path = Some(path.to_path_buf());
        s.save()?;
        Ok(s)
    }

    /// Creates a project file from an office template: another project whose settings the new
    /// one starts with, after ETABS's "use settings from an existing model". It takes the
    /// template's workspace, member types (materials and sections), load cases and combination
    /// settings, and leaves out everything placed in space: levels, grids, elements and the loads
    /// on them. The new project's journal starts empty, as any new project's does.
    pub fn create_from_template(
        path: &Path,
        name: &str,
        locale: &str,
        template: &Path,
    ) -> Result<Self, ApiError> {
        let path = &project_path(path);
        if path.exists() {
            return Err(ApiError::Other(format!(
                "{} already exists",
                path.display()
            )));
        }
        let mut t = Document::load(template)?.model;
        project_environment(&mut t)?;
        let missing = env_missing_items(&template_settings(&t, name, locale));
        if !missing.is_empty() {
            return Err(missing_items_error(crate::workspace::of(&t).id, &missing));
        }
        let mut s = Self::from_document(Document::new(template_settings(&t, name, locale)));
        s.path = Some(path.to_path_buf());
        s.save()?;
        Ok(s)
    }

    /// Saves with file-level optimistic concurrency: if another process wrote the file
    /// since it was read, refuses (the caller must `refresh` and retry).
    pub fn save(&mut self) -> Result<(), ApiError> {
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        if self.disk_mtime.is_some() && mtime(&path) != self.disk_mtime {
            return Err(ApiError::DiskConflict);
        }
        self.doc.save(&path)?;
        self.save_proposals()?;
        self.disk_mtime = mtime(&path);
        Ok(())
    }

    /// Writes the project to another file and switches to it ("Save as").
    /// If the path has no extension, `.stcad` is appended. Refuses to overwrite an existing
    /// file other than the current one, unless `overwrite` is set.
    pub fn save_as(&mut self, path: &Path, overwrite: bool) -> Result<PathBuf, ApiError> {
        let path = project_path(path);
        let same = self.path.as_deref() == Some(path.as_path());
        if path.exists() && !same && !overwrite {
            return Err(ApiError::Other(format!(
                "{} already exists",
                path.display()
            )));
        }
        self.path = Some(path.clone());
        self.disk_mtime = None;
        self.save()?;
        Ok(path)
    }

    fn save_proposals(&self) -> Result<(), ApiError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let pp = proposals_path(path);
        if self.proposals.is_empty() {
            if pp.exists() {
                std::fs::remove_file(pp).map_err(core_bim::BimError::from)?;
            }
        } else {
            let text =
                serde_json::to_string_pretty(&self.proposals).map_err(core_bim::BimError::from)?;
            std::fs::write(pp, text).map_err(core_bim::BimError::from)?;
        }
        Ok(())
    }

    /// Reloads if the file changed on disk (e.g. a human applied a proposal via the CLI
    /// while the MCP server is running). Returns `true` if it reloaded.
    pub fn refresh(&mut self) -> Result<bool, ApiError> {
        let Some(path) = self.path.clone() else {
            return Ok(false);
        };
        if mtime(&path) == self.disk_mtime {
            // proposals can change without the model changing (rejection via the CLI)
            self.proposals = Self::load_proposals(&path)?;
            return Ok(false);
        }
        self.doc = Document::load(&path)?;
        self.proposals = Self::load_proposals(&path)?;
        self.disk_mtime = mtime(&path);
        self.invalidate_analysis();
        let rev = self.doc.model.revision;
        self.emit(Event::ReloadedFromDisk { revision: rev });
        Ok(true)
    }

    pub fn subscribe(&mut self) -> Receiver<Event> {
        let (tx, rx) = channel();
        self.subscribers.push(tx);
        rx
    }

    fn emit(&mut self, e: Event) {
        self.subscribers.retain(|s| s.send(e.clone()).is_ok());
    }

    /// Project file, if the session is bound to one.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn model(&self) -> &Model {
        &self.doc.model
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    pub fn codes(&self) -> &CodeRegistry {
        &self.codes
    }

    pub fn tolerance(&self) -> &Tolerance {
        &self.tol
    }

    // ------------------------------------------------------------------ planning

    fn material_ref(grade: &str) -> Option<MaterialRef> {
        if steel_domain::material::grade(grade).is_some() {
            Some(MaterialRef {
                family: MaterialFamily::Steel,
                grade: grade.to_string(),
            })
        } else if concrete_domain::material::grade(grade).is_some() {
            Some(MaterialRef {
                family: MaterialFamily::Concrete,
                grade: grade.to_string(),
            })
        } else {
            None
        }
    }

    /// `set_level`: rename, move or change the storey height of a level, moving what lies on
    /// the levels that move (see [`Command::SetLevel`]).
    fn plan_set_level(
        m: &Model,
        level: &str,
        name: Option<&str>,
        elevation: Option<f64>,
        height: Option<f64>,
    ) -> Result<Vec<Op>, String> {
        /// Least distance kept between two levels (m).
        const GAP: f64 = 0.01;
        /// A point is on a level when its z is this close to the level's elevation (m).
        const ON: f64 = 1e-6;
        let id = m.resolve_level(level).map_err(|e| e.to_string())?;
        let mut levels: Vec<&Level> = m.levels.values().collect();
        levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let i = levels.iter().position(|l| l.id == id).expect("resolved");
        let below = i.checked_sub(1).map(|j| levels[j].elevation);
        let above = levels.get(i + 1).map(|l| l.elevation);
        let old = levels[i].elevation;

        // the new elevation of every z: first this level alone, then everything from the
        // level above upwards
        let mut moves: Vec<(f64, f64)> = Vec::new(); // (from, delta) — z == from, or z >= from
        let mut new_elev = old;
        if let Some(e) = elevation {
            if !e.is_finite() {
                return Err("elevation must be finite".into());
            }
            if below.is_some_and(|b| e < b + GAP) || above.is_some_and(|a| e > a - GAP) {
                return Err(format!(
                    "elevation {e} m would change the order of the levels: keep it between {} and {}",
                    below.map_or("-∞".to_string(), |b| format!("{:.3} m", b + GAP)),
                    above.map_or("+∞".to_string(), |a| format!("{:.3} m", a - GAP)),
                ));
            }
            new_elev = e;
        }
        let mut shift_above = 0.0;
        if let Some(h) = height {
            let Some(a) = above else {
                return Err(format!(
                    "level '{}' is the top level: there is no height up to a next level",
                    levels[i].name
                ));
            };
            if !h.is_finite() || h < GAP {
                return Err(format!("height must be at least {GAP} m"));
            }
            shift_above = new_elev + h - a;
        }
        if new_elev != old {
            moves.push((old, new_elev - old));
        }
        let above_from = above.unwrap_or(f64::INFINITY);
        let map_z = |z: f64| -> f64 {
            if shift_above != 0.0 && z >= above_from - ON {
                z + shift_above
            } else if new_elev != old && (z - old).abs() <= ON {
                new_elev
            } else {
                z
            }
        };
        let map_p = |p: &Point3| Point3 {
            z: map_z(p.z),
            ..*p
        };

        let mut ops = Vec::new();
        // levels
        for l in &levels {
            let mut after = (*l).clone();
            if l.id == id {
                after.elevation = new_elev;
                if let Some(n) = name {
                    let n = n.trim();
                    if n.is_empty() {
                        return Err("level name cannot be empty".into());
                    }
                    if m.levels.values().any(|x| x.name == n && x.id != id) {
                        return Err(format!("level '{n}' already exists"));
                    }
                    after.name = n.to_string();
                }
            } else if shift_above != 0.0 && l.elevation >= above_from - ON {
                after.elevation = l.elevation + shift_above;
            }
            if &after != *l {
                ops.push(Op::Update {
                    before: Entity::Level((*l).clone()),
                    after: Entity::Level(after),
                });
            }
        }
        if moves.is_empty() && shift_above == 0.0 {
            return Ok(ops);
        }
        // what lies on the levels that move
        for e in m.elements.values() {
            let mut after = e.clone();
            match &mut after.kind {
                ElementKind::Member { axis, .. } => {
                    *axis = Line3::new(map_p(&axis.start), map_p(&axis.end));
                }
                ElementKind::Slab { outline, .. }
                | ElementKind::Plate { outline, .. }
                | ElementKind::Roof { outline, .. } => {
                    for p in outline.iter_mut() {
                        *p = map_p(p);
                    }
                }
                ElementKind::Footing { position, .. }
                | ElementKind::PileCap { position, .. }
                | ElementKind::Pile { position, .. } => *position = map_p(position),
                ElementKind::StripFooting { axis, .. } => {
                    *axis = Line3::new(map_p(&axis.start), map_p(&axis.end));
                }
                ElementKind::Connection { .. } => {}
            }
            if &after != e {
                ops.push(Op::Update {
                    before: Entity::Element(e.clone()),
                    after: Entity::Element(after),
                });
            }
        }
        for n in m.nodal_loads.values() {
            let mut after = n.clone();
            after.position = map_p(&n.position);
            if &after != n {
                ops.push(Op::Update {
                    before: Entity::NodalLoad(n.clone()),
                    after: Entity::NodalLoad(after),
                });
            }
        }
        for d in m.imposed_displacements.values() {
            let mut after = d.clone();
            after.position = map_p(&d.position);
            if &after != d {
                ops.push(Op::Update {
                    before: Entity::ImposedDisplacement(d.clone()),
                    after: Entity::ImposedDisplacement(after),
                });
            }
        }
        Ok(ops)
    }

    /// Default name of a type: "Viga W250x25.3 A572-50" (in the project's language), made
    /// unique among `taken`.
    fn type_name(
        m: &Model,
        kind: MemberKind,
        material: &MaterialRef,
        section: &SectionRef,
        taken: &[&str],
    ) -> String {
        let l = crate::i18n::Locale::parse(&m.info.locale).unwrap_or(crate::i18n::Locale::EnUs);
        let word = match kind {
            MemberKind::Beam => "ui.kind.beam",
            MemberKind::Column => "ui.kind.column",
            MemberKind::Brace => "ui.kind.brace",
            MemberKind::Wall => "ui.kind.wall",
        };
        let base = format!(
            "{} {section} {}",
            crate::i18n::tr(l, word, &[]),
            material.grade
        );
        let free = |n: &str| !taken.contains(&n) && !m.member_types.values().any(|t| t.name == n);
        if free(&base) {
            return base;
        }
        (2..)
            .map(|k| format!("{base} ({k})"))
            .find(|n| free(n))
            .expect("unbounded")
    }

    /// The type of a member of `kind` with `material` and `section`: an existing one (in the
    /// model or among `fresh`, types created earlier in the same command), or a new one, which
    /// is pushed on `fresh`.
    /// Refuses a mark another element already has.
    fn name_free(m: &Model, name: &Option<String>) -> Result<(), String> {
        match name {
            Some(n) if m.elements.values().any(|e| e.name.as_deref() == Some(n)) => {
                Err(format!("an element named '{n}' already exists"))
            }
            _ => Ok(()),
        }
    }

    fn type_for(
        m: &Model,
        kind: MemberKind,
        material: &MaterialRef,
        section: &SectionRef,
        fresh: &mut Vec<MemberType>,
    ) -> Id {
        let same =
            |t: &MemberType| t.kind == kind && &t.material == material && &t.section == section;
        if let Some(t) = m
            .member_types
            .values()
            .find(|t| same(t))
            .or(fresh.iter().find(|t| same(t)))
        {
            return t.id;
        }
        let taken: Vec<&str> = fresh.iter().map(|t| t.name.as_str()).collect();
        let name = Self::type_name(m, kind, material, section, &taken);
        let t = MemberType {
            id: Id::new(),
            name,
            kind,
            material: material.clone(),
            section: section.clone(),
        };
        let id = t.id;
        fresh.push(t);
        id
    }

    fn insert_types(fresh: Vec<MemberType>) -> Vec<Op> {
        fresh
            .into_iter()
            .map(|t| Op::Insert {
                after: Entity::MemberType(t),
            })
            .collect()
    }

    /// The material and section of a member, set from its type.
    fn apply_type(e: &mut Element, t: &MemberType) {
        e.member_type = Some(t.id);
        e.material = t.material.clone();
        if let ElementKind::Member { section, .. } = &mut e.kind {
            *section = t.section.clone();
        }
    }

    fn plan_types(m: &Model, cmd: &Command) -> Result<Vec<Op>, String> {
        let ty = |r: &str| -> Result<MemberType, String> {
            let id = m.resolve_type(r).map_err(|e| e.to_string())?;
            Ok(m.member_types[&id].clone())
        };
        let check_pair = |mat: &MaterialRef, sec: &SectionRef| -> Result<(), String> {
            match (mat.family, sec) {
                (MaterialFamily::Steel, SectionRef::Catalog { .. })
                | (MaterialFamily::Concrete, SectionRef::Rectangular { .. }) => Ok(()),
                (MaterialFamily::Steel, SectionRef::Parametric(p)) => p.validate(),
                _ => Err(format!(
                    "section {sec} does not suit material {}",
                    mat.grade
                )),
            }
        };
        let unique = |name: &str, except: Option<Id>| -> Result<(), String> {
            if name.trim().is_empty() {
                return Err("type name cannot be empty".into());
            }
            if m.member_types
                .values()
                .any(|t| t.name == name && Some(t.id) != except)
            {
                return Err(format!("type '{name}' already exists"));
            }
            Ok(())
        };
        let ops = match cmd {
            Command::CreateMemberType {
                name,
                kind,
                material,
                section,
            } => {
                unique(name, None)?;
                let mat = Self::material_ref(material)
                    .ok_or_else(|| format!("unknown material '{material}'"))?;
                check_pair(&mat, section)?;
                vec![Op::Insert {
                    after: Entity::MemberType(MemberType {
                        id: Id::new(),
                        name: name.trim().to_string(),
                        kind: *kind,
                        material: mat,
                        section: section.clone(),
                    }),
                }]
            }
            Command::SetMemberType {
                member_type,
                name,
                material,
                section,
            } => {
                let before = ty(member_type)?;
                let mut after = before.clone();
                if let Some(n) = name {
                    unique(n, Some(before.id))?;
                    after.name = n.trim().to_string();
                }
                if let Some(g) = material {
                    after.material =
                        Self::material_ref(g).ok_or_else(|| format!("unknown material '{g}'"))?;
                }
                if let Some(s) = section {
                    after.section = s.clone();
                }
                check_pair(&after.material, &after.section)?;
                if after == before {
                    return Ok(vec![]);
                }
                let mut ops = vec![Op::Update {
                    before: Entity::MemberType(before.clone()),
                    after: Entity::MemberType(after.clone()),
                }];
                for e in m.instances_of(before.id) {
                    let mut x = e.clone();
                    Self::apply_type(&mut x, &after);
                    DomainResolver.resolve(&x)?;
                    if &x != e {
                        ops.push(Op::Update {
                            before: Entity::Element(e.clone()),
                            after: Entity::Element(x),
                        });
                    }
                }
                ops
            }
            Command::DuplicateMemberType {
                member_type,
                name,
                elements,
            } => {
                let src = ty(member_type)?;
                unique(name, None)?;
                let copy = MemberType {
                    id: Id::new(),
                    name: name.trim().to_string(),
                    ..src.clone()
                };
                let mut ops = vec![Op::Insert {
                    after: Entity::MemberType(copy.clone()),
                }];
                for r in elements {
                    let id = m.resolve(r).map_err(|e| e.to_string())?;
                    let e = &m.elements[&id];
                    if e.member_kind() != Some(copy.kind) {
                        return Err(format!("{} is not a member of the type's kind", e.label()));
                    }
                    let mut x = e.clone();
                    Self::apply_type(&mut x, &copy);
                    ops.push(Op::Update {
                        before: Entity::Element(e.clone()),
                        after: Entity::Element(x),
                    });
                }
                ops
            }
            Command::SetElementType {
                element,
                member_type,
            } => {
                let id = m.resolve(element).map_err(|e| e.to_string())?;
                let e = &m.elements[&id];
                let t = ty(member_type)?;
                if e.member_kind() != Some(t.kind) {
                    return Err(format!("{} is not a member of the type's kind", e.label()));
                }
                let mut x = e.clone();
                Self::apply_type(&mut x, &t);
                DomainResolver.resolve(&x)?;
                if &x == e {
                    return Ok(vec![]);
                }
                vec![Op::Update {
                    before: Entity::Element(e.clone()),
                    after: Entity::Element(x),
                }]
            }
            Command::DeleteMemberType { member_type } => {
                let t = ty(member_type)?;
                let users: Vec<String> = m.instances_of(t.id).map(|e| e.label()).collect();
                if !users.is_empty() {
                    let more = if users.len() > 5 { ", …" } else { "" };
                    return Err(format!(
                        "type '{}' is used by {} member(s): {}{more}",
                        t.name,
                        users.len(),
                        users.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
                    ));
                }
                vec![Op::Delete {
                    before: Entity::MemberType(t),
                }]
            }
            Command::AssignMemberTypes {} => {
                let mut fresh = Vec::new();
                let mut updates = Vec::new();
                let mut untyped: Vec<&Element> = m
                    .elements
                    .values()
                    .filter(|e| e.member_type.is_none() && e.member_kind().is_some())
                    .collect();
                untyped.sort_by_key(|e| e.label());
                for e in untyped {
                    let (Some(kind), Some(section)) = (e.member_kind(), e.section()) else {
                        continue;
                    };
                    let id = Self::type_for(m, kind, &e.material, section, &mut fresh);
                    let mut x = e.clone();
                    x.member_type = Some(id);
                    updates.push(Op::Update {
                        before: Entity::Element(e.clone()),
                        after: Entity::Element(x),
                    });
                }
                let mut ops = Self::insert_types(fresh);
                ops.extend(updates);
                ops
            }
            _ => unreachable!("not a type command"),
        };
        Ok(ops)
    }

    /// The operations of one command, with what its deletions do to the annotations (RFC 0016
    /// §3) and the sheets (RFC 0017 §7) ahead of them.
    fn plan_command(m: &Model, cmd: &Command) -> Result<Vec<Op>, String> {
        let ops = Self::plan_one(m, cmd)?;
        // the commands of a generator come through here one by one
        if matches!(cmd, Command::Generate { .. }) {
            return Ok(ops);
        }
        let mut all = m.annotation_effects(&ops);
        all.extend(m.sheet_effects(&ops));
        all.extend(ops);
        Ok(all)
    }

    fn plan_one(m: &Model, cmd: &Command) -> Result<Vec<Op>, String> {
        let el = |r: &str| -> Result<Element, String> {
            let id = m.resolve(r).map_err(|e| e.to_string())?;
            Ok(m.elements[&id].clone())
        };
        let ops = match cmd {
            Command::CreateMemberType { .. }
            | Command::SetMemberType { .. }
            | Command::DuplicateMemberType { .. }
            | Command::SetElementType { .. }
            | Command::DeleteMemberType { .. }
            | Command::AssignMemberTypes {} => Self::plan_types(m, cmd)?,
            Command::CreateLevel { name, elevation } => {
                if m.levels.values().any(|l| &l.name == name) {
                    return Err(format!("level '{name}' already exists"));
                }
                vec![Op::Insert {
                    after: Entity::Level(Level {
                        id: Id::new(),
                        name: name.clone(),
                        elevation: *elevation,
                    }),
                }]
            }
            Command::SetLevel {
                level,
                name,
                elevation,
                height,
            } => Self::plan_set_level(m, level, name.as_deref(), *elevation, *height)?,
            Command::DeleteLevel { level } => {
                let id = m.resolve_level(level).map_err(|e| e.to_string())?;
                let users: Vec<String> = m
                    .elements
                    .values()
                    .filter(|e| e.level == Some(id))
                    .map(|e| e.label())
                    .collect();
                if !users.is_empty() {
                    let more = if users.len() > 5 { ", …" } else { "" };
                    return Err(format!(
                        "level '{}' is used by {} element(s): {}{more}",
                        m.levels[&id].name,
                        users.len(),
                        users.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
                    ));
                }
                // its reference drawings go with it
                let mut ops: Vec<Op> = m
                    .underlays
                    .values()
                    .filter(|u| u.level == id)
                    .map(|u| Op::Delete {
                        before: Entity::Underlay(u.clone()),
                    })
                    .collect();
                ops.push(Op::Delete {
                    before: Entity::Level(m.levels[&id].clone()),
                });
                ops
            }
            Command::CreateMember {
                kind,
                start,
                end,
                material,
                section,
                name,
                level,
                rotation,
                releases,
                member_type,
            } => {
                if !rotation.is_finite() {
                    return Err("rotation must be finite".into());
                }
                if *kind == MemberKind::Wall {
                    let rect = matches!(section, SectionRef::Rectangular { .. });
                    let concrete = Self::material_ref(material)
                        .is_some_and(|m| m.family == MaterialFamily::Concrete);
                    let vertical = (start[0] - end[0]).abs() < 1e-9
                        && (start[1] - end[1]).abs() < 1e-9
                        && (start[2] - end[2]).abs() > 1e-6;
                    if member_type.is_none() && !(rect && concrete) {
                        return Err(
                            "a wall is concrete with a rectangular section (thickness × length)"
                                .into(),
                        );
                    }
                    if !vertical {
                        return Err("a wall member is vertical (use create_wall)".into());
                    }
                }
                // the member's type: the one named, or the one of its kind with this material
                // and section (created when there is none)
                let mut fresh = Vec::new();
                let (ty_id, mat, section) = match member_type {
                    Some(r) => {
                        let id = m.resolve_type(r).map_err(|e| e.to_string())?;
                        let t = &m.member_types[&id];
                        if t.kind != *kind {
                            return Err(format!("type '{}' is not a type of this kind", t.name));
                        }
                        (id, t.material.clone(), t.section.clone())
                    }
                    None => {
                        let mat = Self::material_ref(material)
                            .ok_or_else(|| format!("unknown material '{material}'"))?;
                        let id = Self::type_for(m, *kind, &mat, section, &mut fresh);
                        (id, mat, section.clone())
                    }
                };
                if let Some(n) = name
                    && m.elements.values().any(|e| e.name.as_deref() == Some(n))
                {
                    return Err(format!("an element named '{n}' already exists"));
                }
                let level = level
                    .as_deref()
                    .map(|l| m.resolve_level(l))
                    .transpose()
                    .map_err(|e| e.to_string())?;
                let e = Element {
                    member_type: Some(ty_id),
                    id: Id::new(),
                    name: name.clone(),
                    level,
                    material: mat,
                    kind: ElementKind::Member {
                        kind: *kind,
                        axis: core_bim::Line3::new((*start).into(), (*end).into()),
                        section,
                        rotation: rotation.rem_euclid(360.0),
                        // braces are pinned unless releases are given
                        releases: releases.unwrap_or(if *kind == MemberKind::Brace {
                            core_bim::Releases::PINNED
                        } else {
                            core_bim::Releases::default()
                        }),
                    },
                    ext: Default::default(),
                };
                DomainResolver.resolve(&e)?; // section/material compatible?
                let mut ops = Self::insert_types(fresh);
                ops.push(Op::Insert {
                    after: Entity::Element(e),
                });
                ops
            }
            Command::CreateFooting {
                column,
                b,
                l,
                h,
                material,
                soil_pressure,
                friction,
                name,
            } => {
                let mat = Self::material_ref(material)
                    .filter(|m| m.family == MaterialFamily::Concrete)
                    .ok_or_else(|| format!("'{material}' is not a concrete class"))?;
                let pos = |v: f64| v.is_finite() && v > 0.0;
                if !(pos(*b) && pos(*l) && pos(*h) && pos(*soil_pressure)) {
                    return Err("footing sizes and soil pressure must be positive".into());
                }
                friction_ok(*friction)?;
                let col = el(column)?;
                if col.member_kind() != Some(MemberKind::Column) {
                    return Err("footings go under columns".into());
                }
                let base = col.axis().map(|a| a.lower()).ok_or("column without axis")?;
                if m.elements.values().any(
                    |e| matches!(&e.kind, ElementKind::Footing { position, .. } if position.approx_eq(&base, &core_bim::Tolerance::default())),
                ) {
                    return Err(format!("{} already has a footing", col.label()));
                }
                if let Some(n) = name
                    && m.elements.values().any(|e| e.name.as_deref() == Some(n))
                {
                    return Err(format!("an element named '{n}' already exists"));
                }
                let mut ext = std::collections::BTreeMap::new();
                ext.insert(
                    concrete_domain::footing::EXT_KEY.to_string(),
                    soil_data(*soil_pressure, *friction),
                );
                vec![Op::Insert {
                    after: Entity::Element(Element {
                        member_type: None,
                        id: Id::new(),
                        name: name.clone(),
                        level: col.level,
                        material: mat,
                        kind: ElementKind::Footing {
                            position: base,
                            b: *b,
                            l: *l,
                            h: *h,
                        },
                        ext,
                    }),
                }]
            }
            Command::CreateWall {
                start,
                end,
                base,
                top,
                thickness,
                material,
                name,
                level,
            } => {
                if start
                    .iter()
                    .chain(end)
                    .chain([base, top, thickness])
                    .any(|v| !v.is_finite())
                {
                    return Err("wall coordinates and sizes must be finite".into());
                }
                let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
                let len = dx.hypot(dy);
                if len < 0.05 || *thickness <= 0.0 || *thickness >= len || top <= base {
                    return Err(
                        "a wall needs a base line longer than its thickness, a positive thickness and its top above its base"
                            .into(),
                    );
                }
                // the section's depth (the wall's length) along the base line
                let rotation = (-dx / len).atan2(dy / len).to_degrees().rem_euclid(360.0);
                let (cx, cy) = ((start[0] + end[0]) / 2.0, (start[1] + end[1]) / 2.0);
                let round = |v: f64| (v * 1e4).round() / 1e4;
                return Self::plan_one(
                    m,
                    &Command::CreateMember {
                        kind: MemberKind::Wall,
                        start: [cx, cy, *base],
                        end: [cx, cy, *top],
                        material: material.clone(),
                        section: SectionRef::Rectangular {
                            b: *thickness,
                            h: round(len),
                        },
                        name: name.clone(),
                        level: level.clone(),
                        rotation,
                        releases: None,
                        member_type: None,
                    },
                );
            }
            Command::CreateStripFooting {
                start,
                end,
                z,
                b,
                h,
                material,
                soil_pressure,
                friction,
                name,
                level,
            } => {
                let mat = Self::material_ref(material)
                    .filter(|m| m.family == MaterialFamily::Concrete)
                    .ok_or_else(|| format!("'{material}' is not a concrete class"))?;
                let pos = |v: f64| v.is_finite() && v > 0.0;
                if !(pos(*b) && pos(*h) && pos(*soil_pressure) && z.is_finite())
                    || start.iter().chain(end).any(|v| !v.is_finite())
                {
                    return Err("strip footing sizes and soil pressure must be positive".into());
                }
                friction_ok(*friction)?;
                let a = core_bim::Point3::new(start[0], start[1], *z);
                let c = core_bim::Point3::new(end[0], end[1], *z);
                if (c.x - a.x).hypot(c.y - a.y) < *b {
                    return Err("a strip footing is longer than it is wide".into());
                }
                Self::name_free(m, name)?;
                let level = level
                    .as_deref()
                    .map(|l| m.resolve_level(l))
                    .transpose()
                    .map_err(|e| e.to_string())?;
                let mut ext = std::collections::BTreeMap::new();
                ext.insert(
                    concrete_domain::strip_footing::EXT_KEY.to_string(),
                    soil_data(*soil_pressure, *friction),
                );
                vec![Op::Insert {
                    after: Entity::Element(Element {
                        member_type: None,
                        id: Id::new(),
                        name: name.clone(),
                        level,
                        material: mat,
                        kind: ElementKind::StripFooting {
                            axis: Line3::new(a, c),
                            b: *b,
                            h: *h,
                        },
                        ext,
                    }),
                }]
            }
            Command::CreatePileCap {
                column,
                b,
                l,
                h,
                material,
                piles,
                pile_diameter,
                pile_length,
                pile_capacity,
                name,
            } => {
                let mat = Self::material_ref(material)
                    .filter(|m| m.family == MaterialFamily::Concrete)
                    .ok_or_else(|| format!("'{material}' is not a concrete class"))?;
                let pos = |v: f64| v.is_finite() && v > 0.0;
                if ![b, l, h, pile_diameter, pile_length, pile_capacity]
                    .into_iter()
                    .all(|v| pos(*v))
                {
                    return Err(
                        "pile cap and pile sizes and the pile capacity must be positive".into(),
                    );
                }
                if piles.is_empty() || piles.len() > 50 {
                    return Err("a pile cap has between 1 and 50 piles".into());
                }
                let r = pile_diameter / 2.0;
                if piles.iter().any(|p| {
                    !(p[0].is_finite() && p[1].is_finite())
                        || p[0].abs() + r > b / 2.0 + 1e-9
                        || p[1].abs() + r > l / 2.0 + 1e-9
                }) {
                    return Err("every pile lies inside the plan of the cap".into());
                }
                for (i, p) in piles.iter().enumerate() {
                    if piles[..i]
                        .iter()
                        .any(|q| (p[0] - q[0]).hypot(p[1] - q[1]) < *pile_diameter)
                    {
                        return Err("piles overlap".into());
                    }
                }
                let col = el(column)?;
                if col.member_kind() != Some(MemberKind::Column) {
                    return Err("pile caps go under columns".into());
                }
                let base = col.axis().map(|a| a.lower()).ok_or("column without axis")?;
                let tol = core_bim::Tolerance::default();
                if m.elements.values().any(|e| match &e.kind {
                    ElementKind::Footing { position, .. }
                    | ElementKind::PileCap { position, .. } => position.approx_eq(&base, &tol),
                    _ => false,
                }) {
                    return Err(format!("{} already has a foundation", col.label()));
                }
                Self::name_free(m, name)?;
                let pile_names: Vec<Option<String>> = (1..=piles.len())
                    .map(|i| name.as_ref().map(|n| format!("{n}-{i}")))
                    .collect();
                for n in pile_names.iter().flatten() {
                    Self::name_free(m, &Some(n.clone()))?;
                }
                let mut ext = std::collections::BTreeMap::new();
                ext.insert(
                    concrete_domain::pile_cap::CAP_EXT.to_string(),
                    serde_json::json!({}),
                );
                let mut ops = vec![Op::Insert {
                    after: Entity::Element(Element {
                        member_type: None,
                        id: Id::new(),
                        name: name.clone(),
                        level: col.level,
                        material: mat.clone(),
                        kind: ElementKind::PileCap {
                            position: base,
                            b: *b,
                            l: *l,
                            h: *h,
                        },
                        ext,
                    }),
                }];
                for (p, pname) in piles.iter().zip(pile_names) {
                    let mut ext = std::collections::BTreeMap::new();
                    ext.insert(
                        concrete_domain::pile_cap::PILE_EXT.to_string(),
                        serde_json::json!({ "capacity": pile_capacity }),
                    );
                    ops.push(Op::Insert {
                        after: Entity::Element(Element {
                            member_type: None,
                            id: Id::new(),
                            name: pname,
                            level: col.level,
                            material: mat.clone(),
                            kind: ElementKind::Pile {
                                position: core_bim::Point3::new(
                                    base.x + p[0],
                                    base.y + p[1],
                                    base.z - h,
                                ),
                                diameter: *pile_diameter,
                                length: *pile_length,
                            },
                            ext,
                        }),
                    });
                }
                ops
            }
            Command::CreatePile {
                position,
                diameter,
                length,
                material,
                capacity,
                name,
                level,
            } => {
                let mat = Self::material_ref(material)
                    .filter(|m| m.family == MaterialFamily::Concrete)
                    .ok_or_else(|| format!("'{material}' is not a concrete class"))?;
                let pos = |v: f64| v.is_finite() && v > 0.0;
                if !(pos(*diameter) && pos(*length) && pos(*capacity))
                    || position.iter().any(|v| !v.is_finite())
                {
                    return Err("pile sizes and capacity must be positive".into());
                }
                Self::name_free(m, name)?;
                let level = level
                    .as_deref()
                    .map(|l| m.resolve_level(l))
                    .transpose()
                    .map_err(|e| e.to_string())?;
                let mut ext = std::collections::BTreeMap::new();
                ext.insert(
                    concrete_domain::pile_cap::PILE_EXT.to_string(),
                    serde_json::json!({ "capacity": capacity }),
                );
                vec![Op::Insert {
                    after: Entity::Element(Element {
                        member_type: None,
                        id: Id::new(),
                        name: name.clone(),
                        level,
                        material: mat,
                        kind: ElementKind::Pile {
                            position: core_bim::Point3::new(position[0], position[1], position[2]),
                            diameter: *diameter,
                            length: *length,
                        },
                        ext,
                    }),
                }]
            }
            Command::CreatePlate {
                outline,
                thickness,
                material,
                name,
                level,
            } => {
                let mat = Self::material_ref(material)
                    .filter(|m| m.family == MaterialFamily::Steel)
                    .ok_or_else(|| format!("'{material}' is not a steel grade"))?;
                check_plate_thickness(*thickness)?;
                let pts: Vec<core_bim::Point3> = outline
                    .iter()
                    .map(|p| core_bim::Point3::new(p[0], p[1], p[2]))
                    .collect();
                check_plate_outline(&pts)?;
                let lid = level
                    .as_deref()
                    .map(|l| m.resolve_level(l).map_err(|e| e.to_string()))
                    .transpose()?;
                if let Some(n) = name
                    && m.elements.values().any(|e| e.name.as_deref() == Some(n))
                {
                    return Err(format!("an element named '{n}' already exists"));
                }
                vec![Op::Insert {
                    after: Entity::Element(Element {
                        member_type: None,
                        id: Id::new(),
                        name: name.clone(),
                        level: lid,
                        material: mat,
                        kind: ElementKind::Plate {
                            outline: pts,
                            thickness: *thickness,
                        },
                        ext: Default::default(),
                    }),
                }]
            }
            Command::CreateRoof {
                outline,
                span,
                material,
                name,
                level,
            } => {
                let grade = material
                    .clone()
                    .or_else(|| crate::building::steel_grade(m))
                    .unwrap_or_else(|| "A36".to_string());
                let mat = Self::material_ref(&grade)
                    .ok_or_else(|| format!("'{grade}' is not a known material"))?;
                let pts = check_roof(outline, span)?;
                let lid = level
                    .as_deref()
                    .map(|l| m.resolve_level(l).map_err(|e| e.to_string()))
                    .transpose()?;
                if let Some(n) = name
                    && m.elements.values().any(|e| e.name.as_deref() == Some(n))
                {
                    return Err(format!("an element named '{n}' already exists"));
                }
                vec![Op::Insert {
                    after: Entity::Element(Element {
                        member_type: None,
                        id: Id::new(),
                        name: name.clone(),
                        level: lid,
                        material: mat,
                        kind: ElementKind::Roof {
                            outline: pts,
                            span: *span,
                        },
                        ext: Default::default(),
                    }),
                }]
            }
            Command::SetRoof {
                element,
                outline,
                span,
            } => {
                let before = el(element)?;
                let mut after = before.clone();
                let ElementKind::Roof {
                    outline: o,
                    span: s,
                } = &mut after.kind
                else {
                    return Err(format!("{} is not a roof", before.label()));
                };
                if let Some(sp) = span {
                    *s = *sp;
                }
                let current: Vec<[f64; 3]> = o.iter().map(|p| [p.x, p.y, p.z]).collect();
                *o = check_roof(outline.as_ref().unwrap_or(&current), s)?;
                vec![Op::Update {
                    before: Entity::Element(before),
                    after: Entity::Element(after),
                }]
            }
            Command::GenerateRoofWind { cases, cpi, roofs } => {
                let ids: Vec<Id> = roofs
                    .iter()
                    .map(|r| {
                        let e = el(r)?;
                        match e.kind {
                            ElementKind::Roof { .. } => Ok(e.id),
                            _ => Err(format!("{} is not a roof", e.label())),
                        }
                    })
                    .collect::<Result<_, String>>()?;
                let wind = crate::wind::roof_wind(m, cases, cpi, &ids)?;
                let on = |id: &Id| {
                    ids.contains(id)
                        || (ids.is_empty()
                            && matches!(m.elements[id].kind, ElementKind::Roof { .. }))
                };
                let mut ops: Vec<Op> = m
                    .panel_loads
                    .values()
                    .filter(|l| cases.contains_key(&l.case) && on(&l.element))
                    .map(|l| Op::Delete {
                        before: Entity::PanelLoad(l.clone()),
                    })
                    .collect();
                ops.extend(wind.loads.into_iter().map(|l| Op::Insert {
                    after: Entity::PanelLoad(l),
                }));
                // one direction at a time (RFC 0021)
                for before in cases.keys().filter_map(|c| m.load_cases.get(c)) {
                    let after = LoadCase {
                        exclusive_group: Some("wind".into()),
                        ..before.clone()
                    };
                    if before.exclusive_group.is_none() && after.validate().is_ok() {
                        ops.push(Op::Update {
                            before: Entity::LoadCase(before.clone()),
                            after: Entity::LoadCase(after),
                        });
                    }
                }
                ops
            }
            Command::SetPlateThickness { element, thickness } => {
                let before = el(element)?;
                let mut after = before.clone();
                match &mut after.kind {
                    ElementKind::Plate { thickness: t, .. } => *t = *thickness,
                    _ => return Err(format!("{} is not a plate", before.label())),
                }
                check_plate_thickness(*thickness)?;
                vec![Op::Update {
                    before: Entity::Element(before),
                    after: Entity::Element(after),
                }]
            }
            Command::CreateSlab {
                level,
                outline,
                thickness,
                material,
                name,
            } => {
                let mat = Self::material_ref(material)
                    .filter(|m| m.family == MaterialFamily::Concrete)
                    .ok_or_else(|| format!("'{material}' is not a concrete class"))?;
                if !(thickness.is_finite() && *thickness > 0.0 && *thickness < 2.0) {
                    return Err("slab thickness must be between 0 and 2 m".into());
                }
                if outline.len() < 3 || outline.iter().flatten().any(|v| !v.is_finite()) {
                    return Err("a slab outline needs at least 3 finite points".into());
                }
                let lid = m.resolve_level(level).map_err(|e| e.to_string())?;
                let z = m.levels.get(&lid).map(|l| l.elevation).unwrap_or(0.0);
                if let Some(n) = name
                    && m.elements.values().any(|e| e.name.as_deref() == Some(n))
                {
                    return Err(format!("an element named '{n}' already exists"));
                }
                vec![Op::Insert {
                    after: Entity::Element(Element {
                        member_type: None,
                        id: Id::new(),
                        name: name.clone(),
                        level: Some(lid),
                        material: mat,
                        kind: ElementKind::Slab {
                            outline: outline
                                .iter()
                                .map(|p| core_bim::Point3::new(p[0], p[1], z))
                                .collect(),
                            thickness: *thickness,
                        },
                        ext: Default::default(),
                    }),
                }]
            }
            Command::CreateConnection {
                members,
                material,
                spec,
                name,
            } => {
                use steel_domain::connection::{ConnectionSpec, ConnectionTemplate};
                let mat = Self::material_ref(material)
                    .filter(|m| m.family == MaterialFamily::Steel)
                    .ok_or_else(|| format!("'{material}' is not a steel grade"))?;
                // a catalog plate ("CH 25") gives the template its thickness
                let mut spec = spec.clone();
                let ws = crate::workspace::of(m);
                steel_domain::connection::apply_plate(&mut spec, ws.plates())?;
                if members.is_empty() {
                    return Err("a connection needs its supported member".into());
                }
                let ids = members
                    .iter()
                    .map(|r| el(r).map(|e| e.id))
                    .collect::<Result<Vec<_>, _>>()?;
                let supported = el(&members[0])?;
                // values left out or "auto" follow the supported member (RFC 0019)
                let det = crate::components::Detailing::of_model(m);
                crate::connection_auto::prepare(&mut spec, ws, &det)?;
                crate::connection_auto::resolve(m, &supported, &mut spec)?;
                let spec: ConnectionSpec = serde_json::from_value(spec)
                    .map_err(|e| format!("invalid connection spec: {e}"))?;
                spec.validate()?;
                let Some(kind) = supported.member_kind() else {
                    return Err("the first member of a connection must be a member".into());
                };
                if supported.material.family != MaterialFamily::Steel {
                    return Err("connections are checked on steel members".into());
                }
                match (&spec.template, kind) {
                    (ConnectionTemplate::BasePlate { .. }, MemberKind::Column) => {}
                    (ConnectionTemplate::BasePlate { .. }, _) => {
                        return Err("base plates go on columns".into());
                    }
                    (ConnectionTemplate::RodEnd { .. }, MemberKind::Brace) => {}
                    (ConnectionTemplate::RodEnd { .. }, _) => {
                        return Err("rod ends go on braces (tension rods)".into());
                    }
                    (
                        ConnectionTemplate::ClipAngle { .. } | ConnectionTemplate::SeatAngle { .. },
                        MemberKind::Beam,
                    ) => {}
                    (
                        ConnectionTemplate::ClipAngle { .. } | ConnectionTemplate::SeatAngle { .. },
                        _,
                    ) => {
                        return Err("clip and seat angles go on beams".into());
                    }
                    (_, MemberKind::Column) => {
                        return Err(
                            "shear tabs, end plates, gussets and anchor plates go on beams or braces"
                                .into(),
                        );
                    }
                    _ => {}
                }
                if let Some(n) = name
                    && m.elements.values().any(|e| e.name.as_deref() == Some(n))
                {
                    return Err(format!("an element named '{n}' already exists"));
                }
                // one connection per member end: a second base plate under a column, or a
                // second fin plate on a beam end, is a mistake (edit the one there instead)
                if let Some(axis) = supported.axis() {
                    let here = spec.end(axis.start.z, axis.end.z);
                    let taken = m.elements.values().find(|e| match &e.kind {
                        ElementKind::Connection {
                            members, params, ..
                        } => {
                            members.first() == Some(&supported.id)
                                && ConnectionSpec::from_params(params)
                                    .is_ok_and(|s| s.end(axis.start.z, axis.end.z) == here)
                        }
                        _ => false,
                    });
                    if let Some(other) = taken {
                        return Err(format!(
                            "{} already has a connection at that end ({}); edit or delete it first",
                            supported.label(),
                            other.label()
                        ));
                    }
                }
                let (template, params) = spec.to_params();
                vec![Op::Insert {
                    after: Entity::Element(Element {
                        member_type: None,
                        id: Id::new(),
                        name: name.clone(),
                        level: supported.level,
                        material: mat,
                        kind: ElementKind::Connection {
                            template,
                            members: ids,
                            params,
                        },
                        ext: Default::default(),
                    }),
                }]
            }
            Command::SetConnection { connection, params } => {
                use steel_domain::connection::ConnectionSpec;
                let before = el(connection)?;
                let ElementKind::Connection {
                    members,
                    params: stored,
                    ..
                } = &before.kind
                else {
                    return Err(format!("{} is not a connection", before.label()));
                };
                let old = serde_json::Value::Object(stored.clone().into_iter().collect());
                let mut spec = crate::connection_auto::merge(&old, params)?;
                let ws = crate::workspace::of(m);
                steel_domain::connection::apply_plate(&mut spec, ws.plates())?;
                let supported = members
                    .first()
                    .and_then(|id| m.elements.get(id))
                    .ok_or("the connection has lost its supported member")?;
                let det = crate::components::Detailing::of_model(m);
                crate::connection_auto::prepare(&mut spec, ws, &det)?;
                crate::connection_auto::resolve(m, supported, &mut spec)?;
                let spec: ConnectionSpec = serde_json::from_value(spec)
                    .map_err(|e| format!("invalid connection spec: {e}"))?;
                spec.validate()?;
                // moved to the other end: that end must be free
                if let Some(axis) = supported.axis() {
                    let (z0, z1) = (axis.start.z, axis.end.z);
                    let here = spec.end(z0, z1);
                    let taken = m.elements.values().find(|e| match &e.kind {
                        ElementKind::Connection {
                            members: ms,
                            params: p,
                            ..
                        } => {
                            e.id != before.id
                                && ms.first() == Some(&supported.id)
                                && ConnectionSpec::from_params(p)
                                    .is_ok_and(|s| s.end(z0, z1) == here)
                        }
                        _ => false,
                    });
                    if let Some(other) = taken {
                        return Err(format!(
                            "{} already has a connection at that end ({})",
                            supported.label(),
                            other.label()
                        ));
                    }
                }
                let (template, fresh) = spec.to_params();
                if &fresh == stored {
                    return Ok(vec![]);
                }
                let mut after = before.clone();
                after.kind = ElementKind::Connection {
                    template,
                    members: members.clone(),
                    params: fresh,
                };
                vec![Op::Update {
                    before: Entity::Element(before),
                    after: Entity::Element(after),
                }]
            }
            Command::CreateComponent { spec, name } => {
                use crate::components::{self, EXT_KEY, NON_STRUCTURAL};
                let ws = crate::workspace::of(m);
                let taken = |n: &str| {
                    let dash = format!("{n}-");
                    !components::parts(m, n).is_empty()
                        || m.elements.values().any(|e| {
                            e.name
                                .as_deref()
                                .is_some_and(|x| x == n || x.starts_with(&dash))
                        })
                };
                let name = match name {
                    Some(n) if taken(n) => {
                        return Err(format!("a component or element named '{n}' already exists"));
                    }
                    Some(n) => n.clone(),
                    None => (1..)
                        .map(|i| format!("{}{i}", spec.prefix()))
                        .find(|n| !taken(n))
                        .expect("a free mark"),
                };
                let exp = components::expand(m, ws, spec, &name)?;
                let mut scratch = m.clone();
                let mut ops = Vec::new();
                let run =
                    |c: &Command, scratch: &mut Model, ops: &mut Vec<Op>| -> Result<(), String> {
                        let o = Self::plan_one(scratch, &c.normalized())?;
                        for op in &o {
                            scratch.apply_op(op).map_err(|e| e.to_string())?;
                        }
                        ops.extend(o);
                        Ok(())
                    };
                for c in &exp.commands {
                    run(c, &mut scratch, &mut ops)?;
                }
                // the loads it adds are remembered, so deleting it takes them away
                let loads: Vec<String> = ops
                    .iter()
                    .filter_map(|o| match o {
                        Op::Insert {
                            after: Entity::MemberLoad(l),
                        } => Some(l.id.to_string()),
                        Op::Insert {
                            after: Entity::PanelLoad(l),
                        } => Some(l.id.to_string()),
                        _ => None,
                    })
                    .collect();
                let tag = serde_json::json!({
                    "id": Id::new().to_string(),
                    "component": spec.kind(),
                    "name": name,
                    "spec": spec,
                    "loads": loads,
                });
                for p in &exp.parts {
                    let c = Command::SetExtension {
                        element: p.clone(),
                        key: EXT_KEY.into(),
                        value: tag.clone(),
                    };
                    run(&c, &mut scratch, &mut ops)?;
                }
                for p in &exp.non_structural {
                    let c = Command::SetExtension {
                        element: p.clone(),
                        key: NON_STRUCTURAL.into(),
                        value: true.into(),
                    };
                    run(&c, &mut scratch, &mut ops)?;
                }
                ops
            }
            Command::Generate {
                plugin,
                generator,
                params,
                selection,
            } => {
                let ws = crate::workspace::of(m);
                let cmds = crate::plugins::requests::generate(
                    m, ws, plugin, generator, params, selection,
                )?;
                let mut scratch = m.clone();
                let mut ops = Vec::new();
                for (i, c) in cmds.iter().enumerate() {
                    let o = Self::plan_command(&scratch, &c.normalized()).map_err(|e| {
                        format!(
                            "{plugin}:{generator}: command {} ({}): {e}",
                            i + 1,
                            c.op_name()
                        )
                    })?;
                    for op in &o {
                        scratch.apply_op(op).map_err(|e| e.to_string())?;
                    }
                    ops.extend(o);
                }
                ops
            }
            Command::DeleteComponent { component } => {
                use crate::components;
                let ids: std::collections::BTreeSet<Id> =
                    components::parts(m, component).into_iter().collect();
                let Some(first) = ids.iter().next().map(|id| &m.elements[id]) else {
                    return Err(format!("no component '{component}'"));
                };
                let recorded: Vec<String> = components::part_of(first)
                    .and_then(|(_, v)| v.get("loads")?.as_array().cloned())
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect();
                let mut ops = Vec::new();
                // connections on its parts first (its own and any added later), then loads,
                // then the parts
                for e in m.elements.values() {
                    if let ElementKind::Connection { members, .. } = &e.kind
                        && (ids.contains(&e.id) || members.iter().any(|x| ids.contains(x)))
                    {
                        ops.push(Op::Delete {
                            before: Entity::Element(e.clone()),
                        });
                    }
                }
                for l in m.member_loads.values() {
                    if ids.contains(&l.element) || recorded.contains(&l.id.to_string()) {
                        ops.push(Op::Delete {
                            before: Entity::MemberLoad(l.clone()),
                        });
                    }
                }
                for l in m.panel_loads.values() {
                    if ids.contains(&l.element) || recorded.contains(&l.id.to_string()) {
                        ops.push(Op::Delete {
                            before: Entity::PanelLoad(l.clone()),
                        });
                    }
                }
                for id in &ids {
                    let e = &m.elements[id];
                    if !matches!(e.kind, ElementKind::Connection { .. }) {
                        ops.push(Op::Delete {
                            before: Entity::Element(e.clone()),
                        });
                    }
                }
                ops
            }
            Command::SetRotation { element, degrees } => {
                let before = el(element)?;
                if !degrees.is_finite() {
                    return Err("rotation must be finite".into());
                }
                let mut after = before.clone();
                match &mut after.kind {
                    ElementKind::Member { rotation, .. } => *rotation = degrees.rem_euclid(360.0),
                    _ => return Err("element is not a member".into()),
                }
                if after == before {
                    return Ok(vec![]);
                }
                vec![Op::Update {
                    before: Entity::Element(before),
                    after: Entity::Element(after),
                }]
            }
            Command::SetReleases {
                element,
                releases: r,
            } => {
                let before = el(element)?;
                let mut after = before.clone();
                match &mut after.kind {
                    ElementKind::Member { releases, .. } => *releases = *r,
                    _ => return Err("element is not a member".into()),
                }
                if after == before {
                    return Ok(vec![]);
                }
                vec![Op::Update {
                    before: Entity::Element(before),
                    after: Entity::Element(after),
                }]
            }
            Command::SetSection { element, section } => {
                let before = el(element)?;
                let mut after = before.clone();
                let kind = match &mut after.kind {
                    ElementKind::Member {
                        section: s, kind, ..
                    } => {
                        *s = section.clone();
                        *kind
                    }
                    _ => return Err("element has no section".into()),
                };
                DomainResolver.resolve(&after)?;
                // a typed member moves to the type with its new section
                let mut fresh = Vec::new();
                if before.member_type.is_some() {
                    after.member_type = Some(Self::type_for(
                        m,
                        kind,
                        &after.material,
                        section,
                        &mut fresh,
                    ));
                }
                let mut ops = Self::insert_types(fresh);
                ops.push(Op::Update {
                    before: Entity::Element(before),
                    after: Entity::Element(after),
                });
                ops
            }
            Command::SetAxis {
                element,
                start,
                end,
            } => {
                let before = el(element)?;
                let mut after = before.clone();
                if start.iter().chain(end.iter()).any(|v| !v.is_finite()) {
                    return Err("coordinates must be finite".into());
                }
                match &mut after.kind {
                    ElementKind::Member { axis, .. } => {
                        *axis = Line3::new(Point3::from(*start), Point3::from(*end));
                    }
                    _ => return Err("element is not a member".into()),
                }
                if after == before {
                    return Ok(vec![]);
                }
                vec![Op::Update {
                    before: Entity::Element(before),
                    after: Entity::Element(after),
                }]
            }
            Command::Rename { element, name } => {
                let before = el(element)?;
                if m.elements
                    .values()
                    .any(|e| e.name.as_deref() == Some(name.as_str()) && e.id != before.id)
                {
                    return Err(format!("an element named '{name}' already exists"));
                }
                let mut after = before.clone();
                after.name = Some(name.clone());
                vec![Op::Update {
                    before: Entity::Element(before),
                    after: Entity::Element(after),
                }]
            }
            Command::DeleteElement { element } => {
                let e = el(element)?;
                let referencing: Vec<String> = m
                    .elements
                    .values()
                    .filter(|x| matches!(&x.kind, ElementKind::Connection { members, .. } if members.contains(&e.id)))
                    .map(|x| x.label())
                    .collect();
                if !referencing.is_empty() {
                    return Err(format!(
                        "referenced by connections {referencing:?}; delete them first"
                    ));
                }
                // cascade: loads applied to the member, slab or wall
                let mut ops: Vec<Op> = m
                    .member_loads
                    .values()
                    .filter(|l| l.element == e.id)
                    .map(|l| Op::Delete {
                        before: Entity::MemberLoad(l.clone()),
                    })
                    .collect();
                ops.extend(
                    m.panel_loads
                        .values()
                        .filter(|l| l.element == e.id)
                        .map(|l| Op::Delete {
                            before: Entity::PanelLoad(l.clone()),
                        }),
                );
                ops.push(Op::Delete {
                    before: Entity::Element(e),
                });
                ops
            }
            Command::AddMemberLoad {
                element,
                case,
                q,
                direction,
                kind,
                a,
                b,
                q2,
                projected,
                dt,
                dt_y,
                dt_z,
            } => {
                let e = el(element)?;
                let Some(axis) = e.axis().filter(|_| e.member_kind().is_some()) else {
                    return Err(format!(
                        "{} is not a member: member loads go on beams, columns, braces and walls (loads on slabs, and over a wall's face, with add_panel_load)",
                        e.label()
                    ));
                };
                if !m.load_cases.contains_key(case) {
                    return Err(format!("unknown load case '{case}'"));
                }
                let q = check_member_load(
                    *kind,
                    *q,
                    *direction,
                    (*a, *b, *q2),
                    *projected,
                    (*dt, *dt_y, *dt_z),
                    axis.length(),
                )?;
                vec![Op::Insert {
                    after: Entity::MemberLoad(MemberLoad {
                        kind: *kind,
                        a: *a,
                        b: *b,
                        q2: *q2,
                        projected: *projected,
                        dt: dt.unwrap_or(0.0),
                        dt_y: dt_y.unwrap_or(0.0),
                        dt_z: dt_z.unwrap_or(0.0),
                        ..MemberLoad::uniform(e.id, case, q, *direction)
                    }),
                }]
            }
            Command::AddImposedDisplacement {
                position,
                case,
                translation,
                rotation,
            } => {
                if !m.load_cases.contains_key(case) {
                    return Err(format!("unknown load case '{case}'"));
                }
                if position
                    .iter()
                    .chain(translation)
                    .chain(rotation)
                    .any(|v| !v.is_finite())
                {
                    return Err("values must be finite".into());
                }
                if translation.iter().chain(rotation).all(|v| *v == 0.0) {
                    return Err(
                        "an imposed displacement needs a non-zero translation (m) or rotation (rad), e.g. {\"op\": \"add_imposed_displacement\", \"position\": [6, 0, 0], \"case\": \"R\", \"translation\": [0, 0, -0.01]}"
                            .into(),
                    );
                }
                vec![Op::Insert {
                    after: Entity::ImposedDisplacement(core_bim::ImposedDisplacement {
                        id: Id::new(),
                        position: (*position).into(),
                        case: case.clone(),
                        translation: *translation,
                        rotation: *rotation,
                    }),
                }]
            }
            Command::AddPanelLoad {
                element,
                case,
                kind,
                direction,
                q,
                q2,
                points,
                gamma,
                z0,
                dt,
                dt_t,
                projected,
            } => {
                let e = el(element)?;
                if !m.load_cases.contains_key(case) {
                    return Err(format!("unknown load case '{case}'"));
                }
                let load = check_panel_load(
                    &e,
                    core_bim::PanelLoad {
                        direction: *direction,
                        q2: *q2,
                        points: points.clone(),
                        gamma: *gamma,
                        z0: *z0,
                        dt: dt.unwrap_or(0.0),
                        dt_t: dt_t.unwrap_or(0.0),
                        projected: *projected,
                        ..core_bim::PanelLoad::new(e.id, case, *kind, q.unwrap_or(0.0))
                    },
                    (q.is_some(), dt.is_some() || dt_t.is_some()),
                )?;
                vec![Op::Insert {
                    after: Entity::PanelLoad(load),
                }]
            }
            Command::AddNodalLoad {
                position,
                case,
                force,
                moment,
            } => {
                if !m.load_cases.contains_key(case) {
                    return Err(format!("unknown load case '{case}'"));
                }
                if position
                    .iter()
                    .chain(force)
                    .chain(moment)
                    .any(|v| !v.is_finite())
                {
                    return Err("values must be finite".into());
                }
                vec![Op::Insert {
                    after: Entity::NodalLoad(core_bim::NodalLoad {
                        id: Id::new(),
                        position: (*position).into(),
                        case: case.clone(),
                        force: *force,
                        moment: *moment,
                    }),
                }]
            }
            Command::CreateLoadCase {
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
            } => {
                let id = id.trim();
                if id.is_empty() || id.contains(char::is_whitespace) {
                    return Err("load case ids are short names without spaces, e.g. 'W1'".into());
                }
                if m.load_cases.contains_key(id) {
                    return Err(format!("load case '{id}' already exists"));
                }
                let case = LoadCase {
                    category: *category,
                    gamma: *gamma,
                    gamma_fav: *gamma_fav,
                    psi0: *psi0,
                    psi1: *psi1,
                    psi2: *psi2,
                    reverses_permanent: *reverses_permanent,
                    exclusive_group: exclusive_group.clone(),
                    ..LoadCase::new(id, *nature, description.clone())
                };
                case.validate()?;
                vec![Op::Insert {
                    after: Entity::LoadCase(case),
                }]
            }
            Command::UpdateLoadCase {
                id,
                description,
                category,
                gamma,
                gamma_fav,
                psi0,
                psi1,
                psi2,
                reverses_permanent,
                exclusive_group,
                clear,
            } => {
                use crate::LoadCaseField as F;
                let before = m.load_cases.get(id.trim()).ok_or_else(|| {
                    format!(
                        "unknown load case '{id}' (the cases are: {})",
                        m.load_cases.keys().cloned().collect::<Vec<_>>().join(", ")
                    )
                })?;
                let given = [
                    (F::Category, category.is_some()),
                    (F::Gamma, gamma.is_some()),
                    (F::GammaFav, gamma_fav.is_some()),
                    (F::Psi0, psi0.is_some()),
                    (F::Psi1, psi1.is_some()),
                    (F::Psi2, psi2.is_some()),
                    (F::ExclusiveGroup, exclusive_group.is_some()),
                ];
                if let Some((f, _)) = given.iter().find(|(f, set)| *set && clear.contains(f)) {
                    return Err(format!(
                        "'{}' is both set and cleared: give one or the other",
                        f.id()
                    ));
                }
                if clear.is_empty()
                    && description.is_none()
                    && reverses_permanent.is_none()
                    && given.iter().all(|(_, set)| !set)
                {
                    return Err("nothing to change: give the fields to set or to clear".into());
                }
                let mut after = before.clone();
                for f in clear {
                    match f {
                        F::Category => after.category = None,
                        F::Gamma => after.gamma = None,
                        F::GammaFav => after.gamma_fav = None,
                        F::Psi0 => after.psi0 = None,
                        F::Psi1 => after.psi1 = None,
                        F::Psi2 => after.psi2 = None,
                        F::ExclusiveGroup => after.exclusive_group = None,
                    }
                }
                if let Some(d) = description {
                    after.description = d.clone();
                }
                after.category = category.or(after.category);
                after.gamma = gamma.or(after.gamma);
                after.gamma_fav = gamma_fav.or(after.gamma_fav);
                after.psi0 = psi0.or(after.psi0);
                after.psi1 = psi1.or(after.psi1);
                after.psi2 = psi2.or(after.psi2);
                after.reverses_permanent = reverses_permanent.unwrap_or(after.reverses_permanent);
                if exclusive_group.is_some() {
                    after.exclusive_group = exclusive_group.clone();
                }
                after.validate()?;
                if &after == before {
                    vec![]
                } else {
                    vec![Op::Update {
                        before: Entity::LoadCase(before.clone()),
                        after: Entity::LoadCase(after),
                    }]
                }
            }
            Command::SetDetailingSettings(patch) => {
                if patch.is_empty() {
                    return Err("nothing to change: give the settings to change, e.g. \
                         {\"bolt_system\": \"metric\"}"
                        .into());
                }
                let series = crate::workspace::of(m).bolts();
                for (name, anchor) in [(&patch.bolt, false), (&patch.anchor, true)] {
                    let Some(Some(name)) = name else { continue };
                    match series.and_then(|s| s.grade(name)) {
                        None => {
                            let known = series
                                .map(|s| {
                                    s.grades()
                                        .iter()
                                        .filter(|g| g.anchor == anchor)
                                        .map(|g| g.standard.as_str())
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                })
                                .unwrap_or_default();
                            return Err(format!(
                                "'{name}' is not in the workspace's bolt series ({known})"
                            ));
                        }
                        Some(g) if g.anchor != anchor => {
                            return Err(if anchor {
                                format!("'{name}' is a structural bolt, not an anchor rod")
                            } else {
                                format!("'{name}' is an anchor rod, not a structural bolt")
                            });
                        }
                        Some(_) => {}
                    }
                }
                let before = m.detailing.clone();
                patch.concrete(&before.concrete)?;
                let after = patch.apply(before.clone());
                if after == before {
                    vec![]
                } else {
                    vec![Op::Update {
                        before: Entity::DetailingSettings(before),
                        after: Entity::DetailingSettings(after),
                    }]
                }
            }
            Command::SetBuilding { name, settings } => {
                let mut ops = vec![];
                if let Some(name) = name {
                    let name = name.trim();
                    if name.is_empty() {
                        return Err("the project name cannot be empty".into());
                    }
                    if name != m.info.name {
                        let mut after = m.info.clone();
                        after.name = name.to_string();
                        ops.push(Op::Update {
                            before: Entity::ProjectInfo(m.info.clone()),
                            after: Entity::ProjectInfo(after),
                        });
                    }
                }
                let current = m.building.clone().unwrap_or_default();
                let after = match settings {
                    Some(p) => crate::building::patched(&current, p, crate::workspace::of(m))?,
                    None => current,
                };
                match &m.building {
                    None => ops.push(Op::Insert {
                        after: Entity::Building(after),
                    }),
                    Some(before) if *before != after => ops.push(Op::Update {
                        before: Entity::Building(before.clone()),
                        after: Entity::Building(after),
                    }),
                    Some(_) => {}
                }
                if ops.is_empty() && name.is_none() && settings.is_none() {
                    return Err("nothing to change: give a name or the settings to change,                          e.g. {\"settings\": {\"criteria\": {\"floor_deflection\": 350}}}"
                        .into());
                }
                ops
            }
            Command::SetCombinationSettings { nbr8681 } => {
                if nbr8681.is_empty() {
                    return Err("nothing to change: give the settings to change, e.g. \
                         {\"nbr8681\": {\"approach\": \"separated\"}}"
                        .into());
                }
                let before = m.combination_settings;
                let after = core_bim::CombinationSettings {
                    nbr8681: nbr8681.apply(before.nbr8681),
                };
                if after == before {
                    vec![]
                } else {
                    vec![Op::Update {
                        before: Entity::CombinationSettings(before),
                        after: Entity::CombinationSettings(after),
                    }]
                }
            }
            Command::DeleteLoad { load } => {
                let find = |ids: Vec<Id>| -> Result<Option<Id>, String> {
                    let hits: Vec<Id> = ids
                        .into_iter()
                        .filter(|i| {
                            i.to_string() == *load || i.to_string().starts_with(load.as_str())
                        })
                        .collect();
                    match hits.len() {
                        0 => Ok(None),
                        1 => Ok(Some(hits[0])),
                        _ => Err(format!(
                            "'{load}' matches several loads; use a longer prefix"
                        )),
                    }
                };
                if load.len() < 4 {
                    return Err("give at least 4 characters of the load id".into());
                }
                let all: Vec<(Id, Entity)> = m
                    .member_loads
                    .values()
                    .map(|l| (l.id, Entity::MemberLoad(l.clone())))
                    .chain(
                        m.nodal_loads
                            .values()
                            .map(|l| (l.id, Entity::NodalLoad(l.clone()))),
                    )
                    .chain(
                        m.imposed_displacements
                            .values()
                            .map(|l| (l.id, Entity::ImposedDisplacement(l.clone()))),
                    )
                    .chain(
                        m.panel_loads
                            .values()
                            .map(|l| (l.id, Entity::PanelLoad(l.clone()))),
                    )
                    .collect();
                match find(all.iter().map(|x| x.0).collect())? {
                    Some(id) => vec![Op::Delete {
                        before: all
                            .into_iter()
                            .find(|x| x.0 == id)
                            .map(|x| x.1)
                            .expect("found"),
                    }],
                    None => return Err(format!("no load matches '{load}'")),
                }
            }
            Command::CreateGridLine {
                name,
                direction,
                offset,
                look,
            } => {
                let look = grid_look(m, look.as_ref())?;
                if name.trim().is_empty() {
                    return Err("grid name must not be empty".into());
                }
                if m.grids.values().any(|g| &g.name == name) {
                    return Err(format!("grid line '{name}' already exists"));
                }
                if !offset.is_finite() {
                    return Err("offset must be finite".into());
                }
                vec![Op::Insert {
                    after: Entity::Grid(GridLine {
                        id: Id::new(),
                        name: name.clone(),
                        direction: *direction,
                        offset: *offset,
                        shape: None,
                        look,
                    }),
                }]
            }
            Command::CreateGridCurve { name, shape, look } => {
                let look = grid_look(m, look.as_ref())?;
                if name.trim().is_empty() {
                    return Err("grid name must not be empty".into());
                }
                if m.grids.values().any(|g| &g.name == name) {
                    return Err(format!("grid line '{name}' already exists"));
                }
                shape.validate()?;
                vec![Op::Insert {
                    after: Entity::Grid(GridLine {
                        id: Id::new(),
                        name: name.clone(),
                        direction: GridDirection::X,
                        offset: 0.0,
                        shape: Some(*shape),
                        look,
                    }),
                }]
            }
            Command::DeleteGridLine { grid } => {
                let id = m.resolve_grid(grid).map_err(|e| e.to_string())?;
                vec![Op::Delete {
                    before: Entity::Grid(m.grids[&id].clone()),
                }]
            }
            Command::CreateUnderlay {
                level,
                name,
                source,
                format,
                unit_scale,
                layers,
                offset,
                rotation,
            } => {
                let level = m.resolve_level(level).map_err(|e| e.to_string())?;
                if name.trim().is_empty() {
                    return Err("underlay name must not be empty".into());
                }
                check_underlay_geometry(*unit_scale, layers, *offset, *rotation)?;
                vec![Op::Insert {
                    after: Entity::Underlay(core_bim::Underlay {
                        id: Id::new(),
                        level,
                        name: name.trim().to_string(),
                        source: source.clone(),
                        format: format.to_lowercase(),
                        unit_scale: *unit_scale,
                        offset: *offset,
                        rotation: core_bim::underlay::normalize_deg(*rotation),
                        opacity: 0.6,
                        visible: true,
                        locked: false,
                        layers: layers.clone(),
                    }),
                }]
            }
            Command::SetUnderlay {
                underlay,
                name,
                level,
                offset,
                rotation,
                opacity,
                visible,
                locked,
                layers_visible,
                source,
                unit_scale,
                layers,
            } => {
                let id = m.resolve_underlay(underlay).map_err(|e| e.to_string())?;
                let before = m.underlays[&id].clone();
                let mut u = before.clone();
                if let Some(n) = name {
                    if n.trim().is_empty() {
                        return Err("underlay name must not be empty".into());
                    }
                    u.name = n.trim().to_string();
                }
                if let Some(l) = level {
                    u.level = m.resolve_level(l).map_err(|e| e.to_string())?;
                }
                if let Some(o) = offset {
                    u.offset = *o;
                }
                if let Some(r) = rotation {
                    u.rotation = core_bim::underlay::normalize_deg(*r);
                }
                if let Some(o) = opacity {
                    if !(0.0..=1.0).contains(o) {
                        return Err("opacity must be between 0 and 1".into());
                    }
                    u.opacity = *o;
                }
                if let Some(v) = visible {
                    u.visible = *v;
                }
                if let Some(k) = locked {
                    u.locked = *k;
                }
                if let Some(s) = source {
                    u.source = s.clone();
                }
                if let Some(k) = unit_scale {
                    u.unit_scale = *k;
                }
                if let Some(ls) = layers {
                    // a reload keeps the layers' visibility by name
                    let shown: BTreeMap<&str, bool> = u
                        .layers
                        .iter()
                        .map(|l| (l.name.as_str(), l.visible))
                        .collect();
                    let mut ls = ls.clone();
                    for l in &mut ls {
                        if let Some(v) = shown.get(l.name.as_str()) {
                            l.visible = *v;
                        }
                    }
                    u.layers = ls;
                }
                for (layer, v) in layers_visible {
                    let l = u
                        .layers
                        .iter_mut()
                        .find(|l| &l.name == layer)
                        .ok_or_else(|| format!("underlay '{}' has no layer '{layer}'", u.name))?;
                    l.visible = *v;
                }
                check_underlay_geometry(u.unit_scale, &u.layers, u.offset, u.rotation)?;
                if u == before {
                    return Err("nothing to change".into());
                }
                vec![Op::Update {
                    before: Entity::Underlay(before),
                    after: Entity::Underlay(u),
                }]
            }
            Command::AlignUnderlay { underlay, from, to } => {
                let id = m.resolve_underlay(underlay).map_err(|e| e.to_string())?;
                let before = m.underlays[&id].clone();
                if from.is_empty() || from.len() != to.len() || from.len() > 2 {
                    return Err("align takes one or two pairs of points (from → to)".into());
                }
                if from.iter().chain(to).flatten().any(|v| !v.is_finite()) {
                    return Err("points must be finite".into());
                }
                let (offset, rotation) = before
                    .aligned(from, to)
                    .ok_or("align takes one or two pairs of points")?;
                let mut u = before.clone();
                u.offset = offset;
                u.rotation = rotation;
                vec![Op::Update {
                    before: Entity::Underlay(before),
                    after: Entity::Underlay(u),
                }]
            }
            Command::DeleteUnderlay { underlay } => {
                let id = m.resolve_underlay(underlay).map_err(|e| e.to_string())?;
                vec![Op::Delete {
                    before: Entity::Underlay(m.underlays[&id].clone()),
                }]
            }
            Command::CreateDimension { .. }
            | Command::CreateText { .. }
            | Command::CreateTag { .. }
            | Command::SetAnnotation { .. }
            | Command::DeleteAnnotation { .. }
            | Command::SetViewScale { .. } => crate::annotations::plan(m, cmd)?,
            Command::CreateSheet { .. }
            | Command::SetSheet { .. }
            | Command::DuplicateSheet { .. }
            | Command::DeleteSheet { .. }
            | Command::PlaceOnSheet { .. }
            | Command::SetSheetItem { .. }
            | Command::RemoveFromSheet { .. }
            | Command::AddSheetRevision { .. }
            | Command::RenumberSheets { .. }
            | Command::ImportTitleBlock { .. }
            | Command::ImportImage { .. }
            | Command::DeleteImage { .. }
            | Command::SetVariable { .. }
            | Command::DeleteVariable { .. }
            | Command::GenerateSheets { .. } => crate::sheets::plan(m, cmd)?,
            Command::SetExtension {
                element,
                key,
                value,
            } => {
                if !key.contains('.') {
                    return Err(
                        "extension keys must be namespaced, e.g. 'concrete.reinforcement'".into(),
                    );
                }
                // the bar grades a concrete design names must be in a rebar series (RFC 0011 §1)
                if key.starts_with("concrete.")
                    && let Some(o) = value.as_object()
                {
                    for field in ["grade", "stirrup_grade", "tie_grade"] {
                        let Some(v) = o.get(field).filter(|v| !v.is_null()) else {
                            continue;
                        };
                        let name = v.as_str().unwrap_or_default();
                        let ws = crate::workspace::of(m);
                        if !ws.offers_rebar(name) {
                            return Err(format!(
                                "{key}.{field}: '{name}' is not a bar grade of the environment \
                                 '{}' ({})",
                                ws.id,
                                ws.rebar_grades.join(", ")
                            ));
                        }
                    }
                }
                // welded mesh (RFC 0011 §7): slab and wall layers only, one mesh per face
                if key == concrete_domain::slab::EXT_KEY {
                    let r: concrete_domain::slab::SlabReinforcement =
                        serde_json::from_value(value.clone()).map_err(|e| format!("{key}: {e}"))?;
                    concrete_domain::slab::mesh_pairs(&[
                        ("bottom", Some(r.bottom_x), Some(r.bottom_y)),
                        ("top", r.top_x, r.top_y),
                    ])
                    .map_err(|e| format!("{key}: {e}"))?;
                } else if key == concrete_domain::wall::EXT_KEY {
                    let r: concrete_domain::wall::WallReinforcement =
                        serde_json::from_value(value.clone()).map_err(|e| format!("{key}: {e}"))?;
                    concrete_domain::slab::mesh_pairs(&[(
                        "wall's",
                        Some(r.vertical),
                        Some(r.horizontal),
                    )])
                    .map_err(|e| format!("{key}: {e}"))?;
                } else if key.starts_with("concrete.") && value.to_string().contains("\"mesh\"") {
                    return Err(format!(
                        "{key}: welded mesh is for slab and wall reinforcement layers"
                    ));
                }
                if key == concrete_domain::reinforcement::EXT_KEY
                    && serde_json::from_value::<concrete_domain::reinforcement::BeamReinforcement>(
                        value.clone(),
                    )
                    .is_err()
                {
                    return Err("value does not match concrete.reinforcement schema".into());
                }
                if key == concrete_domain::reinforcement::COLUMN_EXT_KEY {
                    let c: concrete_domain::reinforcement::ColumnReinforcement =
                        serde_json::from_value(value.clone()).map_err(|_| {
                            "value does not match concrete.column_reinforcement: {\"bars\": \
                             {\"count\", \"diameter\"}, \"tie_diameter\", \"tie_spacing\", \"cover\", \"ties_through_joint\" (optional, \
                             default true)}"
                                .to_string()
                        })?;
                    let pos = |v: f64| v.is_finite() && v > 0.0;
                    if c.bars.count < 4
                        || !c.bars.count.is_multiple_of(2)
                        || !pos(c.bars.diameter)
                        || !pos(c.tie_diameter)
                        || !pos(c.tie_spacing)
                        || !pos(c.cover)
                    {
                        return Err(
                            "concrete.column_reinforcement needs an even bar count ≥ 4 and positive sizes (m)"
                                .into(),
                        );
                    }
                }
                if key == analysis_engine::grillage::LOADS_EXT {
                    let ok = value.as_object().is_some_and(|o| {
                        o.values()
                            .all(|v| v.as_f64().is_some_and(|q| q.is_finite() && q.abs() < 1e6))
                    });
                    if !ok {
                        return Err("slab.loads must map load cases to pressures in Pa, e.g. {\"G\": 1500, \"Q\": 2000}".into());
                    }
                }
                if key == analysis_engine::SUPPORT_EXT {
                    analysis_engine::parse_support(value)?;
                }
                if key == concrete_domain::footing::EXT_KEY {
                    let d: concrete_domain::footing::FootingDesign =
                        serde_json::from_value(value.clone()).map_err(|_| {
                            "value does not match concrete.footing: {\"soil_pressure\": Pa, \"bars_x\"?, \"bars_y\"?, \"cover\"?, \"subgrade_modulus\"?: N/m³, \"friction\"?}".to_string()
                        })?;
                    let pos = |v: f64| v.is_finite() && v > 0.0;
                    friction_ok(d.friction)?;
                    let layers = [d.bars_x, d.bars_y];
                    if !pos(d.soil_pressure)
                        || !pos(d.cover)
                        || d.subgrade_modulus.is_some_and(|k| !pos(k))
                        || layers
                            .iter()
                            .flatten()
                            .any(|l| !pos(l.diameter) || !pos(l.spacing))
                    {
                        return Err(
                            "concrete.footing needs a positive soil pressure, cover, bar sizes and subgrade modulus"
                                .into(),
                        );
                    }
                }
                let pos = |v: f64| v.is_finite() && v > 0.0;
                let layer_ok =
                    |l: &concrete_domain::slab::BarLayer| pos(l.diameter) && pos(l.spacing);
                if key == concrete_domain::strip_footing::EXT_KEY {
                    let d: concrete_domain::strip_footing::StripFootingDesign =
                        serde_json::from_value(value.clone()).map_err(|_| {
                            "value does not match concrete.strip_footing: {\"soil_pressure\": Pa, \"bars\"?: {\"diameter\", \"spacing\"}, \"cover\"?, \"friction\"?}".to_string()
                        })?;
                    friction_ok(d.friction)?;
                    if !pos(d.soil_pressure)
                        || !pos(d.cover)
                        || d.bars.is_some_and(|l| !layer_ok(&l))
                    {
                        return Err("concrete.strip_footing needs a positive soil pressure, cover and bar sizes".into());
                    }
                }
                if key == concrete_domain::pile_cap::CAP_EXT {
                    let d: concrete_domain::pile_cap::PileCapDesign =
                        serde_json::from_value(value.clone()).map_err(|_| {
                            "value does not match concrete.pile_cap: {\"bars_x\"?: {\"diameter\", \"spacing\"}, \"bars_y\"?, \"cover\"?}".to_string()
                        })?;
                    if !pos(d.cover) || [d.bars_x, d.bars_y].iter().flatten().any(|l| !layer_ok(l))
                    {
                        return Err("concrete.pile_cap needs positive bar sizes and cover".into());
                    }
                }
                if key == concrete_domain::pile_cap::PILE_EXT {
                    let d: concrete_domain::pile_cap::PileDesign =
                        serde_json::from_value(value.clone()).map_err(|_| {
                            "value does not match concrete.pile: {\"capacity\": N}".to_string()
                        })?;
                    if !pos(d.capacity) {
                        return Err("concrete.pile needs a positive capacity (N)".into());
                    }
                }
                if key == concrete_domain::wall::EXT_KEY {
                    let d: concrete_domain::wall::WallReinforcement =
                        serde_json::from_value(value.clone()).map_err(|_| {
                            "value does not match concrete.wall_reinforcement: {\"vertical\": {\"diameter\", \"spacing\"}, \"horizontal\": {…}, \"cover\"?}".to_string()
                        })?;
                    if !pos(d.cover) || !layer_ok(&d.vertical) || !layer_ok(&d.horizontal) {
                        return Err(
                            "concrete.wall_reinforcement needs positive bar sizes and cover".into(),
                        );
                    }
                }
                if key == concrete_domain::slab::EXT_KEY {
                    let r: concrete_domain::slab::SlabReinforcement =
                        serde_json::from_value(value.clone()).map_err(|_| {
                            "value does not match concrete.slab_reinforcement: {\"bottom_x\": {\"diameter\", \"spacing\"}, \"bottom_y\", \"top_x\"?, \"top_y\"?, \"cover\"}".to_string()
                        })?;
                    let pos = |v: f64| v.is_finite() && v > 0.0;
                    let layers = [Some(r.bottom_x), Some(r.bottom_y), r.top_x, r.top_y];
                    if !pos(r.cover)
                        || layers
                            .iter()
                            .flatten()
                            .any(|l| !pos(l.diameter) || !pos(l.spacing))
                    {
                        return Err("concrete.slab_reinforcement needs positive diameters, spacings and cover (m)".into());
                    }
                }
                if key == concrete_domain::slender::DESIGN_EXT {
                    let c: concrete_domain::slender::ColumnDesign = serde_json::from_value(
                        value.clone(),
                    )
                    .map_err(|_| {
                        "value does not match concrete.column_design: {\"k_major\", \"k_minor\"}"
                            .to_string()
                    })?;
                    if [c.k_major, c.k_minor]
                        .iter()
                        .flatten()
                        .any(|k| !(k.is_finite() && *k > 0.0 && *k <= 10.0))
                    {
                        return Err("concrete.column_design needs 0 < k ≤ 10".into());
                    }
                }
                if key == steel_domain::nbr8800::DESIGN_EXT {
                    let b: steel_domain::nbr8800::Bracing = serde_json::from_value(value.clone())
                        .map_err(|_| {
                        "value does not match steel.design: {\"lb\": m, \"cb\": 1–3, \"kx_lx\": m, \"ky_ly\": m, \"kz_lz\": m}".to_string()
                    })?;
                    if b.lb.is_some_and(|l| !(l.is_finite() && l > 0.0))
                        || b.cb.is_some_and(|c| !(1.0..=3.0).contains(&c))
                    {
                        return Err("steel.design needs lb > 0 (m) and 1 ≤ cb ≤ 3".into());
                    }
                    if [b.kx_lx, b.ky_ly, b.kz_lz]
                        .iter()
                        .flatten()
                        .any(|l| !(l.is_finite() && *l > 0.0))
                    {
                        return Err("steel.design needs kx_lx, ky_ly and kz_lz > 0 (m)".into());
                    }
                    // the other sections are checked with K = 1.0: a length nobody reads is refused
                    if b.has_effective_lengths()
                        && !DomainResolver
                            .resolve(&el(element)?)
                            .is_ok_and(|p| p.section.channel.is_some())
                    {
                        return Err("steel.design: kx_lx, ky_ly and kz_lz are for cold-formed channels (U, Ue); the checks of the other sections take K = 1.0".into());
                    }
                }
                let before = el(element)?;
                let mut after = before.clone();
                after.ext.insert(key.clone(), value.clone());
                vec![Op::Update {
                    before: Entity::Element(before),
                    after: Entity::Element(after),
                }]
            }
        };
        Ok(ops)
    }

    /// Plans a batch on a copy of the model (later commands see the earlier ones).
    /// Trade-off: cloning the model is O(n); Phase 2 uses persistent structures (`im`/`rpds`).
    fn plan(&self, cmds: &[Command]) -> Result<(Vec<Op>, Model), ApiError> {
        let mut scratch = self.doc.model.clone();
        let mut all = Vec::new();
        for (index, cmd) in cmds.iter().enumerate() {
            let invalid = |msg: String| ApiError::Invalid {
                index,
                op: cmd.op_name().into(),
                msg,
            };
            let mut ops = Self::plan_command(&scratch, &cmd.normalized()).map_err(invalid)?;
            for op in &ops {
                scratch.apply_op(op).map_err(|e| invalid(e.to_string()))?;
            }
            // connections with automatic values follow the members the command changed
            let follow = crate::connection_auto::refresh(&scratch, &ops);
            for op in &follow {
                scratch.apply_op(op).map_err(|e| invalid(e.to_string()))?;
            }
            ops.extend(follow);
            all.extend(ops);
        }
        Ok((all, scratch))
    }

    fn describe(m: &Model, e: &Entity) -> String {
        match e {
            Entity::Level(l) => format!("level {} @ {:.3} m", l.name, l.elevation),
            Entity::Grid(g) => match g.shape {
                Some(core_bim::GridShape::Line { start, end }) => format!(
                    "grid {} (line {:.3}, {:.3} → {:.3}, {:.3} m)",
                    g.name, start[0], start[1], end[0], end[1]
                ),
                Some(core_bim::GridShape::Arc {
                    center,
                    radius,
                    start_angle,
                    end_angle,
                }) => format!(
                    "grid {} (arc r = {:.3} m about {:.3}, {:.3}, {:.1}°…{:.1}°)",
                    g.name, radius, center[0], center[1], start_angle, end_angle
                ),
                None => format!("grid {} ({:?} = {:.3} m)", g.name, g.direction, g.offset),
            },
            Entity::Underlay(u) => format!(
                "underlay {} on {} ({} primitives, at {:.3}, {:.3} m, {:.1}°)",
                u.name,
                m.levels.get(&u.level).map_or("?", |l| l.name.as_str()),
                u.primitive_count(),
                u.offset[0],
                u.offset[1],
                u.rotation
            ),
            Entity::Annotation(a) => crate::annotations::describe(m, a),
            Entity::Sheet(_) | Entity::TitleBlock(_) | Entity::Image(_) | Entity::Variable(_) => {
                crate::sheets::describe(m, e)
            }
            Entity::ViewSettings(v) => format!(
                "{} at 1:{}",
                crate::annotations::view_name(m, v.view),
                v.scale
            ),
            Entity::MemberType(t) => format!(
                "type {} ({}, {} {})",
                t.name,
                format!("{:?}", t.kind).to_lowercase(),
                t.section,
                t.material.grade
            ),
            Entity::Element(x) => match &x.kind {
                ElementKind::Member {
                    kind,
                    axis,
                    section,
                    rotation,
                    releases,
                } => {
                    let mut ext = if x.ext.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " [{}]",
                            x.ext.keys().cloned().collect::<Vec<_>>().join(", ")
                        )
                    };
                    if *rotation != 0.0 {
                        ext += &format!(" rot {rotation:.0}°");
                    }
                    let pin = |e: core_bim::EndRelease| match (e.major, e.minor) {
                        (true, true) => "pinned",
                        (true, false) => "major released",
                        (false, true) => "minor released",
                        _ => "rigid",
                    };
                    if !releases.is_rigid() {
                        ext += &format!(" ({} / {})", pin(releases.start), pin(releases.end));
                    }
                    format!(
                        "{} {} {} {} L={:.3} m{ext}",
                        format!("{kind:?}").to_lowercase(),
                        x.label(),
                        section,
                        x.material.grade,
                        axis.length()
                    )
                }
                other => format!(
                    "{} {}",
                    serde_json::to_value(other)
                        .ok()
                        .and_then(|v| v.get("category").and_then(|c| c.as_str().map(String::from)))
                        .unwrap_or_default(),
                    x.label()
                ),
            },
            Entity::LoadCase(c) => {
                let mut extra: Vec<String> = vec![];
                if let Some(cat) = c.category {
                    extra.push(cat.id().to_string());
                }
                for (name, v) in [
                    ("γ", c.gamma),
                    ("γfav", c.gamma_fav),
                    ("ψ0", c.psi0),
                    ("ψ1", c.psi1),
                    ("ψ2", c.psi2),
                ] {
                    if let Some(v) = v {
                        extra.push(format!("{name}={v}"));
                    }
                }
                if c.reverses_permanent {
                    extra.push("reverses permanent".into());
                }
                if extra.is_empty() {
                    format!("load case {}", c.id)
                } else {
                    format!("load case {} ({})", c.id, extra.join(", "))
                }
            }
            Entity::DetailingSettings(d) => {
                let mut parts = vec![];
                if let Some(s) = d.bolt_system {
                    parts.push(format!("bolt system {}", enum_id(&s)));
                }
                if let Some(b) = &d.bolt {
                    parts.push(format!("bolt {b}"));
                }
                if let Some(a) = &d.anchor {
                    parts.push(format!("anchor {a}"));
                }
                parts.push(format!("level of detail {}", enum_id(&d.level_of_detail)));
                format!("detailing settings ({})", parts.join(", "))
            }
            Entity::ProjectInfo(i) => format!("project {} ({}, {})", i.name, i.locale, i.workspace),
            Entity::Environment(e) => format!("environment {} v{}", e.id, e.version),
            Entity::Building(b) => {
                let v = serde_json::to_value(b).unwrap_or_default();
                let parts: Vec<String> = v
                    .as_object()
                    .map(|o| {
                        o.iter()
                            .map(|(k, v)| {
                                let n = v.as_object().map_or(0, |o| o.len());
                                format!("{k} {n}")
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if parts.is_empty() {
                    "building (no settings given)".into()
                } else {
                    format!("building ({})", parts.join(", "))
                }
            }
            Entity::CombinationSettings(c) => {
                let n = &c.nbr8681;
                format!(
                    "combination settings (NBR 8681: {}, favourable twins {}, special {}, \
                     special companions {}, exceptional companions {})",
                    enum_id(&n.approach),
                    enum_id(&n.favourable_twins),
                    if n.special { "on" } else { "off" },
                    enum_id(&n.special_companions),
                    enum_id(&n.exceptional_companions)
                )
            }
            Entity::MemberLoad(_)
            | Entity::NodalLoad(_)
            | Entity::ImposedDisplacement(_)
            | Entity::PanelLoad(_) => {
                let f = i18n::Formatter::new(i18n::Locale::EnUs, i18n::UnitSystem::SiKn);
                let (case, target, text) = crate::report::load_parts(m, e, &f).unwrap_or_default();
                format!("load {case} · {target} · {text}")
            }
        }
    }

    fn diff_lines(before: &Model, after: &Model, ops: &[Op]) -> Vec<String> {
        ops.iter()
            .map(|op| match op {
                Op::Insert { after: e } => format!("+ {}", Self::describe(after, e)),
                Op::Update {
                    before: b,
                    after: a,
                } => {
                    format!(
                        "~ {}  →  {}",
                        Self::describe(before, b),
                        Self::describe(after, a)
                    )
                }
                Op::Delete { before: e } => format!("- {}", Self::describe(before, e)),
            })
            .collect()
    }

    fn build_proposal(&self, cmds: &[Command], ctx: &ExecContext) -> Result<Proposal, ApiError> {
        let (ops, scratch) = self.plan(cmds)?;
        if ops.len() > self.policy.max_ops_per_proposal {
            return Err(ApiError::Policy(format!(
                "{} operations exceed the limit of {} per proposal",
                ops.len(),
                self.policy.max_ops_per_proposal
            )));
        }
        let mut before_issues = self.doc.model.validate(&self.tol);
        before_issues.extend(env_missing_items(&self.doc.model));
        let mut after_issues = scratch.validate(&self.tol);
        after_issues.extend(env_missing_items(&scratch));
        Ok(Proposal {
            token: Id::new().short(),
            base_revision: self.doc.model.revision,
            proposed_by: ctx.author.clone(),
            origin: ctx.origin,
            intent: ctx.intent.clone(),
            created_ms: now_ms(),
            commands: cmds.to_vec(),
            diff: Self::diff_lines(&self.doc.model, &scratch, &ops),
            ops,
            new_errors: Model::new_errors(&before_issues, &after_issues),
            stored: false,
        })
    }

    // ------------------------------------------------------------------ mutation

    /// Direct execution (humans via GUI/CLI). Agents **cannot** use this path.
    pub fn execute(
        &mut self,
        cmds: &[Command],
        ctx: &ExecContext,
    ) -> Result<CommitOutcome, ApiError> {
        if ctx.author.is_agent() {
            return Err(ApiError::Policy(
                "agents must use preview + commit_proposal".into(),
            ));
        }
        let p = self.build_proposal(cmds, ctx)?;
        self.refuse_missing_items(&p.new_errors)?;
        let warnings = p.new_errors.clone();
        let mut out = self.commit_ops(p.ops, ctx, None, p.base_revision, &p.intent, p.diff)?;
        out.warnings = warnings;
        Ok(out)
    }

    /// Dry-run: plans, validates and returns the diff without changing the model. Stores it as
    /// a proposal (token) except for agents in read-only mode.
    pub fn preview(&mut self, cmds: &[Command], ctx: &ExecContext) -> Result<Proposal, ApiError> {
        let mut p = self.build_proposal(cmds, ctx)?;
        let store = !(ctx.author.is_agent() && self.policy.agent_mode == AgentMode::ReadOnly);
        if store {
            p.stored = true;
            self.proposals.insert(p.token.clone(), p.clone());
            self.save_proposals()?;
            self.emit(Event::ProposalCreated {
                token: p.token.clone(),
                by: p.proposed_by.to_string(),
                intent: p.intent.clone(),
            });
        }
        Ok(p)
    }

    /// How many proposals wait for review.
    pub fn proposal_count(&self) -> usize {
        self.proposals.len()
    }

    pub fn proposal(&self, token: &str) -> Option<&Proposal> {
        self.proposals.get(token)
    }

    pub fn proposals(&self) -> Vec<ProposalInfo> {
        self.proposals
            .values()
            .map(|p| ProposalInfo {
                token: p.token.clone(),
                by: p.proposed_by.to_string(),
                intent: p.intent.clone(),
                ops: p.ops.len(),
                base_revision: p.base_revision,
                stale: p.base_revision != self.doc.model.revision,
            })
            .collect()
    }

    pub fn reject_proposal(&mut self, token: &str) -> Result<(), ApiError> {
        self.proposals
            .remove(token)
            .ok_or_else(|| ApiError::ProposalNotFound(token.into()))?;
        self.save_proposals()?;
        self.emit(Event::ProposalRemoved {
            token: token.into(),
        });
        Ok(())
    }

    /// Applies a proposal. Humans may apply any proposal (approval);
    /// agents only their own, in `autonomous` mode and with no new consistency errors.
    pub fn commit_proposal(
        &mut self,
        token: &str,
        ctx: &ExecContext,
    ) -> Result<CommitOutcome, ApiError> {
        let p = self
            .proposals
            .get(token)
            .cloned()
            .ok_or_else(|| ApiError::ProposalNotFound(token.into()))?;
        if ctx.author.is_agent() {
            if self.policy.agent_mode != AgentMode::Autonomous {
                return Err(ApiError::Policy(format!(
                    "server is in '{:?}' mode: a human must apply it (`stcad proposal apply <file> {token}` or the GUI)",
                    self.policy.agent_mode
                )));
            }
            if ctx.author != p.proposed_by {
                return Err(ApiError::Policy(
                    "agents may only commit their own proposals".into(),
                ));
            }
            if !p.new_errors.is_empty() {
                let codes: Vec<&str> = p.new_errors.iter().map(|i| i.code.as_str()).collect();
                return Err(ApiError::Rejected(codes.join(", ")));
            }
        }
        if p.base_revision != self.doc.model.revision {
            return Err(ApiError::StaleProposal {
                token: token.into(),
                base: p.base_revision,
                current: self.doc.model.revision,
            });
        }
        self.refuse_missing_items(&p.new_errors)?;
        let proposed_by = (p.proposed_by != ctx.author).then(|| p.proposed_by.clone());
        self.proposals.remove(token);
        let out = self.commit_ops(p.ops, ctx, proposed_by, p.base_revision, &p.intent, p.diff)?;
        self.emit(Event::ProposalRemoved {
            token: token.into(),
        });
        Ok(out)
    }

    /// A change that would use an item the environment lacks is refused, whoever makes it.
    fn refuse_missing_items(&self, new_errors: &[Issue]) -> Result<(), ApiError> {
        if new_errors
            .iter()
            .any(|i| i.code == "issue.env_missing_item")
        {
            return Err(missing_items_error(self.workspace().id, new_errors));
        }
        Ok(())
    }

    fn commit_ops(
        &mut self,
        ops: Vec<Op>,
        ctx: &ExecContext,
        proposed_by: Option<Author>,
        base_revision: u64,
        intent: &str,
        diff: Vec<String>,
    ) -> Result<CommitOutcome, ApiError> {
        let meta = TxMeta {
            id: Id::new(),
            author: ctx.author.clone(),
            proposed_by,
            origin: ctx.origin,
            intent: intent.to_string(),
            timestamp_ms: now_ms(),
            base_revision,
            kind: TxKind::Normal,
            merged_by: None,
        };
        let tx = self.doc.commit(meta, ops)?;
        let (tx_id, touched) = (tx.meta.id, tx.ops.len());
        let drawn_only = tx.ops.iter().all(Op::is_drawing_only);
        self.after_commit(tx_id, touched, drawn_only, ctx, intent)?;
        Ok(CommitOutcome {
            tx: tx_id,
            revision: self.doc.model.revision,
            author: ctx.author.to_string(),
            diff,
            warnings: vec![],
        })
    }

    fn after_commit(
        &mut self,
        tx: Id,
        touched: usize,
        drawn_only: bool,
        ctx: &ExecContext,
        intent: &str,
    ) -> Result<(), ApiError> {
        if drawn_only {
            self.keep_analysis();
        } else {
            self.invalidate_analysis();
        }
        self.save()?;
        let revision = self.doc.model.revision;
        self.emit(Event::Committed {
            revision,
            tx,
            author: ctx.author.to_string(),
            intent: intent.into(),
            touched,
        });
        Ok(())
    }

    pub fn undo(&mut self, ctx: &ExecContext) -> Result<String, ApiError> {
        if ctx.author.is_agent() {
            return Err(ApiError::Policy(
                "undo/redo is reserved for humans in this version".into(),
            ));
        }
        let tx = self.doc.undo(ctx.author.clone(), ctx.origin)?;
        let (id, n, intent) = (tx.meta.id, tx.ops.len(), tx.meta.intent.clone());
        let drawn_only = tx.ops.iter().all(Op::is_drawing_only);
        self.after_commit(id, n, drawn_only, ctx, &intent)?;
        Ok(intent)
    }

    pub fn redo(&mut self, ctx: &ExecContext) -> Result<String, ApiError> {
        if ctx.author.is_agent() {
            return Err(ApiError::Policy(
                "undo/redo is reserved for humans in this version".into(),
            ));
        }
        let tx = self.doc.redo(ctx.author.clone(), ctx.origin)?;
        let (id, n, intent) = (tx.meta.id, tx.ops.len(), tx.meta.intent.clone());
        let drawn_only = tx.ops.iter().all(Op::is_drawing_only);
        self.after_commit(id, n, drawn_only, ctx, &intent)?;
        Ok(intent)
    }

    // ------------------------------------------------------------------ queries

    /// Model consistency plus the domain warnings the core cannot know about: plates and
    /// connection plates whose thickness is not in the workspace's series (RFC 0003), and bolts
    /// or anchor rods that are not in the workspace's bolt catalog.
    pub fn validate(&self) -> Vec<Issue> {
        let mut out = self.doc.model.validate(&self.tol);
        out.extend(env_missing_items(&self.doc.model));
        out.extend(self.bolt_issues());
        out.extend(crate::connection_auto::fit_issues(&self.doc.model));
        let Some(series) = self.workspace().plates() else {
            return out;
        };
        for e in self.doc.model.elements.values() {
            let t = match &e.kind {
                ElementKind::Plate { thickness, .. }
                    if crate::components::cladding_panel(e).is_none() =>
                {
                    Some(*thickness)
                }
                ElementKind::Connection { params, .. } => {
                    steel_domain::connection::ConnectionSpec::from_params(params)
                        .ok()
                        .map(|c| c.template.plate_thickness())
                }
                _ => None,
            };
            let Some(t) = t.filter(|t| *t > 0.0) else {
                continue;
            };
            let mut args = std::collections::BTreeMap::new();
            args.insert("element".into(), e.label());
            args.insert("series".into(), series.name().into());
            let code = match series.plate(t) {
                None => {
                    args.insert("thickness".into(), steel_domain::catalog::mm_text(t));
                    let next = series.at_least(t).map(|s| series.name_of(s));
                    args.insert("suggested".into(), next.unwrap_or_else(|| "—".into()));
                    "issue.nonstandard_plate"
                }
                // the catalog plate does not come in the element's steel
                Some(p) if !p.supplied_in(&e.material.grade) => {
                    args.insert("plate".into(), p.designation.clone());
                    args.insert("grade".into(), e.material.grade.clone());
                    args.insert("grades".into(), p.grades.join(", "));
                    "issue.plate_grade_not_supplied"
                }
                Some(_) => continue,
            };
            out.push(Issue {
                severity: core_bim::Severity::Warning,
                code: code.into(),
                entity: Some(e.id),
                args,
            });
        }
        out
    }

    /// Connections whose bolts (or anchor rods) are not in the workspace's bolt catalog: an
    /// unknown standard, or a diameter that is not a commercial one (with the nearest).
    fn bolt_issues(&self) -> Vec<Issue> {
        use steel_domain::connection::ConnectionSpec;
        let Some(series) = self.workspace().bolts() else {
            return vec![];
        };
        let mut out = vec![];
        for e in self.doc.model.elements.values() {
            let ElementKind::Connection { params, .. } = &e.kind else {
                continue;
            };
            let Ok(spec) = ConnectionSpec::from_params(params) else {
                continue;
            };
            for (group, _) in spec.template.bolt_lines() {
                let bolt = &group.bolt;
                let d = steel_domain::catalog::mm_text(bolt.diameter);
                let mut args = std::collections::BTreeMap::new();
                args.insert("element".into(), e.label());
                args.insert("standard".into(), bolt.standard.clone());
                args.insert("series".into(), series.name().into());
                let code = match series.grade(&bolt.standard) {
                    None => "issue.bolt_not_in_catalog",
                    Some(g) if !g.contains(bolt.diameter) => {
                        args.insert("diameter".into(), d);
                        let near = g.nearest(bolt.diameter).map(|n| g.label(n));
                        args.insert("suggested".into(), near.unwrap_or_else(|| "—".into()));
                        "issue.nonstandard_bolt"
                    }
                    // anchor rods belong in concrete (base and anchor plates), bolts in steel
                    Some(g) if g.anchor != spec.template.anchored() => {
                        if g.anchor {
                            "issue.anchor_as_bolt"
                        } else {
                            "issue.bolt_as_anchor"
                        }
                    }
                    Some(_) => continue,
                };
                out.push(Issue {
                    severity: core_bim::Severity::Warning,
                    code: code.into(),
                    entity: Some(e.id),
                    args,
                });
            }
        }
        out
    }

    pub fn elements(&self) -> Vec<ElementView> {
        let m = &self.doc.model;
        m.elements
            .values()
            .map(|e| ElementView {
                id: e.id,
                short_id: e.id.short(),
                name: e.name.clone(),
                category: match &e.kind {
                    ElementKind::Member { kind, .. } => format!("{kind:?}").to_lowercase(),
                    ElementKind::Slab { .. } => "slab".into(),
                    ElementKind::Footing { .. } => "footing".into(),
                    ElementKind::StripFooting { .. } => "strip_footing".into(),
                    ElementKind::PileCap { .. } => "pile_cap".into(),
                    ElementKind::Pile { .. } => "pile".into(),
                    ElementKind::Plate { .. } => "plate".into(),
                    ElementKind::Connection { template, .. } => format!("connection:{template}"),
                    ElementKind::Roof { .. } => "roof".into(),
                },
                material: e.material.grade.clone(),
                section: e.section().map(|s| s.to_string()),
                length: e.axis().map(|a| a.length()),
                level: e
                    .level
                    .and_then(|l| m.levels.get(&l))
                    .map(|l| l.name.clone()),
                params: match &e.kind {
                    ElementKind::Connection { params, .. } => Some(params.clone()),
                    _ => None,
                },
            })
            .collect()
    }

    fn steel_by_diameter(&self) -> BTreeMap<String, f64> {
        let m = &self.doc.model;
        let mut out = BTreeMap::new();
        for r in crate::schedule::bending_schedule(m, false) {
            *out.entry(format!("{} ϕ{}", r.grade, r.diameter * 1e3))
                .or_insert(0.0) += r.mass;
        }
        for l in crate::bom::material_list(m).meshes {
            *out.entry(format!("{} {}", l.grade, l.mesh)).or_insert(0.0) += l.mass;
        }
        for v in out.values_mut() {
            *v = (*v * 10.0).round() / 10.0;
        }
        out
    }

    fn reinforcement_issues(&self) -> Vec<String> {
        let m = &self.doc.model;
        let Some(code) = self
            .active_codes()
            .into_iter()
            .find(|c| concrete_domain::bending::code_of(c).is_some())
        else {
            return vec![];
        };
        let results = self
            .analysis
            .as_deref()
            .filter(|a| a.model_revision == m.revision);
        m.elements
            .values()
            .filter(|e| e.material.family == core_bim::MaterialFamily::Concrete)
            .flat_map(|e| crate::bar_checks::checks(m, code, e, results))
            .filter(|c| {
                matches!(c.check.as_str(), "check.anchorage" | "check.lap_diameter")
                    && c.status == design_codes::CheckStatus::Fail
            })
            .map(|c| {
                let what = if c.check == "check.anchorage" {
                    "anchorage"
                } else {
                    "lap of a bar thicker than allowed"
                };
                format!(
                    "{} {}: {what} {:.3} m needed, {:.3} m available ({})",
                    c.element_label, c.combination, c.demand, c.capacity, c.clause
                )
            })
            .collect()
    }

    pub fn summary(&self) -> ModelSummary {
        let m = &self.doc.model;
        let mut element_counts = BTreeMap::new();
        for v in self.elements() {
            *element_counts.entry(v.category).or_insert(0) += 1;
        }
        let mut levels: Vec<(String, f64)> = m
            .levels
            .values()
            .map(|l| (l.name.clone(), l.elevation))
            .collect();
        levels.sort_by(|a, b| a.1.total_cmp(&b.1));
        ModelSummary {
            name: m.info.name.clone(),
            locale: m.info.locale.clone(),
            revision: m.revision,
            levels,
            grids: [GridDirection::X, GridDirection::Y]
                .into_iter()
                .flat_map(|d| m.grid_lines(d))
                .map(|g| {
                    (
                        g.name.clone(),
                        format!("{:?}", g.direction).to_lowercase(),
                        g.offset,
                    )
                })
                .collect(),
            free_grids: m
                .grids
                .values()
                .filter_map(|g| g.shape.map(|s| (g.name.clone(), s)))
                .collect(),
            element_counts,
            load_cases: m.load_cases.keys().cloned().collect(),
            load_case_details: m.load_cases.values().cloned().collect(),
            combination_settings: m.combination_settings,
            detailing: crate::components::Detailing::of_model(m),
            building: m.building.clone(),
            combination_notes: self.combination_notes(),
            member_loads: m.member_loads.len(),
            nodal_loads: m.nodal_loads.len(),
            imposed_displacements: m.imposed_displacements.len(),
            panel_loads: m.panel_loads.len(),
            journal_len: self.doc.journal.len(),
            last_change: self.doc.journal.last().map(|t| {
                let by = t
                    .meta
                    .proposed_by
                    .as_ref()
                    .map(|p| format!(" (proposed by {p})"))
                    .unwrap_or_default();
                format!(
                    "rev {} · {}{} · {}",
                    m.revision, t.meta.author, by, t.meta.intent
                )
            }),
            pending_proposals: self.proposals(),
            design_codes: self.active_codes(),
            workspace: self.workspace().id,
            analysis_up_to_date: self
                .analysis
                .as_ref()
                .is_some_and(|a| a.model_revision == m.revision),
            steel_by_diameter: self.steel_by_diameter(),
            reinforcement_issues: self.reinforcement_issues(),
            base_supports: m
                .elements
                .values()
                .filter(|e| e.member_kind().is_some_and(MemberKind::is_vertical))
                .filter_map(|e| {
                    let b = DomainResolver.base_support(e, m)?;
                    let text = match b {
                        analysis_engine::BaseSupport::Springs(k) => format!(
                            "springs {}",
                            k.iter()
                                .map(|v| v.map_or("rigid".to_string(), |v| format!("{v:.4e}")))
                                .collect::<Vec<_>>()
                                .join("/")
                        ),
                        other => other.name().to_string(),
                    };
                    Some((e.label(), text))
                })
                .collect(),
        }
    }

    /// Runs (or reuses) the analysis of the current revision.
    pub fn solver(&self) -> SolverKind {
        self.solver
    }

    pub fn slab_model(&self) -> SlabModel {
        self.slabs
    }

    /// Chooses how slabs are analysed (RFC 0023); results are recomputed on the next request.
    pub fn set_slab_model(&mut self, s: SlabModel) {
        if s != self.slabs {
            self.slabs = s;
            self.invalidate_analysis();
        }
    }

    /// Includes members' self-weight in case G (default). Benchmarks turn it off to compare
    /// with hand calculations.
    pub fn set_self_weight(&mut self, on: bool) {
        if on != self.self_weight {
            self.self_weight = on;
            self.invalidate_analysis();
        }
    }

    /// Chooses the solver; results are recomputed on the next request.
    pub fn set_solver(&mut self, s: SolverKind) {
        if s != self.solver {
            self.solver = s;
            self.invalidate_analysis();
        }
    }

    pub fn analyze(&mut self) -> &AnalysisResults {
        if !self.analysis_is_current() {
            let done = self.analysis_job().run();
            self.accept_analysis(done);
        }
        self.analysis.as_deref().expect("just computed")
    }

    /// Modal analysis of the current model (3D frame; the bases follow the solver setting):
    /// the `modes` lowest modes, with the gravity loads of `mass_source` (case, factor) over g
    /// as the mass. An empty source takes every permanent case at 1.0, and the self weight
    /// when it is on.
    pub fn modal(
        &self,
        modes: usize,
        mass_source: Vec<(String, f64)>,
    ) -> analysis_engine::dynamics::ModalResults {
        let m = &self.doc.model;
        let am = analysis_engine::derive_with(m, &DomainResolver, &self.tol, self.slabs);
        let loads = analysis_engine::collect_loads(m, &am, self.self_weight);
        let mass_source = if mass_source.is_empty() {
            self.default_mass_source()
        } else {
            mass_source
        };
        analysis_engine::dynamics::modal(
            &am,
            &loads,
            &analysis_engine::dynamics::ModalOptions {
                modes,
                pinned_bases: matches!(
                    self.solver,
                    SolverKind::FramePinned | SolverKind::FramePinnedPDelta
                ),
                mass_source,
            },
        )
    }

    /// Linear buckling of the current model (3D frame; the bases follow the solver setting):
    /// the `modes` lowest load factors of every ultimate combination.
    pub fn buckling(&self, modes: usize) -> analysis_engine::buckling::BucklingResults {
        let m = &self.doc.model;
        let am = analysis_engine::derive_with(m, &DomainResolver, &self.tol, self.slabs);
        let loads = analysis_engine::collect_loads(m, &am, self.self_weight);
        let combos: Vec<_> = self
            .combinations()
            .into_iter()
            .filter(|c| c.limit_state == core_bim::LimitState::Uls)
            .collect();
        analysis_engine::buckling::buckling(
            &am,
            &loads,
            &combos,
            &analysis_engine::buckling::BucklingOptions {
                modes,
                pinned_bases: matches!(
                    self.solver,
                    SolverKind::FramePinned | SolverKind::FramePinnedPDelta
                ),
            },
        )
    }

    /// The mass source [`Session::modal`] takes by default: the permanent cases at 1.0, and
    /// the self-weight case `G` when the self weight is on.
    pub fn default_mass_source(&self) -> Vec<(String, f64)> {
        let mut source: Vec<(String, f64)> = self
            .doc
            .model
            .load_cases
            .values()
            .filter(|c| c.nature == core_bim::LoadNature::Permanent)
            .map(|c| (c.id.clone(), 1.0))
            .collect();
        if self.self_weight && !source.iter().any(|(c, _)| c == "G") {
            source.push(("G".into(), 1.0));
        }
        source
    }

    /// After a transaction that touched only annotations and view settings, which the analysis
    /// does not read (RFC 0016 §8): results at hand go over to the new revision, and an
    /// analysis running meanwhile will be accepted.
    fn keep_analysis(&mut self) {
        if let Some(a) = &mut self.analysis {
            Arc::make_mut(a).model_revision = self.doc.model.revision;
        }
    }

    fn invalidate_analysis(&mut self) {
        self.analysis = None;
        self.analysis_epoch = next_epoch();
    }

    /// Whether the analysis of the current revision is at hand (`analyze` returns at once).
    pub fn analysis_is_current(&self) -> bool {
        self.analysis
            .as_ref()
            .is_some_and(|a| a.model_revision == self.doc.model.revision)
    }

    /// The results of the current revision, if they are at hand, shared rather than copied.
    pub fn current_analysis(&self) -> Option<Arc<AnalysisResults>> {
        self.analysis
            .clone()
            .filter(|a| a.model_revision == self.doc.model.revision)
    }

    /// What `analyze` would compute, to run on another thread (the desktop app keeps drawing
    /// meanwhile): a copy of the model with the solver's settings. Hand the outcome to
    /// [`Session::accept_analysis`].
    pub fn analysis_job(&self) -> AnalysisJob {
        AnalysisJob {
            model: self.doc.model.clone(),
            tol: self.tol,
            solver: self.solver,
            slabs: self.slabs,
            self_weight: self.self_weight,
            combinations: self.combinations(),
            epoch: self.analysis_epoch,
        }
    }

    /// Takes the outcome of an [`AnalysisJob`] of this session. Refused (`false`) when the
    /// model, the solver or the self-weight setting changed since the job was made; annotations
    /// and view scales do not count.
    pub fn accept_analysis(&mut self, mut done: FinishedAnalysis) -> bool {
        // every other change of the model starts a new epoch
        if done.epoch != self.analysis_epoch {
            return false;
        }
        let revision = self.doc.model.revision;
        done.results.model_revision = revision;
        self.analysis = Some(Arc::new(done.results));
        self.emit(Event::AnalysisCompleted { revision });
        true
    }

    /// The load combinations of the model's cases under its combination settings, by the
    /// workspace's rule set (what `analyze` solves).
    pub fn combinations(&self) -> Vec<core_bim::Combination> {
        let m = &self.doc.model;
        let cases: Vec<LoadCase> = m.load_cases.values().cloned().collect();
        self.workspace().combine(&cases, &m.combination_settings)
    }

    /// i18n keys (`note.*`) of the simplifications behind [`Session::combinations`].
    pub fn combination_notes(&self) -> Vec<&'static str> {
        let m = &self.doc.model;
        let cases: Vec<LoadCase> = m.load_cases.values().cloned().collect();
        self.workspace()
            .combination_notes(&cases, &m.combination_settings)
    }

    /// Checks of every design code of the environment, each on its own members.
    pub fn check_all(&mut self) -> Vec<CheckResult> {
        let ids = self.active_codes();
        ids.into_iter()
            .filter_map(|c| self.check_with(c, false).ok())
            .flatten()
            .collect()
    }

    /// The code that checks a steel member when the environment names two (RFC 0020, 6): the
    /// `cold_formed` one for the cold-formed shapes it covers, the `steel` one for the rest. In an
    /// environment without a `cold_formed` code every member goes to `steel`, which reports the
    /// shapes it does not cover. `None` when there is nothing to choose.
    fn steel_code_of(&self, e: &Element) -> Option<&'static str> {
        if e.material.family != core_bim::MaterialFamily::Steel || e.member_kind().is_none() {
            return None;
        }
        let codes = &self.workspace().environment.spec.codes;
        let cold = self.codes.get(codes.cold_formed.as_deref()?)?;
        let section = DomainResolver.resolve(e).ok()?.section;
        if section.fabrication == core_bim::Fabrication::ColdFormed
            && cold.coverage().cold_formed_shapes.contains(&section.shape)
        {
            return Some(cold.id());
        }
        Some(self.codes.get(codes.steel.as_deref()?)?.id())
    }

    /// Checks of one element (by mark, UUID or prefix) with their calculation records,
    /// for one code or all of them.
    pub fn explain(
        &mut self,
        element: &str,
        code: Option<&str>,
    ) -> Result<Vec<CheckResult>, ApiError> {
        let id = self.doc.model.resolve(element)?;
        let checks = match code {
            Some(c) => self.check(c)?,
            None => self.check_all(),
        };
        Ok(checks.into_iter().filter(|c| c.element == id).collect())
    }

    /// Checks to one code. The steel members that belong to the environment's other steel code
    /// are listed as not covered by this one.
    pub fn check(&mut self, code: &str) -> Result<Vec<CheckResult>, ApiError> {
        self.check_with(code, true)
    }

    fn check_with(&mut self, code: &str, list_others: bool) -> Result<Vec<CheckResult>, ApiError> {
        let Some(found) = self.codes.get(code) else {
            if self.workspace().codes.contains(&code) {
                return Err(ApiError::Other(format!(
                    "ENV_MODULE_MISSING: '{code}', which the environment '{}' names, is provided by neither this build nor an enabled plugin",
                    self.workspace().id
                )));
            }
            return Err(ApiError::UnknownCode(code.into()));
        };
        // checking against another region's standard is refused, not silently done
        if !self.code_allowed(found.id()) {
            return Err(ApiError::Other(format!(
                "{} is not available in the '{}' workspace (codes: {})",
                found.id(),
                self.workspace().id,
                if self.workspace().codes.is_empty() {
                    "none yet".to_string()
                } else {
                    self.workspace().codes.join(", ")
                }
            )));
        }
        code_params(found, self.workspace())?;
        self.analyze();
        let results = self.analysis.as_deref().expect("analyzed");
        let code = self.codes.get(code).expect("checked");
        let model = &self.doc.model;
        let mut out = Vec::new();
        for e in model.elements.values() {
            // a concrete code has no steel member to give away
            let other = code.family() == core_bim::MaterialFamily::Steel
                && self.steel_code_of(e).is_some_and(|id| id != code.id());
            if !other {
                out.extend(element_checks(code, model, results, &self.tol, e));
            } else if list_others {
                out.push(CheckResult::not_covered(
                    e,
                    code.id(),
                    "note.checked_by_other_code",
                ));
            }
        }
        Ok(out)
    }

    /// Brings in the transactions of another copy of this project (see `Document::merge`) and
    /// saves. Conflicting transactions are skipped unless `prefer_theirs`.
    pub fn merge(
        &mut self,
        other: &Path,
        prefer_theirs: bool,
        ctx: &ExecContext,
    ) -> Result<core_bim::MergeReport, ApiError> {
        let theirs = Document::load(other)?;
        let report = self.doc.merge(&theirs, prefer_theirs, ctx.author.clone())?;
        if !report.applied.is_empty() {
            self.invalidate_analysis();
            self.save()?;
            let revision = self.doc.model.revision;
            self.emit(Event::ReloadedFromDisk { revision });
        }
        Ok(report)
    }

    /// The code, model, results and tolerance for checking variants of elements (detailing).
    pub(crate) fn check_parts(
        &mut self,
        code: &str,
    ) -> Result<
        (
            &dyn DesignCode,
            &core_bim::Model,
            &AnalysisResults,
            Tolerance,
        ),
        ApiError,
    > {
        self.check(code)?; // validates the code for the workspace and analyses
        let code = self.codes.get(code).expect("checked");
        Ok((
            code,
            &self.doc.model,
            self.analysis.as_deref().expect("analyzed"),
            self.tol,
        ))
    }
}

/// Every check of `code` that belongs to element `e` (which may be a modified copy of a model
/// element): member and slab checks, connection checks with the supported member's forces,
/// footing checks with the reaction of the support under the column on it, punching of a slab around the columns
/// that carry it without beams.
pub(crate) fn element_checks(
    code: &dyn DesignCode,
    model: &core_bim::Model,
    results: &AnalysisResults,
    tol: &Tolerance,
    e: &Element,
) -> Vec<CheckResult> {
    if e.material.family != code.family() {
        return vec![];
    }
    // validated by `Session::check`, which every caller goes through
    let ws = crate::workspace::of(model);
    let params = code_params(code, ws).unwrap_or_default();
    let params = &params;
    if let Some(max) = code.coverage().max_fck
        && e.material.family == core_bim::MaterialFamily::Concrete
        && concrete_domain::material::any_grade(&e.material.grade).is_some_and(|g| g.fck > max)
    {
        return vec![CheckResult {
            element: e.id,
            element_label: e.label(),
            code: code.id().into(),
            clause: String::new(),
            check: "check.not_covered".into(),
            combination: String::new(),
            quantity: i18n::Quantity::Ratio,
            demand: 0.0,
            capacity: 0.0,
            utilization: 0.0,
            status: design_codes::CheckStatus::NotApplicable,
            notes: vec!["note.fck_not_covered".into()],
            steps: vec![],
        }];
    }
    let ctx_of = |m: &Element| -> Option<(Element, core_bim::MemberProperties)> {
        DomainResolver.resolve(m).ok().map(|p| (m.clone(), p))
    };
    let mut out = vec![];
    match &e.kind {
        ElementKind::Member { .. } | ElementKind::Slab { .. } => {
            if let Ok(props) = DomainResolver.resolve(e) {
                let ctx = CheckContext {
                    element: e,
                    props: &props,
                    results: results.for_element(e.id).collect(),
                    building: model.building.as_ref(),
                    params,
                };
                out.extend(code.check_member(&ctx));
            }
        }
        ElementKind::Connection { members, .. } => {
            if let Some((m, props)) = members
                .first()
                .and_then(|m| model.elements.get(m))
                .and_then(ctx_of)
            {
                let ctx = CheckContext {
                    element: &m,
                    props: &props,
                    results: results.for_element(m.id).collect(),
                    building: model.building.as_ref(),
                    params,
                };
                out.extend(code.check_connection(&ctx, e));
                // a coped beam end, from the geometry the steel codes do not see (RFC 0010 §10)
                if let Some(family) = steel_domain::connection_checks::Family::of_code(code.id()) {
                    out.extend(steel_domain::connection_checks::coped_beam(
                        family,
                        code.id(),
                        &ctx,
                        e,
                        crate::parts3d::copes(model, e),
                    ));
                }
            }
        }
        ElementKind::Footing { position, .. } => {
            if let Some((col, props)) = footing_column(model, position, tol).and_then(ctx_of) {
                let at_base = results.at_base(&col, tol);
                let ctx = CheckContext {
                    element: &col,
                    props: &props,
                    results: at_base.iter().collect(),
                    building: model.building.as_ref(),
                    params,
                };
                out.extend(code.check_footing(&ctx, e));
            }
        }
        ElementKind::StripFooting { axis, .. } => {
            let on: Vec<(Element, core_bim::MemberProperties)> = strip_members(model, axis, tol)
                .into_iter()
                .filter_map(ctx_of)
                .collect();
            // members that share a base share its reaction: the first one brings it
            let mut bases: Vec<core_bim::Point3> = vec![];
            let forces: Vec<Vec<analysis_engine::MemberResult>> = on
                .iter()
                .map(|(m, _)| {
                    let base = m.axis().map(|a| a.lower());
                    if base.is_some_and(|b| bases.iter().any(|x| x.approx_eq(&b, tol)))
                        && results
                            .reactions
                            .iter()
                            .any(|r| base.is_some_and(|b| r.position.approx_eq(&b, tol)))
                    {
                        return vec![];
                    }
                    bases.extend(base);
                    results.at_base(m, tol)
                })
                .collect();
            let ctxs: Vec<CheckContext> = on
                .iter()
                .zip(&forces)
                .map(|((m, props), forces)| CheckContext {
                    element: m,
                    props,
                    results: forces.iter().collect(),
                    building: model.building.as_ref(),
                    params,
                })
                .collect();
            if !ctxs.is_empty() {
                out.extend(code.check_strip_footing(&ctxs, e));
            }
        }
        ElementKind::PileCap { .. } | ElementKind::Pile { .. } => {
            // a pile is checked with its cap; each result belongs to the cap or to one pile
            let cap = match &e.kind {
                ElementKind::PileCap { .. } => Some(e.clone()),
                _ => model
                    .elements
                    .values()
                    .find(|c| concrete_domain::pile_cap::under(c, e, tol.length))
                    .cloned(),
            };
            if let Some(cap) = cap
                && let ElementKind::PileCap { position, .. } = &cap.kind
                && let Some((col, props)) = footing_column(model, position, tol).and_then(ctx_of)
            {
                let piles: Vec<&Element> = model
                    .elements
                    .values()
                    .filter(|p| concrete_domain::pile_cap::under(&cap, p, tol.length))
                    .collect();
                let at_base = results.at_base(&col, tol);
                let ctx = CheckContext {
                    element: &col,
                    props: &props,
                    results: at_base.iter().collect(),
                    building: model.building.as_ref(),
                    params,
                };
                out.extend(
                    code.check_pile_cap(&ctx, &cap, &piles)
                        .into_iter()
                        .filter(|r| r.element == e.id),
                );
            }
        }
        _ => {}
    }
    // flat slabs: punching around the columns that support them without beams
    if let ElementKind::Slab { outline, .. } = &e.kind
        && let Some(z) = outline.first().map(|p| p.z)
    {
        let poly: Vec<(f64, f64)> = outline.iter().map(|p| (p.x, p.y)).collect();
        for col in model
            .elements
            .values()
            .filter(|c| c.member_kind() == Some(MemberKind::Column))
        {
            let Some(top) = col.axis().map(|a| a.upper()) else {
                continue;
            };
            if (top.z - z).abs() > tol.length
                || !analysis_engine::grillage::inside((top.x, top.y), &poly)
                || beam_at(model, &top, tol)
            {
                continue;
            }
            let Ok(props) = DomainResolver.resolve(col) else {
                continue;
            };
            let ctx = CheckContext {
                element: col,
                props: &props,
                results: results.for_element(col.id).collect(),
                building: model.building.as_ref(),
                params,
            };
            let above = footing_column(model, &top, tol);
            let above_props = above.and_then(|a| DomainResolver.resolve(a).ok());
            let above_ctx = match (above, &above_props) {
                (Some(a), Some(p)) => Some(CheckContext {
                    element: a,
                    props: p,
                    results: results.for_element(a.id).collect(),
                    building: model.building.as_ref(),
                    params,
                }),
                _ => None,
            };
            out.extend(code.check_slab_punching(&ctx, e, above_ctx.as_ref()));
        }
    }
    // the bars as placed (RFC 0011 §10)
    if e.material.family == core_bim::MaterialFamily::Concrete {
        out.extend(crate::bar_checks::checks(
            model,
            code.id(),
            e,
            Some(results),
        ));
    }
    // a report printed under a modified environment says so (RFC 0014 §2)
    if params.modified(code.parameters()) {
        for r in &mut out {
            if r.code == code.id() && !r.notes.iter().any(|n| n == "note.env_parameter") {
                r.notes.push("note.env_parameter".into());
            }
        }
    }
    out
}

/// The walls and columns standing on a strip footing: their bases on its top centre line.
pub(crate) fn strip_members<'a>(
    model: &'a core_bim::Model,
    axis: &Line3,
    tol: &Tolerance,
) -> Vec<&'a Element> {
    let (a, b) = (axis.start, axis.end);
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    model
        .elements
        .values()
        .filter(|e| e.member_kind().is_some_and(MemberKind::is_vertical))
        .filter(|e| {
            let Some(p) = e.axis().map(|x| x.lower()) else {
                return false;
            };
            if (p.z - a.z).abs() > tol.length || len2 < 1e-12 {
                return false;
            }
            let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
            let (qx, qy) = (a.x + t * dx, a.y + t * dy);
            (p.x - qx).hypot(p.y - qy) <= tol.length
        })
        .collect()
}

/// The serde id of a unit enum variant ("separated", "type2").
fn enum_id<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

/// A plate thickness must be positive and below 0.5 m (a larger number is a units mistake).
/// The expected shape of a member load of `kind`, for planning errors.
fn member_load_shape(kind: core_bim::MemberLoadKind) -> &'static str {
    use core_bim::MemberLoadKind::*;
    match kind {
        Uniform => {
            r#"uniform takes q (N/m) over the whole member, e.g. {"kind": "uniform", "q": 5000}; for part of it use trapezoidal with a and b"#
        }
        Point => {
            r#"point takes q (N) and a (m from the member's i end), e.g. {"kind": "point", "q": 20000, "a": 2.5}"#
        }
        Moment => {
            r#"moment takes q (N·m), a (m from the member's i end) and its axis as direction (x, y, z, local_x, local_y or local_z), e.g. {"kind": "moment", "q": 15000, "a": 2, "direction": "local_z"}"#
        }
        Trapezoidal => {
            r#"trapezoidal takes q (N/m) at a (m from the member's i end, default 0) and q2 (default q) at b (default the length), e.g. {"kind": "trapezoidal", "q": 0, "q2": 8000, "b": 3}"#
        }
        Temperature => {
            r#"temperature takes dt (uniform change, K, positive warming), dt_y (T(+y face) − T(−y face) across the depth, K) and dt_z (T(+z face) − T(−z face) across the width, K), and no q, positions, direction or projected, e.g. {"kind": "temperature", "dt": 15, "dt_y": -10}"#
        }
    }
}

/// Checks the fields of an `add_member_load` against its kind (RFC 0008) on a member of
/// `length`; returns the value `q`.
fn check_member_load(
    kind: core_bim::MemberLoadKind,
    q: Option<f64>,
    direction: core_bim::LoadDirection,
    (a, b, q2): (Option<f64>, Option<f64>, Option<f64>),
    projected: bool,
    (dt, dt_y, dt_z): (Option<f64>, Option<f64>, Option<f64>),
    length: f64,
) -> Result<f64, String> {
    use core_bim::{LoadDirection, MemberLoadKind::*};
    let shape = member_load_shape(kind);
    if kind == Temperature {
        let extra: Vec<&str> = [("q", q), ("a", a), ("b", b), ("q2", q2)]
            .iter()
            .filter(|x| x.1.is_some())
            .map(|x| x.0)
            .chain(projected.then_some("projected"))
            .chain((direction != LoadDirection::Gravity).then_some("direction"))
            .collect();
        if !extra.is_empty() {
            return Err(format!(
                "{} do(es) not belong to a temperature load: {shape}",
                extra.join(", ")
            ));
        }
        let t = [dt, dt_y, dt_z];
        if t.iter().flatten().any(|v| !v.is_finite()) {
            return Err("values must be finite".into());
        }
        if t.iter().flatten().all(|v| *v == 0.0) {
            return Err(format!(
                "a temperature load needs a non-zero dt, dt_y or dt_z: {shape}"
            ));
        }
        return Ok(0.0);
    }
    if dt.is_some() || dt_y.is_some() || dt_z.is_some() {
        return Err(format!(
            "dt, dt_y and dt_z belong to temperature loads; {shape}"
        ));
    }
    let Some(q) = q else {
        return Err(format!("q is required: {shape}"));
    };
    if [Some(q), a, b, q2].iter().flatten().any(|v| !v.is_finite()) {
        return Err("values must be finite".into());
    }
    let extra: Vec<&str> = match kind {
        Uniform => [("a", a), ("b", b), ("q2", q2)]
            .iter()
            .filter(|x| x.1.is_some())
            .map(|x| x.0)
            .collect(),
        Point | Moment => [("b", b), ("q2", q2)]
            .iter()
            .filter(|x| x.1.is_some())
            .map(|x| x.0)
            .collect(),
        _ => vec![],
    };
    if !extra.is_empty() {
        return Err(format!(
            "{} do(es) not belong to a {} load: {shape}",
            extra.join(", "),
            kind.name()
        ));
    }
    if matches!(kind, Point | Moment) && a.is_none() {
        return Err(format!("a is required: {shape}"));
    }
    if kind == Moment && direction == LoadDirection::Gravity {
        return Err(format!(
            "gravity is not a moment axis: give direction x, y, z, local_x, local_y or local_z; {shape}"
        ));
    }
    if projected && (!kind.is_distributed() || direction.is_local()) {
        return Err(
            "projected applies to uniform and trapezoidal loads in a global direction (gravity, x, y or z)"
                .into(),
        );
    }
    let tol = Tolerance::default().length;
    for (name, v) in [("a", a), ("b", b)] {
        if let Some(v) = v
            && !(-tol..=length + tol).contains(&v)
        {
            return Err(format!(
                "{name} = {v} m is off the member: positions go from 0 to its length, {length:.3} m, measured from its i end"
            ));
        }
    }
    if kind == Trapezoidal && a.unwrap_or(0.0) >= b.unwrap_or(length) - tol {
        return Err(format!(
            "a must be less than b (a = {:.3} m, b = {:.3} m): {shape}",
            a.unwrap_or(0.0),
            b.unwrap_or(length)
        ));
    }
    Ok(q)
}

/// The fields each panel load kind takes, for error messages (RFC 0008).
fn panel_load_shape(kind: core_bim::PanelLoadKind) -> &'static str {
    use core_bim::PanelLoadKind::*;
    match kind {
        Point => {
            "a point load takes q (N) and one point, e.g. {\"op\": \"add_panel_load\", \"element\": \"L1\", \"case\": \"Q\", \"kind\": \"point\", \"q\": 10000, \"points\": [[2.5, 2]]}"
        }
        Line => {
            "a line load takes q (N/m) at the first of two points and optionally q2 at the second, e.g. {\"op\": \"add_panel_load\", \"element\": \"L1\", \"case\": \"G\", \"kind\": \"line\", \"q\": 5000, \"points\": [[0, 2], [6, 2]]}"
        }
        Pressure => {
            "a pressure takes q (Pa) and a polygon of points, or none for the whole panel, e.g. {\"op\": \"add_panel_load\", \"element\": \"L1\", \"case\": \"Q\", \"q\": 3000, \"points\": [[0, 0], [2, 0], [2, 1.5], [0, 1.5]]}"
        }
        Hydrostatic => {
            "a hydrostatic load takes gamma (N/m³), z0 (m), optionally q = p0 (Pa) and a polygon of points, or none for the whole panel, e.g. {\"op\": \"add_panel_load\", \"element\": \"PAR1\", \"case\": \"H\", \"kind\": \"hydrostatic\", \"gamma\": 10000, \"z0\": 3}"
        }
        Temperature => {
            "a panel temperature takes dt (uniform change, K) and dt_t (gradient through the thickness, K), e.g. {\"op\": \"add_panel_load\", \"element\": \"L1\", \"case\": \"T\", \"kind\": \"temperature\", \"dt\": 15, \"dt_t\": 10}"
        }
    }
}

/// Checks a panel load on element `e` (RFC 0008): a slab or a wall; the fields of its kind
/// (`given` says whether `q` and a temperature were typed); the number of points, on the
/// panel; a polygon with an area; a direction a slab takes. Returns the load to insert.
/// A roof's outline as points, checked (RFC 0015): finite, at least three points, a plane
/// polygon (within 1 cm) with some area in plan and a slope under 80°; a one-way span with a
/// direction.
fn check_roof(outline: &[[f64; 3]], span: &core_bim::RoofSpan) -> Result<Vec<Point3>, String> {
    if outline.len() < 3 || outline.iter().flatten().any(|v| !v.is_finite()) {
        return Err("a roof outline needs at least 3 finite points [x, y, z]".into());
    }
    let pts: Vec<Point3> = outline
        .iter()
        .map(|p| Point3::new(p[0], p[1], p[2]))
        .collect();
    let n = pts.len();
    let area = (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum::<f64>()
        .abs()
        / 2.0;
    if area < 0.01 {
        return Err("a roof outline needs some area in plan (it cannot be vertical)".into());
    }
    if core_bim::RoofPlane::of(&pts).is_none() {
        return Err(
            "a roof outline must be a plane polygon (its points within 1 cm of one plane) sloping less than 80°"
                .into(),
        );
    }
    if let core_bim::RoofSpan::OneWay(d) = span
        && !(d[0].is_finite() && d[1].is_finite() && d[0].hypot(d[1]) > 1e-9)
    {
        return Err("a one-way span needs a plan direction [dx, dy]".into());
    }
    Ok(pts)
}

fn check_panel_load(
    e: &Element,
    l: core_bim::PanelLoad,
    (q_given, t_given): (bool, bool),
) -> Result<core_bim::PanelLoad, String> {
    use core_bim::{PanelLoadDirection as D, PanelLoadKind::*};
    let shape = panel_load_shape(l.kind);
    let slab = matches!(e.kind, ElementKind::Slab { .. });
    let roof = matches!(e.kind, ElementKind::Roof { .. });
    if roof && matches!(l.kind, Hydrostatic | Temperature) {
        return Err(format!(
            "a roof takes point, line and pressure loads, not {}",
            l.kind.name()
        ));
    }
    if l.projected && !(roof && l.direction != D::Normal) {
        return Err(
            "projected applies to a roof's loads in a global direction (gravity, x, y, z)".into(),
        );
    }
    let Some(outline) = core_bim::panel_outline(e) else {
        return Err(format!(
            "{} is not a slab, a wall or a roof: panel loads go on slabs, walls and roofs (loads on beams, columns and braces with add_member_load)",
            e.label()
        ));
    };
    let values = [Some(l.q), l.q2, l.gamma, l.z0, Some(l.dt), Some(l.dt_t)];
    if values.iter().flatten().any(|v| !v.is_finite())
        || l.points.iter().flatten().any(|v| !v.is_finite())
    {
        return Err("values must be finite".into());
    }
    let mut extra: Vec<&str> = vec![];
    let mut not = |name: &'static str, set: bool| {
        if set {
            extra.push(name);
        }
    };
    let kind = l.kind;
    not("q", kind == Temperature && q_given);
    not("q2", l.q2.is_some() && kind != Line);
    not("points", !l.points.is_empty() && kind == Temperature);
    not("gamma", l.gamma.is_some() && kind != Hydrostatic);
    not("z0", l.z0.is_some() && kind != Hydrostatic);
    not("dt, dt_t", t_given && kind != Temperature);
    not("direction", kind == Temperature && l.direction != D::Normal);
    if !extra.is_empty() {
        return Err(format!(
            "{} do(es) not belong to a {} load: {shape}",
            extra.join(", "),
            kind.name()
        ));
    }
    match kind {
        Temperature => {
            if l.dt == 0.0 && l.dt_t == 0.0 {
                return Err(format!(
                    "a temperature load needs a non-zero dt or dt_t: {shape}"
                ));
            }
            return Ok(l);
        }
        Hydrostatic => {
            if l.z0.is_none() {
                return Err(format!("z0 is required: {shape}"));
            }
            if l.q == 0.0 && l.gamma.unwrap_or(0.0) == 0.0 {
                return Err(format!("a hydrostatic load needs gamma or q: {shape}"));
            }
        }
        _ if !q_given => return Err(format!("q is required: {shape}")),
        _ => {}
    }
    if slab && matches!(l.direction, D::X | D::Y) {
        return Err(format!(
            "a slab takes loads normal to it (normal, gravity or z), not along {}: the grillage has no in-plane stiffness",
            l.direction.name()
        ));
    }
    let n = l.points.len();
    let count_ok = match kind {
        Point => n == 1,
        Line => n == 2,
        _ => n == 0 || n >= 3,
    };
    if !count_ok {
        return Err(format!(
            "a {} load has {} point(s): {shape}",
            kind.name(),
            n
        ));
    }
    let tol = Tolerance::default();
    if let Some(p) = l.points.iter().find(|p| !core_bim::on_panel(e, **p, &tol)) {
        let (lo, hi) = outline
            .iter()
            .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), q| {
                (
                    [lo[0].min(q[0]), lo[1].min(q[1])],
                    [hi[0].max(q[0]), hi[1].max(q[1])],
                )
            });
        let coords = if slab || roof {
            "points are [x, y] in plan inside the outline"
        } else {
            "points are [s, z]: s along the wall's base line from its start, z the elevation"
        };
        return Err(format!(
            "point [{}, {}] is outside {} ({coords}, from [{:.3}, {:.3}] to [{:.3}, {:.3}])",
            p[0],
            p[1],
            e.label(),
            lo[0],
            lo[1],
            hi[0],
            hi[1]
        ));
    }
    if kind == Line {
        let (a, b) = (l.points[0], l.points[1]);
        if (b[0] - a[0]).hypot(b[1] - a[1]) <= tol.length {
            return Err(format!("the two points of a line load coincide: {shape}"));
        }
    }
    if n >= 3 {
        let area = (0..n)
            .map(|i| {
                let (a, b) = (l.points[i], l.points[(i + 1) % n]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum::<f64>()
            .abs()
            / 2.0;
        if area <= tol.length * tol.length {
            return Err(format!("the polygon has no area: {shape}"));
        }
    }
    Ok(l)
}

fn check_plate_thickness(t: f64) -> Result<(), String> {
    if t.is_finite() && t > 0.0 && t < 0.5 {
        Ok(())
    } else {
        Err("plate thickness must be between 0 and 0.5 m".into())
    }
}

/// A plate outline needs at least 3 finite points enclosing an area, all in one plane (1 mm).
fn check_plate_outline(pts: &[core_bim::Point3]) -> Result<(), String> {
    if pts.len() < 3
        || pts
            .iter()
            .any(|p| !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()))
    {
        return Err("a plate outline needs at least 3 finite points".into());
    }
    // Newell's normal: its length is twice the polygon's area
    let mut n = [0.0; 3];
    for (i, a) in pts.iter().enumerate() {
        let b = pts[(i + 1) % pts.len()];
        n[0] += (a.y - b.y) * (a.z + b.z);
        n[1] += (a.z - b.z) * (a.x + b.x);
        n[2] += (a.x - b.x) * (a.y + b.y);
    }
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len < 1e-6 {
        return Err("a plate outline must enclose an area".into());
    }
    let p0 = pts[0];
    let off = |p: &core_bim::Point3| {
        ((p.x - p0.x) * n[0] + (p.y - p0.y) * n[1] + (p.z - p0.z) * n[2]) / len
    };
    if pts.iter().any(|p| off(p).abs() > 1e-3) {
        return Err("a plate outline must lie in one plane".into());
    }
    Ok(())
}

/// The geometry and placement of a reference drawing must be finite, with a positive scale.
fn check_underlay_geometry(
    unit_scale: f64,
    layers: &[core_bim::UnderlayLayer],
    offset: [f64; 2],
    rotation: f64,
) -> Result<(), String> {
    if !(unit_scale.is_finite() && unit_scale > 0.0) {
        return Err("unit_scale must be a positive number".into());
    }
    if !(offset.iter().all(|v| v.is_finite()) && rotation.is_finite()) {
        return Err("offset and rotation must be finite".into());
    }
    let finite = layers.iter().all(|l| {
        l.polylines
            .iter()
            .flatten()
            .flatten()
            .all(|v| v.is_finite())
            && l.texts.iter().all(|t| {
                t.at.iter().all(|v| v.is_finite()) && t.height.is_finite() && t.rotation.is_finite()
            })
    });
    if !finite {
        return Err("the drawing has coordinates that are not finite".into());
    }
    if layers
        .iter()
        .all(|l| l.polylines.is_empty() && l.texts.is_empty())
    {
        return Err("the drawing has nothing to show".into());
    }
    Ok(())
}

/// A grid line's look from a command: its levels resolved, the base not above the top.
fn grid_look(m: &Model, look: Option<&crate::GridLookInput>) -> Result<core_bim::GridLook, String> {
    let Some(l) = look else {
        return Ok(core_bim::GridLook::default());
    };
    let level = |r: &Option<String>| -> Result<Option<Id>, String> {
        r.as_deref()
            .map(|r| m.resolve_level(r).map_err(|e| e.to_string()))
            .transpose()
    };
    let (base, top) = (level(&l.base_level)?, level(&l.top_level)?);
    if let (Some(b), Some(t)) = (base, top)
        && m.levels[&b].elevation > m.levels[&t].elevation + 1e-9
    {
        return Err("a grid's base level must not be above its top level".into());
    }
    Ok(core_bim::GridLook {
        group: l
            .group
            .as_deref()
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .map(String::from),
        color: l.color,
        pattern: l.pattern,
        base_level: base,
        top_level: top,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_bim::{MemberKind, SectionRef};

    fn agent() -> ExecContext {
        ExecContext {
            author: Author::Agent {
                model: "test-model".into(),
                session: "s1".into(),
            },
            origin: Origin::Mcp,
            intent: "agent adds beam".into(),
        }
    }

    fn beam_cmd(name: &str) -> Command {
        Command::CreateMember {
            member_type: None,
            kind: MemberKind::Beam,
            start: [0.0, 0.0, 3.0],
            end: [6.0, 0.0, 3.0],
            material: "A572-50".into(),
            section: SectionRef::Catalog {
                designation: "W250x25.3".into(),
            },
            name: Some(name.into()),
            level: None,
            rotation: 0.0,
            releases: None,
        }
    }

    /// RFC 0014: a project uses what its environment offers and nothing else. A change that
    /// brings in another environment's section or steel is refused, and so is opening a file
    /// that uses one, with the way out in the message.
    /// The parameter values of every built-in environment are ones their codes declare, within
    /// range, and equal to the codes' defaults (results carry no `note.env_parameter`).
    #[test]
    fn built_in_parameters_are_declared_and_default() {
        let codes = default_codes();
        for w in crate::workspace::all() {
            assert!(
                parameter_refusals(w).is_empty(),
                "{}: {:?}",
                w.id,
                parameter_refusals(w)
            );
            for id in w.codes {
                let code = codes.get(id).unwrap();
                let p = code_params(code, w).unwrap();
                assert!(!p.modified(code.parameters()), "{} {id}", w.id);
            }
        }
        assert!(
            crate::workspace::find("brazil").unwrap().parameters["nbr8800:2008"]["gamma_a1"]
                == 1.10
        );
    }

    #[test]
    fn a_project_uses_only_its_environment() {
        let me = ExecContext::local_human(Origin::Cli, "test");
        let mut s = Session::new_in("t", "en-US", "brazil");
        s.execute(&[beam_cmd("B1")], &me).unwrap();
        let mut ipe = beam_cmd("B2");
        if let Command::CreateMember { section, .. } = &mut ipe {
            *section = SectionRef::Catalog {
                designation: "IPE200".into(),
            };
        }
        let err = s.execute(&[ipe], &me).unwrap_err().to_string();
        assert!(
            err.contains("ENV_MISSING_ITEM") && err.contains("IPE200"),
            "{err}"
        );
        let mut s355 = beam_cmd("B3");
        if let Command::CreateMember { material, .. } = &mut s355 {
            *material = "S355".into();
        }
        let err = s.execute(&[s355], &me).unwrap_err().to_string();
        assert!(
            err.contains("S355") && err.contains("--from brazil"),
            "{err}"
        );
        assert_eq!(s.model().elements.len(), 1);
        assert!(env_missing_items(s.model()).is_empty());

        // the same model filed under Europe is refused when opened
        let dir = std::env::temp_dir().join(format!("stcad-envmiss-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.stcad");
        let mut doc = Document::new(s.model().clone());
        doc.model.info.workspace = "europe".into();
        // a file of format 14: no snapshot, the workspace id alone
        doc.model.environment = None;
        doc.save(&path).unwrap();
        let err = Session::open(&path).err().unwrap().to_string();
        assert!(
            err.contains("ENV_MISSING_ITEM") && err.contains("W250x25.3"),
            "{err}"
        );
        assert!(err.contains("A572-50"), "{err}");
        // moving it back is the way out; moving it to an environment that lacks its items is
        // refused and changes nothing
        let err = Session::change_environment(&path, Some("india"), false, &me)
            .unwrap_err()
            .to_string();
        assert!(err.contains("ENV_MISSING_ITEM"), "{err}");
        let dry = Session::change_environment(&path, Some("br-abnt"), true, &me).unwrap();
        assert!(!dry.applied && dry.diff.added.iter().any(|n| n == "steel A572-50"));
        let c = Session::change_environment(&path, Some("br-abnt"), false, &me).unwrap();
        assert_eq!(
            (c.from.as_str(), c.to, c.applied),
            ("europe", "brazil", true)
        );
        // the project now carries Brazil's snapshot; taking it again changes nothing
        let again = Session::change_environment(&path, None, false, &me).unwrap();
        assert!(!again.applied && again.diff.is_empty());
        let s = Session::open(&path).unwrap();
        assert_eq!(s.model().info.workspace, "brazil");
        assert!(
            s.document()
                .journal
                .last()
                .unwrap()
                .meta
                .intent
                .contains("brazil")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_template_brings_settings_but_no_geometry() {
        let mut t = storeys().model().clone();
        t.info.workspace = "us".into();
        t.load_cases.insert(
            "W".into(),
            core_bim::LoadCase::new("W", core_bim::LoadNature::Variable, "Wind"),
        );
        assert!(!t.levels.is_empty() && !t.elements.is_empty());
        let m = template_settings(&t, "New", "pt-BR");
        assert_eq!(
            (m.info.name.as_str(), m.info.locale.as_str()),
            ("New", "pt-BR")
        );
        // an older id is taken as the environment it names, whose snapshot comes along
        assert_eq!(m.info.workspace, "usa");
        assert_eq!(m.environment.as_ref().map(|e| e.id.as_str()), Some("usa"));
        assert_eq!(m.load_cases, t.load_cases);
        assert_eq!(m.member_types, t.member_types);
        assert_eq!(m.combination_settings, t.combination_settings);
        assert!(m.levels.is_empty() && m.elements.is_empty() && m.grids.is_empty());
        assert!(m.member_loads.is_empty() && m.nodal_loads.is_empty());
        assert_eq!(m.revision, 0);
    }

    #[test]
    fn a_project_starts_from_a_template_file_and_proposals_are_counted() {
        let dir = std::env::temp_dir().join(format!("stcad-template-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tpl = dir.join("office.stcad");
        let mut s = storeys();
        s.save_as(&tpl, false).unwrap();
        assert_eq!(pending_proposal_count(&tpl), 0);
        s.preview(&[beam_cmd("B9")], &agent()).unwrap();
        assert_eq!(pending_proposal_count(&tpl), 1);

        let p = Session::create_from_template(&dir.join("job"), "Job", "en-US", &tpl).unwrap();
        assert_eq!(p.path(), Some(dir.join("job.stcad").as_path()));
        assert!(p.model().elements.is_empty());
        assert_eq!(p.model().member_types, s.model().member_types);
        let again = Session::create_from_template(&dir.join("job"), "Job", "en-US", &tpl);
        assert!(again.is_err(), "an existing file is not overwritten");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two levels (0 and 3 m), a third at 6 m, a column 0→3, a beam at 3 and a column 3→6.
    fn storeys() -> Session {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "storeys");
        let col = |name: &str, z0: f64, z1: f64, level: &str| Command::CreateMember {
            member_type: None,
            kind: MemberKind::Column,
            start: [0.0, 0.0, z0],
            end: [0.0, 0.0, z1],
            material: "A572-50".into(),
            section: SectionRef::Catalog {
                designation: "W200x46.1".into(),
            },
            name: Some(name.into()),
            level: Some(level.into()),
            rotation: 0.0,
            releases: None,
        };
        let mut beam = beam_cmd("B1");
        if let Command::CreateMember { level, .. } = &mut beam {
            *level = Some("L1".into());
        }
        s.execute(
            &[
                Command::CreateLevel {
                    name: "L0".into(),
                    elevation: 0.0,
                },
                Command::CreateLevel {
                    name: "L1".into(),
                    elevation: 3.0,
                },
                Command::CreateLevel {
                    name: "L2".into(),
                    elevation: 6.0,
                },
                col("C1", 0.0, 3.0, "L0"),
                beam,
                col("C2", 3.0, 6.0, "L1"),
            ],
            &h,
        )
        .unwrap();
        s
    }

    fn ends(s: &Session, mark: &str) -> (f64, f64) {
        let id = s.model().resolve(mark).unwrap();
        let a = s.model().elements[&id].axis().unwrap();
        (a.start.z, a.end.z)
    }

    fn elevation(s: &Session, name: &str) -> f64 {
        let id = s.model().resolve_level(name).unwrap();
        s.model().levels[&id].elevation
    }

    #[test]
    fn moving_a_level_moves_what_lies_on_it() {
        let mut s = storeys();
        let h = ExecContext::local_human(Origin::Gui, "raise L1");
        let set = Command::SetLevel {
            level: "L1".into(),
            name: None,
            elevation: Some(3.5),
            height: None,
        };
        s.execute(&[set], &h).unwrap();
        assert_eq!(elevation(&s, "L1"), 3.5);
        assert_eq!(ends(&s, "B1"), (3.5, 3.5), "the beam on L1 moves");
        assert_eq!(ends(&s, "C1"), (0.0, 3.5), "the column below stretches");
        assert_eq!(ends(&s, "C2"), (3.5, 6.0), "the column above shortens");
        assert_eq!(elevation(&s, "L2"), 6.0, "other levels stay");
        // one undo puts everything back
        s.undo(&h).unwrap();
        assert_eq!(ends(&s, "C1"), (0.0, 3.0));
        assert_eq!(elevation(&s, "L1"), 3.0);
    }

    #[test]
    fn a_storey_height_moves_the_levels_above() {
        let mut s = storeys();
        let h = ExecContext::local_human(Origin::Gui, "taller ground storey");
        let set = Command::SetLevel {
            level: "L0".into(),
            name: Some("Ground".into()),
            elevation: None,
            height: Some(4.0),
        };
        s.execute(&[set], &h).unwrap();
        assert!(s.model().resolve_level("Ground").is_ok());
        assert_eq!(elevation(&s, "L1"), 4.0);
        assert_eq!(elevation(&s, "L2"), 7.0);
        assert_eq!(ends(&s, "C1"), (0.0, 4.0));
        assert_eq!(ends(&s, "B1"), (4.0, 4.0));
        assert_eq!(ends(&s, "C2"), (4.0, 7.0));
    }

    #[test]
    fn level_edits_keep_the_order_and_names_unique() {
        let mut s = storeys();
        let h = ExecContext::local_human(Origin::Gui, "bad edits");
        for bad in [
            Command::SetLevel {
                level: "L1".into(),
                name: None,
                elevation: Some(6.5),
                height: None,
            },
            Command::SetLevel {
                level: "L2".into(),
                name: None,
                elevation: None,
                height: Some(3.0),
            },
            Command::SetLevel {
                level: "L1".into(),
                name: Some("L2".into()),
                elevation: None,
                height: None,
            },
        ] {
            assert!(
                s.execute(std::slice::from_ref(&bad), &h).is_err(),
                "{bad:?}"
            );
        }
        assert_eq!(elevation(&s, "L1"), 3.0);
    }

    #[test]
    fn levels_in_use_cannot_be_deleted() {
        let mut s = storeys();
        let h = ExecContext::local_human(Origin::Gui, "delete levels");
        let del = |l: &str| Command::DeleteLevel { level: l.into() };
        assert!(s.execute(&[del("L1")], &h).is_err(), "B1 and C2 are on L1");
        // L2 has no elements: it goes
        s.execute(&[del("L2")], &h).unwrap();
        assert!(s.model().resolve_level("L2").is_err());
    }

    fn underlay_cmd(level: &str) -> Command {
        Command::CreateUnderlay {
            level: level.into(),
            name: "Arquitetura".into(),
            source: "C:/obra/arq.dxf".into(),
            format: "DXF".into(),
            unit_scale: 0.001,
            layers: vec![
                core_bim::UnderlayLayer {
                    name: "PAREDES".into(),
                    visible: true,
                    color: None,
                    polylines: vec![vec![[0.0, 0.0], [4.0, 0.0]]],
                    texts: vec![],
                },
                core_bim::UnderlayLayer {
                    name: "MOBILIA".into(),
                    visible: true,
                    color: None,
                    polylines: vec![vec![[1.0, 1.0], [2.0, 1.0]]],
                    texts: vec![],
                },
            ],
            offset: [0.0, 0.0],
            rotation: 0.0,
        }
    }

    #[test]
    fn a_level_holds_reference_drawings_that_move_align_and_go_with_it() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Gui, "underlay");
        s.execute(
            &[Command::CreateLevel {
                name: "L1".into(),
                elevation: 3.0,
            }],
            &h,
        )
        .unwrap();
        assert!(s.execute(&[underlay_cmd("nope")], &h).is_err());
        s.execute(&[underlay_cmd("L1")], &h).unwrap();
        let m = s.model();
        let u = m.underlays.values().next().unwrap().clone();
        assert_eq!(
            (u.format.as_str(), u.visible, u.locked),
            ("dxf", true, false)
        );
        assert_eq!(u.level, m.resolve_level("L1").unwrap());
        // move, hide a layer, lock
        s.execute(
            &[Command::SetUnderlay {
                underlay: "Arquitetura".into(),
                name: None,
                level: None,
                offset: Some([10.0, 5.0]),
                rotation: None,
                opacity: Some(0.3),
                visible: None,
                locked: Some(true),
                layers_visible: [("MOBILIA".to_string(), false)].into(),
                source: None,
                unit_scale: None,
                layers: None,
            }],
            &h,
        )
        .unwrap();
        let u = s.model().underlays[&u.id].clone();
        assert_eq!(u.offset, [10.0, 5.0]);
        assert!(u.locked && !u.layers[1].visible && u.opacity == 0.3);
        // the end of the wall, now at (14, 5), onto (20, 0); then a quarter turn about it
        s.execute(
            &[Command::AlignUnderlay {
                underlay: "Arquitetura".into(),
                from: vec![[14.0, 5.0], [10.0, 5.0]],
                to: vec![[20.0, 0.0], [20.0, -4.0]],
            }],
            &h,
        )
        .unwrap();
        let u = s.model().underlays[&u.id].clone();
        let end = u.to_model([4.0, 0.0]);
        let start = u.to_model([0.0, 0.0]);
        assert!(
            (end[0] - 20.0).abs() < 1e-9 && end[1].abs() < 1e-9,
            "{end:?}"
        );
        assert!((start[0] - 20.0).abs() < 1e-9 && (start[1] + 4.0).abs() < 1e-9);
        // bad edits are refused
        let bad = Command::SetUnderlay {
            underlay: "Arquitetura".into(),
            name: None,
            level: None,
            offset: None,
            rotation: None,
            opacity: Some(2.0),
            visible: None,
            locked: None,
            layers_visible: Default::default(),
            source: None,
            unit_scale: None,
            layers: None,
        };
        assert!(s.execute(&[bad], &h).is_err());
        // deleting the level takes its drawings along, and undo brings both back
        s.execute(&[Command::DeleteLevel { level: "L1".into() }], &h)
            .unwrap();
        assert!(s.model().underlays.is_empty() && s.model().levels.is_empty());
        s.undo(&h).unwrap();
        assert_eq!(s.model().underlays.len(), 1);
        s.execute(
            &[Command::DeleteUnderlay {
                underlay: "Arquitetura".into(),
            }],
            &h,
        )
        .unwrap();
        assert!(s.model().underlays.is_empty());
    }

    #[test]
    fn free_and_sector_grids_cross_where_columns_go() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Gui, "grid");
        let mut cmds =
            crate::sector_grid_commands("", [0.0, 0.0], &[5.0, 10.0], &[0.0, 45.0, 90.0]).unwrap();
        assert_eq!(cmds.len(), 5);
        cmds.push(Command::CreateGridCurve {
            name: "D".into(),
            shape: core_bim::GridShape::Line {
                start: [-1.0, 3.0],
                end: [12.0, 3.0],
            },
            look: None,
        });
        s.execute(&cmds, &h).unwrap();
        let m = s.model();
        // the centre, 3 rays × 2 arcs, and D (y = 3) across the 45° and 90° rays and each arc
        let nodes = m.grid_nodes();
        assert_eq!(nodes.len(), 1 + 6 + 4, "{nodes:?}");
        // the same name twice, a degenerate arc: refused
        assert!(
            s.execute(
                &[Command::CreateGridCurve {
                    name: "D".into(),
                    shape: core_bim::GridShape::Line {
                        start: [0.0, 0.0],
                        end: [1.0, 1.0]
                    },
                    look: None,
                }],
                &h
            )
            .is_err()
        );
        assert!(
            s.execute(
                &[Command::CreateGridCurve {
                    name: "Z".into(),
                    shape: core_bim::GridShape::Arc {
                        center: [0.0, 0.0],
                        radius: 0.0,
                        start_angle: 0.0,
                        end_angle: 90.0
                    },
                    look: None,
                }],
                &h
            )
            .is_err()
        );
        // a full circle: 0…360° makes 4 rays, not 5
        let full =
            crate::sector_grid_commands("P", [0.0, 0.0], &[4.0], &[0.0, 90.0, 180.0, 270.0, 360.0])
                .unwrap();
        assert_eq!(full.len(), 4 + 1);
    }

    #[test]
    fn reference_drawings_survive_save_and_load() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Gui, "underlay");
        s.execute(
            &[
                Command::CreateLevel {
                    name: "L1".into(),
                    elevation: 0.0,
                },
                underlay_cmd("L1"),
            ],
            &h,
        )
        .unwrap();
        let json = serde_json::to_string(s.model()).unwrap();
        let back: Model = serde_json::from_str(&json).unwrap();
        assert_eq!(&back.underlays, &s.model().underlays);
        // a model without drawings is written as before
        assert!(
            !serde_json::to_string(&Model::new("x", "en-US"))
                .unwrap()
                .contains("underlays")
        );
    }

    fn type_of(s: &Session, mark: &str) -> core_bim::MemberType {
        let id = s.model().resolve(mark).unwrap();
        let ty = s.model().elements[&id].member_type.expect("typed");
        s.model().member_types[&ty].clone()
    }

    #[test]
    fn new_members_share_the_type_of_their_kind_material_and_section() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "beams");
        s.execute(&[beam_cmd("B1"), beam_cmd("B2")], &h).unwrap();
        assert_eq!(s.model().member_types.len(), 1);
        let t = type_of(&s, "B1");
        assert_eq!(t, type_of(&s, "B2"));
        assert_eq!(t.name, "Beam W250x25.3 A572-50");
        // a new section moves the member to (a new) type of that section
        s.execute(
            &[Command::SetSection {
                element: "B2".into(),
                section: SectionRef::Catalog {
                    designation: "W310x32.7".into(),
                },
            }],
            &h,
        )
        .unwrap();
        assert_eq!(s.model().member_types.len(), 2);
        assert_ne!(type_of(&s, "B2").id, t.id);
        assert!(s.validate().iter().all(|i| i.code != "issue.type_mismatch"));
    }

    #[test]
    fn editing_a_type_updates_its_members_in_one_undo() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Gui, "types");
        s.execute(&[beam_cmd("B1"), beam_cmd("B2")], &h).unwrap();
        let t = type_of(&s, "B1");
        s.execute(
            &[Command::SetMemberType {
                member_type: t.name.clone(),
                name: Some("V-principal".into()),
                material: Some("A36".into()),
                section: Some(SectionRef::Catalog {
                    designation: "W310x32.7".into(),
                }),
            }],
            &h,
        )
        .unwrap();
        for mark in ["B1", "B2"] {
            let id = s.model().resolve(mark).unwrap();
            let e = &s.model().elements[&id];
            assert_eq!(e.material.grade, "A36");
            assert_eq!(e.section().unwrap().to_string(), "W310x32.7");
        }
        assert_eq!(type_of(&s, "B1").name, "V-principal");
        s.undo(&h).unwrap();
        let id = s.model().resolve("B2").unwrap();
        assert_eq!(s.model().elements[&id].material.grade, "A572-50");
    }

    #[test]
    fn duplicate_switch_and_delete_types() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Gui, "types");
        s.execute(&[beam_cmd("B1"), beam_cmd("B2")], &h).unwrap();
        let t = type_of(&s, "B1");
        s.execute(
            &[Command::DuplicateMemberType {
                member_type: t.name.clone(),
                name: "Copy".into(),
                elements: vec!["B2".into()],
            }],
            &h,
        )
        .unwrap();
        assert_eq!(type_of(&s, "B2").name, "Copy");
        // a type in use is not deleted; switched back, the copy can go
        let del = Command::DeleteMemberType {
            member_type: "Copy".into(),
        };
        assert!(s.execute(std::slice::from_ref(&del), &h).is_err());
        s.execute(
            &[
                Command::SetElementType {
                    element: "B2".into(),
                    member_type: t.name.clone(),
                },
                del,
            ],
            &h,
        )
        .unwrap();
        assert_eq!(s.model().member_types.len(), 1);
        // the kind must match
        let mut col = beam_cmd("C1");
        if let Command::CreateMember { kind, .. } = &mut col {
            *kind = MemberKind::Column;
        }
        s.execute(&[col], &h).unwrap();
        assert!(
            s.execute(
                &[Command::SetElementType {
                    element: "C1".into(),
                    member_type: t.name.clone(),
                }],
                &h
            )
            .is_err()
        );
    }

    #[test]
    fn untyped_members_of_older_files_get_types() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Gui, "types");
        s.execute(&[beam_cmd("B1"), beam_cmd("B2")], &h).unwrap();
        // as in a file written before types existed
        s.doc.model.member_types.clear();
        for e in s.doc.model.elements.values_mut() {
            e.member_type = None;
        }
        s.execute(&[Command::AssignMemberTypes {}], &h).unwrap();
        assert_eq!(s.model().member_types.len(), 1);
        assert_eq!(type_of(&s, "B1"), type_of(&s, "B2"));
    }

    #[test]
    fn agents_cannot_execute_directly_and_propose_mode_needs_human() {
        let mut s = Session::new("t", "en-US");
        assert!(matches!(
            s.execute(&[beam_cmd("B1")], &agent()),
            Err(ApiError::Policy(_))
        ));
        let p = s.preview(&[beam_cmd("B1")], &agent()).unwrap();
        assert!(
            p.stored && s.model().elements.is_empty(),
            "preview must not mutate"
        );
        assert!(matches!(
            s.commit_proposal(&p.token, &agent()),
            Err(ApiError::Policy(_))
        ));
        let human = ExecContext::local_human(Origin::Cli, "approve");
        let out = s.commit_proposal(&p.token, &human).unwrap();
        assert_eq!(out.revision, 1);
        let tx = s.document().journal.last().unwrap();
        assert!(
            tx.meta.proposed_by.as_ref().unwrap().is_agent(),
            "authorship trail kept"
        );
    }

    #[test]
    fn stale_proposals_are_refused() {
        let mut s = Session::new("t", "en-US");
        s.policy.agent_mode = AgentMode::Autonomous;
        let p = s.preview(&[beam_cmd("B1")], &agent()).unwrap();
        s.execute(
            &[beam_cmd("B2")],
            &ExecContext::local_human(Origin::Gui, "human edit"),
        )
        .unwrap();
        assert!(matches!(
            s.commit_proposal(&p.token, &agent()),
            Err(ApiError::StaleProposal { .. })
        ));
    }

    #[test]
    fn batch_can_reference_elements_created_earlier_and_check_runs() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "frame");
        s.execute(
            &[
                beam_cmd("B1"),
                Command::uniform_load("B1", "Q", 10_000.0, Default::default()),
            ],
            &h,
        )
        .unwrap();
        // a lone beam has no supports: the frame solver reports a mechanism…
        assert!(
            s.analyze()
                .warnings
                .iter()
                .any(|w| w.starts_with("mechanism"))
        );
        assert!(s.check("nbr8800").unwrap().is_empty());
        // …while the didactic solver treats it as simply supported
        s.set_solver(SolverKind::SimpleSpan);
        let checks = s.check("nbr8800").unwrap();
        assert!(checks.iter().any(|c| c.check == "check.bending"));
    }

    /// Modal analysis and P-Delta run on a project: the default mass source is the
    /// permanent cases with the self weight, more mass lowers the frequencies, and the
    /// second-order analysis moves the frame further than the first-order one.
    #[test]
    fn modal_and_p_delta_run_on_a_project() {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let source = s.default_mass_source();
        assert!(
            source.iter().any(|(c, f)| c == "G" && *f == 1.0),
            "{source:?}"
        );
        assert!(!source.iter().any(|(c, _)| c == "Q"));
        let m = s.modal(4, vec![]);
        assert_eq!(m.modes.len(), 4, "{:?}", m.warnings);
        assert!(m.modes.windows(2).all(|w| w[0].frequency <= w[1].frequency));
        let heavier = s.modal(4, vec![("G".into(), 1.0), ("Q".into(), 0.3)]);
        assert!(heavier.modes[0].frequency < m.modes[0].frequency);

        let sway = |s: &mut Session| -> f64 {
            s.analyze()
                .nodes
                .iter()
                .map(|n| n.u[0].abs().max(n.u[1].abs()))
                .fold(0.0, f64::max)
        };
        let first = sway(&mut s);
        s.set_solver(SolverKind::FramePDelta);
        let second = sway(&mut s);
        assert!(s.analyze().solver.contains("P-Delta"));
        assert!(
            second >= first && second < 1.5 * first,
            "{first} → {second}"
        );
        assert_eq!("p-delta".parse::<SolverKind>(), Ok(SolverKind::FramePDelta));
    }

    /// Buckling runs on a project: every ultimate combination has its load factors in
    /// ascending order, and pinned bases lower the critical one.
    #[test]
    fn buckling_runs_on_a_project() {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let fixed = s.buckling(3);
        assert!(fixed.solved, "{:?}", fixed.warnings);
        let uls = s
            .combinations()
            .iter()
            .filter(|c| c.limit_state == core_bim::LimitState::Uls)
            .count();
        assert!(uls > 0 && fixed.combinations.len() == uls);
        for c in &fixed.combinations {
            assert_eq!(c.modes.len(), 3, "{}", c.combination);
            assert!(c.modes.windows(2).all(|w| w[0].factor <= w[1].factor));
        }
        s.set_solver(SolverKind::FramePinned);
        let pinned = s.buckling(1);
        let factor =
            |r: &analysis_engine::buckling::BucklingResults| r.critical().unwrap().1.factor;
        assert!(factor(&pinned) < factor(&fixed));
    }

    #[test]
    fn invalid_profile_is_rejected_at_planning() {
        let mut s = Session::new("t", "en-US");
        let mut c = beam_cmd("B1");
        if let Command::CreateMember { section, .. } = &mut c {
            *section = SectionRef::Catalog {
                designation: "W999x1".into(),
            };
        }
        let err = s
            .execute(&[c], &ExecContext::local_human(Origin::Cli, "x"))
            .unwrap_err();
        assert!(matches!(err, ApiError::Invalid { index: 0, .. }), "{err}");
    }

    fn parametric(text: &str) -> SectionRef {
        SectionRef::Parametric(core_bim::ParametricSection::parse(text).unwrap())
    }

    /// The effective lengths of a channel (RFC 0020, 5.5): those given, else the member's length.
    /// A length that is not positive, or on a section whose checks take K = 1.0, is refused.
    #[test]
    fn effective_lengths_are_for_channels() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "lengths");
        let beam = |name: &str, section: &str| {
            let mut c = beam_cmd(name);
            if let Command::CreateMember { section: sec, .. } = &mut c {
                *sec = parametric(section);
            }
            c
        };
        s.execute(
            &[
                beam("V1", "Ue 200x75x20x2.65"),
                beam("V2", "PS 500x250x8x16"),
            ],
            &h,
        )
        .unwrap();
        let design = |element: &str, value: serde_json::Value| Command::SetExtension {
            element: element.into(),
            key: steel_domain::nbr8800::DESIGN_EXT.into(),
            value,
        };
        s.execute(
            &[design(
                "V1",
                serde_json::json!({ "lb": 1.5, "ky_ly": 2.0, "kz_lz": 2.5 }),
            )],
            &h,
        )
        .unwrap();
        let of = |s: &Session, name: &str| {
            let e = s.model().elements.values().find(|e| e.label() == name);
            steel_domain::nbr8800::bracing(e.unwrap())
        };
        assert_eq!(of(&s, "V1").effective_lengths(6.0), [6.0, 2.0, 2.5]);
        assert_eq!(of(&s, "V1").lb, Some(1.5));
        assert_eq!(of(&s, "V2").effective_lengths(6.0), [6.0; 3]);
        for refused in [
            design("V1", serde_json::json!({ "kx_lx": 0.0 })),
            design("V1", serde_json::json!({ "kz_lz": -1.0 })),
            design("V2", serde_json::json!({ "ky_ly": 2.0 })),
        ] {
            assert!(s.execute(&[refused], &h).is_err());
        }
        // the lateral bracing alone is still accepted in any section
        s.execute(&[design("V2", serde_json::json!({ "lb": 2.0 }))], &h)
            .unwrap();
    }

    /// Parametric sections are rounded to 0.1 mm, share types when equal, are refused when
    /// impossible, and a welded I is design-checked while a hollow section reports
    /// `check.not_covered` (RFC 0003). So does a cold-formed channel, from the catalog or not: it
    /// is never checked to NBR 8800 (RFC 0020).
    #[test]
    fn parametric_sections_are_typed_checked_or_reported() {
        let mut s = Session::new("t", "en-US");
        s.set_solver(SolverKind::SimpleSpan);
        let h = ExecContext::local_human(Origin::Cli, "parametric");
        let beam = |name: &str, section: SectionRef| {
            let mut c = beam_cmd(name);
            if let Command::CreateMember { section: sec, .. } = &mut c {
                *sec = section;
            }
            c
        };
        let off = SectionRef::Parametric(core_bim::ParametricSection::WeldedI {
            d: 0.500_02,
            bf: 0.25,
            tw: 0.008,
            tf: 0.016,
        });
        s.execute(
            &[
                beam("V1", parametric("PS 500x250x8x16")),
                beam("V2", off),
                beam("V3", parametric("RHS 200x100x8")),
                beam("V5", parametric("Ue 200x75x20x2.65")),
                beam(
                    "V6",
                    SectionRef::Catalog {
                        designation: "U 150x50x3".into(),
                    },
                ),
                Command::uniform_load("V1", "Q", 10_000.0, Default::default()),
                Command::uniform_load("V3", "Q", 1_000.0, Default::default()),
                Command::uniform_load("V5", "Q", 1_000.0, Default::default()),
                Command::uniform_load("V6", "Q", 1_000.0, Default::default()),
            ],
            &h,
        )
        .unwrap();
        let ty = |n: &str| {
            let e = s
                .model()
                .elements
                .values()
                .find(|e| e.label() == n)
                .unwrap();
            e.member_type.unwrap()
        };
        assert_eq!(ty("V1"), ty("V2"));
        assert_ne!(ty("V1"), ty("V3"));
        let bad = s.execute(&[beam("V4", parametric("PS 30x250x8x16"))], &h);
        assert!(bad.is_err());
        let checks = s.check("nbr8800").unwrap();
        let of = |n: &str| -> Vec<&CheckResult> {
            checks.iter().filter(|c| c.element_label == n).collect()
        };
        assert!(of("V1").iter().any(|c| c.check == "check.bending"));
        for name in ["V3", "V5", "V6"] {
            let v = of(name);
            assert_eq!(v.len(), 1, "{name}");
            assert_eq!(v[0].check, "check.not_covered");
            assert_eq!(v[0].status, design_codes::CheckStatus::NotApplicable);
        }
    }

    /// Each steel member goes to one code: NBR 14762 for U and Ue sections, NBR 8800 for the rest,
    /// a hollow section included (RFC 0020, 6). An environment without a `cold_formed` code keeps
    /// the channels with its steel code, which does not cover them.
    #[test]
    fn each_steel_member_has_one_code() {
        let h = ExecContext::local_human(Origin::Cli, "codes");
        let beams = |s: &mut Session, steel: &str, sections: &[(&str, &str)]| {
            let commands: Vec<Command> = sections
                .iter()
                .flat_map(|(name, section)| {
                    let mut c = beam_cmd(name);
                    if let Command::CreateMember {
                        section: sec,
                        material,
                        ..
                    } = &mut c
                    {
                        *sec = parametric(section);
                        *material = steel.into();
                    }
                    [
                        c,
                        Command::uniform_load(name, "Q", 1_000.0, Default::default()),
                    ]
                })
                .collect();
            s.set_solver(SolverKind::SimpleSpan);
            s.execute(&commands, &h).unwrap();
        };
        let of = |checks: &[CheckResult], name: &str| -> Vec<(String, String, String)> {
            checks
                .iter()
                .filter(|c| c.element_label == name)
                .map(|c| (c.code.clone(), c.check.clone(), c.notes.join(",")))
                .collect()
        };
        let one = |code: &str, note: &str| {
            vec![(
                code.to_string(),
                "check.not_covered".to_string(),
                note.to_string(),
            )]
        };

        let mut s = Session::new_in("t", "en-US", "brazil");
        beams(
            &mut s,
            "A572-50",
            &[
                ("V1", "PS 500x250x8x16"),
                ("V2", "Ue 200x75x20x2.65"),
                ("V3", "U 150x50x3"),
                ("V4", "RHS 200x100x8"),
            ],
        );
        // without a code: each member once, with its own
        let all = s.check_all();
        assert!(
            of(&all, "V1")
                .iter()
                .all(|(code, check, _)| code == "nbr8800:2008" && check != "check.not_covered")
        );
        let pending = one("nbr14762:2010", "note.nbr14762_not_connected");
        assert_eq!(of(&all, "V2"), pending);
        assert_eq!(of(&all, "V3"), pending);
        assert_eq!(
            of(&all, "V4"),
            one("nbr8800:2008", "note.section_not_covered")
        );
        // with a code: the members of the other one are listed
        let steel = s.check("nbr8800").unwrap();
        let other = "note.checked_by_other_code";
        assert_eq!(of(&steel, "V2"), one("nbr8800:2008", other));
        let cold = s.check("nbr14762").unwrap();
        assert_eq!(of(&cold, "V1"), one("nbr14762:2010", other));
        assert_eq!(of(&cold, "V4"), one("nbr14762:2010", other));
        assert_eq!(of(&cold, "V2"), pending);

        let mut s = Session::new_in("t", "en-US", "europe");
        beams(&mut s, "S355", &[("V2", "Ue 200x75x20x2.65")]);
        let all = s.check_all();
        assert_eq!(
            of(&all, "V2"),
            one("en1993-1-1:2005", "note.section_not_covered")
        );
        assert!(s.check("nbr14762").is_err());
    }

    /// Plates: created in a plane, thickness changed, a thickness outside the workspace's series
    /// warns with the next one, and the material list groups plates by thickness.
    #[test]
    fn plates_follow_the_thickness_series() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "plates");
        let plate = |name: &str, t: f64, z: f64| Command::CreatePlate {
            outline: vec![[0.0, 0.0, z], [0.4, 0.0, z], [0.4, 0.3, z], [0.0, 0.3, z]],
            thickness: t,
            material: "A36".into(),
            name: Some(name.into()),
            level: None,
        };
        s.execute(&[plate("CH1", 0.0125, 0.0), plate("CH2", 0.0125, 1.0)], &h)
            .unwrap();
        let warn = |s: &Session| {
            s.validate()
                .into_iter()
                .filter(|i| i.code == "issue.nonstandard_plate")
                .collect::<Vec<_>>()
        };
        assert!(warn(&s).is_empty());
        s.execute(
            &[Command::SetPlateThickness {
                element: "CH2".into(),
                thickness: 0.0113,
            }],
            &h,
        )
        .unwrap();
        let w = warn(&s);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].args["suggested"], "CH 12.5");
        // not plane, not steel, absurd thickness
        let skew = Command::CreatePlate {
            outline: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.1],
                [0.0, 1.0, 0.0],
            ],
            thickness: 0.01,
            material: "A36".into(),
            name: None,
            level: None,
        };
        assert!(s.execute(&[skew], &h).is_err());
        let mut concrete = plate("CH3", 0.01, 2.0);
        if let Command::CreatePlate { material, .. } = &mut concrete {
            *material = "C30".into();
        }
        assert!(s.execute(&[concrete], &h).is_err());
        assert!(s.execute(&[plate("CH4", 2.0, 3.0)], &h).is_err());
        let bom = crate::bom::material_list(s.model());
        assert_eq!(bom.plates.len(), 2);
        assert_eq!(bom.plate_groups.len(), 2);
        let g = bom
            .plate_groups
            .iter()
            .find(|g| g.name == "CH 12.5")
            .unwrap();
        assert_eq!(g.count, 1);
        assert!((g.area - 0.12).abs() < 1e-9);
        assert!((g.mass - 0.12 * 0.0125 * 7850.0).abs() < 1e-9);
    }

    /// A base plate thinner than required gets the next thickness of the series in its record.
    #[test]
    fn thin_base_plates_get_a_commercial_thickness() {
        let text = include_str!("../../../examples/mixed-frame.json").replacen(
            "\"plate_thickness\": 0.025",
            "\"plate_thickness\": 0.004",
            1,
        );
        let cmds: Vec<Command> = serde_json::from_str(&text).unwrap();
        let mut s = Session::new("t", "en-US");
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let checks = s.check("nbr8800").unwrap();
        let bp = checks
            .iter()
            .find(|c| c.check == "check.base_plate_bending" && c.capacity < 0.005)
            .expect("the thin base plate is checked");
        assert!(bp.demand > 0.004, "required {}", bp.demand);
        let sug = bp
            .steps
            .iter()
            .find(|x| x.label == "step.plate_thickness_suggested")
            .expect("a suggested thickness");
        let series = steel_domain::catalog::plate_series("br").unwrap();
        assert_eq!(series.at_least(bp.demand), Some(sug.value));
        assert!(
            s.validate()
                .iter()
                .any(|i| i.code == "issue.nonstandard_plate")
        );
    }

    /// A rigid anchor plate cut from a catalog plate is placed on a beam end, checked
    /// (anchors in shear, plate rigidity under the end forces), listed under its plate with the
    /// catalog mass and not warned about; on a column it is refused; a plate in a steel it is
    /// not supplied in gets a warning.
    #[test]
    fn anchor_plates_are_cut_from_catalog_plates() {
        let mut cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        let anchor = |member: &str, name: &str| {
            serde_json::from_value::<Command>(serde_json::json!({
                "op": "create_connection", "members": [member], "material": "A36", "name": name,
                "spec": {"template": "anchor_plate", "at": "end", "plate": "CH 19", "b": 0.25,
                    "l": 0.35, "fc": 30e6,
                    "anchors": {"bolt": {"standard": "F1554 Gr36", "diameter": 0.019},
                        "rows": 2, "cols": 2, "pitch": 0.25, "gauge": 0.15}}
            }))
            .unwrap()
        };
        // the example's fin plates sit on SB1's ends: the anchor plate replaces them
        cmds.retain(|c| !matches!(c, Command::CreateConnection { name: Some(n), .. } if n.starts_with("CN")));
        cmds.push(anchor("SB1", "AP1"));
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "t");
        s.execute(&cmds, &h).unwrap();
        let ap = s.model().resolve("AP1").unwrap();
        let checks = s.check("nbr8800").unwrap();
        let mine: Vec<_> = checks.iter().filter(|c| c.element == ap).collect();
        for key in ["check.anchor_shear", "check.anchor_plate_rigidity"] {
            assert!(mine.iter().any(|c| c.check == key), "{key} in {mine:?}");
        }
        let bom = crate::bom::material_list(s.model());
        let line = bom.plates.iter().find(|p| p.connection == "AP1").unwrap();
        assert_eq!(line.name, "CH 19");
        assert!((line.mass - 0.25 * 0.35 * 7.85 * 19.0).abs() < 1e-9);
        assert!((line.size[2] - 0.35).abs() < 1e-12);
        assert!(s.validate().iter().all(|i| i.entity != Some(ap)));
        assert!(s.execute(&[anchor("SC1", "AP2")], &h).is_err());
        // S355 is not supplied as a Brazilian plate
        let mut odd = anchor("SB1", "AP3");
        if let Command::CreateConnection { material, .. } = &mut odd {
            *material = "S355".into();
        }
        // one connection per member end: AP1 goes first
        let again = s.execute(std::slice::from_ref(&odd), &h);
        assert!(again.is_err());
        let del = Command::DeleteElement {
            element: "AP1".into(),
        };
        s.execute(&[del, odd], &h).unwrap();
        let ap3 = s.model().resolve("AP3").unwrap();
        assert!(
            s.validate()
                .iter()
                .any(|i| i.entity == Some(ap3) && i.code == "issue.plate_grade_not_supplied")
        );
    }

    /// RFC 0019: a connection created with its sizes left out follows its beam. An end plate
    /// given only its template gets the bolts and plate of the beam; a deeper section gives it
    /// more rows in the same transaction (undone together); values given are fixed and kept.
    #[test]
    fn automatic_connections_follow_their_beam() {
        let mut cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        cmds.retain(|c| !matches!(c, Command::CreateConnection { name: Some(n), .. } if n.starts_with("CN")));
        let conn = |members: &[&str], name: &str, spec: serde_json::Value| {
            serde_json::from_value::<Command>(serde_json::json!({
                "op": "create_connection", "members": members, "material": "A36",
                "name": name, "spec": spec
            }))
            .unwrap()
        };
        cmds.push(conn(
            &["SB1", "SC2"],
            "EP",
            serde_json::json!({"template": "end_plate", "at": "end"}),
        ));
        cmds.push(conn(
            &["SB1", "SC1"],
            "ST",
            serde_json::json!({"template": "shear_tab", "at": "start",
                "bolts": {"rows": 2, "pitch": "auto"}, "plate_height": "auto"}),
        ));
        let mut s = Session::new_in("t", "pt-BR", "br-abnt");
        let h = ExecContext::local_human(Origin::Cli, "t");
        s.execute(&cmds, &h).unwrap();
        let spec = |s: &Session, name: &str| {
            let id = s.model().resolve(name).unwrap();
            let ElementKind::Connection { params, .. } = &s.model().elements[&id].kind else {
                panic!("a connection");
            };
            steel_domain::connection::ConnectionSpec::from_params(params).unwrap()
        };
        let rows = |s: &Session, name: &str| spec(s, name).template.bolts().unwrap().rows;
        let ep = spec(&s, "EP");
        assert!(ep.is_auto("bolts.rows") && ep.is_auto("plate_thickness"));
        assert!(!ep.is_auto("bolts.cols"), "a choice is never automatic");
        // the same sizes as the panel's preset for that beam
        let det = crate::components::Detailing::of_model(s.model());
        let sb1 = s.model().resolve("SB1").unwrap();
        let sizes = crate::parts3d::sizes(&s.model().elements[&sb1]);
        let lay = crate::components::layout(s.workspace(), &det, sizes, &Default::default());
        let b = ep.template.bolts().unwrap();
        assert_eq!(
            (b.rows, b.cols, b.bolt.diameter),
            (lay.rows, 2, lay.bolt.diameter)
        );
        assert_eq!(ep.template.plate_thickness(), lay.end_plate_thickness);
        let st = spec(&s, "ST");
        assert!(!st.is_auto("bolts.rows") && st.is_auto("bolts.pitch"));
        assert_eq!(rows(&s, "ST"), 2);
        // a W530 instead of the W250: more rows on the end plate, the tab keeps its two
        let before = rows(&s, "EP");
        let deeper: Command = serde_json::from_value(serde_json::json!({
            "op": "set_section", "element": "SB1",
            "section": {"type": "catalog", "designation": "W530x66"}}))
        .unwrap();
        s.execute(&[deeper], &h).unwrap();
        let after = rows(&s, "EP");
        assert!(after > before, "{before} → {after} rows");
        assert_eq!(rows(&s, "ST"), 2);
        let ElementKind::Connection { params, .. } =
            &s.model().elements[&s.model().resolve("ST").unwrap()].kind
        else {
            unreachable!()
        };
        let tab = steel_domain::connection::ConnectionTemplate::from_params(params).unwrap();
        let [_, _, h_tab] = tab.plate_size();
        let pitch = tab.bolts().unwrap().pitch;
        assert!(
            h_tab > pitch,
            "the automatic height fits the two fixed rows"
        );
        // one undo brings the beam and its connection back together
        s.undo(&h).unwrap();
        assert_eq!(rows(&s, "EP"), before);
        // a spec cannot make a choice automatic
        let bad = conn(
            &["SB1", "SC2"],
            "X",
            serde_json::json!({"template": "end_plate", "auto": ["bolts.cols"]}),
        );
        assert!(s.execute(&[bad], &h).is_err());
    }

    /// RFC 0019 §1.4–1.5: `set_connection` changes a connection in place (same id): a number
    /// fixes a value, `"auto"` returns it to the beam; fixed values that no longer fit the beam
    /// are warned about; the template cannot change.
    #[test]
    fn connections_are_edited_in_place() {
        let mut cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        cmds.retain(|c| !matches!(c, Command::CreateConnection { name: Some(n), .. } if n.starts_with("CN")));
        let json = |v: serde_json::Value| serde_json::from_value::<Command>(v).unwrap();
        cmds.push(json(serde_json::json!({"op": "create_connection",
            "members": ["SB1", "SC2"], "material": "A36", "name": "EP",
            "spec": {"template": "end_plate", "at": "end"}})));
        cmds.push(json(serde_json::json!({"op": "create_connection",
            "members": ["SB1", "SC1"], "material": "A36", "name": "ST",
            "spec": {"template": "shear_tab", "at": "start"}})));
        let mut s = Session::new_in("t", "pt-BR", "br-abnt");
        let h = ExecContext::local_human(Origin::Cli, "t");
        s.execute(&cmds, &h).unwrap();
        let id = s.model().resolve("EP").unwrap();
        let spec = |s: &Session, name: &str| {
            let e = &s.model().elements[&s.model().resolve(name).unwrap()];
            let ElementKind::Connection { params, .. } = &e.kind else {
                panic!("a connection")
            };
            steel_domain::connection::ConnectionSpec::from_params(params).unwrap()
        };
        let set = |name: &str, params: serde_json::Value| {
            json(
                serde_json::json!({"op": "set_connection", "connection": name,
                "params": params}),
            )
        };
        let warned = |s: &Session, code: &str| s.validate().iter().any(|i| i.code == code);
        let auto_rows = spec(&s, "EP").template.bolts().unwrap().rows;
        assert!(!warned(&s, "issue.connection_bolts_outside_web"));
        // six rows fixed: more than the W250's web takes
        s.execute(&[set("EP", serde_json::json!({"bolts": {"rows": 6}}))], &h)
            .unwrap();
        assert_eq!(s.model().resolve("EP").unwrap(), id, "the same element");
        let ep = spec(&s, "EP");
        assert_eq!(ep.template.bolts().unwrap().rows, 6);
        assert!(!ep.is_auto("bolts.rows") && ep.is_auto("bolts.pitch"));
        assert_eq!(ep.template.bolts().unwrap().cols, 2, "the rest is kept");
        assert!(warned(&s, "issue.connection_bolts_outside_web"));
        // back to automatic: the beam's rows, no warning
        s.execute(
            &[set("EP", serde_json::json!({"bolts": {"rows": "auto"}}))],
            &h,
        )
        .unwrap();
        assert!(spec(&s, "EP").is_auto("bolts.rows"));
        assert_eq!(spec(&s, "EP").template.bolts().unwrap().rows, auto_rows);
        assert!(!warned(&s, "issue.connection_bolts_outside_web"));
        // a tab thinner than the web
        s.execute(
            &[set("ST", serde_json::json!({"plate_thickness": 0.00476}))],
            &h,
        )
        .unwrap();
        assert!(warned(&s, "issue.connection_plate_thinner_than_web"));
        // the template stays; an unknown connection and a member are refused
        for bad in [
            set("EP", serde_json::json!({"template": "shear_tab"})),
            set("SB1", serde_json::json!({"bolts": {"rows": 3}})),
            set("EP", serde_json::json!({"auto": ["bolts.cols"]})),
        ] {
            assert!(s.execute(&[bad], &h).is_err());
        }
        // the end it sits at is taken by the tab
        assert!(
            s.execute(&[set("EP", serde_json::json!({"at": "start"}))], &h)
                .is_err()
        );
    }

    /// The connections of the Applications and Components panel: clip angles and a seat on the
    /// beam, a gusset on a brace and a rod end on a tension rod are placed, checked in the four
    /// steel codes, counted in the bill of materials (two angles, their bolts) and refused on
    /// the wrong kind of member; a base plate with J anchors under uplift checks the pullout.
    #[test]
    fn component_connections_are_placed_and_checked() {
        let mut cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        cmds.retain(|c| !matches!(c, Command::CreateConnection { name: Some(n), .. } if n.starts_with("CN")));
        let bolts = |rows: u32, cols: u32| {
            serde_json::json!({"bolt": {"standard": "ASTM A325", "diameter": 0.019},
                "rows": rows, "cols": cols, "pitch": 0.07, "gauge": 0.07})
        };
        let conn = |members: &[&str], name: &str, spec: serde_json::Value| {
            serde_json::from_value::<Command>(serde_json::json!({
                "op": "create_connection", "members": members, "material": "A36",
                "name": name, "spec": spec
            }))
            .unwrap()
        };
        let member =
            |kind: &str, name: &str, a: [f64; 3], b: [f64; 3], section: serde_json::Value| {
                serde_json::from_value::<Command>(serde_json::json!({
                    "op": "create_member", "kind": kind, "start": a, "end": b,
                    "material": "A572-50", "section": section, "name": name
                }))
                .unwrap()
            };
        cmds.extend([
            member(
                "brace",
                "BR1",
                [0.0, 0.0, 0.0],
                [6.0, 0.0, 3.0],
                serde_json::json!({"type": "parametric", "family": "chs", "d": 0.0889, "t": 0.004}),
            ),
            member(
                "brace",
                "TR1",
                [6.0, 0.0, 0.0],
                [0.0, 0.0, 3.0],
                serde_json::json!({"type": "parametric", "family": "round_bar", "d": 0.016}),
            ),
            conn(
                &["SB1", "SC1"],
                "CA1",
                serde_json::json!({"template": "clip_angle", "at": "start", "angle_leg": 0.0762,
                    "angle_thickness": 0.0063, "angle_length": 0.17, "bolts": bolts(3, 1)}),
            ),
            conn(
                &["SB1", "SC2"],
                "SA1",
                serde_json::json!({"template": "seat_angle", "at": "end", "angle_leg": 0.1016,
                    "angle_thickness": 0.0125, "angle_length": 0.15, "bolts": bolts(1, 2)}),
            ),
            conn(
                &["BR1", "SC2"],
                "GU1",
                serde_json::json!({"template": "gusset_plate", "at": "end", "plate": "CH 9.5",
                    "b": 0.2, "l": 0.3, "bolts": bolts(3, 1),
                    "weld": {"type": "fillet", "throat": 0.005, "length": 0.3}}),
            ),
            member(
                "beam",
                "SB2",
                [6.0, 0.0, 3.0],
                [10.0, 0.0, 3.0],
                serde_json::json!({"type": "catalog", "designation": "W250x25.3"}),
            ),
            member(
                "beam",
                "SB3",
                [10.0, 0.0, 3.0],
                [13.0, 0.0, 3.0],
                serde_json::json!({"type": "catalog", "designation": "W250x25.3"}),
            ),
            member(
                "column",
                "SC3",
                [10.0, 0.0, 0.0],
                [10.0, 0.0, 3.0],
                serde_json::json!({"type": "catalog", "designation": "W200x46.1"}),
            ),
            conn(
                &["SB2", "SB3"],
                "EM1",
                serde_json::json!({"template": "bolted_splice", "at": "end",
                    "flange_plate_thickness": 0.0095, "flange_plate_length": 0.4,
                    "inner_plates": true, "flange_bolts": bolts(2, 2),
                    "web_plate_thickness": 0.0063, "web_plate_height": 0.17,
                    "web_plate_length": 0.25, "web_bolts": bolts(2, 1)}),
            ),
            conn(
                &["SB3", "SB2"],
                "EM2",
                serde_json::json!({"template": "welded_splice", "at": "start", "stagger": 0.1}),
            ),
            conn(
                &["SC3"],
                "BP3",
                serde_json::json!({"template": "base_plate", "plate": "CH 19", "b": 0.3,
                    "l": 0.35, "anchor_shape": "j_hook",
                    "anchors": {"bolt": {"standard": "F1554 Gr36", "diameter": 0.019},
                        "rows": 2, "cols": 2, "pitch": 0.25, "gauge": 0.1},
                    "stiffeners": {"thickness": 0.0095, "height": 0.15, "width": 0.07,
                        "layout": "web",
                        "weld": {"type": "fillet", "throat": 0.005, "length": 0.15}}}),
            ),
            conn(
                &["TR1", "SC1"],
                "RE1",
                serde_json::json!({"template": "rod_end", "at": "end", "plate": "CH 9.5",
                    "b": 0.08, "l": 0.12, "turnbuckle": true, "bolts": bolts(1, 1),
                    "weld": {"type": "fillet", "throat": 0.005, "length": 0.12}}),
            ),
        ]);
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "t");
        s.execute(&cmds, &h).unwrap();
        for code in ["nbr8800", "aisc360"] {
            let checks = s.check(code).unwrap_or_default();
            let of = |name: &str| {
                let id = s.model().resolve(name).unwrap();
                checks
                    .iter()
                    .filter(|c| c.element == id)
                    .map(|c| c.check.as_str())
                    .collect::<Vec<_>>()
            };
            if code != "nbr8800" {
                // another region's code is refused for the Brazilian project
                assert!(checks.is_empty());
                continue;
            }
            let ca = of("CA1");
            for k in [
                "check.bolt_shear",
                "check.bolt_bearing_web",
                "check.support_bolt_shear",
                "check.plate_shear_rupture",
            ] {
                assert!(ca.contains(&k), "{k} in {ca:?}");
            }
            assert!(of("SA1").contains(&"check.seat_bending"));
            assert!(of("GU1").contains(&"check.gusset_whitmore"));
            let re = of("RE1");
            assert!(re.contains(&"check.rod_tension"), "{re:?}");
            let em = of("EM1");
            for k in [
                "check.splice_flange_bolts",
                "check.splice_plate_rupture",
                "check.splice_web_bolts",
            ] {
                assert!(em.contains(&k), "{k} in {em:?}");
            }
            assert!(of("EM2").contains(&"check.splice_flange_weld"));
            let bp = of("BP3");
            assert!(bp.contains(&"check.stiffener_weld"), "{bp:?}");
        }
        let bom = crate::bom::material_list(s.model());
        assert_eq!(
            bom.plates.iter().filter(|p| p.connection == "CA1").count(),
            2
        );
        // outer, inner and web plates; both stiffeners welded to the base plate
        assert_eq!(
            bom.plates.iter().filter(|p| p.connection == "EM1").count(),
            8
        );
        assert_eq!(
            bom.plates.iter().filter(|p| p.connection == "BP3").count(),
            3
        );
        assert!(bom.plates.iter().all(|p| p.connection != "EM2"));
        // a clip angle on a column, a rod end on a beam and a seat on a brace are refused
        let wrong = [
            conn(
                &["SC1"],
                "X1",
                serde_json::json!({"template": "clip_angle", "angle_leg": 0.0762,
                    "angle_thickness": 0.0063, "angle_length": 0.17, "bolts": bolts(3, 1)}),
            ),
            conn(
                &["SB1"],
                "X2",
                serde_json::json!({"template": "rod_end", "plate_thickness": 0.0095, "b": 0.08,
                    "l": 0.12, "bolts": bolts(1, 1),
                    "weld": {"type": "fillet", "throat": 0.005, "length": 0.12}}),
            ),
        ];
        for c in wrong {
            assert!(s.execute(&[c], &h).is_err());
        }
    }

    /// Components build ordinary parts tagged with their component: X bracing and tension rods
    /// (with their gussets and rod ends), a stair and a guardrail (left out of the analysis), and
    /// cladding over two beams (a panel listed by area and mass, its weight on the beams).
    /// The frame still analyses; deleting a component removes its parts, connections and
    /// loads, and delete + create in one batch edits it under the same mark.
    /// A sloped roof over two purlins (RFC 0015): its loads reach them whole at analysis, a
    /// projected live load per plan area and the roofing per sloped area; a roof refuses a
    /// hydrostatic load and an outline that is not plane.
    #[test]
    fn roof_loads_reach_the_purlins() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "t");
        let purlin = |name: &str, y: f64, z: f64| {
            serde_json::from_value::<Command>(serde_json::json!({"op": "create_member",
                "kind": "beam", "start": [0, y, z], "end": [6, y, z], "material": "A572-50",
                "section": {"type": "catalog", "designation": "W150x13"}, "name": name}))
            .unwrap()
        };
        let cmd = |v: serde_json::Value| serde_json::from_value::<Command>(v).unwrap();
        // rises 1.5 m over 4 m in plan: sloped width 4.272 m
        s.execute(
            &[
                purlin("T1", 0.0, 3.0),
                purlin("T2", 4.0, 4.5),
                cmd(serde_json::json!({"op": "create_roof", "name": "TE1",
                    "outline": [[0, 0, 3], [6, 0, 3], [6, 4, 4.5], [0, 4, 4.5]],
                    "span": {"one_way": [0, 1]}})),
                cmd(
                    serde_json::json!({"op": "add_panel_load", "element": "TE1", "case": "Q",
                    "direction": "gravity", "projected": true, "q": 250}),
                ),
                cmd(
                    serde_json::json!({"op": "add_panel_load", "element": "TE1", "case": "G",
                    "direction": "gravity", "q": 100}),
                ),
            ],
            &h,
        )
        .unwrap();
        let m = s.model();
        let am = analysis_engine::derive(m, &DomainResolver, &Tolerance::default());
        let loads = analysis_engine::collect_loads(m, &am, false);
        assert!(loads.warnings.is_empty(), "{:?}", loads.warnings);
        let total = |case: &str| -> f64 {
            loads
                .member
                .iter()
                .filter(|a| a.case == case && a.direction == core_bim::LoadDirection::Z)
                .map(|a| match a.kind {
                    analysis_engine::ActionKind::Distributed { a, b, q1, q2 } => {
                        (q1 + q2) / 2.0 * (b - a)
                    }
                    _ => 0.0,
                })
                .sum()
        };
        assert!((total("Q") + 250.0 * 24.0).abs() < 1e-6, "{}", total("Q"));
        let sloped = 6.0 * 4.0f64.hypot(1.5);
        assert!((total("G") + 100.0 * sloped).abs() < 1e-6, "{}", total("G"));
        // refused: hydrostatic on a roof, projected on a normal load, a twisted outline
        for (v, needle) in [
            (
                serde_json::json!({"op": "add_panel_load", "element": "TE1", "case": "Q",
                    "kind": "hydrostatic", "gamma": 10000, "z0": 4}),
                "a roof takes",
            ),
            (
                serde_json::json!({"op": "add_panel_load", "element": "TE1", "case": "Q",
                    "projected": true, "q": 100}),
                "projected applies",
            ),
            (
                serde_json::json!({"op": "create_roof",
                    "outline": [[0, 0, 3], [6, 0, 3], [6, 4, 4.5], [0, 4, 3.2]]}),
                "plane polygon",
            ),
        ] {
            let err = s.execute(&[cmd(v)], &h).unwrap_err().to_string();
            assert!(err.contains(needle), "{err}");
        }
    }

    /// Wind on a two-pitch roof (RFC 0015 phase 2, NBR 6123:2023 Table 7): across the ridge the
    /// windward pitch takes EF and the leeward GH; along it each pitch takes EG over
    /// max(b/3, a/4) from the windward end, FH to the middle and IJ beyond (−0.2 at a/b = 2); the net
    /// pressure is (Ce − Ci)·q with the worse Ci, and a second run replaces the first.
    #[test]
    fn roof_wind_follows_the_zones() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "t");
        let cmd = |v: serde_json::Value| serde_json::from_value::<Command>(v).unwrap();
        s.execute(
            &[
                cmd(
                    serde_json::json!({"op": "set_building", "settings": {"actions":
                    {"wind": {"speed": 35, "terrain": 3, "class": "B"}}}}),
                ),
                cmd(serde_json::json!({"op": "create_member", "kind": "column",
                    "start": [0, 0, 0], "end": [0, 0, 6], "material": "A572-50",
                    "section": {"type": "catalog", "designation": "W150x13"}, "name": "C1"})),
                cmd(serde_json::json!({"op": "create_load_case", "id": "W1",
                    "nature": "variable"})),
                cmd(serde_json::json!({"op": "create_load_case", "id": "W2",
                    "nature": "variable"})),
                cmd(serde_json::json!({"op": "create_roof", "name": "TA",
                    "outline": [[0, 0, 6], [20, 0, 6], [20, 5, 7.5], [0, 5, 7.5]]})),
                cmd(serde_json::json!({"op": "create_roof", "name": "TB",
                    "outline": [[0, 5, 7.5], [20, 5, 7.5], [20, 10, 6], [0, 10, 6]]})),
            ],
            &h,
        )
        .unwrap();
        let wind_cmd = cmd(serde_json::json!({"op": "generate_roof_wind",
            "cases": {"W1": 90, "W2": 0}}));
        s.execute(std::slice::from_ref(&wind_cmd), &h).unwrap();
        let m = s.model();
        let id = |n: &str| m.resolve(n).unwrap();
        let cases: std::collections::BTreeMap<String, f64> =
            [("W1".to_string(), 90.0), ("W2".to_string(), 0.0)].into();
        let w = crate::wind::roof_wind(m, &cases, &[0.2, -0.3], &[]).unwrap();
        let table = crate::wind::WindTable::of(m).unwrap();
        assert!((w.h_over_b - 0.6).abs() < 1e-9 && (w.z - 7.5).abs() < 1e-9);
        let s2 = table.s2(3, core_bim::WindClass::B, 7.5);
        assert!((w.q - 0.613 * (35.0 * s2).powi(2)).abs() < 1e-6, "{}", w.q);
        let ce = table.roof_coefficients(1.5f64.atan2(5.0).to_degrees(), 0.6);
        let zone = |roof: &str, case: &str| -> Vec<&'static str> {
            w.faces
                .iter()
                .filter(|f| f.roof == id(roof) && f.case == case)
                .map(|f| f.zone)
                .collect()
        };
        assert_eq!(zone("TA", "W1"), ["EF"]);
        assert_eq!(zone("TB", "W1"), ["GH"]);
        assert_eq!(zone("TA", "W2"), ["EG", "FH", "IJ"]);
        let ij = w.faces.iter().find(|f| f.zone == "IJ").unwrap();
        assert!((ij.cpe + 0.2).abs() < 1e-12, "a/b = 2: {}", ij.cpe);
        let ef = w.faces.iter().find(|f| f.zone == "EF").unwrap();
        assert!((ef.cpe - ce[0]).abs() < 1e-12 && ef.cpi == 0.2);
        assert!((ef.q - (ce[0] - 0.2) * w.q).abs() < 1e-9);
        // in the model: 2 loads in W1, 6 in W2 (0–5, 5–10 and 10–20 m along X), normal
        let loads: Vec<_> = m.panel_loads.values().collect();
        assert_eq!(loads.len(), 8);
        let edge = loads
            .iter()
            .find(|l| {
                l.case == "W2"
                    && l.element == id("TA")
                    && l.points.iter().all(|p| p[0] <= 5.0 + 1e-9)
            })
            .unwrap();
        assert!((edge.q - (ce[2] - 0.2) * w.q).abs() < 1e-9);
        assert!(
            loads
                .iter()
                .all(|l| l.direction == core_bim::PanelLoadDirection::Normal)
        );
        // again: replaced, not added
        s.execute(&[wind_cmd], &h).unwrap();
        assert_eq!(s.model().panel_loads.len(), 8);
    }

    #[test]
    fn components_build_tagged_parts() {
        use crate::components::{self, ComponentSpec};
        let mut cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        cmds.push(
            serde_json::from_value(serde_json::json!({"op": "create_member", "kind": "beam",
                "start": [0, 3, 3], "end": [6, 3, 3], "material": "A572-50",
                "section": {"type": "catalog", "designation": "W250x25.3"}, "name": "SB9"}))
            .unwrap(),
        );
        for (n, x) in [("SC8", 0.0), ("SC9", 6.0)] {
            cmds.push(
                serde_json::from_value(serde_json::json!({"op": "create_member", "kind": "column",
                    "start": [x, 3.0, 0.0], "end": [x, 3.0, 3.0], "material": "A572-50",
                    "section": {"type": "catalog", "designation": "W200x46.1"}, "name": n}))
                .unwrap(),
            );
        }
        let create = |spec: serde_json::Value| {
            serde_json::from_value::<Command>(serde_json::json!({"op": "create_component",
                "spec": spec}))
            .unwrap()
        };
        cmds.extend([
            create(serde_json::json!({"component": "x_bracing", "columns": ["SC1", "SC2"]})),
            create(
                serde_json::json!({"component": "tension_rods", "columns": ["SC1", "SC2"],
                "bottom": 0.2}),
            ),
            create(
                serde_json::json!({"component": "stair", "start": [1, -2, 0],
                "end": [5, -2, 3]}),
            ),
            create(
                serde_json::json!({"component": "guardrail", "start": [0, 0, 3],
                "end": [6, 0, 3], "toe_board": true}),
            ),
            create(
                serde_json::json!({"component": "cladding", "supports": ["SB1", "SB9"],
                "panel": "ISOTELHA PIR 30"}),
            ),
        ]);
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "t");
        s.execute(&cmds, &h).unwrap();
        let m = s.model();
        // 2 braces + 4 gussets; 2 rods + 4 rod ends
        assert_eq!(components::parts(m, "CV1").len(), 6);
        assert_eq!(components::parts(m, "TR1").len(), 6);
        let esc = crate::components::parts(m, "ESC1");
        // 17 risers of 176 mm: 2 stringers + 16 treads
        assert_eq!(esc.len(), 18, "{esc:?}");
        let gc = components::parts(m, "GC1");
        // 5 posts (1.5 m apart), top and mid rails, toe board
        assert_eq!(gc.len(), 8);
        assert!(
            gc.iter()
                .chain(&esc)
                .any(|id| m.elements[id].ext.contains_key(components::NON_STRUCTURAL))
        );
        // the panel's weight on both beams: 10.2 kg/m² over half the 3 m bay each
        let sb9 = m.resolve("SB9").unwrap();
        let q = m
            .member_loads
            .values()
            .find(|l| l.element == sb9)
            .map(|l| l.q)
            .unwrap();
        assert!((q - 10.2 * 9.80665 * 1.5).abs() < 1e-6, "{q}");
        let bom = crate::bom::material_list(m);
        assert_eq!(bom.cladding.len(), 1);
        assert!((bom.cladding[0].area - 18.0).abs() < 1e-6);
        assert!(bom.plates.iter().all(|p| p.connection != "PN1-P"));
        let r = s.analyze();
        assert!(!r.members.is_empty(), "{:?}", r.warnings);
        // stringers and rails are not analysed
        let stringer = s.model().resolve("ESC1-B1").unwrap();
        assert!(s.analyze().members.iter().all(|r| r.element != stringer));
        // edit: delete and create again under the same mark, then delete
        let loads = s.model().member_loads.len();
        let spec: ComponentSpec =
            serde_json::from_value(serde_json::json!({"component": "cladding",
            "supports": ["SB1", "SB9"], "panel": "TP40 0.50"}))
            .unwrap();
        s.execute(
            &[
                Command::DeleteComponent {
                    component: "PN1".into(),
                },
                Command::CreateComponent {
                    spec,
                    name: Some("PN1".into()),
                },
            ],
            &h,
        )
        .unwrap();
        assert_eq!(s.model().member_loads.len(), loads);
        assert_eq!(
            crate::bom::material_list(s.model()).cladding[0].panel,
            "TP40 0.50"
        );
        for c in ["CV1", "TR1", "ESC1", "GC1", "PN1"] {
            s.execute(
                &[Command::DeleteComponent {
                    component: c.into(),
                }],
                &h,
            )
            .unwrap();
            assert!(components::parts(s.model(), c).is_empty());
        }
        assert_eq!(s.model().member_loads.len(), loads - 2);
        // a stair too steep for its run is refused
        let steep = create(serde_json::json!({"component": "stair", "start": [0, 0, 0],
            "end": [0.5, 0, 3]}));
        assert!(s.execute(&[steep], &h).is_err());
    }

    /// A concrete frame around a stairwell: columns at the corners of `x` by `y`, beams at
    /// every elevation of `zs` along the four sides.
    fn concrete_bay(x: f64, y: f64, zs: &[f64]) -> Vec<Command> {
        let mut cmds: Vec<Command> = vec![];
        let top = *zs.last().unwrap();
        for (i, (cx, cy)) in [(0.0, 0.0), (x, 0.0), (0.0, y), (x, y)]
            .into_iter()
            .enumerate()
        {
            cmds.push(
                serde_json::from_value(serde_json::json!({"op": "create_member",
                    "kind": "column", "start": [cx, cy, 0.0], "end": [cx, cy, top],
                    "material": "C30", "section": {"type": "rectangular", "b": 0.2, "h": 0.4},
                    "name": format!("P{}", i + 1)}))
                .unwrap(),
            );
        }
        for (k, z) in zs.iter().enumerate() {
            for (j, (a, b)) in [
                ([0.0, 0.0], [x, 0.0]),
                ([0.0, y], [x, y]),
                ([0.0, 0.0], [0.0, y]),
                ([x, 0.0], [x, y]),
            ]
            .into_iter()
            .enumerate()
            {
                cmds.push(
                    serde_json::from_value(serde_json::json!({"op": "create_member",
                        "kind": "beam", "start": [a[0], a[1], z], "end": [b[0], b[1], z],
                        "material": "C30",
                        "section": {"type": "rectangular", "b": 0.15, "h": 0.4},
                        "name": format!("V{k}{j}")}))
                    .unwrap(),
                );
            }
        }
        cmds
    }

    /// RFC 0012: a U-shaped concrete stair with its landing beam between two columns, and a
    /// water tank on the stairwell: both are analysed with the frame, and deleting them takes
    /// away every part and load (the water's level stays).
    #[test]
    fn concrete_stairs_and_water_tanks() {
        let create = |spec: serde_json::Value| {
            serde_json::from_value::<Command>(serde_json::json!({"op": "create_component",
                "spec": spec}))
            .unwrap()
        };
        let h = ExecContext::local_human(Origin::Cli, "t");
        let mut s = Session::new_in("t", "pt-BR", "br-abnt");
        let mut cmds = vec![Command::CreateLevel {
            name: "Roof".into(),
            elevation: 3.0,
        }];
        cmds.extend(concrete_bay(3.6, 2.6, &[0.0, 3.0]));
        // the columns go up to the tank's lid
        s.execute(&cmds, &h).unwrap();
        for i in 1..=4 {
            let c = s.model().resolve(&format!("P{i}")).unwrap();
            let a = s.model().elements[&c].axis().unwrap();
            let (x, y) = (a.start.x, a.start.y);
            s.execute(
                &[Command::SetAxis {
                    element: format!("P{i}"),
                    start: [x, y, 0.0],
                    end: [x, y, 5.0],
                }],
                &h,
            )
            .unwrap();
        }
        let loads = s.model().member_loads.len();
        s.execute(
            &[
                create(
                    serde_json::json!({"component": "concrete_stair", "layout": "u_turn",
                    "start": [0, 0.65, 0], "end": [3.6, 0.65, 3], "landing_beam": ["P2", "P4"]}),
                ),
                create(
                    serde_json::json!({"component": "water_tank", "start": [0, 0, 3],
                    "end": [3.6, 2.6, 5]}),
                ),
            ],
            &h,
        )
        .unwrap();
        let m = s.model();
        let esc = crate::components::parts(m, "ESC1");
        // two flights, two half landings and the landing beam
        assert_eq!(esc.len(), 5, "{esc:?}");
        let flight = &m.elements[&m.resolve("ESC1-L1").unwrap()];
        let ax = flight.axis().unwrap();
        // 18 risers of 167 mm, 8 goings of 300 mm per flight: the landing at 1.5 m
        assert!((ax.end.z - 1.5).abs() < 1e-9 && (ax.end.x - 2.4).abs() < 1e-9);
        assert_eq!(
            flight.section(),
            Some(&SectionRef::Rectangular { b: 1.2, h: 0.12 })
        );
        assert!(concrete_domain::slab::is_strip(flight));
        let vp = &m.elements[&m.resolve("ESC1-VP").unwrap()];
        assert!((vp.axis().unwrap().start.z - 1.5).abs() < 1e-9);
        // the steps (25 kN/m³ · r/2) and finishes in G, per horizontal metre, on 1.2 m
        let g = m
            .member_loads
            .values()
            .find(|l| l.element == flight.id && l.case == "G")
            .unwrap();
        assert!(g.projected);
        assert!((g.q - (25e3 * (3.0 / 18.0) / 2.0 + 1000.0) * 1.2).abs() < 1e-6);
        // the tank: bottom, four walls, lid; the water a reservoir action
        let res = crate::components::parts(m, "RES1");
        assert_eq!(res.len(), 6);
        assert_eq!(
            m.load_cases["A"].category,
            Some(core_bim::LoadCategory::SiloReservoir)
        );
        assert!(m.levels.values().any(|l| l.name == "RES1 top"));
        let water: Vec<_> = m.panel_loads.values().filter(|l| l.case == "A").collect();
        assert_eq!(water.len(), 5);
        assert!(water.iter().all(|l| l.z0 == Some(4.7)));

        let (l1, vp) = (
            s.model().resolve("ESC1-L1").unwrap(),
            s.model().resolve("ESC1-VP").unwrap(),
        );
        let r = s.analyze();
        assert!(
            !r.warnings
                .iter()
                .any(|w| w.contains("singular") || w.contains("mechanism")),
            "{:?}",
            r.warnings
        );
        let m_flight = r
            .members
            .iter()
            .filter(|x| x.element == l1)
            .map(|x| x.m_pos)
            .fold(0.0, f64::max);
        assert!(m_flight > 1e3, "the flight bends: {m_flight}");
        assert!(r.members.iter().any(|x| x.element == vp && x.v_max > 1e3));

        for c in ["ESC1", "RES1"] {
            s.execute(
                &[Command::DeleteComponent {
                    component: c.into(),
                }],
                &h,
            )
            .unwrap();
            assert!(crate::components::parts(s.model(), c).is_empty());
        }
        assert_eq!(s.model().member_loads.len(), loads);
        assert!(s.model().panel_loads.is_empty());
    }

    /// A straight concrete stair bears on the beams at both floors; one with nothing under its
    /// foot, or too steep for its run, is refused with the reason.
    #[test]
    fn a_concrete_stair_needs_its_supports_and_a_comfortable_step() {
        let create = |spec: serde_json::Value| {
            serde_json::from_value::<Command>(serde_json::json!({"op": "create_component",
                "spec": spec}))
            .unwrap()
        };
        let h = ExecContext::local_human(Origin::Cli, "t");
        let mut s = Session::new_in("t", "pt-BR", "br-abnt");
        s.execute(&concrete_bay(4.5, 2.0, &[0.0, 3.0]), &h).unwrap();
        s.execute(
            &[create(serde_json::json!({"component": "concrete_stair",
                "start": [0, 1, 0], "end": [4.5, 1, 3], "width": 1.0}))],
            &h,
        )
        .unwrap();
        let id = s.model().resolve("ESC1-L1").unwrap();
        let r = s.analyze();
        assert!(
            r.members.iter().any(|x| x.element == id && x.m_pos > 1e3),
            "{:?}",
            r.warnings
        );
        // 17 risers of 176 mm over 16 goings of 281 mm
        let floating = s.execute(
            &[create(serde_json::json!({"component": "concrete_stair",
                "start": [1, 1, 0], "end": [5.5, 1, 3]}))],
            &h,
        );
        assert!(
            floating
                .unwrap_err()
                .to_string()
                .contains("nothing carries")
        );
        let steep = s.execute(
            &[create(serde_json::json!({"component": "concrete_stair",
                "start": [0, 1, 0], "end": [2.5, 1, 3]}))],
            &h,
        );
        assert!(steep.unwrap_err().to_string().contains("2r + g"));
    }

    /// The example's bolts and anchor rods are in the Brazilian catalog; another region's bolt
    /// or a non-commercial diameter gets a warning (the latter naming the nearest size).
    #[test]
    fn bolts_come_from_the_workspace_catalog() {
        let run = |text: &str| {
            let cmds: Vec<Command> = serde_json::from_str(text).unwrap();
            let mut s = Session::new("t", "en-US");
            s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
                .unwrap();
            s.validate()
                .into_iter()
                .filter(|i| i.code.contains("bolt"))
                .collect::<Vec<_>>()
        };
        let example = include_str!("../../../examples/mixed-frame.json");
        assert!(run(example).is_empty(), "{:?}", run(example));
        // the example's bolts are A325M (metric sizes): 18.5 mm is none of them
        let odd = run(&example.replacen("\"diameter\": 0.020", "\"diameter\": 0.0185", 1));
        assert_eq!(odd.len(), 1);
        assert_eq!(odd[0].code, "issue.nonstandard_bolt");
        assert_eq!(odd[0].args["suggested"], "M20");
        // an inch A325 at a metric diameter is not a catalog size either
        let inch = run(&example.replacen("ASTM A325M", "ASTM A325", 1));
        assert_eq!(inch.len(), 1);
        assert_eq!(inch[0].args["suggested"], "3/4\"");
        // a European class is a known bolt, but not one of the Brazilian catalog
        let foreign = run(&example.replacen("ASTM A325M", "ISO 4014 10.9", 1));
        assert_eq!(foreign.len(), 1);
        assert_eq!(foreign[0].code, "issue.bolt_not_in_catalog");
    }
    /// RFC 0006: a wall on a strip footing and a column on a pile cap are built, drawn where
    /// they are and checked in the four concrete codes; the pile loads match a hand count.
    #[test]
    fn concrete_foundations_and_walls() {
        for (ws, code) in [
            ("br-abnt", "nbr6118:2023"),
            ("us", "aci318:2019"),
            ("eu", "en1992-1-1:2004"),
            ("in", "is456:2000"),
        ] {
            foundations_in(ws, code);
        }
    }

    fn foundations_in(ws: &str, code: &str) {
        let cmds = |v: serde_json::Value| -> Vec<Command> { serde_json::from_value(v).unwrap() };
        let ctx = ExecContext::local_human(Origin::Script, "test");
        let mut s = Session::new_in("t", "en-US", ws);
        // a class of each environment's materials, 30 MPa where it has one
        let c = match ws {
            "us" => "C28",
            "eu" => "C30/37",
            "in" => "M30",
            _ => "C30",
        };
        s.set_self_weight(false);
        s.execute(
            &cmds(serde_json::json!([
                {"op": "create_level", "name": "L0", "elevation": 0.0},
                {"op": "create_member", "kind": "column", "start": [0, 0, 0], "end": [0, 0, 3],
                 "material": c, "section": {"type": "rectangular", "b": 0.3, "h": 0.3},
                 "name": "P1", "level": "L0"},
                {"op": "create_pile_cap", "column": "P1", "b": 1.6, "l": 0.6, "h": 0.7,
                 "material": c, "piles": [[-0.5, 0], [0.5, 0]], "pile_diameter": 0.4,
                 "pile_length": 12, "pile_capacity": 600000, "name": "B1"},
                {"op": "create_wall", "start": [3, 0], "end": [7, 0], "base": 0, "top": 3,
                 "thickness": 0.2, "material": c, "name": "PAR1", "level": "L0"},
                {"op": "create_strip_footing", "start": [2.5, 0], "end": [7.5, 0], "z": 0,
                 "b": 0.8, "h": 0.4, "material": c, "soil_pressure": 200000, "name": "SC1"},
                {"op": "add_nodal_load", "position": [0, 0, 3], "case": "G",
                 "force": [0, 0, -400000]},
                {"op": "add_nodal_load", "position": [5, 0, 3], "case": "G",
                 "force": [0, 0, -200000]}
            ])),
            &ctx,
        )
        .unwrap();
        let m = s.model().clone();
        let by_name = |n: &str| {
            m.elements
                .values()
                .find(|e| e.name.as_deref() == Some(n))
                .unwrap()
        };
        // the piles are named after the cap and hang below it
        let p1 = by_name("B1-1");
        assert!(
            matches!(p1.kind, ElementKind::Pile { position, .. } if (position.z + 0.7).abs() < 1e-9)
        );
        // the wall lies along its base line: 4 m along X, 0.2 m across
        let wall = crate::model_solids::element_solids(&m, by_name("PAR1"));
        let (lo, hi) = wall[0].bounds().unwrap();
        assert!(
            (lo.x - 3.0).abs() < 1e-6 && (hi.x - 7.0).abs() < 1e-6,
            "{lo} {hi}"
        );
        assert!((hi.y - lo.y - 0.2).abs() < 1e-6, "{lo} {hi}");
        // bad input is refused
        for bad in [
            serde_json::json!({"op": "create_wall", "start": [0, 0], "end": [0.1, 0], "base": 0,
                "top": 3, "thickness": 0.2, "material": c}),
            serde_json::json!({"op": "create_pile_cap", "column": "P1", "b": 1, "l": 1, "h": 0.5,
                "material": c, "piles": [[0, 0]], "pile_diameter": 0.3, "pile_length": 5,
                "pile_capacity": 1}),
            serde_json::json!({"op": "create_member", "kind": "wall", "start": [9, 0, 0],
                "end": [9, 0, 3], "material": "A36", "section": {"type": "rectangular", "b": 0.2, "h": 2}}),
        ] {
            assert!(
                s.execute(&cmds(serde_json::json!([bad.clone()])), &ctx)
                    .is_err(),
                "{bad}"
            );
        }
        {
            let checks = s.check(code).unwrap();
            let of = |name: &str| -> Vec<&CheckResult> {
                let id = by_name(name).id;
                checks.iter().filter(|c| c.element == id).collect()
            };
            for (name, kinds) in [
                ("SC1", &["check.soil_bearing", "check.strip_flexure"][..]),
                (
                    "B1",
                    &["check.strut_angle", "check.node_column", "check.node_pile"][..],
                ),
                ("B1-1", &["check.pile_load", "check.pile_axial"][..]),
            ] {
                let got: Vec<&str> = of(name).iter().map(|c| c.check.as_str()).collect();
                for k in kinds {
                    assert!(got.contains(k), "{code} {name}: {k} missing in {got:?}");
                }
            }
            assert!(!of("PAR1").is_empty(), "{code}: no wall checks");
            // (400 kN + 25 kN/m³·1.6·0.6·0.7) / 2 on each pile (centred load, no moment)
            let pile = of("B1-2")
                .into_iter()
                .find(|c| c.check == "check.pile_load")
                .unwrap();
            assert!(
                (pile.demand - 208_400.0).abs() < 50.0,
                "{code}: {}",
                pile.demand
            );
            // 200 kN + 25 kN/m³·0.8·0.4·5 over 0.8·5 m²
            let soil = of("SC1")
                .into_iter()
                .find(|c| c.check == "check.soil_bearing")
                .unwrap();
            assert!(
                (soil.demand - 60_000.0).abs() < 50.0,
                "{code}: {}",
                soil.demand
            );
        }
        if ws == "br-abnt" {
            // NBR 6118 asks 19 cm: a 20 cm wall passes
            assert!(code_has_wall_thickness(
                &s.check(code).unwrap(),
                by_name("PAR1").id
            ));
        }
    }

    fn code_has_wall_thickness(checks: &[CheckResult], wall: Id) -> bool {
        checks
            .iter()
            .any(|c| c.element == wall && c.check == "check.wall_thickness" && c.utilization <= 1.0)
    }

    /// RFC 0004: base conditions are validated, listed in the summary, ignored (with a warning)
    /// by the simple-span solver, and a footing that lifts off gets a note.
    #[test]
    fn base_supports_are_validated_listed_and_noted() {
        let cmds = |v: serde_json::Value| -> Vec<Command> { serde_json::from_value(v).unwrap() };
        let ctx = ExecContext::local_human(Origin::Script, "test");
        let mut s = Session::new_in("t", "en-US", "br-abnt");
        s.set_self_weight(false);
        s.execute(
            &cmds(serde_json::json!([
                {"op": "create_level", "name": "L0", "elevation": 0.0},
                {"op": "create_level", "name": "L1", "elevation": 3.0},
                {"op": "create_member", "kind": "column", "start": [0, 0, 0], "end": [0, 0, 3],
                 "material": "C30", "section": {"type": "rectangular", "b": 0.3, "h": 0.3},
                 "name": "P1", "level": "L0"},
                {"op": "create_footing", "column": "P1", "b": 1.0, "l": 1.0, "h": 0.4,
                 "material": "C30", "soil_pressure": 300000, "name": "S1"},
                {"op": "add_nodal_load", "position": [0, 0, 3], "case": "G",
                 "force": [5000, 0, -50000]}
            ])),
            &ctx,
        )
        .unwrap();
        let set = |s: &mut Session, el: &str, key: &str, v: serde_json::Value| {
            s.execute(
                &cmds(serde_json::json!([{"op": "set_extension", "element": el, "key": key, "value": v}])),
                &ctx,
            )
        };
        for bad in [
            serde_json::json!({"condition": "springs"}),
            serde_json::json!({"condition": "springs", "k": [1, 2, 3]}),
            serde_json::json!({"condition": "springs", "k": [null, null, -1, null, null, null]}),
            serde_json::json!({"condition": "fixed", "k": [null, null, null, null, null, null]}),
            serde_json::json!({"condition": "hinged"}),
        ] {
            let e = set(&mut s, "P1", "analysis.support", bad.clone()).unwrap_err();
            assert!(e.to_string().contains("analysis.support"), "{bad}: {e}");
        }
        let e = set(
            &mut s,
            "S1",
            "concrete.footing",
            serde_json::json!({"soil_pressure": 3e5, "subgrade_modulus": 0}),
        )
        .unwrap_err();
        assert!(e.to_string().contains("subgrade modulus"), "{e}");

        // the footing's subgrade modulus gives springs: Kz = ks·B·L, Krx = Kry = ks·B⁴/12
        set(
            &mut s,
            "S1",
            "concrete.footing",
            serde_json::json!({"soil_pressure": 3e5, "subgrade_modulus": 2e7}),
        )
        .unwrap();
        let b = s.summary().base_supports;
        assert_eq!(b.len(), 1, "{b:?}");
        assert!(
            b.values()
                .next()
                .unwrap()
                .starts_with("springs rigid/rigid/2.0000e7/1.6667e6/1.6667e6/rigid"),
            "{b:?}"
        );
        // e = (M + V·h)/(N + G) = (15 + 5·0.4)/(50 + 10) = 0.28 m > B/6: the soil check notes
        // the lift-off
        let checks = s.check("nbr6118").unwrap();
        let soil = checks
            .iter()
            .find(|c| c.check == "check.soil_bearing")
            .unwrap();
        assert!(
            soil.notes.iter().any(|n| n == "note.springs_lift_off"),
            "{:?}",
            soil.notes
        );

        // the column's own condition takes precedence over the footing
        set(
            &mut s,
            "P1",
            "analysis.support",
            serde_json::json!({"condition": "pinned"}),
        )
        .unwrap();
        assert_eq!(s.summary().base_supports.values().next().unwrap(), "pinned");

        s.set_solver(SolverKind::SimpleSpan);
        assert!(
            s.analyze()
                .warnings
                .iter()
                .any(|w| w.contains("column base conditions"))
        );
    }

    /// The column of issues #71 to #73 on a 0.60 × 0.60 × 1.00 m footing (G = 9.00 kN) with
    /// `more` commands, checked to NBR 6118: the results of the footing F1.
    fn footing_of_a_light_column(more: serde_json::Value) -> Vec<CheckResult> {
        let mut cmds = serde_json::json!([
            {"op": "create_level", "name": "L0", "elevation": 0},
            {"op": "create_level", "name": "L3", "elevation": 3},
            {"op": "create_member", "kind": "column", "start": [0, 0, 0], "end": [0, 0, 3],
             "material": "A36", "section": {"type": "parametric", "family": "round_bar", "d": 0.1},
             "name": "P1", "level": "L0"},
            {"op": "create_footing", "column": "P1", "b": 0.6, "l": 0.6, "h": 1.0,
             "material": "C20", "soil_pressure": 200000.0, "name": "F1"},
            {"op": "create_load_case", "id": "W1", "nature": "wind", "description": "Wind"}
        ]);
        cmds.as_array_mut()
            .unwrap()
            .extend(more.as_array().unwrap().iter().cloned());
        let mut s = Session::new_in("t", "en-US", "br-abnt");
        let cmds: Vec<Command> = serde_json::from_value(cmds).unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Script, "test"))
            .unwrap();
        s.explain("F1", Some("nbr6118")).unwrap()
    }

    fn step(c: &CheckResult, symbol: &str) -> f64 {
        c.steps.iter().find(|s| s.symbol == symbol).unwrap().value
    }

    /// Issue #73, by hand: N = 1.81 kN, G = 9.00 kN, V = 0.40 kN and M = 1.20 kN·m at the column
    /// base; e = (1.20 + 0.40·1.00)/10.81 = 0.148 m and σ = 10.81/(0.60·(0.60 − 2e)) = 59 kPa.
    /// With 1.60 kN of wind, e = 0.59 m > B/2 = 0.30 m: the footing overturns, and the limit
    /// with the safety factor of 1.5 is B/(2·1.5) = 0.20 m.
    #[test]
    fn footing_eccentricity_is_taken_at_its_underside() {
        let wind = |h: f64| {
            footing_of_a_light_column(serde_json::json!([
                {"op": "add_nodal_load", "position": [0, 0, 3], "case": "W1", "force": [h, 0, 0]}
            ]))
        };
        let checks = wind(400.0);
        let soil = checks
            .iter()
            .find(|c| c.check == "check.soil_bearing")
            .unwrap();
        let n = 7850.0 * 9.80665 * std::f64::consts::PI * 0.05f64.powi(2) * 3.0;
        assert!((step(soil, "N") - n).abs() < 0.01 * n, "{soil:?}");
        let e = 1600.0 / (step(soil, "N") + 9000.0);
        assert!((step(soil, "ex") - e).abs() < 1e-6, "{soil:?}");
        assert!((soil.demand - 59e3).abs() < 1e3, "{}", soil.demand);
        assert!(checks.iter().all(|c| c.utilization <= 1.0), "{checks:?}");

        let checks = wind(1600.0);
        let over = checks
            .iter()
            .find(|c| c.check == "check.footing_overturning")
            .unwrap();
        assert!(
            (over.demand - 6400.0 / (n + 9000.0)).abs() < 1e-3,
            "{over:?}"
        );
        assert!((over.capacity - 0.2).abs() < 1e-9, "{over:?}");
        // the pressures left are those of combinations in equilibrium, not of a sliver of base
        assert!(checks.iter().all(|c| c.demand < 1e9), "{checks:?}");
    }

    /// Issue #72: 30 kN of upward wind against 1.81 kN of column and 9.00 kN of footing. The
    /// pull is 30 − 1.81 = 28.19 kN in ELS-RARA2, held by 9.00/1.5 = 6.00 kN (4.70), and
    /// 42 − 1.81 = 40.19 kN in the ultimate twin 1.00G + 1.40W, held by 9.00 kN (4.47).
    #[test]
    fn a_footing_in_uplift_fails() {
        let up = |f: f64| {
            footing_of_a_light_column(serde_json::json!([
                {"op": "add_nodal_load", "position": [0, 0, 3], "case": "W1", "force": [0, 0, f]}
            ]))
            .into_iter()
            .find(|c| c.check == "check.footing_uplift")
        };
        let c = up(30e3).unwrap();
        assert!((c.demand - 28.19e3).abs() < 20.0, "{c:?}");
        assert!((c.capacity - 6e3).abs() < 1e-6);
        assert_eq!(c.status, design_codes::CheckStatus::Fail);
        // 1.4·5 − 1.81 = 5.19 < 9.00 kN and 5 − 1.81 = 3.19 < 6.00 kN: the footing holds it;
        // and nothing pulls under gravity
        assert_eq!(up(5e3).unwrap().status, design_codes::CheckStatus::Pass);
        assert!(up(-5e3).is_none());
    }

    /// Issue #72, RFC 0022, by hand: 3.00 kN of wind on N + G = 1.81 + 9.00 = 10.81 kN with
    /// μ = 0.5. Characteristic: 3.00 against 0.5·10.81/1.5 = 3.60 kN (0.83). Ultimate twin:
    /// 4.20 against 0.5·10.81 = 5.41 kN (0.78), which governs with a safety factor of 1.
    #[test]
    fn footings_slide_against_the_friction_of_the_soil() {
        let slide = |h: f64, friction: serde_json::Value, criteria: serde_json::Value| {
            footing_of_a_light_column(serde_json::json!([
                {"op": "set_extension", "element": "F1", "key": "concrete.footing",
                 "value": {"soil_pressure": 200000.0, "friction": friction}},
                {"op": "set_building", "settings": {"criteria": criteria}},
                {"op": "add_nodal_load", "position": [0, 0, 3], "case": "W1",
                 "force": [0.6 * h, 0.8 * h, 0]}
            ]))
        };
        let of = |checks: &[CheckResult], k: &str| checks.iter().find(|c| c.check == k).cloned();
        let none = serde_json::json!({});
        let nk = 7850.0 * 9.80665 * std::f64::consts::PI * 0.05f64.powi(2) * 3.0 + 9000.0;

        let c = of(
            &slide(3000.0, 0.5.into(), none.clone()),
            "check.footing_sliding",
        )
        .unwrap();
        assert!((c.demand - 3000.0).abs() < 1.0, "{c:?}");
        assert!((c.capacity - 0.5 * nk / 1.5).abs() < 5.0, "{c:?}");
        assert_eq!(c.status, design_codes::CheckStatus::Pass);
        let c = of(
            &slide(4000.0, 0.5.into(), none.clone()),
            "check.footing_sliding",
        )
        .unwrap();
        assert_eq!(c.status, design_codes::CheckStatus::Fail);

        let c = of(
            &slide(
                3000.0,
                0.5.into(),
                serde_json::json!({"sliding_safety": 1.0}),
            ),
            "check.footing_sliding",
        )
        .unwrap();
        assert!((c.demand - 4200.0).abs() < 1.0, "{c:?}");
        assert!((c.capacity - 0.5 * nk).abs() < 5.0, "{c:?}");

        // no coefficient: listed as not checked; no horizontal force: nothing to say
        let checks = slide(3000.0, serde_json::Value::Null, none.clone());
        assert!(of(&checks, "check.footing_sliding").is_none());
        let c = of(&checks, "check.not_covered").unwrap();
        assert_eq!(c.status, design_codes::CheckStatus::NotApplicable);
        assert_eq!(c.notes, ["note.sliding_no_friction"]);
        let checks = slide(0.0, serde_json::Value::Null, none);
        assert!(of(&checks, "check.not_covered").is_none(), "{checks:?}");
    }

    /// The overturning and uplift factors of the building's criteria: with 0.40 kN of wind,
    /// e = 0.148 m against 0.30/2.5 = 0.12 m; 5 kN of pull leave 3.19 kN against 9.00/3.
    #[test]
    fn stability_takes_the_safety_factors_of_the_building() {
        let run = |k: &str, fs: f64, force: [f64; 3], check: &str| {
            footing_of_a_light_column(serde_json::json!([
                {"op": "set_building", "settings": {"criteria": {k: fs}}},
                {"op": "add_nodal_load", "position": [0, 0, 3], "case": "W1", "force": force}
            ]))
            .into_iter()
            .find(|c| c.check == check)
            .unwrap()
        };
        let c = run(
            "overturning_safety",
            2.5,
            [400.0, 0.0, 0.0],
            "check.footing_overturning",
        );
        assert!((c.demand - 0.148).abs() < 1e-3 && (c.capacity - 0.12).abs() < 1e-9);
        assert_eq!(c.status, design_codes::CheckStatus::Fail);
        let c = run(
            "uplift_safety",
            3.0,
            [0.0, 0.0, 5000.0],
            "check.footing_uplift",
        );
        assert!((c.capacity - 3000.0).abs() < 1e-6 && (c.demand - 3190.0).abs() < 20.0);
        assert_eq!(c.status, design_codes::CheckStatus::Fail);
    }

    /// Two columns on a strip footing, one of them turned by 30°: their base shears add as
    /// vectors, so opposite winds cancel and equal ones double.
    #[test]
    fn strip_footings_slide_with_the_sum_of_their_shears() {
        let sliding = |f1: [f64; 3], f2: [f64; 3]| {
            let mut s = Session::new_in("t", "en-US", "br-abnt");
            let cmds: Vec<Command> = serde_json::from_value(serde_json::json!([
                {"op": "create_level", "name": "L0", "elevation": 0},
                {"op": "create_member", "kind": "column", "start": [0, 0, 0], "end": [0, 0, 3],
                 "material": "C30", "section": {"type": "rectangular", "b": 0.2, "h": 0.4},
                 "name": "P1", "level": "L0"},
                {"op": "create_member", "kind": "column", "start": [4, 0, 0], "end": [4, 0, 3],
                 "material": "C30", "section": {"type": "rectangular", "b": 0.2, "h": 0.4},
                 "name": "P2", "level": "L0", "rotation": 30},
                {"op": "create_strip_footing", "start": [-0.5, 0], "end": [4.5, 0], "z": 0,
                 "b": 0.8, "h": 0.4, "material": "C30", "soil_pressure": 200000,
                 "friction": 0.4, "name": "SC1"},
                {"op": "create_load_case", "id": "W1", "nature": "wind", "description": "Wind"},
                {"op": "add_nodal_load", "position": [0, 0, 3], "case": "W1", "force": f1},
                {"op": "add_nodal_load", "position": [4, 0, 3], "case": "W1", "force": f2}
            ]))
            .unwrap();
            s.execute(&cmds, &ExecContext::local_human(Origin::Script, "test"))
                .unwrap();
            s.explain("SC1", Some("nbr6118"))
                .unwrap()
                .into_iter()
                .find(|c| c.check == "check.footing_sliding")
        };
        assert!(sliding([3e3, 4e3, 0.0], [-3e3, -4e3, 0.0]).is_none());
        // 10 kN; two columns of 6 kN and a footing of 25·0.8·0.4·5 = 40 kN: 0.4·52/1.5
        let c = sliding([3e3, 4e3, 0.0], [3e3, 4e3, 0.0]).unwrap();
        assert!((c.demand - 10e3).abs() < 5.0, "{c:?}");
        assert!((c.capacity - 0.4 * 52e3 / 1.5).abs() < 60.0, "{c:?}");
    }

    #[test]
    fn a_friction_coefficient_is_between_0_and_1() {
        let mut s = Session::new_in("t", "en-US", "br-abnt");
        for mu in [0.0, -0.3, 1.2] {
            let cmds: Vec<Command> = serde_json::from_value(serde_json::json!([
                {"op": "create_strip_footing", "start": [0, 0], "end": [4, 0], "z": 0,
                 "b": 0.8, "h": 0.4, "material": "C30", "soil_pressure": 200000, "friction": mu}
            ]))
            .unwrap();
            let e = s
                .execute(&cmds, &ExecContext::local_human(Origin::Script, "test"))
                .unwrap_err();
            assert!(e.to_string().contains("friction"), "{e}");
        }
    }

    /// Issue #71: the diagonal at the base of P1 pulls 35.46 kN, 29.50 kN of them vertical, and
    /// its horizontal part reaches the footing with the column's shear. Statics of the frame:
    /// the wind of 20 kN at 3 m over bases 2 m apart.
    #[test]
    fn footings_take_the_braces_that_meet_the_column_base() {
        let checks = footing_of_a_light_column(serde_json::json!([
            {"op": "create_member", "kind": "column", "start": [2, 0, 0], "end": [2, 0, 3],
             "material": "A36", "section": {"type": "parametric", "family": "round_bar", "d": 0.1},
             "name": "P2", "level": "L0"},
            {"op": "create_member", "kind": "beam", "start": [0, 0, 3], "end": [2, 0, 3],
             "material": "A36", "section": {"type": "parametric", "family": "round_bar", "d": 0.1},
             "name": "V1", "level": "L3",
             "releases": {"start": {"major": true, "minor": true}, "end": {"major": true, "minor": true}}},
            {"op": "create_member", "kind": "brace", "start": [0, 0, 0], "end": [2, 0, 3],
             "material": "A36", "section": {"type": "parametric", "family": "round_bar", "d": 0.03},
             "name": "D1"},
            {"op": "add_nodal_load", "position": [0, 0, 3], "case": "W1", "force": [20e3, 0, 0]}
        ]));
        let up = checks
            .iter()
            .find(|c| c.check == "check.footing_uplift")
            .unwrap();
        assert_eq!(up.status, design_codes::CheckStatus::Fail);
        // ELS-RARA2 governs with the safety factor of 1.5: 29.50 kN less the column (1.81) and
        // half of the beam (0.60) and of the brace (0.10) = 26.98 kN
        assert!((up.demand - 26.98e3).abs() < 100.0, "{}", up.demand);
    }

    /// Issue #74: a 3 m column with 10 kN of wind along X (W1) and Y (W2) at the top. In one
    /// group, the base moment is 1.40·10·3 = 42.0 kN·m about one axis and none about the other.
    #[test]
    fn exclusive_winds_bend_the_column_one_way_at_a_time() {
        let ctx = ExecContext::local_human(Origin::Script, "test");
        let mut s = Session::new_in("t", "en-US", "br-abnt");
        let run = |s: &mut Session, v: serde_json::Value| {
            let cmds: Vec<Command> = serde_json::from_value(v).unwrap();
            s.execute(&cmds, &ctx)
                .map(|_| ())
                .map_err(|e| e.to_string())
        };
        run(
            &mut s,
            serde_json::json!([
                {"op": "create_level", "name": "L0", "elevation": 0},
                {"op": "create_level", "name": "L3", "elevation": 3},
                {"op": "create_member", "kind": "column", "start": [0, 0, 0], "end": [0, 0, 3],
                 "material": "A36", "section": {"type": "parametric", "family": "round_bar", "d": 0.1},
                 "name": "P1", "level": "L0"},
                {"op": "create_load_case", "id": "W1", "nature": "wind"},
                {"op": "create_load_case", "id": "W2", "nature": "wind"},
                {"op": "add_nodal_load", "position": [0, 0, 3], "case": "W1", "force": [10000, 0, 0]},
                {"op": "add_nodal_load", "position": [0, 0, 3], "case": "W2", "force": [0, 10000, 0]}
            ]),
        )
        .unwrap();
        let largest = |s: &mut Session| {
            s.analyze()
                .members
                .iter()
                .filter(|m| m.limit_state == core_bim::LimitState::Uls)
                .map(|m| {
                    let b = m.stations[0];
                    (b.my.abs().max(b.mz.abs()), b.my.abs().min(b.mz.abs()))
                })
                .fold((0.0f64, 0.0f64), |a, b| (a.0.max(b.0), a.1.max(b.1)))
        };
        let both = largest(&mut s);
        assert!((both.0 - 42e3).abs() < 1.0 && (both.1 - 25.2e3).abs() < 1.0);
        assert!(s.combination_notes().contains(&"note.wind_cases_together"));
        let group = |id: &str| serde_json::json!([{"op": "update_load_case", "id": id, "exclusive_group": "wind"}]);
        run(&mut s, group("W1")).unwrap();
        run(&mut s, group("W2")).unwrap();
        let one = largest(&mut s);
        assert!((one.0 - 42e3).abs() < 1.0 && one.1 < 1.0, "{one:?}");
        assert!(!s.combination_notes().contains(&"note.wind_cases_together"));
        run(
            &mut s,
            serde_json::json!([{"op": "update_load_case", "id": "W2", "clear": ["exclusive_group"]}]),
        )
        .unwrap();
        assert_eq!(s.model().load_cases["W2"].exclusive_group, None);
        assert!(
            run(&mut s, group("G"))
                .unwrap_err()
                .contains("exclusive_group")
        );
    }

    fn load_cmd(v: serde_json::Value) -> Command {
        serde_json::from_value(v).unwrap()
    }

    /// RFC 0008 planning: the fields of each kind, positions on the member, moment axes and
    /// `projected` are checked with the expected shape in the message; valid loads are stored
    /// as given.
    #[test]
    fn member_loads_are_checked_at_planning() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "loads");
        s.execute(&[beam_cmd("B1")], &h).unwrap();
        let refused = |s: &mut Session, v: serde_json::Value, needle: &str| {
            let err = s.execute(&[load_cmd(v)], &h).unwrap_err().to_string();
            assert!(err.contains(needle), "{err}");
        };
        let base = |extra: serde_json::Value| {
            let mut v = serde_json::json!({"op": "add_member_load", "element": "B1", "case": "Q"});
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            v
        };
        use serde_json::json;
        refused(&mut s, base(json!({"q": 1000, "a": 1})), "uniform takes q");
        refused(
            &mut s,
            base(json!({"kind": "point", "q": 1000})),
            "a is required",
        );
        refused(
            &mut s,
            base(json!({"kind": "point", "q": 1000, "a": 1, "b": 2})),
            "b do(es) not belong",
        );
        refused(
            &mut s,
            base(json!({"kind": "point", "a": 1})),
            "q is required",
        );
        refused(
            &mut s,
            base(json!({"kind": "point", "q": 1000, "a": 6.5})),
            "off the member",
        );
        refused(
            &mut s,
            base(json!({"kind": "moment", "q": 1000, "a": 2})),
            "not a moment axis",
        );
        refused(
            &mut s,
            base(json!({"kind": "trapezoidal", "q": 1000, "a": 4, "b": 2})),
            "a must be less than b",
        );
        refused(
            &mut s,
            base(json!({"kind": "point", "q": 1000, "a": 1, "projected": true})),
            "projected applies",
        );
        refused(
            &mut s,
            base(json!({"q": 1000, "direction": "local_y", "projected": true})),
            "projected applies",
        );
        refused(
            &mut s,
            base(json!({"kind": "temperature", "q": 1000, "dt": 15})),
            "q do(es) not belong to a temperature load",
        );
        refused(
            &mut s,
            base(json!({"kind": "temperature", "dt": 15, "direction": "x"})),
            "direction do(es) not belong",
        );
        refused(
            &mut s,
            base(json!({"kind": "temperature", "dt": 0})),
            "non-zero dt",
        );
        refused(&mut s, base(json!({"kind": "temperature"})), "non-zero dt");
        refused(
            &mut s,
            base(json!({"q": 1000, "dt": 15})),
            "belong to temperature",
        );
        refused(
            &mut s,
            base(json!({"case": "X9", "q": 1000})),
            "unknown load case",
        );
        // a slab is not a member
        s.execute(
            &[
                load_cmd(json!({"op": "create_level", "name": "L1", "elevation": 3.0})),
                load_cmd(
                    json!({"op": "create_slab", "level": "L1", "outline": [[0,0],[6,0],[6,5],[0,5]],
                              "thickness": 0.12, "material": "C30", "name": "L1A"}),
                ),
            ],
            &h,
        )
        .unwrap();
        refused(
            &mut s,
            json!({"op": "add_member_load", "element": "L1A", "case": "Q", "q": 1000}),
            "not a member",
        );

        // the RFC's examples are accepted and kept as given
        s.execute(
            &[
                load_cmd(base(json!({"kind": "point", "q": 20000, "a": 2.5}))),
                load_cmd(base(
                    json!({"case": "G", "kind": "trapezoidal", "q": 0, "q2": 8000, "b": 3}),
                )),
                load_cmd(base(
                    json!({"kind": "moment", "q": 15000, "a": 2, "direction": "local_z"}),
                )),
                load_cmd(base(json!({"q": 1200, "projected": true}))),
                load_cmd(base(
                    json!({"kind": "trapezoidal", "q": 5000, "a": 1, "b": 4}),
                )),
                load_cmd(base(json!({"kind": "temperature", "dt": 15, "dt_y": -10}))),
            ],
            &h,
        )
        .unwrap();
        let m = s.model();
        assert_eq!(m.member_loads.len(), 6);
        let t = m
            .member_loads
            .values()
            .find(|l| l.kind == core_bim::MemberLoadKind::Temperature)
            .unwrap();
        assert_eq!((t.q, t.dt, t.dt_y, t.dt_z), (0.0, 15.0, -10.0, 0.0));
        let p = m
            .member_loads
            .values()
            .find(|l| l.kind == core_bim::MemberLoadKind::Point)
            .unwrap();
        assert_eq!((p.q, p.a, p.b), (20_000.0, Some(2.5), None));
        let t = m.member_loads.values().find(|l| l.case == "G").unwrap();
        assert_eq!((t.q, t.q2, t.a, t.b), (0.0, Some(8000.0), None, Some(3.0)));
        assert!(m.member_loads.values().any(|l| l.projected));
        let sum = s.summary();
        assert_eq!((sum.member_loads, sum.nodal_loads), (6, 0));
    }

    /// RFC 0008: `add_imposed_displacement` needs a case, finite values and a movement; one
    /// away from the column bases is accepted with a validation warning.
    #[test]
    fn imposed_displacements_are_checked_at_planning() {
        use serde_json::json;
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "settle");
        s.execute(
            &[load_cmd(
                json!({"op": "create_member", "kind": "column", "start": [0, 0, 0],
                "end": [0, 0, 3], "material": "A572-50",
                "section": {"type": "catalog", "designation": "W200x46.1"}, "name": "C1"}),
            )],
            &h,
        )
        .unwrap();
        let cmd = |v: serde_json::Value| {
            let mut c =
                json!({"op": "add_imposed_displacement", "position": [0, 0, 0], "case": "G"});
            c.as_object_mut()
                .unwrap()
                .extend(v.as_object().unwrap().clone());
            load_cmd(c)
        };
        for (v, needle) in [
            (
                json!({"case": "X9", "translation": [0, 0, -0.01]}),
                "unknown load case",
            ),
            (json!({}), "non-zero translation"),
            (
                json!({"translation": [0, 0, 0], "rotation": [0, 0, 0]}),
                "non-zero",
            ),
        ] {
            let err = s.execute(&[cmd(v)], &h).unwrap_err().to_string();
            assert!(err.contains(needle), "{err}");
        }
        s.execute(
            &[
                cmd(json!({"translation": [0, 0, -0.01]})),
                cmd(json!({"position": [0, 0, 3], "rotation": [0, 0.002, 0]})),
            ],
            &h,
        )
        .unwrap();
        let m = s.model();
        assert_eq!(m.imposed_displacements.len(), 2);
        assert!(
            m.imposed_displacements
                .values()
                .any(|d| d.translation == [0.0, 0.0, -0.01] && d.case == "G")
        );
        let issues = m.validate(&Default::default());
        assert_eq!(
            issues
                .iter()
                .filter(|i| i.code == "issue.imposed_off_support")
                .count(),
            1
        );
        // the settled base moves in the analysis
        let r = s.analyze();
        let base = r
            .nodes
            .iter()
            .find(|n| n.position.z.abs() < 1e-9 && n.combination.starts_with("ELS-QP"))
            .unwrap();
        assert!((base.u[2] + 0.01).abs() < 1e-12, "{:?}", base.u);
        assert!(
            r.warnings
                .iter()
                .any(|w| w.contains("not at a column base")),
            "{:?}",
            r.warnings
        );
    }

    /// RFC 0008 phase 3 planning: panel loads go on slabs and walls only, with the fields of
    /// their kind, the right number of points on the panel, a polygon with an area, a direction
    /// a slab takes and z0 for hydrostatic loads; valid loads are stored as given and deleting
    /// the panel deletes them.
    #[test]
    fn panel_loads_are_checked_at_planning() {
        use serde_json::json;
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "loads");
        s.execute(
            &[
                beam_cmd("B1"),
                load_cmd(json!({"op": "create_level", "name": "L1", "elevation": 3.0})),
                load_cmd(json!({"op": "create_slab", "level": "L1", "name": "L1A",
                    "outline": [[0, 0], [6, 0], [6, 5], [0, 5]], "thickness": 0.12,
                    "material": "C30"})),
                load_cmd(
                    json!({"op": "create_wall", "start": [10, 0], "end": [14, 0],
                    "base": 0, "top": 3, "thickness": 0.2, "material": "C30", "name": "PAR1"}),
                ),
                load_cmd(json!({"op": "create_load_case", "id": "H", "nature": "variable"})),
                load_cmd(json!({"op": "create_load_case", "id": "T", "nature": "variable"})),
            ],
            &h,
        )
        .unwrap();
        let refused = |s: &mut Session, v: serde_json::Value, needle: &str| {
            let err = s.execute(&[load_cmd(v)], &h).unwrap_err().to_string();
            assert!(err.contains(needle), "{err}");
        };
        let on = |element: &str, extra: serde_json::Value| {
            let mut v = json!({"op": "add_panel_load", "element": element, "case": "Q"});
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            v
        };
        let slab = |extra| on("L1A", extra);
        let wall = |extra| on("PAR1", extra);
        refused(
            &mut s,
            on("B1", json!({"q": 1000})),
            "not a slab, a wall or a roof",
        );
        refused(
            &mut s,
            slab(json!({"kind": "point", "points": [[1, 1]]})),
            "q is required",
        );
        refused(
            &mut s,
            slab(json!({"kind": "point", "q": 1, "points": [[1, 1], [2, 2]]})),
            "has 2 point(s)",
        );
        refused(
            &mut s,
            slab(json!({"kind": "point", "q": 1, "points": [[7, 1]]})),
            "outside L1A",
        );
        refused(
            &mut s,
            wall(json!({"kind": "point", "q": 1, "points": [[4.5, 1]]})),
            "s along the wall's base line",
        );
        refused(
            &mut s,
            slab(json!({"q": 1, "points": [[1, 1], [2, 2], [3, 3]]})),
            "no area",
        );
        refused(
            &mut s,
            slab(json!({"kind": "line", "q": 1, "points": [[1, 1], [1, 1]]})),
            "coincide",
        );
        refused(
            &mut s,
            slab(json!({"q": 1, "direction": "x"})),
            "normal to it",
        );
        refused(
            &mut s,
            wall(json!({"kind": "hydrostatic", "gamma": 10000})),
            "z0 is required",
        );
        refused(
            &mut s,
            wall(json!({"q": 1, "gamma": 10000})),
            "gamma do(es) not belong",
        );
        refused(
            &mut s,
            slab(json!({"kind": "temperature", "q": 1, "dt": 10})),
            "q do(es) not belong",
        );
        refused(
            &mut s,
            slab(json!({"kind": "temperature"})),
            "non-zero dt or dt_t",
        );
        refused(
            &mut s,
            slab(json!({"q": 1, "dt": 10})),
            "dt, dt_t do(es) not belong",
        );
        refused(
            &mut s,
            on("L1A", json!({"case": "X", "q": 1})),
            "unknown load case",
        );
        let ok = [
            slab(json!({"kind": "point", "q": 10000, "points": [[2.5, 2]]})),
            slab(json!({"kind": "line", "q": 5000, "q2": 2000, "points": [[0, 2], [6, 2]]})),
            slab(json!({"q": 3000, "points": [[0, 0], [2, 0], [2, 1.5], [0, 1.5]]})),
            slab(json!({"q": 1500})),
            on(
                "L1A",
                json!({"case": "T", "kind": "temperature", "dt": 15, "dt_t": 10}),
            ),
            wall(json!({"case": "H", "kind": "hydrostatic", "gamma": 10000, "z0": 3})),
            wall(json!({"kind": "point", "q": 1000, "points": [[3, 1]], "direction": "gravity"})),
        ];
        s.execute(&ok.map(load_cmd), &h).unwrap();
        let m = s.model();
        assert_eq!(m.panel_loads.len(), 7);
        let water = m
            .panel_loads
            .values()
            .find(|l| l.kind == core_bim::PanelLoadKind::Hydrostatic)
            .unwrap();
        assert_eq!(
            (water.gamma, water.z0, water.q),
            (Some(10000.0), Some(3.0), 0.0)
        );
        assert!(
            m.validate(&Tolerance::default())
                .iter()
                .all(|i| i.code != "issue.panel_load_outside")
        );
        assert_eq!(s.summary().panel_loads, 7);
        // the analysis takes them without warnings about panel loads
        let r = s.analyze().clone();
        assert!(
            !r.warnings
                .iter()
                .any(|w| w.contains("panel") || w.contains("ignored")),
            "{:?}",
            r.warnings
        );
        s.execute(
            &[Command::DeleteElement {
                element: "PAR1".into(),
            }],
            &h,
        )
        .unwrap();
        assert_eq!(s.model().panel_loads.len(), 5);
    }

    /// `delete_load` takes any family by id; deleting a member, slab or wall deletes its loads;
    /// imposed displacements move with their level.
    #[test]
    fn loads_of_every_family_are_deleted() {
        use serde_json::json;
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "loads");
        s.execute(
            &[
                beam_cmd("B1"),
                load_cmd(json!({"op": "add_member_load", "element": "B1", "case": "Q", "kind": "point", "q": 1000, "a": 1})),
                load_cmd(json!({"op": "add_nodal_load", "position": [0, 0, 3], "case": "Q", "force": [0, 0, -1000]})),
            ],
            &h,
        )
        .unwrap();
        // records of the later phases, as a file written by a later build would hold them
        let slab = Id::new();
        let mut m = s.model().clone();
        let d = core_bim::ImposedDisplacement {
            id: Id::new(),
            position: Point3::new(0.0, 0.0, 0.0),
            case: "G".into(),
            translation: [0.0, 0.0, -0.01],
            rotation: [0.0; 3],
        };
        let p = core_bim::PanelLoad {
            id: Id::new(),
            element: slab,
            case: "Q".into(),
            kind: core_bim::PanelLoadKind::Pressure,
            direction: Default::default(),
            q: 2000.0,
            q2: None,
            points: vec![],
            gamma: None,
            z0: None,
            dt: 0.0,
            dt_t: 0.0,
            projected: false,
        };
        m.imposed_displacements.insert(d.id, d.clone());
        m.panel_loads.insert(p.id, p.clone());
        let mut s = Session::from_document(core_bim::Document::new(m));
        let views = crate::report::load_views(
            s.model(),
            None,
            None,
            &i18n::Formatter::new(i18n::Locale::EnUs, i18n::UnitSystem::SiKn),
        );
        let families: Vec<&str> = views.iter().map(|v| v.family).collect();
        assert_eq!(
            families,
            ["member", "nodal", "imposed_displacement", "panel"]
        );
        assert_eq!(s.summary().imposed_displacements, 1);
        for v in &views {
            s.execute(
                &[Command::DeleteLoad {
                    load: v.id[..8].to_string(),
                }],
                &h,
            )
            .unwrap();
        }
        let m = s.model();
        assert!(m.member_loads.is_empty() && m.nodal_loads.is_empty());
        assert!(m.imposed_displacements.is_empty() && m.panel_loads.is_empty());
        // deleting the member takes its loads; undo brings them back
        s.execute(
            &[load_cmd(
                json!({"op": "add_member_load", "element": "B1", "case": "Q", "q": 1000}),
            )],
            &h,
        )
        .unwrap();
        s.execute(
            &[Command::DeleteElement {
                element: "B1".into(),
            }],
            &h,
        )
        .unwrap();
        assert!(s.model().member_loads.is_empty());
        s.undo(&h).unwrap();
        assert_eq!(s.model().member_loads.len(), 1);
    }

    /// RFC 0008 benchmark 7 through the whole pipeline: a beam split at midspan by a beam
    /// framing into it; a point load at the split node gives the results of a nodal load there.
    #[test]
    fn point_load_at_a_split_node_matches_a_nodal_load() {
        use serde_json::json;
        let frame = || {
            let mut cmds: Vec<Command> = vec![
                load_cmd(json!({"op": "create_level", "name": "L0", "elevation": 0.0})),
                load_cmd(json!({"op": "create_level", "name": "L1", "elevation": 3.0})),
            ];
            for (name, x, y) in [("C1", 0.0, 0.0), ("C2", 6.0, 0.0), ("C3", 3.0, 5.0)] {
                cmds.push(load_cmd(json!({"op": "create_member", "kind": "column",
                    "start": [x, y, 0.0], "end": [x, y, 3.0], "material": "A572-50",
                    "section": {"type": "catalog", "designation": "W200x46.1"}, "name": name, "level": "L0"})));
            }
            for (name, a, b) in [
                ("V1", [0.0, 0.0, 3.0], [6.0, 0.0, 3.0]),
                ("V2", [3.0, 0.0, 3.0], [3.0, 5.0, 3.0]),
            ] {
                cmds.push(load_cmd(json!({"op": "create_member", "kind": "beam", "start": a, "end": b,
                    "material": "A572-50", "section": {"type": "catalog", "designation": "W250x25.3"},
                    "name": name, "level": "L1"})));
            }
            cmds
        };
        let run = |load: Command| {
            let mut s = Session::new("t", "en-US");
            s.set_self_weight(false);
            let h = ExecContext::local_human(Origin::Cli, "frame");
            let mut cmds = frame();
            cmds.push(load);
            s.execute(&cmds, &h).unwrap();
            let r = s.analyze().clone();
            // results by member mark and joint position (ids differ between the two models)
            let mut members: Vec<(String, String, [f64; 4])> = r
                .members
                .iter()
                .map(|x| {
                    (
                        s.model().elements[&x.element].label(),
                        x.combination.clone(),
                        [x.m_pos, x.m_neg, x.n, x.v_max],
                    )
                })
                .collect();
            members.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
            let mut nodes: Vec<([f64; 3], String, [f64; 6])> = r
                .nodes
                .iter()
                .map(|n| {
                    (
                        [n.position.x, n.position.y, n.position.z],
                        n.combination.clone(),
                        n.u,
                    )
                })
                .collect();
            nodes.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then(a.1.cmp(&b.1)));
            (members, nodes)
        };
        let (ma, na) = run(load_cmd(
            json!({"op": "add_member_load", "element": "V1", "case": "Q",
            "kind": "point", "q": 20000, "a": 3.0}),
        ));
        let (mb, nb) = run(load_cmd(
            json!({"op": "add_nodal_load", "position": [3.0, 0.0, 3.0], "case": "Q",
            "force": [0.0, 0.0, -20000.0]}),
        ));
        assert!(!ma.is_empty());
        assert_eq!((ma.len(), na.len()), (mb.len(), nb.len()));
        for (x, y) in na.iter().zip(&nb) {
            assert_eq!((x.0, &x.1), (y.0, &y.1));
            for d in 0..6 {
                assert!((x.2[d] - y.2[d]).abs() < 1e-12, "{x:?} {y:?}");
            }
        }
        for (x, y) in ma.iter().zip(&mb) {
            assert_eq!((&x.0, &x.1), (&y.0, &y.1));
            for (u, v) in x.2.iter().zip(&y.2) {
                assert!((u - v).abs() <= 1e-6 * v.abs().max(1.0), "{x:?} vs {y:?}");
            }
        }
    }

    /// The report lists the loads per case in words, with the slabs' area loads.
    #[test]
    fn the_report_lists_loads_per_case() {
        use serde_json::json;
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "loads");
        s.execute(
            &[
                beam_cmd("V1"),
                load_cmd(json!({"op": "add_member_load", "element": "V1", "case": "Q", "kind": "point", "q": 20000, "a": 2.5})),
                load_cmd(json!({"op": "create_level", "name": "L1", "elevation": 3.0})),
                load_cmd(json!({"op": "create_slab", "level": "L1", "outline": [[0,0],[6,0],[6,5],[0,5]],
                                "thickness": 0.12, "material": "C30", "name": "L1A"})),
                load_cmd(json!({"op": "set_extension", "element": "L1A", "key": "slab.loads", "value": {"Q": 1500}})),
            ],
            &h,
        )
        .unwrap();
        let f = i18n::Formatter::new(i18n::Locale::PtBr, i18n::UnitSystem::SiKn);
        let html =
            crate::report::html_report(s.model(), &[], &f, &crate::report::trace(&s, "test"));
        assert!(html.contains("<h2>Cargas e combinações</h2>"), "{html}");
        assert!(html.contains("Q — variável"), "{html}");
        assert!(
            html.contains("pontual 20,00 kN em 2,500 m · gravidade"),
            "{html}"
        );
        assert!(html.contains("pressão 1,50 kPa em toda a laje"), "{html}");
    }

    fn json_cmds(text: &str) -> Vec<Command> {
        serde_json::from_str(text).unwrap()
    }

    /// RFC 0007 phase 1: categories and overrides on load cases, validated against the nature.
    #[test]
    fn load_cases_take_categories_and_overrides() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "cases");
        // scripts written before RFC 0007 still apply
        s.execute(
            &json_cmds(r#"[{"op": "create_load_case", "id": "W1", "nature": "wind"}]"#),
            &h,
        )
        .unwrap();
        assert_eq!(
            s.model().load_cases["W1"],
            LoadCase::new("W1", core_bim::LoadNature::Wind, "")
        );
        let out = s
            .execute(
                &json_cmds(
                    r#"[{"op": "create_load_case", "id": "G1", "nature": "permanent",
                         "category": "self_weight_cast", "gamma": 1.3, "gamma_fav": 0.9},
                        {"op": "create_load_case", "id": "E", "nature": "variable",
                         "category": "storage", "psi0": 0.9, "psi1": 0.8, "psi2": 0.7,
                         "reverses_permanent": true}]"#,
                ),
                &h,
            )
            .unwrap();
        assert!(
            out.diff
                .contains(&"+ load case G1 (self_weight_cast, γ=1.3, γfav=0.9)".to_string()),
            "{:?}",
            out.diff
        );
        let e = &s.model().load_cases["E"];
        assert_eq!(e.category, Some(core_bim::LoadCategory::Storage));
        assert_eq!((e.psi0, e.psi1, e.psi2), (Some(0.9), Some(0.8), Some(0.7)));
        assert!(e.reverses_permanent);

        let refused = |text: &str, msg: &str| {
            let mut s = Session::new("t", "en-US");
            let err = s.execute(&json_cmds(text), &h).unwrap_err().to_string();
            assert!(err.contains(msg), "{err}");
        };
        refused(
            r#"[{"op": "create_load_case", "id": "Q2", "nature": "permanent", "category": "residential"}]"#,
            "category 'residential' is for variable load cases, not permanent ones",
        );
        refused(
            r#"[{"op": "create_load_case", "id": "W2", "nature": "wind", "category": "general"}]"#,
            "wind load cases take no category",
        );
        refused(
            r#"[{"op": "create_load_case", "id": "Q2", "nature": "variable", "gamma": -1}]"#,
            "gamma must be a number ≥ 0",
        );
        refused(
            r#"[{"op": "create_load_case", "id": "Q2", "nature": "variable", "psi1": 1.5}]"#,
            "psi1 must be between 0 and 1",
        );
        refused(
            r#"[{"op": "create_load_case", "id": "G2", "nature": "permanent", "reverses_permanent": true}]"#,
            "reverses_permanent applies only to variable load cases",
        );
        // an unknown category is a parse error
        assert!(
            serde_json::from_str::<Vec<Command>>(
                r#"[{"op": "create_load_case", "id": "Q2", "nature": "variable", "category": "office"}]"#
            )
            .is_err()
        );
    }

    #[test]
    fn update_load_case_sets_and_clears_fields_in_one_undo() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "cases");
        let before = s.model().load_cases["Q"].clone();
        let out = s
            .execute(
                &json_cmds(
                    r#"[{"op": "update_load_case", "id": "Q", "category": "commercial",
                         "psi2": 0.8, "description": "Offices"}]"#,
                ),
                &h,
            )
            .unwrap();
        assert_eq!(
            out.diff,
            vec!["~ load case Q  →  load case Q (commercial, ψ2=0.8)"]
        );
        let q = &s.model().load_cases["Q"];
        assert_eq!(q.category, Some(core_bim::LoadCategory::Commercial));
        assert_eq!(q.psi2, Some(0.8));
        assert_eq!(q.description, "Offices");
        assert_eq!(q.nature, core_bim::LoadNature::Variable);
        s.execute(
            &json_cmds(r#"[{"op": "update_load_case", "id": "Q", "clear": ["psi2"]}]"#),
            &h,
        )
        .unwrap();
        assert_eq!(s.model().load_cases["Q"].psi2, None);
        assert_eq!(
            s.model().load_cases["Q"].category,
            Some(core_bim::LoadCategory::Commercial)
        );
        s.undo(&h).unwrap();
        s.undo(&h).unwrap();
        assert_eq!(s.model().load_cases["Q"], before);
        s.redo(&h).unwrap();
        assert_eq!(s.model().load_cases["Q"].psi2, Some(0.8));

        for (text, msg) in [
            (
                r#"[{"op": "update_load_case", "id": "Nope", "psi2": 0.5}]"#,
                "unknown load case 'Nope'",
            ),
            (
                r#"[{"op": "update_load_case", "id": "Q"}]"#,
                "nothing to change",
            ),
            (
                r#"[{"op": "update_load_case", "id": "Q", "psi2": 0.5, "clear": ["psi2"]}]"#,
                "'psi2' is both set and cleared",
            ),
            (
                r#"[{"op": "update_load_case", "id": "G", "category": "residential"}]"#,
                "is for variable load cases, not permanent ones",
            ),
            (
                r#"[{"op": "update_load_case", "id": "Q", "psi0": 2}]"#,
                "psi0 must be between 0 and 1",
            ),
        ] {
            let err = s.execute(&json_cmds(text), &h).unwrap_err().to_string();
            assert!(err.contains(msg), "{text}: {err}");
        }
        // the nature is not a field of the command
        assert!(
            serde_json::from_str::<Vec<Command>>(
                r#"[{"op": "update_load_case", "id": "Q", "clear": ["nature"]}]"#
            )
            .is_err()
        );
    }

    /// RFC 0010 §1: the detailing settings choose the bolt system and default bolts; they
    /// are validated against the workspace's bolt series, undone like any change, and a
    /// `null` returns a field to the workspace's default.
    #[test]
    fn the_building_is_set_up_changed_renamed_and_undone() {
        let h = ExecContext::local_human(Origin::Cli, "t");
        let mut s = Session::new_in("t", "pt-BR", "br-abnt");
        assert!(s.model().building.is_none());
        // the first set_building sets the building up, even with nothing else given
        s.execute(&json_cmds(r#"[{"op": "set_building"}]"#), &h)
            .unwrap();
        assert_eq!(
            s.model().building,
            Some(core_bim::BuildingSettings::default())
        );
        let err = s
            .execute(&json_cmds(r#"[{"op": "set_building"}]"#), &h)
            .unwrap_err()
            .to_string();
        assert!(err.contains("nothing to change"), "{err}");
        s.execute(
            &json_cmds(
                r#"[{"op": "set_building", "name": "Tower A", "settings": {
                    "identification": {"client": "ACME", "engineer": "J. Silva"},
                    "system": {"material": "mixed", "stability_x": "braced"},
                    "durability": {"exposure_class": 3},
                    "criteria": {"floor_deflection": 500}}}]"#,
            ),
            &h,
        )
        .unwrap();
        let m = s.model();
        assert_eq!(m.info.name, "Tower A");
        let b = m.building.as_ref().unwrap();
        assert_eq!(b.identification.client, "ACME");
        assert_eq!(b.system.material, Some(core_bim::SystemMaterial::Mixed));
        assert_eq!(b.durability.exposure_class, Some(3));
        assert!(s.summary().building.is_some());
        // a null clears a value; the rest stays
        s.execute(
            &json_cmds(
                r#"[{"op": "set_building", "settings": {"identification": {"client": null}}}]"#,
            ),
            &h,
        )
        .unwrap();
        let b = s.model().building.clone().unwrap();
        assert!(b.identification.client.is_empty());
        assert_eq!(b.identification.engineer, "J. Silva");
        // bad values and unknown materials or keys are refused
        for bad in [
            r#"{"durability": {"exposure_class": 7}}"#,
            r#"{"materials": {"concrete_beams": "C999"}}"#,
            r#"{"criteria": {"deflexion": 300}}"#,
        ] {
            let cmd = format!(r#"[{{"op": "set_building", "settings": {bad}}}]"#);
            assert!(s.execute(&json_cmds(&cmd), &h).is_err(), "{bad}");
        }
        // one undo per command: the rename and the settings went together
        s.undo(&h).unwrap();
        s.undo(&h).unwrap();
        assert_eq!(s.model().info.name, "t");
        assert_eq!(
            s.model().building,
            Some(core_bim::BuildingSettings::default())
        );
        s.undo(&h).unwrap();
        assert!(s.model().building.is_none());
    }

    #[test]
    fn the_new_building_assistant_command_makes_grids_levels_and_settings_in_one_step() {
        let h = ExecContext::local_human(Origin::Cli, "t");
        let mut s = Session::new_in("t", "pt-BR", "br-abnt");
        let mut b = crate::building::suggested(s.workspace());
        b.identification.client = "ACME".into();
        let mut cmds = vec![crate::building::set_building(s.model(), "Tower", &b).unwrap()];
        cmds.extend(crate::grid_commands("0 2*6", "0 5").unwrap());
        let storeys = crate::building::Storeys {
            base: 0.0,
            first: 4.0,
            typical: 3,
            height: 3.0,
            names: ["Ground".into(), "Floor {n}".into(), "Roof".into()],
        };
        cmds.extend(storeys.commands().unwrap());
        s.execute(&cmds, &h).unwrap();
        let m = s.model();
        assert_eq!(m.building.as_ref(), Some(&b));
        assert_eq!((m.grids.len(), m.levels.len()), (5, 5));
        assert_eq!(m.info.name, "Tower");
        // nothing changed: no command
        assert!(crate::building::set_building(m, "Tower", &b).is_none());
        s.undo(&h).unwrap();
        assert!(s.model().building.is_none() && s.model().levels.is_empty());
    }

    #[test]
    fn the_report_shows_the_building() {
        let h = ExecContext::local_human(Origin::Cli, "t");
        let mut s = Session::new_in("t", "en-US", "br-abnt");
        s.execute(
            &json_cmds(
                r#"[{"op": "set_building", "settings": {
                    "identification": {"client": "ACME Corp", "registration": "ART 123"},
                    "criteria": {"drift": 400}}}]"#,
            ),
            &h,
        )
        .unwrap();
        let f = i18n::Formatter::new(i18n::Locale::EnUs, i18n::UnitSystem::SiKn);
        let pages = crate::building::rows(s.model().building.as_ref().unwrap(), &f);
        assert_eq!(pages.len(), 2, "{pages:?}");
        assert!(pages[1].1.iter().any(|(_, v)| v == "H/400"), "{pages:?}");
        let trace = crate::report::trace(&s, "test");
        let html = crate::report::html_report(s.model(), &[], &f, &trace);
        assert!(html.contains("ACME Corp") && html.contains("ART 123"));
    }

    #[test]
    fn detailing_settings_choose_the_default_bolts() {
        use crate::components::{Detailing, connection_preset, item};
        let h = ExecContext::local_human(Origin::Cli, "t");
        let mut s = Session::new_in("t", "pt-BR", "br-abnt");
        let ws = s.workspace();
        let det = Detailing::of_model(s.model());
        // Brazil: inch bolts, A325 3/4"
        assert_eq!(det.bolt_system, steel_domain::fasteners::BoltSystem::Inch);
        let b = det.bolt(ws, false, 0.019);
        assert_eq!((b.standard.as_str(), b.diameter), ("ASTM A325", 0.01905));
        assert_eq!(s.summary().detailing.table, Some("inch"));
        // a shear tab for a W310 by the inch table: 3 rows at 75 mm, 35 mm edges
        let w310 = crate::components::Sizes {
            d: 0.310,
            bf: 0.165,
            tw: 0.0058,
            tf: 0.0097,
        };
        let tab = connection_preset(ws, &det, item("shear_tab").unwrap(), w310, None);
        assert_eq!(tab["bolts"]["rows"], 3);
        assert!((tab["bolts"]["pitch"].as_f64().unwrap() - 0.075).abs() < 1e-9);
        assert!((tab["plate_height"].as_f64().unwrap() - 0.22).abs() < 1e-9);

        // metric: A325M M20, the metric table
        s.execute(
            &json_cmds(r#"[{"op": "set_detailing_settings", "bolt_system": "metric"}]"#),
            &h,
        )
        .unwrap();
        let det = Detailing::of_model(s.model());
        let b = det.bolt(s.workspace(), false, 0.019);
        assert_eq!((b.standard.as_str(), b.diameter), ("ASTM A325M", 0.020));
        assert_eq!(det.table, Some("metric"));
        // a chosen standard wins, whatever its system
        s.execute(
            &json_cmds(r#"[{"op": "set_detailing_settings", "bolt": "ISO 4017 8.8"}]"#),
            &h,
        )
        .unwrap();
        let det = Detailing::of_model(s.model());
        assert_eq!(
            det.bolt(s.workspace(), false, 0.019).standard,
            "ISO 4017 8.8"
        );
        // validated against the series
        for (text, msg) in [
            (
                r#"[{"op": "set_detailing_settings", "bolt": "ISO 4014 10.9"}]"#,
                "not in the workspace's bolt series",
            ),
            (
                r#"[{"op": "set_detailing_settings", "anchor": "ASTM A325"}]"#,
                "not an anchor rod",
            ),
            (r#"[{"op": "set_detailing_settings"}]"#, "nothing to change"),
        ] {
            let err = s.execute(&json_cmds(text), &h).unwrap_err().to_string();
            assert!(err.contains(msg), "{text}: {err}");
        }
        // null returns to the workspace's default; undo restores the previous settings
        s.execute(
            &json_cmds(r#"[{"op": "set_detailing_settings", "bolt": null, "bolt_system": null}]"#),
            &h,
        )
        .unwrap();
        assert!(s.model().detailing.is_default());
        s.undo(&h).unwrap();
        assert_eq!(s.model().detailing.bolt.as_deref(), Some("ISO 4017 8.8"));
    }

    /// RFC 0011 §1: an element's bar grade sets the steel of its checks; unknown grades are
    /// refused; the concrete detailing settings merge, return to defaults with null, and are
    /// saved.
    #[test]
    fn rebar_grades_and_concrete_detailing_settings() {
        let h = ExecContext::local_human(Origin::Cli, "t");
        let mut s = Session::new_in("t", "pt-BR", "br-abnt");
        s.execute(
            &json_cmds(
                r#"[{"op": "create_level", "name": "L0", "elevation": 0.0},
                {"op": "create_member", "kind": "column", "start": [0, 0, 0], "end": [0, 0, 3],
                 "material": "C30", "section": {"type": "rectangular", "b": 0.3, "h": 0.3},
                 "name": "P1", "level": "L0"}]"#,
            ),
            &h,
        )
        .unwrap();
        let set = |s: &mut Session, grade: &str| {
            s.execute(
                &json_cmds(&format!(
                    r#"[{{"op": "set_extension", "element": "P1",
                      "key": "concrete.column_reinforcement",
                      "value": {{"bars": {{"count": 4, "diameter": 0.016}}, "tie_diameter": 0.005,
                                 "tie_spacing": 0.15, "cover": 0.03, "grade": "{grade}"}}}}]"#
                )),
                &h,
            )
        };
        let p1 = |s: &Session| {
            s.model()
                .elements
                .values()
                .find(|e| e.name.as_deref() == Some("P1"))
                .unwrap()
                .clone()
        };
        // no grade: CA-50
        assert!((concrete_domain::material::fyd_of(&p1(&s)) - 500e6 / 1.15).abs() < 1.0);
        set(&mut s, "ca 60").unwrap();
        assert!((concrete_domain::material::fyd_of(&p1(&s)) - 600e6 / 1.15).abs() < 1.0);
        assert_eq!(
            concrete_domain::material::grade_name(&p1(&s), "CA-50"),
            "CA-60"
        );
        let e = set(&mut s, "CA-25").unwrap_err().to_string();
        assert!(e.contains("not a bar grade"), "{e}");

        // settings: keys merge, null returns one to its default, bad values are refused
        s.execute(
            &json_cmds(
                r#"[{"op": "set_detailing_settings", "concrete": {"marks": "per_element",
                     "slab_top_bars": {"rule": "fixed", "length": 1.5}}}]"#,
            ),
            &h,
        )
        .unwrap();
        s.execute(
            &json_cmds(
                r#"[{"op": "set_detailing_settings", "concrete": {"lap_stagger": "all",
                     "marks": null}}]"#,
            ),
            &h,
        )
        .unwrap();
        let c = s.model().detailing.concrete.clone();
        assert_eq!(c.marks(), core_bim::Marks::PerProject);
        assert_eq!(c.lap_stagger(), core_bim::LapStagger::All);
        assert_eq!(
            c.slab_top_bars(),
            core_bim::TopBarRule::Fixed { length: 1.5 }
        );
        for bad in [
            r#"{"aggregate": -1}"#,
            r#"{"marks": "per_floor"}"#,
            r#"{"slab_top_bars": {"rule": "span_fraction", "fraction": 0.9}}"#,
            r#"{"lap": "all"}"#,
        ] {
            let text = format!(r#"[{{"op": "set_detailing_settings", "concrete": {bad}}}]"#);
            assert!(s.execute(&json_cmds(&text), &h).is_err(), "{bad}");
        }
        assert_eq!(s.model().detailing.concrete, c);

        // saved and read back
        let dir = std::env::temp_dir().join(format!("stcad-rebar-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = s.save_as(&dir.join("m.stcad"), true).unwrap();
        let back = Session::open(&path).unwrap();
        assert_eq!(back.model().detailing.concrete, c);
        assert_eq!(
            concrete_domain::material::grade_name(&p1(&back), "CA-50"),
            "CA-60"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// RFC 0010 §8: a schematic view draws plates without holes and members uncut.
    #[test]
    fn schematic_level_of_detail_skips_the_holes() {
        let h = ExecContext::local_human(Origin::Cli, "t");
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        s.execute(&cmds, &h).unwrap();
        let faces = |s: &Session| -> usize {
            let m = s.model();
            m.elements
                .values()
                .map(|e| {
                    crate::model_solids::member_solid(m, e).map_or(0, |x| x.faces.len())
                        + crate::model_solids::connection_solids(m, e)
                            .iter()
                            .map(|x| x.faces.len())
                            .sum::<usize>()
                })
                .sum()
        };
        let detailed = faces(&s);
        s.execute(
            &json_cmds(r#"[{"op": "set_detailing_settings", "level_of_detail": "schematic"}]"#),
            &h,
        )
        .unwrap();
        let schematic = faces(&s);
        assert!(schematic < detailed, "{schematic} < {detailed}");
    }

    #[test]
    fn combination_settings_change_only_the_given_fields_and_undo() {
        use core_bim::{
            Approach, CombinationSettings, ExceptionalCompanions, SpecialCompanions, TwinRule,
        };
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "settings");
        assert_eq!(
            s.model().combination_settings,
            CombinationSettings::default()
        );
        assert_eq!(
            s.summary().combination_settings,
            CombinationSettings::default()
        );
        s.execute(
            &json_cmds(
                r#"[{"op": "set_combination_settings", "nbr8681": {"approach": "grouped", "special": true}}]"#,
            ),
            &h,
        )
        .unwrap();
        s.execute(
            &json_cmds(
                r#"[{"op": "set_combination_settings", "nbr8681": {"special_companions": "psi2", "favourable_twins": "all", "exceptional_companions": "fire"}}]"#,
            ),
            &h,
        )
        .unwrap();
        let n = s.model().combination_settings.nbr8681;
        assert_eq!(n.approach, Approach::Grouped, "kept");
        assert!(n.special, "kept");
        assert_eq!(n.special_companions, SpecialCompanions::Psi2);
        assert_eq!(n.favourable_twins, TwinRule::All);
        assert_eq!(n.exceptional_companions, ExceptionalCompanions::Fire);
        assert_eq!(s.summary().combination_settings.nbr8681, n);
        s.undo(&h).unwrap();
        let n = s.model().combination_settings.nbr8681;
        assert_eq!(
            (n.approach, n.special, n.special_companions),
            (Approach::Grouped, true, SpecialCompanions::Psi0)
        );
        s.undo(&h).unwrap();
        assert_eq!(
            s.model().combination_settings,
            CombinationSettings::default()
        );
        let err = s
            .execute(
                &json_cmds(r#"[{"op": "set_combination_settings", "nbr8681": {}}]"#),
                &h,
            )
            .unwrap_err()
            .to_string();
        assert!(err.contains("nothing to change"), "{err}");
        // a misspelt setting is refused rather than ignored
        assert!(
            serde_json::from_str::<Vec<Command>>(
                r#"[{"op": "set_combination_settings", "nbr8681": {"aproach": "grouped"}}]"#
            )
            .is_err()
        );
    }

    /// The NBR 8681 rule set reads the categories, overrides and settings (RFC 0007, phase 2);
    /// the other workspaces generate the same combinations, names included, whatever they are.
    #[test]
    fn categories_and_settings_change_only_the_nbr8681_combinations() {
        let h = ExecContext::local_human(Origin::Cli, "cases");
        for ws in ["br-abnt", "us", "eu", "in"] {
            let mut s = Session::new_in("t", "en-US", ws);
            s.execute(
                &json_cmds(r#"[{"op": "create_load_case", "id": "W1", "nature": "wind"}]"#),
                &h,
            )
            .unwrap();
            let plain = s.combinations();
            let plain_notes = s.combination_notes();
            s.execute(
                &json_cmds(
                    r#"[{"op": "update_load_case", "id": "G", "category": "self_weight_steel", "gamma": 1.1},
                        {"op": "update_load_case", "id": "Q", "category": "storage", "psi0": 0.9,
                         "reverses_permanent": true},
                        {"op": "set_combination_settings", "nbr8681": {"approach": "separated",
                         "favourable_twins": "all", "special": true,
                         "exceptional_companions": "fire"}}]"#,
                ),
                &h,
            )
            .unwrap();
            if ws != "br-abnt" {
                assert_eq!(s.combinations(), plain, "{ws}");
                assert!(plain_notes.is_empty() && s.combination_notes().is_empty());
                continue;
            }
            assert_eq!(plain_notes, ["note.nbr8681_uncategorized"]);
            assert_eq!(s.summary().combination_notes, ["note.nbr8681_special_psi0"]);
            let names: Vec<String> = s.combinations().into_iter().map(|c| c.name).collect();
            // G: override 1.1 (normal) and Table 1 steel 1.15 (special); Q storage: 1.5 and
            // 1.3, ψ0 override 0.9; wind 1.4 and 1.2, ψ0 0.6; favourable twins for all
            assert_eq!(
                names[..8],
                [
                    "ELU1: 1.10G*+1.50Q+0.84W1",
                    "ELU2: 1.10G*+1.35Q*+1.40W1",
                    "ELU3: 1.00G+1.50Q",
                    "ELU4: 1.00G+1.40W1",
                    "ELU-ESP5: 1.10G*+1.30Q+0.72W1",
                    "ELU-ESP6: 1.10G*+1.17Q*+1.20W1",
                    "ELU-ESP7: 1.00G+1.30Q",
                    "ELU-ESP8: 1.00G+1.20W1",
                ]
            );
            assert!(names[8].starts_with("ELS-QP"), "{names:?}");
        }
    }

    /// RFC 0023, phase 2: the example floors with the slab as shell elements instead of a
    /// grillage. The supports carry the same loads, the columns nearly the same forces, and the
    /// slab's design moments stay in the same range; the checks say how it was analysed.
    #[test]
    fn slabs_as_shells() {
        for example in [
            include_str!("../../../examples/slab-floor.json"),
            include_str!("../../../examples/flat-slab.json"),
        ] {
            let cmds: Vec<Command> = serde_json::from_str(example).unwrap();
            let mut s = Session::new("Slab", "en-US");
            s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "slab"))
                .unwrap();
            let slab = s
                .model()
                .elements
                .values()
                .find(|e| matches!(e.kind, ElementKind::Slab { .. }))
                .unwrap()
                .clone();
            let strips = s.analyze().clone();
            s.set_slab_model(SlabModel::Shell);
            assert!(
                !s.analysis_is_current(),
                "the results are of the other model"
            );
            let shells = s.analyze().clone();
            assert!(shells.solver.contains("shell"), "{}", shells.solver);
            assert_eq!(strips.warnings, shells.warnings);
            let up = |r: &AnalysisResults, c: &str| -> f64 {
                r.reactions
                    .iter()
                    .filter(|x| x.combination == c)
                    .map(|x| x.f[2])
                    .sum()
            };
            for c in &strips.combinations {
                let (a, b) = (up(&strips, &c.name), up(&shells, &c.name));
                assert!((a - b).abs() < 1e-6 * a.abs(), "{}: {a} {b}", c.name);
            }
            let rows = |r: &AnalysisResults| -> Vec<analysis_engine::MemberResult> {
                r.for_element(slab.id).cloned().collect()
            };
            let (a, b) = (rows(&strips), rows(&shells));
            assert_eq!(a.len(), b.len());
            for x in &a {
                let y = b
                    .iter()
                    .find(|y| {
                        y.combination == x.combination
                            && y.strip.unwrap().dir == x.strip.unwrap().dir
                    })
                    .unwrap();
                let near = |a: f64, b: f64, rel: f64| (a - b).abs() <= rel * a.abs();
                assert!(near(x.m_pos, y.m_pos, 0.16), "{} {}", x.m_pos, y.m_pos);
                assert!(near(x.m_neg, y.m_neg, 0.08), "{} {}", x.m_neg, y.m_neg);
                assert!(
                    near(x.deflection, y.deflection, 0.11),
                    "{} {}",
                    x.deflection,
                    y.deflection
                );
                assert_eq!(x.length, y.length);
            }
            let notes = |s: &mut Session| -> Vec<String> {
                s.check("nbr6118")
                    .unwrap()
                    .into_iter()
                    .filter(|c| c.element == slab.id)
                    .flat_map(|c| c.notes)
                    .collect()
            };
            assert!(notes(&mut s).iter().any(|n| n == "note.slab_shell"));
            s.set_slab_model(SlabModel::Grillage);
            assert!(!notes(&mut s).iter().any(|n| n == "note.slab_shell"));
            // the other analyses take the same model
            s.set_slab_model(SlabModel::Shell);
            let m = s.modal(3, vec![]);
            assert_eq!(m.modes.len(), 3, "{:?}", m.warnings);
            assert!(s.buckling(1).solved);
        }
    }
}
