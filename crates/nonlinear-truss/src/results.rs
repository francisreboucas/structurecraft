//! Results: one record per increment of the equilibrium path.

use serde::{Deserialize, Serialize};

/// Result of one element at an increment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElementResult {
    pub label: i64,
    /// `λ = l / L`.
    pub stretch: f64,
    /// Nominal stress.
    pub stress: f64,
    /// Normal force (positive in tension).
    pub force: f64,
    /// Material state after the increment: `[current yield stress, plastic strain]` (zeros for
    /// elastic materials and before the first yield).
    pub state: [f64; 2],
}

/// How the solution of an increment went.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Diagnostics {
    /// Cycles used (1 + recycles).
    pub cycles: usize,
    /// Newton-Raphson iterations of the last cycle, including the prediction.
    pub iterations: usize,
    /// Control component of the last cycle (signed, counting from 1; `ndof1 + 1` is the LPF).
    pub control: i64,
    /// Residual norm at the end of the last cycle.
    pub residual_norm: f64,
    /// Incremental limit of the displacements used by the last cycle.
    pub du: f64,
    /// Incremental limit of the LPF used by the last cycle.
    pub dlpf: f64,
}

/// State of the truss at one point of the equilibrium path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Increment {
    /// Load step (from 1); 0 for the initial state.
    pub step: usize,
    /// Load proportionality factor of the step.
    pub lpf: f64,
    /// Whether the increment converged. A step that stops on an error still records its last
    /// (non-converged) iterate, as TrussPy does.
    pub converged: bool,
    /// Displacements per node, in [`Solution::node_labels`] order.
    pub displacements: Vec<[f64; 3]>,
    /// Internal (element) forces per node.
    pub internal_forces: Vec<[f64; 3]>,
    /// Applied external forces per node: constant part of previous steps + LPF × step forces.
    pub external_forces: Vec<[f64; 3]>,
    /// Element results in model order.
    pub elements: Vec<ElementResult>,
    /// Solver information; `None` for the initial state.
    pub diagnostics: Option<Diagnostics>,
}

/// Why a load step ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Termination {
    /// All increments of the step were used.
    IncrementsExhausted,
    /// The [`crate::XLimit`] of the step was exceeded.
    LimitReached,
    /// Newton-Raphson failed and the maximum number of recycles was reached (TrussPy ERROR 1).
    RecyclesExhausted,
    /// Newton-Raphson failed and the control component did not change (TrussPy ERROR 2).
    NotConverged,
}

impl Termination {
    /// Whether the step ended because the solver failed.
    pub fn is_error(self) -> bool {
        matches!(
            self,
            Termination::RecyclesExhausted | Termination::NotConverged
        )
    }
}

/// End of a load step.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StepSummary {
    pub step: usize,
    pub increments: usize,
    /// LPF of the last increment: this multiple of the step forces stays applied in later steps.
    pub lpf_end: f64,
    pub termination: Termination,
}

/// Quantity of a node or of the path, for history and path curves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quantity {
    /// Displacement component 0, 1, 2 (x, y, z).
    Displacement(usize),
    /// Internal force component 0, 1, 2 (TrussPy's "Force").
    InternalForce(usize),
    /// External force component 0, 1, 2.
    ExternalForce(usize),
    /// Load proportionality factor.
    Lpf,
    /// Index of the increment.
    Increment,
}

/// Full result of an analysis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Solution {
    /// Node labels in result order (sorted).
    pub node_labels: Vec<i64>,
    /// Labels of the active degrees of freedom as `(node, component)`, in the order of the
    /// solver's unknowns (and of `XLimit::component` and `Settings::j0`).
    pub active_dofs: Vec<(i64, usize)>,
    /// Initial state followed by every increment of every step.
    pub increments: Vec<Increment>,
    pub steps: Vec<StepSummary>,
}

impl Solution {
    /// Index of a node in the per-node result vectors.
    pub fn node_index(&self, label: i64) -> Option<usize> {
        self.node_labels.binary_search(&label).ok()
    }

    /// Value of `q` at `node` in increment `inc`.
    pub fn value(&self, inc: usize, node: i64, q: Quantity) -> Option<f64> {
        let r = self.increments.get(inc)?;
        let n = || self.node_index(node);
        Some(match q {
            Quantity::Displacement(c) => *r.displacements[n()?].get(c)?,
            Quantity::InternalForce(c) => *r.internal_forces[n()?].get(c)?,
            Quantity::ExternalForce(c) => *r.external_forces[n()?].get(c)?,
            Quantity::Lpf => r.lpf,
            Quantity::Increment => inc as f64,
        })
    }

    /// History curve over all increments (TrussPy `plot_history`): `x` at node `nodes.0`
    /// against `y` at node `nodes.1`.
    pub fn history(&self, nodes: (i64, i64), x: Quantity, y: Quantity) -> Option<Vec<(f64, f64)>> {
        (0..self.increments.len())
            .map(|i| Some((self.value(i, nodes.0, x)?, self.value(i, nodes.1, y)?)))
            .collect()
    }

    /// Values of `q` along a path of nodes at increment `inc` (TrussPy `plot_path`).
    pub fn path(&self, inc: usize, nodes: &[i64], q: Quantity) -> Option<Vec<f64>> {
        nodes.iter().map(|n| self.value(inc, *n, q)).collect()
    }

    /// Last increment.
    pub fn last(&self) -> &Increment {
        self.increments
            .last()
            .expect("the initial state is always present")
    }
}
