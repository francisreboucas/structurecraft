//! Derived geometry for the 3D view.
//!
//! Boundary representation [`Solid`]s (planar polygon faces) that feed the
//! 3D renderer: triangulation, outline and silhouette edges, smooth
//! shading of curved surfaces, ray casts, the parts of connections
//! ([`parts`]) and boolean operations ([`csg`]).

pub mod csg;
mod kinds;
mod look;
mod model;
pub mod parts;
pub mod polygon;
mod solid;

pub use kinds::{Category, DetailLevel, DetailLevels, ElementId};
pub use look::{Pattern, PatternFill, ShadingSettings, VisualStyle};
pub use model::ModelGeometry;
pub use solid::{Face, Look, Ray, Solid, curved_facets, join_pieces, plane_axes};

pub use glam::{DVec2, DVec3};
