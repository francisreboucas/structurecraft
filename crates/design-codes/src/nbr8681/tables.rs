//! The partial factors γ and the combination factors ψ of ABNT NBR 8681:2025 (RFC 0007, §3),
//! chosen per load case from its nature, its category, its overrides and the project settings.
//!
//! - γ of permanent actions: Table 1 (considered separately), Table 2 (grouped) and Table 3
//!   (indirect actions and prestressing);
//! - γ of variable actions: Table 4 (considered separately) and Table 5 (grouped);
//! - ψ0, ψ1, ψ2: Table 6.
//!
//! Load cases without a category keep the factors of the MVP, which are those of NBR 6118
//! Table 11.1 (NBR 8681 5.1.4 lets the material standards set their own): γ = 1.4
//! unfavourable and 1.0 favourable in normal combinations, 1.3 / 1.2 (permanent) and 1.2 / 1.0
//! (variable) in special and exceptional ones; ψ0/ψ1/ψ2 = 0.7/0.4/0.3, wind 0.6/0.3/0. With
//! the default settings (actions considered separately, wind at 1.4 from Table 4) a model
//! without categories gives the combinations it always had.

use core_bim::{Approach, LoadCase, LoadCategory, LoadNature, Nbr8681Settings};

/// Type of an ultimate combination (NBR 8681 5.1.3): normal, special or construction,
/// exceptional. Indexes the columns of the tables below.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Normal = 0,
    Special = 1,
    Exceptional = 2,
}

/// A factor and whether it comes from a per-case override (marked `*` in the name).
pub type Factor = (f64, bool);

/// The factors of cases without a category: NBR 6118 Table 11.1.
const UNCATEGORIZED_G: [f64; 3] = [1.4, 1.3, 1.2];
const UNCATEGORIZED_Q: [f64; 3] = [1.4, 1.2, 1.0];
const UNCATEGORIZED_FAV: f64 = 1.0;
const UNCATEGORIZED_PSI: [f64; 3] = [0.7, 0.4, 0.3];

/// Table 1, unfavourable γg per row, [normal, special or construction, exceptional]. The
/// favourable value is 1.0 for every row.
const STEEL_AND_EQUIPMENT: [f64; 3] = [1.25, 1.15, 1.10];
const PRECAST_TIMBER_INDUSTRIALIZED: [f64; 3] = [1.30, 1.20, 1.15];
const CAST: [f64; 3] = [1.35, 1.25, 1.15];
const INDUSTRIALIZED_IN_SITU: [f64; 3] = [1.40, 1.30, 1.20];
const GENERAL: [f64; 3] = [1.50, 1.40, 1.30];
/// Table 2, grouped permanent actions (favourable 1.0).
const GROUPED_G: [f64; 3] = [1.35, 1.25, 1.15];
/// Table 3: indirect actions (settlements, shrinkage) and prestressing, unfavourable and
/// favourable.
const INDIRECT: [f64; 3] = [1.2, 1.2, 0.0];
const INDIRECT_FAV: [f64; 3] = [0.0, 0.0, 0.0];
const PRESTRESS: [f64; 3] = [1.2, 1.2, 1.2];
const PRESTRESS_FAV: [f64; 3] = [0.9, 0.9, 0.9];
const FAVOURABLE: f64 = 1.0;

/// Table 4, variable actions considered separately.
const TRUNCATED: [f64; 3] = [1.2, 1.1, 1.0];
const TEMPERATURE: [f64; 3] = [1.2, 1.0, 1.0];
const WIND: [f64; 3] = [1.4, 1.2, 1.0];
const VARIABLE_GENERAL: [f64; 3] = [1.5, 1.3, 1.0];
/// Table 5, grouped variable actions.
const GROUPED_Q: [f64; 3] = [1.5, 1.3, 1.0];

/// Table 6: ψ0, ψ1, ψ2 of a variable category (None: no row in the table).
fn psi_row(c: LoadCategory) -> Option<[f64; 3]> {
    use LoadCategory::*;
    Some(match c {
        Residential => [0.5, 0.4, 0.3],
        Commercial => [0.7, 0.6, 0.4],
        Storage => [0.8, 0.7, 0.6],
        Temperature => [0.6, 0.5, 0.3],
        // note d: silos and reservoirs
        SiloReservoir => [1.0, 1.0, 1.0],
        Footbridge => [0.6, 0.4, 0.3],
        RoadBridge => [0.7, 0.5, 0.3],
        RailBridge => [1.0, 1.0, 0.6],
        CraneRunway => [1.0, 0.8, 0.5],
        _ => return None,
    })
}

