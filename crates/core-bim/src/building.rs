//! The building's settings (RFC 0013): who the project is for and where it stands, the
//! structural system, the default material classes, durability and fire, the environmental
//! actions, the design criteria and, for steel, how the pieces are made. A model has them
//! once its building has been set up (*New building*); files without them open as before.
//!
//! Every value is optional: `None` means "not given", and whatever reads a value falls back
//! on the workspace's default or the design code's own rule.

use serde::{Deserialize, Serialize};

/// The building's settings; see the module documentation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuildingSettings {
    #[serde(default, skip_serializing_if = "Identification::is_empty")]
    pub identification: Identification,
    #[serde(default, skip_serializing_if = "StructuralSystem::is_empty")]
    pub system: StructuralSystem,
    #[serde(default, skip_serializing_if = "MaterialClasses::is_empty")]
    pub materials: MaterialClasses,
    #[serde(default, skip_serializing_if = "Durability::is_empty")]
    pub durability: Durability,
    #[serde(default, skip_serializing_if = "Actions::is_empty")]
    pub actions: Actions,
    #[serde(default, skip_serializing_if = "DesignCriteria::is_empty")]
    pub criteria: DesignCriteria,
    #[serde(default, skip_serializing_if = "SteelFabrication::is_empty")]
    pub fabrication: SteelFabrication,
}

/// Who the project is for, where it stands and who answers for it (the title block of
/// reports and drawings).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Identification {
    /// The office's project number ("2026-014").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub number: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
    /// Street address.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub address: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub city: String,
    /// State or province ("SP").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub country: String,
    /// The engineer responsible for the design.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub engineer: String,
    /// The engineer's professional title ("Civil engineer").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub profession: String,
    /// The engineer's professional licence ("CREA-SP 123456").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license: String,
    /// The registration of the engineer's responsibility for this work (ART, RRT…).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub registration: String,
    /// The design office.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub company: String,
    /// The revision of the design ("R02").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub revision: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

/// What the structure is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SystemMaterial {
    /// Cast-in-place reinforced concrete.
    Concrete,
    /// Structural steel.
    Steel,
    /// Steel and concrete acting together (composite beams, slabs on steel deck, filled
    /// columns).
    Composite,
    /// Separate steel and concrete parts (a concrete frame with a steel roof, a steel
    /// mezzanine in a concrete building).
    Mixed,
}

impl SystemMaterial {
    pub const ALL: [SystemMaterial; 4] = [
        SystemMaterial::Concrete,
        SystemMaterial::Steel,
        SystemMaterial::Composite,
        SystemMaterial::Mixed,
    ];
    pub fn has_steel(self) -> bool {
        self != SystemMaterial::Concrete
    }
    pub fn has_concrete(self) -> bool {
        self != SystemMaterial::Steel
    }
}

/// What the building is used for: it sets the live loads and the importance of the building.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Occupancy {
    Residential,
    Office,
    Commercial,
    Industrial,
    Warehouse,
    Parking,
    School,
    Hospital,
    Assembly,
}

impl Occupancy {
    pub const ALL: [Occupancy; 9] = [
        Occupancy::Residential,
        Occupancy::Office,
        Occupancy::Commercial,
        Occupancy::Industrial,
        Occupancy::Warehouse,
        Occupancy::Parking,
        Occupancy::School,
        Occupancy::Hospital,
        Occupancy::Assembly,
    ];
}

/// What keeps the building standing sideways in one direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stability {
    /// Rigid beam–column joints (frames).
    MomentFrame,
    /// Braces (or a braced core) carry the horizontal loads; the beams may be pinned.
    Braced,
    /// Concrete walls or cores.
    Walls,
    /// Frames and braces or walls together.
    Dual,
}

impl Stability {
    pub const ALL: [Stability; 4] = [
        Stability::MomentFrame,
        Stability::Braced,
        Stability::Walls,
        Stability::Dual,
    ];
}

/// The structural system.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StructuralSystem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<SystemMaterial>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occupancy: Option<Occupancy>,
    /// Stability along the global X axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stability_x: Option<Stability>,
    /// Stability along the global Y axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stability_y: Option<Stability>,
}

/// The default material classes of the building: what new members are placed with.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaterialClasses {
    /// Concrete class of columns ("C35").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concrete_columns: Option<String>,
    /// Concrete class of beams.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concrete_beams: Option<String>,
    /// Concrete class of slabs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concrete_slabs: Option<String>,
    /// Concrete class of walls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concrete_walls: Option<String>,
    /// Concrete class of footings, pile caps and piles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concrete_foundations: Option<String>,
    /// Reinforcing steel ("CA-50").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rebar: Option<String>,
    /// Steel grade of rolled and welded shapes ("A572-50").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steel_shapes: Option<String>,
    /// Steel grade of plates ("A36").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steel_plates: Option<String>,
    /// Weld electrode ("E70XX").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub electrode: Option<String>,
}

/// Atmospheric corrosivity category (ISO 12944-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub enum Corrosivity {
    C1,
    C2,
    C3,
    C4,
    C5,
    CX,
}

