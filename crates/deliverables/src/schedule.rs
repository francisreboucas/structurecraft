//! The bending schedule and the steel summary (RFC 0011 §9): one mark for every identical bar
//! of the project (the bending shop's way, the default) or per element, each with its shape
//! code and dimensions, diameter, grade, count, cut length, mass and the elements it goes in;
//! the steel by grade and diameter with the stock bars to buy; and the schedule as text, CSV,
//! HTML with a sketch of each shape, a DXF sheet of sketches, and BVBS for bending machines.

use std::collections::BTreeMap;

use concrete_domain::bars::{Bar, P3};
use core_bim::{Element, Marks, Model};
use serde::Serialize;

use crate::bars::BarGroup;

/// One mark of the bending schedule.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ScheduleMark {
    /// "N1", "N2"…
    pub mark: String,
    /// The ISO 3766 shape code ("00", "11", "21", "41", "51", "63").
    pub shape_code: String,
    /// The shape's dimensions A, B, C… (m), out to out.
    pub dims: Vec<f64>,
    pub diameter: f64,
    pub grade: String,
    /// Mandrel diameter (m).
    pub mandrel: f64,
    pub count: u32,
    /// Cut length of one bar (m).
    pub length: f64,
    /// `count × length` (m).
    pub total: f64,
    pub mass: f64,
    /// The elements it goes in, with how many bars each.
    pub elements: Vec<(String, u32)>,
    /// What the bars are in their elements ("bottom", "stirrups"…), each role once.
    pub roles: Vec<String>,
    /// The bar itself, for sketches and BVBS (in its first element's frame).
    #[serde(skip)]
    pub bar: Bar,
}

/// What makes two bars the same mark: grade, diameter, shape and dimensions (to the
/// millimetre), cut length.
pub(crate) fn key(b: &Bar) -> String {
    let dims: Vec<String> = b.dims.iter().map(|d| format!("{:.0}", d * 1e3)).collect();
    format!(
        "{}|{:.1}|{}|{}|{:.0}",
        b.grade,
        b.diameter * 1e4,
        b.shape.code(),
        dims.join("/"),
        b.cut_length() * 1e3
    )
}

/// The project's marks: for every element (by label) the mark of each of its bar groups, and
/// the schedule. With `per_element` the marks restart at N1 in each element.
pub fn schedule_with_marks(
    model: &Model,
    per_element: bool,
) -> (Vec<ScheduleMark>, BTreeMap<core_bim::Id, Vec<String>>) {
    let mut els: Vec<&Element> = model.elements.values().collect();
    els.sort_by_key(|e| e.label());
    let all: Vec<(&Element, Vec<BarGroup>)> = els
        .into_iter()
        .map(|e| (e, crate::bars::element_bars(model, e).groups))
        .filter(|(_, g)| !g.is_empty())
        .collect();
    let mut rows: Vec<ScheduleMark> = vec![];
    let mut marks: BTreeMap<core_bim::Id, Vec<String>> = BTreeMap::new();
    let add = |row: &mut ScheduleMark, e: &Element, g: &BarGroup| {
        row.count += g.count();
        match row.elements.iter_mut().find(|(l, _)| *l == e.label()) {
            Some((_, n)) => *n += g.count(),
            None => row.elements.push((e.label(), g.count())),
        }
        if !row.roles.contains(&g.role) {
            row.roles.push(g.role.clone());
        }
    };
    let new_row = |g: &BarGroup| ScheduleMark {
        mark: String::new(),
        shape_code: g.bar.shape.code().into(),
        dims: g.bar.dims.clone(),
        diameter: g.bar.diameter,
        grade: g.bar.grade.clone(),
        mandrel: g.bar.mandrel,
        count: 0,
        length: g.bar.cut_length(),
        total: 0.0,
        mass: 0.0,
        elements: vec![],
        roles: vec![],
        bar: g.bar.clone(),
    };
    if per_element {
        for (e, groups) in &all {
            let mut mine: Vec<(String, usize)> = vec![];
            let mut names = vec![];
            for g in groups {
                let k = key(&g.bar);
                let i = match mine.iter().find(|(m, _)| *m == k) {
                    Some((_, i)) => *i,
                    None => {
                        let mut r = new_row(g);
                        r.mark = format!("N{}", mine.len() + 1);
                        rows.push(r);
                        mine.push((k, rows.len() - 1));
                        rows.len() - 1
                    }
                };
                add(&mut rows[i], e, g);
                names.push(rows[i].mark.clone());
            }
            marks.insert(e.id, names);
        }
    } else {
        let mut by_key: BTreeMap<String, usize> = BTreeMap::new();
        for (e, groups) in &all {
            for g in groups {
                let i = *by_key.entry(key(&g.bar)).or_insert_with(|| {
                    rows.push(new_row(g));
                    rows.len() - 1
                });
                add(&mut rows[i], e, g);
            }
        }
        // the bending shop's order: by diameter, then shape, then length
        let mut order: Vec<usize> = (0..rows.len()).collect();
        order.sort_by(|&a, &b| {
            let (x, y) = (&rows[a], &rows[b]);
            x.diameter
                .total_cmp(&y.diameter)
                .then(x.shape_code.cmp(&y.shape_code))
                .then(x.length.total_cmp(&y.length))
                .then(x.grade.cmp(&y.grade))
        });
        let mut rank = vec![0; rows.len()];
        for (n, i) in order.iter().enumerate() {
            rank[*i] = n;
        }
        for (i, r) in rows.iter_mut().enumerate() {
            r.mark = format!("N{}", rank[i] + 1);
        }
        for (e, groups) in &all {
            marks.insert(
                e.id,
                groups
                    .iter()
                    .map(|g| rows[by_key[&key(&g.bar)]].mark.clone())
                    .collect(),
            );
        }
        let mut sorted: Vec<ScheduleMark> = vec![];
        for i in order {
            sorted.push(rows[i].clone());
        }
        rows = sorted;
    }
    for r in &mut rows {
        r.total = r.count as f64 * r.length;
        r.mass = r.count as f64 * r.bar.mass();
    }
    (rows, marks)
}

