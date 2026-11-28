use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{EntityKey, Id, Op};

/// Quem é responsável pela mudança.
///
/// Atenção: a identidade de agente vem do `clientInfo` MCP e é **autodeclarada** —
/// serve para atribuição/auditoria, não para autenticação.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Author {
    Human { user: String },
    Agent { model: String, session: String },
}

impl Author {
    pub fn is_agent(&self) -> bool {
        matches!(self, Author::Agent { .. })
    }
}

impl fmt::Display for Author {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Author::Human { user } => write!(f, "human:{user}"),
            Author::Agent { model, .. } => write!(f, "agent:{model}"),
        }
    }
}

/// Canal pelo qual a mudança entrou.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Gui,
    Cli,
    Mcp,
    Script,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TxKind {
    Normal,
    Undo { of: Id },
    Redo { of: Id },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TxMeta {
    pub id: Id,
    /// Quem aplicou (aprovou) a mudança.
    pub author: Author,
    /// Quem propôs, se diferente (ex.: agente propôs, humano aprovou).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_by: Option<Author>,
    pub origin: Origin,
    /// Intenção declarada em linguagem natural ("Lançar vigas do pavimento tipo").
    pub intent: String,
    pub timestamp_ms: u64,
    pub base_revision: u64,
    pub kind: TxKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transaction {
    pub meta: TxMeta,
    pub ops: Vec<Op>,
}

impl Transaction {
    pub fn touched(&self) -> Vec<EntityKey> {
        self.ops.iter().map(Op::key).collect()
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
