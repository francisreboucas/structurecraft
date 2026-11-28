use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Author, BimError, Id, Model, Op, Origin, Transaction, TxKind, TxMeta, now_ms};

pub const FORMAT_NAME: &str = "structurecraft";
pub const FORMAT_VERSION: u32 = 1;

/// Modelo + história. É o que vai para disco (`*.scjson`).
///
/// MVP: JSON único legível (diff-friendly em git). Fase 2: container com journal
/// em arquivo separado append-only e snapshots, para modelos grandes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    pub format: String,
    pub format_version: u32,
    pub model: Model,
    /// Journal append-only: inclui undos/redos como transações compensatórias.
    pub journal: Vec<Transaction>,
    undo_stack: Vec<Id>,
    redo_stack: Vec<Id>,
}

impl Document {
    pub fn new(model: Model) -> Self {
        Self {
            format: FORMAT_NAME.into(),
            format_version: FORMAT_VERSION,
            model,
            journal: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn load(path: &Path) -> Result<Self, BimError> {
        let text = std::fs::read_to_string(path)?;
        let doc: Document = serde_json::from_str(&text)?;
        if doc.format != FORMAT_NAME {
            return Err(BimError::UnsupportedFile(format!(
                "format '{}'",
                doc.format
            )));
        }
        if doc.format_version > FORMAT_VERSION {
            return Err(BimError::UnsupportedFile(format!(
                "format_version {} (this build supports up to {FORMAT_VERSION})",
                doc.format_version
            )));
        }
        Ok(doc)
    }

    /// Escrita atômica (arquivo temporário + rename).
    pub fn save(&self, path: &Path) -> Result<(), BimError> {
        let tmp = path.with_extension("scjson.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    fn find(&self, id: Id) -> Option<&Transaction> {
        self.journal.iter().find(|t| t.meta.id == id)
    }

    fn record(&mut self, meta: TxMeta, ops: Vec<Op>) -> Result<&Transaction, BimError> {
        if meta.base_revision != self.model.revision {
            return Err(BimError::StaleRevision {
                base: meta.base_revision,
                current: self.model.revision,
            });
        }
        self.model.apply_all(&ops)?;
        self.journal.push(Transaction { meta, ops });
        Ok(self.journal.last().expect("just pushed"))
    }

    /// Commit de transação normal: limpa a pilha de redo.
    pub fn commit(&mut self, mut meta: TxMeta, ops: Vec<Op>) -> Result<&Transaction, BimError> {
        meta.kind = TxKind::Normal;
        let id = meta.id;
        self.record(meta, ops)?;
        self.undo_stack.push(id);
        self.redo_stack.clear();
        Ok(self.journal.last().expect("just pushed"))
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn undo(&mut self, author: Author, origin: Origin) -> Result<&Transaction, BimError> {
        let target = *self.undo_stack.last().ok_or(BimError::NothingToUndo)?;
        let orig = self.find(target).ok_or(BimError::NothingToUndo)?;
        let ops: Vec<Op> = orig.ops.iter().rev().map(Op::inverse).collect();
        let meta = TxMeta {
            id: Id::new(),
            author,
            proposed_by: None,
            origin,
            intent: format!("undo: {}", orig.meta.intent),
            timestamp_ms: now_ms(),
            base_revision: self.model.revision,
            kind: TxKind::Undo { of: target },
        };
        self.record(meta, ops)?;
        self.undo_stack.pop();
        self.redo_stack.push(target);
        Ok(self.journal.last().expect("just pushed"))
    }

    pub fn redo(&mut self, author: Author, origin: Origin) -> Result<&Transaction, BimError> {
        let target = *self.redo_stack.last().ok_or(BimError::NothingToRedo)?;
        let orig = self.find(target).ok_or(BimError::NothingToRedo)?;
        let ops = orig.ops.clone();
        let meta = TxMeta {
            id: Id::new(),
            author,
            proposed_by: None,
            origin,
            intent: format!("redo: {}", orig.meta.intent),
            timestamp_ms: now_ms(),
            base_revision: self.model.revision,
            kind: TxKind::Redo { of: target },
        };
        self.record(meta, ops)?;
        self.redo_stack.pop();
        self.undo_stack.push(target);
        Ok(self.journal.last().expect("just pushed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Element, ElementKind, Entity, Level, MaterialFamily, MaterialRef, MemberKind, SectionRef,
    };
    use geom_kernel::{Line3, Point3};

    fn human() -> Author {
        Author::Human {
            user: "test".into(),
        }
    }

    fn meta(doc: &Document) -> TxMeta {
        TxMeta {
            id: Id::new(),
            author: human(),
            proposed_by: None,
            origin: Origin::Cli,
            intent: "test".into(),
            timestamp_ms: 0,
            base_revision: doc.model.revision,
            kind: TxKind::Normal,
        }
    }

    fn beam() -> Element {
        Element {
            id: Id::new(),
            name: Some("V1".into()),
            level: None,
            material: MaterialRef {
                family: MaterialFamily::Steel,
                grade: "A572-50".into(),
            },
            kind: ElementKind::Member {
                kind: MemberKind::Beam,
                axis: Line3::new(Point3::new(0.0, 0.0, 3.0), Point3::new(6.0, 0.0, 3.0)),
                section: SectionRef::Catalog {
                    designation: "W250x25.3".into(),
                },
            },
            ext: Default::default(),
        }
    }

    #[test]
    fn commit_undo_redo_keeps_audit_trail() {
        let mut doc = Document::new(Model::new("t", "pt-BR"));
        let b = beam();
        let m = meta(&doc);
        doc.commit(
            m,
            vec![Op::Insert {
                after: Entity::Element(b.clone()),
            }],
        )
        .unwrap();
        assert_eq!(doc.model.elements.len(), 1);
        doc.undo(human(), Origin::Cli).unwrap();
        assert!(doc.model.elements.is_empty());
        doc.redo(human(), Origin::Cli).unwrap();
        assert_eq!(doc.model.elements.len(), 1);
        assert_eq!(
            doc.journal.len(),
            3,
            "undo/redo are journaled, never erased"
        );
        assert_eq!(doc.model.revision, 3);
    }

    #[test]
    fn batch_is_atomic_and_preconditions_hold() {
        let mut doc = Document::new(Model::new("t", "pt-BR"));
        let b = beam();
        let lvl = Level {
            id: Id::new(),
            name: "L1".into(),
            elevation: 3.0,
        };
        let ops = vec![
            Op::Insert {
                after: Entity::Level(lvl),
            },
            Op::Insert {
                after: Entity::Element(b.clone()),
            },
            Op::Insert {
                after: Entity::Element(b),
            }, // duplicado => falha
        ];
        let m = meta(&doc);
        assert!(doc.commit(m, ops).is_err());
        assert!(doc.model.levels.is_empty() && doc.model.elements.is_empty());
        assert_eq!(doc.model.revision, 0);
    }

    #[test]
    fn stale_revision_rejected() {
        let mut doc = Document::new(Model::new("t", "pt-BR"));
        let mut m = meta(&doc);
        m.base_revision = 7;
        let err = doc
            .commit(
                m,
                vec![Op::Insert {
                    after: Entity::Element(beam()),
                }],
            )
            .unwrap_err();
        assert!(matches!(err, BimError::StaleRevision { .. }));
    }
}
