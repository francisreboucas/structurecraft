//! Drawing sheets (RFC 0017) as commands give them and how they are planned.

use std::collections::{BTreeMap, BTreeSet};

use core_bim::annotation::MAX_SCALE;
use core_bim::{
    Entity, Id, ImageFile, Margins, Model, Op, Paper, Sheet, SheetContent, SheetItem,
    SheetRevision, SheetTable, TitleBlockFile, Variable, ViewRef,
};
use deliverables::{images, paper, sheets};
use environment::files::title_block::{self, TitleBlock};
use serde::{Deserialize, Serialize};

use crate::Command;
use crate::annotations::{ViewInput, resolve_view, view_name};

/// The longest number of a sheet, other texts and notes (characters).
const MAX_NUMBER: usize = 40;
const MAX_FIELD: usize = 300;
const MAX_NOTE: usize = 5000;
/// Heights of a note's text (mm).
const TEXT_HEIGHTS: std::ops::RangeInclusive<f64> = 1.0..=50.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    Landscape,
    Portrait,
}

/// What `create_sheet` and `set_sheet` may give; absent fields are the defaults or are kept.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SheetFields {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// "A0" to "A4", "ARCH-A" to "ARCH-E", "ARCH-E1"; the environment's when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// Width and height of a custom sheet (mm, 100 to 5000 each), instead of `format`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f64; 2]>,
    /// Landscape when absent, portrait for A4.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<Orientation>,
    /// From the paper's edges to the frame (mm); those of the format when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margins: Option<Margins>,
    /// Centring marks and the reference grid on the frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_grid: Option<bool>,
    /// The id of a title block of the project, its environment or the program ("iso-180",
    /// "arch-strip"); "" for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_block: Option<String>,
    /// "Formwork plan"; "" for the usual one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub designed_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_by: Option<String>,
    /// ISO 8601 ("2026-12-17"); "" clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// Values of the project's own variables on this sheet, by name without `user.`; null
    /// goes back to the variable's default.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, Option<String>>,
}

/// What an item of a sheet shows: exactly one of `view`, `detail`, `table`, `note` and
/// `image`, with the fields of its kind.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContentInput {
    /// A plan or an elevation: `{"plan": "L1"}`, `{"elevation": "A"}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<ViewInput>,
    /// The detail drawing of an element (reinforcement or shop drawing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<SheetTable>,
    /// A text; `{variables}` are filled in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The name of an image of the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// 1:`scale`, of a view (its own when absent) or a detail (1:20).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<u32>,
    /// The part of a view to show: its lower left and upper right corners in the view (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<[[f64; 2]; 2]>,
    /// The rows of a table from the first (counted from 0) up to but not with the second;
    /// every row when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<[u32; 2]>,
    /// Width of a note (120 mm when absent) or an image (50).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// Height of a note's capitals (2.5 mm when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_height: Option<f64>,
}

impl ContentInput {
    pub fn view(view: ViewRef) -> ContentInput {
        ContentInput {
            view: Some(view.into()),
            ..Default::default()
        }
    }
}

/// A field of an item that `set_sheet_item` can clear: `caption` goes back to the name made
/// from the content, `scale` to the view's own, `crop` and `rows` to everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SheetItemField {
    Caption,
    Scale,
    Crop,
    Rows,
}

// ---------------------------------------------------------------------------------- checks

fn line(what: &str, s: &str) -> Result<String, String> {
    let s = s.trim();
    if s.chars().count() > MAX_FIELD || s.chars().any(char::is_control) {
        return Err(format!(
            "{what} is one line of at most {MAX_FIELD} characters"
        ));
    }
    Ok(s.to_string())
}

fn number(m: &Model, s: &str, but: Option<Id>) -> Result<String, String> {
    let s = s.trim();
    if s.is_empty() || s.chars().count() > MAX_NUMBER || s.chars().any(char::is_control) {
        return Err(format!(
            "the number of a sheet has 1 to {MAX_NUMBER} characters"
        ));
    }
    let taken = |x: &Sheet| x.number == s && Some(x.id) != but;
    if m.sheets.values().any(taken) {
        return Err(format!("there is already a sheet '{s}'"));
    }
    Ok(s.to_string())
}

fn date(s: &str) -> Result<String, String> {
    let s = s.trim();
    if sheets::valid_date(s) {
        Ok(s.to_string())
    } else {
        Err(format!("'{s}' is not a date as 2026-12-17"))
    }
}

/// A text whose variables exist.
fn text(m: &Model, s: &str) -> Result<(), String> {
    title_block::check(s)?;
    known(m, title_block::names(s))
}

fn known(m: &Model, names: Vec<String>) -> Result<(), String> {
    let missing = names
        .into_iter()
        .filter_map(|n| n.strip_prefix("user.").map(String::from))
        .find(|n| !m.variables.contains_key(n));
    match missing {
        Some(n) => Err(format!(
            "the project has no variable '{n}': create it with set_variable"
        )),
        None => Ok(()),
    }
}

fn point(what: &str, p: [f64; 2]) -> Result<[f64; 2], String> {
    if p.iter().all(|v| v.abs() <= 10_000.0) {
        Ok(p)
    } else {
        Err(format!("{what} must be within 10 000 mm"))
    }
}

fn scale(n: u32) -> Result<u32, String> {
    if (1..=MAX_SCALE).contains(&n) {
        Ok(n)
    } else {
        Err(format!("a scale is 1:1 to 1:{MAX_SCALE}"))
    }
}

fn find(m: &Model, sheet: &str) -> Result<Sheet, String> {
    let id = m.resolve_sheet(sheet).map_err(|e| e.to_string())?;
    Ok(m.sheets[&id].clone())
}

/// An item of a sheet by its id or a prefix of at least 4 characters.
fn item_index(s: &Sheet, item: &str) -> Result<usize, String> {
    let needle = item.trim().to_ascii_lowercase().replace('-', "");
    let mut found = s
        .items
        .iter()
        .enumerate()
        .filter(|(_, i)| needle.len() >= 4 && i.id.0.simple().to_string().starts_with(&needle));
    match (found.next(), found.next()) {
        (Some((n, _)), None) => Ok(n),
        (Some(_), Some(_)) => Err(format!("'{item}' matches more than one item")),
        _ => Err(format!("no item of sheet {} matches '{item}'", s.number)),
    }
}

fn update(before: &Sheet, after: Sheet) -> Vec<Op> {
    if *before == after {
        return vec![];
    }
    vec![Op::Update {
        before: Entity::Sheet(before.clone()),
        after: Entity::Sheet(after),
    }]
}

