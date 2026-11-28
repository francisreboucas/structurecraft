//! `steel-domain`: the steel structures track (workflows inspired by Tekla/ProStructures).
//!
//! - `catalog`: hot-rolled shapes (data → in the future, TOML/CSV files versioned per
//!   manufacturer).
//! - `material`: steel grades.
//! - `connection`: parametric connections (components) serialized into `ElementKind::Connection`.
//! - `nbr8800`: ABNT NBR 8800:2008 checks (MVP subset).

pub mod aisc360;
pub mod catalog;
pub mod connection;
pub mod ec3;
pub mod material;
pub mod nbr8800;
pub mod shape;

/// Unit weight of steel (N/m³).
pub const UNIT_WEIGHT: f64 = 77_000.0;
