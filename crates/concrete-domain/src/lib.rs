//! `concrete-domain`: frente de concreto armado (fluxos inspirados em TQS/CYPECAD).
//!
//! - `material`: classes de concreto (C20–C50) e aço CA-50.
//! - `reinforcement`: armaduras tipadas, guardadas em `Element::ext["concrete.reinforcement"]`.
//! - `nbr6118`: verificações ABNT NBR 6118:2023 (subconjunto do MVP).
//!
//! Fase 2: pavimentos como unidade de trabalho (lançamento por planta, grelha por pavimento),
//! lajes (grelha/casca), fundações, detalhamento automático e pranchas.

pub mod material;
pub mod nbr6118;
pub mod reinforcement;

use core_bim::SectionProperties;

/// Peso específico do concreto armado (N/m³).
pub const UNIT_WEIGHT: f64 = 25_000.0;

/// Propriedades de seção retangular b×h (m).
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
    }
}
