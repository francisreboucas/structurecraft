//! The tables of drawing sheets (RFC 0017): the bending schedule with the bars' shapes, the
//! material list and the index of the sheets, whole or some of their rows.

use core_bim::{Model, SheetTable};
use environment_files::title_block::Align;
use i18n::Formatter;

use crate::drawing::Drawing;
use crate::fonts;
use crate::sheets::{Composer, PAD, date_text, format_text, write};

/// Heights of the header and of the title over it (mm).
pub(crate) const HEAD: f64 = 7.0;
pub(crate) const TITLE_ROW: f64 = 9.0;
/// Width of the column of the bars' shapes (mm).
const SKETCH: f64 = 30.0;
/// Height of the texts (mm).
const TEXT: f64 = 2.2;

struct Column {
    head: String,
    align: Align,
    /// The widest it may be (mm).
    most: f64,
}

fn column(head: String, align: Align, most: f64) -> Column {
    Column { head, align, most }
}

pub(crate) struct Data {
    columns: Vec<Column>,
    pub rows: Vec<Vec<String>>,
    /// A bar's shape per row, drawn in the second column.
    sketches: Vec<Vec<[f64; 2]>>,
}

impl Data {
    pub fn row_height(&self) -> f64 {
        if self.sketches.is_empty() { 6.0 } else { 12.0 }
    }

    /// As wide as the texts of the whole table, so that its parts match.
    fn widths(&self) -> Vec<f64> {
        let width = |(k, c): (usize, &Column)| {
            let head = fonts::width(&c.head, TEXT, true);
            if k == 1 && !self.sketches.is_empty() {
                return SKETCH.max(head + 3.0 * PAD);
            }
            let body = self
                .rows
                .iter()
                .map(|r| fonts::width(&r[k], TEXT, false))
                .fold(head, f64::max);
            (body + 3.0 * PAD).min(c.most)
        };
        self.columns.iter().enumerate().map(width).collect()
    }
}

pub(crate) fn data(model: &Model, t: SheetTable, f: &Formatter) -> Data {
    match t {
        SheetTable::BendingSchedule => bending(model, f),
        SheetTable::MaterialList => materials(model, f),
        SheetTable::SheetIndex => index(model, f),
    }
}

fn bending(model: &Model, f: &Formatter) -> Data {
    let tr = |k: &str| f.tr(k, &[]);
    let (left, right, centre) = (Align::Left, Align::Right, Align::Center);
    let marks = crate::schedule::bending_schedule(model, false);
    Data {
        columns: vec![
            column(tr("report.mark"), centre, 20.0),
            column(tr("schedule.shape"), centre, SKETCH),
            column(tr("schedule.dimensions"), left, 60.0),
            column("ϕ (mm)".into(), right, 20.0),
            column(tr("bom.grade"), centre, 25.0),
            column("n".into(), right, 20.0),
            column("L (m)".into(), right, 20.0),
            column(format!("{} (m)", tr("schedule.total")), right, 25.0),
            column("kg".into(), right, 20.0),
            column(tr("schedule.elements"), left, 60.0),
        ],
        sketches: marks
            .iter()
            .map(|r| level(crate::schedule::sketch(&r.bar)))
            .collect(),
        rows: marks
            .iter()
            .map(|r| {
                vec![
                    r.mark.clone(),
                    String::new(),
                    crate::schedule::dims_text(&r.dims),
                    f.number(r.diameter * 1e3, 1),
                    r.grade.clone(),
                    r.count.to_string(),
                    f.number(r.length, 2),
                    f.number(r.total, 2),
                    f.number(r.mass, 1),
                    crate::schedule::elements_text(r),
                ]
            })
            .collect(),
    }
}