/// The paper of `fields` in place of `now`, or a new sheet's.
fn paper_of(m: &Model, fields: &SheetFields, now: Option<&Paper>) -> Result<Paper, String> {
    let portrait = fields.orientation.map(|o| o == Orientation::Portrait);
    let mut p = match (&fields.format, fields.size, now) {
        (Some(f), Some(_), _) if !f.eq_ignore_ascii_case(paper::CUSTOM) => {
            return Err("give a format or a size, not both".into());
        }
        (Some(f), None, _) if f.eq_ignore_ascii_case(paper::CUSTOM) => {
            return Err("a custom sheet needs its size".into());
        }
        (_, Some(size), _) => paper::custom(m, size)?,
        (Some(f), None, _) => paper::format(f)
            .ok_or_else(|| format!("no paper format is called '{f}' (A0 to A4, ARCH-A to ARCH-E)"))?
            .paper(m, portrait),
        (None, None, Some(p)) => p.clone(),
        (None, None, None) => paper::defaults(m).0.paper(m, portrait),
    };
    if portrait.is_some_and(|portrait| portrait != (p.width < p.height)) {
        std::mem::swap(&mut p.width, &mut p.height);
    }
    if let Some(g) = fields.margins {
        p.margins = g;
    }
    if let Some(g) = fields.reference_grid {
        p.reference_grid = g;
    }
    let g = p.margins;
    let room = [p.width - g.left - g.other, p.height - 2.0 * g.other];
    if !(g.left >= 0.0 && g.other >= 0.0 && room.iter().all(|v| *v >= 50.0)) {
        return Err("the margins leave no frame".into());
    }
    Ok(p)
}

/// Copies a title block to the project when it is not there yet, and checks that it fits.
fn use_block(m: &Model, id: &str, p: &Paper) -> Result<Vec<Op>, String> {
    if id.is_empty() {
        return Ok(vec![]);
    }
    let Some(text) = paper::title_block_text(m, id) else {
        let names: Vec<String> = paper::title_blocks(m)
            .into_iter()
            .map(|(b, _)| b.id)
            .collect();
        return Err(format!(
            "there is no title block '{id}' (there are {})",
            names.join(", ")
        ));
    };
    let b = TitleBlock::parse(&text)?;
    known(m, b.variables())?;
    sheets::block_fits(&b, p)?;
    if m.title_blocks.contains_key(id) {
        return Ok(vec![]);
    }
    Ok(vec![Op::Insert {
        after: Entity::TitleBlock(TitleBlockFile { id: b.id, text }),
    }])
}

/// Sets the fields given; what else has to be done first.
fn apply(m: &Model, s: &mut Sheet, f: &SheetFields, new: bool) -> Result<Vec<Op>, String> {
    s.paper = paper_of(m, f, (!new).then_some(&s.paper))?;
    if let Some(b) = &f.title_block {
        s.title_block = b.trim().to_string();
    }
    let ops = use_block(m, &s.title_block, &s.paper)?;
    for (what, from, to) in [
        ("the title", &f.title, &mut s.title),
        ("document_type", &f.document_type, &mut s.document_type),
        ("designed_by", &f.designed_by, &mut s.designed_by),
        ("drawn_by", &f.drawn_by, &mut s.drawn_by),
        ("checked_by", &f.checked_by, &mut s.checked_by),
        ("approved_by", &f.approved_by, &mut s.approved_by),
    ] {
        if let Some(v) = from {
            *to = line(what, v)?;
        }
    }
    if let Some(d) = &f.date {
        s.date = if d.trim().is_empty() {
            None
        } else {
            Some(date(d)?)
        };
    }
    for (name, v) in &f.values {
        let name = name.strip_prefix("user.").unwrap_or(name);
        match v {
            None => {
                s.values.remove(name);
            }
            Some(v) => {
                known(m, vec![format!("user.{name}")])?;
                s.values.insert(name.into(), line(name, v)?);
            }
        }
    }
    Ok(ops)
}

fn blank_sheet(m: &Model) -> Sheet {
    let (format, title_block) = paper::defaults(m);
    let last = m.sheets.values().map(|s| s.order).max();
    Sheet {
        id: Id::new(),
        number: String::new(),
        title: String::new(),
        order: last.map_or(0, |o| o.saturating_add(1)),
        paper: format.paper(m, None),
        title_block,
        document_type: String::new(),
        designed_by: String::new(),
        drawn_by: String::new(),
        checked_by: String::new(),
        approved_by: String::new(),
        date: None,
        revisions: vec![],
        values: BTreeMap::new(),
        items: vec![],
    }
}

/// A new sheet as `create_sheet` would make it, to show before it exists, and the project it
/// is in: with its title block and without the elements.
pub fn draft(m: &Model, number: &str, fields: &SheetFields) -> Result<(Model, Sheet), String> {
    let mut with = Model::new(&m.info.name, &m.info.locale);
    with.info = m.info.clone();
    with.environment = m.environment.clone();
    with.building = m.building.clone();
    with.title_blocks = m.title_blocks.clone();
    with.images = m.images.clone();
    with.variables = m.variables.clone();
    let mut s = blank_sheet(m);
    s.number = number.trim().to_string();
    let ops = apply(m, &mut s, fields, true)?;
    with.apply_all(&ops).map_err(|e| e.to_string())?;
    Ok((with, s))
}

