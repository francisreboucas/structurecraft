//! `design-codes`: contrato estável entre o motor e as normas.
//!
//! Uma norma é um `impl DesignCode` registrado no `CodeRegistry`. Implementações vivem
//! nos crates de domínio (`steel-domain::nbr8800`, `concrete-domain::nbr6118`) ou em crates
//! externos de terceiros — o contrato é o que estabilizamos (semver), não as implementações.
//!
//! Regras de contribuição para normas (ver CONTRIBUTING):
//! 1. Toda verificação cita a cláusula (`clause`) e emite chave i18n (`check`).
//! 2. Toda hipótese simplificadora vira `notes` (chave i18n) visível ao usuário.
//! 3. Todo PR inclui casos de benchmark com valores de referência (livro/norma/exemplo resolvido).

pub mod nbr8681;

use analysis_engine::MemberResult;
use core_bim::{Combination, Element, Id, LimitState, LoadCase, MaterialFamily, MemberProperties};
use i18n::Quantity;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pass,
    Fail,
    NotApplicable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckResult {
    pub element: Id,
    pub element_label: String,
    pub code: String,
    pub clause: String,
    /// Chave i18n da verificação ("check.bending").
    pub check: String,
    pub combination: String,
    pub quantity: Quantity,
    /// Solicitação de cálculo (SI).
    pub demand: f64,
    /// Resistência / limite de cálculo (SI).
    pub capacity: f64,
    pub utilization: f64,
    pub status: CheckStatus,
    /// Chaves i18n de hipóteses/observações.
    pub notes: Vec<String>,
}

pub struct CheckContext<'a> {
    pub element: &'a Element,
    pub props: &'a MemberProperties,
    pub results: Vec<&'a MemberResult>,
}

impl CheckContext<'_> {
    /// Resultado governante para uma grandeza em um estado-limite.
    pub fn governing(
        &self,
        ls: LimitState,
        f: impl Fn(&MemberResult) -> f64,
    ) -> Option<&MemberResult> {
        self.results
            .iter()
            .copied()
            .filter(|r| r.limit_state == ls)
            .max_by(|a, b| f(a).abs().total_cmp(&f(b).abs()))
    }

    /// Construtor de `CheckResult` que padroniza utilização e status.
    #[allow(clippy::too_many_arguments)]
    pub fn result(
        &self,
        code: &str,
        clause: &str,
        check: &str,
        combination: &str,
        quantity: Quantity,
        demand: f64,
        capacity: f64,
        notes: &[&str],
    ) -> CheckResult {
        let utilization = if capacity > 0.0 {
            demand.abs() / capacity
        } else {
            f64::INFINITY
        };
        CheckResult {
            element: self.element.id,
            element_label: self.element.label(),
            code: code.into(),
            clause: clause.into(),
            check: check.into(),
            combination: combination.into(),
            quantity,
            demand,
            capacity,
            utilization,
            status: if utilization <= 1.0 {
                CheckStatus::Pass
            } else {
                CheckStatus::Fail
            },
            notes: notes.iter().map(|s| s.to_string()).collect(),
        }
    }
}

/// Contrato de norma. Mantido pequeno de propósito: cada método novo é breaking change
/// para implementações de terceiros (adicionar com default impl quando possível).
pub trait DesignCode: Send + Sync {
    /// Identificador estável e versionado: "nbr8800:2008".
    fn id(&self) -> &'static str;
    /// Aliases aceitos na CLI/MCP: ["nbr8800"].
    fn aliases(&self) -> &'static [&'static str] {
        &[]
    }
    fn family(&self) -> MaterialFamily;
    /// Regras de combinação (default: NBR 8681). Normas estrangeiras sobrescrevem.
    fn combinations(&self, cases: &[LoadCase]) -> Vec<Combination> {
        nbr8681::normal_combinations(cases)
    }
    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult>;
}

#[derive(Default)]
pub struct CodeRegistry {
    codes: Vec<Box<dyn DesignCode>>,
}

impl CodeRegistry {
    pub fn register(&mut self, code: Box<dyn DesignCode>) {
        self.codes.push(code);
    }

    pub fn get(&self, name: &str) -> Option<&dyn DesignCode> {
        let n = name.to_ascii_lowercase();
        self.codes
            .iter()
            .map(|c| c.as_ref())
            .find(|c| c.id() == n || c.aliases().contains(&n.as_str()))
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.codes.iter().map(|c| c.id()).collect()
    }
}
