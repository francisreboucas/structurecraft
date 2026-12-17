//! Title blocks (RFC 0017 §3): TOML files of cells in millimetres that an office can write,
//! and the `{variables}` their texts, and those of sheets, may use. Files are hostile input:
//! their size, cells, keys, sizes and variables are checked before anything is drawn.

use std::collections::BTreeMap;

use serde::Deserialize;

/// Largest title block file (bytes), most cells and most tables of one.
pub const MAX_BYTES: usize = 256 << 10;
pub const MAX_CELLS: usize = 200;
const MAX_TABLES: usize = 10;
/// Largest side of a title block or a cell (mm): that of the largest paper.
const MAX_SIZE: f64 = 5000.0;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TitleBlock {
    kind: String,
    format: u32,
    pub id: String,
    #[serde(default)]
    pub title: Label,
    pub anchor: Anchor,
    pub width: f64,
    /// Of a corner block; a strip is as high as the frame.
    #[serde(default)]
    pub height: Option<f64>,
    #[serde(default, rename = "cell")]
    pub cells: Vec<Cell>,
    #[serde(default, rename = "table")]
    pub tables: Vec<Table>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    /// In the lower right corner of the frame.
    BottomRight,
    /// A strip along the frame's right edge.
    Right,
}

/// The edge of a strip that a place is measured from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum From {
    #[default]
    Bottom,
    Top,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// A text in one language for all, or one per language.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Label {
    One(String),
    ByLocale(BTreeMap<String, String>),
}

impl Default for Label {
    fn default() -> Self {
        Label::One(String::new())
    }
}

impl Label {
    /// In `locale` ("pt-BR"), else in English, else in any.
    pub fn get(&self, locale: &str) -> &str {
        match self {
            Label::One(s) => s,
            Label::ByLocale(m) => m
                .get(locale)
                .or_else(|| m.get("en-US"))
                .or_else(|| m.values().next())
                .map_or("", String::as_str),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cell {
    /// Lower left corner from the block's; from the top, the distance down to the cell's upper
    /// edge.
    pub at: [f64; 2],
    pub size: [f64; 2],
    #[serde(default)]
    pub from: From,
    #[serde(default)]
    pub label: Label,
    #[serde(default)]
    pub text: String,
    /// Height of the capitals of the text (mm).
    #[serde(default = "text_height")]
    pub height: f64,
    #[serde(default)]
    pub align: Align,
    #[serde(default)]
    pub bold: bool,
    /// The name of an image of the project.
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default = "yes")]
    pub border: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TableKind {
    Revisions,
}

/// The sheet's latest revisions, the newest at the bottom.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    pub kind: TableKind,
    pub at: [f64; 2],
    pub size: [f64; 2],
    #[serde(default)]
    pub from: From,
    /// Height of a row (mm).
    pub row: f64,
    pub columns: Columns,
}

/// The widths of a revision table's columns (mm); 0 leaves one out.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Columns {
    #[serde(default)]
    pub code: f64,
    #[serde(default)]
    pub reference: f64,
    #[serde(default)]
    pub date: f64,
    #[serde(default)]
    pub description: f64,
    #[serde(default)]
    pub by: f64,
}

fn text_height() -> f64 {
    2.5
}
fn yes() -> bool {
    true
}

