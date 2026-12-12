//! Regional workspaces. Structural engineering is regulated locally: Brazil works with ABNT
//! standards, the United States with ASCE/AISC/ACI and US customary units, Europe with the
//! Eurocodes, India with the IS codes, and so on. A workspace bundles what changes from region
//! to region: design codes, load combination rules, units, materials, section catalogs and
//! naming conventions. The project file stores its workspace and the app loads it.
//!
//! Adding a region: add a `Workspace` here, register its design codes in `Session`, and add
//! its `ui.ws.<id>.*` strings to every locale. Codes that are not implemented yet are listed in
//! `planned`, so the app says so instead of checking against the wrong standard.

use core_bim::{Combination, CombinationSettings, LoadCase};
use design_codes::{combinations, nbr8681};
use i18n::UnitSystem;
use serde::Serialize;
use steel_domain::fasteners::BoltSystem;
use steel_domain::holes::HoleCode;

#[derive(Debug, Clone, Serialize)]
pub struct Workspace {
    pub id: &'static str,
    /// i18n keys of the name and the one-line description.
    pub name_key: &'static str,
    pub description_key: &'static str,
    /// Default units of the region.
    pub units: UnitSystem,
    /// Locale suggested for new projects.
    pub locale: &'static str,
    /// Design code ids available in this workspace (registered in `Session`).
    pub codes: &'static [&'static str],
    /// Codes of the region not implemented yet (shown to the user).
    pub planned: &'static [&'static str],
    /// Load combination standard, for display.
    pub combinations_name: &'static str,
    /// The load combinations of the cases under the project's settings (RFC 0007).
    #[serde(skip)]
    pub combine: fn(&[LoadCase], &CombinationSettings) -> Vec<Combination>,
    /// i18n keys (`note.*`) of the simplifications behind those combinations.
    #[serde(skip)]
    pub combination_notes: fn(&[LoadCase], &CombinationSettings) -> Vec<&'static str>,
    pub steel_grades: &'static [&'static str],
    pub concrete_classes: &'static [&'static str],
    /// Prefixes of the section catalog shown ("W", "IPE", "HE").
    pub profile_prefixes: &'static [&'static str],
    /// Mark prefixes for beams, columns and braces.
    pub marks: [&'static str; 3],
    /// Id of the series of commercial plate thicknesses (`catalogs/plates-*.toml`).
    pub plate_series: &'static str,
    /// Id of the series of bolts and anchor rods (`catalogs/bolts-*.toml`).
    pub bolt_series: &'static str,
    /// Whose table gives the bolt holes (RFC 0010).
    pub holes: HoleCode,
    /// The bolt system new connections default to (RFC 0010 §1): inch in Brazil (civil
    /// construction) and the United States, metric in Europe and India. A project can change
    /// it (`set_detailing_settings`).
    pub bolt_system: BoltSystem,
    /// Id of the panel series (cladding) of the region.
    pub panel_series: &'static str,
    /// Reinforcing steel the region's concrete code assumes (the bars' grade in exports).
    pub rebar_grade: &'static str,
}

// The settings are NBR 8681 settings: the other rule sets ignore them.
fn nbr(c: &[LoadCase], s: &CombinationSettings) -> Vec<Combination> {
    nbr8681::combinations(c, &s.nbr8681)
}
fn nbr_notes(c: &[LoadCase], s: &CombinationSettings) -> Vec<&'static str> {
    nbr8681::notes(c, &s.nbr8681)
}
fn no_notes(_: &[LoadCase], _: &CombinationSettings) -> Vec<&'static str> {
    vec![]
}
fn asce7(c: &[LoadCase], _: &CombinationSettings) -> Vec<Combination> {
    combinations::combinations(c, &combinations::ASCE7_LRFD)
}
fn en1990(c: &[LoadCase], _: &CombinationSettings) -> Vec<Combination> {
    combinations::combinations(c, &combinations::EN1990)
}
fn is875(c: &[LoadCase], _: &CombinationSettings) -> Vec<Combination> {
    combinations::combinations(c, &combinations::IS875)
}