impl Corrosivity {
    pub const ALL: [Corrosivity; 6] = [
        Corrosivity::C1,
        Corrosivity::C2,
        Corrosivity::C3,
        Corrosivity::C4,
        Corrosivity::C5,
        Corrosivity::CX,
    ];
}

/// How steel is protected against corrosion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CorrosionProtection {
    None,
    Paint,
    Galvanized,
    /// Galvanized and painted.
    Duplex,
}

impl CorrosionProtection {
    pub const ALL: [CorrosionProtection; 4] = [
        CorrosionProtection::None,
        CorrosionProtection::Paint,
        CorrosionProtection::Galvanized,
        CorrosionProtection::Duplex,
    ];
}

/// Durability and fire.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Durability {
    /// Environmental aggressiveness class of the concrete, 1 to 4 (NBR 6118 Table 6.1, CAA
    /// I–IV): members that do not give their own take it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure_class: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrosivity: Option<Corrosivity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protection: Option<CorrosionProtection>,
    /// Required fire resistance (min): the TRRF of NBR 14432.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fire_resistance: Option<u32>,
}

/// Terrain roughness class of the building's size (NBR 6123 class A, B or C).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub enum WindClass {
    A,
    B,
    C,
}

/// The wind parameters (NBR 6123).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Wind {
    /// Basic wind speed V0 (m/s).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    /// Terrain roughness category, 1 to 5 (I–V).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<WindClass>,
    /// Topographic factor S1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s1: Option<f64>,
    /// Statistical factor S3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s3: Option<f64>,
}

impl Wind {
    pub fn is_empty(&self) -> bool {
        *self == Wind::default()
    }
}

/// The environmental actions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Actions {
    #[serde(default, skip_serializing_if = "Wind::is_empty")]
    pub wind: Wind,
    /// Seismic zone, 0 to 4 (NBR 15421).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seismic_zone: Option<u8>,
    /// Uniform temperature change (K, ±).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
}

/// The joint new steel members are placed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DefaultJoint {
    Pinned,
    Rigid,
}

/// The design criteria.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignCriteria {
    /// Deflection limit of floor beams, as the divisor of the span (350 for L/350).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor_deflection: Option<f64>,
    /// Deflection limit of roof beams (250 for L/250).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roof_deflection: Option<f64>,
    /// Limit of the horizontal displacement at the top, as the divisor of the height
    /// (400 for H/400).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drift: Option<f64>,
    /// Lowest natural frequency of floors (Hz), against walking vibration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor_frequency: Option<f64>,
    /// Utilization the design aims at (0.95: 5 % left in reserve).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_utilization: Option<f64>,
    /// Safety factors of the foundations' stability under the characteristic combinations
    /// (RFC 0022): the weight that holds a footing down over the pull,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uplift_safety: Option<f64>,
    /// the stabilizing moment over the overturning one,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overturning_safety: Option<f64>,
    /// and the friction under the footing over the horizontal force.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sliding_safety: Option<f64>,
    /// The joint new steel beams and braces are placed with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steel_joints: Option<DefaultJoint>,
}

/// How a joint is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Joining {
    Welded,
    Bolted,
}

/// How steel pieces are made and brought to the site.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SteelFabrication {
    /// Longest piece that can be carried (m), 12 m on an ordinary truck.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<f64>,
    /// Heaviest piece the crane lifts (N).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_weight: Option<f64>,
    /// How joints made in the shop are made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shop_joints: Option<Joining>,
    /// How joints made on site are made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_joints: Option<Joining>,
    /// Most different sections the design may use (standardization).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_sections: Option<u32>,
}

macro_rules! is_empty {
    ($($t:ty),*) => {$(
        impl $t {
            pub fn is_empty(&self) -> bool {
                *self == <$t>::default()
            }
        }
    )*};
}
is_empty!(
    Identification,
    StructuralSystem,
    MaterialClasses,
    Durability,
    Actions,
    DesignCriteria,
    SteelFabrication
);

impl MaterialClasses {
    /// The concrete class of a member kind, if the building gives one.
    pub fn concrete_for(&self, kind: crate::MemberKind) -> Option<&str> {
        use crate::MemberKind as K;
        match kind {
            K::Column => self.concrete_columns.as_deref(),
            K::Beam | K::Brace => self.concrete_beams.as_deref(),
            K::Wall => self.concrete_walls.as_deref(),
        }
    }
}

