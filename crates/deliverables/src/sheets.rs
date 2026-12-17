//! Drawing sheets put together (RFC 0017 §4 and §5): the frame, the title block with the
//! values of its variables and everything placed on the sheet, as one [`Drawing`] in
//! millimetres of paper that the PDF, the DXF and the screen draw, with what is wrong with it.

use std::collections::{BTreeMap, BTreeSet};

use core_bim::{Id, Model, Paper, Sheet, SheetContent, SheetItem, SheetTable, ViewRef};
use environment_files::SheetLayout;
use environment_files::title_block::{self, Align, Anchor, Cell, From as Edge, Piece, TitleBlock};
use i18n::{Formatter, Locale};
use serde::Serialize;

use crate::drawing::{Drawing, Rect, Shape, Text, TextAlign};
use crate::sheet_tables::{self, HEAD, TITLE_ROW};
use crate::{fonts, paper};

/// Space between the lines of a text, in text heights.
const PITCH: f64 = 1.5;
/// How much a text may be narrowed to fit.
const NARROWEST: f64 = 0.7;
/// Height of a cell's label (mm).
const LABEL: f64 = 1.8;
pub(crate) const PAD: f64 = 1.0;
/// Height of the caption under a drawing, its space included (mm).
const CAPTION: f64 = 12.0;

/// What a sheet is put together for.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub fmt: &'a Formatter,
    /// The day of the export (ISO 8601), for `{print.date}`.
    pub today: &'a str,
    /// Whether the writer draws images; where it does not (DXF), a logo's cell shows the
    /// company's name.
    pub images: bool,
}

/// The language of a project's sheets is the project's, whatever the program's.
pub fn formatter(model: &Model, units: i18n::UnitSystem) -> Formatter {
    Formatter::new(
        Locale::parse(&model.info.locale).unwrap_or(Locale::REFERENCE),
        units,
    )
}

/// What an export should tell; nothing here prevents it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "warning", rename_all = "snake_case")]
pub enum Warning {
    OutsideFrame {
        item: String,
    },
    OverTitleBlock {
        item: String,
    },
    Overlap {
        a: String,
        b: String,
    },
    /// Variables without a value, whose places are left blank.
    Blank {
        variables: Vec<String>,
    },
    CutText {
        text: String,
    },
    /// Rows of a placed table that are on no sheet.
    MissingRows {
        table: SheetTable,
        rows: usize,
    },
    /// Annotations that no longer hold on to what they were made on.
    Loose {
        item: String,
        count: usize,
    },
    /// A drawing that cannot be made: its view or element is gone, or it has nothing to show.
    NotDrawn {
        item: String,
        why: String,
    },
    TitleBlock {
        why: String,
    },
}

impl Warning {
    pub fn text(&self, f: &Formatter) -> String {
        let n;
        let (key, args): (&str, Vec<(&str, &str)>) = match self {
            Warning::OutsideFrame { item } => ("outside", vec![("item", item)]),
            Warning::OverTitleBlock { item } => ("over_block", vec![("item", item)]),
            Warning::Overlap { a, b } => ("overlap", vec![("a", a), ("b", b)]),
            Warning::Blank { variables } => {
                n = variables.join(", ");
                ("blank", vec![("names", &n)])
            }
            Warning::CutText { text } => ("cut", vec![("text", text)]),
            Warning::MissingRows { table, rows } => {
                n = rows.to_string();
                let name = f.tr(&format!("sheet.table.{}", table.id()), &[]);
                return f.tr("sheet.warn.rows", &[("table", &name), ("n", &n)]);
            }
            Warning::Loose { item, count } => {
                n = count.to_string();
                ("loose", vec![("item", item), ("n", &n)])
            }
            Warning::NotDrawn { item, why } => ("not_drawn", vec![("item", item), ("why", why)]),
            Warning::TitleBlock { why } => ("title_block", vec![("why", why)]),
        };
        f.tr(&format!("sheet.warn.{key}"), &args)
    }
}

/// A sheet ready to be written or shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Composed {
    /// mm.
    pub width: f64,
    pub height: f64,
    pub drawing: Drawing,
    /// The box of each item, in the sheet's order.
    pub boxes: Vec<(Id, Rect)>,
    /// Where each item's shapes are among those of the drawing.
    pub parts: Vec<std::ops::Range<usize>>,
    pub warnings: Vec<Warning>,
}

impl Composed {
    /// The warnings, each with the sheet it is about.
    pub fn texts(&self, sheet: &Sheet, f: &Formatter) -> Vec<String> {
        let text = |w: &Warning| format!("{}: {}", sheet.number, w.text(f));
        self.warnings.iter().map(text).collect()
    }
}

// ------------------------------------------------------------------------------- variables

/// An ISO 8601 date as the language writes it; as it is when it is not one.
pub fn date_text(iso: &str, f: &Formatter) -> String {
    if !valid_date(iso) {
        return iso.into();
    }
    let (y, m, d) = (&iso[..4], &iso[5..7], &iso[8..]);
    match f.locale {
        Locale::PtBr => format!("{d}/{m}/{y}"),
        Locale::EnUs => format!("{m}/{d}/{y}"),
    }
}

/// Whether a text is a date of the calendar, as `2026-12-17`.
pub fn valid_date(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    if !(digits(0..4) && digits(5..7) && digits(8..10)) {
        return false;
    }
    let n = |r: std::ops::Range<usize>| b[r].iter().fold(0, |v, c| v * 10 + u32::from(c - b'0'));
    let (y, m, d) = (n(0..4), n(5..7), n(8..10));
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    (1..=days).contains(&d)
}

/// "nbr8800:2008" as people write it: "NBR 8800:2008".
fn code_name(id: &str) -> String {
    let i = id.find(|c: char| c.is_ascii_digit()).unwrap_or(id.len());
    let (name, rest) = id.split_at(i);
    format!("{} {rest}", name.trim_end().to_uppercase())
        .trim()
        .to_string()
}

/// The paper's format as `{sheet.format}` writes it.
pub fn format_text(p: &Paper) -> String {
    match paper::format(&p.format) {
        Some(f) => f.title.clone(),
        None => format!("{:.0} × {:.0} mm", p.width, p.height),
    }
}

/// The value of a variable on a sheet; empty when it has none.
pub fn value(model: &Model, sheet: &Sheet, name: &str, cx: &Context) -> String {
    let f = cx.fmt;
    if let Some(own) = name.strip_prefix("user.") {
        let default = || model.variables.get(own).map(|v| v.value.clone());
        let mine = sheet.values.get(own).cloned();
        return mine.or_else(default).unwrap_or_default();
    }
    let empty = core_bim::Identification::default();
    let p = model
        .building
        .as_ref()
        .map_or(&empty, |b| &b.identification);
    let last = sheet.revisions.last();
    let date = |d: Option<&str>| d.map(|d| date_text(d, f)).unwrap_or_default();
    let code = |steel: bool| {
        let codes = &environment::workspace::of(model).environment.spec.codes;
        let id = if steel { &codes.steel } else { &codes.concrete };
        id.as_deref().map(code_name).unwrap_or_default()
    };
    match name {
        "project.name" => model.info.name.clone(),
        "project.number" => p.number.clone(),
        "project.client" => p.client.clone(),
        "project.address" => p.address.clone(),
        "project.city" => p.city.clone(),
        "project.region" => p.region.clone(),
        "project.country" => p.country.clone(),
        "project.engineer" => p.engineer.clone(),
        "project.profession" => p.profession.clone(),
        "project.license" => p.license.clone(),
        "project.registration" => p.registration.clone(),
        "project.company" => p.company.clone(),
        "project.revision" => p.revision.clone(),
        "project.notes" => p.notes.clone(),
        "sheet.number" => sheet.number.clone(),
        "sheet.title" => sheet.title.clone(),
        "sheet.date" => date(sheet.date.as_deref()),
        "sheet.document_type" => match sheet.document_type.trim() {
            "" => f.tr("sheet.document_type", &[]),
            own => own.into(),
        },
        "sheet.designed_by" => sheet.designed_by.clone(),
        "sheet.drawn_by" => sheet.drawn_by.clone(),
        "sheet.checked_by" => sheet.checked_by.clone(),
        "sheet.approved_by" => sheet.approved_by.clone(),
        "sheet.revision" => last.map(|r| r.code.clone()).unwrap_or_default(),
        "sheet.revision_date" => date(last.map(|r| r.date.as_str())),
        "sheet.index" => {
            let set = model.sheet_set();
            let i = set.iter().position(|s| s.id == sheet.id);
            i.map(|i| (i + 1).to_string()).unwrap_or_default()
        }
        "sheet.count" => model.sheets.len().to_string(),
        "sheet.scale" => {
            let scales: BTreeSet<u32> = sheet
                .items
                .iter()
                .filter_map(|i| scale_of(model, &i.content))
                .collect();
            match scales.len() {
                0 => String::new(),
                1 => scales.first().map(|n| format!("1:{n}")).unwrap_or_default(),
                _ => f.tr("sheet.as_indicated", &[]),
            }
        }
        "sheet.format" => format_text(&sheet.paper),
        "codes.steel" => code(true),
        "codes.concrete" => code(false),
        "print.date" => date(Some(cx.today)),
        _ => String::new(),
    }
}

