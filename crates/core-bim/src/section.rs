use serde::{Deserialize, Serialize};

/// Propriedades geométricas de seção (SI). Preenchidas pelos domínios
/// (catálogo de perfis, seção retangular de concreto) e consumidas por análise e normas.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SectionProperties {
    /// Área bruta (m²).
    pub area: f64,
    /// Momento de inércia no eixo de maior inércia (m⁴).
    pub i_major: f64,
    /// Momento de inércia no eixo de menor inércia (m⁴).
    pub i_minor: f64,
    /// Módulo resistente elástico, eixo maior (m³).
    pub w_el_major: f64,
    /// Módulo resistente plástico, eixo maior (m³).
    pub z_pl_major: f64,
    /// Altura total (m).
    pub depth: f64,
    /// Largura (mesa ou b do retângulo) (m).
    pub width: f64,
    /// Espessura da alma (m), quando aplicável.
    pub web_thickness: Option<f64>,
}

/// Propriedades resolvidas de uma barra: seção + material.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MemberProperties {
    pub section: SectionProperties,
    /// Módulo de elasticidade (Pa).
    pub e_modulus: f64,
    /// Peso específico (N/m³).
    pub unit_weight: f64,
}

impl MemberProperties {
    /// Peso próprio por metro (N/m).
    pub fn self_weight(&self) -> f64 {
        self.section.area * self.unit_weight
    }
}
