//! `design-codes`: stable contract between the engine and the design codes.
//!
//! A design code is an `impl DesignCode` registered in the `CodeRegistry`. Implementations live
//! in the domain crates (`steel-domain::nbr8800`, `concrete-domain::nbr6118`) or in external
//! third-party crates — the contract is what we stabilize (semver), not the implementations.
//!
//! Contribution rules for design codes (see CONTRIBUTING):
//! 1. Every check cites its clause (`clause`) and emits an i18n key (`check`).
//! 2. Every simplifying assumption becomes a user-visible `notes` entry (i18n key).
//! 3. Every PR includes benchmark cases with reference values (textbook/standard/worked example).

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
    /// i18n key of the check ("check.bending").
    pub check: String,
    pub combination: String,
    pub quantity: Quantity,
    /// Design demand (SI).
    pub demand: f64,
    /// Design resistance / limit (SI).
    pub capacity: f64,
    pub utilization: f64,
    pub status: CheckStatus,
    /// i18n keys of assumptions/remarks.
    pub notes: Vec<String>,
}

pub struct CheckContext<'a> {
    pub element: &'a Element,
    pub props: &'a MemberProperties,
    pub results: Vec<&'a MemberResult>,
}

impl CheckContext<'_> {
    /// Governing result for a quantity in a limit state.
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

    /// `CheckResult` builder that standardizes utilization and status.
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

/// Design code contract. Kept small on purpose: every new method is a breaking change
/// for third-party implementations (add it with a default impl when possible).
pub trait DesignCode: Send + Sync {
    /// Stable, versioned identifier: "nbr8800:2008".
    fn id(&self) -> &'static str;
    /// Aliases accepted by the CLI/MCP: ["nbr8800"].
    fn aliases(&self) -> &'static [&'static str] {
        &[]
    }
    fn family(&self) -> MaterialFamily;
    /// Combination rules (default: NBR 8681). Foreign codes override this.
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
