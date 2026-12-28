//! `core-bim`: the physical BIM model and its history.
//!
//! Principles:
//! - **Stable IDs** (UUID) for every entity; names/marks ("B101", "C1") are attributes.
//! - **Every mutation is a reversible `Op`** with `before`/`after` state (explicit diff).
//!   This gives undo/redo, dry-run, agent previews and optimistic concurrency for free.
//! - **Append-only journal** with authorship (`human` vs `agent:<model>`), origin (GUI/CLI/MCP)
//!   and declared intent. Undo is recorded as a compensating transaction; history is never erased.
//! - **Small, stable core**; domain-specific data (reinforcement, connection parameters)
//!   lives in `Element::ext` under namespaced keys, typed by the domain crates.

pub mod annotation;
pub mod building;
pub mod detailing;
pub mod document;
pub mod element;
pub mod error;
pub mod geom;
pub mod grid;
pub mod loads;
pub mod model;
pub mod parametric;
pub mod section;
pub mod sheet;
pub mod tx;
pub mod underlay;

pub use annotation::{
    Anchor, AnchorTarget, Annotation, AnnotationKind, AnnotationState, DimensionDirection, End,
    TagField, ViewPlane, ViewRef, ViewSettings,
};
pub use building::{
    Actions, BuildingSettings, CorrosionProtection, Corrosivity, DefaultJoint, DesignCriteria,
    Durability, Identification, Joining, MaterialClasses, Occupancy, Stability, SteelFabrication,
    StructuralSystem, SystemMaterial, Wind, WindClass,
};
pub use detailing::{
    BoltSystem, ColumnSplice, ConcreteDetailing, DetailingSettings, LapStagger, LevelOfDetail,
    Marks, StirrupHooks, TopBarRule,
};
pub use document::{
    Document, FILE_EXTENSION, FORMAT_VERSION, MAX_FILE_BYTES, MergeConflict, MergeReport,
};
pub use element::{
    Element, ElementKind, EndRelease, Id, MaterialFamily, MaterialRef, MemberKind, Releases,
    RoofSpan, SectionRef,
};
pub use error::BimError;
pub use geom::{Line3, Point3, Tolerance};
pub use grid::{GridCurve, GridLook, GridNode, GridShape, LinePattern};
pub use loads::{
    Approach, Combination, CombinationSettings, ExceptionalCompanions, ImposedDisplacement,
    LimitState, LoadCase, LoadCategory, LoadDirection, LoadNature, MemberLoad, MemberLoadKind,
    Nbr8681Settings, NodalLoad, PanelLoad, PanelLoadDirection, PanelLoadKind, SpecialCompanions,
    TwinRule,
};
pub use model::{
    Entity, EntityKey, EnvironmentSnapshot, GridDirection, GridLine, Issue, Level, MemberType,
    Model, Op, ProjectInfo, RoofPlane, Severity, WallFrame, on_panel, panel_outline,
};
pub use parametric::{ParametricSection, default_corner_radius};
pub use section::{ChannelGeometry, Fabrication, MemberProperties, SectionProperties, ShapeClass};
pub use sheet::{
    ImageFile, Margins, Paper, Sheet, SheetContent, SheetItem, SheetRevision, SheetTable,
    TitleBlockFile, Variable,
};
pub use tx::{Author, Origin, Transaction, TxKind, TxMeta, now_ms};
pub use underlay::{Underlay, UnderlayLayer, UnderlayText};
