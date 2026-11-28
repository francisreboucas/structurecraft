//! `ui-shell`: por ora, apenas **view-models** independentes de toolkit (testáveis sem GPU).
//!
//! Decisão proposta para a Fase 2: `egui` + `wgpu` (imediato, multiplataforma, ótimo para
//! painéis de engenharia; viewport 3D próprio em wgpu). Alternativa: Bevy (ECS pesado demais
//! para CAD) ou Slint/Tauri (bom para formulários, mais fraco em viewport).
//!
//! Regra: a UI só produz `app_api::Command` e consome `Session` + `Event`s. Nada de regra de
//! negócio aqui — é o que mantém paridade com CLI e MCP.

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
