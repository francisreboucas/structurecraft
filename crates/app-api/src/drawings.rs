//! Reinforcement detailing: the bar schedule (marks, diameters, counts, lengths, shapes, mass)
//! and DXF detail drawings of beams (elevation and section), columns (section), slabs (plan with
//! one representative bar per layer) and footings (plan and section). Lengths are net: straight
//! bars over the element length without laps or anchorages; stirrups and ties are closed with two
//! hooks of 10 ϕ (at least 75 mm).

use core_bim::{Element, ElementKind, MemberKind, Model, SectionRef};
use serde::Serialize;

use crate::export::Dxf;

const STEEL_DENSITY: f64 = 7850.0;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BarMark {
    pub element: String,
    /// "N1", "N2"… per element.
    pub mark: String,
    /// "straight", "stirrup" (closed with hooks), "tie".
    pub shape: String,
    /// What the bar is: "bottom", "top", "stirrups", "longitudinal", "ties", "bottom X"…
    pub role: String,
    pub diameter: f64,
    pub count: u32,
    /// Length of one bar (m).
    pub length: f64,
    pub mass: f64,
}

fn kg_per_m(d: f64) -> f64 {
    std::f64::consts::PI * d * d / 4.0 * STEEL_DENSITY
}

fn hooks(d: f64) -> f64 {
    2.0 * (10.0 * d).max(0.075)
}

/// The bars of one element, numbered N1, N2…
pub fn element_bars(e: &Element) -> Vec<BarMark> {
    let mut v: Vec<(String, String, f64, u32, f64)> = vec![];
    match &e.kind {
        ElementKind::Member {
            axis,
            section: SectionRef::Rectangular { b, h },
            kind,
            ..
        } => {
            let l = axis.length();
            if *kind == MemberKind::Beam
                && let Some(r) = concrete_domain::reinforcement::get(e)
            {
                v.push((
                    "straight".into(),
                    "bottom".into(),
                    r.bottom.diameter,
                    r.bottom.count,
                    l,
                ));
                if let Some(t) = r.top {
                    v.push(("straight".into(), "top".into(), t.diameter, t.count, l));
                }
                let n = (l / r.stirrup_spacing).floor() as u32 + 1;
                let per = 2.0 * ((b - 2.0 * r.cover).max(0.0) + (h - 2.0 * r.cover).max(0.0));
                v.push((
                    "stirrup".into(),
                    "stirrups".into(),
                    r.stirrup_diameter,
                    n,
                    per + hooks(r.stirrup_diameter),
                ));
            }
            if *kind == MemberKind::Column
                && let Some(c) = concrete_domain::reinforcement::column(e)
            {
                v.push((
                    "straight".into(),
                    "longitudinal".into(),
                    c.bars.diameter,
                    c.bars.count,
                    l,
                ));
                let n = (l / c.tie_spacing).floor() as u32 + 1;
                let per = 2.0 * ((b - 2.0 * c.cover).max(0.0) + (h - 2.0 * c.cover).max(0.0));
                v.push((
                    "tie".into(),
                    "ties".into(),
                    c.tie_diameter,
                    n,
                    per + hooks(c.tie_diameter),
                ));
            }
        }
        ElementKind::Slab { outline, .. } => {
            if let Some(r) = concrete_domain::slab::get(e) {
                let (x0, y0, x1, y1) = bbox(outline.iter().map(|p| (p.x, p.y)));
                let (lx, ly) = (x1 - x0, y1 - y0);
                let layer = |l: concrete_domain::slab::BarLayer, along: f64, across: f64| {
                    ((across / l.spacing).floor() as u32 + 1, along)
                };
                for (role, l, along, across) in [
                    ("bottom X", Some(r.bottom_x), lx, ly),
                    ("bottom Y", Some(r.bottom_y), ly, lx),
                    ("top X", r.top_x, lx, ly),
                    ("top Y", r.top_y, ly, lx),
                ] {
                    if let Some(l) = l {
                        let (n, len) = layer(l, along, across);
                        v.push(("straight".into(), role.into(), l.diameter, n, len));
                    }
                }
            }
        }
        ElementKind::Footing { b, l, .. } => {
            if let Some(d) = concrete_domain::footing::design(e) {
                let cover = d.cover;
                for (role, layer, along, across) in
                    [("X", d.bars_x, *b, *l), ("Y", d.bars_y, *l, *b)]
                {
                    if let Some(bl) = layer {
                        let n = ((across - 2.0 * cover) / bl.spacing).floor() as u32 + 1;
                        v.push((
                            "straight".into(),
                            role.into(),
                            bl.diameter,
                            n,
                            along - 2.0 * cover,
                        ));
                    }
                }
            }
        }
        _ => {}
    }
    v.into_iter()
        .enumerate()
        .map(|(i, (shape, role, d, n, len))| BarMark {
            element: e.label(),
            mark: format!("N{}", i + 1),
            shape,
            role,
            diameter: d,
            count: n,
            length: len,
            mass: n as f64 * len * kg_per_m(d),
        })
        .collect()
}

