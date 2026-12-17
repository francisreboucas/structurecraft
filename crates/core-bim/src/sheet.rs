//! Drawing sheets (RFC 0017): pages of the project's drawings, with their paper, title block,
//! revisions and the drawings placed on them, and what they use: title blocks, images and the
//! project's own variables. Sizes are millimetres of paper. What a sheet shows is drawn from
//! the model each time and never stored.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{BimError, Entity, EntityKey, Id, Model, Op, ViewRef};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub id: Id,
    /// Unique in the project: "EST-001".
    pub number: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Place in the set; ties are broken by `number`.
    pub order: u32,
    pub paper: Paper,
    /// The id of one of the project's title blocks; empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title_block: String,
    /// "Formwork plan"; empty: a structural drawing.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub document_type: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub designed_by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub drawn_by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checked_by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub approved_by: String,
    /// ISO 8601 date, typed or set by the first revision; never the clock's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// Oldest first; the last is the sheet's current revision.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revisions: Vec<SheetRevision>,
    /// Values of the project's own variables on this sheet.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<SheetItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Paper {
    /// "A1", "ARCH-D" or "custom".
    pub format: String,
    /// As placed (mm): the sheet keeps its size if a table changes.
    pub width: f64,
    pub height: f64,
    pub margins: Margins,
    /// Centring marks and the reference grid on the frame.
    pub reference_grid: bool,
}

/// From the paper's edges to the frame (mm).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Margins {
    /// The binding edge.
    pub left: f64,
    pub other: f64,
}

impl Paper {
    /// The frame's lower left and upper right corners (mm).
    pub fn frame(&self) -> [[f64; 2]; 2] {
        let m = self.margins;
        [
            [m.left, m.other],
            [self.width - m.other, self.height - m.other],
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SheetRevision {
    pub code: String,
    /// ISO 8601.
    pub date: String,
    /// Where on the sheet: a field of the reference grid ("E8") or the name of the part.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reference: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub by: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetItem {
    pub id: Id,
    /// Lower left corner of the item, its caption included (mm from the sheet's lower left
    /// corner).
    pub at: [f64; 2],
    pub content: SheetContent,
    /// Written under the drawing with its scale; `None`: a name made from the content; empty:
    /// no caption.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SheetContent {
    /// A plan or an elevation.
    View {
        view: ViewRef,
        /// 1:n; `None` is the view's own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale: Option<u32>,
        /// Lower left and upper right corners in view coordinates (m); `None` shows
        /// everything.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        crop: Option<[[f64; 2]; 2]>,
    },
    /// The detail drawing of an element (reinforcement or shop drawing).
    Detail { element: Id, scale: u32 },
    Table {
        table: SheetTable,
        /// From the first (0) up to but not with the second, so that a long table continues on
        /// other sheets; `None` is every row.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rows: Option<[u32; 2]>,
    },
    Note {
        text: String,
        width: f64,
        text_height: f64,
    },
    /// An image of the project, by name; its height follows from its proportions.
    Image { name: String, width: f64 },
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SheetTable {
    BendingSchedule,
    MaterialList,
    SheetIndex,
}

impl SheetTable {
    pub const ALL: [SheetTable; 3] = [
        SheetTable::BendingSchedule,
        SheetTable::MaterialList,
        SheetTable::SheetIndex,
    ];

    /// As commands and files write it.
    pub fn id(self) -> &'static str {
        match self {
            SheetTable::BendingSchedule => "bending_schedule",
            SheetTable::MaterialList => "material_list",
            SheetTable::SheetIndex => "sheet_index",
        }
    }
}

/// A title block the project uses: its TOML text, exactly as admitted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TitleBlockFile {
    pub id: String,
    pub text: String,
}

/// A logo or another image of the project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageFile {
    pub name: String,
    /// Pixels.
    pub width: u32,
    pub height: u32,
    /// The PNG file in base64.
    pub png: String,
}

/// A variable of the project's own, written `{user.<name>}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Variable {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// On the sheets that give none of their own.
    #[serde(default)]
    pub value: String,
}

impl Model {
    /// The sheets in the order of the set.
    pub fn sheet_set(&self) -> Vec<&Sheet> {
        let mut v: Vec<_> = self.sheets.values().collect();
        v.sort_by(|a, b| (a.order, &a.number, a.id).cmp(&(b.order, &b.number, b.id)));
        v
    }

    /// A sheet by its number, its UUID or a unique prefix of at least 4 characters.
    pub fn resolve_sheet(&self, r: &str) -> Result<Id, BimError> {
        let r = r.trim();
        let pick = |v: Vec<Id>| match v.as_slice() {
            [] => None,
            [id] => Some(Ok(*id)),
            _ => Some(Err(BimError::AmbiguousRef(r.to_string()))),
        };
        let by_number = self.sheets.values().filter(|s| s.number == r);
        if let Some(found) = pick(by_number.map(|s| s.id).collect()) {
            return found;
        }
        let needle = r.to_ascii_lowercase().replace('-', "");
        let by_id = self
            .sheets
            .keys()
            .filter(|id| needle.len() >= 4 && id.0.simple().to_string().starts_with(&needle));
        pick(by_id.copied().collect()).unwrap_or_else(|| Err(BimError::UnknownSheet(r.to_string())))
    }

    /// What the deletions among `ops` do to the sheets, to apply before them: the items that
    /// show a deleted level, grid line or element leave their sheet, which stays.
    pub fn sheet_effects(&self, ops: &[Op]) -> Vec<Op> {
        if self.sheets.is_empty() {
            return vec![];
        }
        let gone = deleted(ops);
        self.sheets
            .values()
            .filter_map(|s| {
                let mut after = s.clone();
                after.items.retain(|i| match &i.content {
                    SheetContent::View { view, .. } => !gone.contains(&view.id()),
                    SheetContent::Detail { element, .. } => !gone.contains(element),
                    _ => true,
                });
                (after.items.len() != s.items.len()).then(|| Op::Update {
                    before: Entity::Sheet(s.clone()),
                    after: Entity::Sheet(after),
                })
            })
            .collect()
    }
}

/// The elements, grid lines and levels that `ops` delete for good.
pub(crate) fn deleted(ops: &[Op]) -> BTreeSet<Id> {
    let mut gone = BTreeSet::new();
    for op in ops {
        let (EntityKey::Element(id) | EntityKey::Grid(id) | EntityKey::Level(id)) = op.key() else {
            continue;
        };
        match op {
            Op::Delete { .. } => gone.insert(id),
            // deleted and inserted again: replaced
            _ => gone.remove(&id),
        };
    }
    gone
}
