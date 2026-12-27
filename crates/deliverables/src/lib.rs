//! `deliverables`: what a project delivers, computed from the model alone.
//!
//! Reinforcing bars and their checks, bills of materials, schedules, shop and general drawings,
//! IFC and DXF exports, and the 3D parts and solids of the fabrication model. Every function
//! here reads a `core_bim::Model` (and the analysis results where it needs them) and changes
//! nothing: changing the model goes through `app_api::Session`.
//!
//! It sits above `environment` and below `app-api`, which re-exports its modules under their
//! old paths (`app_api::bom`, `app_api::export`…).

pub mod bar_checks;
pub mod bars;
pub mod bom;
pub mod clash;
pub mod component_parts;
pub mod drawing;
pub mod drawings;
pub mod export;
pub mod fonts;
pub mod formwork;
pub mod images;
pub mod model_solids;
pub mod paper;
pub mod parts3d;
pub mod pdf;
pub mod schedule;
pub mod section_outline;
pub mod sheet_tables;
pub mod sheets;
