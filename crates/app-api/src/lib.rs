//! `app-api`: the **only** entry point for reading and changing the model.
//!
//! UI, CLI and MCP are thin adapters over `Session`. Architecture rule:
//! no business logic in `ui-shell`, `cli` or `mcp-server` — if two adapters
//! need the same thing, it belongs here. This guarantees feature parity
//! and that every mutation goes through: plan → validate → (preview) → commit → journal → event.

pub mod bar_checks;
pub mod bars;
pub mod bench;
pub mod bom;
pub mod building;
pub mod command;
pub mod components;
pub mod detailing;
pub mod drawings;
pub mod error;
pub mod export;
pub mod ifc_import;
pub mod model_solids;
pub mod parts3d;
pub mod plugins;
pub mod report;
pub mod resolver;
pub mod schedule;
pub mod scripting;
pub mod section_outline;
pub mod session;
pub mod workspace;

pub use command::{
    COMMANDS, Command, CommandSpec, DetailingPatch, LoadCaseField, Nbr8681Patch, command_schema,
    grid_commands, grid_name, parse_spacing,
};
pub use error::ApiError;
pub use session::{
    AgentMode, AnalysisJob, CommitOutcome, ElementView, Event, ExecContext, FinishedAnalysis,
    ModelSummary, Policy, Proposal, Session, SolverKind, pending_proposal_count, project_path,
    template_settings,
};

// Re-exports so adapters don't depend on internal crates directly.
/// The slab extension with its whole-slab pressures per case (`{"G": Pa, "Q": Pa}`).
pub use analysis_engine::grillage::LOADS_EXT as SLAB_LOADS_EXT;
pub use analysis_engine::{
    AnalysisResults, MemberResult, PropertyResolver, Station, element_axes, member_axes,
    member_ends,
};
pub use concrete_domain;
pub use core_bim;
pub use design_codes::{CheckResult, CheckStatus, CheckStep, StepUnit};
pub use i18n;
pub use steel_domain;
