//! `ui-shell`: aplicativo gráfico `structurecraft` (egui + eframe/wgpu) e view-models
//! independentes de toolkit (testáveis sem GPU), como a busca do command palette.
//!
//! egui foi escolhido por ser imediato, multiplataforma e bom para painéis de engenharia, e é o
//! mesmo toolkit do ConstructCraft. Alternativas: Bevy (ECS pesado demais para CAD) ou
//! Slint/Tauri (bons para formulários, mais fracos em viewport).
//!
//! Regra: a UI só produz `app_api::Command` e consome `Session` + `Event`s. Nada de regra de
//! negócio aqui — é o que mantém paridade com CLI e MCP.

pub mod app;
pub mod viewport;

use app_api::i18n::Locale;
use app_api::{COMMANDS, CommandSpec};

#[derive(Debug, Clone)]
pub struct PaletteEntry {
    pub id: &'static str,
    pub title: String,
    pub mutating: bool,
}

/// Command palette (Ctrl+K / F2): busca por título localizado **e** sinônimos regionais,
/// para que "viga", "beam" ou "pilar" encontrem o mesmo comando em qualquer idioma.
pub fn palette_search(query: &str, locale: Locale) -> Vec<PaletteEntry> {
    let q = query.trim().to_lowercase();
    let matches = |c: &CommandSpec| {
        q.is_empty()
            || app_api::i18n::tr(locale, c.title_key, &[])
                .to_lowercase()
                .contains(&q)
            || c.aliases.iter().any(|a| a.contains(&q))
            || c.id.contains(&q)
    };
    COMMANDS
        .iter()
        .filter(|c| matches(c))
        .map(|c| PaletteEntry {
            id: c.id,
            title: app_api::i18n::tr(locale, c.title_key, &[]),
            mutating: c.mutating,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regional_aliases_find_same_command() {
        for q in ["viga", "pilar", "beam", "column", "lançar"] {
            let r = palette_search(q, Locale::PtBr);
            assert!(r.iter().any(|e| e.id == "create_member"), "query {q}");
        }
    }
}