/// A content with every field checked.
pub fn content(m: &Model, c: &ContentInput) -> Result<SheetContent, String> {
    let kinds = [
        ("view", c.view.is_some()),
        ("detail", c.detail.is_some()),
        ("table", c.table.is_some()),
        ("note", c.note.is_some()),
        ("image", c.image.is_some()),
    ];
    let mut given = kinds.iter().filter(|(_, given)| *given);
    let (Some((kind, _)), None) = (given.next(), given.next()) else {
        return Err("content has one of view, detail, table, note and image".into());
    };
    let fields: [(&str, bool, &[&str]); 5] = [
        ("scale", c.scale.is_some(), &["view", "detail"]),
        ("crop", c.crop.is_some(), &["view"]),
        ("rows", c.rows.is_some(), &["table"]),
        ("width", c.width.is_some(), &["note", "image"]),
        ("text_height", c.text_height.is_some(), &["note"]),
    ];
    if let Some((f, ..)) = fields.iter().find(|(_, g, of)| *g && !of.contains(kind)) {
        return Err(format!("a {kind} has no {f}"));
    }
    if let Some(n) = c.scale {
        scale(n)?;
    }
    let out = if let Some(v) = &c.view {
        SheetContent::View {
            view: resolve_view(m, v)?,
            scale: c.scale,
            crop: c.crop,
        }
    } else if let Some(e) = &c.detail {
        SheetContent::Detail {
            element: m.resolve(e).map_err(|e| e.to_string())?,
            scale: c.scale.unwrap_or(20),
        }
    } else if let Some(table) = c.table {
        SheetContent::Table {
            table,
            rows: c.rows,
        }
    } else if let Some(text) = &c.note {
        SheetContent::Note {
            text: text.trim().to_string(),
            width: c.width.unwrap_or(120.0),
            text_height: c.text_height.unwrap_or(2.5),
        }
    } else {
        SheetContent::Image {
            name: c.image.clone().unwrap_or_default(),
            width: c.width.unwrap_or(50.0),
        }
    };
    check_content(m, &out)?;
    Ok(out)
}

fn check_content(m: &Model, c: &SheetContent) -> Result<(), String> {
    let wide = |w: f64| {
        if (5.0..=5000.0).contains(&w) {
            Ok(())
        } else {
            Err("a width is 5 to 5000 mm".to_string())
        }
    };
    match c {
        SheetContent::View {
            crop: Some([a, b]), ..
        } if !(0..2).all(|k| a[k].is_finite() && b[k].is_finite() && b[k] - a[k] > 1e-3) => {
            Err("crop is the lower left corner and then the upper right one".into())
        }
        SheetContent::Table {
            rows: Some([a, b]), ..
        } if a >= b => Err("rows go from the first up to a later one".into()),
        SheetContent::Note {
            text: t,
            width,
            text_height,
        } => {
            let n = t.chars().count();
            if !(1..=MAX_NOTE).contains(&n) {
                return Err(format!("a note has 1 to {MAX_NOTE} characters"));
            }
            if !TEXT_HEIGHTS.contains(text_height) {
                return Err("the height of a note's text is 1 to 50 mm".into());
            }
            wide(*width)?;
            text(m, t)
        }
        SheetContent::Image { name, width } => {
            if !m.images.contains_key(name) {
                return Err(format!(
                    "the project has no image '{name}': bring it with import_image"
                ));
            }
            wide(*width)
        }
        _ => Ok(()),
    }
}

fn caption(m: &Model, c: &Option<String>) -> Result<Option<String>, String> {
    let Some(c) = c else {
        return Ok(None);
    };
    let c = line("the caption", c)?;
    text(m, &c)?;
    Ok(Some(c))
}

/// The set with `moved` at the place `to` (from 1), as updates of the sheets whose order
/// changes.
fn reorder(m: &Model, moved: &Sheet, to: u32) -> (u32, Vec<Op>) {
    let mut ids: Vec<Id> = m.sheet_set().iter().map(|s| s.id).collect();
    ids.retain(|id| *id != moved.id);
    let at = (to.max(1) as usize - 1).min(ids.len());
    ids.insert(at, moved.id);
    let mut ops = vec![];
    for (n, id) in ids.iter().enumerate().filter(|(_, id)| **id != moved.id) {
        let before = &m.sheets[id];
        let after = Sheet {
            order: n as u32,
            ..before.clone()
        };
        ops.extend(update(before, after));
    }
    (at as u32, ops)
}

/// Where a variable of the project is used, if anywhere.
fn uses(m: &Model, name: &str) -> Option<String> {
    let full = format!("user.{name}");
    let has = |t: &str| title_block::names(t).contains(&full);
    for b in m.title_blocks.values() {
        if TitleBlock::parse(&b.text).is_ok_and(|b| b.variables().contains(&full)) {
            return Some(format!("title block '{}'", b.id));
        }
    }
    m.sheets.values().find_map(|s| {
        let used = s.items.iter().any(|i| {
            i.caption.as_deref().is_some_and(has)
                || matches!(&i.content, SheetContent::Note { text, .. } if has(text))
        });
        used.then(|| format!("sheet {}", s.number))
    })
}

// ------------------------------------------------------------------------------------ plan