/// The scale of a drawing on a sheet; `None` for tables, notes and images.
pub fn scale_of(model: &Model, c: &SheetContent) -> Option<u32> {
    match c {
        SheetContent::View { view, scale, .. } => {
            Some(scale.unwrap_or_else(|| model.view_scale(*view)))
        }
        SheetContent::Detail { scale, .. } => Some(*scale),
        _ => None,
    }
}

// ----------------------------------------------------------------------------------- texts

/// A text made to fit a box: its lines, the width factor, and whether some of it was cut.
#[derive(Debug, Clone, PartialEq)]
struct Fitted {
    lines: Vec<String>,
    narrow: f64,
    cut: bool,
}

/// Breaks a text at its spaces, and words longer than a line where they must.
fn wrap(text: &str, height: f64, bold: bool, width: f64) -> Vec<String> {
    let w = |s: &str| fonts::width(s, height, bold);
    let mut out = vec![];
    for para in text.lines() {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let joined = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if w(&joined) <= width {
                line = joined;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            for c in word.chars() {
                line.push(c);
                if w(&line) > width && line.chars().count() > 1 {
                    line.pop();
                    out.push(std::mem::take(&mut line));
                    line.push(c);
                }
            }
        }
        out.push(line);
    }
    out
}

/// First narrowed down to 70 %, then wrapped when the box is high enough, then cut with "…".
fn fit(text: &str, height: f64, bold: bool, [w, h]: [f64; 2]) -> Fitted {
    let text = text.trim();
    let widest = text
        .lines()
        .map(|l| fonts::width(l, height, bold))
        .fold(0.0, f64::max);
    let rows = ((h / height - 1.0) / PITCH + 1e-9).floor().max(0.0) as usize + 1;
    if widest * NARROWEST <= w && text.lines().count() <= rows {
        return Fitted {
            lines: text.lines().map(String::from).collect(),
            narrow: if widest > w { w / widest } else { 1.0 },
            cut: false,
        };
    }
    let room = w / NARROWEST;
    let mut lines = wrap(text, height, bold, room);
    let cut = lines.len() > rows;
    if cut {
        lines.truncate(rows);
        if let Some(last) = lines.last_mut() {
            while !last.is_empty() && fonts::width(&format!("{last}…"), height, bold) > room {
                last.pop();
            }
            last.push('…');
        }
    }
    Fitted {
        lines,
        narrow: NARROWEST,
        cut,
    }
}

/// How a text in a box is written: the height of its capitals, bold or not, and where.
pub(crate) type Style = (f64, bool, Align);

/// Writes a text in a box, centred in its height; whether it had to be cut.
pub(crate) fn write(
    d: &mut Drawing,
    layer: &'static str,
    [a, b]: Rect,
    text: &str,
    (height, bold, align): Style,
) -> bool {
    let f = fit(text, height, bold, [b[0] - a[0], b[1] - a[1]]);
    let n = f.lines.len() as f64;
    let block = height * (1.0 + (n - 1.0) * PITCH);
    let top = (a[1] + b[1] + block) / 2.0 - height;
    let (x, align) = match align {
        Align::Left => (a[0], TextAlign::LowerLeft),
        Align::Center => ((a[0] + b[0]) / 2.0, TextAlign::LowerCentre),
        Align::Right => (b[0], TextAlign::LowerRight),
    };
    for (i, line) in f.lines.into_iter().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        d.push(
            layer,
            Shape::Text(Text {
                text: line,
                at: [x, top - i as f64 * PITCH * height],
                height,
                rotation: 0.0,
                align,
                bold,
                narrow: f.narrow,
            }),
        );
    }
    f.cut
}

// ------------------------------------------------------------------------- frame and block

/// The band of the reference grid, between the frame and the paper's edge, and the length of
/// its fields.
const BAND: f64 = 5.0;
const FIELD: f64 = 50.0;

/// The fields of the reference grid on each half of a side: as many as NBR 16752 (Table 5) and
/// ISO 5457 give. What is left of the side goes to the last one.
fn half_fields(side: f64) -> usize {
    (side / 2.0 / FIELD).round().max(1.0) as usize
}

/// Letters from the top down, without I and O; past Z, AA, AB…
fn row_name(n: usize) -> String {
    const LETTERS: &[u8; 24] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
    let letter = |n: usize| char::from(LETTERS[n % 24]);
    match n / 24 {
        0 => letter(n).to_string(),
        k => format!("{}{}", letter(k - 1), letter(n)),
    }
}

/// The frame, its centring marks and the reference grid: fields of 50 mm counted from the
/// centring marks, letters down and numbers across, with the format in the lower right one.
fn frame(d: &mut Drawing, p: &Paper, layout: SheetLayout) {
    let f = p.frame();
    let nbr = layout == SheetLayout::Nbr16752;
    let wide = nbr && p.width.min(p.height) >= 594.0;
    d.rect(if wide { "FRAME_WIDE" } else { "FRAME" }, f);
    if !p.reference_grid || p.margins.other < BAND || p.margins.left < BAND {
        return;
    }
    let outer = [
        [f[0][0] - BAND, f[0][1] - BAND],
        [f[1][0] + BAND, f[1][1] + BAND],
    ];
    // an A4 has the grid only along its top and its right side
    let a4 = p.format == "A4";
    if a4 {
        for k in 0..2 {
            let corner = |v: f64| {
                if k == 0 {
                    [v, outer[1][1]]
                } else {
                    [outer[1][0], v]
                }
            };
            d.line("REFERENCE", corner(f[0][k]), corner(outer[1][k]));
            let end = |v: f64| if k == 0 { [f[0][0], v] } else { [v, f[0][1]] };
            d.line("REFERENCE", end(f[1][1 - k]), end(outer[1][1 - k]));
        }
    } else {
        d.rect("REFERENCE", outer);
    }
    for k in 0..2 {
        let other = 1 - k;
        let paper = [p.width, p.height];
        let (lo, hi, mid) = (f[0][k], f[1][k], paper[k] / 2.0);
        // along this direction, then across it
        let at = |u: f64, v: f64| if k == 0 { [u, v] } else { [v, u] };
        // each side: the frame's edge, the band's and the paper's
        let sides = [
            (f[0][other], outer[0][other], 0.0),
            (f[1][other], outer[1][other], paper[other]),
        ];
        for (inner, edge, end) in sides {
            // to 5 mm within the frame
            let from = if nbr { edge } else { end };
            d.line("FRAME", at(mid, from), at(mid, 2.0 * inner - edge));
        }
        let half = half_fields(paper[k]) as i32;
        let mut edges = vec![lo];
        let inner = (1 - half..half).map(|i| mid + f64::from(i) * FIELD);
        edges.extend(inner.filter(|v| *v > lo && *v < hi));
        edges.push(hi);
        let fields = edges.len() - 1;
        for (i, w) in edges.windows(2).enumerate() {
            for (n, (inner, edge, _)) in sides.into_iter().enumerate() {
                let shown = !(a4 && n == 0);
                if shown && i > 0 && w[0] != mid {
                    d.line("REFERENCE", at(w[0], inner), at(w[0], edge));
                }
                let c = at((w[0] + w[1]) / 2.0, (inner + edge) / 2.0);
                // the last number below gives way to the format
                let last = k == 0 && n == 0 && i + 1 == fields;
                if last && paper::format(&p.format).is_some() {
                    d.text("REFERENCE", c, 3.5, &format_text(p), true);
                    continue;
                }
                if !shown {
                    continue;
                }
                let name = if k == 0 {
                    (i + 1).to_string()
                } else {
                    row_name(fields - 1 - i)
                };
                d.text("REFERENCE", c, 3.5, &name, true);
            }
        }
    }
    if nbr {
        trimming_marks(d, p);
        folding_marks(d, p, outer);
    }
}

/// Two rectangles of 10 x 5 mm, one over the other, in each corner of the paper (NBR 16752,
/// 4.5).
fn trimming_marks(d: &mut Drawing, p: &Paper) {
    if p.margins.other < 10.0 || p.margins.left < 10.0 {
        return;
    }
    for (x, dx) in [(0.0, 1.0), (p.width, -1.0)] {
        for (y, dy) in [(0.0, 1.0), (p.height, -1.0)] {
            for [w, h] in [[10.0, 5.0], [5.0, 10.0]] {
                let (u, v) = (x + dx * w, y + dy * h);
                d.push("TRIM", Shape::Fill(vec![[x, y], [u, y], [u, v], [x, v]]));
            }
        }
    }
}