/// The bending schedule, numbered as the project's `marks` setting says unless `per_element`
/// asks for marks per element.
pub fn bending_schedule(model: &Model, per_element: bool) -> Vec<ScheduleMark> {
    let per_element = per_element || model.detailing.concrete.marks() == Marks::PerElement;
    schedule_with_marks(model, per_element).0
}

/// The schedule of one element: its marks only, counted in that element.
pub fn element_schedule(model: &Model, e: &Element, per_element: bool) -> Vec<ScheduleMark> {
    bending_schedule(model, per_element)
        .into_iter()
        .filter_map(|mut r| {
            let n = r
                .elements
                .iter()
                .find(|(l, _)| *l == e.label())
                .map(|(_, n)| *n)?;
            r.count = n;
            r.total = n as f64 * r.length;
            r.mass = n as f64 * r.bar.mass();
            r.elements.retain(|(l, _)| *l == e.label());
            Some(r)
        })
        .collect()
}

/// The steel of one grade and diameter (*resumo do aço*).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SteelLine {
    pub grade: String,
    pub diameter: f64,
    /// Total cut length (m).
    pub length: f64,
    pub mass: f64,
    /// The mass with the waste allowance.
    pub mass_with_waste: f64,
    /// The stock length bought (m), and how many stock bars the cut lengths take.
    pub stock_length: f64,
    pub stock_bars: u32,
    /// What is left of the stock bars (m).
    pub offcuts: f64,
}

/// The steel by grade and diameter, with `waste` (a fraction) on the mass and the stock bars
/// the cut lengths take (best-fit decreasing: each piece, longest first, into the stock bar it
/// leaves the shortest off-cut in).
pub fn steel_summary(model: &Model, rows: &[ScheduleMark], waste: f64) -> Vec<SteelLine> {
    let ctx = crate::bars::Ctx::of(model);
    let mut by: BTreeMap<(String, u64), Vec<&ScheduleMark>> = BTreeMap::new();
    for r in rows {
        by.entry((r.grade.clone(), (r.diameter * 1e6).round() as u64))
            .or_default()
            .push(r);
    }
    by.into_iter()
        .map(|((grade, _), marks)| {
            let stock = concrete_domain::rebar::grade(&grade)
                .map_or(12.0, |g| ctx.stock(g))
                .max(0.1);
            let length: f64 = marks.iter().map(|r| r.total).sum();
            let mass: f64 = marks.iter().map(|r| r.mass).sum();
            // pieces in mm, longest first
            let mut pieces: Vec<(u64, u32)> = marks
                .iter()
                .map(|r| ((r.length * 1e3).round() as u64, r.count))
                .collect();
            pieces.sort_by_key(|p| std::cmp::Reverse(p.0));
            let stock_mm = (stock * 1e3).round() as u64;
            // the open stock bars by what is left of them (mm → how many)
            let mut open: BTreeMap<u64, u32> = BTreeMap::new();
            let mut bars = 0u32;
            for (len, n) in pieces {
                for _ in 0..n {
                    if len >= stock_mm {
                        // a piece as long as a stock bar (or longer: bought to length)
                        bars += len.div_ceil(stock_mm) as u32;
                        continue;
                    }
                    let fit = open.range(len..).next().map(|(k, _)| *k);
                    let left = match fit {
                        Some(k) => {
                            let c = open.get_mut(&k).expect("present");
                            *c -= 1;
                            if *c == 0 {
                                open.remove(&k);
                            }
                            k - len
                        }
                        None => {
                            bars += 1;
                            stock_mm - len
                        }
                    };
                    *open.entry(left).or_default() += 1;
                }
            }
            let offcuts = open.iter().map(|(k, n)| *k as f64 * *n as f64).sum::<f64>() / 1e3;
            SteelLine {
                grade,
                diameter: marks[0].diameter,
                length,
                mass,
                mass_with_waste: mass * (1.0 + waste),
                stock_length: stock,
                stock_bars: bars,
                offcuts,
            }
        })
        .collect()
}