pub(crate) fn plan(m: &Model, cmd: &Command) -> Result<Vec<Op>, String> {
    match cmd {
        Command::CreateSheet { number: n, fields } => {
            let mut s = blank_sheet(m);
            s.number = number(m, n, None)?;
            let mut ops = apply(m, &mut s, fields, true)?;
            ops.push(Op::Insert {
                after: Entity::Sheet(s),
            });
            Ok(ops)
        }
        Command::SetSheet {
            sheet,
            number: n,
            position,
            fields,
        } => {
            let before = find(m, sheet)?;
            let mut s = before.clone();
            if let Some(n) = n {
                s.number = number(m, n, Some(s.id))?;
            }
            let mut ops = apply(m, &mut s, fields, false)?;
            if let Some(p) = position {
                let (order, others) = reorder(m, &s, *p);
                s.order = order;
                ops.extend(others);
            }
            ops.extend(update(&before, s));
            Ok(ops)
        }
        Command::DuplicateSheet { sheet, number: n } => {
            let mut s = find(m, sheet)?;
            // a new sheet: nothing of it was issued
            s.id = Id::new();
            s.number = number(m, n, None)?;
            s.order = blank_sheet(m).order;
            s.date = None;
            s.revisions.clear();
            for i in &mut s.items {
                i.id = Id::new();
            }
            Ok(vec![Op::Insert {
                after: Entity::Sheet(s),
            }])
        }
        Command::DeleteSheet { sheet } => Ok(vec![Op::Delete {
            before: Entity::Sheet(find(m, sheet)?),
        }]),
        Command::PlaceOnSheet {
            sheet,
            content: c,
            at,
            caption: cap,
        } => {
            let before = find(m, sheet)?;
            let mut s = before.clone();
            s.items.push(SheetItem {
                id: Id::new(),
                at: point("at", *at)?,
                content: content(m, c)?,
                caption: caption(m, cap)?,
            });
            Ok(update(&before, s))
        }
        Command::SetSheetItem { sheet, item, .. } => {
            let before = find(m, sheet)?;
            let mut s = before.clone();
            let n = item_index(&s, item)?;
            set_item(m, &mut s.items[n], cmd)?;
            Ok(update(&before, s))
        }
        Command::RemoveFromSheet { sheet, item } => {
            let before = find(m, sheet)?;
            let mut s = before.clone();
            s.items.remove(item_index(&s, item)?);
            Ok(update(&before, s))
        }
        Command::AddSheetRevision {
            sheets,
            code,
            date: d,
            reference,
            description,
            by,
        } => {
            let revision = SheetRevision {
                code: line("the code", code)?,
                date: date(d)?,
                reference: line("the reference", reference)?,
                description: line("the description", description)?,
                by: line("by", by)?,
            };
            if revision.code.is_empty() {
                return Err("a revision needs its code".into());
            }
            let mut ids = BTreeSet::new();
            let mut ops = vec![];
            for r in sheets {
                let before = find(m, r)?;
                if !ids.insert(before.id) {
                    continue;
                }
                if before.revisions.iter().any(|r| r.code == revision.code) {
                    return Err(format!(
                        "sheet {} already has a revision '{}'",
                        before.number, revision.code
                    ));
                }
                let mut s = before.clone();
                s.date.get_or_insert_with(|| revision.date.clone());
                s.revisions.push(revision.clone());
                ops.extend(update(&before, s));
            }
            if ops.is_empty() {
                return Err("a revision needs the sheets it is of".into());
            }
            Ok(ops)
        }
        Command::RenumberSheets { pattern, start } => {
            let mut ops = vec![];
            for (i, s) in m.sheet_set().into_iter().enumerate() {
                let n = start.unwrap_or(1).saturating_add(i as u32);
                let mut after = s.clone();
                after.number = sheets::number(pattern, n)?.trim().to_string();
                if after.number.chars().count() > MAX_NUMBER {
                    return Err(format!(
                        "the number of a sheet has 1 to {MAX_NUMBER} characters"
                    ));
                }
                ops.extend(update(s, after));
            }
            Ok(ops)
        }
        Command::ImportTitleBlock { text } => {
            let b = TitleBlock::parse(text)?;
            known(m, b.variables())?;
            for s in m.sheets.values().filter(|s| s.title_block == b.id) {
                sheets::block_fits(&b, &s.paper).map_err(|e| format!("sheet {}: {e}", s.number))?;
            }
            let after = TitleBlockFile {
                id: b.id,
                text: text.clone(),
            };
            let before = m.title_blocks.get(&after.id).cloned();
            Ok(put(before, after, Entity::TitleBlock))
        }
        Command::ImportImage { name, data } => {
            if !title_block::valid_name(name) {
                return Err(
                    "the name of an image has lowercase letters, digits and '_', at most 40".into(),
                );
            }
            let after = images::admit(name, &images::bytes(data)?)?;
            let before = m.images.get(name).cloned();
            Ok(put(before, after, Entity::Image))
        }
        Command::DeleteImage { name } => {
            let i: &ImageFile = m
                .images
                .get(name)
                .ok_or_else(|| format!("the project has no image '{name}'"))?;
            let user = m.sheets.values().find(|s| {
                let shows =
                    |i: &SheetItem| matches!(&i.content, SheetContent::Image { name: n, .. } if n == name);
                s.items.iter().any(shows)
            });
            if let Some(s) = user {
                return Err(format!("the image '{name}' is on sheet {}", s.number));
            }
            Ok(vec![Op::Delete {
                before: Entity::Image(i.clone()),
            }])
        }
        Command::SetVariable { name, label, value } => {
            let name = name.strip_prefix("user.").unwrap_or(name);
            if !title_block::valid_name(name) {
                return Err(
                    "the name of a variable has lowercase letters, digits and '_', at most 40"
                        .into(),
                );
            }
            let before = m.variables.get(name).cloned();
            let mut v = before.clone().unwrap_or(Variable {
                name: name.into(),
                label: String::new(),
                value: String::new(),
            });
            if let Some(l) = label {
                v.label = line("the label", l)?;
            }
            if let Some(x) = value {
                v.value = line("the value", x)?;
            }
            Ok(put(before, v, Entity::Variable))
        }
        Command::DeleteVariable { name } => {
            let name = name.strip_prefix("user.").unwrap_or(name);
            let v = m
                .variables
                .get(name)
                .ok_or_else(|| format!("the project has no variable '{name}'"))?;
            if let Some(user) = uses(m, name) {
                return Err(format!("the variable '{name}' is used by {user}"));
            }
            let mut ops = vec![];
            for s in m.sheets.values() {
                let mut after = s.clone();
                after.values.remove(name);
                ops.extend(update(s, after));
            }
            ops.push(Op::Delete {
                before: Entity::Variable(v.clone()),
            });
            Ok(ops)
        }
        Command::GenerateSheets { .. } => generate(m, cmd),
        _ => unreachable!("not a sheet command"),
    }
}

/// Inserts or replaces.
fn put<T: PartialEq>(before: Option<T>, after: T, entity: fn(T) -> Entity) -> Vec<Op> {
    match before {
        None => vec![Op::Insert {
            after: entity(after),
        }],
        Some(b) if b == after => vec![],
        Some(b) => vec![Op::Update {
            before: entity(b),
            after: entity(after),
        }],
    }
}

fn set_item(m: &Model, i: &mut SheetItem, cmd: &Command) -> Result<(), String> {
    let Command::SetSheetItem {
        at,
        caption: cap,
        scale: n,
        crop,
        rows,
        text,
        width,
        text_height,
        clear,
        ..
    } = cmd
    else {
        unreachable!("not set_sheet_item");
    };
    if let Some(p) = at {
        i.at = point("at", *p)?;
    }
    if cap.is_some() {
        i.caption = caption(m, cap)?;
    }
    if let Some(n) = n {
        scale(*n)?;
    }
    // what each kind has; a field of another kind is refused
    let mut left: Vec<&str> = [
        ("scale", n.is_some()),
        ("crop", crop.is_some()),
        ("rows", rows.is_some()),
        ("text", text.is_some()),
        ("width", width.is_some()),
        ("text_height", text_height.is_some()),
    ]
    .iter()
    .filter_map(|(f, given)| given.then_some(*f))
    .collect();
    for f in clear {
        match (f, &mut i.content) {
            (SheetItemField::Caption, _) => i.caption = None,
            (SheetItemField::Scale, SheetContent::View { scale, .. }) => *scale = None,
            (SheetItemField::Crop, SheetContent::View { crop, .. }) => *crop = None,
            (SheetItemField::Rows, SheetContent::Table { rows, .. }) => *rows = None,
            _ => return Err("this item has no such field to clear".into()),
        }
    }
    let mut take = |f: &str| left.retain(|x| *x != f);
    match &mut i.content {
        SheetContent::View { scale, crop: c, .. } => {
            take("scale");
            take("crop");
            *scale = n.or(*scale);
            *c = crop.or(*c);
        }
        SheetContent::Detail { scale, .. } => {
            take("scale");
            *scale = n.unwrap_or(*scale);
        }
        SheetContent::Table { rows: r, .. } => {
            take("rows");
            *r = rows.or(*r);
        }
        SheetContent::Note {
            text: t,
            width: w,
            text_height: h,
        } => {
            take("text");
            take("width");
            take("text_height");
            if let Some(x) = text {
                *t = x.trim().to_string();
            }
            *w = width.unwrap_or(*w);
            *h = text_height.unwrap_or(*h);
        }
        SheetContent::Image { width: w, .. } => {
            take("width");
            *w = width.unwrap_or(*w);
        }
    }
    if let Some(f) = left.first() {
        return Err(format!("this item has no {f}"));
    }
    check_content(m, &i.content)
}

