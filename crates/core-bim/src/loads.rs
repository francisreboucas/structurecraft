use serde::{Deserialize, Serialize};

use crate::{Id, Point3};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LoadNature {
    Permanent,
    Variable,
    Wind,
    Accidental,
}

impl LoadNature {
    pub fn id(self) -> &'static str {
        match self {
            LoadNature::Permanent => "permanent",
            LoadNature::Variable => "variable",
            LoadNature::Wind => "wind",
            LoadNature::Accidental => "accidental",
        }
    }
}

/// Row of the ABNT NBR 8681:2025 tables a load case belongs to (RFC 0007). The categories are
/// NBR 8681 terms; the other regions' rule sets ignore them.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LoadCategory {
    /// Self-weight of steel structures (Table 1, row of steel structures and equipment).
    SelfWeightSteel,
    /// Equipment (Table 1, row of steel structures and equipment).
    Equipment,
    /// Self-weight of precast structures (Table 1, row of precast, timber and industrialized
    /// elements).
    SelfWeightPrecast,
    /// Self-weight of timber structures (Table 1, row of precast, timber and industrialized
    /// elements).
    SelfWeightTimber,
    /// Self-weight of cast-in-place structures (Table 1).
    SelfWeightCast,
    /// Industrialized construction elements: precast walls and façades, drywall (Table 1, row
    /// of precast, timber and industrialized elements).
    Industrialized,
    /// Industrialized elements with in-situ additions (Table 1).
    IndustrializedInSitu,
    /// Masonry, finishes and screeds (Table 1).
    General,
    /// Indirect actions: support settlements, shrinkage (Table 3).
    Indirect,
    /// Prestressing (Table 3).
    Prestress,
    /// Residential buildings, restricted access (Table 6).
    Residential,
    /// Offices, shops, public access (Table 6).
    Commercial,
    /// Libraries, archives, warehouses, workshops, garages, roofs (Table 6).
    Storage,
    /// Temperature variations (Tables 4 and 6).
    Temperature,
    /// Truncated actions, limited by a physical device: water held by an overflow, ponding
    /// held by the parapet scuppers (Table 4).
    Truncated,
    /// Contents of silos and reservoirs: γ of truncated actions (Table 4), ψ0 = ψ1 = ψ2 = 1.0
    /// (Table 6, note d).
    SiloReservoir,
    /// Construction loads.
    Construction,
    /// Moving loads on footbridges (Table 6).
    Footbridge,
    /// Moving loads on road bridges (Table 6).
    RoadBridge,
    /// Moving loads on railway bridges (Table 6).
    RailBridge,
    /// Crane runway beams (Table 6).
    CraneRunway,
}

impl LoadCategory {
    pub const ALL: [LoadCategory; 21] = [
        LoadCategory::SelfWeightSteel,
        LoadCategory::Equipment,
        LoadCategory::SelfWeightPrecast,
        LoadCategory::SelfWeightTimber,
        LoadCategory::SelfWeightCast,
        LoadCategory::Industrialized,
        LoadCategory::IndustrializedInSitu,
        LoadCategory::General,
        LoadCategory::Indirect,
        LoadCategory::Prestress,
        LoadCategory::Residential,
        LoadCategory::Commercial,
        LoadCategory::Storage,
        LoadCategory::Temperature,
        LoadCategory::Truncated,
        LoadCategory::SiloReservoir,
        LoadCategory::Construction,
        LoadCategory::Footbridge,
        LoadCategory::RoadBridge,
        LoadCategory::RailBridge,
        LoadCategory::CraneRunway,
    ];

