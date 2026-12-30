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
/// 6: long journals in an append-only sidecar (`project.stcad.journal`), which older builds
///    would not read.
/// 7: member types (`Model::member_types`, `Element::member_type`), which older builds would
///    drop.
/// 8: parametric steel sections (`SectionRef::Parametric`), which older builds cannot read.
/// 9: walls, strip footings, pile caps and piles (RFC 0006), which older builds cannot read.
/// 10: load case categories and overrides, combination settings (RFC 0007), which older
///     builds would drop.
/// 11: general loads (RFC 0008): member load kinds, imposed displacements and panel loads,
///     which older builds would drop or cannot read.
/// 12: detailing settings (RFC 0010), which older builds would drop.
/// 13: reinforcement detailing settings and rebar grades (RFC 0011), which older builds would
///     drop.
/// 14: the project name as a versioned entity and the building settings (RFC 0013), which
///     older builds would drop or cannot read.
/// 15: the environment snapshot the project carries (RFC 0014), which older builds would drop.
/// 16: reference drawings of the levels (`Model::underlays`, DXF/DWG underlays), which older
///     builds would drop.
/// 17: free grid lines (`GridLine::shape`: lines in any direction and arcs), which older builds
///     would read as orthogonal axes.
/// 18: the look of grid lines (`GridLine::look`: the grid's name, colour, line type and the
///     levels a line shows on), which older builds would drop.
/// 19: roofs (`ElementKind::Roof`, RFC 0015) and projected panel loads, which older builds
///     cannot read.
/// 20: annotations of plans and elevations and the views' scales (`Model::annotations`,
///     `Model::view_settings`, RFC 0016), which older builds would drop.
/// 21: drawing sheets with their title blocks, images and variables (`Model::sheets`,
///     `Model::title_blocks`, `Model::images`, `Model::variables`, RFC 0017), which older
///     builds would drop.
/// 22: groups of mutually exclusive load cases (`LoadCase::exclusive_group`, RFC 0021), which
///     older builds would drop.
/// 23: cold-formed channels and lipped channels (`ParametricSection`, RFC 0020), which older
///     builds cannot read.
/// 24: safety factors of the foundations' stability in the building's criteria (RFC 0022),
///     which older builds cannot read.
pub const FORMAT_VERSION: u32 = 24;

/// Journals longer than this go to the append-only sidecar file on save.
pub const JOURNAL_INLINE_LIMIT: usize = 500;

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
    /// When the journal lives in the sidecar: how many of its entries belong to this snapshot
    /// (lines past it come from an interrupted save and are ignored).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    journal_file: Option<usize>,
}

/// What goes into the `.stcad` when the journal is in the sidecar (no copy of the journal).
#[derive(Serialize)]
struct DocumentSnapshot<'a> {
    model: &'a Model,
    /// An empty sequence (a fixed-size array would serialize as a tuple).
    journal: &'a [Transaction],
    undo_stack: &'a [Id],
    redo_stack: &'a [Id],
    journal_file: Option<usize>,
}

