//! `steel-domain`: the steel structures track (workflows inspired by Tekla/ProStructures).
//!
//! - `catalog`: hot-rolled shapes (data → in the future, TOML/CSV files versioned per
//!   manufacturer).
//! - `material`: steel grades.
//! - `connection`: parametric connections (components) serialized into `ElementKind::Connection`.
//! - `nbr8800`: ABNT NBR 8800:2008 checks (MVP subset).
//! - `aisc360`, `ec3`, `is800`: AISC 360-22, EN 1993-1-1 and IS 800:2007 checks (subsets).

pub mod aisc360;
pub mod catalog;
pub mod connection;
pub mod connection_checks;
pub mod ec3;
pub mod is800;
pub mod material;
pub mod nbr8800;
pub mod shape;

/// Unit weight of steel (N/m³).
pub const UNIT_WEIGHT: f64 = 77_000.0;
