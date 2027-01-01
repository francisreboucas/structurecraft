//! `app-api`: the **only** entry point for reading and changing the model.
//!
//! UI, CLI and MCP are thin adapters over `Session`. Architecture rule:
//! no business logic in `ui-shell`, `cli` or `mcp-server` — if two adapters
//! need the same thing, it belongs here. This guarantees feature parity
//! and that every mutation goes through: plan → validate → (preview) → commit → journal → event.

pub mod annotations;
pub mod bench;
pub mod building;
pub mod command;
pub mod components;
pub mod connection_auto;
pub mod detailing;
pub mod error;
pub mod ifc_import;
pub mod plugins;
pub mod report;
pub mod scripting;
pub mod section_props;
pub mod session;
pub mod sheets;
pub mod underlay_import;
pub mod wind;

// The deliverables and the environment live in their own crates (below this one); their
// modules keep the paths they had here.
pub use deliverables::{
    bar_checks, bars, bom, clash, drawings, export, model_solids, parts3d, schedule,
    section_outline,
};
pub use environment::{resolver, workspace};

pub use annotations::{
    AnchorInput, AnnotationView, LeaderInput, OffsetInput, ViewInput, annotation_text,
    annotation_views, resolve_view,
};
pub use command::{
    COMMANDS, Command, CommandSpec, DetailingPatch, GridLookInput, LoadCaseField, Nbr8681Patch,
    command_schema, grid_commands, grid_name, parse_spacing, sector_grid_commands,
};
pub use error::ApiError;
pub use session::{
    AgentMode, AnalysisJob, CommitOutcome, ElementView, Event, ExecContext, FinishedAnalysis,
    ModelSummary, Policy, Proposal, Session, SlabModel, SolverKind, pending_proposal_count,
    project_path, template_settings,
};
pub use sheets::{ContentInput, Orientation, SheetFields, SheetItemField};

// Re-exports so adapters don't depend on internal crates directly.
/// The slab extension with its whole-slab pressures per case (`{"G": Pa, "Q": Pa}`).
pub use analysis_engine::buckling;
pub use analysis_engine::dynamics;
pub use analysis_engine::grillage::LOADS_EXT as SLAB_LOADS_EXT;
pub use analysis_engine::{
    AnalysisResults, BaseSupport, MemberResult, NodeResult, PropertyResolver, Station,
    element_axes, member_axes, member_ends,
};
pub use concrete_domain;
pub use core_bim;
pub use deliverables;
pub use design_codes::{CheckResult, CheckStatus, CheckStep, StepUnit};
pub use environment;
pub use i18n;
pub use steel_domain;
