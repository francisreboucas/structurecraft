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

pub mod combinations;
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
    /// Calculation record: inputs and intermediate values, in order, ending with the
    /// resistance. Older results and third-party codes may leave it empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<CheckStep>,
}

impl CheckResult {
    /// Attaches the calculation record.
    pub fn with_steps(mut self, steps: Vec<CheckStep>) -> Self {
        self.steps = steps;
        self
    }

    /// Reassigns the result to another element (a connection checked with its member's forces).
    pub fn on(mut self, e: &Element) -> Self {
        self.element = e.id;
        self.element_label = e.label();
        self
    }
}

/// One line of a calculation record: a symbol as written in the code, what it is, the formula
/// used (empty for input data) and its value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckStep {
    /// Symbol as written in the code ("MRd", "λ0", "χ").
    pub symbol: String,
    /// i18n key of the description ("step.fy").
    pub label: String,
    /// Formula in plain text with the code's symbols ("Zx · fy / γa1").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub formula: String,
    /// Value in SI.
    pub value: f64,
    /// How to show the value: a physical quantity (formatted in the user's units) or a fixed
    /// unit with a factor from SI (e.g. cm³ = 1e6) and decimals.
    pub unit: StepUnit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StepUnit {
    Quantity {
        quantity: Quantity,
    },
    Fixed {
        factor: f64,
        unit: String,
        decimals: usize,
    },
}

impl CheckStep {
    /// A value formatted as a physical quantity.
    pub fn q(symbol: &str, label: &str, formula: &str, value: f64, quantity: Quantity) -> Self {
        Self {
            symbol: symbol.into(),
            label: label.into(),
            formula: formula.into(),
            value,
            unit: StepUnit::Quantity { quantity },
        }
    }

    /// A value in a fixed unit (`factor` converts from SI).
    pub fn fixed(
        symbol: &str,
        label: &str,
        formula: &str,
        value: f64,
        factor: f64,
        unit: &str,
        decimals: usize,
    ) -> Self {
        Self {
            symbol: symbol.into(),
            label: label.into(),
            formula: formula.into(),
            value,
            unit: StepUnit::Fixed {
                factor,
                unit: unit.into(),
                decimals,
            },
        }
    }

    /// A dimensionless value.
    pub fn number(symbol: &str, label: &str, formula: &str, value: f64, decimals: usize) -> Self {
        Self::fixed(symbol, label, formula, value, 1.0, "", decimals)
    }
}

pub struct CheckContext<'a> {
    pub element: &'a Element,
    pub props: &'a MemberProperties,
    pub results: Vec<&'a MemberResult>,
    /// The building's settings (RFC 0013), when the model has them: default exposure class,
    /// deflection limits.
    pub building: Option<&'a core_bim::BuildingSettings>,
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

    /// A result saying that `code` does not check this member's section (a steel hollow
    /// section or bar, RFC 0003): reported as not applicable under `check.not_covered`, so it
    /// is listed and counted instead of reading as a pass.
    pub fn not_covered(&self, code: &str, note: &str) -> CheckResult {
        CheckResult {
            element: self.element.id,
            element_label: self.element.label(),
            code: code.into(),
            clause: String::new(),
            check: "check.not_covered".into(),
            combination: String::new(),
            quantity: Quantity::Ratio,
            demand: 0.0,
            capacity: 0.0,
            utilization: 0.0,
            status: CheckStatus::NotApplicable,
            notes: vec![note.into()],
            steps: vec![],
        }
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
            steps: vec![],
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
    /// Checks of a connection element (`ElementKind::Connection`) whose supported member is
    /// `ctx.element`; results belong to the connection. None by default.
    fn check_connection(&self, _ctx: &CheckContext, _connection: &Element) -> Vec<CheckResult> {
        vec![]
    }
    /// Checks of a footing (`ElementKind::Footing`) under the column `ctx.element`; results
    /// belong to the footing. None by default.
    fn check_footing(&self, _ctx: &CheckContext, _footing: &Element) -> Vec<CheckResult> {
        vec![]
    }
    /// Checks of a strip footing (`ElementKind::StripFooting`) carrying the walls and columns of
    /// `on` (their bases on its axis); results belong to the footing. None by default.
    fn check_strip_footing(&self, _on: &[CheckContext], _footing: &Element) -> Vec<CheckResult> {
        vec![]
    }
    /// Checks of a pile cap (`ElementKind::PileCap`) under the column `ctx.element` and of the
    /// `piles` under it; each result belongs to the cap or to one pile. None by default.
    fn check_pile_cap(
        &self,
        _ctx: &CheckContext,
        _cap: &Element,
        _piles: &[&Element],
    ) -> Vec<CheckResult> {
        vec![]
    }
    /// Punching of `slab` around the column `ctx.element` that supports it without beams;
    /// `above` is the column standing on the slab there, if any. None by default.
    fn check_slab_punching(
        &self,
        _ctx: &CheckContext,
        _slab: &Element,
        _above: Option<&CheckContext>,
    ) -> Vec<CheckResult> {
        vec![]
    }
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
