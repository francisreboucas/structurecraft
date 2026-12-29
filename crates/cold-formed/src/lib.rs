//! Cold-formed steel members: ABNT NBR 14762:2010 checks, with the series and section properties of
//! ABNT NBR 6355:2012 (RFC 0020).
//!
//! - [`nbr6355`]: the geometric properties of the sections.
//! - [`buckling`]: the elastic local and distortional buckling loads the checks start from.
//! - [`nbr14762`]: the resistances. It uses the other two, which do not know each other.
//!
//! All quantities at this interface are SI: m, Pa, N and N·m.

pub mod buckling;
pub mod nbr14762;
pub mod nbr6355;
mod section;

pub use section::{InvalidSection, Section};
