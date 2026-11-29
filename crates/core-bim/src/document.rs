use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{
    Author, BimError, EntityKey, Id, Model, Op, Origin, Transaction, TxKind, TxMeta, now_ms,
};

/// Project file extension.
pub const FILE_EXTENSION: &str = "stcad";

/// `.stcad` format version. Bump it when the schema changes in a way that older builds
/// cannot read or would drop data; new fields get `#[serde(default)]` so that older
/// files keep opening.
/// 1: initial format (model, authorship journal, undo/redo stacks).
/// 2: structural grid lines (`Model::grids`), which older builds would drop.
/// 3: the project workspace (`ProjectInfo::workspace`), which older builds would drop.
/// 4: member section rotation and end releases, which older builds would drop.
/// 5: nodal loads and horizontal member loads, which older builds would drop.
pub const FORMAT_VERSION: u32 = 5;

/// Largest accepted project file, in bytes. Files are hostile input: the size is
/// checked before reading.
pub const MAX_FILE_BYTES: u64 = 1 << 30;

/// Model + history. This is what goes to disk, inside the [`ProjectFile`] envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    pub model: Model,
    /// Append-only journal: includes undos/redos as compensating transactions.
    #[serde(default)]
    pub journal: Vec<Transaction>,
    #[serde(default)]
    undo_stack: Vec<Id>,
    #[serde(default)]
    redo_stack: Vec<Id>,
}

/// `.stcad` file envelope: a versioned RON document, following the same pattern as
/// ConstructCraft's `.ccad` (`format_version`, `generator`, `project`).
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

    /// RON text of the `.stcad` file.
    pub fn to_ron(&self) -> Result<String, BimError> {
        let file = ProjectFileRef {
            format_version: FORMAT_VERSION,
            generator: format!("StructureCraft {}", env!("CARGO_PKG_VERSION")),
            project: self,
        };
        let config = ron::ser::PrettyConfig::new()
            .depth_limit(8)
            .indentor("  ".to_string())
            // LF on every platform: the same project produces the same file on Windows and Linux.
            .new_line("\n".to_string());
        Ok(ron::ser::to_string_pretty(&file, config)?)
    }

    /// Reads the text of a `.stcad` file; refuses versions newer than this build.
    pub fn from_ron(text: &str) -> Result<Self, BimError> {
        let file: ProjectFile = ron::from_str(text)?;
        if file.format_version > FORMAT_VERSION {
            return Err(BimError::UnsupportedFile(format!(
                "format_version {} (this build supports up to {FORMAT_VERSION})",
                file.format_version
            )));
        }
        // Per-version migrations go here (see `ConstructCraft/crates/cc_core/src/persist.rs`).
        Ok(file.project)
    }

    pub fn load(path: &Path) -> Result<Self, BimError> {
        Self::from_ron(&read_text(path, MAX_FILE_BYTES)?)
    }

    /// Atomic write (temporary file + rename): a failed save never truncates the original.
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

    /// Brings in the transactions of `other` (another copy of this project) that this copy does
    /// not have, matched by transaction id, keeping their author, proposer and intent and
    /// recording `merger`. A transaction conflicts when it touches an entity this copy changed in
    /// a transaction the other does not have; conflicts are skipped unless `prefer_theirs`, which
    /// applies them over the local state. Each op is rebased on the current state, so a merge
    /// can be repeated (already merged transactions are skipped).
    pub fn merge(
        &mut self,
        other: &Document,
        prefer_theirs: bool,
        merger: Author,
    ) -> Result<MergeReport, BimError> {
        use std::collections::BTreeSet;
        let ours: BTreeSet<Id> = self.journal.iter().map(|t| t.meta.id).collect();
        let theirs: BTreeSet<Id> = other.journal.iter().map(|t| t.meta.id).collect();
        let touched_here: BTreeSet<EntityKey> = self
            .journal
            .iter()
            .filter(|t| !theirs.contains(&t.meta.id))
            .flat_map(|t| t.touched())
            .collect();
        let mut report = MergeReport::default();
        for t in other.journal.iter().filter(|t| !ours.contains(&t.meta.id)) {
            let clash: Vec<EntityKey> = t
                .touched()
                .into_iter()
                .filter(|k| touched_here.contains(k))
                .collect();
            if !clash.is_empty() && !prefer_theirs {
                report.conflicts.push(MergeConflict {
                    tx: t.meta.id,
                    author: t.meta.author.to_string(),
                    intent: t.meta.intent.clone(),
                    entities: clash.iter().map(|k| format!("{k:?}")).collect(),
                });
                continue;
            }
            // rebase each op on the current state
            let mut ops = vec![];
            for op in &t.ops {
                let key = op.key();
                let now = self.model.get(&key);
                let rebased = match (op, now) {
                    (Op::Insert { after } | Op::Update { after, .. }, None) => Some(Op::Insert {
                        after: after.clone(),
                    }),
                    (Op::Insert { after } | Op::Update { after, .. }, Some(cur)) => (&cur != after)
                        .then(|| Op::Update {
                            before: cur,
                            after: after.clone(),
                        }),
                    (Op::Delete { .. }, Some(cur)) => Some(Op::Delete { before: cur }),
                    (Op::Delete { .. }, None) => None,
                };
                if let Some(o) = rebased {
                    ops.push(o);
                }
            }
            if !clash.is_empty() {
                report.overridden.push(t.meta.intent.clone());
            }
            let mut meta = t.meta.clone();
            meta.base_revision = self.model.revision;
            meta.merged_by = Some(merger.clone());
            if ops.is_empty() {
                // nothing to change: still record it so the copies stay in step
                self.journal.push(Transaction { meta, ops });
            } else {
                self.record(meta, ops)?;
            }
            report.applied.push(t.meta.intent.clone());
        }
        Ok(report)
    }

    /// Commits a normal transaction: clears the redo stack.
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
            merged_by: None,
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
            merged_by: None,
        };
        self.record(meta, ops)?;
        self.redo_stack.pop();
        self.undo_stack.push(target);
        Ok(self.journal.last().expect("just pushed"))
    }
}

