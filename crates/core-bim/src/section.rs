use serde::{Deserialize, Serialize};

/// Geometric section properties (SI). Filled in by the domains (shape catalog,
/// rectangular concrete section) and consumed by analysis and design codes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SectionProperties {
    /// Gross area (m²).
    pub area: f64,
    /// Moment of inertia about the major axis (m⁴).
    pub i_major: f64,
    /// Moment of inertia about the minor axis (m⁴).
    pub i_minor: f64,
    /// Elastic section modulus, major axis (m³).
    pub w_el_major: f64,
    /// Plastic section modulus, major axis (m³).
    pub z_pl_major: f64,
    /// Overall depth (m).
    pub depth: f64,
    /// Width (flange, or b of the rectangle) (m).
    pub width: f64,
    /// Web thickness (m), when applicable.
    pub web_thickness: Option<f64>,
}

/// Resolved properties of a member: section + material.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MemberProperties {
    pub section: SectionProperties,
    /// Modulus of elasticity (Pa).
    pub e_modulus: f64,
    /// Unit weight (N/m³).
    pub unit_weight: f64,
}

impl MemberProperties {
    /// Self-weight per meter (N/m).
    pub fn self_weight(&self) -> f64 {
        self.section.area * self.unit_weight
    }
}
