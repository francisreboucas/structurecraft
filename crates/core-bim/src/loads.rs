use serde::{Deserialize, Serialize};

use crate::Id;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoadNature {
    Permanent,
    Variable,
    Wind,
    Accidental,
}

/// Caso de carga ("G", "Q", "V0"). O peso próprio é adicionado automaticamente ao caso "G".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadCase {
    pub id: String,
    pub nature: LoadNature,
    pub description: String,
}

/// Carga linear distribuída em barra, no sentido da gravidade (N/m, positivo para baixo).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemberLoad {
    pub id: Id,
    pub element: Id,
    pub case: String,
    pub q: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitState {
    /// Estado-limite último (ELU / ULS).
    Uls,
    /// Estado-limite de serviço (ELS / SLS).
    Sls,
}

/// Combinação de ações: soma de casos ponderados. Gerada pelas normas (`design-codes`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Combination {
    pub name: String,
    pub limit_state: LimitState,
    pub factors: Vec<(String, f64)>,
}