/// `project.stcad` → `project.stcad.journal`.
pub fn journal_path(path: &Path) -> std::path::PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".journal");
    std::path::PathBuf::from(s)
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
            journal_file: None,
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
        let mut doc = Self::from_ron(&read_text(path, MAX_FILE_BYTES)?)?;
        if let Some(n) = doc.journal_file {
            let text = read_text(&journal_path(path), MAX_FILE_BYTES)?;
            let mut journal = Vec::with_capacity(n);
            for line in text.lines().filter(|l| !l.trim().is_empty()).take(n) {
                journal.push(serde_json::from_str::<Transaction>(line)?);
            }
            if journal.len() < n {
                return Err(BimError::UnsupportedFile(format!(
                    "the journal file has {} of the {n} transactions this project needs",
                    journal.len()
                )));
            }
            doc.journal = journal;
        }
        Ok(doc)
    }

    /// Atomic write (temporary file + rename): a failed save never truncates the original.
    /// Long journals (or projects that already have one) go to the append-only sidecar
    /// `project.stcad.journal`, one JSON transaction per line: a save appends only the new
    /// transactions and rewrites the snapshot, which records how many lines belong to it.
    pub fn save(&self, path: &Path) -> Result<(), BimError> {
        let sidecar = journal_path(path);
        let text = if self.journal.len() > JOURNAL_INLINE_LIMIT || sidecar.exists() {
            self.write_journal(&sidecar)?;
            let snap = DocumentSnapshot {
                model: &self.model,
                journal: &[],
                undo_stack: &self.undo_stack,
                redo_stack: &self.redo_stack,
                journal_file: Some(self.journal.len()),
            };
            #[derive(Serialize)]
            struct Envelope<'a> {
                format_version: u32,
                generator: String,
                project: DocumentSnapshot<'a>,
            }
            let file = Envelope {
                format_version: FORMAT_VERSION,
                generator: format!("StructureCraft {}", env!("CARGO_PKG_VERSION")),
                project: snap,
            };
            let config = ron::ser::PrettyConfig::new()
                .depth_limit(8)
                .indentor("  ".to_string())
                .new_line("\n".to_string());
            ron::ser::to_string_pretty(&file, config)?
        } else {
            self.to_ron()?
        };
        let tmp = path.with_extension(format!("{FILE_EXTENSION}.tmp"));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Brings the sidecar up to the journal: appends the missing transactions when the file
    /// holds a prefix of it, rewrites it otherwise (another history, e.g. after a merge).
    fn write_journal(&self, sidecar: &Path) -> Result<(), BimError> {
        use std::io::Write;
        let existing: Vec<String> = std::fs::read_to_string(sidecar)
            .map(|t| {
                t.lines()
                    .filter(|l| !l.trim().is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let ids_match = existing.len() <= self.journal.len()
            && existing.iter().zip(&self.journal).all(|(line, tx)| {
                serde_json::from_str::<Transaction>(line).is_ok_and(|t| t.meta.id == tx.meta.id)
            });
        if ids_match {
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(sidecar)?;
            for tx in &self.journal[existing.len()..] {
                writeln!(f, "{}", serde_json::to_string(tx)?)?;
            }
            f.sync_data()?;
        } else {
            let mut text = String::new();
            for tx in &self.journal {
                text += &serde_json::to_string(tx)?;
                text.push('\n');
            }
            let tmp = sidecar.with_extension("journal.tmp");
            std::fs::write(&tmp, text)?;
            std::fs::rename(&tmp, sidecar)?;
        }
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
    use crate::geom::{Line3, Point3};
    use crate::{
        Element, ElementKind, Entity, Level, MaterialFamily, MaterialRef, MemberKind, SectionRef,
    };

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
            member_type: None,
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
  format_version: 24,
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

    /// Every parametric section family survives saving and opening (RFC 0003), as does a
    /// plate element.
    #[test]
    fn parametric_sections_and_plates_round_trip() {
        let mut doc = Document::new(Model::new("t", "en-US"));
        let mut ops = vec![];
        for d in [
            "PS 500x250x8x16",
            "RHS 200x100x8",
            "CHS 168.3x6.4",
            "FB 100x12.5",
            "RB 25",
            "U 150x50x3",
            "Ue 200x75x25x2.65 r4",
        ] {
            let mut b = beam();
            b.id = Id::new();
            if let ElementKind::Member { section, .. } = &mut b.kind {
                *section = SectionRef::Parametric(crate::ParametricSection::parse(d).unwrap());
            }
            ops.push(Op::Insert {
                after: Entity::Element(b),
            });
        }
        let mut plate = beam();
        plate.id = Id::new();
        plate.kind = ElementKind::Plate {
            outline: vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.4, 0.0, 0.0),
                Point3::new(0.4, 0.3, 0.0),
            ],
            thickness: 0.0125,
        };
        ops.push(Op::Insert {
            after: Entity::Element(plate),
        });
        let m = meta(&doc);
        doc.commit(m, ops).unwrap();
        let text = doc.to_ron().unwrap();
        let back = Document::from_ron(&text).unwrap();
        assert_eq!(back.model.elements, doc.model.elements);
        assert_eq!(back.to_ron().unwrap(), text);
    }

    /// A version 9 file (before RFC 0007) opens with every case uncategorized, no overrides
    /// and the default combination settings, and is saved as version 14.
    #[test]
    fn version_9_files_load_with_default_categories_and_settings() {
        let v9 = r#"(
  format_version: 9,
  generator: "StructureCraft 0.1.0",
  project: (
    model: (
      info: (
        name: "t",
        locale: "en-US",
        workspace: "br-abnt",
      ),
      revision: 0,
      levels: {},
      elements: {},
      load_cases: {
        "G": (
          id: "G",
          nature: permanent,
          description: "Permanent (incl. self-weight)",
        ),
        "W1": (
          id: "W1",
          nature: wind,
          description: "",
        ),
      },
      member_loads: {},
      nodal_loads: {},
      grids: {},
      member_types: {},
    ),
    journal: [],
    undo_stack: [],
    redo_stack: [],
  ),
)"#;
        let doc = Document::from_ron(v9).unwrap();
        let m = &doc.model;
        assert_eq!(m.load_cases.len(), 2);
        assert_eq!(
            m.load_cases["W1"],
            crate::LoadCase::new("W1", crate::LoadNature::Wind, "")
        );
        assert_eq!(
            m.combination_settings,
            crate::CombinationSettings::default()
        );
        let text = doc.to_ron().unwrap();
        assert!(text.contains("format_version: 24,"));
        assert!(
            !text.contains("category:") && !text.contains("gamma") && !text.contains("psi0:"),
            "uncategorized cases are written as before"
        );
        assert_eq!(Document::from_ron(&text).unwrap().model, doc.model);
    }

    /// Categories, overrides and combination settings survive saving, opening and the JSON
    /// journal; changing the settings is journaled and undone like any entity.
    #[test]
    fn load_case_categories_and_combination_settings_round_trip_and_undo() {
        use crate::{
            Approach, CombinationSettings, ExceptionalCompanions, LoadCase, LoadCategory,
            LoadNature, Nbr8681Settings, SpecialCompanions, TwinRule,
        };
        let mut doc = Document::new(Model::new("t", "en-US"));
        let mut q2 = LoadCase::new("Q2", LoadNature::Variable, "storage");
        q2.category = Some(LoadCategory::Storage);
        q2.gamma = Some(1.6);
        q2.gamma_fav = Some(0.0);
        q2.psi0 = Some(0.8);
        q2.psi1 = Some(0.7);
        q2.psi2 = Some(0.6);
        q2.reverses_permanent = true;
        q2.exclusive_group = Some("tank".into());
        let settings = CombinationSettings {
            nbr8681: Nbr8681Settings {
                approach: Approach::Grouped,
                favourable_twins: TwinRule::All,
                special: true,
                special_companions: SpecialCompanions::Psi2,
                exceptional_companions: ExceptionalCompanions::Fire,
            },
        };
        let m = meta(&doc);
        doc.commit(
            m,
            vec![
                Op::Insert {
                    after: Entity::LoadCase(q2.clone()),
                },
                Op::Update {
                    before: Entity::CombinationSettings(CombinationSettings::default()),
                    after: Entity::CombinationSettings(settings),
                },
            ],
        )
        .unwrap();
        assert_eq!(doc.model.combination_settings, settings);
        let text = doc.to_ron().unwrap();
        for word in [
            "category: Some(storage)",
            "reverses_permanent: true",
            "approach: grouped",
            "favourable_twins: all",
            "special_companions: psi2",
            "exceptional_companions: fire",
        ] {
            assert!(
                text.contains(word),
                "{word} missing in
{text}"
            );
        }
        let back = Document::from_ron(&text).unwrap();
        assert_eq!(back.model, doc.model);
        assert_eq!(back.journal, doc.journal);
        assert_eq!(back.to_ron().unwrap(), text, "stable");
        // the sidecar journal is JSON
        let line = serde_json::to_string(&doc.journal[0]).unwrap();
        assert_eq!(
            serde_json::from_str::<Transaction>(&line).unwrap(),
            doc.journal[0]
        );
        doc.undo(human(), Origin::Cli).unwrap();
        assert_eq!(
            doc.model.combination_settings,
            CombinationSettings::default()
        );
        assert!(!doc.model.load_cases.contains_key("Q2"));
        doc.redo(human(), Origin::Cli).unwrap();
        assert_eq!(doc.model.combination_settings, settings);
        assert_eq!(doc.model.load_cases["Q2"], q2);
        // a stale `before` is refused like for any entity
        let m = meta(&doc);
        assert!(matches!(
            doc.commit(
                m,
                vec![Op::Update {
                    before: Entity::CombinationSettings(CombinationSettings::default()),
                    after: Entity::CombinationSettings(settings),
                }],
            ),
            Err(BimError::Conflict(_))
        ));
    }

    #[test]
    fn newer_format_versions_are_refused() {
        let text = Document::new(Model::new("t", "en-US"))
            .to_ron()
            .unwrap()
            .replace("format_version: 24,", "format_version: 99,");
        assert!(matches!(
            Document::from_ron(&text),
            Err(BimError::UnsupportedFile(_))
        ));
    }

    /// A project written by a format-9 build (RFC 0006): uniform gravity and X member loads and a
    /// nodal load. It opens unchanged, its loads read as uniform loads over the whole member, and
    /// saving it again writes the same records (the version changes and the default combination
    /// settings of format 10 follow them).
    const FORMAT_9: &str = r#"(
  format_version: 9,
  generator: "StructureCraft 0.1.0",
  project: (
    model: (
      info: (
        name: "old",
        locale: "en-US",
        workspace: "br-abnt",
      ),
      revision: 0,
      levels: {},
      elements: {
        "8a5c3f0e-1c2d-4e5f-9a0b-1c2d3e4f5a6b": (
          id: "8a5c3f0e-1c2d-4e5f-9a0b-1c2d3e4f5a6b",
          name: Some("B1"),
          level: None,
          material: (
            family: steel,
            grade: "A572-50",
          ),
          kind: (
            category: "member",
            kind: beam,
            axis: (
              start: (
                x: 0.0,
                y: 0.0,
                z: 3.0,
              ),
              end: (
                x: 6.0,
                y: 0.0,
                z: 3.0,
              ),
            ),
            section: (
              type: "catalog",
              designation: "W250x25.3",
            ),
          ),
        ),
      },
      load_cases: {
        "G": (
          id: "G",
          nature: permanent,
          description: "Permanent (incl. self-weight)",
        ),
        "Q": (
          id: "Q",
          nature: variable,
          description: "Live load",
        ),
      },
      member_loads: {
        "11111111-2222-4333-8444-555555555555": (
          id: "11111111-2222-4333-8444-555555555555",
          element: "8a5c3f0e-1c2d-4e5f-9a0b-1c2d3e4f5a6b",
          case: "G",
          q: 5000.0,
        ),
        "21111111-2222-4333-8444-555555555555": (
          id: "21111111-2222-4333-8444-555555555555",
          element: "8a5c3f0e-1c2d-4e5f-9a0b-1c2d3e4f5a6b",
          case: "Q",
          q: 1500.0,
          direction: x,
        ),
      },
      nodal_loads: {
        "31111111-2222-4333-8444-555555555555": (
          id: "31111111-2222-4333-8444-555555555555",
          position: (
            x: 6.0,
            y: 0.0,
            z: 3.0,
          ),
          case: "Q",
          force: (0.0, 0.0, -10000.0),
          moment: (0.0, 0.0, 0.0),
        ),
      },
      grids: {},
      member_types: {},
    ),
    journal: [],
    undo_stack: [],
    redo_stack: [],
  ),
)
"#;

    #[test]
    fn format_9_files_open_unchanged() {
        use crate::{LoadDirection, MemberLoadKind};
        let doc = Document::from_ron(FORMAT_9).unwrap();
        let m = &doc.model;
        assert_eq!(m.member_loads.len(), 2);
        assert!(m.imposed_displacements.is_empty() && m.panel_loads.is_empty());
        for l in m.member_loads.values() {
            assert_eq!(l.kind, MemberLoadKind::Uniform);
            assert_eq!((l.a, l.b, l.q2, l.projected), (None, None, None, false));
        }
        let x = m.member_loads.values().find(|l| l.case == "Q").unwrap();
        assert_eq!((x.q, x.direction), (1500.0, LoadDirection::X));
        assert_eq!(m.nodal_loads.len(), 1);
        assert_eq!(
            m.combination_settings,
            crate::CombinationSettings::default()
        );
        // saved again: the same records, the default combination settings (RFC 0007) after them
        assert_eq!(
            doc.to_ron().unwrap(),
            FORMAT_9
                .replace("format_version: 9,", "format_version: 24,")
                .replace(FORMAT_9_GENERATOR, &current_generator())
                .replace(
                    MEMBER_TYPES_END,
                    &format!("{MEMBER_TYPES_END}{DEFAULT_SETTINGS}")
                )
                .trim_end()
        );
    }

    /// The build that wrote `FORMAT_9`; saving it again stamps the running build instead.
    const FORMAT_9_GENERATOR: &str = "generator: \"StructureCraft 0.1.0\",";

    fn current_generator() -> String {
        format!(
            "generator: \"StructureCraft {}\",",
            env!("CARGO_PKG_VERSION")
        )
    }

    /// End of the model's records in `FORMAT_9`, where later formats append their own.
    const MEMBER_TYPES_END: &str = "      member_types: {},