impl BuildingSettings {
    /// What is wrong with the values, if anything (material names are checked by the
    /// application, which knows the catalogs).
    pub fn validate(&self) -> Result<(), String> {
        let pos = |v: f64| v.is_finite() && v > 0.0;
        let range = |name: &str, v: Option<f64>, lo: f64, hi: f64| match v {
            Some(v) if !(v.is_finite() && (lo..=hi).contains(&v)) => {
                Err(format!("{name} must be between {lo} and {hi}, got {v}"))
            }
            _ => Ok(()),
        };
        if self
            .durability
            .exposure_class
            .is_some_and(|c| !(1..=4).contains(&c))
        {
            return Err("durability.exposure_class must be 1 to 4 (CAA I–IV)".into());
        }
        if self.durability.fire_resistance.is_some_and(|m| m > 240) {
            return Err("durability.fire_resistance must be at most 240 min".into());
        }
        let w = &self.actions.wind;
        range("actions.wind.speed", w.speed, 0.0, 100.0)?;
        if w.terrain.is_some_and(|c| !(1..=5).contains(&c)) {
            return Err("actions.wind.terrain must be 1 to 5 (category I–V)".into());
        }
        range("actions.wind.s1", w.s1, 0.0, 3.0)?;
        range("actions.wind.s3", w.s3, 0.5, 2.0)?;
        if self.actions.seismic_zone.is_some_and(|z| z > 4) {
            return Err("actions.seismic_zone must be 0 to 4".into());
        }
        range("actions.temperature", self.actions.temperature, 0.0, 100.0)?;
        let c = &self.criteria;
        range(
            "criteria.floor_deflection",
            c.floor_deflection,
            100.0,
            2000.0,
        )?;
        range("criteria.roof_deflection", c.roof_deflection, 100.0, 2000.0)?;
        range("criteria.drift", c.drift, 100.0, 2000.0)?;
        range("criteria.floor_frequency", c.floor_frequency, 0.0, 30.0)?;
        range(
            "criteria.target_utilization",
            c.target_utilization,
            0.5,
            1.0,
        )?;
        range("criteria.uplift_safety", c.uplift_safety, 1.0, 5.0)?;
        range(
            "criteria.overturning_safety",
            c.overturning_safety,
            1.0,
            5.0,
        )?;
        range("criteria.sliding_safety", c.sliding_safety, 1.0, 5.0)?;
        let f = &self.fabrication;
        if f.max_length.is_some_and(|v| !pos(v) || v > 40.0) {
            return Err("fabrication.max_length must be a positive length up to 40 m".into());
        }
        if f.max_weight.is_some_and(|v| !pos(v)) {
            return Err("fabrication.max_weight must be a positive weight (N)".into());
        }
        if f.max_sections == Some(0) {
            return Err("fabrication.max_sections must be at least 1".into());
        }
        Ok(())
    }

    /// The material the building is made of, concrete when not given.
    pub fn material(&self) -> SystemMaterial {
        self.system.material.unwrap_or(SystemMaterial::Concrete)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_settings_write_nothing_and_unknown_keys_are_refused() {
        let s = BuildingSettings::default();
        assert_eq!(serde_json::to_string(&s).unwrap(), "{}");
        let bad: Result<BuildingSettings, _> =
            serde_json::from_str(r#"{"criteria": {"floor_deflexion": 350}}"#);
        assert!(bad.is_err());
    }

    #[test]
    fn values_are_checked() {
        let mut s = BuildingSettings::default();
        s.durability.exposure_class = Some(5);
        assert!(s.validate().is_err());
        s.durability.exposure_class = Some(3);
        s.criteria.floor_deflection = Some(350.0);
        s.actions.wind.speed = Some(35.0);
        assert!(s.validate().is_ok());
        s.criteria.target_utilization = Some(1.2);
        assert!(s.validate().is_err());
        s.criteria.target_utilization = None;
        s.criteria.sliding_safety = Some(1.5);
        assert!(s.validate().is_ok());
        s.criteria.sliding_safety = Some(0.9);
        assert!(s.validate().is_err());
    }

    #[test]
    fn round_trip() {
        let mut s = BuildingSettings::default();
        s.identification.client = "ACME".into();
        s.system.material = Some(SystemMaterial::Mixed);
        s.system.stability_x = Some(Stability::Braced);
        s.durability.corrosivity = Some(Corrosivity::C3);
        s.actions.wind.class = Some(WindClass::B);
        let text = serde_json::to_string(&s).unwrap();
        assert!(
            text.contains("\"mixed\"") && text.contains("\"C3\""),
            "{text}"
        );
        assert_eq!(serde_json::from_str::<BuildingSettings>(&text).unwrap(), s);
    }

    #[test]
    fn the_building_is_inserted_updated_and_undone_and_the_project_info_stays() {
        use crate::{Entity, EntityKey, Model, Op};
        let mut m = Model::new("t", "en-US");
        assert!(m.get(&EntityKey::Building).is_none());
        let mut b = BuildingSettings::default();
        b.identification.client = "ACME".into();
        let insert = Op::Insert {
            after: Entity::Building(b.clone()),
        };
        m.apply_all(std::slice::from_ref(&insert)).unwrap();
        assert_eq!(m.building.as_ref(), Some(&b));
        m.apply_all(&[insert.inverse()]).unwrap();
        assert!(m.building.is_none());
        // the name is versioned; the info can be updated but never deleted
        let before = m.info.clone();
        let mut after = before.clone();
        after.name = "Tower".into();
        m.apply_all(&[Op::Update {
            before: Entity::ProjectInfo(before.clone()),
            after: Entity::ProjectInfo(after),
        }])
        .unwrap();
        assert_eq!(m.info.name, "Tower");
        let gone = Op::Delete {
            before: Entity::ProjectInfo(m.info.clone()),
        };
        assert!(m.apply_all(&[gone]).is_err());
        assert_eq!(m.info.name, "Tower");
    }
}
