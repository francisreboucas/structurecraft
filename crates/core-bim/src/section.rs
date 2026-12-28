use serde::{Deserialize, Serialize};

/// How a steel section is made; design codes classify welded sections differently.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fabrication {
    #[default]
    Rolled,
    Welded,
    ColdFormed,
}

/// The geometric family of a section, for checks and drawings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeClass {
    /// I or H shape (and the default for catalog rows).
    #[default]
    I,
    /// Rectangular hollow.
    Rhs,
    /// Circular hollow.
    Chs,
    /// Solid rectangle or round (concrete rectangles, flat and round bars).
    Solid,
    /// Cold-formed channel (RFC 0020).
    Channel,
    /// Cold-formed lipped channel (RFC 0020).
    LippedChannel,
}

/// What a channel has and a doubly symmetric section does not (RFC 0020, SI). The section is
/// symmetric about its major axis; the distances run along it, from the outer face of the web
/// towards the free edges of the flanges.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ChannelGeometry {
    /// Lip depth, out to out (m); 0 in a plain channel.
    pub lip: f64,
    /// Inner corner radius (m).
    pub corner_radius: f64,
    /// Centroid from the outer face of the web (m).
    pub centroid: f64,
    /// Shear centre from the centroid (m), on the web's side.
    pub shear_centre: f64,
    /// Elastic modulus about the minor axis for the web's outer face (m³).
    pub w_el_minor_web: f64,
    /// Elastic modulus about the minor axis for the free side of the flanges (m³).
    pub w_el_minor_free: f64,
}

/// Geometric section properties (SI). Filled in by the domains (shape catalog,
/// rectangular concrete section) and consumed by analysis and design codes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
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
    /// Flange thickness (m) when known exactly (catalog format 2, parametric sections);
    /// otherwise the I-shape checks estimate it from the area.
    #[serde(default)]
    pub flange_thickness: Option<f64>,
    /// Torsion constant J (m⁴) when known; otherwise the solver estimates it.
    #[serde(default)]
    pub torsion_constant: Option<f64>,
    /// Warping constant Iw (m⁶) when known; otherwise the I-shape checks estimate it.
    #[serde(default)]
    pub warping_constant: Option<f64>,
    #[serde(default)]
    pub fabrication: Fabrication,
    #[serde(default)]
    pub shape: ShapeClass,
    /// Set for [`ShapeClass::Channel`] and [`ShapeClass::LippedChannel`].
    #[serde(default)]
    pub channel: Option<ChannelGeometry>,
}

/// Resolved properties of a member: section + material.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MemberProperties {
    pub section: SectionProperties,
    /// Modulus of elasticity (Pa).
    pub e_modulus: f64,
    /// Unit weight (N/m³).
    pub unit_weight: f64,
    /// Coefficient of thermal expansion α (1/K, RFC 0008); 0 when the material gives none,
    /// and then temperature loads have no effect.
    #[serde(default)]
    pub thermal_expansion: f64,
}

impl MemberProperties {
    /// Self-weight per meter (N/m).
    pub fn self_weight(&self) -> f64 {
        self.section.area * self.unit_weight
    }
}