pub const WORKSPACES: &[Workspace] = &[
    Workspace {
        id: "br-abnt",
        name_key: "ui.ws.br.name",
        description_key: "ui.ws.br.desc",
        units: UnitSystem::SiKn,
        locale: "pt-BR",
        codes: &["nbr8800:2008", "nbr6118:2023"],
        planned: &["NBR 14762", "NBR 7190", "NBR 6122"],
        combinations_name: "ABNT NBR 8681",
        combine: nbr,
        combination_notes: nbr_notes,
        steel_grades: &["A572-50", "A36", "AR350"],
        concrete_classes: &["C20", "C25", "C30", "C35", "C40", "C45", "C50"],
        profile_prefixes: &["W", "HP", "CVS", "CS", "VS", "CE", "CVE", "VE", "I"],
        marks: ["V", "P", "CV"],
        plate_series: "br",
        bolt_series: "br",
        bolt_system: BoltSystem::Inch,
        holes: HoleCode::Nbr8800,
        panel_series: "br",
        rebar_grade: "CA-50",
    },
    Workspace {
        id: "us",
        name_key: "ui.ws.us.name",
        description_key: "ui.ws.us.desc",
        units: UnitSystem::Imperial,
        locale: "en-US",
        codes: &["aisc360:2022", "aci318:2019"],
        planned: &["ACI 318 slender columns", "ASCE 7 wind and seismic"],
        combinations_name: "ASCE 7-22 (LRFD)",
        combine: asce7,
        combination_notes: no_notes,
        steel_grades: &["A992", "A572-50", "A36"],
        concrete_classes: &["C21", "C28", "C35", "C42"],
        profile_prefixes: &["W"],
        marks: ["B", "C", "BR"],
        plate_series: "us",
        bolt_series: "us",
        bolt_system: BoltSystem::Inch,
        holes: HoleCode::Aisc360,
        panel_series: "intl",
        rebar_grade: "Grade 60",
    },
    Workspace {
        id: "eu",
        name_key: "ui.ws.eu.name",
        description_key: "ui.ws.eu.desc",
        units: UnitSystem::SiKn,
        locale: "en-US",
        codes: &["en1993-1-1:2005", "en1992-1-1:2004"],
        planned: &["EN 1991 actions", "EN 1997 foundations"],
        combinations_name: "EN 1990 (6.10)",
        combine: en1990,
        combination_notes: no_notes,
        steel_grades: &["S355", "S275", "S235"],
        concrete_classes: &[
            "C20/25", "C25/30", "C30/37", "C35/45", "C40/50", "C45/55", "C50/60",
        ],
        profile_prefixes: &["IPE", "HEA", "HEB"],
        marks: ["B", "C", "BR"],
        plate_series: "eu",
        bolt_series: "eu",
        bolt_system: BoltSystem::Metric,
        holes: HoleCode::En1090,
        panel_series: "intl",
        rebar_grade: "B500",
    },
    Workspace {
        id: "in",
        name_key: "ui.ws.in.name",
        description_key: "ui.ws.in.desc",
        units: UnitSystem::SiKn,
        locale: "en-US",
        codes: &["is800:2007", "is456:2000"],
        planned: &["IS 1893 seismic", "IS 875 (Part 3) wind"],
        combinations_name: "IS 875 (Part 5) / IS 456",
        combine: is875,
        combination_notes: no_notes,
        steel_grades: &["E250", "E350"],
        concrete_classes: &["M20", "M25", "M30", "M35", "M40"],
        profile_prefixes: &["ISMB", "W"],
        marks: ["B", "C", "BR"],
        plate_series: "in",
        bolt_series: "in",
        bolt_system: BoltSystem::Metric,
        holes: HoleCode::En1090,
        panel_series: "intl",
        rebar_grade: "Fe 500",
    },
];

/// The workspace with `id`, or the default (Brazil) for unknown ids so old or foreign files
/// still open; [`find`] tells them apart.
pub fn workspace(id: &str) -> &'static Workspace {
    find(id).unwrap_or(&WORKSPACES[0])
}

pub fn find(id: &str) -> Option<&'static Workspace> {
    WORKSPACES.iter().find(|w| w.id.eq_ignore_ascii_case(id))
}