    /// The snake_case id used in files, commands and the CLI.
    pub fn id(self) -> &'static str {
        match self {
            LoadCategory::SelfWeightSteel => "self_weight_steel",
            LoadCategory::Equipment => "equipment",
            LoadCategory::SelfWeightPrecast => "self_weight_precast",
            LoadCategory::SelfWeightTimber => "self_weight_timber",
            LoadCategory::SelfWeightCast => "self_weight_cast",
            LoadCategory::Industrialized => "industrialized",
            LoadCategory::IndustrializedInSitu => "industrialized_in_situ",
            LoadCategory::General => "general",
            LoadCategory::Indirect => "indirect",
            LoadCategory::Prestress => "prestress",
            LoadCategory::Residential => "residential",
            LoadCategory::Commercial => "commercial",
            LoadCategory::Storage => "storage",
            LoadCategory::Temperature => "temperature",
            LoadCategory::Truncated => "truncated",
            LoadCategory::SiloReservoir => "silo_reservoir",
            LoadCategory::Construction => "construction",
            LoadCategory::Footbridge => "footbridge",
            LoadCategory::RoadBridge => "road_bridge",
            LoadCategory::RailBridge => "rail_bridge",
            LoadCategory::CraneRunway => "crane_runway",
        }
    }

    /// The nature of the load cases this category belongs to (permanent or variable).
    pub fn nature(self) -> LoadNature {
        match self {
            LoadCategory::SelfWeightSteel
            | LoadCategory::Equipment
            | LoadCategory::SelfWeightPrecast
            | LoadCategory::SelfWeightTimber
            | LoadCategory::SelfWeightCast
            | LoadCategory::Industrialized
            | LoadCategory::IndustrializedInSitu
            | LoadCategory::General
            | LoadCategory::Indirect
            | LoadCategory::Prestress => LoadNature::Permanent,
            LoadCategory::Residential
            | LoadCategory::Commercial
            | LoadCategory::Storage
            | LoadCategory::Temperature
            | LoadCategory::Truncated
            | LoadCategory::SiloReservoir
            | LoadCategory::Construction
            | LoadCategory::Footbridge
            | LoadCategory::RoadBridge
            | LoadCategory::RailBridge
            | LoadCategory::CraneRunway => LoadNature::Variable,
        }
    }

    /// The categories of load cases of `nature` (none for wind and accidental cases).
    pub fn of(nature: LoadNature) -> impl Iterator<Item = LoadCategory> {
        Self::ALL.into_iter().filter(move |c| c.nature() == nature)
    }
}

impl std::fmt::Display for LoadCategory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.id())
    }
}

impl std::str::FromStr for LoadCategory {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let key = s.trim().to_ascii_lowercase().replace('-', "_");
        Self::ALL
            .into_iter()
            .find(|c| c.id() == key)
            .ok_or_else(|| {
                format!(
                    "unknown load category '{s}' (one of: {})",
                    Self::ALL.map(LoadCategory::id).join(", ")
                )
            })
    }
}

/// Load case ("G", "Q", "W1"). Self-weight is added automatically to case "G".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadCase {
    pub id: String,
    pub nature: LoadNature,
    pub description: String,
    /// Row of the NBR 8681 tables (RFC 0007). None: the MVP factors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<LoadCategory>,
    /// Per-case override of the unfavourable γ (normal combinations).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamma: Option<f64>,
    /// Per-case override of the favourable γ (permanent actions).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamma_fav: Option<f64>,
    /// Per-case overrides of the combination factors ψ0, ψ1 and ψ2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub psi0: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub psi1: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub psi2: Option<f64>,
    /// A variable action that can reverse the effect of the permanent ones (earth or liquid
    /// pressure): it gets favourable twins like wind.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reverses_permanent: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl LoadCase {
    /// A case without category or overrides.
    pub fn new(id: impl Into<String>, nature: LoadNature, description: impl Into<String>) -> Self {
        LoadCase {
            id: id.into(),
            nature,
            description: description.into(),
            category: None,
            gamma: None,
            gamma_fav: None,
            psi0: None,
            psi1: None,
            psi2: None,
            reverses_permanent: false,
        }
    }

    /// Checks the category against the nature and the ranges of the overrides (RFC 0007):
    /// γ ≥ 0, ψ in [0, 1], `reverses_permanent` only on variable cases.
    pub fn validate(&self) -> Result<(), String> {
        let id = &self.id;
        if let Some(c) = self.category
            && c.nature() != self.nature
        {
            let fits: Vec<&str> = LoadCategory::of(self.nature)
                .map(LoadCategory::id)
                .collect();
            return Err(if fits.is_empty() {
                format!(
                    "load case '{id}': {} load cases take no category (got '{c}')",
                    self.nature.id()
                )
            } else {
                format!(
                    "load case '{id}': category '{c}' is for {} load cases, not {} ones \
                     (use one of: {})",
                    c.nature().id(),
                    self.nature.id(),
                    fits.join(", ")
                )
            });
        }
        for (name, v) in [("gamma", self.gamma), ("gamma_fav", self.gamma_fav)] {
            if let Some(v) = v
                && !(v.is_finite() && v >= 0.0)
            {
                return Err(format!(
                    "load case '{id}': {name} must be a number ≥ 0, got {v}"
                ));
            }
        }
        for (name, v) in [
            ("psi0", self.psi0),
            ("psi1", self.psi1),
            ("psi2", self.psi2),
        ] {
            if let Some(v) = v
                && !(0.0..=1.0).contains(&v)
            {
                return Err(format!(
                    "load case '{id}': {name} must be between 0 and 1, got {v}"
                ));
            }
        }
        if self.reverses_permanent && self.nature != LoadNature::Variable {
            return Err(format!(
                "load case '{id}': reverses_permanent applies only to variable load cases, \
                 not {} ones",
                self.nature.id()
            ));
        }
        Ok(())
    }
}