impl TitleBlock {
    /// Reads and checks a title block file.
    pub fn parse(text: &str) -> Result<TitleBlock, String> {
        if text.len() > MAX_BYTES {
            return Err(format!(
                "the title block file is larger than {} KiB",
                MAX_BYTES >> 10
            ));
        }
        let b: TitleBlock = toml::from_str(text).map_err(|e| e.to_string())?;
        if b.kind != "title_block" {
            return Err(format!("kind '{}' is not a title block", b.kind));
        }
        if b.format != 1 {
            return Err(format!(
                "title block format {} is not read by this build (it reads 1)",
                b.format
            ));
        }
        if !crate::valid_id(&b.id) {
            return Err(format!(
                "'{}' is not an id: lowercase letters, digits and '-'",
                b.id
            ));
        }
        if b.cells.len() > MAX_CELLS || b.tables.len() > MAX_TABLES {
            return Err(format!(
                "a title block has at most {MAX_CELLS} cells and {MAX_TABLES} tables"
            ));
        }
        let size = |v: f64| v.is_finite() && v > 0.0 && v <= MAX_SIZE;
        if !size(b.width) {
            return Err(format!("the width must be from 0 to {MAX_SIZE} mm"));
        }
        let height = match (b.anchor, b.height) {
            (Anchor::BottomRight, Some(h)) if size(h) => h,
            (Anchor::BottomRight, _) => {
                return Err(format!(
                    "a corner title block needs a height of up to {MAX_SIZE} mm"
                ));
            }
            (Anchor::Right, None) => MAX_SIZE,
            (Anchor::Right, Some(_)) => {
                return Err(
                    "a strip (anchor = \"right\") has the frame's height: leave `height` out"
                        .into(),
                );
            }
        };
        let within = |what: String, at: [f64; 2], s: [f64; 2], top: f64| {
            let ok = size(s[0])
                && size(s[1])
                && at.iter().all(|v| v.is_finite() && *v >= 0.0)
                && at[0] + s[0] <= b.width + 1e-6
                && at[1] + s[1] <= top + 1e-6;
            if ok {
                Ok(())
            } else {
                Err(format!("{what} is not within the title block"))
            }
        };
        for (i, c) in b.cells.iter().enumerate() {
            let what = format!("cell {}", i + 1);
            within(what.clone(), c.at, c.size, height)?;
            if !(c.height.is_finite() && (1.0..=50.0).contains(&c.height)) {
                return Err(format!("{what}: the text height is from 1 to 50 mm"));
            }
            check(&c.text).map_err(|e| format!("{what}: {e}"))?;
            if let Label::ByLocale(m) = &c.label
                && m.is_empty()
            {
                return Err(format!("{what}: the label has no text"));
            }
        }
        for (i, t) in b.tables.iter().enumerate() {
            // it may stand on a corner block, which is then higher where it is drawn
            let what = format!("table {}", i + 1);
            within(what.clone(), t.at, t.size, MAX_SIZE)?;
            if !(t.row.is_finite() && (2.0..=50.0).contains(&t.row)) {
                return Err(format!("{what}: the row height is from 2 to 50 mm"));
            }
            let c = t.columns;
            let all = [c.code, c.reference, c.date, c.description, c.by];
            if all.iter().any(|w| !w.is_finite() || *w < 0.0)
                || all.iter().sum::<f64>() > t.size[0] + 1e-6
            {
                return Err(format!("{what}: the columns do not fit its width"));
            }
        }
        Ok(b)
    }

    /// The names of the variables its texts use.
    pub fn variables(&self) -> Vec<String> {
        let mut v: Vec<String> = self.cells.iter().flat_map(|c| names(&c.text)).collect();
        v.sort();
        v.dedup();
        v
    }
}

// ------------------------------------------------------------------------------- variables

/// The variables every project has; its own are `user.<name>`.
pub const VARIABLES: &[&str] = &[
    "project.name",
    "project.number",
    "project.client",
    "project.address",
    "project.city",
    "project.region",
    "project.country",
    "project.engineer",
    "project.profession",
    "project.license",
    "project.registration",
    "project.company",
    "project.revision",
    "project.notes",
    "sheet.number",
    "sheet.title",
    "sheet.date",
    "sheet.document_type",
    "sheet.designed_by",
    "sheet.drawn_by",
    "sheet.checked_by",
    "sheet.approved_by",
    "sheet.revision",
    "sheet.revision_date",
    "sheet.index",
    "sheet.count",
    "sheet.scale",
    "sheet.format",
    "codes.steel",
    "codes.concrete",
    "print.date",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Variable(String),
}

