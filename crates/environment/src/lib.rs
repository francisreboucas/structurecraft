//! `environment`: the regional environment a project works in (RFC 0014) and the bridge from the
//! model to the domains.
//!
//! - [`workspace`]: the design codes, combination rules, units, materials, catalogs and naming
//!   conventions of each region.
//! - [`section`]: the properties of a section, from the domain its family belongs to.
//! - [`resolver`]: section and material properties of the model's elements, from the catalogs
//!   and the domains, for the analysis engine and everything downstream.
//!
//! It sits above the design-code crates and below `deliverables` and `app-api`.

pub mod resolver;
pub mod section;
pub mod workspace;

/// The environment folders and their admission (RFC 0014).
pub use environment_files as files;