fn materials(model: &Model, f: &Formatter) -> Data {
    let tr = |k: &str| f.tr(k, &[]);
    let m = crate::bom::material_list(model);
    let kg = |v: f64| f.number(v, 1);
    let of = |v: f64, decimals: usize, unit: &str| format!("{} {unit}", f.number(v, decimals));
    let none = String::new;
    let mut rows: Vec<Vec<String>> = vec![];
    // group, material, description, count, quantity, mass
    let mut add = |group: &str, r: [String; 5]| {
        let mut v = vec![tr(group)];
        v.extend(r);
        rows.push(v);
    };
    for l in &m.steel {
        let n = l.count.to_string();
        let length = of(l.length, 2, "m");
        let r = [l.grade.clone(), l.profile.clone(), n, length, kg(l.mass)];
        add("bom.steel", r);
    }
    for l in &m.concrete {
        let kind = tr(&format!("bom.kind.{}", l.kind));
        let r = [l.class.clone(), kind, none(), of(l.volume, 3, "m³"), none()];
        add("bom.concrete", r);
    }
    for l in &m.formwork.lines {
        let kind = tr(&format!("bom.kind.{}", l.kind));
        add(
            "bom.formwork",
            [none(), kind, none(), of(l.area, 2, "m²"), none()],
        );
    }
    for l in &m.rebar {
        let d = format!("ϕ {}", of(l.diameter * 1e3, 1, "mm"));
        add(
            "bom.rebar",
            [none(), d, none(), of(l.length, 1, "m"), kg(l.mass)],
        );
    }
    for l in &m.meshes {
        let (n, a) = (l.sheets.to_string(), of(l.area, 2, "m²"));
        add(
            "bom.mesh",
            [l.grade.clone(), l.mesh.clone(), n, a, kg(l.mass)],
        );
    }
    for g in &m.plate_groups {
        let (n, a) = (g.count.to_string(), of(g.area, 2, "m²"));
        add(
            "bom.plates",
            [g.grade.clone(), g.name.clone(), n, a, kg(g.mass)],
        );
    }
    for l in &m.bolts {
        let mut d = steel_domain::catalog::bolt_grade(&l.standard).map_or_else(
            || format!("Ø{:.0}", l.diameter * 1e3),
            |g| g.label(l.diameter).to_string(),
        );
        if let Some(len) = l.length {
            d += &format!(" × {:.0} mm", len * 1e3);
        }
        let n = l.count.to_string();
        add("bom.bolts", [l.standard.clone(), d, n, none(), none()]);
    }
    for l in &m.welds {
        let d = format!(
            "{} {:.0} mm",
            tr(&format!("bom.weld_{}", l.kind)),
            l.size * 1e3
        );
        add(
            "bom.welds",
            [none(), d, none(), of(l.length, 2, "m"), kg(l.mass)],
        );
    }
    for l in &m.cladding {
        let (maker, a) = (l.manufacturer.clone(), of(l.area, 2, "m²"));
        add(
            "bom.cladding",
            [maker, l.panel.clone(), none(), a, kg(l.mass)],
        );
    }
    let (left, right) = (Align::Left, Align::Right);
    Data {
        columns: vec![
            column(tr("sheet.col.group"), left, 45.0),
            column(tr("sheet.col.material"), left, 35.0),
            column(tr("sheet.col.description"), left, 60.0),
            column("n".into(), right, 20.0),
            column(tr("sheet.col.quantity"), right, 30.0),
            column("kg".into(), right, 25.0),
        ],
        rows,
        sketches: vec![],
    }
}

fn index(model: &Model, f: &Formatter) -> Data {
    let tr = |k: &str| f.tr(k, &[]);
    let row = |s: &core_bim::Sheet| {
        let last = s.revisions.last();
        let date = last.map(|r| r.date.as_str()).or(s.date.as_deref());
        vec![
            s.number.clone(),
            s.title.clone(),
            format_text(&s.paper),
            last.map(|r| r.code.clone()).unwrap_or_default(),
            date.map(|d| date_text(d, f)).unwrap_or_default(),
        ]
    };
    Data {
        columns: vec![
            column(tr("sheet.col.number"), Align::Left, 40.0),
            column(tr("sheet.col.title"), Align::Left, 100.0),
            column(tr("sheet.col.format"), Align::Left, 35.0),
            column(tr("sheet.revision.code"), Align::Center, 20.0),
            column(tr("sheet.revision.date"), Align::Left, 30.0),
        ],
        rows: model.sheet_set().into_iter().map(row).collect(),
        sketches: vec![],
    }
}

