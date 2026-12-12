//! Model input: nodes, elements, boundaries, external forces and solver settings.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::material::Material;
use crate::results::Solution;

/// Node with its undeformed coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub label: i64,
    pub coord: [f64; 3],
}

/// Two-node truss element.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Element {
    pub label: i64,
    /// Begin and end node labels.
    pub conn: [i64; 2],
    /// Cross-section area.
    pub area: f64,
    pub material: Material,
}

/// Displacement boundary of a node: `true` for a free (active) component, `false` for a
/// locked one. Nodes without a boundary are free in all three directions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boundary {
    pub node: i64,
    pub free: [bool; 3],
}

/// Reference external force of a node, one vector per load step. The applied force is the
/// reference force times the load proportionality factor (LPF) of the step; missing steps
/// have no force.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalForce {
    pub node: i64,
    pub steps: Vec<[f64; 3]>,
}

/// A setting given once for all load steps or once per step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PerStep<T> {
    All(T),
    Each(Vec<T>),
}

impl<T: Clone> PerStep<T> {
    pub(crate) fn get(&self, step: usize) -> Option<T> {
        match self {
            PerStep::All(v) => Some(v.clone()),
            PerStep::Each(v) => v.get(step).cloned(),
        }
    }
}

/// Ends a load step once `|x[component]| > max`. `component` counts from 1 over the active
/// degrees of freedom (in node-label order, x before y before z); 0 is the LPF.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct XLimit {
    pub component: i64,
    pub max: f64,
}

/// Solver settings, with TrussPy's names and defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Maximum number of increments.
    pub incs: PerStep<usize>,
    /// Optional limit that ends a step early.
    pub xlimit: PerStep<Option<XLimit>>,
    /// Maximum incremental displacement (each active component).
    pub du: f64,
    /// Maximum incremental LPF.
    pub dlpf: f64,
    /// Adaptive control of the incremental step width.
    pub stepcontrol: bool,
    /// Largest step width as a factor of the initial one.
    pub maxfac: f64,
    /// Smallest step width as a factor of the initial one.
    pub minfac: f64,
    /// Step width growth: `factor = 1 + (nfev − n) / nfev · increase`.
    pub increase: f64,
    /// Step width reduction after a failed increment: `dx = dx / reduce`.
    pub reduce: f64,
    /// Allowed overshoot of the incremental limits by a converged solution.
    pub dxtol: f64,
    /// Tolerance of the residual norm, in digits (`10^-ftol`).
    pub ftol: f64,
    /// Tolerance of the norm of the Newton update, in digits (`10^-xtol`).
    pub xtol: f64,
    /// Maximum number of recycles of an increment.
    pub cycl: usize,
    /// Maximum number of Newton-Raphson iterations.
    pub nfev: usize,
    /// Control component when `j_fixed`: counts from 1 over the active degrees of freedom
    /// followed by the LPF (`ndof1 + 1`); the sign gives the direction.
    pub j0: Option<i64>,
    /// Predict the control component with one linearized iteration at each increment.
    pub j_pre: bool,
    /// Keep the control component `j0` in every increment.
    pub j_fixed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            incs: PerStep::All(50),
            xlimit: PerStep::All(None),
            du: 0.02,
            dlpf: 0.02,
            stepcontrol: false,
            maxfac: 10.0,
            minfac: 1e-6,
            increase: 0.5,
            reduce: 8.0,
            dxtol: 1.000001,
            ftol: 8.0,
            xtol: 8.0,
            cycl: 4,
            nfev: 8,
            j0: None,
            j_pre: true,
            j_fixed: false,
        }
    }
}

/// Complete truss model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Model {
    pub nodes: Vec<Node>,
    pub elements: Vec<Element>,
    pub boundaries: Vec<Boundary>,
    pub forces: Vec<ExternalForce>,
    pub settings: Settings,
}

/// Why a model cannot be analysed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ModelError {
    #[error("the model has no nodes")]
    NoNodes,
    #[error("the model has no elements")]
    NoElements,
    #[error("node {0} is defined more than once")]
    DuplicateNode(i64),
    #[error("node {0} has a non-finite coordinate")]
    InvalidCoordinate(i64),
    #[error("element {0} is defined more than once")]
    DuplicateElement(i64),
    #[error("element {element} refers to node {node}, which does not exist")]
    UnknownElementNode { element: i64, node: i64 },
    #[error("element {0} has zero length")]
    ZeroLength(i64),
    #[error("element {0} has an invalid area or material")]
    InvalidProperties(i64),
    #[error("boundary refers to node {0}, which does not exist")]
    UnknownBoundaryNode(i64),
    #[error("node {0} has more than one boundary")]
    DuplicateBoundary(i64),
    #[error("external force refers to node {0}, which does not exist")]
    UnknownForceNode(i64),
    #[error("node {0} has more than one external force")]
    DuplicateForce(i64),
    #[error("external force at node {0} is not finite")]
    InvalidForce(i64),
    #[error("the model has no free degree of freedom")]
    NoActiveDof,
    #[error("invalid settings: {0}")]
    InvalidSettings(String),
}