/// Whether a view shows more than the grid, the levels and annotations.
fn shows_something(m: &Model, v: ViewRef, f: &i18n::Formatter) -> bool {
    let empty = ["GRID", "LEVELS", "TEXT", "DIMENSIONS", "NOTES", "TAGS"];
    crate::export::view_drawing(m, v, f, Some(50))
        .is_ok_and(|d| d.drawing.items.iter().any(|i| !empty.contains(&i.layer)))
}

fn generate(m: &Model, cmd: &Command) -> Result<Vec<Op>, String> {
    let Command::GenerateSheets {
        plans,
        elevations,
        details,
        tables,
        scales,
        detail_scales,
        pattern,
        fields,
    } = cmd
    else {
        unreachable!("not generate_sheets");
    };
    if scales
        .iter()
        .chain(detail_scales)
        .any(|n| scale(*n).is_err())
    {
        return Err(format!("a scale is 1:1 to 1:{MAX_SCALE}"));
    }
    let f = sheets::formatter(m, i18n::UnitSystem::SiKn);
    let (placed, placed_tables) = sheets::shown(m);
    let mut views = vec![];
    match plans {
        Some(list) => {
            for l in list {
                views.push(resolve_view(m, &ViewInput::Plan(l.clone()))?);
            }
        }
        None => {
            let mut levels: Vec<_> = m.levels.values().collect();
            levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
            let all = levels.iter().map(|l| ViewRef::Plan(l.id));
            views.extend(all.filter(|v| shows_something(m, *v, &f)));
        }
    }
    match elevations {
        Some(list) => {
            for g in list {
                views.push(resolve_view(m, &ViewInput::Elevation(g.clone()))?);
            }
        }
        None => {
            let mut grids: Vec<_> = m.grids.values().filter(|g| g.shape.is_none()).collect();
            grids.sort_by(|a, b| {
                let key = |g: &core_bim::GridLine| g.direction == core_bim::GridDirection::Y;
                key(a).cmp(&key(b)).then(a.offset.total_cmp(&b.offset))
            });
            let all = grids.iter().map(|g| ViewRef::Elevation(g.id));
            views.extend(all.filter(|v| shows_something(m, *v, &f)));
        }
    }
    let mut seen = placed;
    views.retain(|v| seen.insert(v.id()));
    let mut elements = vec![];
    for d in details {
        let id = m.resolve(d).map_err(|e| e.to_string())?;
        if seen.insert(id) {
            elements.push(id);
        }
    }
    let mut tables = tables.clone();
    tables.retain(|t| !placed_tables.contains(t));
    tables.dedup();

    let mut like = blank_sheet(m);
    let mut ops = apply(m, &mut like, fields, true)?;
    let mut with_block = m.clone();
    for op in &ops {
        with_block.apply_op(op).map_err(|e| e.to_string())?;
    }
    // an index lists the sheets this makes too, which are not there yet: it goes last
    let index = tables.contains(&SheetTable::SheetIndex);
    tables.retain(|t| *t != SheetTable::SheetIndex);
    let plan = sheets::Plan {
        views,
        details: elements,
        tables,
        scales: scales.clone(),
        detail_scales: detail_scales.clone(),
    };
    let cx = sheets::Context {
        fmt: &f,
        today: "",
        images: true,
    };
    let default = format!("{}{{seq:3}}", f.tr("sheet.prefix", &[]));
    let pattern = pattern.as_deref().unwrap_or(&default);
    let mut n = 0;
    let mut add = |made: Vec<sheets::Made>, m: &mut Model| -> Result<Vec<Op>, String> {
        let mut out = vec![];
        for made in made {
            let mut s = Sheet {
                id: Id::new(),
                order: blank_sheet(m).order,
                title: made.title,
                items: made.items,
                ..like.clone()
            };
            s.number = loop {
                n += 1;
                let x = sheets::number(pattern, n)?.trim().to_string();
                if !m.sheets.values().any(|s| s.number == x) {
                    break number(m, &x, None)?;
                }
            };
            let op = Op::Insert {
                after: Entity::Sheet(s),
            };
            m.apply_op(&op).map_err(|e| e.to_string())?;
            out.push(op);
        }
        Ok(out)
    };
    let made = sheets::generate(&with_block, &like, &plan, &cx)?;
    let mut new = add(made, &mut with_block)?;
    if index {
        let plan = sheets::Plan {
            tables: vec![SheetTable::SheetIndex],
            ..Default::default()
        };
        // the index has a row for its own sheet: a blank one stands for it while it is laid
        let mut counted = with_block.clone();
        let stand_in = Sheet {
            id: Id::new(),
            ..like.clone()
        };
        counted.sheets.insert(stand_in.id, stand_in);
        let mut made = sheets::generate(&counted, &like, &plan, &cx)?;
        if let [one] = &mut made[..]
            && let Some(SheetItem {
                content: SheetContent::Table { rows, .. },
                ..
            }) = one.items.first_mut()
        {
            *rows = None;
        }
        new.extend(add(made, &mut with_block)?);
    }
    if new.is_empty() {
        return Ok(vec![]);
    }
    ops.extend(new);
    Ok(ops)
}

// ---------------------------------------------------------------------------------- export

/// Today where the program runs (ISO 8601), for `{print.date}`.
pub fn today() -> String {
    jiff::Zoned::now().date().to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetFile {
    /// Every sheet in one file.
    Pdf,
    /// Files in a folder, named by the sheets' numbers.
    PdfEach,
    DxfEach,
}

/// What an export wrote and what it has to say.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Exported {
    pub files: Vec<std::path::PathBuf>,
    pub warnings: Vec<String>,
}