/// Where the sheet is folded down to an A4 with the title block in sight, dashed between the
/// paper's edge and the reference grid (NBR 16752, 4.6 and Figure 21).
fn folding_marks(d: &mut Drawing, p: &Paper, outer: Rect) {
    // from the left edge, then from the bottom, and whether the upper left corner turns back
    let (across, up, corner): (&[f64], &[f64], bool) = match p.format.as_str() {
        _ if p.width < p.height => return,
        "A0" => (
            &[210.0, 400.0, 590.0, 780.0, 889.5, 999.0],
            &[297.0, 594.0],
            true,
        ),
        "A1" => (&[210.0, 400.0, 525.5, 651.0], &[297.0], true),
        "A2" => (&[210.0, 402.0], &[297.0], true),
        "A3" => (&[125.0, 230.0], &[], false),
        _ => return,
    };
    let mut dashed = |a: [f64; 2], b: [f64; 2]| {
        let long = (b[0] - a[0]).hypot(b[1] - a[1]);
        let at = |u: f64| [0, 1].map(|k| a[k] + (b[k] - a[k]) * (u / long).min(1.0));
        let mut u = 0.0;
        while u < long {
            d.line("FOLD", at(u), at(u + 1.5));
            u += 2.25;
        }
    };
    let ([x0, y0], [x1, y1]) = (outer[0], outer[1]);
    for &x in across {
        dashed([x, 0.0], [x, y0]);
        dashed([x, p.height], [x, y1]);
    }
    for &y in up {
        dashed([0.0, y], [x0, y]);
        dashed([p.width, y], [x1, y]);
    }
    if corner {
        // from the lowest fold on the left edge to 105 mm along the top
        let (low, along) = (297.0, 105.0);
        let k = (p.height - low) / along;
        dashed([0.0, low], [x0, low + k * x0]);
        dashed([along, p.height], [along - (p.height - y1) / k, y1]);
    }
}

/// The title block of a sheet, read; `None` for a sheet without one.
pub fn block_of(model: &Model, id: &str) -> Result<Option<TitleBlock>, String> {
    if id.is_empty() {
        return Ok(None);
    }
    match model.title_blocks.get(id) {
        Some(f) => TitleBlock::parse(&f.text).map(Some),
        None => Err(format!("the project has no title block '{id}'")),
    }
}

/// Whether a title block fits the frame of a paper, else why not.
pub fn block_fits(b: &TitleBlock, p: &Paper) -> Result<(), String> {
    let [lo, hi] = p.frame();
    let (w, h) = (hi[0] - lo[0], hi[1] - lo[1]);
    let reach = |from: Edge| {
        let ends = b.cells.iter().filter(|c| c.from == from);
        ends.map(|c| c.at[1] + c.size[1]).fold(0.0, f64::max)
    };
    let need = match b.anchor {
        Anchor::BottomRight => b.height.unwrap_or(0.0),
        // what is measured from each end must not meet
        Anchor::Right => reach(Edge::Top) + reach(Edge::Bottom),
    };
    if b.width <= w + 1e-6 && need <= h + 1e-6 {
        return Ok(());
    }
    Err(format!(
        "the title block '{}' is {:.0} × {need:.0} mm and the frame {w:.0} × {h:.0} mm",
        b.id, b.width
    ))
}

/// Rows a revision table draws, its header included; none without revisions.
fn table_rows(t: &title_block::Table, revisions: usize) -> usize {
    let most = (t.size[1] / t.row + 1e-9).floor() as usize;
    if revisions == 0 || most < 2 {
        0
    } else {
        revisions.min(most - 1) + 1
    }
}

/// The parts of the paper a title block takes with so many revisions.
fn block_rects(b: &TitleBlock, p: &Paper, revisions: usize) -> Vec<Rect> {
    let [lo, hi] = p.frame();
    let x = hi[0] - b.width;
    if b.anchor == Anchor::Right {
        return vec![[[x, lo[1]], hi]];
    }
    let mut out = vec![[[x, lo[1]], [hi[0], lo[1] + b.height.unwrap_or(0.0)]]];
    for t in &b.tables {
        let rows = table_rows(t, revisions);
        if rows > 0 {
            let a = [x + t.at[0], lo[1] + t.at[1]];
            out.push([a, [a[0] + t.size[0], a[1] + rows as f64 * t.row]]);
        }
    }
    out
}

pub(crate) struct Composer<'a> {
    pub model: &'a Model,
    sheet: &'a Sheet,
    pub cx: Context<'a>,
    warnings: Vec<Warning>,
    blank: Vec<String>,
}

