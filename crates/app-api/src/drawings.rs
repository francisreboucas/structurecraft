//! Detailing: the bar schedule (marks, diameters, counts, lengths, shapes, mass), DXF
//! reinforcement drawings of beams (elevation and section), columns (section), slabs (plan with
//! one representative bar per layer) and footings (plan), and steel shop drawings of members
//! (elevation with the holes of their connections, section) and connection plates. Lengths are net: straight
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
    /// What the bar is: "bottom", "top", "hangers", "stirrups", "longitudinal", "ties", "bottom X"…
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

/// Bars at no more than `spacing` over `length`, both ends included: a length the spacing does
/// not divide takes one more gap, so the spacing as built is never wider than designed (5.60 m
/// at 300 mm → 19 gaps, 20 bars; issue #4). The tolerance keeps a spacing that divides the
/// length exactly from gaining a bar to rounding (12ϕ12.5 is stored as 0.15000000000000002 m,
/// and 3.0 / that is 19.999…; issue #2).
fn count_at(length: f64, spacing: f64) -> u32 {
    (length / spacing - 1e-9).ceil().max(0.0) as u32 + 1
}

fn hooks(d: f64) -> f64 {
    2.0 * (10.0 * d).max(0.075)
}

/// How far a point may stand off another member's axis and still be on it (m).
const ON_AXIS: f64 = 1e-3;