/// Writes the sheets given (all when empty), in the order of the set: to the file `out`, or
/// in that folder.
pub fn export(
    m: &Model,
    ids: &[Id],
    kind: SheetFile,
    color: bool,
    f: &i18n::Formatter,
    out: &std::path::Path,
) -> Result<Exported, String> {
    let set: Vec<&Sheet> = m
        .sheet_set()
        .into_iter()
        .filter(|s| ids.is_empty() || ids.contains(&s.id))
        .collect();
    if set.is_empty() {
        return Err("the project has no sheets to export".into());
    }
    let today = today();
    let cx = sheets::Context {
        fmt: f,
        today: &today,
        images: true,
    };
    let write = |path: &std::path::Path, bytes: &[u8]| {
        std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
    };
    let mut done = Exported {
        files: vec![],
        warnings: vec![],
    };
    if kind == SheetFile::Pdf {
        let (bytes, warnings) = sheets::pdf(m, &set, &cx, color)?;
        write(out, &bytes)?;
        done.files.push(out.to_path_buf());
        done.warnings = warnings;
        return Ok(done);
    }
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut names = BTreeSet::new();
    for s in set {
        let (ext, bytes, warnings) = match kind {
            SheetFile::DxfEach => {
                let (text, w) = sheets::dxf(m, s, &cx);
                ("dxf", text.into_bytes(), w)
            }
            _ => {
                let (bytes, w) = sheets::pdf(m, &[s], &cx, color)?;
                ("pdf", bytes, w)
            }
        };
        // "A/1" and "A-1" would be one file
        let base = sheets::file_name(&s.number);
        let mut name = base.clone();
        let mut n = 2;
        while !names.insert(name.to_lowercase()) {
            name = format!("{base} ({n})");
            n += 1;
        }
        let path = out.join(format!("{name}.{ext}"));
        write(&path, &bytes)?;
        done.files.push(path);
        done.warnings.extend(warnings);
    }
    Ok(done)
}

// -------------------------------------------------------------------------------- describe

pub(crate) fn describe(m: &Model, e: &Entity) -> String {
    match e {
        Entity::Sheet(s) => {
            let mut out = format!("sheet {}", s.number);
            if !s.title.is_empty() {
                out += &format!(" '{}'", s.title);
            }
            out += &format!(" ({}", sheets::format_text(&s.paper));
            if let Some(r) = s.revisions.last() {
                out += &format!(", rev. {}", r.code);
            }
            let items: Vec<String> = s.items.iter().map(|i| item_text(m, i)).collect();
            if !items.is_empty() {
                out += &format!(": {}", items.join("; "));
            }
            out + ")"
        }
        Entity::TitleBlock(b) => format!("title block {}", b.id),
        Entity::Image(i) => format!("image {} ({} × {} px)", i.name, i.width, i.height),
        Entity::Variable(v) => format!("variable {} = '{}'", v.name, v.value),
        _ => String::new(),
    }
}