impl<'a> Composer<'a> {
    fn new(model: &'a Model, sheet: &'a Sheet, cx: &Context<'a>) -> Composer<'a> {
        Composer {
            model,
            sheet,
            cx: *cx,
            warnings: vec![],
            blank: vec![],
        }
    }

    fn tr(&self, key: &str) -> String {
        self.cx.fmt.tr(key, &[])
    }

    /// A text with the values of its variables.
    fn expand(&mut self, text: &str) -> String {
        let mut out = String::new();
        for p in title_block::pieces(text).unwrap_or_default() {
            match p {
                Piece::Text(t) => out += &t,
                Piece::Variable(n) => {
                    let v = value(self.model, self.sheet, &n, &self.cx);
                    // a sheet of tables has no scale, and one not issued no revision
                    let may = ["sheet.scale", "sheet.revision", "sheet.revision_date"];
                    let odd = v.trim().is_empty() && !may.contains(&n.as_str());
                    if odd && !self.blank.contains(&n) {
                        self.blank.push(n);
                    }
                    out += &v;
                }
            }
        }
        out
    }

    pub fn cut(&mut self, cut: bool, text: &str) {
        if cut {
            self.warnings.push(Warning::CutText {
                text: text.chars().take(60).collect(),
            });
        }
    }

    fn title_block(&mut self, d: &mut Drawing, b: &TitleBlock) {
        let [lo, hi] = self.sheet.paper.frame();
        let height = match b.anchor {
            Anchor::BottomRight => b.height.unwrap_or(0.0),
            Anchor::Right => hi[1] - lo[1],
        };
        let o = [hi[0] - b.width, lo[1]];
        let place = |at: [f64; 2], size: [f64; 2], from: Edge| -> Rect {
            let y = match from {
                Edge::Bottom => at[1],
                Edge::Top => height - at[1] - size[1],
            };
            let a = [o[0] + at[0], o[1] + y];
            [a, [a[0] + size[0], a[1] + size[1]]]
        };
        for c in &b.cells {
            let r = place(c.at, c.size, c.from);
            self.cell(d, c, r);
        }
        for t in &b.tables {
            let rows = table_rows(t, self.sheet.revisions.len());
            if rows > 0 {
                let [a, e] = place(t.at, t.size, t.from);
                let top = match t.from {
                    Edge::Bottom => a[1] + rows as f64 * t.row,
                    Edge::Top => e[1],
                };
                self.revisions(d, t, [a[0], top], rows);
            }
        }
        d.rect("FRAME", [o, [hi[0], o[1] + height]]);
    }

    fn cell(&mut self, d: &mut Drawing, c: &Cell, r: Rect) {
        if c.border {
            d.rect("TITLE", r);
        }
        let mut area: Rect = [
            [r[0][0] + PAD, r[0][1] + PAD],
            [r[1][0] - PAD, r[1][1] - PAD],
        ];
        let mut text = c.text.clone();
        if let Some(name) = &c.image {
            match self.model.images.get(name) {
                Some(i) if self.cx.images => {
                    let pixels = [f64::from(i.width), f64::from(i.height)];
                    let room = [area[1][0] - area[0][0], area[1][1] - area[0][1]];
                    let k = (room[0] / pixels[0]).min(room[1] / pixels[1]);
                    let size = pixels.map(|v| v * k);
                    let at = [0, 1].map(|n| area[0][n] + (room[n] - size[n]) / 2.0);
                    let name = name.clone();
                    d.push("IMAGES", Shape::Image { name, at, size });
                    return;
                }
                _ if text.is_empty() => text = "{project.company}".into(),
                _ => {}
            }
        }
        let label = c.label.get(self.cx.fmt.locale.tag()).to_string();
        if !label.is_empty() {
            let y = r[1][1] - 0.8 - LABEL;
            let line = [[area[0][0], y], [area[1][0], y + LABEL]];
            let style = (LABEL, false, Align::Left);
            let cut = write(d, "TITLE_TEXT", line, &label, style);
            self.cut(cut, &label);
            area[1][1] = y - 0.8;
        }
        let text = self.expand(&text);
        if !text.trim().is_empty() {
            let style = (c.height, c.bold, c.align);
            let cut = write(d, "TITLE_TEXT", area, &text, style);
            self.cut(cut, &text);
        }
    }

    /// The latest revisions under their header, the newest at the bottom.
    fn revisions(&mut self, d: &mut Drawing, t: &title_block::Table, at: [f64; 2], rows: usize) {
        let all = &self.sheet.revisions;
        let shown = &all[all.len() - (rows - 1)..];
        let c = t.columns;
        let h = (t.row - 2.0).clamp(1.0, 2.0);
        for i in 0..rows {
            let y = at[1] - (i + 1) as f64 * t.row;
            let cells = match i.checked_sub(1).map(|i| &shown[i]) {
                None => ["code", "reference", "date", "description", "by"]
                    .map(|k| self.tr(&format!("sheet.revision.{k}"))),
                Some(r) => [
                    r.code.clone(),
                    r.reference.clone(),
                    date_text(&r.date, self.cx.fmt),
                    r.description.clone(),
                    r.by.clone(),
                ],
            };
            let mut x = at[0];
            for (text, w) in cells
                .iter()
                .zip([c.code, c.reference, c.date, c.description, c.by])
            {
                if w <= 0.0 {
                    continue;
                }
                d.rect("TITLE", [[x, y], [x + w, y + t.row]]);
                let area = [[x + PAD, y], [x + w - PAD, y + t.row]];
                let cut = write(d, "TITLE_TEXT", area, text, (h, i == 0, Align::Left));
                self.cut(cut, text);
                x += w;
            }
        }
    }

    // --------------------------------------------------------------------------- items

    /// What an item draws, its lower left corner at the origin, and its size.
    fn item(&mut self, i: &SheetItem) -> (Drawing, [f64; 2]) {
        let model = self.model;
        let name = content_name(model, &i.content, self.cx.fmt);
        let caption = match &i.caption {
            Some(c) => self.expand(c),
            None => name.clone(),
        };
        let scale = scale_of(model, &i.content);
        let drawn = match &i.content {
            SheetContent::View { view, crop, .. } => {
                crate::export::view_drawing(model, *view, self.cx.fmt, scale)
                    .map(|v| {
                        if v.loose > 0 {
                            self.warnings.push(Warning::Loose {
                                item: name.clone(),
                                count: v.loose,
                            });
                        }
                        match crop {
                            Some(r) => (v.drawing.clipped(*r), Some(*r)),
                            None => (v.drawing, None),
                        }
                    })
                    .map_err(|_| self.tr("sheet.gone"))
            }
            SheetContent::Detail { element, .. } => match model.elements.get(element) {
                Some(e) => crate::drawings::detail_drawing(model, e, scale)
                    .map(|mut d| {
                        for i in &mut d.items {
                            if let Shape::Text(t) = &mut i.shape {
                                t.text = diameters(&t.text);
                            }
                        }
                        (d, None)
                    })
                    .map_err(|_| self.tr("sheet.no_detail")),
                None => Err(self.tr("sheet.gone")),
            },
            SheetContent::Table { table, rows } => {
                return sheet_tables::draw(self, *table, *rows, &caption);
            }
            SheetContent::Note {
                text,
                width,
                text_height: h,
            } => {
                let text = self.expand(text);
                let lines = wrap(&text, *h, false, *width);
                let height = h * (1.0 + PITCH * (lines.len().max(1) - 1) as f64);
                let mut d = Drawing::default();
                for (n, l) in lines.iter().enumerate().filter(|(_, l)| !l.is_empty()) {
                    let y = height - h - n as f64 * PITCH * h;
                    d.text("NOTES", [0.0, y], *h, l, false);
                }
                return (d, [*width, height]);
            }
            SheetContent::Image { name, width } => match model.images.get(name) {
                Some(i) => {
                    let size = [*width, width * f64::from(i.height) / f64::from(i.width)];
                    let mut d = Drawing::default();
                    let (name, at) = (name.clone(), [0.0; 2]);
                    d.push("IMAGES", Shape::Image { name, at, size });
                    return (d, size);
                }
                None => Err(self.tr("sheet.gone")),
            },
        };
        let k = 1000.0 / f64::from(scale.unwrap_or(1));
        let drawn = drawn.and_then(|(d, crop)| match crop.or_else(|| d.bounds()) {
            Some(b) => Ok((d, b)),
            None => Err(self.tr("sheet.empty")),
        });
        let (mut d, [w, h]) = match drawn {
            Ok((d, [a, b])) => (
                d.placed(k, [-a[0] * k, -a[1] * k]),
                [(b[0] - a[0]) * k, (b[1] - a[1]) * k],
            ),
            // an empty box that says so
            Err(why) => {
                let size = [80.0, 40.0];
                let mut d = Drawing::default();
                d.rect("TABLE", [[0.0; 2], size]);
                let area = [[2.0, 2.0], [78.0, 38.0]];
                write(
                    &mut d,
                    "TABLE_TEXT",
                    area,
                    &why,
                    (2.5, false, Align::Center),
                );
                self.warnings.push(Warning::NotDrawn { item: name, why });
                (d, size)
            }
        };
        if caption.trim().is_empty() {
            return (d, [w, h]);
        }
        d = d.placed(1.0, [0.0, CAPTION]);
        let width = fonts::width(&caption, 3.5, true);
        d.push(
            "CAPTIONS",
            Shape::Text(Text {
                text: caption,
                at: [0.0, 5.5],
                height: 3.5,
                rotation: 0.0,
                align: TextAlign::LowerLeft,
                bold: true,
                narrow: 1.0,
            }),
        );
        d.line("CAPTIONS", [0.0, 4.2], [width, 4.2]);
        if let Some(n) = scale {
            let text = self.cx.fmt.tr("sheet.scale_at", &[("n", &n.to_string())]);
            d.text("CAPTIONS", [0.0, 0.0], 2.5, &text, false);
        }
        (d, [w.max(width), h + CAPTION])
    }
}

/// The name of what an item shows, as its caption says when it has none of its own.
pub fn content_name(model: &Model, c: &SheetContent, f: &Formatter) -> String {
    let named = |key: &str, name: Option<String>| {
        let name = name.unwrap_or_else(|| "?".into());
        f.tr(key, &[("name", &name)])
    };
    match c {
        SheetContent::View { view, .. } => match view {
            ViewRef::Plan(l) => named("sheet.plan", model.levels.get(l).map(|l| l.name.clone())),
            ViewRef::Elevation(g) => named(
                "sheet.elevation",
                model.grids.get(g).map(|g| g.name.clone()),
            ),
        },
        SheetContent::Detail { element, .. } => named(
            "sheet.detail",
            model.elements.get(element).map(|e| e.label()),
        ),
        SheetContent::Table { table, .. } => f.tr(&format!("sheet.table.{}", table.id()), &[]),
        SheetContent::Note { text, .. } => {
            let first = text.lines().next().unwrap_or_default();
            first.chars().take(40).collect()
        }
        SheetContent::Image { name, .. } => name.clone(),
    }
}

/// "2 x d16" as drawings on paper write it, "2 x Ø16"; the DXF of a detail keeps to ASCII.
fn diameters(s: &str) -> String {
    let mut out = String::new();
    let mut before = ' ';
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        let digit = it.peek().is_some_and(char::is_ascii_digit);
        out.push(if c == 'd' && before == ' ' && digit {
            'Ø'
        } else {
            c
        });
        before = c;
    }
    out
}

/// The size an item would take on a sheet (mm).
pub fn item_size(model: &Model, sheet: &Sheet, i: &SheetItem, cx: &Context) -> [f64; 2] {
    item_drawing(model, sheet, i, cx).1
}

/// What an item draws, its lower left corner at the origin, and its size (mm).
pub fn item_drawing(
    model: &Model,
    sheet: &Sheet,
    i: &SheetItem,
    cx: &Context,
) -> (Drawing, [f64; 2]) {
    Composer::new(model, sheet, cx).item(i)
}

/// Where a view is on its sheet (mm) and the part of the view it shows there (m); `None` for
/// other contents and for a view that draws nothing.
pub fn window(model: &Model, sheet: &Sheet, i: &SheetItem, cx: &Context) -> Option<(Rect, Rect)> {
    let SheetContent::View { view, crop, .. } = &i.content else {
        return None;
    };
    let scale = scale_of(model, &i.content)?;
    let drawn = crate::export::view_drawing(model, *view, cx.fmt, Some(scale)).ok()?;
    let seen = crop.or_else(|| drawn.drawing.bounds())?;
    let captioned = match &i.caption {
        Some(c) => !Composer::new(model, sheet, cx).expand(c).trim().is_empty(),
        None => true,
    };
    let at = [i.at[0], i.at[1] + if captioned { CAPTION } else { 0.0 }];
    let k = 1000.0 / f64::from(scale);
    let end = [0, 1].map(|n| at[n] + (seen[1][n] - seen[0][n]) * k);
    Some(([at, end], seen))
}

fn overlap(a: &Rect, b: &Rect) -> bool {
    (0..2).all(|k| a[1][k].min(b[1][k]) - a[0][k].max(b[0][k]) > 0.5)
}