impl Model {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_node(&mut self, label: i64, coord: [f64; 3]) -> &mut Self {
        self.nodes.push(Node { label, coord });
        self
    }

    pub fn add_element(
        &mut self,
        label: i64,
        conn: [i64; 2],
        area: f64,
        material: Material,
    ) -> &mut Self {
        self.elements.push(Element {
            label,
            conn,
            area,
            material,
        });
        self
    }

    pub fn add_boundary(&mut self, node: i64, free: [bool; 3]) -> &mut Self {
        self.boundaries.push(Boundary { node, free });
        self
    }

    /// External force of a single-step model.
    pub fn add_force(&mut self, node: i64, force: [f64; 3]) -> &mut Self {
        self.add_force_steps(node, vec![force])
    }

    /// External force with one vector per load step.
    pub fn add_force_steps(&mut self, node: i64, steps: Vec<[f64; 3]>) -> &mut Self {
        self.forces.push(ExternalForce { node, steps });
        self
    }

    /// Number of load steps: the longest list of step forces (at least 1).
    pub fn nsteps(&self) -> usize {
        self.forces
            .iter()
            .map(|f| f.steps.len())
            .max()
            .unwrap_or(0)
            .max(1)
    }

    /// Runs the path-following analysis over all load steps.
    pub fn run(&self) -> Result<Solution, ModelError> {
        let sys = crate::solver::System::build(self)?;
        Ok(crate::solver::run(&sys, self))
    }

    /// Checks the model and returns the node labels in solver order (sorted).
    pub(crate) fn validate(&self) -> Result<Vec<i64>, ModelError> {
        if self.nodes.is_empty() {
            return Err(ModelError::NoNodes);
        }
        if self.elements.is_empty() {
            return Err(ModelError::NoElements);
        }
        let mut coords = BTreeMap::new();
        for n in &self.nodes {
            if coords.insert(n.label, n.coord).is_some() {
                return Err(ModelError::DuplicateNode(n.label));
            }
            if !n.coord.iter().all(|c| c.is_finite()) {
                return Err(ModelError::InvalidCoordinate(n.label));
            }
        }
        let mut seen = BTreeSet::new();
        for e in &self.elements {
            if !seen.insert(e.label) {
                return Err(ModelError::DuplicateElement(e.label));
            }
            let mut xs = [[0.0; 3]; 2];
            for (k, node) in e.conn.iter().enumerate() {
                xs[k] = *coords.get(node).ok_or(ModelError::UnknownElementNode {
                    element: e.label,
                    node: *node,
                })?;
            }
            let len2: f64 = (0..3).map(|i| (xs[1][i] - xs[0][i]).powi(2)).sum();
            if len2 == 0.0 {
                return Err(ModelError::ZeroLength(e.label));
            }
            if !(e.area.is_finite() && e.material.is_valid()) {
                return Err(ModelError::InvalidProperties(e.label));
            }
        }
        let mut seen = BTreeSet::new();
        for b in &self.boundaries {
            if !coords.contains_key(&b.node) {
                return Err(ModelError::UnknownBoundaryNode(b.node));
            }
            if !seen.insert(b.node) {
                return Err(ModelError::DuplicateBoundary(b.node));
            }
        }
        let mut seen = BTreeSet::new();
        for f in &self.forces {
            if !coords.contains_key(&f.node) {
                return Err(ModelError::UnknownForceNode(f.node));
            }
            if !seen.insert(f.node) {
                return Err(ModelError::DuplicateForce(f.node));
            }
            if !f.steps.iter().flatten().all(|v| v.is_finite()) {
                return Err(ModelError::InvalidForce(f.node));
            }
        }
        self.validate_settings()?;
        Ok(coords.into_keys().collect())
    }

    fn validate_settings(&self) -> Result<(), ModelError> {
        let s = &self.settings;
        let bad = |m: &str| Err(ModelError::InvalidSettings(m.to_string()));
        for step in 0..self.nsteps() {
            if s.incs.get(step).is_none() {
                return bad("`incs` has fewer entries than load steps");
            }
            if s.xlimit.get(step).is_none() {
                return bad("`xlimit` has fewer entries than load steps");
            }
        }
        if !(s.du > 0.0 && s.dlpf > 0.0) {
            return bad("`du` and `dlpf` must be positive");
        }
        if s.nfev < 2 {
            return bad("`nfev` must be at least 2");
        }
        if s.cycl == 0 {
            return bad("`cycl` must be at least 1");
        }
        if s.stepcontrol && !(s.reduce > 0.0 && s.minfac > 0.0 && s.maxfac >= s.minfac) {
            return bad("step control needs `reduce` > 0 and 0 < `minfac` ≤ `maxfac`");
        }
        if s.j_fixed && s.j0.is_none_or(|j| j == 0) {
            return bad("`j_fixed` needs a non-zero control component `j0`");
        }
        Ok(())
    }
}