/// The bar schedule of the model, element by element (sorted by mark).
pub fn bar_schedule(model: &Model) -> Vec<BarMark> {
    let mut els: Vec<&Element> = model.elements.values().collect();
    els.sort_by_key(|e| e.label());
    els.into_iter().flat_map(element_bars).collect()
}

/// Plain-text schedule for the terminal.
pub fn schedule_text(rows: &[BarMark]) -> String {
    let mut s =
        String::from("Element  Mark  Role           ϕ (mm)     n     L (m)   Total (m)    kg\n");
    for r in rows {
        s += &format!(
            "{:<8} {:<5} {:<14} {:>6.1} {:>5} {:>9.2} {:>11.2} {:>7.1}\n",
            r.element,
            r.mark,
            r.role,
            r.diameter * 1000.0,
            r.count,
            r.length,
            r.count as f64 * r.length,
            r.mass
        );
    }
    let total: f64 = rows.iter().map(|r| r.mass).sum::<f64>() + 0.0;
    s += &format!("Total: {total:.1} kg (net lengths; stirrups and ties with two 10ϕ hooks)\n");
    s
}

fn bbox(pts: impl Iterator<Item = (f64, f64)>) -> (f64, f64, f64, f64) {
    pts.fold(
        (f64::MAX, f64::MAX, f64::MIN, f64::MIN),
        |(a, b, c, d), (x, y)| (a.min(x), b.min(y), c.max(x), d.max(y)),
    )
}

fn label(m: &BarMark) -> String {
    let d = m.diameter * 1000.0;
    let d = if (d - d.round()).abs() < 1e-6 {
        format!("{d:.0}")
    } else {
        format!("{d:.1}")
    };
    format!("{} {} x d{} L={:.2}", m.mark, m.count, d, m.length)
}