/// Approach for the partial factors γ of NBR 8681 (RFC 0007).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Approach {
    /// Actions considered separately: γ per category (Tables 1 and 4).
    #[default]
    Separated,
    /// Grouped actions: one γ for the permanent actions (Table 2) and one for the variable
    /// ones (Table 5).
    Grouped,
}

/// When ultimate combinations get a twin with the permanent actions favourable.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum TwinRule {
    /// Only when a reversing action leads (wind, or a case marked `reverses_permanent`).
    #[default]
    Auto,
    /// For every leading variable action.
    All,
}

/// ψ0,ef of the companion variable actions of special combinations (NBR 8681 5.1.3.2).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SpecialCompanions {
    /// ψ0,ef = ψ0.
    #[default]
    Psi0,
    /// The leading action lasts a very short time: ψ0,ef = ψ2.
    Psi2,
}

/// ψ0,ef of the companion variable actions of exceptional combinations (NBR 8681 5.1.3.3).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ExceptionalCompanions {
    /// The exceptional action lasts a very short time (explosion, impact): ψ0,ef = ψ2.
    #[default]
    Psi2,
    /// ψ0,ef = ψ0.
    Psi0,
    /// Led by fire: ψ0,ef = 0.7·ψ2 (Table 6, note).
    Fire,
}

/// Project settings of the NBR 8681:2025 combinations (RFC 0007). The defaults keep the
/// combinations of models without categories.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(default)]
pub struct Nbr8681Settings {
    pub approach: Approach,
    pub favourable_twins: TwinRule,
    /// Special (ELU-ESP) combinations even without a `construction` case.
    pub special: bool,
    pub special_companions: SpecialCompanions,
    pub exceptional_companions: ExceptionalCompanions,
}

/// Load combination settings of the project, per rule set (RFC 0007).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct CombinationSettings {
    #[serde(default)]
    pub nbr8681: Nbr8681Settings,
}

/// Direction of a member load: gravity (global −Z, `q` positive downward) or along a global
/// horizontal axis (`q` positive towards +X or +Y), e.g. wind on columns.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LoadDirection {
    #[default]
    Gravity,
    X,
    Y,
}

impl LoadDirection {
    /// Global load vector per unit length for an intensity `q`.
    pub fn vector(self, q: f64) -> [f64; 3] {
        match self {
            LoadDirection::Gravity => [0.0, 0.0, -q],
            LoadDirection::X => [q, 0.0, 0.0],
            LoadDirection::Y => [0.0, q, 0.0],
        }
    }
}

/// Uniform line load on a member (N/m): gravity by default, or horizontal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemberLoad {
    pub id: Id,
    pub element: Id,
    pub case: String,
    pub q: f64,
    #[serde(default, skip_serializing_if = "is_gravity")]
    pub direction: LoadDirection,
}

fn is_gravity(d: &LoadDirection) -> bool {
    *d == LoadDirection::Gravity
}