/// A bar's shape turned so that its longest side is level, which a row has more room for.
fn level(pts: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let side = |w: &[[f64; 2]]| [w[1][0] - w[0][0], w[1][1] - w[0][1]];
    let longest = pts
        .windows(2)
        .map(side)
        .max_by(|a, b| a[0].hypot(a[1]).total_cmp(&b[0].hypot(b[1])));
    let Some([x, y]) = longest.filter(|d| d[0].hypot(d[1]) > 1e-9) else {
        return pts;
    };
    let l = x.hypot(y);
    let (c, s) = (x / l, y / l);
    let turn = |p: &[f64; 2]| [p[0] * c + p[1] * s, p[1] * c - p[0] * s];
    pts.iter().map(turn).collect()
}

/// How many rows a table has.
pub fn rows(model: &Model, t: SheetTable, f: &Formatter) -> usize {
    data(model, t, f).rows.len()
}

/// A table, or the rows asked for, with its lower left corner at the origin; and its size.
pub(crate) fn draw(
    c: &mut Composer,
    t: SheetTable,
    rows: Option<[u32; 2]>,
    title: &str,
) -> (Drawing, [f64; 2]) {
    let data = data(c.model, t, c.cx.fmt);
    let n = data.rows.len();
    let [a, b] = rows.map_or([0, n], |r| r.map(|v| (v as usize).min(n)));
    let shown = a..b.max(a);
    let widths = data.widths();
    let width: f64 = widths.iter().sum();
    let row = data.row_height();
    let title_row = if title.is_empty() { 0.0 } else { TITLE_ROW };
    let height = title_row + HEAD + row * shown.len() as f64;
    let mut d = Drawing::default();
    let mut y = height;
    if !title.is_empty() {
        let area = [[0.0, y - TITLE_ROW + 1.5], [width, y]];
        let cut = write(&mut d, "CAPTIONS", area, title, (3.5, true, Align::Left));
        c.cut(cut, title);
        y -= TITLE_ROW;
    }
    // the header, then the rows
    let heads: Vec<String> = data.columns.iter().map(|c| c.head.clone()).collect();
    let lines =
        std::iter::once((&heads, HEAD, None)).chain(shown.map(|i| (&data.rows[i], row, Some(i))));
    for (texts, h, i) in lines {
        y -= h;
        let mut x = 0.0;
        for (k, (text, w)) in texts.iter().zip(&widths).enumerate() {
            d.rect("TABLE", [[x, y], [x + w, y + h]]);
            let style = match i {
                None => (TEXT, true, Align::Center),
                Some(_) => (TEXT, false, data.columns[k].align),
            };
            if !text.is_empty() {
                let area = [[x + PAD, y + 0.5], [x + w - PAD, y + h - 0.5]];
                let cut = write(&mut d, "TABLE_TEXT", area, text, style);
                c.cut(cut, text);
            }
            if k == 1
                && let Some(pts) = i.and_then(|i| data.sketches.get(i))
            {
                let (x0, y0, x1, y1) = crate::drawings::bbox(pts.iter().map(|p| (p[0], p[1])));
                let (sw, sh) = ((x1 - x0).max(1e-6), (y1 - y0).max(1e-6));
                let s = ((w - 6.0) / sw).min((h - 4.0) / sh);
                let o = [x + (w - sw * s) / 2.0, y + (h - sh * s) / 2.0];
                let at = |p: &[f64; 2]| [o[0] + (p[0] - x0) * s, o[1] + (p[1] - y0) * s];
                let pts: Vec<[f64; 2]> = pts.iter().map(at).collect();
                d.polyline("SHAPES", &pts);
            }
            x += w;
        }
    }
    (d, [width, height])
}