/// Detail drawing of one element as an R12 ASCII DXF (metres); layers CONCRETE, REBAR,
/// STIRRUPS and TEXT.
pub fn detail_dxf(e: &Element) -> Result<String, String> {
    let bars = element_bars(e);
    if bars.is_empty() {
        return Err(format!("{} has no reinforcement to draw", e.label()));
    }
    let mut d = Dxf::begin(&[("CONCRETE", 7), ("REBAR", 1), ("STIRRUPS", 3), ("TEXT", 2)]);
    let th = 0.05;
    match &e.kind {
        ElementKind::Member {
            axis,
            section: SectionRef::Rectangular { b, h },
            kind,
            ..
        } => {
            let l = axis.length();
            d.text(
                "TEXT",
                [0.0, h + 0.25],
                0.08,
                &format!(
                    "{}  {:.0}x{:.0}  {}",
                    e.label(),
                    b * 100.0,
                    h * 100.0,
                    e.material.grade
                ),
                false,
            );
            if *kind == MemberKind::Beam
                && let Some(r) = concrete_domain::reinforcement::get(e)
            {
                // elevation
                d.poly("CONCRETE", &[[0.0, 0.0], [l, 0.0], [l, *h], [0.0, *h]]);
                let yb = r.cover + r.stirrup_diameter + r.bottom.diameter / 2.0;
                d.line("REBAR", [r.cover, yb], [l - r.cover, yb]);
                d.text("TEXT", [l / 2.0, yb - 0.12], th, &label(&bars[0]), true);
                if let (Some(t), Some(m)) = (r.top, bars.iter().find(|m| m.role == "top")) {
                    let yt = h - r.cover - r.stirrup_diameter - t.diameter / 2.0;
                    d.line("REBAR", [r.cover, yt], [l - r.cover, yt]);
                    d.text("TEXT", [l / 2.0, h + 0.08], th, &label(m), true);
                }
                let mut x = r.stirrup_spacing / 2.0;
                while x < l {
                    d.line("STIRRUPS", [x, r.cover], [x, h - r.cover]);
                    x += r.stirrup_spacing;
                }
                if let Some(m) = bars.iter().find(|m| m.role == "stirrups") {
                    d.text(
                        "TEXT",
                        [l / 2.0, -0.15],
                        th,
                        &format!("{} c/{:.0}", label(m), r.stirrup_spacing * 100.0),
                        true,
                    );
                }
                // section beside it
                let ox = l + 0.6;
                d.poly(
                    "CONCRETE",
                    &[[ox, 0.0], [ox + b, 0.0], [ox + b, *h], [ox, *h]],
                );
                let c = r.cover;
                d.poly(
                    "STIRRUPS",
                    &[
                        [ox + c, c],
                        [ox + b - c, c],
                        [ox + b - c, h - c],
                        [ox + c, h - c],
                    ],
                );
                let row = |d: &mut Dxf, n: u32, dia: f64, y: f64| {
                    let x0 = ox + c + r.stirrup_diameter + dia / 2.0;
                    let x1 = ox + b - c - r.stirrup_diameter - dia / 2.0;
                    for i in 0..n {
                        let x = if n == 1 {
                            (x0 + x1) / 2.0
                        } else {
                            x0 + (x1 - x0) * i as f64 / (n - 1) as f64
                        };
                        d.circle("REBAR", [x, y], dia / 2.0);
                    }
                };
                row(&mut d, r.bottom.count, r.bottom.diameter, yb);
                if let Some(t) = r.top {
                    row(
                        &mut d,
                        t.count,
                        t.diameter,
                        h - c - r.stirrup_diameter - t.diameter / 2.0,
                    );
                }
                d.text("TEXT", [ox + b / 2.0, -0.15], th, "A-A", true);
            }
            if *kind == MemberKind::Column
                && let Some(cr) = concrete_domain::reinforcement::column(e)
            {
                let c = cr.cover;
                d.poly("CONCRETE", &[[0.0, 0.0], [*b, 0.0], [*b, *h], [0.0, *h]]);
                d.poly(
                    "STIRRUPS",
                    &[[c, c], [b - c, c], [b - c, h - c], [c, h - c]],
                );
                let off = c + cr.tie_diameter + cr.bars.diameter / 2.0;
                let per_face = (cr.bars.count / 2).max(2);
                for (y, _) in [(off, 0), (h - off, 1)] {
                    for i in 0..per_face {
                        let x = off + (b - 2.0 * off) * i as f64 / (per_face - 1) as f64;
                        d.circle("REBAR", [x, y], cr.bars.diameter / 2.0);
                    }
                }
                for (i, m) in bars.iter().enumerate() {
                    d.text("TEXT", [0.0, -0.12 - 0.08 * i as f64], th, &label(m), false);
                }
            }
        }
        ElementKind::Slab { outline, .. } => {
            let pts: Vec<[f64; 2]> = outline.iter().map(|p| [p.x, p.y]).collect();
            d.poly("CONCRETE", &pts);
            let (x0, y0, x1, y1) = bbox(outline.iter().map(|p| (p.x, p.y)));
            let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            d.text(
                "TEXT",
                [x0, y1 + 0.3],
                0.12,
                &format!("{}  {}", e.label(), e.material.grade),
                false,
            );
            // one representative bar per layer, offset so they do not overlap
            for (i, m) in bars.iter().enumerate() {
                let off = 0.25 * i as f64;
                let layer = if m.role.starts_with("top") {
                    "STIRRUPS"
                } else {
                    "REBAR"
                };
                if m.role.ends_with('X') {
                    d.line(layer, [x0 + 0.1, cy + off], [x1 - 0.1, cy + off]);
                    d.text(
                        "TEXT",
                        [cx, cy + off + 0.06],
                        th,
                        &format!("{} ({})", label(m), m.role),
                        true,
                    );
                } else {
                    d.line(layer, [cx + off, y0 + 0.1], [cx + off, y1 - 0.1]);
                    d.text(
                        "TEXT",
                        [cx + off + 0.06, y0 + 0.4],
                        th,
                        &format!("{} ({})", label(m), m.role),
                        false,
                    );
                }
            }
        }
        ElementKind::Footing { b, l, h, .. } => {
            d.poly("CONCRETE", &[[0.0, 0.0], [*b, 0.0], [*b, *l], [0.0, *l]]);
            d.text(
                "TEXT",
                [0.0, l + 0.2],
                0.08,
                &format!(
                    "{}  {:.2}x{:.2}x{:.2}  {}",
                    e.label(),
                    b,
                    l,
                    h,
                    e.material.grade
                ),
                false,
            );
            for (i, m) in bars.iter().enumerate() {
                if m.role == "X" {
                    d.line("REBAR", [0.05, l / 2.0], [b - 0.05, l / 2.0]);
                } else {
                    d.line("REBAR", [b / 2.0, 0.05], [b / 2.0, l - 0.05]);
                }
                d.text(
                    "TEXT",
                    [0.0, -0.12 - 0.08 * i as f64],
                    th,
                    &format!("{} ({})", label(m), m.role),
                    false,
                );
            }
        }
        _ => return Err(format!("{} cannot be drawn", e.label())),
    }
    Ok(d.end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, ExecContext, Session};
    use core_bim::Origin;

    #[test]
    fn schedule_and_drawings_of_the_slab_floor() {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let rows = bar_schedule(s.model());
        // B1 (5 m): 3 ϕ12.5 bottom, 3 top, ϕ5 @ 150 → 34 stirrups
        let b1: Vec<_> = rows.iter().filter(|r| r.element == "B1").collect();
        assert_eq!(b1.len(), 3);
        assert_eq!((b1[0].count, b1[0].length), (3, 5.0));
        assert_eq!(b1[2].count, 34);
        assert!((b1[2].length - (2.0 * (0.14 + 0.44) + 0.15)).abs() < 1e-9);
        for name in ["B1", "C1", "S1", "F1"] {
            let e = s
                .model()
                .elements
                .values()
                .find(|e| e.label() == name)
                .unwrap();
            let dxf = detail_dxf(e).unwrap();
            assert!(
                dxf.contains("REBAR") && dxf.trim_end().ends_with("EOF"),
                "{name}"
            );
        }
    }
}