/// The sheet, with everything on it.
pub fn compose(model: &Model, sheet: &Sheet, cx: &Context) -> Composed {
    let mut c = Composer::new(model, sheet, cx);
    let mut d = Drawing::new(&[
        ("FRAME", 7),
        ("FRAME_WIDE", 7),
        ("REFERENCE", 8),
        ("TRIM", 7),
        ("FOLD", 8),
        ("TITLE", 7),
        ("TITLE_TEXT", 7),
        ("CAPTIONS", 7),
        ("TABLE", 7),
        ("TABLE_TEXT", 7),
        ("SHAPES", 1),
        ("NOTES", 7),
        ("IMAGES", 7),
    ]);
    let mut boxes: Vec<(Id, Rect)> = vec![];
    let mut parts = vec![];
    let mut names: Vec<String> = vec![];
    let limits = sheet.paper.frame();
    let mut items = Drawing::default();
    for i in &sheet.items {
        let (drawn, size) = c.item(i);
        let from = items.items.len();
        items.append(drawn.placed(1.0, i.at));
        parts.push(from..items.items.len());
        boxes.push((i.id, [i.at, [i.at[0] + size[0], i.at[1] + size[1]]]));
        names.push(content_name(model, &i.content, cx.fmt));
    }
    d.append(items);
    frame(&mut d, &sheet.paper, paper::layout(model));
    let mut taken = vec![];
    let block = block_of(model, &sheet.title_block).and_then(|b| {
        if let Some(b) = &b {
            block_fits(b, &sheet.paper)?;
        }
        Ok(b)
    });
    match block {
        Ok(Some(b)) => {
            c.title_block(&mut d, &b);
            taken = block_rects(&b, &sheet.paper, sheet.revisions.len());
        }
        Ok(None) => {}
        Err(why) => c.warnings.push(Warning::TitleBlock { why }),
    }
    for (n, (_, r)) in boxes.iter().enumerate() {
        let item = || names[n].clone();
        if (0..2).any(|k| r[0][k] < limits[0][k] - 0.5 || r[1][k] > limits[1][k] + 0.5) {
            c.warnings.push(Warning::OutsideFrame { item: item() });
        }
        if taken.iter().any(|t| overlap(t, r)) {
            c.warnings.push(Warning::OverTitleBlock { item: item() });
        }
        for (m, (_, o)) in boxes[..n].iter().enumerate() {
            if overlap(o, r) {
                let a = names[m].clone();
                c.warnings.push(Warning::Overlap { a, b: item() });
            }
        }
    }
    let on_it: BTreeSet<SheetTable> = sheet
        .items
        .iter()
        .filter_map(|i| match &i.content {
            SheetContent::Table { table, .. } => Some(*table),
            _ => None,
        })
        .collect();
    for table in on_it {
        let rows = missing_rows(model, table, cx.fmt);
        if rows > 0 {
            c.warnings.push(Warning::MissingRows { table, rows });
        }
    }
    if !c.blank.is_empty() {
        let variables = std::mem::take(&mut c.blank);
        c.warnings.push(Warning::Blank { variables });
    }
    Composed {
        width: sheet.paper.width,
        height: sheet.paper.height,
        drawing: d,
        boxes,
        parts,
        warnings: c.warnings,
    }
}

/// Rows of a table that no sheet shows.
fn missing_rows(model: &Model, t: SheetTable, f: &Formatter) -> usize {
    let n = sheet_tables::data(model, t, f).rows.len();
    let mut shown = vec![false; n];
    for i in model.sheets.values().flat_map(|s| &s.items) {
        if let SheetContent::Table { table, rows } = &i.content
            && *table == t
        {
            let [a, b] = rows.map_or([0, n], |r| r.map(|v| (v as usize).min(n)));
            shown[a..b.max(a)].fill(true);
        }
    }
    shown.iter().filter(|s| !**s).count()
}

// -------------------------------------------------------------------------------- generate

/// Space between drawings, and between them and the frame (mm).
const GAP: f64 = 10.0;

/// What `generate_sheets` makes sheets of.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub views: Vec<ViewRef>,
    pub details: Vec<Id>,
    pub tables: Vec<SheetTable>,
    /// Denominators to choose from; the default lists when empty.
    pub scales: Vec<u32>,
    pub detail_scales: Vec<u32>,
}

/// Where drawings may go on a sheet.
struct Space {
    frame: Rect,
    /// The corner the title block takes, with its revisions at their most: its left edge and
    /// its top.
    corner: Option<[f64; 2]>,
}

impl Space {
    fn of(p: &Paper, block: Option<&TitleBlock>) -> Space {
        let [a, b] = p.frame();
        let mut frame = [[a[0] + GAP, a[1] + GAP], [b[0] - GAP, b[1] - GAP]];
        let mut corner = None;
        if let Some(t) = block {
            let r = block_rects(t, p, usize::MAX);
            let x = r.iter().map(|r| r[0][0]).fold(f64::MAX, f64::min) - GAP;
            let y = r.iter().map(|r| r[1][1]).fold(f64::MIN, f64::max) + GAP;
            match t.anchor {
                Anchor::Right => frame[1][0] = x,
                Anchor::BottomRight => corner = Some([x, y]),
            }
        }
        Space { frame, corner }
    }

    /// The largest rectangle clear of the title block that takes a size.
    fn fits(&self, size: [f64; 2]) -> Option<Rect> {
        let [a, b] = self.frame;
        let areas = match self.corner {
            None => vec![self.frame],
            Some([x, y]) => vec![[[a[0], y], b], [a, [x, b[1]]]],
        };
        areas
            .into_iter()
            .find(|[a, b]| (0..2).all(|k| size[k] <= b[k] - a[k] + 1e-6))
    }

    /// How far right something may reach whose lower edge is at `bottom`.
    fn right(&self, bottom: f64) -> f64 {
        match self.corner {
            Some([x, y]) if bottom < y - 1e-6 => x,
            _ => self.frame[1][0],
        }
    }
}

/// One sheet to make: its title and what goes on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    pub title: String,
    pub items: Vec<SheetItem>,
}

fn item(content: SheetContent) -> SheetItem {
    SheetItem {
        id: Id::new(),
        at: [0.0; 2],
        content,
        caption: None,
    }
}

/// The sheets of a plan on `like`'s paper and title block: one per view, then the details and
/// the tables laid in rows. Each drawing takes the largest scale that fits; one that fits at
/// none is refused, naming the format it needs.
pub fn generate(
    model: &Model,
    like: &Sheet,
    plan: &Plan,
    cx: &Context,
) -> Result<Vec<Made>, String> {
    let block = block_of(model, &like.title_block)?;
    let space = Space::of(&like.paper, block.as_ref());
    let sorted = |v: &[u32], default: &[u32]| {
        let mut v = if v.is_empty() { default } else { v }.to_vec();
        v.sort_unstable();
        v.dedup();
        v
    };
    // the largest scale whose drawing fits, its size and where
    let choose = |scales: &[u32], content: &dyn Fn(u32) -> SheetContent| {
        let mut last = ([0.0; 2], 1);
        for &n in scales {
            let i = item(content(n));
            let size = item_size(model, like, &i, cx);
            if let Some(area) = space.fits(size) {
                return Ok((i, size, area));
            }
            last = (size, n);
        }
        let name = content_name(model, &content(1), cx.fmt);
        Err(does_not_fit(model, like, block.as_ref(), &name, last))
    };
    let mut out = vec![];
    let scales = sorted(&plan.scales, &[20, 25, 50, 75, 100, 200]);
    for &view in &plan.views {
        let (mut i, size, [a, b]) = choose(&scales, &|n| SheetContent::View {
            view,
            scale: Some(n),
            crop: None,
        })?;
        i.at = [0, 1].map(|k| (a[k] + b[k] - size[k]) / 2.0);
        out.push(Made {
            title: content_name(model, &i.content, cx.fmt),
            items: vec![i],
        });
    }
    let mut shelf = Shelf::new(&space);
    for &element in &plan.details {
        let Some(e) = model.elements.get(&element) else {
            continue;
        };
        crate::drawings::detail_drawing(model, e, Some(50))?;
        // connections and plates are small
        let small = e.axis().is_none() && e.material.family == core_bim::MaterialFamily::Steel;
        let default: &[u32] = if small { &[5, 10, 20] } else { &[20, 25, 50] };
        let scales = sorted(&plan.detail_scales, default);
        let (i, size, _) = choose(&scales, &|scale| SheetContent::Detail { element, scale })?;
        shelf.place(i, size);
    }
    shelf.end(&cx.fmt.tr("sheet.details", &[]));
    for &t in &plan.tables {
        let data = sheet_tables::data(model, t, cx.fmt);
        let total = data.rows.len();
        let part = |a: usize, b: usize| SheetContent::Table {
            table: t,
            rows: (b - a < total).then_some([a as u32, b as u32]),
        };
        let title = content_name(model, &part(0, total), cx.fmt);
        let width = item_size(model, like, &item(part(0, total)), cx)[0];
        let (row, head) = (data.row_height(), TITLE_ROW + HEAD);
        let least = [width, head + row];
        if space.fits(least).is_none() {
            let why = does_not_fit(model, like, block.as_ref(), &title, (least, 1));
            return Err(why);
        }
        let mut from = 0;
        while from < total {
            let left = total - from;
            let n = shelf.room(width, head, row).min(left);
            if n < left.min(3) && !shelf.items.is_empty() {
                shelf.turn();
                continue;
            }
            let n = n.max(1);
            shelf.place(item(part(from, from + n)), [width, head + row * n as f64]);
            from += n;
        }
        shelf.end(&title);
    }
    out.extend(shelf.made);
    Ok(out)
}

