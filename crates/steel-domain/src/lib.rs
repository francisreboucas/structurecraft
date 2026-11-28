//! `steel-domain`: frente de estruturas metálicas (fluxos inspirados em Tekla/ProStructures).
//!
//! - `catalog`: perfis laminados (dados → futuramente arquivos TOML/CSV versionados por fabricante).
//! - `material`: classes de aço.
//! - `connection`: ligações paramétricas (componentes) serializadas em `ElementKind::Connection`.
//! - `nbr8800`: verificações ABNT NBR 8800:2008 (subconjunto do MVP).

pub mod catalog;
pub mod connection;
pub mod material;
pub mod nbr8800;

/// Peso específico do aço (N/m³).
pub const UNIT_WEIGHT: f64 = 77_000.0;
