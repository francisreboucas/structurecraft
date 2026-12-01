//! The partial factors γ and the combination factors ψ of ABNT NBR 8681 (RFC 0007, §3),
//! chosen per load case from its nature, its category, its overrides and the project settings.
//!
//! - γ of permanent actions: Table 1 (considered separately), Table 2 (grouped) and Table 3
//!   (indirect actions);
//! - γ of variable actions: Table 4 (considered separately) and Table 5 (grouped);
//! - ψ0, ψ1, ψ2: Table 6.
//!
//! Load cases without a category keep the factors of the MVP (γ = 1.4 unfavourable and 1.0
//! favourable in normal combinations; ψ0/ψ1/ψ2 = 0.7/0.4/0.3, wind 0.6/0.3/0), so a model
//! without categories gives the combinations it always had. Their special and exceptional
//! factors, which the MVP never had, are the grouped values of a type 2 building, the column
//! whose normal value is that 1.4.

use core_bim::{Approach, LoadCase, LoadCategory, LoadNature, Nbr8681Settings, StructureType};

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

/// The MVP factors of cases without a category, normal combinations.
const MVP_GAMMA: f64 = 1.4;
const MVP_GAMMA_FAV: f64 = 1.0;
const MVP_PSI: [f64; 3] = [0.7, 0.4, 0.3];

/// Table 1, unfavourable γg per row, [normal, special or construction, exceptional]. The
/// favourable value is 1.0 for every row.
const STEEL: [f64; 3] = [1.25, 1.15, 1.10];
const PRECAST: [f64; 3] = [1.30, 1.20, 1.15];
const CAST: [f64; 3] = [1.35, 1.25, 1.15];
const INDUSTRIALIZED: [f64; 3] = [1.35, 1.25, 1.15];
const INDUSTRIALIZED_IN_SITU: [f64; 3] = [1.40, 1.30, 1.20];
const GENERAL: [f64; 3] = [1.50, 1.40, 1.30];
/// Table 2, grouped permanent actions: large bridges, type 1, type 2 (favourable 1.0).
const GROUPED_LARGE_BRIDGE: [f64; 3] = [1.30, 1.20, 1.10];
const GROUPED_TYPE1: [f64; 3] = [1.35, 1.25, 1.15];
const GROUPED_TYPE2: [f64; 3] = [1.40, 1.30, 1.20];
/// Table 3, indirect actions: unfavourable and favourable.
const INDIRECT: [f64; 3] = [1.2, 1.2, 0.0];
const INDIRECT_FAV: [f64; 3] = [0.0, 0.0, 0.0];
const FAVOURABLE: f64 = 1.0;

/// Table 4, variable actions considered separately.
const TRUNCATED: [f64; 3] = [1.2, 1.1, 1.0];
const TEMPERATURE: [f64; 3] = [1.2, 1.0, 1.0];
const WIND: [f64; 3] = [1.4, 1.2, 1.0];
const VARIABLE_GENERAL: [f64; 3] = [1.5, 1.3, 1.0];
/// Table 5, grouped variable actions: bridges and type 1 buildings, type 2 buildings.
const GROUPED_Q_TYPE1: [f64; 3] = [1.5, 1.3, 1.0];
const GROUPED_Q_TYPE2: [f64; 3] = [1.4, 1.2, 1.0];

/// Table 6: ψ0, ψ1, ψ2 of a variable category (None: no row in the table).
fn psi_row(c: LoadCategory) -> Option<[f64; 3]> {
    use LoadCategory::*;
    Some(match c {
        Residential => [0.5, 0.4, 0.3],
        Commercial => [0.7, 0.6, 0.4],
        Storage => [0.8, 0.7, 0.6],
        Temperature => [0.6, 0.5, 0.3],
        Footbridge => [0.6, 0.4, 0.3],
        RoadBridge => [0.7, 0.5, 0.3],
        RailBridge => [0.8, 0.7, 0.5],
        RailBridgeSpecialized => [1.0, 1.0, 0.6],
        CraneRunway => [1.0, 0.8, 0.5],
        _ => return None,
    })
}

/// Table 6, wind.
const WIND_PSI: [f64; 3] = [0.6, 0.3, 0.0];

fn grouped_permanent(s: &Nbr8681Settings) -> [f64; 3] {
    match s.structure {
        StructureType::LargeBridge => GROUPED_LARGE_BRIDGE,
        StructureType::Type1 => GROUPED_TYPE1,
        StructureType::Type2 => GROUPED_TYPE2,
    }
}

fn grouped_variable(s: &Nbr8681Settings) -> [f64; 3] {
    match s.structure {
        StructureType::LargeBridge | StructureType::Type1 => GROUPED_Q_TYPE1,
        StructureType::Type2 => GROUPED_Q_TYPE2,
    }
}

/// Unfavourable γ of a permanent case. The `gamma` override is the γ of normal combinations.
pub fn gamma_g(c: &LoadCase, k: Kind, s: &Nbr8681Settings) -> Factor {
    if k == Kind::Normal
        && let Some(g) = c.gamma
    {
        return (g, true);
    }
    use LoadCategory::*;
    let row = match c.category {
        None => {
            if k == Kind::Normal {
                return (MVP_GAMMA, false);
            }
            GROUPED_TYPE2
        }
        // Table 5 note 1: indirect actions keep Table 3 with grouped actions too
        Some(Indirect) => INDIRECT,
        Some(_) if s.approach == Approach::Grouped => grouped_permanent(s),
        Some(SelfWeightSteel) => STEEL,
        Some(SelfWeightPrecast) => PRECAST,
        Some(SelfWeightCast) => CAST,
        Some(Industrialized) => INDUSTRIALIZED,
        Some(IndustrializedInSitu) => INDUSTRIALIZED_IN_SITU,
        Some(_) => GENERAL,
    };
    (row[k as usize], false)
}

/// Favourable γ of a permanent case: 1.0 (Tables 1 and 2), 0 for indirect actions (Table 3).
pub fn gamma_g_fav(c: &LoadCase, k: Kind) -> Factor {
    if let Some(g) = c.gamma_fav {
        return (g, true);
    }
    match c.category {
        None => (MVP_GAMMA_FAV, false),
        Some(LoadCategory::Indirect) => (INDIRECT_FAV[k as usize], false),
        Some(_) => (FAVOURABLE, false),
    }
}

/// γ of a variable (or wind) case. The `gamma` override is the γ of normal combinations.
pub fn gamma_q(c: &LoadCase, k: Kind, s: &Nbr8681Settings) -> Factor {
    if k == Kind::Normal
        && let Some(g) = c.gamma
    {
        return (g, true);
    }
    use LoadCategory::*;
    let row = if c.nature == LoadNature::Wind {
        if s.approach == Approach::Grouped {
            grouped_variable(s)
        } else {
            WIND
        }
    } else {
        match c.category {
            None => {
                if k == Kind::Normal {
                    return (MVP_GAMMA, false);
                }
                GROUPED_Q_TYPE2
            }
            // Table 5 note 1: temperature keeps Table 4 with grouped actions too
            Some(Temperature) => TEMPERATURE,
            Some(_) if s.approach == Approach::Grouped => grouped_variable(s),
            Some(Truncated) => TRUNCATED,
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
        c.category.and_then(psi_row).unwrap_or(MVP_PSI)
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