pub(crate) fn dims_text(dims: &[f64]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGH";
    dims.iter()
        .enumerate()
        .map(|(i, d)| {
            format!(
                "{}={:.0}",
                LETTERS.get(i).map_or('?', |c| *c as char),
                d * 1e3
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn elements_text(r: &ScheduleMark) -> String {
    r.elements
        .iter()
        .map(|(e, n)| format!("{e} ({n})"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The schedule and the summary for the terminal.
pub fn schedule_text(rows: &[ScheduleMark], summary: &[SteelLine]) -> String {
    let mut s = String::from(
        "Mark  Shape  Dimensions (mm)                   ϕ (mm)  Grade      n     L (m)   Total (m)       kg  Elements\n",
    );
    for r in rows {
        s += &format!(
            "{:<5} {:<6} {:<33} {:>6.1}  {:<8} {:>5} {:>9.2} {:>11.2} {:>8.1}  {}\n",
            r.mark,
            r.shape_code,
            dims_text(&r.dims),
            r.diameter * 1e3,
            r.grade,
            r.count,
            r.length,
            r.total,
            r.mass,
            elements_text(r)
        );
    }
    let total: f64 = rows.iter().map(|r| r.mass).sum::<f64>() + 0.0;
    s += &format!("Total: {total:.1} kg\n");
    if !summary.is_empty() {
        s += "\nSteel by grade and diameter\nGrade     ϕ (mm)    L (m)       kg  with waste  stock bars (m)  off-cuts (m)\n";
        for l in summary {
            s += &format!(
                "{:<8} {:>7.1} {:>8.1} {:>8.1} {:>11.1} {:>6} × {:<5.1} {:>12.2}\n",
                l.grade,
                l.diameter * 1e3,
                l.length,
                l.mass,
                l.mass_with_waste,
                l.stock_bars,
                l.stock_length,
                l.offcuts
            );
        }
    }
    s
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// The schedule as CSV (lengths in m, diameters and dimensions in mm).
pub fn schedule_csv(rows: &[ScheduleMark]) -> String {
    let mut s = String::from(
        "mark,shape,dimensions_mm,diameter_mm,grade,count,cut_length_m,total_length_m,mass_kg,elements\n",
    );
    for r in rows {
        s += &format!(
            "{},{},{},{},{},{},{:.2},{:.2},{:.2},{}\n",
            r.mark,
            csv_field(&r.shape_code),
            csv_field(&dims_text(&r.dims)),
            r.diameter * 1e3,
            csv_field(&r.grade),
            r.count,
            r.length,
            r.total,
            r.mass,
            csv_field(&elements_text(r))
        );
    }
    s
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: P3) -> P3 {
    let n = dot(a, a).sqrt().max(1e-12);
    [a[0] / n, a[1] / n, a[2] / n]
}

/// The plane of a bar's first bend: its first point, the first leg's direction and the one
/// across it in the plane.
fn plane(bar: &Bar) -> (P3, P3, P3) {
    let p = &bar.points;
    let o = p[0];
    let e1 = unit(sub(p[1.min(p.len() - 1)], p[0]));
    let normal = p
        .windows(3)
        .map(|w| cross(sub(w[1], w[0]), sub(w[2], w[1])))
        .find(|n| dot(*n, *n).sqrt() > 1e-9)
        .map(unit);
    let e2 = match normal {
        Some(n) => cross(n, e1),
        None => {
            let helper = if e1[2].abs() < 0.9 {
                [0.0, 0.0, 1.0]
            } else {
                [1.0, 0.0, 0.0]
            };
            unit(cross(helper, e1))
        }
    };
    (o, e1, e2)
}

/// Points of a bar flattened into the plane of its first bend (m).
fn flatten(bar: &Bar, pts: &[P3]) -> Vec<[f64; 2]> {
    let (o, e1, e2) = plane(bar);
    pts.iter()
        .map(|q| {
            let v = sub(*q, o);
            [dot(v, e1), dot(v, e2)]
        })
        .collect()
}

/// A bar's centreline, its bends as arcs, flattened into the plane of its first bend (m), for
/// sketches.
pub fn sketch(bar: &Bar) -> Vec<[f64; 2]> {
    if bar.points.is_empty() {
        return vec![];
    }
    flatten(bar, &crate::model_solids::bar_polyline(bar))
}

/// The sketch fitted into a `w × h` box with a margin, as SVG polyline points (y down).
fn svg_points(pts: &[[f64; 2]], w: f64, h: f64) -> String {
    let (x0, y0, x1, y1) = crate::drawings::bbox(pts.iter().map(|p| (p[0], p[1])));
    let (sw, sh) = ((x1 - x0).max(1e-6), (y1 - y0).max(1e-6));
    let k = ((w - 8.0) / sw).min((h - 8.0) / sh);
    let (ox, oy) = ((w - sw * k) / 2.0, (h - sh * k) / 2.0);
    pts.iter()
        .map(|p| {
            format!(
                "{:.1},{:.1}",
                ox + (p[0] - x0) * k,
                h - (oy + (p[1] - y0) * k)
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The schedule as an HTML table with a sketch of each shape, and the summary.
pub fn schedule_html(
    rows: &[ScheduleMark],
    summary: &[SteelLine],
    t: &dyn Fn(&str) -> String,
) -> String {
    let mut h = format!(
        "<table><tr><th>{}</th><th>{}</th><th>{}</th><th>ϕ (mm)</th><th>{}</th><th>n</th><th>L (m)</th><th>{} (m)</th><th>kg</th><th>{}</th></tr>",
        t("report.mark"),
        t("schedule.shape"),
        t("schedule.dimensions"),
        t("bom.grade"),
        t("schedule.total"),
        t("schedule.elements"),
    );
    for r in rows {
        h += &format!(
            "<tr><td>{}</td><td><svg width=\"90\" height=\"40\" viewBox=\"0 0 90 40\"><polyline points=\"{}\" fill=\"none\" stroke=\"black\" stroke-width=\"1.5\"/></svg> {}</td><td>{}</td><td class=\"n\">{:.1}</td><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{:.2}</td><td class=\"n\">{:.2}</td><td class=\"n\">{:.1}</td><td>{}</td></tr>",
            esc(&r.mark),
            svg_points(&sketch(&r.bar), 90.0, 40.0),
            esc(&r.shape_code),
            esc(&dims_text(&r.dims)),
            r.diameter * 1e3,
            esc(&r.grade),
            r.count,
            r.length,
            r.total,
            r.mass,
            esc(&elements_text(r)),
        );
    }
    h += "</table>";
    if !summary.is_empty() {
        h += &format!(
            "<h3>{}</h3><table><tr><th>{}</th><th>ϕ (mm)</th><th>L (m)</th><th>kg</th><th>{}</th><th>{}</th><th>{} (m)</th></tr>",
            t("schedule.summary"),
            t("bom.grade"),
            t("schedule.with_waste"),
            t("schedule.stock_bars"),
            t("schedule.offcuts"),
        );
        for l in summary {
            h += &format!(
                "<tr><td>{}</td><td class=\"n\">{:.1}</td><td class=\"n\">{:.1}</td><td class=\"n\">{:.1}</td><td class=\"n\">{:.1}</td><td class=\"n\">{} × {:.1} m</td><td class=\"n\">{:.2}</td></tr>",
                esc(&l.grade),
                l.diameter * 1e3,
                l.length,
                l.mass,
                l.mass_with_waste,
                l.stock_bars,
                l.stock_length,
                l.offcuts
            );
        }
        h += "</table>";
    }
    h
}

/// The schedule as a DXF sheet: a cell per mark with its sketch, the dimensions written on
/// its legs, and its mark, diameter, count and cut length (drawn in metres, a cell 1.6 × 0.9).
pub fn schedule_dxf(rows: &[ScheduleMark]) -> String {
    let mut d = crate::drawing::Drawing::new(&[("SHAPES", 7), ("TEXT", 3), ("FRAME", 8)]);
    let (cw, ch, cols) = (1.6, 0.9, 4);
    for (i, r) in rows.iter().enumerate() {
        let (cx, cy) = ((i % cols) as f64 * cw, -((i / cols) as f64) * ch);
        d.poly(
            "FRAME",
            &[
                [cx, cy],
                [cx + cw, cy],
                [cx + cw, cy - ch],
                [cx, cy - ch],
                [cx, cy],
            ],
        );
        d.text(
            "TEXT",
            [cx + 0.05, cy - 0.1],
            0.06,
            &format!(
                "{}  {} ϕ{:.1} {}  L={:.2} m  ({})",
                r.mark,
                r.count,
                r.diameter * 1e3,
                r.grade,
                r.length,
                r.shape_code
            ),
            false,
        );
        d.text(
            "TEXT",
            [cx + 0.05, cy - ch + 0.06],
            0.045,
            &dims_text(&r.dims),
            false,
        );
        // the sketch in the cell's middle band
        let pts = sketch(&r.bar);
        let (x0, y0, x1, y1) = crate::drawings::bbox(pts.iter().map(|p| (p[0], p[1])));
        let (bw, bh) = (cw - 0.3, ch - 0.4);
        let k = (bw / (x1 - x0).max(1e-6)).min(bh / (y1 - y0).max(1e-6));
        let (ox, oy) = (
            cx + (cw - (x1 - x0) * k) / 2.0,
            cy - 0.2 - (bh + (y1 - y0) * k) / 2.0,
        );
        let at = |p: [f64; 2]| [ox + (p[0] - x0) * k, oy + (p[1] - y0) * k];
        let drawn: Vec<[f64; 2]> = pts.iter().map(|p| at(*p)).collect();
        d.poly("SHAPES", &drawn);
        // each leg's length (between the sharp corners, mm) at its middle
        let (legs, _) = r.bar.legs_and_bends();
        let corners = flatten(&r.bar, &r.bar.points);
        for (j, w) in corners.windows(2).enumerate() {
            let Some(len) = legs.get(j) else {
                break;
            };
            if *len < 0.05 {
                continue;
            }
            let m = at([(w[0][0] + w[1][0]) / 2.0, (w[0][1] + w[1][1]) / 2.0]);
            d.text(
                "TEXT",
                [m[0], m[1] + 0.02],
                0.04,
                &format!("{:.0}", len * 1e3),
                true,
            );
        }
    }
    d.dxf(crate::drawing::Units::Metres)
}

/// The checksum of a BVBS record: 96 less the sum of its characters' codes, up to and with
/// the `@C`, modulo 32.
fn bvbs_checksum(record: &str) -> u32 {
    96 - record.bytes().map(u32::from).sum::<u32>() % 32
}

/// The schedule as BVBS 2.0 (`BF2D` records: header, geometry by legs and bend angles between
/// the sharp corners of the centreline, in mm and degrees, and the checksum), for bending
/// machines.
pub fn bvbs(rows: &[ScheduleMark], project: &str, plan: &str) -> String {
    let clean = |s: &str| -> String {
        s.chars()
            .filter(|c| *c != '@' && !c.is_control())
            .take(30)
            .collect()
    };
    let mut out = String::new();
    for r in rows {
        let (legs, bends) = r.bar.legs_and_bends();
        let mut g = String::from("G");
        for (i, l) in legs.iter().enumerate() {
            let w = bends.get(i).copied().unwrap_or(0.0);
            g += &format!("l{:.0}@w{:.0}@", l * 1e3, w);
        }
        let head = format!(
            "BF2D@Hj{}@r{}@i@p{}@l{:.0}@n{}@e{:.3}@d{:.0}@g{}@s{:.0}@v@a@",
            clean(project),
            clean(plan),
            clean(&r.mark),
            r.length * 1e3,
            r.count,
            r.mass,
            r.diameter * 1e3,
            clean(&r.grade),
            r.mandrel * 1e3,
        );
        let body = format!("{head}{g}C");
        let sum = bvbs_checksum(&body);
        out += &format!("{body}{sum}@\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_api::{Command, ExecContext, Session};

    fn floor() -> Session {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap();
        s.execute(&cmds, &ExecContext::local_human(core_bim::Origin::Cli, "t"))
            .unwrap();
        s
    }

    /// RFC 0011 §9: per project, identical bars of different elements share one mark, numbered
    /// by diameter, shape and length; the counts and masses add up to the per-element schedule.
    #[test]
    fn project_marks_merge_identical_bars() {
        let s = floor();
        let m = s.model();
        let project = bending_schedule(m, false);
        let per_element = bending_schedule(m, true);
        assert!(project.len() < per_element.len());
        let mass = |rows: &[ScheduleMark]| rows.iter().map(|r| r.mass).sum::<f64>();
        assert!((mass(&project) - mass(&per_element)).abs() < 1e-6);
        let count = |rows: &[ScheduleMark]| rows.iter().map(|r| r.count).sum::<u32>();
        assert_eq!(count(&project), count(&per_element));
        // the four beams' identical stirrups are one mark listing them
        let shared = project.iter().find(|r| r.elements.len() > 1).unwrap();
        assert_eq!(
            shared.count,
            shared.elements.iter().map(|(_, n)| n).sum::<u32>()
        );
        // numbered N1… in the bending shop's order
        for (i, w) in project.windows(2).enumerate() {
            assert_eq!(w[0].mark, format!("N{}", i + 1));
            assert!(w[0].diameter <= w[1].diameter + 1e-12);
        }
        // the per-element schedule and the drawings use the project's marks
        let rows = crate::drawings::bar_schedule(m);
        for r in &rows {
            let p = project.iter().find(|p| p.mark == r.mark).unwrap();
            assert!(p.elements.iter().any(|(e, _)| *e == r.element));
            assert_eq!(p.shape_code, r.shape_code);
        }
    }

    /// RFC 0011 §9: the steel summary packs the cut lengths into stock bars.
    #[test]
    fn stock_bars_hold_the_cut_lengths() {
        let s = floor();
        let m = s.model();
        let rows = bending_schedule(m, false);
        let sum = steel_summary(m, &rows, 0.05);
        assert!(!sum.is_empty());
        for l in &sum {
            let bought = l.stock_bars as f64 * l.stock_length;
            assert!((bought - l.length - l.offcuts).abs() < 1e-6, "{l:?}");
            // never more bars than one per piece, never fewer than the length needs
            assert!(l.stock_bars as f64 >= (l.length / l.stock_length).ceil() - 1e-9);
            assert!((l.mass_with_waste - 1.05 * l.mass).abs() < 1e-9);
        }
    }

    /// BVBS: one record per mark, with its header, its legs and bends, and a valid checksum.
    #[test]
    fn bvbs_records_carry_legs_and_checksums() {
        let s = floor();
        let rows = bending_schedule(s.model(), false);
        let text = bvbs(&rows, "floor", "1");
        let records: Vec<&str> = text.split("\r\n").filter(|l| !l.is_empty()).collect();
        assert_eq!(records.len(), rows.len());
        for (r, line) in rows.iter().zip(&records) {
            assert!(line.starts_with("BF2D@Hjfloor@r1@"));
            assert!(line.contains(&format!("@p{}@", r.mark)));
            assert!(line.contains(&format!("@n{}@", r.count)));
            let at = line.rfind("@C").unwrap();
            let sum: u32 = line[at + 2..line.len() - 1].parse().unwrap();
            assert_eq!(sum, bvbs_checksum(&line[..at + 2]));
            assert!((64..=96).contains(&sum));
            let (legs, _) = r.bar.legs_and_bends();
            // the header's length, then every leg but the first (it follows "G")
            assert_eq!(line.matches("@l").count(), legs.len());
        }
        // a stirrup: four sides and its hooks, bent at its corners
        let st = records
            .iter()
            .zip(&rows)
            .find(|(_, r)| r.shape_code == "51")
            .unwrap();
        assert!(
            st.0.contains("@w90@") || st.0.contains("@w-90@"),
            "{}",
            st.0
        );
    }

    #[test]
    fn sketches_and_sheets() {
        let s = floor();
        let rows = bending_schedule(s.model(), false);
        let html = schedule_html(&rows, &[], &|k: &str| k.to_string());
        assert_eq!(html.matches("<svg").count(), rows.len());
        let dxf = schedule_dxf(&rows);
        assert!(dxf.contains("SHAPES") && dxf.ends_with("EOF\n"));
        let csv = schedule_csv(&rows);
        assert_eq!(csv.lines().count(), rows.len() + 1);
    }
}