/// The parametric section families (RFC 0003) for discovery (MCP `list_catalog`, `stcad
/// catalog`): parameters in metres, the limits checked and an example section.
pub fn parametric_families() -> serde_json::Value {
    serde_json::json!([
        {"family": "welded_i", "prefix": "PS", "params": ["d", "bf", "tw", "tf"],
         "meaning": "doubly symmetric welded I: depth, flange width, web and flange thickness",
         "limits": "2·tf < d, tw < bf", "checked": true,
         "example": {"type": "parametric", "family": "welded_i", "d": 0.5, "bf": 0.25, "tw": 0.008, "tf": 0.016}},
        {"family": "rhs", "prefix": "RHS", "params": ["h", "b", "t"],
         "meaning": "rectangular hollow section (sharp corners): height, width, wall",
         "limits": "2·t < min(h, b)", "checked": false,
         "example": {"type": "parametric", "family": "rhs", "h": 0.2, "b": 0.1, "t": 0.008}},
        {"family": "chs", "prefix": "CHS", "params": ["d", "t"],
         "meaning": "circular hollow section: outside diameter, wall",
         "limits": "2·t < d", "checked": false,
         "example": {"type": "parametric", "family": "chs", "d": 0.1683, "t": 0.0064}},
        {"family": "flat_bar", "prefix": "FB", "params": ["b", "t"],
         "meaning": "flat bar: width (the depth at rotation 0) and thickness",
         "limits": "positive", "checked": false,
         "example": {"type": "parametric", "family": "flat_bar", "b": 0.1, "t": 0.0125}},
        {"family": "round_bar", "prefix": "RB", "params": ["d"],
         "meaning": "solid round bar: diameter",
         "limits": "positive", "checked": false,
         "example": {"type": "parametric", "family": "round_bar", "d": 0.025}}
    ])
}

/// A plate catalog for discovery: each structural plate with its physical parameters.
pub fn plate_series_info(id: &str) -> Option<serde_json::Value> {
    let s = steel_domain::catalog::plate_series(id)?;
    let plates: Vec<_> = s
        .plates()
        .iter()
        .map(|p| {
            serde_json::json!({
                "designation": p.designation,
                "t_mm": p.t,
                "mass_kg_m2": p.mass_per_m2(),
                "tolerance_mm": p.tolerance,
                "widths_mm": p.widths,
                "lengths_mm": p.lengths,
                "grades": p.grades,
            })
        })
        .collect();
    Some(serde_json::json!({
        "id": s.id(),
        "name": s.name(),
        "source": s.source(),
        "status": s.status(),
        "plates": plates,
    }))
}

/// A bolt series for discovery: each bolt or anchor rod with its fub and diameters.
pub fn bolt_series_info(id: &str) -> Option<serde_json::Value> {
    let s = steel_domain::catalog::bolt_series(id)?;
    let grades: Vec<_> = s
        .grades()
        .iter()
        .map(|g| {
            serde_json::json!({
                "standard": g.standard,
                "use": if g.anchor { "anchor" } else { "bolt" },
                "fub_mpa": g.fub,
                "diameters_mm": g.diameters,
                "labels": g.diameters().iter().map(|d| g.label(*d)).collect::<Vec<_>>(),
            })
        })
        .collect();
    Some(serde_json::json!({
        "id": s.id(),
        "name": s.name(),
        "source": s.source(),
        "status": s.status(),
        "bolts": grades,
    }))
}

impl Workspace {
    pub fn profiles(&self) -> Vec<&'static str> {
        steel_domain::catalog::designations_with(self.profile_prefixes)
    }

    /// The workspace's series of commercial plate thicknesses.
    pub fn plates(&self) -> Option<steel_domain::catalog::PlateSeries> {
        steel_domain::catalog::plate_series(self.plate_series)
    }

    /// The workspace's bolts and anchor rods.
    pub fn bolts(&self) -> Option<steel_domain::catalog::BoltSeries> {
        steel_domain::catalog::bolt_series(self.bolt_series)
    }

    /// The workspace's cladding panels.
    pub fn panels(&self) -> Option<steel_domain::catalog::PanelSeries> {
        steel_domain::catalog::panel_series(self.panel_series)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_data_is_consistent() {
        for w in WORKSPACES {
            for g in w.steel_grades {
                assert!(
                    steel_domain::material::grade(g).is_some(),
                    "{} grade {g}",
                    w.id
                );
            }
            for c in w.concrete_classes {
                assert!(
                    concrete_domain::material::grade(c).is_some(),
                    "{} class {c}",
                    w.id
                );
            }
            assert!(!w.profiles().is_empty(), "{} has no profiles", w.id);
            assert!(w.plates().is_some(), "{} has no plate series", w.id);
            assert!(w.bolts().is_some(), "{} has no bolt series", w.id);
            let cases = core_bim::Model::new("t", "en-US")
                .load_cases
                .into_values()
                .collect::<Vec<_>>();
            assert!((w.combine)(&cases, &CombinationSettings::default()).len() >= 2);
            for k in [w.name_key, w.description_key] {
                for l in i18n::Locale::ALL {
                    assert_ne!(i18n::tr(l, k, &[]), k, "missing {k}");
                }
            }
        }
        assert_eq!(workspace("nope").id, "br-abnt");
    }
}
