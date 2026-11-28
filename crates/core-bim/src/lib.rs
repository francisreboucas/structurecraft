//! `core-bim`: o modelo físico BIM e sua história.
//!
//! Princípios:
//! - **IDs estáveis** (UUID) para toda entidade; nomes/marcas ("V101", "P1") são atributos.
//! - **Toda mutação é um `Op` reversível** com estado `before`/`after` (diff explícito).
//!   Isso dá undo/redo, dry-run, preview para agentes e concorrência otimista de graça.
//! - **Journal append-only** com autoria (`human` vs `agent:<modelo>`), origem (GUI/CLI/MCP)
//!   e intenção declarada. Undo é registrado como transação compensatória, nunca apaga história.
//! - Núcleo **estável e pequeno**; dados específicos de domínio (armaduras, parâmetros de
//!   ligação) vivem em `Element::ext` com chaves namespaced, tipadas pelos crates de domínio.

pub mod document;
pub mod element;
pub mod error;
pub mod loads;
pub mod model;
pub mod section;
pub mod tx;

pub use document::{Document, FILE_EXTENSION, FORMAT_VERSION, MAX_FILE_BYTES};
pub use element::{Element, ElementKind, Id, MaterialFamily, MaterialRef, MemberKind, SectionRef};
pub use error::BimError;
pub use geom_kernel::{Line3, Point3, Tolerance};
pub use loads::{Combination, LimitState, LoadCase, LoadNature, MemberLoad};
pub use model::{Entity, EntityKey, Issue, Level, Model, Op, ProjectInfo, Severity};
pub use section::{MemberProperties, SectionProperties};
pub use tx::{Author, Origin, Transaction, TxKind, TxMeta, now_ms};
