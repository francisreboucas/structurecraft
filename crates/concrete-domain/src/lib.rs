//! `concrete-domain`: the reinforced concrete track (workflows inspired by TQS/CYPECAD).
//!
//! - `material`: concrete classes (C20–C50) and the reinforcing steel of an element.
//! - `rebar`, `mesh`: the rebar and welded mesh series of each region (RFC 0011).
//! - `reinforcement`: typed reinforcement, stored in `Element::ext["concrete.reinforcement"]`.
//! - `nbr6118`: ABNT NBR 6118:2023 checks (MVP subset).
//! - `aci318`: ACI 318-19 checks (United States, subset).
//! - `ec2`: EN 1992-1-1:2004 checks (Europe, subset).
//! - `is456`: IS 456:2000 checks (India, subset).
//! - `footing`: isolated footings (soil, flexure, punching) for the four codes.
//! - `section`: strain-compatibility analysis of rectangular sections shared by the codes.
//! - `slab`: design of slabs analysed by the grillage (per metre, X/Y, bottom/top).
//!
//! Phase 2: storeys as the unit of work (plan-based layout, grillage per storey),
//! slabs (grillage/shell), foundations, automatic detailing and drawing sheets.

pub mod aci318;
pub mod anchorage;
pub mod bars;
pub mod bending;
pub mod crack;
pub mod ec2;
pub mod footing;
pub mod is456;
pub mod material;
pub mod mesh;
pub mod nbr6118;
pub mod pile_cap;
pub mod rebar;
pub mod reinforcement;
pub mod section;
pub mod slab;
pub mod slender;
pub mod strip_footing;
pub mod wall;

use core_bim::SectionProperties;

/// Unit weight of reinforced concrete (N/m³).
pub const UNIT_WEIGHT: f64 = 25_000.0;

/// Coefficient of thermal expansion of concrete (1/K): NBR 6118 8.2.3, EN 1992-1-1 3.1.3.
pub const THERMAL_EXPANSION: f64 = 1.0e-5;

/// Properties of a rectangular b×h section (m).
pub fn rect_props(b: f64, h: f64) -> SectionProperties {
    SectionProperties {
        area: b * h,
        i_major: b * h.powi(3) / 12.0,
        i_minor: h * b.powi(3) / 12.0,
        w_el_major: b * h * h / 6.0,
        z_pl_major: b * h * h / 4.0,
        depth: h,
        width: b,
        web_thickness: None,
        shape: core_bim::ShapeClass::Solid,
        ..Default::default()
    }
}
