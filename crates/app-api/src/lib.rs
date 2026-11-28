//! `app-api`: a **única** porta de entrada para ler e mudar o modelo.
//!
//! UI, CLI e MCP são adaptadores finos sobre `Session`. Regra de arquitetura:
//! nenhuma lógica de negócio em `ui-shell`, `cli` ou `mcp-server` — se dois adaptadores
//! precisam da mesma coisa, ela pertence aqui. Isso garante paridade de funcionalidades
//! e que toda mutação passe por: planejar → validar → (preview) → commit → journal → evento.

pub mod command;
pub mod error;
pub mod report;
pub mod resolver;
pub mod session;

pub use command::{COMMANDS, Command, CommandSpec};
pub use error::ApiError;
pub use session::{
    AgentMode, CommitOutcome, ElementView, Event, ExecContext, ModelSummary, Policy, Proposal,
    Session, project_path,
};

// Reexports para adaptadores não dependerem de crates internos diretamente.
pub use analysis_engine::{AnalysisResults, MemberResult, PropertyResolver};
pub use concrete_domain;
pub use core_bim;
pub use design_codes::{CheckResult, CheckStatus};
pub use i18n;
pub use steel_domain;