";

    /// The combination settings a format-10 build writes for a project that never set them.
    const DEFAULT_SETTINGS: &str = "      combination_settings: (
        nbr8681: (
          approach: separated,
          favourable_twins: auto,
          special: false,
          special_companions: psi0,
          exceptional_companions: psi2,
        ),
      ),
";

    /// The project of `FORMAT_9` as a format-10 build (RFC 0007) writes it once given a load case
    /// category, a ψ override and combination settings, but no general loads.
    fn format_10() -> String {
        FORMAT_9
            .replace("format_version: 9,", "format_version: 10,")
            .replace(
                "          description: \"Permanent (incl. self-weight)\",
",
                "          description: \"Permanent (incl. self-weight)\",
          category: Some(self_weight_steel),
",
            )
            .replace(
                "          description: \"Live load\",
",
                "          description: \"Live load\",
          category: Some(residential),
          psi2: Some(0.25),
",
            )
            .replace(
                MEMBER_TYPES_END,
                &format!(
                    "{MEMBER_TYPES_END}{}",
                    DEFAULT_SETTINGS
                        .replace("approach: separated", "approach: grouped")
                        .replace("special: false", "special: true")
                ),
            )
    }

    /// A format-10 file (categories and combination settings, no general loads) opens with its
    /// cases, settings and uniform member loads, and saving it again writes the same records
    /// (only the version changes).
    #[test]
    fn format_10_files_open_unchanged() {
        use crate::{Approach, LoadCategory, LoadDirection, MemberLoadKind};
        let text = format_10();
        assert!(text.contains("category: Some(residential)"), "{text}");
        assert!(text.contains("approach: grouped"), "{text}");
        let doc = Document::from_ron(&text).unwrap();
        let m = &doc.model;
        assert_eq!(
            m.load_cases["G"].category,
            Some(LoadCategory::SelfWeightSteel)
        );
        assert_eq!(m.load_cases["Q"].category, Some(LoadCategory::Residential));
        assert_eq!(m.load_cases["Q"].psi2, Some(0.25));
        assert_eq!(m.combination_settings.nbr8681.approach, Approach::Grouped);
        assert!(m.combination_settings.nbr8681.special);
        assert_eq!(m.member_loads.len(), 2);
        assert!(m.imposed_displacements.is_empty() && m.panel_loads.is_empty());
        for l in m.member_loads.values() {
            assert_eq!(l.kind, MemberLoadKind::Uniform);
            assert_eq!((l.a, l.b, l.q2, l.projected), (None, None, None, false));
        }
        let x = m.member_loads.values().find(|l| l.case == "Q").unwrap();
        assert_eq!((x.q, x.direction), (1500.0, LoadDirection::X));
        assert_eq!(
            doc.to_ron().unwrap(),
            text.replace("format_version: 10,", "format_version: 24,")
                .replace(FORMAT_9_GENERATOR, &current_generator())
                .trim_end()
        );
    }

    /// Every family of RFC 0008 survives saving and opening.
    #[test]
    fn general_loads_round_trip() {
        use crate::{
            ImposedDisplacement, LoadDirection, MemberLoad, MemberLoadKind, PanelLoad,
            PanelLoadDirection, PanelLoadKind,
        };
        let mut doc = Document::new(Model::new("t", "en-US"));
        let b = beam();
        let mut point = MemberLoad::uniform(b.id, "Q", 20_000.0, LoadDirection::LocalZ);
        point.kind = MemberLoadKind::Point;
        point.a = Some(2.5);
        let mut trap = MemberLoad::uniform(b.id, "G", 0.0, LoadDirection::Gravity);
        trap.kind = MemberLoadKind::Trapezoidal;
        trap.q2 = Some(8000.0);
        trap.b = Some(3.0);
        trap.projected = true;
        let mut temp = MemberLoad::uniform(b.id, "G", 0.0, LoadDirection::Gravity);
        temp.kind = MemberLoadKind::Temperature;
        temp.dt = 15.0;
        temp.dt_y = -10.0;
        let settle = ImposedDisplacement {
            id: Id::new(),
            position: Point3::new(6.0, 0.0, 0.0),
            case: "G".into(),
            translation: [0.0, 0.0, -0.01],
            rotation: [0.0; 3],
        };
        let water = PanelLoad {
            id: Id::new(),
            element: b.id,
            case: "G".into(),
            kind: PanelLoadKind::Hydrostatic,
            direction: PanelLoadDirection::Normal,
            q: 0.0,
            q2: None,
            points: vec![[0.0, 0.0], [2.0, 0.0], [2.0, 3.0]],
            gamma: Some(10_000.0),
            z0: Some(3.0),
            dt: 0.0,
            dt_t: 0.0,
            projected: false,
        };
        let mut ops = vec![Op::Insert {
            after: Entity::Element(b),
        }];
        for l in [point, trap, temp] {
            ops.push(Op::Insert {
                after: Entity::MemberLoad(l),
            });
        }
        ops.push(Op::Insert {
            after: Entity::ImposedDisplacement(settle),
        });
        ops.push(Op::Insert {
            after: Entity::PanelLoad(water),
        });
        let m = meta(&doc);
        doc.commit(m, ops).unwrap();
        let text = doc.to_ron().unwrap();
        let back = Document::from_ron(&text).unwrap();
        assert_eq!(back.model, doc.model);
        assert_eq!(back.to_ron().unwrap(), text);
        // undo takes every family away again
        doc.undo(human(), Origin::Cli).unwrap();
        assert!(doc.model.member_loads.is_empty());
        assert!(doc.model.imposed_displacements.is_empty() && doc.model.panel_loads.is_empty());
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

#[cfg(test)]
mod sidecar_tests {
    use super::*;
    use crate::{Entity, Level};

    fn add_level(doc: &mut Document, i: usize) {
        let meta = TxMeta {
            id: Id::new(),
            author: Author::Human { user: "t".into() },
            proposed_by: None,
            origin: Origin::Cli,
            intent: format!("level {i}"),
            timestamp_ms: 0,
            base_revision: doc.model.revision,
            kind: TxKind::Normal,
            merged_by: None,
        };
        let op = Op::Insert {
            after: Entity::Level(Level {
                id: Id::new(),
                name: format!("L{i}"),
                elevation: i as f64,
            }),
        };
        doc.commit(meta, vec![op]).unwrap();
    }

    /// Long journals go to the sidecar, saves append, interrupted appends are ignored.
    #[test]
    fn long_journals_live_in_an_append_only_sidecar() {
        let dir = std::env::temp_dir().join(format!("stcad-sidecar-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.stcad");
        let mut doc = Document::new(Model::new("p", "en-US"));
        for i in 0..JOURNAL_INLINE_LIMIT + 5 {
            add_level(&mut doc, i);
        }
        doc.save(&path).unwrap();
        let side = journal_path(&path);
        let lines = |p: &Path| std::fs::read_to_string(p).unwrap().lines().count();
        assert_eq!(lines(&side), JOURNAL_INLINE_LIMIT + 5);
        let snapshot = std::fs::read_to_string(&path).unwrap();
        assert!(snapshot.len() < 200_000 && snapshot.contains("journal_file"));
        let back = Document::load(&path).unwrap();
        assert_eq!(back.journal.len(), doc.journal.len());
        assert_eq!(back.model.levels.len(), doc.model.levels.len());
        // a further save only appends
        add_level(&mut doc, 9999);
        doc.save(&path).unwrap();
        assert_eq!(lines(&side), JOURNAL_INLINE_LIMIT + 6);
        // an interrupted save (line appended, snapshot not rewritten) is ignored on load
        let mut extra = doc.clone();
        add_level(&mut extra, 10000);
        let last = serde_json::to_string(extra.journal.last().unwrap()).unwrap();
        std::fs::write(
            &side,
            std::fs::read_to_string(&side).unwrap() + &last + "\n",
        )
        .unwrap();
        let back = Document::load(&path).unwrap();
        assert_eq!(back.journal.len(), doc.journal.len());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
