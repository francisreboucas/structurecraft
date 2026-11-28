//! Comandos de domínio: o **contrato público de mutação**.
//!
//! O mesmo JSON serve para CLI (`scraft apply model.scjson cmds.json`), MCP
//! (`propose_changes`) e UI (o palette gera `Command`s). Unidades: SI (m, N/m).
//! Referências a elementos aceitam UUID, prefixo de UUID ou marca ("V101") — inclusive
//! elementos criados anteriormente **no mesmo lote**.

use core_bim::{MemberKind, SectionRef};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    CreateLevel {
        name: String,
        elevation: f64,
    },
    CreateMember {
        kind: MemberKind,
        start: [f64; 3],
        end: [f64; 3],
        /// "A572-50", "A36", "C30"…  A família (aço/concreto) é inferida.
        material: String,
        section: SectionRef,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        level: Option<String>,
    },
    SetSection {
        element: String,
        section: SectionRef,
    },
    Rename {
        element: String,
        name: String,
    },
    DeleteElement {
        element: String,
    },
    /// Carga linear no sentido da gravidade (N/m).
    AddMemberLoad {
        element: String,
        case: String,
        q: f64,
    },
    /// Dados de domínio namespaced (ex.: "concrete.reinforcement").
    SetExtension {
        element: String,
        key: String,
        value: serde_json::Value,
    },
}

impl Command {
    pub fn op_name(&self) -> &'static str {
        match self {
            Command::CreateLevel { .. } => "create_level",
            Command::CreateMember { .. } => "create_member",
            Command::SetSection { .. } => "set_section",
            Command::Rename { .. } => "rename",
            Command::DeleteElement { .. } => "delete_element",
            Command::AddMemberLoad { .. } => "add_member_load",
            Command::SetExtension { .. } => "set_extension",
        }
    }
}

/// Metadados de comando para command palette (UI), `--help` (CLI) e descoberta (MCP).
#[derive(Debug, Clone, Copy, Serialize)]
pub struct CommandSpec {
    pub id: &'static str,
    /// Chave i18n do título.
    pub title_key: &'static str,
    pub mutating: bool,
    /// Sinônimos para busca (multilíngue, jargão regional: "viga", "pilar", "beam", "column").
    pub aliases: &'static [&'static str],
}

pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "create_level",
        title_key: "cmd.create_level",
        mutating: true,
        aliases: &["pavimento", "nível", "storey", "level", "floor"],
    },
    CommandSpec {
        id: "create_member",
        title_key: "cmd.create_member",
        mutating: true,
        aliases: &[
            "viga", "pilar", "diagonal", "barra", "beam", "column", "brace", "member",
        ],
    },
    CommandSpec {
        id: "set_section",
        title_key: "cmd.set_section",
        mutating: true,
        aliases: &["perfil", "seção", "section", "profile"],
    },
    CommandSpec {
        id: "rename",
        title_key: "cmd.rename",
        mutating: true,
        aliases: &["marca", "nome", "mark", "name"],
    },
    CommandSpec {
        id: "delete_element",
        title_key: "cmd.delete_element",
        mutating: true,
        aliases: &["apagar", "excluir", "delete", "remove"],
    },
    CommandSpec {
        id: "add_member_load",
        title_key: "cmd.add_member_load",
        mutating: true,
        aliases: &["carga", "carregamento", "load"],
    },
    CommandSpec {
        id: "set_extension",
        title_key: "cmd.set_extension",
        mutating: true,
        aliases: &["armadura", "ferragem", "rebar", "reinforcement"],
    },
    CommandSpec {
        id: "analyze",
        title_key: "cmd.analyze",
        mutating: false,
        aliases: &["análise", "calcular", "processar", "analysis", "solve"],
    },
    CommandSpec {
        id: "check",
        title_key: "cmd.check",
        mutating: false,
        aliases: &["verificar", "dimensionar", "norma", "design", "code check"],
    },
    CommandSpec {
        id: "validate",
        title_key: "cmd.validate",
        mutating: false,
        aliases: &["consistência", "validar", "consistency"],
    },
    CommandSpec {
        id: "undo",
        title_key: "cmd.undo",
        mutating: true,
        aliases: &["desfazer"],
    },
    CommandSpec {
        id: "redo",
        title_key: "cmd.redo",
        mutating: true,
        aliases: &["refazer"],
    },
];