/// Why a drawing is refused, with the format it needs.
fn does_not_fit(
    model: &Model,
    like: &Sheet,
    block: Option<&TitleBlock>,
    name: &str,
    (size, scale): ([f64; 2], u32),
) -> String {
    let series = paper::format(&like.paper.format).map_or("iso-a", |f| f.series.as_str());
    let mut formats: Vec<_> = paper::formats()
        .iter()
        .filter(|f| f.series == series)
        .collect();
    formats.sort_by(|a, b| (a.size[0] * a.size[1]).total_cmp(&(b.size[0] * b.size[1])));
    let portrait = Some(like.paper.width < like.paper.height);
    let needed = formats.into_iter().find(|f| {
        let p = f.paper(model, portrait);
        block.is_none_or(|b| block_fits(b, &p).is_ok()) && Space::of(&p, block).fits(size).is_some()
    });
    let needs = match needed {
        Some(f) => format!("it needs {}", f.title),
        None => "it needs a custom format, or a smaller scale".into(),
    };
    format!(
        "'{name}' takes {:.0} × {:.0} mm at 1:{scale} and does not fit {}: {needs}",
        size[0],
        size[1],
        format_text(&like.paper)
    )
}

/// Drawings laid in rows from the top, around the title block, on as many sheets as it takes.
struct Shelf<'a> {
    space: &'a Space,
    items: Vec<SheetItem>,
    made: Vec<Made>,
    /// The next place: its left edge and its top.
    at: [f64; 2],
    /// Height of the row so far.
    row: f64,
    /// Sheets made before this group.
    from: usize,
}

