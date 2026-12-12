//! `nonlinear-truss`: geometrically and materially nonlinear analysis of 3D trusses with a
//! path-following (arc-length type) solver.
//!
//! This crate is a Rust port of [TrussPy](https://github.com/adtzlr/trusspy) by Andreas
//! Dutzler (Graz University of Technology), distributed under GPL-3.0-or-later like
//! StructureCraft. The numerics follow TrussPy 3.0 step by step so that both give the same
//! equilibrium paths (the tests compare against results produced by TrussPy itself):
//!
//! - **Element**: two-node truss with large displacements; strain is the nominal strain
//!   `λ − 1` with stretch `λ = l / L`, the force acts along the deformed axis and the tangent
//!   stiffness carries the geometric (initial stress) term `N / l · (I − n⊗n)`.
//! - **Materials**: linear elastic, and elastic-plastic with linear isotropic hardening
//!   (return mapping with the state committed only at converged increments).
//! - **Solver**: the unknowns are the active displacements extended by the load proportionality
//!   factor (LPF). Each increment limits one component of the incremental solution (the
//!   *control component*, chosen as the one with the largest increment relative to its limit
//!   unless fixed by the user), solves the extended system with Newton-Raphson, recycles the
//!   increment when the control component changes, and optionally adapts the step width.
//! - **Steps**: external forces may hold several load steps; the load reached at the end of a
//!   step stays as a constant part of the forces of the following ones.
//!
//! Differences to TrussPy: plotting and the Markdown log are not ported (each increment carries
//! its solver diagnostics instead), a singular Jacobian ends the Newton iterations as
//! non-converged instead of producing NaN, and the initial state reports a stretch of 1.

mod linalg;
mod material;
mod model;
mod results;
mod solver;

pub use material::Material;
pub use model::{
    Boundary, Element, ExternalForce, Model, ModelError, Node, PerStep, Settings, XLimit,
};
pub use results::{
    Diagnostics, ElementResult, Increment, Quantity, Solution, StepSummary, Termination,
};