fn item_text(m: &Model, i: &SheetItem) -> String {
    let what = match &i.content {
        SheetContent::View { view, .. } => view_name(m, *view),
        SheetContent::Detail { element, .. } => {
            let name = m.elements.get(element).map_or("?".into(), |e| e.label());
            format!("detail of {name}")
        }
        SheetContent::Table { table, rows } => match rows {
            Some([a, b]) => format!("{} rows {a}..{b}", table.id()),
            None => table.id().to_string(),
        },
        SheetContent::Note { text, .. } => {
            format!("note '{}'", text.chars().take(30).collect::<String>())
        }
        SheetContent::Image { name, .. } => format!("image {name}"),
    };
    let scale = sheets::scale_of(m, &i.content).map_or(String::new(), |n| format!(" 1:{n}"));
    format!("{what}{scale} at {:.0}, {:.0} mm", i.at[0], i.at[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ExecContext, Session};
    use core_bim::Origin;
    use serde_json::{Value, json};

    fn run(s: &mut Session, v: Value) -> Result<(), String> {
        let cmds: Vec<Command> = serde_json::from_value(v).map_err(|e| e.to_string())?;
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// A bay with a slab of grid lines: level L1, beams V1 and V2, columns, grid A, B × 1, 2.
    fn project() -> Session {
        let mut s = Session::new("Obra", "pt-BR");
        let mut cmds = vec![json!({"op": "create_level", "name": "L1", "elevation": 3.0})];
        for (name, offset) in [("1", 0.0), ("2", 6.0)] {
            cmds.push(
                json!({"op": "create_grid_line", "name": name, "direction": "x", "offset": offset}),
            );
        }
        for (name, y) in [("A", 0.0), ("B", 4.0)] {
            cmds.push(
                json!({"op": "create_grid_line", "name": name, "direction": "y", "offset": y}),
            );
        }
        let section = json!({"type": "rectangular", "b": 0.2, "h": 0.4});
        for (name, y) in [("V1", 0.0), ("V2", 4.0)] {
            cmds.push(
                json!({"op": "create_member", "kind": "beam", "start": [0, y, 3],
                "end": [6, y, 3], "material": "C30", "section": section, "name": name}),
            );
        }
        run(&mut s, Value::Array(cmds)).unwrap();
        s
    }

    fn sheet<'a>(s: &'a Session, number: &str) -> &'a Sheet {
        let m = s.model();
        &m.sheets[&m.resolve_sheet(number).unwrap()]
    }

    /// The preview of a new sheet is the sheet `create_sheet` makes, and changes nothing.
    #[test]
    fn a_draft_is_the_sheet_to_be() {
        let mut s = project();
        let f: SheetFields =
            serde_json::from_value(json!({"title": "Formas", "format": "A2"})).unwrap();
        let (with, d) = draft(s.model(), "EST-001", &f).unwrap();
        assert!(with.elements.is_empty() && s.model().sheets.is_empty());
        let bad = SheetFields {
            format: Some("B9".into()),
            ..Default::default()
        };
        assert!(draft(s.model(), "EST-001", &bad).is_err());
        run(
            &mut s,
            json!([{"op": "create_sheet", "number": "EST-001", "title": "Formas", "format": "A2"}]),
        )
        .unwrap();
        let made = sheet(&s, "EST-001");
        assert_eq!((&d.paper, &d.title_block), (&made.paper, &made.title_block));
        assert_eq!((&d.title, &d.date), (&made.title, &made.date));
    }

    #[test]
    fn a_sheet_is_made_edited_and_copied() {
        let mut s = project();
        run(&mut s, json!([
            {"op": "create_sheet", "number": "EST-001", "title": "Formas", "format": "a1"},
            {"op": "place_on_sheet", "sheet": "EST-001", "content": {"view": {"plan": "L1"}}, "at": [30, 150]},
            {"op": "place_on_sheet", "sheet": "EST-001", "content": {"detail": "V1"}, "at": [300, 150], "caption": "Viga {sheet.number}"},
            {"op": "create_sheet", "number": "EST-002", "size": [420, 1200], "title_block": ""},
            {"op": "create_sheet", "number": "EST-003", "format": "A4", "orientation": "landscape"},
        ]))
        .unwrap();
        let a = sheet(&s, "EST-001");
        assert_eq!((a.paper.width, a.paper.height), (841.0, 594.0));
        assert_eq!(a.title_block, "iso-180");
        assert!(
            s.model().title_blocks.contains_key("iso-180"),
            "copied to the project"
        );
        assert_eq!(a.items.len(), 2);
        assert_eq!(sheet(&s, "EST-002").paper.format, "custom");
        assert_eq!(sheet(&s, "EST-003").paper.width, 297.0);

        let item = a.items[1].id.to_string();
        run(&mut s, json!([
            {"op": "set_sheet_item", "sheet": "EST-001", "item": &item[..8], "scale": 25, "at": [310, 150], "clear": ["caption"]},
            {"op": "set_sheet", "sheet": "EST-003", "number": "EST-000", "position": 1, "orientation": "portrait"},
            {"op": "add_sheet_revision", "sheets": ["EST-001", "EST-000"], "code": "A", "date": "2026-12-17"},
            {"op": "duplicate_sheet", "sheet": "EST-001", "number": "EST-004"},
        ]))
        .unwrap();
        let a = sheet(&s, "EST-001");
        assert_eq!(a.items[1].at, [310.0, 150.0]);
        assert_eq!(a.items[1].caption, None);
        assert!(matches!(
            a.items[1].content,
            SheetContent::Detail { scale: 25, .. }
        ));
        assert_eq!(
            a.date.as_deref(),
            Some("2026-12-17"),
            "that of the first revision"
        );
        let copy = sheet(&s, "EST-004");
        assert!(copy.revisions.is_empty() && copy.date.is_none());
        assert_ne!(copy.items[0].id, a.items[0].id);
        let order: Vec<&str> = s
            .model()
            .sheet_set()
            .iter()
            .map(|s| s.number.as_str())
            .collect();
        assert_eq!(order, ["EST-000", "EST-001", "EST-002", "EST-004"]);
        assert_eq!(sheet(&s, "EST-000").paper.width, 210.0);

        run(
            &mut s,
            json!([{"op": "renumber_sheets", "pattern": "E{seq:2}", "start": 10}]),
        )
        .unwrap();
        assert_eq!(sheet(&s, "E11").title, "Formas");
        run(
            &mut s,
            json!([
                {"op": "remove_from_sheet", "sheet": "E11", "item": item},
                {"op": "delete_sheet", "sheet": "E13"},
            ]),
        )
        .unwrap();
        assert_eq!(sheet(&s, "E11").items.len(), 1);
        assert_eq!(s.model().sheets.len(), 3);
    }

    #[test]
    fn what_is_refused() {
        let mut s = project();
        run(&mut s, json!([
            {"op": "create_sheet", "number": "1"},
            {"op": "add_sheet_revision", "sheets": ["1"], "code": "A", "date": "2026-12-17"},
            {"op": "place_on_sheet", "sheet": "1", "content": {"view": {"plan": "L1"}}, "at": [30, 150]},
        ]))
        .unwrap();
        let item = sheet(&s, "1").items[0].id.to_string();
        let place =
            |c: Value| json!({"op": "place_on_sheet", "sheet": "1", "content": c, "at": [0, 0]});
        for (cmd, why) in [
            (json!({"op": "create_sheet", "number": "1"}), "already"),
            (json!({"op": "create_sheet", "number": " "}), "1 to 40"),
            (
                json!({"op": "create_sheet", "number": "2", "format": "B5"}),
                "no paper format",
            ),
            (
                json!({"op": "create_sheet", "number": "2", "format": "A1", "size": [500, 500]}),
                "not both",
            ),
            (
                json!({"op": "create_sheet", "number": "2", "size": [50, 500]}),
                "100 to 5000",
            ),
            (
                json!({"op": "create_sheet", "number": "2", "title_block": "x"}),
                "no title block",
            ),
            (
                json!({"op": "create_sheet", "number": "2", "size": [150, 150]}),
                "180 ×",
            ),
            (
                json!({"op": "create_sheet", "number": "2", "margins": {"left": 900, "other": 10}}),
                "no frame",
            ),
            (
                json!({"op": "create_sheet", "number": "2", "date": "2026-02-29"}),
                "not a date",
            ),
            (
                json!({"op": "set_sheet", "sheet": "1", "values": {"obra": "x"}}),
                "no variable",
            ),
            (json!({"op": "delete_sheet", "sheet": "9"}), "9"),
            (
                json!({"op": "add_sheet_revision", "sheets": ["1"], "code": "A", "date": "2026-12-18"}),
                "already",
            ),
            (
                json!({"op": "add_sheet_revision", "sheets": [], "code": "B", "date": "2026-12-18"}),
                "needs the sheets",
            ),
            (json!({"op": "renumber_sheets", "pattern": "S-1"}), "{seq}"),
            (
                json!({"op": "renumber_sheets", "pattern": "{seq}{n}"}),
                "{seq}",
            ),
            (place(json!({})), "one of"),
            (place(json!({"note": "a", "image": "b"})), "one of"),
            (place(json!({"view": {"plan": "Z"}})), "no level"),
            (
                place(json!({"view": {"plan": "L1"}, "rows": [0, 1]})),
                "has no rows",
            ),
            (
                place(json!({"view": {"plan": "L1"}, "crop": [[1, 1], [0, 2]]})),
                "crop",
            ),
            (place(json!({"view": {"plan": "L1"}, "scale": 0})), "scale"),
            (place(json!({"detail": "nope"})), "nope"),
            (
                place(json!({"table": "sheet_index", "rows": [2, 2]})),
                "rows",
            ),
            (place(json!({"note": "{project.nome}"})), "project.nome"),
            (place(json!({"note": "{user.lote}"})), "lote"),
            (place(json!({"note": "a", "width": 1})), "width"),
            (place(json!({"image": "logo"})), "no image"),
            (
                json!({"op": "set_sheet_item", "sheet": "1", "item": item, "text": "x"}),
                "no text",
            ),
            (
                json!({"op": "set_sheet_item", "sheet": "1", "item": item, "clear": ["rows"]}),
                "clear",
            ),
            (
                json!({"op": "remove_from_sheet", "sheet": "1", "item": "ffff"}),
                "no item",
            ),
            (
                json!({"op": "import_title_block", "text": "kind = 1"}),
                "kind",
            ),
            (
                json!({"op": "import_image", "name": "logo", "data": "AAAA"}),
                "PNG",
            ),
            (
                json!({"op": "import_image", "name": "../logo", "data": "AAAA"}),
                "lowercase",
            ),
            (json!({"op": "delete_image", "name": "logo"}), "no image"),
            (
                json!({"op": "set_variable", "name": "Lote 1", "value": ""}),
                "lowercase",
            ),
            (
                json!({"op": "delete_variable", "name": "lote"}),
                "no variable",
            ),
            (
                json!({"op": "generate_sheets", "format": "A4", "scales": [1]}),
                "needs",
            ),
        ] {
            let revision = s.model().revision;
            let e = run(&mut s, json!([cmd.clone()])).expect_err(&cmd.to_string());
            assert!(e.contains(why), "{cmd}: {e}");
            assert_eq!(s.model().revision, revision);
        }
    }

    #[test]
    fn an_office_s_title_block_variables_and_logo() {
        let mut s = project();
        let block = |width: u32, text: &str| {
            format!(
                "kind = \"title_block\"\nformat = 1\nid = \"office\"\nanchor = \"bottom_right\"\n\
                 width = {width}\nheight = 40\n[[cell]]\nat = [0, 0]\nsize = [90, 20]\ntext = \"{text}\"\n"
            )
        };
        let import = |text: String| json!([{"op": "import_title_block", "text": text}]);
        let e = run(&mut s, import(block(180, "{user.lote}"))).unwrap_err();
        assert!(e.contains("set_variable"), "{e}");
        run(&mut s, json!([
            {"op": "set_variable", "name": "lote", "label": "Lote", "value": "7"},
            {"op": "import_title_block", "text": block(180, "{user.lote}")},
            {"op": "create_sheet", "number": "1", "format": "A4", "title_block": "office"},
            {"op": "create_sheet", "number": "2", "format": "A4", "title_block": "office", "values": {"lote": "8"}},
        ]))
        .unwrap();
        let f = sheets::formatter(s.model(), i18n::UnitSystem::SiKn);
        let cx = sheets::Context {
            fmt: &f,
            today: "2026-12-17",
            images: true,
        };
        let lote = |s: &Session, n: &str| sheets::value(s.model(), sheet(s, n), "user.lote", &cx);
        assert_eq!((lote(&s, "1"), lote(&s, "2")), ("7".into(), "8".into()));
        run(
            &mut s,
            json!([{"op": "set_sheet", "sheet": "2", "values": {"lote": null}}]),
        )
        .unwrap();
        assert_eq!(lote(&s, "2"), "7");

        let e = run(&mut s, json!([{"op": "delete_variable", "name": "lote"}])).unwrap_err();
        assert!(e.contains("office"), "{e}");
        let e = run(&mut s, import(block(200, "x"))).unwrap_err();
        assert!(e.contains("sheet") && e.contains("180"), "{e}");
        run(&mut s, import(block(180, "x"))).unwrap();
        run(&mut s, json!([{"op": "delete_variable", "name": "lote"}])).unwrap();
        assert!(s.model().variables.is_empty());
    }

    /// Generating again adds only what is missing; undo takes it back; a deleted level leaves
    /// its sheet without its plan.
    #[test]
    fn sheets_are_generated() {
        let mut s = project();
        run(
            &mut s,
            json!([{"op": "generate_sheets", "tables": ["material_list", "sheet_index"]}]),
        )
        .unwrap();
        let titles: Vec<&str> = s
            .model()
            .sheet_set()
            .iter()
            .map(|s| s.title.as_str())
            .collect();
        assert_eq!(
            titles,
            [
                "Planta — L1",
                "Elevação — A",
                "Elevação — B",
                "Lista de materiais",
                "Lista de pranchas"
            ]
        );
        assert_eq!(s.model().sheet_set()[0].number, "EST-001");
        // the index lists its own sheet too
        let index = sheet(&s, "EST-005");
        assert!(matches!(
            index.items[0].content,
            SheetContent::Table { rows: None, .. }
        ));
        let f = sheets::formatter(s.model(), i18n::UnitSystem::SiKn);
        let cx = sheets::Context {
            fmt: &f,
            today: "2026-12-17",
            images: true,
        };
        for x in s.model().sheet_set() {
            let c = sheets::compose(s.model(), x, &cx);
            let only_blanks = |w: &sheets::Warning| matches!(w, sheets::Warning::Blank { .. });
            assert!(
                c.warnings.iter().all(only_blanks),
                "{}: {:?}",
                x.number,
                c.warnings
            );
        }

        let before = s.model().clone();
        run(
            &mut s,
            json!([{"op": "generate_sheets", "tables": ["material_list", "sheet_index"]}]),
        )
        .unwrap();
        assert_eq!(s.model().sheets, before.sheets, "nothing is missing");

        run(&mut s, json!([
            {"op": "delete_element", "element": "V1"}, {"op": "delete_element", "element": "V2"},
            {"op": "delete_level", "level": "L1"},
        ]))
        .unwrap();
        assert!(sheet(&s, "EST-001").items.is_empty(), "the sheet stays");
        s.undo(&ExecContext::local_human(Origin::Cli, "t")).unwrap();
        assert_eq!(s.model().sheets, before.sheets);
    }

    #[test]
    fn sheets_survive_a_save() {
        let mut s = project();
        run(&mut s, json!([{"op": "generate_sheets"}])).unwrap();
        let path = std::env::temp_dir().join(format!("stcad-sheets-{}.stcad", std::process::id()));
        let path = s.save_as(&path, true).unwrap();
        let again = Session::open(&path).unwrap();
        assert_eq!(again.model().sheets, s.model().sheets);
        assert_eq!(again.model().title_blocks, s.model().title_blocks);
        std::fs::remove_file(path).unwrap();
    }
}