/// Concentrated load at a point of the structure (a member end or joint): global force (N)
/// and moment (N·m) components.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodalLoad {
    pub id: Id,
    pub position: Point3,
    pub case: String,
    pub force: [f64; 3],
    #[serde(default)]
    pub moment: [f64; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitState {
    /// Ultimate limit state (ELU / ULS).
    Uls,
    /// Serviceability limit state (ELS / SLS).
    Sls,
    /// Characteristic (rare) service combination: permanent actions, one variable action in full
    /// and the others with their companion factor. For soil bearing under service loads.
    Characteristic,
    /// Frequent service combination: permanent actions, one variable action with its frequent
    /// factor ψ1 and the others with ψ2 (NBR 8681 5.1.5.2). For crack widths (NBR 6118 17.3.3).
    Frequent,
}

/// Load combination: sum of factored load cases. Generated by the design codes (`design-codes`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Combination {
    pub name: String,
    pub limit_state: LimitState,
    pub factors: Vec<(String, f64)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_have_snake_case_ids_and_a_nature() {
        for c in LoadCategory::ALL {
            assert_eq!(serde_json::to_value(c).unwrap(), c.id());
            assert_eq!(c.id().parse::<LoadCategory>().unwrap(), c);
        }
        assert_eq!(
            "Self-Weight-Cast".parse::<LoadCategory>().unwrap(),
            LoadCategory::SelfWeightCast
        );
        assert!("office".parse::<LoadCategory>().is_err());
        assert_eq!(LoadCategory::of(LoadNature::Permanent).count(), 10);
        assert_eq!(LoadCategory::of(LoadNature::Variable).count(), 11);
        assert_eq!(LoadCategory::of(LoadNature::Wind).count(), 0);
    }

    #[test]
    fn validation_of_categories_and_overrides() {
        let case = |nature, f: &dyn Fn(&mut LoadCase)| {
            let mut c = LoadCase::new("X", nature, "");
            f(&mut c);
            c.validate()
        };
        use LoadNature::*;
        assert!(
            case(Permanent, &|c| c.category =
                Some(LoadCategory::SelfWeightCast))
            .is_ok()
        );
        assert!(case(Variable, &|c| c.category = Some(LoadCategory::Residential)).is_ok());
        let e = case(Permanent, &|c| c.category = Some(LoadCategory::Residential)).unwrap_err();
        assert!(
            e.contains("'residential' is for variable load cases, not permanent"),
            "{e}"
        );
        let e = case(Wind, &|c| c.category = Some(LoadCategory::Storage)).unwrap_err();
        assert!(e.contains("wind load cases take no category"), "{e}");
        assert!(case(Accidental, &|c| c.category = Some(LoadCategory::General)).is_err());
        assert!(case(Permanent, &|c| c.gamma = Some(0.0)).is_ok());
        let e = case(Permanent, &|c| c.gamma = Some(-0.1)).unwrap_err();
        assert!(e.contains("gamma must be a number ≥ 0"), "{e}");
        assert!(case(Permanent, &|c| c.gamma_fav = Some(f64::NAN)).is_err());
        assert!(case(Variable, &|c| c.psi0 = Some(1.0)).is_ok());
        let e = case(Variable, &|c| c.psi2 = Some(1.2)).unwrap_err();
        assert!(e.contains("psi2 must be between 0 and 1"), "{e}");
        assert!(case(Variable, &|c| c.psi1 = Some(-0.01)).is_err());
        assert!(case(Variable, &|c| c.reverses_permanent = true).is_ok());
        let e = case(Wind, &|c| c.reverses_permanent = true).unwrap_err();
        assert!(
            e.contains("reverses_permanent applies only to variable"),
            "{e}"
        );
        assert!(case(Permanent, &|c| c.reverses_permanent = true).is_err());
    }

    #[test]
    fn empty_fields_are_not_written() {
        let c = LoadCase::new("Q", LoadNature::Variable, "Live load");
        assert_eq!(
            serde_json::to_value(&c).unwrap(),
            serde_json::json!({"id": "Q", "nature": "variable", "description": "Live load"})
        );
        let s: CombinationSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, CombinationSettings::default());
        assert_eq!(s.nbr8681.approach, Approach::Separated);
        let s: CombinationSettings =
            serde_json::from_str(r#"{"nbr8681": {"approach": "grouped"}}"#).unwrap();
        assert_eq!(s.nbr8681.approach, Approach::Grouped);
        assert_eq!(s.nbr8681.special_companions, SpecialCompanions::Psi0);
        assert_eq!(
            s.nbr8681.exceptional_companions,
            ExceptionalCompanions::Psi2
        );
    }
}