/// Whether a name may follow `user.`.
pub fn valid_name(name: &str) -> bool {
    (1..=40).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// A text split at its `{variables}`; `{{` and `}}` are braces. Fails on an unknown name and
/// on a brace alone.
pub fn pieces(text: &str) -> Result<Vec<Piece>, String> {
    let mut out = vec![];
    let mut plain = String::new();
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '{' | '}' if it.peek() == Some(&c) => {
                it.next();
                plain.push(c);
            }
            '{' => {
                let mut name = String::new();
                loop {
                    match it.next() {
                        Some('}') => break,
                        Some(c) if c != '{' && name.len() < 60 => name.push(c),
                        _ => {
                            return Err(format!(
                                "'{{{name}' is not closed (a brace is written {{{{)"
                            ));
                        }
                    }
                }
                let known = VARIABLES.contains(&name.as_str())
                    || name.strip_prefix("user.").is_some_and(valid_name);
                if !known {
                    return Err(format!("unknown variable {{{name}}}"));
                }
                if !plain.is_empty() {
                    out.push(Piece::Text(std::mem::take(&mut plain)));
                }
                out.push(Piece::Variable(name));
            }
            '}' => return Err("a '}' alone is written }}".into()),
            c => plain.push(c),
        }
    }
    if !plain.is_empty() {
        out.push(Piece::Text(plain));
    }
    Ok(out)
}

/// Whether a text's variables are known.
pub fn check(text: &str) -> Result<(), String> {
    pieces(text).map(|_| ())
}

/// The names of the variables of a text.
pub fn names(text: &str) -> Vec<String> {
    pieces(text)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| match p {
            Piece::Variable(n) => Some(n),
            Piece::Text(_) => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: &str = "kind = \"title_block\"\nformat = 1\nid = \"office\"\nanchor = \
        \"bottom_right\"\nwidth = 180\nheight = 60\n[[cell]]\nat = [0, 0]\nsize = [90, 20]\n\
        label = { en-US = \"Client\", pt-BR = \"Cliente\" }\ntext = \"{project.client}\"\n";

    #[test]
    fn a_title_block_is_read() {
        let b = TitleBlock::parse(OK).unwrap();
        assert_eq!(b.cells[0].label.get("pt-BR"), "Cliente");
        assert_eq!(b.cells[0].label.get("fr"), "Client");
        assert_eq!(b.variables(), ["project.client"]);
        assert!(b.cells[0].border && b.cells[0].height == 2.5);
    }

    #[test]
    fn hostile_files_are_refused() {
        let bad = |a: &str, b: &str, says: &str| {
            assert!(OK.contains(a), "{a}");
            let e = TitleBlock::parse(&OK.replacen(a, b, 1)).unwrap_err();
            assert!(e.contains(says), "{b}: {e}");
        };
        bad("format = 1", "format = 2", "format 2");
        bad("\"title_block\"", "\"shapes\"", "not a title block");
        bad("\"office\"", "\"../x\"", "not an id");
        bad("width = 180", "width = nan", "width");
        bad("width = 180", "width = -1", "width");
        bad("height = 60\n", "", "height");
        bad(
            "size = [90, 20]",
            "size = [190, 20]",
            "cell 1 is not within",
        );
        bad(
            "size = [90, 20]",
            "size = [inf, 20]",
            "cell 1 is not within",
        );
        bad("at = [0, 0]", "at = [0, 50]", "cell 1 is not within");
        bad("at = [0, 0]", "at = [-1, 0]", "cell 1 is not within");
        bad("{project.client}", "{project.password}", "unknown variable");
        bad("{project.client}", "{project.client", "not closed");
        bad(
            "at = [0, 0]",
            "at = [0, 0]\nscript = \"x\"",
            "unknown field",
        );
        let many = OK.to_string() + &"[[cell]]\nat = [0, 0]\nsize = [1, 1]\n".repeat(MAX_CELLS);
        assert!(TitleBlock::parse(&many).unwrap_err().contains("at most"));
        let big = format!("{OK}#{}", "x".repeat(MAX_BYTES));
        assert!(TitleBlock::parse(&big).unwrap_err().contains("larger"));
    }

    #[test]
    fn texts_split_at_their_variables() {
        use Piece::*;
        assert_eq!(
            pieces("{{a}} {sheet.number}/{user.crea_2}").unwrap(),
            [
                Text("{a} ".into()),
                Variable("sheet.number".into()),
                Text("/".into()),
                Variable("user.crea_2".into())
            ]
        );
        for bad in [
            "{",
            "}",
            "{}",
            "{x}",
            "{user.}",
            "{user.A}",
            "{ sheet.number }",
            "{a{b}}",
        ] {
            assert!(pieces(bad).is_err(), "{bad}");
        }
    }
}