/// Text of the file at `path`, refused before reading if larger than `max` bytes.
fn read_text(path: &Path, max: u64) -> Result<String, BimError> {
    if std::fs::metadata(path)?.len() > max {
        return Err(BimError::TooLarge(max));
    }
    Ok(std::fs::read_to_string(path)?)
}

/// What a merge did.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MergeReport {
    /// Intents of the transactions brought in.
    pub applied: Vec<String>,
    /// Transactions skipped because they touch entities changed here too.
    pub conflicts: Vec<MergeConflict>,
    /// Conflicting transactions applied anyway (`prefer_theirs`).
    pub overridden: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MergeConflict {
    pub tx: Id,
    pub author: String,
    pub intent: String,
    pub entities: Vec<String>,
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
            merged_by: None,
        }
    }

    fn beam() -> Element {
        Element {
            id: Id::new(),
            name: Some("B1".into()),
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
                rotation: 0.0,
                releases: Default::default(),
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
            }, // duplicate => fails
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
  format_version: 5,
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
            "stable: saving again changes nothing"
        );
    }

    #[test]
    fn newer_format_versions_are_refused() {
        let text = Document::new(Model::new("t", "en-US"))
            .to_ron()
            .unwrap()
            .replace("format_version: 5,", "format_version: 99,");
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

#[cfg(test)]
mod merge_tests {
    use super::*;
    use crate::{Entity, Level};

    fn level(doc: &mut Document, id: Id, name: &str, z: f64, who: &str) {
        let after = Entity::Level(Level {
            id,
            name: name.into(),
            elevation: z,
        });
        let op = match doc.model.get(&EntityKey::Level(id)) {
            Some(before) => Op::Update { before, after },
            None => Op::Insert { after },
        };
        let meta = TxMeta {
            id: Id::new(),
            author: Author::Human { user: who.into() },
            proposed_by: None,
            origin: Origin::Cli,
            intent: format!("{who}: {name}"),
            timestamp_ms: 0,
            base_revision: doc.model.revision,
            kind: TxKind::Normal,
            merged_by: None,
        };
        doc.commit(meta, vec![op]).unwrap();
    }

    #[test]
    fn merges_independent_changes_and_reports_conflicts() {
        let mut base = Document::new(Model::new("p", "en-US"));
        let (shared, mine, yours) = (Id::new(), Id::new(), Id::new());
        level(&mut base, shared, "L1", 3.0, "base");
        let (mut a, mut b) = (base.clone(), base.clone());
        level(&mut a, shared, "L1", 3.2, "ana"); // both edit the shared level
        level(&mut a, mine, "A", 6.0, "ana");
        level(&mut b, shared, "L1", 2.8, "bia");
        level(&mut b, yours, "B", 9.0, "bia");
        let r = a
            .merge(&b, false, Author::Human { user: "ana".into() })
            .unwrap();
        assert_eq!(r.applied, vec!["bia: B".to_string()]);
        assert_eq!(r.conflicts.len(), 1);
        assert!(a.model.levels.contains_key(&yours) && a.model.levels.contains_key(&mine));
        assert_eq!(
            a.model.levels[&shared].elevation, 3.2,
            "ours kept on conflict"
        );
        // repeating the merge brings nothing new
        let again = a
            .merge(&b, false, Author::Human { user: "ana".into() })
            .unwrap();
        assert!(again.applied.is_empty());
        // preferring theirs applies the conflicting change
        let r = a
            .merge(&b, true, Author::Human { user: "ana".into() })
            .unwrap();
        assert_eq!(r.overridden.len(), 1);
        assert_eq!(a.model.levels[&shared].elevation, 2.8);
        let last = a.journal.last().unwrap();
        assert_eq!(last.meta.author.to_string(), "human:bia");
        assert_eq!(
            last.meta
                .merged_by
                .as_ref()
                .map(|m| m.to_string())
                .as_deref(),
            Some("human:ana")
        );
    }
}
