//! The partial factors γ and the combination factors ψ of ABNT NBR 8681:2025 (RFC 0007, §3),
//! chosen per load case from its nature, its category, its overrides and the project settings.
//!
//! - γ of permanent actions: Table 1 (considered separately), Table 2 (grouped) and Table 3
//!   (indirect actions and prestressing);
//! - γ of variable actions: Table 4 (considered separately) and Table 5 (grouped);
//! - ψ0, ψ1, ψ2: Table 6.
//!
//! Load cases without a category keep the factors of the MVP, which are those of NBR 6118
//! Table 11.1 (NBR 8681 5.1.4 lets the material standards set their own). With the default
//! settings (actions considered separately, wind from Table 4) a model without categories
//! gives the combinations it always had.
//!
//! The numbers are data of the environment (RFC 0014): [`Tables`], read from its
//! `combinations.toml`. What stays here is the choice of a row by nature, category, override
//! and setting.

use std::collections::BTreeMap;

use core_bim::{Approach, LoadCase, LoadCategory, LoadNature, Nbr8681Settings};
use serde::Deserialize;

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

/// Three factors, one per combination type: [normal, special or construction, exceptional].
pub type Row = [f64; 3];

/// The tables of NBR 8681 as an environment gives them (`combinations.toml`, `[nbr8681]`).
/// Which row a load case takes stays in this module; the numbers are data.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tables {
    /// Cases without a category: NBR 6118 Table 11.1 (NBR 8681 5.1.4).
    pub uncategorized: Uncategorized,
    /// Tables 1 to 3.
    pub permanent: Permanent,
    /// Tables 4 and 5.
    pub variable: Variable,
    /// Table 6: ψ0, ψ1, ψ2 of each variable category that has a row (keyed by the category's
    /// id, `residential`, `commercial`…), and of wind.
    pub psi: BTreeMap<String, Row>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Uncategorized {
    pub permanent: Row,
    pub variable: Row,
    pub favourable: f64,
    pub psi: Row,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permanent {
    /// Table 1, unfavourable γg per row.
    pub steel_and_equipment: Row,
    pub precast_timber_industrialized: Row,
    pub cast: Row,
    pub industrialized_in_situ: Row,
    pub general: Row,
    /// Table 2, grouped permanent actions.
    pub grouped: Row,
    /// Favourable γg of Tables 1 and 2.
    pub favourable: f64,
    /// Table 3: indirect actions and prestressing, unfavourable and favourable.
    pub indirect: Row,
    pub indirect_favourable: Row,
    pub prestress: Row,
    pub prestress_favourable: Row,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variable {
    /// Table 4, considered separately.
    pub truncated: Row,
    pub temperature: Row,
    pub wind: Row,
    pub general: Row,
    /// Table 5, grouped.
    pub grouped: Row,
}

impl Tables {
    /// Table 6 row of a variable category (None: no row in the table).
    fn psi_row(&self, c: LoadCategory) -> Option<Row> {
        let id = serde_json::to_value(c).ok()?;
        self.psi.get(id.as_str()?).copied()
    }

    fn wind_psi(&self) -> Row {
        self.psi
            .get("wind")
            .copied()
            .unwrap_or(self.uncategorized.psi)
    }

    /// Checks the tables: every factor finite and not negative, ψ rows known.
    pub fn check(&self) -> Result<(), String> {
        let rows = [
            self.uncategorized.permanent,
            self.uncategorized.variable,
            self.uncategorized.psi,
            self.permanent.steel_and_equipment,
            self.permanent.precast_timber_industrialized,
            self.permanent.cast,
            self.permanent.industrialized_in_situ,
            self.permanent.general,
            self.permanent.grouped,
            self.permanent.indirect,
            self.permanent.indirect_favourable,
            self.permanent.prestress,
            self.permanent.prestress_favourable,
            self.variable.truncated,
            self.variable.temperature,
            self.variable.wind,
            self.variable.general,
            self.variable.grouped,
        ];
        let bad = |v: f64| !(v.is_finite() && v >= 0.0);
        if rows.iter().flatten().any(|v| bad(*v))
            || bad(self.uncategorized.favourable)
            || bad(self.permanent.favourable)
        {
            return Err("every factor must be a number ≥ 0".into());
        }
        for (k, row) in &self.psi {
            let known = k == "wind"
                || serde_json::from_value::<LoadCategory>(serde_json::Value::String(k.clone()))
                    .is_ok();
            if !known {
                return Err(format!("psi.{k}: not a load category"));
            }
            if row.iter().any(|v| bad(*v) || *v > 1.0) {
                return Err(format!("psi.{k}: ψ must be between 0 and 1"));
            }
        }
        Ok(())
    }
}

/// Unfavourable γ of a permanent case. A `gamma` override applies to every combination type.
pub fn gamma_g(t: &Tables, c: &LoadCase, k: Kind, s: &Nbr8681Settings) -> Factor {
    if let Some(g) = c.gamma {
        return (g, true);
    }
    use LoadCategory::*;
    let row = match c.category {
        None => t.uncategorized.permanent,
        // Table 5 note: indirect actions and prestressing keep Table 3 with grouped actions
        Some(Indirect) => t.permanent.indirect,
        Some(Prestress) => t.permanent.prestress,
        Some(_) if s.approach == Approach::Grouped => t.permanent.grouped,
        Some(SelfWeightSteel | Equipment) => t.permanent.steel_and_equipment,
        Some(SelfWeightPrecast | SelfWeightTimber | Industrialized) => {
            t.permanent.precast_timber_industrialized
        }
        Some(SelfWeightCast) => t.permanent.cast,
        Some(IndustrializedInSitu) => t.permanent.industrialized_in_situ,
        Some(_) => t.permanent.general,
    };
    (row[k as usize], false)
}

/// Favourable γ of a permanent case: 1.0 (Tables 1 and 2); 0 for indirect actions and 0.9 for
/// prestressing (Table 3).
pub fn gamma_g_fav(t: &Tables, c: &LoadCase, k: Kind) -> Factor {
    if let Some(g) = c.gamma_fav {
        return (g, true);
    }
    match c.category {
        None => (t.uncategorized.favourable, false),
        Some(LoadCategory::Indirect) => (t.permanent.indirect_favourable[k as usize], false),
        Some(LoadCategory::Prestress) => (t.permanent.prestress_favourable[k as usize], false),
        Some(_) => (t.permanent.favourable, false),
    }
}

/// γ of a variable (or wind) case. A `gamma` override applies to every combination type.
pub fn gamma_q(t: &Tables, c: &LoadCase, k: Kind, s: &Nbr8681Settings) -> Factor {
    if let Some(g) = c.gamma {
        return (g, true);
    }
    use LoadCategory::*;
    let grouped = s.approach == Approach::Grouped;
    let row = if c.nature == LoadNature::Wind {
        if grouped {
            t.variable.grouped
        } else {
            t.variable.wind
        }
    } else {
        match c.category {
            None => t.uncategorized.variable,
            // Table 5 note: temperature keeps Table 4 with grouped actions too
            Some(Temperature) => t.variable.temperature,
            Some(_) if grouped => t.variable.grouped,
            Some(Truncated | SiloReservoir) => t.variable.truncated,
            Some(_) => t.variable.general,
        }
    };
    (row[k as usize], false)
}

/// ψ0 (`i` = 0), ψ1 (1) or ψ2 (2) of a variable or wind case.
pub fn psi(t: &Tables, c: &LoadCase, i: usize) -> Factor {
    if let Some(v) = [c.psi0, c.psi1, c.psi2][i] {
        return (v, true);
    }
    let row = if c.nature == LoadNature::Wind {
        t.wind_psi()
    } else {
        c.category
            .and_then(|k| t.psi_row(k))
            .unwrap_or(t.uncategorized.psi)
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
pub fn psi_not_tabulated(t: &Tables, c: &LoadCase) -> bool {
    c.nature == LoadNature::Variable
        && c.category.is_some_and(|k| t.psi_row(k).is_none())
        && (c.psi0.is_none() || c.psi1.is_none() || c.psi2.is_none())
}
