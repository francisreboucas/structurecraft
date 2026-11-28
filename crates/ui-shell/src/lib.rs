//! `ui-shell`: the `structurecraft` desktop app (egui + eframe/wgpu) and toolkit-independent
//! view-models (testable without a GPU), such as the command palette search.
//!
//! egui was chosen because it is immediate-mode, cross-platform and good for engineering panels,
//! and it is the same toolkit as ConstructCraft. Alternatives: Bevy (ECS is too heavy for CAD) or
//! Slint/Tauri (good for forms, weaker for viewports).
//!
//! Rule: the UI only produces `app_api::Command`s and consumes `Session` + `Event`s. No business
//! logic here — that is what keeps parity with the CLI and MCP.

pub mod app;
pub mod icons;
pub mod ribbon;
pub mod view2d;
pub mod viewport;

use app_api::i18n::Locale;
use app_api::{COMMANDS, CommandSpec};

#[derive(Debug, Clone)]
pub struct PaletteEntry {
    pub id: &'static str,
    pub title: String,
    pub mutating: bool,
}

/// Command palette (Ctrl+K / F2): searches by localized title **and** regional synonyms,
/// so that "viga", "beam" or "pilar" find the same command in any language.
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