/// Table 6, wind.
const WIND_PSI: [f64; 3] = [0.6, 0.3, 0.0];

/// Unfavourable γ of a permanent case. A `gamma` override applies to every combination type.
pub fn gamma_g(c: &LoadCase, k: Kind, s: &Nbr8681Settings) -> Factor {
    if let Some(g) = c.gamma {
        return (g, true);
    }
    use LoadCategory::*;
    let row = match c.category {
        None => UNCATEGORIZED_G,
        // Table 5 note: indirect actions and prestressing keep Table 3 with grouped actions
        Some(Indirect) => INDIRECT,
        Some(Prestress) => PRESTRESS,
        Some(_) if s.approach == Approach::Grouped => GROUPED_G,
        Some(SelfWeightSteel | Equipment) => STEEL_AND_EQUIPMENT,
        Some(SelfWeightPrecast | SelfWeightTimber | Industrialized) => {
            PRECAST_TIMBER_INDUSTRIALIZED
        }
        Some(SelfWeightCast) => CAST,
        Some(IndustrializedInSitu) => INDUSTRIALIZED_IN_SITU,
        Some(_) => GENERAL,
    };
    (row[k as usize], false)
}

/// Favourable γ of a permanent case: 1.0 (Tables 1 and 2); 0 for indirect actions and 0.9 for
/// prestressing (Table 3).
pub fn gamma_g_fav(c: &LoadCase, k: Kind) -> Factor {
    if let Some(g) = c.gamma_fav {
        return (g, true);
    }
    match c.category {
        None => (UNCATEGORIZED_FAV, false),
        Some(LoadCategory::Indirect) => (INDIRECT_FAV[k as usize], false),
        Some(LoadCategory::Prestress) => (PRESTRESS_FAV[k as usize], false),
        Some(_) => (FAVOURABLE, false),
    }
}

/// γ of a variable (or wind) case. A `gamma` override applies to every combination type.
pub fn gamma_q(c: &LoadCase, k: Kind, s: &Nbr8681Settings) -> Factor {
    if let Some(g) = c.gamma {
        return (g, true);
    }
    use LoadCategory::*;
    let grouped = s.approach == Approach::Grouped;
    let row = if c.nature == LoadNature::Wind {
        if grouped { GROUPED_Q } else { WIND }
    } else {
        match c.category {
            None => UNCATEGORIZED_Q,
            // Table 5 note: temperature keeps Table 4 with grouped actions too
            Some(Temperature) => TEMPERATURE,
            Some(_) if grouped => GROUPED_Q,
            Some(Truncated | SiloReservoir) => TRUNCATED,
            Some(_) => VARIABLE_GENERAL,
        }
    };
    (row[k as usize], false)
}

/// ψ0 (`i` = 0), ψ1 (1) or ψ2 (2) of a variable or wind case.
pub fn psi(c: &LoadCase, i: usize) -> Factor {
    if let Some(v) = [c.psi0, c.psi1, c.psi2][i] {
        return (v, true);
    }
    let row = if c.nature == LoadNature::Wind {
        WIND_PSI
    } else {
        c.category.and_then(psi_row).unwrap_or(UNCATEGORIZED_PSI)
    };
    (row[i], false)
}

/// A permanent or variable case without a category that takes at least one MVP factor.
pub fn uses_mvp_factors(c: &LoadCase) -> bool {
    if c.category.is_some() {
        return false;
    }
    match c.nature {
        LoadNature::Permanent => c.gamma.is_none() || c.gamma_fav.is_none(),
        LoadNature::Variable => {
            c.gamma.is_none() || c.psi0.is_none() || c.psi1.is_none() || c.psi2.is_none()
        }
        LoadNature::Wind | LoadNature::Accidental => false,
    }
}

/// A categorized variable case whose category has no row in Table 6 (truncated, construction)
/// and that takes at least one ψ of the MVP.
pub fn psi_not_tabulated(c: &LoadCase) -> bool {
    c.nature == LoadNature::Variable
        && c.category.is_some_and(|k| psi_row(k).is_none())
        && (c.psi0.is_none() || c.psi1.is_none() || c.psi2.is_none())
}
