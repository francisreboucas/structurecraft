use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Author, BimError, Id, Model, Op, Origin, Transaction, TxKind, TxMeta, now_ms};

/// Extensão dos arquivos de projeto.
pub const FILE_EXTENSION: &str = "stcad";

/// Versão do formato `.stcad`. Incremente quando o schema mudar de forma que builds antigos
/// não leiam ou descartem dados; campos novos levam `#[serde(default)]` para que arquivos
/// antigos continuem abrindo.
/// 1: formato inicial (modelo, journal de autoria, pilhas de undo/redo).
pub const FORMAT_VERSION: u32 = 1;

/// Maior arquivo de projeto aceito, em bytes. Arquivos são entrada hostil: o tamanho é
/// conferido antes de ler.
pub const MAX_FILE_BYTES: u64 = 1 << 30;

/// Modelo + história. É o que vai para disco, dentro do envelope de [`ProjectFile`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    pub model: Model,
    /// Journal append-only: inclui undos/redos como transações compensatórias.
    #[serde(default)]
    pub journal: Vec<Transaction>,
    #[serde(default)]
    undo_stack: Vec<Id>,
    #[serde(default)]
    redo_stack: Vec<Id>,
}

/// Envelope do arquivo `.stcad`: um documento RON versionado, no mesmo padrão do `.ccad`
/// do ConstructCraft (`format_version`, `generator`, `project`).
#[derive(Serialize)]
struct ProjectFileRef<'a> {
    format_version: u32,
    generator: String,
    project: &'a Document,
}

#[derive(Deserialize)]
struct ProjectFile {
    format_version: u32,
    #[allow(dead_code)]
    #[serde(default)]
    generator: String,
    project: Document,
}

impl Document {
    pub fn new(model: Model) -> Self {
        Self {
            model,
            journal: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    /// Texto RON do arquivo `.stcad`.
    pub fn to_ron(&self) -> Result<String, BimError> {
        let file = ProjectFileRef {
            format_version: FORMAT_VERSION,
            generator: format!("StructureCraft {}", env!("CARGO_PKG_VERSION")),
            project: self,
        };
        let config = ron::ser::PrettyConfig::new()
            .depth_limit(8)
            .indentor("  ".to_string())
            // LF em todo sistema: o mesmo projeto gera o mesmo arquivo no Windows e no Linux.
            .new_line(
                "
"
                .to_string(),
            );
        Ok(ron::ser::to_string_pretty(&file, config)?)
    }

    /// Lê o texto de um `.stcad`; recusa versões mais novas que este build.
    pub fn from_ron(text: &str) -> Result<Self, BimError> {
        let file: ProjectFile = ron::from_str(text)?;
        if file.format_version > FORMAT_VERSION {
            return Err(BimError::UnsupportedFile(format!(
                "format_version {} (this build supports up to {FORMAT_VERSION})",
                file.format_version
            )));
        }
        // Migrações por versão entram aqui (ver `ConstructCraft/crates/cc_core/src/persist.rs`).
        Ok(file.project)
    }

    pub fn load(path: &Path) -> Result<Self, BimError> {
        Self::from_ron(&read_text(path, MAX_FILE_BYTES)?)
    }

    /// Escrita atômica (arquivo temporário + rename): um save que falha nunca trunca o original.
    pub fn save(&self, path: &Path) -> Result<(), BimError> {
        let text = self.to_ron()?;
        let tmp = path.with_extension(format!("{FILE_EXTENSION}.tmp"));
        std::fs::write(&tmp, text)?;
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

/// Texto do arquivo em `path`, recusado acima de `max` bytes antes de ser lido.
fn read_text(path: &Path, max: u64) -> Result<String, BimError> {
    if std::fs::metadata(path)?.len() > max {
        return Err(BimError::TooLarge(max));
    }
    Ok(std::fs::read_to_string(path)?)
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
        let mut doc = Document::new(Model::new("t", "en-US"));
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
        let mut doc = Document::new(Model::new("t", "en-US"));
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
        let mut doc = Document::new(Model::new("t", "en-US"));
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

    #[test]
    fn stcad_round_trips_model_journal_and_ext() {
        let mut doc = Document::new(Model::new("t", "en-US"));
        let mut b = beam();
        b.ext.insert(
            "concrete.reinforcement".into(),
            serde_json::json!({ "bottom": { "count": 3, "diameter": 0.016 }, "cover": 0.03 }),
        );
        let m = meta(&doc);
        doc.commit(
            m,
            vec![Op::Insert {
                after: Entity::Element(b),
            }],
        )
        .unwrap();
        let id = doc.model.elements.keys().next().copied().unwrap();
        doc.undo(human(), Origin::Cli).unwrap();
        doc.redo(human(), Origin::Cli).unwrap();

        let text = doc.to_ron().unwrap();
        assert!(
            text.starts_with(
                "(
  format_version: 1,
  generator: \"StructureCraft "
            ),
            "{}",
            &text[..200]
        );
        let back = Document::from_ron(&text).unwrap();
        assert_eq!(back.model.revision, doc.model.revision);
        assert_eq!(back.journal.len(), 3);
        assert_eq!(back.model.elements[&id].ext, doc.model.elements[&id].ext);
        assert_eq!(
            back.to_ron().unwrap(),
            text,
            "estável: salvar de novo não muda nada"
        );
    }

    #[test]
    fn newer_format_versions_are_refused() {
        let text = Document::new(Model::new("t", "en-US"))
            .to_ron()
            .unwrap()
            .replace("format_version: 1,", "format_version: 99,");
        assert!(matches!(
            Document::from_ron(&text),
            Err(BimError::UnsupportedFile(_))
        ));
    }

    #[test]
    fn oversized_files_are_refused_before_reading() {
        let path = std::env::temp_dir().join(format!("stcad-{}-large.stcad", std::process::id()));
        std::fs::write(&path, "x".repeat(2048)).unwrap();
        assert!(matches!(
            read_text(&path, 1024),
            Err(BimError::TooLarge(1024))
        ));
        assert_eq!(read_text(&path, 4096).unwrap().len(), 2048);
        let _ = std::fs::remove_file(&path);
    }
}