impl<'a> Shelf<'a> {
    fn new(space: &'a Space) -> Shelf<'a> {
        Shelf {
            space,
            items: vec![],
            made: vec![],
            at: [space.frame[0][0], space.frame[1][1]],
            row: 0.0,
            from: 0,
        }
    }

    /// Starts the next sheet.
    fn turn(&mut self) {
        if !self.items.is_empty() {
            self.made.push(Made {
                title: String::new(),
                items: std::mem::take(&mut self.items),
            });
        }
        self.at = [self.space.frame[0][0], self.space.frame[1][1]];
        self.row = 0.0;
    }

    /// Puts an item at the next place it fits. It fits somewhere on an empty sheet.
    fn place(&mut self, mut i: SheetItem, size: [f64; 2]) {
        loop {
            let bottom = self.at[1] - size[1];
            let low = bottom < self.space.frame[0][1] - 1e-6;
            let fits = !low && self.at[0] + size[0] <= self.space.right(bottom) + 1e-6;
            if fits || self.items.is_empty() {
                i.at = [self.at[0], bottom];
                self.at[0] += size[0] + GAP;
                self.row = self.row.max(size[1]);
                self.items.push(i);
                return;
            }
            if self.row > 0.0 && !low {
                // the next row
                self.at = [self.space.frame[0][0], self.at[1] - self.row - GAP];
                self.row = 0.0;
            } else {
                self.turn();
            }
        }
    }

    /// How many rows of a table fit at the next place.
    fn room(&self, width: f64, head: f64, row: f64) -> usize {
        let right = self.at[0] + width;
        if right > self.space.frame[1][0] + 1e-6 {
            return 0;
        }
        let lowest = match self.space.corner {
            Some([x, y]) if right > x + 1e-6 => y,
            _ => self.space.frame[0][1],
        };
        ((self.at[1] - lowest - head) / row + 1e-9).floor().max(0.0) as usize
    }

    /// Ends a group: its sheets get `title`, numbered when they are several.
    fn end(&mut self, title: &str) {
        self.turn();
        let n = self.made.len() - self.from;
        for (i, m) in self.made[self.from..].iter_mut().enumerate() {
            m.title = match n {
                1 => title.into(),
                _ => format!("{title} ({}/{n})", i + 1),
            };
        }
        self.from = self.made.len();
    }
}

/// The views, elements and tables that some sheet already shows.
pub fn shown(model: &Model) -> (BTreeSet<Id>, BTreeSet<SheetTable>) {
    let mut ids = BTreeSet::new();
    let mut tables = BTreeSet::new();
    for i in model.sheets.values().flat_map(|s| &s.items) {
        match &i.content {
            SheetContent::View { view, .. } => {
                ids.insert(view.id());
            }
            SheetContent::Detail { element, .. } => {
                ids.insert(*element);
            }
            SheetContent::Table { table, .. } => {
                tables.insert(*table);
            }
            _ => {}
        }
    }
    (ids, tables)
}

/// A numbering pattern with `{seq}` or `{seq:3}` (at least that many digits), for `n`.
pub fn number(pattern: &str, n: u32) -> Result<String, String> {
    let bad = || format!("the pattern '{pattern}' needs one {{seq}} or {{seq:3}}, no other brace");
    let (before, rest) = pattern.split_once('{').ok_or_else(bad)?;
    let (field, after) = rest.split_once('}').ok_or_else(bad)?;
    if [before, field, after]
        .iter()
        .any(|s| s.contains(['{', '}']))
    {
        return Err(bad());
    }
    let digits: usize = match field.split_once(':') {
        None if field == "seq" => 1,
        Some(("seq", d)) => {
            let d = d.parse().ok();
            d.filter(|d| (1..=9).contains(d)).ok_or_else(bad)?
        }
        _ => return Err(bad()),
    };
    Ok(format!("{before}{n:0digits$}{after}"))
}

// ------------------------------------------------------------------------------------ list

/// A sheet as listings give it: what it is, what is on it and what is wrong with it.
#[derive(Debug, Clone, Serialize)]
pub struct SheetInfo {
    pub id: Id,
    pub number: String,
    pub title: String,
    pub format: String,
    /// mm.
    pub size: [f64; 2],
    pub title_block: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, String>,
    pub items: Vec<ItemInfo>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemInfo {
    pub id: Id,
    pub shows: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<u32>,
    /// Lower left corner and size (mm).
    pub at: [f64; 2],
    pub size: [f64; 2],
}

/// The sheets in the order of the set, for agents and the command line.
pub fn list(model: &Model, cx: &Context) -> Vec<SheetInfo> {
    let info = |s: &Sheet| {
        let c = compose(model, s, cx);
        let item = |(i, (_, [a, b])): (&SheetItem, &(Id, Rect))| ItemInfo {
            id: i.id,
            shows: content_name(model, &i.content, cx.fmt),
            scale: scale_of(model, &i.content),
            at: i.at,
            size: [b[0] - a[0], b[1] - a[1]],
        };
        SheetInfo {
            id: s.id,
            number: s.number.clone(),
            title: s.title.clone(),
            format: format_text(&s.paper),
            size: [s.paper.width, s.paper.height],
            title_block: s.title_block.clone(),
            revision: s.revisions.last().map(|r| r.code.clone()),
            date: s.date.clone(),
            values: s.values.clone(),
            items: s.items.iter().zip(&c.boxes).map(item).collect(),
            warnings: c.warnings.iter().map(|w| w.text(cx.fmt)).collect(),
        }
    };
    model.sheet_set().into_iter().map(info).collect()
}

// ------------------------------------------------------------------------------------ write

/// The sheets as one PDF, a page each. Everything is black unless `color`.
pub fn pdf(
    model: &Model,
    sheets: &[&Sheet],
    cx: &Context,
    color: bool,
) -> Result<(Vec<u8>, Vec<String>), String> {
    let cx = Context {
        images: true,
        ..*cx
    };
    let composed: Vec<Composed> = sheets.iter().map(|s| compose(model, s, &cx)).collect();
    let pages: Vec<crate::pdf::Page> = sheets
        .iter()
        .zip(&composed)
        .map(|(s, c)| crate::pdf::Page {
            title: format!("{} {}", s.number, s.title).trim().to_string(),
            width: c.width,
            height: c.height,
            drawing: &c.drawing,
        })
        .collect();
    let bytes = crate::pdf::write(&model.info.name, &pages, &model.images, color)?;
    let all = sheets.iter().zip(&composed);
    let warnings = all.flat_map(|(s, c)| c.texts(s, cx.fmt)).collect();
    Ok((bytes, warnings))
}

/// One sheet as a DXF, in millimetres of paper at 1:1.
pub fn dxf(model: &Model, sheet: &Sheet, cx: &Context) -> (String, Vec<String>) {
    let cx = Context {
        images: false,
        ..*cx
    };
    let c = compose(model, sheet, &cx);
    let text = c.drawing.dxf(crate::drawing::Units::Millimetres);
    (text, c.texts(sheet, cx.fmt))
}

/// A sheet's number as the name of a file: what file names cannot have becomes `-`.
pub fn file_name(number: &str) -> String {
    let clean: String = number
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let clean = clean.trim().trim_matches('.').to_string();
    if clean.is_empty() {
        "sheet".into()
    } else {
        clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_api::{Command, ExecContext, Session};
    use serde_json::{Value, json};

    fn run(s: &mut Session, v: Value) {
        let cmds: Vec<Command> = serde_json::from_value(v).unwrap();
        s.execute(&cmds, &ExecContext::local_human(core_bim::Origin::Cli, "t"))
            .unwrap();
    }

    /// The mixed frame with a sheet "1" that shows its plan at 1:50.
    fn project() -> Session {
        let mut s = Session::new("Obra São João", "pt-BR");
        let frame = include_str!("../../../examples/mixed-frame.json");
        run(&mut s, serde_json::from_str(frame).unwrap());
        run(
            &mut s,
            json!([
                {"op": "create_level", "name": "Térreo", "elevation": 0.0},
                {"op": "create_level", "name": "Topo", "elevation": 3.0},
                {"op": "create_sheet", "number": "1", "title": "Fôrmas", "format": "A1"},
                {"op": "place_on_sheet", "sheet": "1", "content": {"view": {"plan": "Topo"}, "scale": 50}, "at": [100, 300]},
            ]),
        );
        s
    }

    fn cx(f: &Formatter) -> Context<'_> {
        Context {
            fmt: f,
            today: "2026-12-17",
            images: true,
        }
    }

    fn texts(c: &Composed) -> Vec<&str> {
        let mut out = vec![];
        for i in &c.drawing.items {
            if let Shape::Text(t) = &i.shape {
                out.push(t.text.as_str());
            }
        }
        out
    }

    fn one(s: &Session, number: &str) -> Sheet {
        let m = s.model();
        m.sheets[&m.resolve_sheet(number).unwrap()].clone()
    }

    #[test]
    fn dates_and_numbers() {
        for (d, ok) in [
            ("2026-12-17", true),
            ("2024-02-29", true),
            ("2026-02-29", false),
            ("1900-02-29", false),
            ("2026-13-01", false),
            ("2026-1-01", false),
            ("2026-12-é", false),
            ("+026-12-01", false),
        ] {
            assert_eq!(valid_date(d), ok, "{d}");
        }
        assert_eq!(number("EST-{seq:3}", 7).unwrap(), "EST-007");
        assert_eq!(number("{seq}/A", 12).unwrap(), "12/A");
        assert!(number("{seq:0}", 1).is_err() && number("x", 1).is_err());
        assert_eq!(file_name("A/1: x"), "A-1- x");
        assert_eq!(file_name("..").as_str(), "sheet");
        assert_eq!(code_name("nbr8800:2008"), "NBR 8800:2008");
        assert_eq!(
            diameters("N1 2 x d16 and d8 bend2"),
            "N1 2 x Ø16 and Ø8 bend2"
        );
    }

    #[test]
    fn every_variable_has_its_value() {
        let mut s = project();
        run(
            &mut s,
            json!([{"op": "add_sheet_revision", "sheets": ["1"], "code": "B", "date": "2026-12-01"}]),
        );
        let mut m = s.model().clone();
        let mut b = core_bim::BuildingSettings::default();
        // never expanded again
        b.identification.client = "{sheet.number} & Cia".into();
        m.building = Some(b);
        let sheet = one(&s, "1");
        let f = formatter(&m, i18n::UnitSystem::SiKn);
        let v = |n: &str| value(&m, &sheet, n, &cx(&f));
        for (name, want) in [
            ("project.name", "Obra São João"),
            ("project.client", "{sheet.number} & Cia"),
            ("sheet.number", "1"),
            ("sheet.date", "01/12/2026"),
            ("sheet.revision", "B"),
            ("sheet.revision_date", "01/12/2026"),
            ("sheet.index", "1"),
            ("sheet.count", "1"),
            ("sheet.scale", "1:50"),
            ("sheet.format", "A1"),
            ("codes.steel", "NBR 8800:2008"),
            ("print.date", "17/12/2026"),
        ] {
            assert_eq!(v(name), want, "{name}");
        }
        let c = compose(&m, &sheet, &cx(&f));
        assert!(texts(&c).contains(&"{sheet.number} & Cia"));
        // the known ones are all answered: none falls to the last arm by a slip of the name
        for n in title_block::VARIABLES {
            let empty = v(n).is_empty();
            assert!(
                !empty || n.starts_with("project.") || n.ends_with("_by"),
                "{n}"
            );
        }
    }

    #[test]
    fn texts_are_narrowed_then_wrapped_then_cut() {
        let w = fonts::width("Prefeitura Municipal", 2.5, false);
        let f = |width: f64, height: f64| fit("Prefeitura Municipal", 2.5, false, [width, height]);
        assert_eq!(f(w, 3.0).narrow, 1.0);
        let n = f(w * 0.8, 3.0);
        assert!((n.narrow - 0.8).abs() < 1e-9 && n.lines.len() == 1 && !n.cut);
        let n = f(w * 0.5, 8.0);
        assert_eq!((n.lines.len(), n.cut), (2, false));
        let n = f(w * 0.5, 3.0);
        assert!(n.cut && n.lines.len() == 1 && n.lines[0].ends_with('…'));
        assert!(fonts::width(&n.lines[0], 2.5, false) * n.narrow <= w * 0.5 + 1e-9);
    }

    /// The built-in title blocks on every format they fit, with long values: what they draw
    /// stays inside the frame.
    #[test]
    fn title_blocks_on_every_format() {
        let s = project();
        let long = "Companhia de Desenvolvimento Habitacional e Urbano ".repeat(6);
        let mut m = s.model().clone();
        let mut b = core_bim::BuildingSettings::default();
        let i = &mut b.identification;
        for f in [
            &mut i.client,
            &mut i.address,
            &mut i.engineer,
            &mut i.company,
            &mut i.license,
        ] {
            *f = long.clone();
        }
        m.building = Some(b);
        for (block, text) in paper::title_blocks(&m) {
            let file = core_bim::TitleBlockFile {
                id: block.id.clone(),
                text,
            };
            m.title_blocks.insert(block.id, file);
        }
        let f = formatter(&m, i18n::UnitSystem::SiKn);
        let mut fitted = 0;
        for id in ["iso-180", "arch-strip"] {
            let block = block_of(&m, id).unwrap().unwrap();
            for format in paper::formats() {
                for portrait in [true, false] {
                    let mut x = one(&s, "1");
                    x.paper = format.paper(&m, Some(portrait));
                    x.title_block = id.into();
                    x.title = long.trim().into();
                    x.items.clear();
                    let revision = core_bim::SheetRevision {
                        code: "A".into(),
                        reference: "E8".into(),
                        date: "2026-12-17".into(),
                        description: long.clone(),
                        by: "FR".into(),
                    };
                    x.revisions = vec![revision; 40];
                    if block_fits(&block, &x.paper).is_err() {
                        continue;
                    }
                    fitted += 1;
                    let c = compose(&m, &x, &cx(&f));
                    assert!(
                        c.warnings
                            .iter()
                            .any(|w| matches!(w, Warning::CutText { .. }))
                    );
                    let [lo, hi] = x.paper.frame();
                    for item in &c.drawing.items {
                        let Shape::Text(t) = &item.shape else {
                            continue;
                        };
                        if item.layer != "TITLE_TEXT" {
                            continue;
                        }
                        let w = fonts::width(&t.text, t.height, t.bold) * t.narrow;
                        let left = match t.align {
                            TextAlign::LowerCentre => t.at[0] - w / 2.0,
                            TextAlign::LowerRight => t.at[0] - w,
                            _ => t.at[0],
                        };
                        let inside = left >= lo[0]
                            && left + w <= hi[0] + 1e-6
                            && t.at[1] >= lo[1]
                            && t.at[1] + t.height <= hi[1];
                        assert!(inside, "{id} on {} {portrait}: {}", format.id, t.text);
                    }
                }
            }
        }
        assert!(fitted >= 24, "{fitted}");
    }

    /// NBR 16752:2020: Table 4 (frame line), Table 5 (fields of the grid), 4.5 and Figure 21.
    #[test]
    fn a_brazilian_sheet_follows_nbr_16752() {
        let mut m = Model::new("t", "pt-BR");
        m.info.workspace = "brazil".into();
        assert!(paper::margins_verified(&m));
        for (id, line, [long, short], folds) in [
            ("A0", 1.0, [24, 16], 18),
            ("A1", 1.0, [16, 12], 12),
            ("A2", 0.7, [12, 8], 8),
            ("A3", 0.7, [8, 6], 4),
            ("A4", 0.7, [6, 4], 0),
        ] {
            let p = paper::format(id).unwrap().paper(&m, None);
            let [a, b] = p.frame();
            assert_eq!(
                [a[0], a[1], p.width - b[0], p.height - b[1]],
                [20.0, 10.0, 10.0, 10.0]
            );
            let mut d = Drawing::default();
            frame(&mut d, &p, paper::layout(&m));
            assert_eq!(crate::drawing::line_width(d.items[0].layer), line, "{id}");
            let on = |l: &str| d.items.iter().filter(|i| i.layer == l).count();
            assert_eq!(on("TRIM"), 8);
            // each fold is dashed at both edges; the corner twice
            let starts = d.items.iter().filter(|i| match i.shape {
                Shape::Line([x, y], _) if i.layer == "FOLD" => {
                    x == 0.0 || y == 0.0 || x == p.width || y == p.height
                }
                _ => false,
            });
            assert_eq!(starts.count(), folds, "{id}");
            let names: Vec<(&str, [f64; 2])> = d
                .items
                .iter()
                .filter_map(|i| match &i.shape {
                    Shape::Text(t) => Some((t.text.as_str(), t.at)),
                    _ => None,
                })
                .collect();
            let across = names.iter().filter(|n| n.1[1] > b[1]).count();
            let down = names.iter().filter(|n| n.1[0] > b[0]).count();
            let want = if id == "A4" {
                [short, long]
            } else {
                [long, short]
            };
            assert_eq!([across, down], want, "{id}");
            let below: Vec<&str> = names
                .iter()
                .filter(|n| n.1[1] < 10.0)
                .map(|n| n.0)
                .collect();
            assert_eq!(below.last(), Some(&id));
            assert_eq!(below.len(), if id == "A4" { 1 } else { long });
            let left = names.iter().filter(|n| n.1[0] < 20.0).count();
            assert_eq!(left, if id == "A4" { 0 } else { short });
        }
        assert_eq!(
            [0, 7, 8, 13, 23, 24, 25].map(row_name),
            ["A", "H", "J", "P", "Z", "AA", "AB"]
        );
    }

    #[test]
    fn warnings_of_a_sheet() {
        let mut s = project();
        run(
            &mut s,
            json!([
                {"op": "place_on_sheet", "sheet": "1", "content": {"note": "Nota"}, "at": [700, 20]},
                {"op": "place_on_sheet", "sheet": "1", "content": {"note": "Outra"}, "at": [0, 0]},
                {"op": "place_on_sheet", "sheet": "1", "content": {"table": "material_list", "rows": [0, 1]}, "at": [110, 310]},
            ]),
        );
        let mut m = s.model().clone();
        // as a merge could leave it
        let mut x = one(&s, "1");
        x.items.push(SheetItem {
            id: Id::new(),
            at: [400.0, 400.0],
            content: SheetContent::Detail {
                element: Id::new(),
                scale: 20,
            },
            caption: None,
        });
        m.sheets.insert(x.id, x.clone());
        let f = formatter(&m, i18n::UnitSystem::SiKn);
        let c = compose(&m, &x, &cx(&f));
        let has = |p: &dyn Fn(&Warning) -> bool| c.warnings.iter().any(p);
        assert!(has(
            &|w| matches!(w, Warning::OverTitleBlock { item } if item == "Nota")
        ));
        assert!(has(
            &|w| matches!(w, Warning::OutsideFrame { item } if item == "Outra")
        ));
        assert!(has(
            &|w| matches!(w, Warning::Overlap { b, .. } if b == "Lista de materiais")
        ));
        assert!(has(
            &|w| matches!(w, Warning::MissingRows { rows, .. } if *rows > 0)
        ));
        assert!(has(&|w| matches!(w, Warning::NotDrawn { .. })));
        assert!(has(&|w| matches!(w, Warning::Blank { .. })));
        for w in &c.warnings {
            let t = w.text(&f);
            assert!(!t.starts_with("sheet.") && !t.contains("{ $"), "{t}");
        }
    }

    /// Read by another library than the one that wrote it.
    #[test]
    fn the_pdf_is_to_scale() {
        use lopdf::{Document, Object};
        let mut s = project();
        run(
            &mut s,
            json!([{"op": "create_sheet", "number": "2", "title": "Índice", "format": "ARCH-D",
            "title_block": "arch-strip"}]),
        );
        let m = s.model();
        let f = formatter(m, i18n::UnitSystem::SiKn);
        let set = m.sheet_set();
        let (bytes, _) = pdf(m, &set, &cx(&f), false).unwrap();
        assert_eq!(
            bytes,
            pdf(m, &set, &cx(&f), false).unwrap().0,
            "equal files"
        );

        let d = Document::load_mem(&bytes).unwrap();
        let pages = d.get_pages();
        assert_eq!(pages.len(), 2);
        for (id, size) in pages.values().zip([[841.0, 594.0], [914.4, 609.6]]) {
            let page = d.get_dictionary(*id).unwrap();
            let media = page.get(b"MediaBox").unwrap().as_array().unwrap();
            for k in 0..2 {
                let mm = f64::from(media[k + 2].as_float().unwrap()) * 25.4 / 72.0;
                assert!((mm - size[k]).abs() < 0.01, "{mm} {size:?}");
            }
        }
        let catalog = d.catalog().unwrap();
        let prefer = catalog
            .get(b"ViewerPreferences")
            .unwrap()
            .as_dict()
            .unwrap();
        assert_eq!(
            prefer.get(b"PrintScaling").unwrap().as_name().unwrap(),
            b"None"
        );
        let text = d.extract_text(&[1]).unwrap();
        assert!(
            text.contains("São João") && text.contains("Fôrmas"),
            "{text}"
        );

        // B1, 5 m at 1:50, is 100 mm long on the page
        let content = d.get_and_decode_page_content(pages[&1]).unwrap();
        let num = |o: &Object| f64::from(o.as_float().unwrap());
        let cm = content
            .operations
            .iter()
            .find(|o| o.operator == "cm")
            .unwrap();
        assert!((num(&cm.operands[0]) - 72.0 / 25.4).abs() < 1e-3);
        let mut at = [0.0; 2];
        let mut found = false;
        for o in &content.operations {
            if o.operator == "m" || o.operator == "l" {
                let p = [num(&o.operands[0]), num(&o.operands[1])];
                let long = (p[0] - at[0]).hypot(p[1] - at[1]);
                found |= o.operator == "l" && (long - 100.0).abs() < 0.01;
                at = p;
            }
        }
        assert!(found, "no line of 100 mm");
    }

    /// The same span in the DXF, in millimetres of paper, and the company for a logo.
    #[test]
    fn the_dxf_is_in_millimetres() {
        let s = project();
        let mut m = s.model().clone();
        let mut b = core_bim::BuildingSettings::default();
        b.identification.company = "Escritorio".into();
        m.building = Some(b);
        let f = formatter(&m, i18n::UnitSystem::SiKn);
        let (text, _) = dxf(&m, &one(&s, "1"), &cx(&f));
        assert!(text.contains("Escritorio"));
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        let x: Vec<f64> = lines
            .chunks(2)
            .filter(|p| p.len() == 2 && (p[0] == "10" || p[0] == "11"))
            .filter_map(|p| p[1].parse().ok())
            .collect();
        assert!(
            x.iter().any(|v| (v - 841.0).abs() < 1e-6),
            "to the paper's edge"
        );
        assert!(
            x.windows(2)
                .any(|w| ((w[1] - w[0]).abs() - 100.0).abs() < 1e-6)
        );
    }

    /// A table longer than a sheet continues on others, with every row once.
    #[test]
    fn long_tables_continue() {
        let mut s = project();
        let many: Vec<Value> = (0..60)
            .map(|i| json!({"op": "create_sheet", "number": format!("X{i}"), "format": "A3"}))
            .collect();
        run(&mut s, Value::Array(many));
        let m = s.model();
        let f = formatter(m, i18n::UnitSystem::SiKn);
        let mut like = one(&s, "X0");
        like.paper = paper::format("A4").unwrap().paper(m, None);
        let plan = Plan {
            tables: vec![SheetTable::SheetIndex],
            ..Default::default()
        };
        let made = generate(m, &like, &plan, &cx(&f)).unwrap();
        assert!(made.len() > 1);
        assert!(made[0].title.ends_with(&format!("(1/{})", made.len())));
        let mut next = 0;
        for i in made.iter().flat_map(|s| &s.items) {
            let SheetContent::Table {
                rows: Some([a, b]), ..
            } = i.content
            else {
                panic!("{i:?}");
            };
            assert_eq!(a, next);
            next = b;
            let size = item_size(m, &like, i, &cx(&f));
            let [lo, hi] = like.paper.frame();
            assert!((0..2).all(|k| i.at[k] >= lo[k] && i.at[k] + size[k] <= hi[k]));
        }
        assert_eq!(next, 61);
    }
}