/// Whether `p` lies on the axis of `m` (at an end or along it).
fn on_axis(m: &Element, p: &core_bim::Point3) -> bool {
    let Some(a) = m.axis() else { return false };
    let d = [
        a.end.x - a.start.x,
        a.end.y - a.start.y,
        a.end.z - a.start.z,
    ];
    let w = [p.x - a.start.x, p.y - a.start.y, p.z - a.start.z];
    let ll = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    if ll < 1e-18 {
        return false;
    }
    let t = ((w[0] * d[0] + w[1] * d[1] + w[2] * d[2]) / ll).clamp(0.0, 1.0);
    let q = [w[0] - t * d[0], w[1] - t * d[1], w[2] - t * d[2]];
    (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt() <= ON_AXIS
}

/// The stretch of a concrete member's axis that takes stirrups or ties, as the lengths left out
/// at its start and end (m). A beam's stirrups run over the clear span between the faces of the
/// columns it frames into; a column's ties stop at the faces of the beams framing into its ends
/// when its reinforcement says `ties_through_joint: false`, and otherwise run its whole length
/// (issue #4). Other elements use their whole length.
pub fn transverse_zone(model: &Model, e: &Element) -> (f64, f64) {
    use steel_domain::connection::MemberEnd;
    let (Some(axis), Some(kind)) = (e.axis(), e.member_kind()) else {
        return (0.0, 0.0);
    };
    let supports = match kind {
        MemberKind::Beam => MemberKind::Column,
        MemberKind::Column
            if concrete_domain::reinforcement::column(e).is_some_and(|c| !c.ties_through_joint) =>
        {
            MemberKind::Beam
        }
        _ => return (0.0, 0.0),
    };
    let face = |p: &core_bim::Point3, end: MemberEnd| {
        let Some(f) = crate::parts3d::member_frame(e, end) else {
            return 0.0;
        };
        model
            .elements
            .values()
            .filter(|s| s.id != e.id && s.member_kind() == Some(supports) && on_axis(s, p))
            .map(|s| crate::parts3d::face_offset(Some(s), &f))
            .fold(0.0, f64::max)
    };
    let out = (
        face(&axis.start, MemberEnd::Start),
        face(&axis.end, MemberEnd::End),
    );
    // never more than the member is long
    if out.0 + out.1 > 0.9 * axis.length() {
        return (0.0, 0.0);
    }
    out
}

/// The bars of one element, numbered N1, N2…; stirrups and ties are counted over the
/// element's [`transverse_zone`] in `model`.
pub fn element_bars(model: &Model, e: &Element) -> Vec<BarMark> {
    let (z0, z1) = transverse_zone(model, e);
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
                match r.top {
                    Some(t) => v.push(("straight".into(), "top".into(), t.diameter, t.count, l)),
                    // no top bars by design: two hanger bars hold the stirrups' top corners, at
                    // least as thick as the stirrup (NBR 6118 18.3.3.2, Amendment 1:2026)
                    None => v.push((
                        "straight".into(),
                        "hangers".into(),
                        r.stirrup_diameter,
                        2,
                        l,
                    )),
                }
                let n = count_at(l - z0 - z1, r.stirrup_spacing);
                let per = 2.0 * ((b - 2.0 * r.cover).max(0.0) + (h - 2.0 * r.cover).max(0.0));
                v.push((
                    "stirrup".into(),
                    "stirrups".into(),
                    r.stirrup_diameter,
                    n,
                    per + hooks(r.stirrup_diameter),
                ));
            }
            if *kind == MemberKind::Wall
                && let Some(r) = concrete_domain::wall::reinforcement(e)
            {
                // b is the thickness, h the length; the same mesh on both faces
                let c = r.cover;
                v.push((
                    "straight".into(),
                    "vertical".into(),
                    r.vertical.diameter,
                    2 * count_at(h - 2.0 * c, r.vertical.spacing),
                    l - 2.0 * c,
                ));
                v.push((
                    "straight".into(),
                    "horizontal".into(),
                    r.horizontal.diameter,
                    2 * count_at(l - 2.0 * c, r.horizontal.spacing),
                    h - 2.0 * c,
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
                let n = count_at(l - z0 - z1, c.tie_spacing);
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
                    (count_at(across, l.spacing), along)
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
        ElementKind::StripFooting { axis, b, .. } => {
            if let Some(d) = concrete_domain::strip_footing::design(e)
                && let Some(bl) = d.bars
            {
                let n = count_at(axis.length() - 2.0 * d.cover, bl.spacing);
                v.push((
                    "straight".into(),
                    "across".into(),
                    bl.diameter,
                    n,
                    b - 2.0 * d.cover,
                ));
            }
        }
        ElementKind::Footing { b, l, .. } | ElementKind::PileCap { b, l, .. } => {
            let layers = match &e.kind {
                ElementKind::PileCap { .. } => {
                    let d = concrete_domain::pile_cap::cap_design(e);
                    Some((d.bars_x, d.bars_y, d.cover))
                }
                _ => concrete_domain::footing::design(e).map(|d| (d.bars_x, d.bars_y, d.cover)),
            };
            if let Some((bars_x, bars_y, cover)) = layers {
                for (role, layer, along, across) in [("X", bars_x, *b, *l), ("Y", bars_y, *l, *b)] {
                    if let Some(bl) = layer {
                        let n = count_at(across - 2.0 * cover, bl.spacing);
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
    els.into_iter()
        .flat_map(|e| element_bars(model, e))
        .collect()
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

/// Detail drawing of one element as an R12 ASCII DXF (metres): reinforcement of concrete
/// elements (layers CONCRETE, REBAR, STIRRUPS, TEXT) or the shop drawing of a steel member or
/// connection plate (layers STEEL, HOLES, TEXT).
pub fn detail_dxf(model: &Model, e: &Element) -> Result<String, String> {
    if e.material.family == core_bim::MaterialFamily::Steel {
        return shop_dxf(model, e);
    }
    let bars = element_bars(model, e);
    let (z0, z1) = transverse_zone(model, e);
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
                if let Some(m) = bars.iter().find(|m| m.role == "top" || m.role == "hangers") {
                    let yt = h - r.cover - r.stirrup_diameter - m.diameter / 2.0;
                    d.line("REBAR", [r.cover, yt], [l - r.cover, yt]);
                    d.text("TEXT", [l / 2.0, h + 0.08], th, &label(m), true);
                }
                // the scheduled stirrups, from the face of one support towards the other
                if let Some(m) = bars.iter().find(|m| m.role == "stirrups") {
                    for i in 0..m.count {
                        let x = (z0 + f64::from(i) * r.stirrup_spacing).min(l - z1);
                        d.line("STIRRUPS", [x, r.cover], [x, h - r.cover]);
                    }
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
            if kind.is_vertical()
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
        ElementKind::StripFooting { axis, b, h } => {
            let len = axis.length();
            d.poly("CONCRETE", &[[0.0, 0.0], [len, 0.0], [len, *b], [0.0, *b]]);
            d.text(
                "TEXT",
                [0.0, b + 0.2],
                0.08,
                &format!(
                    "{}  {:.2}x{:.2}x{:.2}  {}",
                    e.label(),
                    len,
                    b,
                    h,
                    e.material.grade
                ),
                false,
            );
            for (i, m) in bars.iter().enumerate() {
                d.line("REBAR", [len / 2.0, 0.05], [len / 2.0, b - 0.05]);
                d.text(
                    "TEXT",
                    [0.0, -0.12 - 0.08 * i as f64],
                    th,
                    &format!("{} ({})", label(m), m.role),
                    false,
                );
            }
        }
        ElementKind::Footing { b, l, h, .. } | ElementKind::PileCap { b, l, h, .. } => {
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

/// A hole as drawn: its centre and its sizes along the drawing's x and y (equal for a round
/// hole).
#[derive(Debug, Clone, Copy, PartialEq)]
struct DrawnHole {
    x: f64,
    y: f64,
    sx: f64,
    sy: f64,
}

impl DrawnHole {
    /// The hole of a bolt of group `g` at (x, y), sized by `code`'s table (RFC 0010); a slot
    /// along the member runs along the drawing's x when `along_x`, else along its y.
    fn of(
        code: steel_domain::holes::HoleCode,
        g: &steel_domain::connection::BoltGroup,
        hole: steel_domain::holes::HoleType,
        (x, y): (f64, f64),
        along_x: bool,
    ) -> DrawnHole {
        use steel_domain::holes::SlotDirection;
        let s = steel_domain::holes::size(code, g.bolt.diameter, &hole);
        let slot_x = match hole.slot() {
            Some(SlotDirection::Across) => !along_x,
            _ => along_x,
        };
        let (sx, sy) = if slot_x {
            (s.length, s.width)
        } else {
            (s.width, s.length)
        };
        DrawnHole { x, y, sx, sy }
    }

    fn draw(&self, d: &mut Dxf) {
        if (self.sx - self.sy).abs() < 1e-9 {
            d.circle("HOLES", [self.x, self.y], self.sx / 2.0);
            return;
        }
        // a slot: two half-circles joined by straight sides
        let (long_x, r) = (self.sx > self.sy, self.sx.min(self.sy) / 2.0);
        let half = (self.sx.max(self.sy) - 2.0 * r) / 2.0;
        let k = 8;
        let mut pts = vec![];
        for (c, from) in [
            (half, -std::f64::consts::FRAC_PI_2),
            (-half, std::f64::consts::FRAC_PI_2),
        ] {
            for i in 0..=k {
                let t = from + i as f64 * std::f64::consts::PI / k as f64;
                let (a, b) = (c + r * t.cos(), r * t.sin());
                pts.push(if long_x {
                    [self.x + a, self.y + b]
                } else {
                    [self.x + b, self.y + a]
                });
            }
        }
        d.poly("HOLES", &pts);
    }

    /// "d22" for a round hole, "22x50" for a slot (mm).
    fn label(&self) -> String {
        if (self.sx - self.sy).abs() < 1e-9 {
            format!("d{:.0}", self.sx * 1000.0)
        } else {
            format!(
                "{:.0}x{:.0}",
                self.sx.min(self.sy) * 1000.0,
                self.sx.max(self.sy) * 1000.0
            )
        }
    }
}

/// Holes the connections at the ends of a steel member punch in it, on its elevation (x along
/// the axis from the start, y up from the bottom), for shear tabs (bolts through the web).
fn member_holes(model: &Model, e: &Element, depth: f64) -> Vec<DrawnHole> {
    use steel_domain::connection::{ConnectionSpec, ConnectionTemplate as T, MemberEnd};
    let code = crate::parts3d::hole_code(model);
    let Some(axis) = e.axis() else { return vec![] };
    let l = axis.length();
    let mut out = vec![];
    for c in model.elements.values() {
        let ElementKind::Connection {
            members, params, ..
        } = &c.kind
        else {
            continue;
        };
        if members.first() != Some(&e.id) {
            continue;
        }
        let Ok(spec) = ConnectionSpec::from_params(params) else {
            continue;
        };
        if let T::ShearTab { bolts, lever, .. } = &spec.template {
            let end = spec.end(axis.start.z, axis.end.z);
            // the bolt line sits `lever` from the support face, i.e. from the member end
            let x0 = lever.unwrap_or(0.05);
            for i in 0..bolts.rows {
                for j in 0..bolts.cols {
                    let y = depth / 2.0 + (i as f64 - (bolts.rows - 1) as f64 / 2.0) * bolts.pitch;
                    let x = x0 + j as f64 * bolts.gauge;
                    let along = if end == MemberEnd::Start { x } else { l - x };
                    out.push(DrawnHole::of(
                        code,
                        bolts,
                        bolts.hole_type(),
                        (along, y),
                        true,
                    ));
                }
            }
        }
    }
    out
}

/// Shop drawing of a steel member that is not an I shape (hollow section or bar): elevation
/// outline and its section beside it (RFC 0003).
fn shop_plain(
    mut d: Dxf,
    e: &Element,
    section: &SectionRef,
    l: f64,
    s: &core_bim::SectionProperties,
) -> String {
    let depth = s.depth;
    d.poly("STEEL", &[[0.0, 0.0], [l, 0.0], [l, depth], [0.0, depth]]);
    let wall = steel_domain::shape::wall_thickness(s);
    if let Some(t) = wall {
        d.line("STEEL", [0.0, t], [l, t]);
        d.line("STEEL", [0.0, depth - t], [l, depth - t]);
    }
    d.text(
        "TEXT",
        [0.0, depth + 0.12],
        0.06,
        &format!(
            "{}  {}  {}  L={:.3} m  {:.1} kg",
            e.label(),
            section,
            e.material.grade,
            l,
            s.area * STEEL_DENSITY * l
        ),
        false,
    );
    let ox = l + 0.4;
    let (w, h) = (s.width, depth);
    match s.shape {
        core_bim::ShapeClass::Chs => {
            d.circle("STEEL", [ox + w / 2.0, h / 2.0], w / 2.0);
            if let Some(t) = wall {
                d.circle("STEEL", [ox + w / 2.0, h / 2.0], w / 2.0 - t);
            }
        }
        core_bim::ShapeClass::Solid if (w - h).abs() < 1e-9 && s.area < 0.8 * w * h => {
            d.circle("STEEL", [ox + w / 2.0, h / 2.0], w / 2.0);
        }
        _ => {
            d.poly("STEEL", &[[ox, 0.0], [ox + w, 0.0], [ox + w, h], [ox, h]]);
            if let Some(t) = wall {
                d.poly(
                    "STEEL",
                    &[
                        [ox + t, t],
                        [ox + w - t, t],
                        [ox + w - t, h - t],
                        [ox + t, h - t],
                    ],
                );
            }
        }
    }
    d.end()
}

/// Shop drawing of a steel member (elevation with holes, section), of a connection's plate or
/// of a plate element (its outline in its own plane).
/// The cuts of a member's connections on its elevation (x along the member from its start,
/// y up from its bottom, clipped to the member): copes, flange cuts and weld access holes,
/// each with its label ("cope 35x90").
fn member_cuts(
    model: &Model,
    e: &Element,
    l: f64,
    depth: f64,
) -> Vec<(f64, f64, f64, f64, String)> {
    use crate::parts3d::CutKind;
    let Some(f) = crate::parts3d::member_frame(e, steel_domain::connection::MemberEnd::Start)
    else {
        return vec![];
    };
    let mut out = vec![];
    for c in model.elements.values() {
        let ElementKind::Connection { members, .. } = &c.kind else {
            continue;
        };
        let Some(index) = members.iter().position(|m| *m == e.id) else {
            continue;
        };
        for cut in crate::parts3d::connection_parts(model, c).cuts {
            if cut.member.is_some_and(|m| m != index) || cut.kind == CutKind::EndCut {
                continue;
            }
            let rel = |p: [f64; 3]| {
                let v = [p[0] - f.o[0], p[1] - f.o[1], p[2] - f.o[2]];
                let dot = |a: [f64; 3]| v[0] * a[0] + v[1] * a[1] + v[2] * a[2];
                (dot(f.u), dot(f.h) + depth / 2.0)
            };
            let pts: Vec<(f64, f64)> = cut.corners.iter().map(|p| rel(*p)).collect();
            let clip = |v: f64, hi: f64| v.clamp(0.0, hi);
            let x0 = clip(pts.iter().map(|p| p.0).fold(f64::MAX, f64::min), l);
            let x1 = clip(pts.iter().map(|p| p.0).fold(f64::MIN, f64::max), l);
            let y0 = clip(pts.iter().map(|p| p.1).fold(f64::MAX, f64::min), depth);
            let y1 = clip(pts.iter().map(|p| p.1).fold(f64::MIN, f64::max), depth);
            if x1 - x0 < 1e-6 || y1 - y0 < 1e-6 {
                continue;
            }
            let name = match cut.kind {
                CutKind::Cope => "cope",
                CutKind::FlangeCut => "flange cut",
                CutKind::AccessHole => "weld access hole",
                CutKind::EndCut => continue,
            };
            let text = format!(
                "{name} {:.0}x{:.0}",
                cut.size.0 * 1000.0,
                cut.size.1 * 1000.0
            );
            out.push((x0, x1, y0, y1, text));
        }
    }
    out
}

/// How a region writes weld symbols (RFC 0010 §9): AWS A2.4 (the leg's size, as American
/// practice and Brazilian steel shops write it) or ISO 2553 (the throat, "a5").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WeldConvention {
    Aws,
    Iso,
}

impl WeldConvention {
    fn of(model: &Model) -> WeldConvention {
        match crate::parts3d::hole_code(model) {
            steel_domain::holes::HoleCode::En1090 => WeldConvention::Iso,
            _ => WeldConvention::Aws,
        }
    }
}

/// A weld symbol with its arrow touching `at` from above and to the right: the reference
/// line, the fillet triangle or the groove's sign below it (arrow side) and above it too for
/// welds on both sides, the size before it (the leg by AWS A2.4, "a" and the throat by ISO
/// 2553), segment length and pitch after it for intermittent welds, a circle for all-round
/// welds and a flag for site welds.
fn weld_symbol(d: &mut Dxf, at: [f64; 2], w: &steel_domain::welds::Weld, conv: WeldConvention) {
    use steel_domain::welds::{GrooveShape, Weld, WeldSides};
    let (sz, th) = (0.02, 0.025);
    let elbow = [at[0] + 0.06, at[1] + 0.06];
    // arrow
    d.line("WELDS", at, elbow);
    d.line("WELDS", at, [at[0] + 0.012, at[1] + 0.004]);
    d.line("WELDS", at, [at[0] + 0.004, at[1] + 0.012]);
    // reference line
    let end = [elbow[0] + 0.2, elbow[1]];
    d.line("WELDS", elbow, end);
    let (x0, y) = (elbow[0] + 0.08, elbow[1]);
    let both = w.sides() == WeldSides::Both;
    let sides: &[f64] = if both { &[-1.0, 1.0] } else { &[-1.0] };
    for &sg in sides {
        match w {
            Weld::Fillet { .. } => {
                d.poly("WELDS", &[[x0, y], [x0, y + sg * sz], [x0 + sz, y]]);
            }
            Weld::FullPenetration { .. } | Weld::PartialPenetration { .. } => {
                let shape = match w {
                    Weld::FullPenetration { prep, .. } => prep.unwrap_or_default().shape,
                    Weld::PartialPenetration { prep, .. } => prep.shape,
                    _ => GrooveShape::SingleBevel,
                };
                match shape {
                    // a bevel: the vertical leg and the slanted one
                    GrooveShape::SingleBevel | GrooveShape::DoubleBevel => {
                        d.line("WELDS", [x0, y], [x0, y + sg * sz]);
                        d.line("WELDS", [x0, y], [x0 + sz, y + sg * sz]);
                    }
                    GrooveShape::SingleV | GrooveShape::DoubleV => {
                        d.line("WELDS", [x0, y], [x0 - sz / 2.0, y + sg * sz]);
                        d.line("WELDS", [x0, y], [x0 + sz / 2.0, y + sg * sz]);
                    }
                    GrooveShape::Square => {
                        d.line("WELDS", [x0 - 0.004, y], [x0 - 0.004, y + sg * sz]);
                        d.line("WELDS", [x0 + 0.004, y], [x0 + 0.004, y + sg * sz]);
                    }
                }
            }
        }
        // the size before the symbol
        let size = match (w, conv) {
            (Weld::Fillet { .. }, WeldConvention::Aws) => {
                w.leg().map(|l| format!("{:.0}", l * 1000.0))
            }
            (Weld::Fillet { throat, .. }, WeldConvention::Iso) => {
                Some(format!("a{:.0}", throat * 1000.0))
            }
            (Weld::PartialPenetration { throat, .. }, _) => {
                Some(format!("({:.0})", throat * 1000.0))
            }
            _ => None,
        };
        let ty = if sg < 0.0 { y - th - 0.004 } else { y + 0.006 };
        if let Some(size) = size {
            d.text("WELDS", [x0 - 0.055, ty], th, &size, false);
        }
        if let Weld::Fillet {
            intermittent: Some(i),
            ..
        } = w
        {
            d.text(
                "WELDS",
                [x0 + sz + 0.01, ty],
                th,
                &format!("{:.0}-{:.0}", i.length * 1000.0, i.pitch * 1000.0),
                false,
            );
        }
    }
    if matches!(w, Weld::Fillet { around: true, .. }) {
        d.circle("WELDS", elbow, 0.008);
    }
    if w.site() {
        // the flag: a staff up from the elbow and a pennant
        let top = [elbow[0], elbow[1] + 0.05];
        d.line("WELDS", elbow, top);
        d.poly(
            "WELDS",
            &[top, [top[0] + 0.03, top[1] - 0.01], [top[0], top[1] - 0.02]],
        );
    }
}

fn shop_dxf(model: &Model, e: &Element) -> Result<String, String> {
    use steel_domain::connection::{ConnectionSpec, ConnectionTemplate as T};
    let mut d = Dxf::begin(&[("STEEL", 7), ("HOLES", 1), ("TEXT", 2), ("WELDS", 3)]);
    let conv = WeldConvention::of(model);
    let th = 0.04;
    match &e.kind {
        ElementKind::Member { axis, section, .. } => {
            let props =
                <crate::resolver::DomainResolver as analysis_engine::PropertyResolver>::resolve(
                    &crate::resolver::DomainResolver,
                    e,
                )?;
            let Some(s) = steel_domain::shape::IShape::from(&props.section) else {
                return Ok(shop_plain(d, e, section, axis.length(), &props.section));
            };
            let l = axis.length();
            let mass = props.section.area * STEEL_DENSITY * l;
            // elevation: outline and flange lines
            d.poly("STEEL", &[[0.0, 0.0], [l, 0.0], [l, s.d], [0.0, s.d]]);
            d.line("STEEL", [0.0, s.tf], [l, s.tf]);
            d.line("STEEL", [0.0, s.d - s.tf], [l, s.d - s.tf]);
            let holes = member_holes(model, e, s.d);
            for h in &holes {
                h.draw(&mut d);
            }
            // copes, flange cuts and weld access holes, outlined and dimensioned
            for (x0, x1, y0, y1, text) in member_cuts(model, e, l, s.d) {
                d.poly("HOLES", &[[x0, y0], [x1, y0], [x1, y1], [x0, y1]]);
                let ty = if y1 >= s.d - 1e-9 { s.d + 0.02 } else { -0.06 };
                d.text("TEXT", [x0, ty], th, &text, false);
            }
            d.text(
                "TEXT",
                [0.0, s.d + 0.12],
                0.06,
                &format!(
                    "{}  {}  {}  L={:.3} m  {:.1} kg",
                    e.label(),
                    section,
                    e.material.grade,
                    l,
                    mass
                ),
                false,
            );
            if !holes.is_empty() {
                d.text(
                    "TEXT",
                    [0.0, -0.1],
                    th,
                    &format!("{} holes {}", holes.len(), holes[0].label()),
                    false,
                );
            }
            // section beside it
            let ox = l + 0.4;
            let (bf, tw, tf, dd) = (s.bf, s.tw, s.tf, s.d);
            d.poly(
                "STEEL",
                &[
                    [ox, 0.0],
                    [ox + bf, 0.0],
                    [ox + bf, tf],
                    [ox + (bf + tw) / 2.0, tf],
                    [ox + (bf + tw) / 2.0, dd - tf],
                    [ox + bf, dd - tf],
                    [ox + bf, dd],
                    [ox, dd],
                    [ox, dd - tf],
                    [ox + (bf - tw) / 2.0, dd - tf],
                    [ox + (bf - tw) / 2.0, tf],
                    [ox, tf],
                ],
            );
        }
        ElementKind::Connection {
            params, members, ..
        } => {
            let spec = ConnectionSpec::from_params(params).map_err(|e| e.to_string())?;
            let of = members
                .first()
                .and_then(|m| model.elements.get(m))
                .map(|m| m.label())
                .unwrap_or_default();
            // each hole at its code's size (RFC 0010); `along_x` says whether the member's axis
            // runs along the drawing's x on this plate (for slots)
            let code = crate::parts3d::hole_code(model);
            let hole = |d: &mut Dxf,
                        g: &steel_domain::connection::BoltGroup,
                        x: f64,
                        y: f64,
                        along_x: bool| {
                DrawnHole::of(code, g, g.hole_type(), (x, y), along_x).draw(d)
            };
            let (w, h, t) = match &spec.template {
                T::ShearTab {
                    plate_thickness,
                    plate_height,
                    bolts,
                    lever,
                    edge,
                    weld,
                } => {
                    // the layout's hole (positions and edges), as the plate is sized
                    let d0 = bolts.bolt.diameter + 0.002;
                    let lever = lever.unwrap_or(0.05);
                    let edge = edge.unwrap_or(1.5 * d0);
                    let w = lever + (bolts.cols - 1) as f64 * bolts.gauge + edge;
                    for i in 0..bolts.rows {
                        for j in 0..bolts.cols {
                            let y = plate_height / 2.0
                                + (i as f64 - (bolts.rows - 1) as f64 / 2.0) * bolts.pitch;
                            hole(&mut d, bolts, lever + j as f64 * bolts.gauge, y, true);
                        }
                    }
                    d.text(
                        "TEXT",
                        [0.0, -0.08],
                        th,
                        "weld to the support along this edge",
                        false,
                    );
                    weld_symbol(&mut d, [0.0, plate_height * 0.75], weld, conv);
                    (w, *plate_height, *plate_thickness)
                }
                T::EndPlate {
                    plate_thickness,
                    bolts,
                    edge,
                    weld,
                } => {
                    // the layout's hole (edges), as the plate is sized
                    let d0 = bolts.bolt.diameter + 0.002;
                    let e1 = edge.unwrap_or(1.5 * d0);
                    let w = (bolts.cols - 1) as f64 * bolts.gauge + 2.0 * e1;
                    let h = (bolts.rows - 1) as f64 * bolts.pitch + 2.0 * e1;
                    for i in 0..bolts.rows {
                        for j in 0..bolts.cols {
                            hole(
                                &mut d,
                                bolts,
                                e1 + j as f64 * bolts.gauge,
                                e1 + i as f64 * bolts.pitch,
                                false,
                            );
                        }
                    }
                    // the beam welded to the plate in its middle
                    weld_symbol(&mut d, [w / 2.0, h / 2.0], weld, conv);
                    (w, h, *plate_thickness)
                }
                T::BasePlate {
                    plate_thickness,
                    b,
                    l,
                    anchors,
                    stiffeners,
                    ..
                } => {
                    let kind = crate::parts3d::anchor_hole(anchors);
                    for i in 0..anchors.rows {
                        for j in 0..anchors.cols {
                            let x = b / 2.0
                                + (j as f64 - (anchors.cols - 1) as f64 / 2.0) * anchors.gauge;
                            let y = l / 2.0
                                + (i as f64 - (anchors.rows - 1) as f64 / 2.0) * anchors.pitch;
                            DrawnHole::of(code, anchors, kind, (x, y), false).draw(&mut d);
                        }
                    }
                    // the column welded all round (5 mm throat), and the stiffeners' welds
                    let around = steel_domain::welds::Weld::Fillet {
                        throat: 0.005,
                        length: *b,
                        sides: None,
                        around: true,
                        intermittent: None,
                        site: false,
                    };
                    weld_symbol(&mut d, [b / 2.0, l / 2.0], &around, conv);
                    if let Some(st) = stiffeners {
                        weld_symbol(&mut d, [b / 2.0, l * 0.9], &st.weld, conv);
                    }
                    (*b, *l, *plate_thickness)
                }
                T::AnchorPlate {
                    plate_thickness,
                    b,
                    l,
                    anchors,
                    ..
                } => {
                    // anchor bars or studs are welded on, so the plate has no holes: mark them
                    let r = anchors.bolt.diameter / 2.0;
                    for i in 0..anchors.rows {
                        for j in 0..anchors.cols {
                            let x = b / 2.0
                                + (j as f64 - (anchors.cols - 1) as f64 / 2.0) * anchors.gauge;
                            let y = l / 2.0
                                + (i as f64 - (anchors.rows - 1) as f64 / 2.0) * anchors.pitch;
                            d.line("TEXT", [x - r, y], [x + r, y]);
                            d.line("TEXT", [x, y - r], [x, y + r]);
                        }
                    }
                    d.text(
                        "TEXT",
                        [0.0, -0.08],
                        th,
                        "anchors welded to the back face",
                        false,
                    );
                    (*b, *l, *plate_thickness)
                }
                // an angle drawn flat, as the developed strip: the web leg's bolt rows on the
                // left half, the outstanding leg's on the right
                T::ClipAngle {
                    angle_leg,
                    angle_thickness,
                    angle_length,
                    bolts,
                    ..
                }
                | T::SeatAngle {
                    angle_leg,
                    angle_thickness,
                    angle_length,
                    bolts,
                    ..
                } => {
                    let w = 2.0 * angle_leg - angle_thickness;
                    let clip = matches!(spec.template, T::ClipAngle { .. });
                    for i in 0..bolts.rows {
                        if clip {
                            let y = angle_length / 2.0
                                + (i as f64 - (bolts.rows - 1) as f64 / 2.0) * bolts.pitch;
                            hole(&mut d, bolts, angle_leg * 0.6, y, true);
                            hole(&mut d, bolts, w - angle_leg * 0.5, y, false);
                        } else {
                            // the vertical leg: columns across the seat, rows down the leg
                            let x = w - angle_leg * 0.5 - i as f64 * bolts.pitch;
                            for j in 0..bolts.cols {
                                let y = angle_length / 2.0
                                    + (j as f64 - (bolts.cols - 1) as f64 / 2.0) * bolts.gauge;
                                hole(&mut d, bolts, x, y, true);
                            }
                        }
                    }
                    d.line("TEXT", [*angle_leg, 0.0], [*angle_leg, *angle_length]);
                    d.text(
                        "TEXT",
                        [0.0, -0.08],
                        th,
                        if clip {
                            "2 angles, bend on the line"
                        } else {
                            "seat angle, bend on the line"
                        },
                        false,
                    );
                    (w, *angle_length, *angle_thickness)
                }
                T::GussetPlate {
                    plate_thickness,
                    b,
                    l,
                    bolts,
                    weld,
                    ..
                } => {
                    // bolts along the brace, from the free end of the plate
                    let d0 = bolts.bolt.diameter + 0.002;
                    for i in 0..bolts.rows {
                        for j in 0..bolts.cols {
                            let x =
                                b / 2.0 + (j as f64 - (bolts.cols - 1) as f64 / 2.0) * bolts.gauge;
                            let y = l - 1.5 * d0 - i as f64 * bolts.pitch;
                            hole(&mut d, bolts, x, y, false);
                        }
                    }
                    d.text(
                        "TEXT",
                        [0.0, -0.08],
                        th,
                        "weld to the joint along this edge",
                        false,
                    );
                    weld_symbol(&mut d, [b * 0.25, 0.0], weld, conv);
                    (*b, *l, *plate_thickness)
                }
                T::RodEnd {
                    plate_thickness,
                    b,
                    l,
                    bolts,
                    weld,
                    ..
                } => {
                    hole(&mut d, bolts, b / 2.0, l / 2.0, false);
                    weld_symbol(&mut d, [b * 0.25, 0.0], weld, conv);
                    (*b, *l, *plate_thickness)
                }
                // the outer flange plate, with the bolts of both sides of the joint
                T::BoltedSplice {
                    flange_plate_thickness,
                    flange_plate_length,
                    inner_plates,
                    flange_bolts: g,
                    gap,
                    ..
                } => {
                    let [_, w, _] = spec.template.plate_size();
                    let d0 = g.bolt.diameter + 0.002;
                    let mid = flange_plate_length / 2.0;
                    let first =
                        gap.unwrap_or(steel_domain::connection::SPLICE_GAP) / 2.0 + 1.5 * d0;
                    for side in [-1.0, 1.0] {
                        for i in 0..g.rows {
                            for j in 0..g.cols {
                                let x = w / 2.0 + (j as f64 - (g.cols - 1) as f64 / 2.0) * g.gauge;
                                let y = mid + side * (first + i as f64 * g.pitch);
                                hole(&mut d, g, x, y, false);
                            }
                        }
                    }
                    d.line("TEXT", [0.0, mid], [w, mid]);
                    d.text(
                        "TEXT",
                        [0.0, -0.08],
                        th,
                        if *inner_plates {
                            "2 outer + 4 inner flange plates, 2 web plates"
                        } else {
                            "2 outer flange plates, 2 web plates"
                        },
                        false,
                    );
                    (w, *flange_plate_length, *flange_plate_thickness)
                }
                T::WeldedSplice { .. } => {
                    return Err(format!("{} is welded through and has no plate", e.label()));
                }
            };
            d.poly("STEEL", &[[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]]);
            d.text(
                "TEXT",
                [0.0, h + 0.06],
                th,
                &format!(
                    "{} ({})  {} {:.0}x{:.0}x{:.0}  {}  {:.1} kg",
                    crate::bom::plate_name(model, t),
                    e.label(),
                    of,
                    t * 1000.0,
                    w * 1000.0,
                    h * 1000.0,
                    e.material.grade,
                    w * h * t * STEEL_DENSITY
                ),
                false,
            );
        }
        ElementKind::Plate { outline, thickness } if outline.len() >= 3 => {
            // the outline in the plate's plane: x along the first edge, y across it
            let p = |q: &core_bim::Point3| [q.x, q.y, q.z];
            let o = p(&outline[0]);
            let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
            let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            let norm = |a: [f64; 3]| {
                let l = dot(a, a).sqrt().max(1e-12);
                [a[0] / l, a[1] / l, a[2] / l]
            };
            let mut n = [0.0; 3];
            for i in 0..outline.len() {
                let (a, b) = (p(&outline[i]), p(&outline[(i + 1) % outline.len()]));
                n[0] += (a[1] - b[1]) * (a[2] + b[2]);
                n[1] += (a[2] - b[2]) * (a[0] + b[0]);
                n[2] += (a[0] - b[0]) * (a[1] + b[1]);
            }
            let area = dot(n, n).sqrt() / 2.0;
            let n = norm(n);
            let u = norm(sub(p(&outline[1]), o));
            let v = [
                n[1] * u[2] - n[2] * u[1],
                n[2] * u[0] - n[0] * u[2],
                n[0] * u[1] - n[1] * u[0],
            ];
            let pts: Vec<[f64; 2]> = outline
                .iter()
                .map(|q| {
                    let r = sub(p(q), o);
                    [dot(r, u), dot(r, v)]
                })
                .collect();
            let top = pts.iter().map(|q| q[1]).fold(f64::MIN, f64::max);
            d.poly("STEEL", &pts);
            d.text(
                "TEXT",
                [0.0, top + 0.06],
                th,
                &format!(
                    "{}  {}  {}  {:.3} m²  {:.1} kg",
                    e.label(),
                    crate::bom::plate_name(model, *thickness),
                    e.material.grade,
                    area,
                    area * thickness * STEEL_DENSITY
                ),
                false,
            );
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
        // B1 (5 m between the axes of 25×40 columns, 4.75 m clear): 3 ϕ12.5 bottom, 3 top,
        // ϕ5 @ 150 → 33 stirrups
        let b1: Vec<_> = rows.iter().filter(|r| r.element == "B1").collect();
        assert_eq!(b1.len(), 3);
        assert_eq!((b1[0].count, b1[0].length), (3, 5.0));
        assert_eq!(b1[2].count, 33);
        assert!((b1[2].length - (2.0 * (0.14 + 0.44) + 0.15)).abs() < 1e-9);
        for name in ["B1", "C1", "S1", "F1"] {
            let e = s
                .model()
                .elements
                .values()
                .find(|e| e.label() == name)
                .unwrap();
            let dxf = detail_dxf(s.model(), e).unwrap();
            assert!(
                dxf.contains("REBAR") && dxf.trim_end().ends_with("EOF"),
                "{name}"
            );
        }
    }

    #[test]
    fn spacing_that_divides_the_length_keeps_its_last_bar() {
        // ties at 12ϕ12.5 over a 3 m column: 3.0 / 0.15 + 1 = 21, not 20
        assert_eq!(count_at(3.0, 12.0 * 0.0125), 21);
        assert_eq!(count_at(6.0, 0.30), 21);
        assert_eq!(count_at(5.0, 0.15), 35);
        assert_eq!(count_at(5.6, 0.30), 20);
        assert_eq!(count_at(2.5, 0.15), 18);
        assert_eq!(count_at(0.0, 0.15), 1);
    }

    /// The portal of issues #1 and #4: columns 20×40 turned 90° (40 cm in the frame's plane),
    /// beam 20×50, 6.00 m axis to axis, storey 3.00 m; the columns' reinforcement is `column`.
    fn portal(column: &serde_json::Value) -> Session {
        let mut s = Session::new("t", "en-US");
        let member = |kind: &str, name: &str, a: [f64; 3], b: [f64; 3], h: f64| {
            serde_json::json!({
                "op": "create_member", "kind": kind, "start": a, "end": b, "material": "C30",
                "section": { "type": "rectangular", "b": 0.20, "h": h }, "name": name,
                "rotation": if kind == "column" { 90.0 } else { 0.0 }
            })
        };
        let mut cmds = vec![
            member("column", "P1", [0.0, 0.0, 0.0], [0.0, 0.0, 3.0], 0.40),
            member("column", "P2", [6.0, 0.0, 0.0], [6.0, 0.0, 3.0], 0.40),
            member("beam", "V1", [0.0, 0.0, 3.0], [6.0, 0.0, 3.0], 0.50),
            serde_json::json!({
                "op": "set_extension", "element": "V1", "key": "concrete.reinforcement",
                "value": { "bottom": { "count": 3, "diameter": 0.0125 },
                           "stirrup_diameter": 0.0063, "stirrup_spacing": 0.30, "cover": 0.03 }
            }),
        ];
        for p in ["P1", "P2"] {
            cmds.push(serde_json::json!({
                "op": "set_extension", "element": p,
                "key": "concrete.column_reinforcement", "value": column
            }));
        }
        let cmds: Vec<Command> = serde_json::from_value(serde_json::Value::Array(cmds)).unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        s
    }

    fn scheduled(s: &Session, element: &str, role: &str) -> u32 {
        bar_schedule(s.model())
            .into_iter()
            .find(|r| r.element == element && r.role == role)
            .unwrap()
            .count
    }

    /// Issue #4: beam stirrups over the clear span between the columns' faces
    /// (6.00 − 2 × 0.20 = 5.60 m → 20); column ties through the joint by default
    /// (3.00 / 0.15 + 1 = 21) or, on request, up to the beam's soffit (3.00 − 0.25 = 2.75 m →
    /// 20: the beam's axis is its centroid, so half its depth lies below the node).
    #[test]
    fn stirrups_stop_at_the_column_faces_and_ties_at_the_beam_on_request() {
        let mut ties = serde_json::json!({
            "bars": { "count": 4, "diameter": 0.0125 },
            "tie_diameter": 0.005, "tie_spacing": 0.15, "cover": 0.03
        });
        let s = portal(&ties);
        assert_eq!(scheduled(&s, "V1", "stirrups"), 20);
        assert_eq!(scheduled(&s, "P1", "ties"), 21);
        let m = s.model();
        let v1 = m.elements.values().find(|e| e.label() == "V1").unwrap();
        let (z0, z1) = transverse_zone(m, v1);
        assert!((z0 - 0.20).abs() < 1e-9 && (z1 - 0.20).abs() < 1e-9);
        assert!(detail_dxf(m, v1).is_ok());

        ties["ties_through_joint"] = serde_json::json!(false);
        let s = portal(&ties);
        assert_eq!(scheduled(&s, "V1", "stirrups"), 20);
        assert_eq!(scheduled(&s, "P1", "ties"), 20);
        assert_eq!(scheduled(&s, "P2", "ties"), 20);
        // the option survives a round trip, and the default is not written out
        let p1 = s
            .model()
            .elements
            .values()
            .find(|e| e.label() == "P1")
            .unwrap();
        let c = concrete_domain::reinforcement::column(p1).unwrap();
        assert!(!c.ties_through_joint);
        let back = serde_json::to_value(concrete_domain::reinforcement::ColumnReinforcement {
            ties_through_joint: true,
            ..c
        })
        .unwrap();
        assert!(back.get("ties_through_joint").is_none());
    }

    /// A beam without top bars by design gets two hanger bars of the stirrup's diameter in its
    /// stirrups' top corners (NBR 6118 18.3.3.2, Amendment 1:2026); with top bars, none.
    #[test]
    fn beams_without_top_bars_get_hangers() {
        let mut s = Session::new("t", "en-US");
        let mut cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap();
        cmds.push(
            serde_json::from_value(serde_json::json!({
                "op": "set_extension", "element": "B1", "key": "concrete.reinforcement",
                "value": { "bottom": { "count": 3, "diameter": 0.0125 },
                           "stirrup_diameter": 0.0063, "stirrup_spacing": 0.15, "cover": 0.03 }
            }))
            .unwrap(),
        );
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let rows = bar_schedule(s.model());
        let b1: Vec<_> = rows.iter().filter(|r| r.element == "B1").collect();
        let hangers = b1.iter().find(|r| r.role == "hangers").unwrap();
        assert_eq!((hangers.count, hangers.diameter), (2, 0.0063));
        assert!(!b1.iter().any(|r| r.role == "top"));
        // the example's other beams keep their top bars and get no hangers
        assert!(
            rows.iter()
                .filter(|r| r.element != "B1")
                .all(|r| r.role != "hangers")
        );
    }

    /// A slot is drawn along the member's axis on the plate (x or y as the plate is drawn), or
    /// across it, and labelled width × length.
    #[test]
    fn slots_follow_the_member_on_the_drawing() {
        use steel_domain::connection::{BoltGroup, BoltSpec};
        use steel_domain::holes::{HoleCode, HoleType, SlotDirection};
        let g = BoltGroup {
            bolt: BoltSpec::new("ASTM A325", 0.02),
            rows: 1,
            cols: 1,
            pitch: 0.0,
            gauge: 0.0,
            hole: None,
            head: None,
        };
        let slot = |direction| HoleType::LongSlot { direction };
        let h = DrawnHole::of(
            HoleCode::Nbr8800,
            &g,
            slot(SlotDirection::Along),
            (0.0, 0.0),
            true,
        );
        assert!((h.sx - 0.05).abs() < 1e-12 && (h.sy - 0.0215).abs() < 1e-12);
        assert_eq!(h.label(), "22x50");
        let h = DrawnHole::of(
            HoleCode::Nbr8800,
            &g,
            slot(SlotDirection::Along),
            (0.0, 0.0),
            false,
        );
        assert!((h.sy - 0.05).abs() < 1e-12);
        let h = DrawnHole::of(
            HoleCode::Nbr8800,
            &g,
            slot(SlotDirection::Across),
            (0.0, 0.0),
            true,
        );
        assert!((h.sy - 0.05).abs() < 1e-12);
        let round = DrawnHole::of(HoleCode::Nbr8800, &g, HoleType::Standard, (0.0, 0.0), true);
        assert_eq!(round.label(), "d22");
        // the slot's outline: two half-circles of 8 sides and two straight sides, no circle
        let mut d = Dxf::begin(&[("HOLES", 1)]);
        h.draw(&mut d);
        let text = d.end();
        assert!(!text.contains("CIRCLE"));
        assert_eq!(text.lines().filter(|l| l.trim() == "LINE").count(), 18);
    }

    /// Shop drawings of the example frame's steel beam (holes from its shear tab) and plates.
    #[test]
    fn steel_shop_drawings() {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let m = s.model();
        let sb1 = m.elements.values().find(|e| e.label() == "SB1").unwrap();
        // CN1 is a 3-bolt shear tab at SB1's end: three holes 50 mm from that end
        let holes = member_holes(m, sb1, 0.257);
        assert_eq!(holes.len(), 3);
        assert!(holes.iter().all(|h| (h.x - (6.0 - 0.05)).abs() < 1e-9));
        // at the code's size: the example is Brazilian, NBR 8800's d + 1.5 mm
        let cn1 = m.elements.values().find(|e| e.label() == "CN1").unwrap();
        let d = match &cn1.kind {
            ElementKind::Connection { params, .. } => {
                steel_domain::connection::ConnectionSpec::from_params(params)
                    .unwrap()
                    .template
                    .bolts()
                    .unwrap()
                    .bolt
                    .diameter
            }
            _ => unreachable!(),
        };
        assert!(
            holes
                .iter()
                .all(|h| (h.sx - (d + 0.0015)).abs() < 1e-9 && h.sx == h.sy)
        );
        for name in ["SB1", "SC1", "CN1", "CN2", "BP1"] {
            let e = m.elements.values().find(|e| e.label() == name).unwrap();
            let dxf = detail_dxf(m, e).unwrap();
            assert!(
                dxf.contains("STEEL") && dxf.trim_end().ends_with("EOF"),
                "{name}"
            );
        }
        // RFC 0010 §9: the shear tab's weld symbol, by AWS A2.4 in Brazil (the leg, 7 mm for
        // a 5 mm throat), and the base plate's all-round weld
        let cn1 = detail_dxf(m, cn1).unwrap();
        assert!(cn1.contains("WELDS"));
        let texts: Vec<&str> = cn1.lines().map(str::trim).collect();
        assert!(texts.contains(&"7"), "the leg as the size");
        let bp1 = m.elements.values().find(|e| e.label() == "BP1").unwrap();
        let bp1 = detail_dxf(m, bp1).unwrap();
        assert!(bp1.contains("CIRCLE") && bp1.contains("WELDS"));
    }
}
