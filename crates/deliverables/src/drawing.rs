//! A drawing as plain shapes on named layers (RFC 0017 §5): what every drawing of the project
//! is made of, whatever writes it. The DXF writer is here; the PDF one is [`crate::pdf`], and
//! the desktop app paints the same shapes. Views and details are in metres; a sheet is a
//! drawing in millimetres of paper that contains them, moved, scaled and clipped.

use std::fmt::Write;

pub use core_bim::annotation::TextAlign;

type P = [f64; 2];
/// Lower left and upper right corners.
pub type Rect = [P; 2];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layer {
    pub name: &'static str,
    /// AutoCAD colour index.
    pub color: i32,
    /// Dash-dot, as axes are.
    pub dashed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub text: String,
    pub at: P,
    /// Height of the capitals.
    pub height: f64,
    /// Degrees, counter-clockwise.
    pub rotation: f64,
    pub align: TextAlign,
    pub bold: bool,
    /// Width factor: 1, or less for a text narrowed to fit.
    pub narrow: f64,
}

impl Text {
    /// The corners of its box, as the PDF and the screen draw it.
    pub fn corners(&self) -> [P; 4] {
        let w = crate::fonts::width(&self.text, self.height, self.bold) * self.narrow;
        let h = self.height;
        let (x, y) = match self.align {
            TextAlign::LowerLeft => (0.0, 0.0),
            TextAlign::LowerCentre => (-w / 2.0, 0.0),
            TextAlign::LowerRight => (-w, 0.0),
            TextAlign::Centre => (-w / 2.0, -h / 2.0),
        };
        let (s, c) = self.rotation.to_radians().sin_cos();
        [[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
            .map(|[u, v]| [self.at[0] + u * c - v * s, self.at[1] + u * s + v * c])
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Line(P, P),
    Polyline {
        points: Vec<P>,
        closed: bool,
    },
    Circle {
        centre: P,
        radius: f64,
    },
    /// Counter-clockwise from `start` to `end` (degrees).
    Arc {
        centre: P,
        radius: f64,
        start: f64,
        end: f64,
    },
    /// A filled simple polygon.
    Fill(Vec<P>),
    Text(Text),
    /// An image of the project, by name, with its lower left corner at `at`.
    Image {
        name: String,
        at: P,
        size: P,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub layer: &'static str,
    pub shape: Shape,
}

/// Units of a drawing, as its DXF declares them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Units {
    Metres,
    /// Of paper, at 1:1.
    Millimetres,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawing {
    pub layers: Vec<Layer>,
    pub items: Vec<Item>,
}

impl Drawing {
    /// An empty drawing with these layers (name, colour).
    pub fn new(layers: &[(&'static str, i32)]) -> Drawing {
        Drawing {
            layers: layers
                .iter()
                .map(|&(name, color)| Layer {
                    name,
                    color,
                    dashed: false,
                })
                .collect(),
            items: vec![],
        }
    }

    pub fn push(&mut self, layer: &'static str, shape: Shape) {
        self.items.push(Item { layer, shape });
    }
    pub fn line(&mut self, layer: &'static str, a: P, b: P) {
        self.push(layer, Shape::Line(a, b));
    }
    /// A closed polygon.
    pub fn poly(&mut self, layer: &'static str, pts: &[P]) {
        self.push(
            layer,
            Shape::Polyline {
                points: pts.to_vec(),
                closed: true,
            },
        );
    }
    pub fn polyline(&mut self, layer: &'static str, pts: &[P]) {
        self.push(
            layer,
            Shape::Polyline {
                points: pts.to_vec(),
                closed: false,
            },
        );
    }
    pub fn rect(&mut self, layer: &'static str, [a, b]: Rect) {
        self.poly(layer, &[a, [b[0], a[1]], b, [a[0], b[1]]]);
    }
    pub fn circle(&mut self, layer: &'static str, centre: P, radius: f64) {
        self.push(layer, Shape::Circle { centre, radius });
    }
    pub fn text(&mut self, layer: &'static str, at: P, height: f64, s: &str, centered: bool) {
        let align = if centered {
            TextAlign::Centre
        } else {
            TextAlign::LowerLeft
        };
        self.text_at(layer, at, height, s, 0.0, align);
    }
    /// A text turned by `rotation` (degrees, counter-clockwise) about its point.
    pub fn text_at(
        &mut self,
        layer: &'static str,
        at: P,
        height: f64,
        s: &str,
        rotation: f64,
        align: TextAlign,
    ) {
        self.push(
            layer,
            Shape::Text(Text {
                text: s.to_string(),
                at,
                height,
                rotation,
                align,
                bold: false,
                narrow: 1.0,
            }),
        );
    }

    /// The box round everything drawn; `None` when nothing is.
    pub fn bounds(&self) -> Option<Rect> {
        let mut b: Option<Rect> = None;
        let mut add = |p: P| {
            let r = b.get_or_insert([p, p]);
            for k in 0..2 {
                r[0][k] = r[0][k].min(p[k]);
                r[1][k] = r[1][k].max(p[k]);
            }
        };
        for i in &self.items {
            match &i.shape {
                Shape::Line(a, b) => [*a, *b].into_iter().for_each(&mut add),
                Shape::Polyline { points, .. } | Shape::Fill(points) => {
                    points.iter().copied().for_each(&mut add)
                }
                Shape::Circle { centre: c, radius }
                | Shape::Arc {
                    centre: c, radius, ..
                } => {
                    add([c[0] - radius, c[1] - radius]);
                    add([c[0] + radius, c[1] + radius]);
                }
                Shape::Text(t) => t.corners().into_iter().for_each(&mut add),
                Shape::Image { at, size, .. } => {
                    add(*at);
                    add([at[0] + size[0], at[1] + size[1]]);
                }
            }
        }
        b
    }

    /// Everything multiplied by `k` about the origin and then moved by `by`.
    pub fn placed(mut self, k: f64, by: P) -> Drawing {
        let f = |p: &mut P| *p = [p[0] * k + by[0], p[1] * k + by[1]];
        for i in &mut self.items {
            match &mut i.shape {
                Shape::Line(a, b) => {
                    f(a);
                    f(b);
                }
                Shape::Polyline { points, .. } | Shape::Fill(points) => {
                    points.iter_mut().for_each(f)
                }
                Shape::Circle { centre, radius } | Shape::Arc { centre, radius, .. } => {
                    f(centre);
                    *radius *= k;
                }
                Shape::Text(t) => {
                    f(&mut t.at);
                    t.height *= k;
                }
                Shape::Image { at, size, .. } => {
                    f(at);
                    *size = [size[0] * k, size[1] * k];
                }
            }
        }
        self
    }

    /// Adds another drawing over this one, with the layers it brings.
    pub fn append(&mut self, other: Drawing) {
        for l in other.layers {
            if !self.layers.iter().any(|m| m.name == l.name) {
                self.layers.push(l);
            }
        }
        self.items.extend(other.items);
    }

    /// What lies within `r`: lines are cut at its edges, and a text stays when its box's
    /// middle is inside.
    pub fn clipped(self, r: Rect) -> Drawing {
        let mut out = Drawing {
            layers: self.layers,
            items: vec![],
        };
        let inside = |p: P| (0..2).all(|k| p[k] >= r[0][k] && p[k] <= r[1][k]);
        for i in self.items {
            let layer = i.layer;
            let mut chain = |pts: &[P]| {
                for w in pts.windows(2) {
                    if let Some((a, b)) = clip_line(w[0], w[1], r) {
                        out.line(layer, a, b);
                    }
                }
            };
            match i.shape {
                Shape::Line(a, b) => chain(&[a, b]),
                Shape::Polyline { mut points, closed } => {
                    if points.iter().all(|p| inside(*p)) {
                        out.push(layer, Shape::Polyline { points, closed });
                    } else {
                        if closed && let Some(first) = points.first().copied() {
                            points.push(first);
                        }
                        chain(&points);
                    }
                }
                Shape::Circle { centre, radius } => {
                    let box_in = inside([centre[0] - radius, centre[1] - radius])
                        && inside([centre[0] + radius, centre[1] + radius]);
                    if box_in {
                        out.circle(layer, centre, radius);
                    } else {
                        chain(&arc_points(centre, radius, 0.0, 360.0));
                    }
                }
                Shape::Arc {
                    centre,
                    radius,
                    start,
                    end,
                } => chain(&arc_points(centre, radius, start, end)),
                Shape::Fill(points) => {
                    let p = clip_polygon(points, r);
                    if p.len() > 2 {
                        out.push(layer, Shape::Fill(p));
                    }
                }
                Shape::Text(t) => {
                    let c = t.corners();
                    if inside([(c[0][0] + c[2][0]) / 2.0, (c[0][1] + c[2][1]) / 2.0]) {
                        out.push(layer, Shape::Text(t));
                    }
                }
                Shape::Image { name, at, size } => {
                    if inside([at[0] + size[0] / 2.0, at[1] + size[1] / 2.0]) {
                        out.push(layer, Shape::Image { name, at, size });
                    }
                }
            }
        }
        out
    }

    pub fn layer(&self, name: &str) -> Option<&Layer> {
        self.layers.iter().find(|l| l.name == name)
    }

    /// The drawing as an AutoCAD R12 ASCII DXF. Fills are written as their outline and images
    /// are left out, since R12 has neither.
    pub fn dxf(&self, units: Units) -> String {
        let mut d = Dxf { out: String::new() };
        d.pair(0, "SECTION");
        d.pair(2, "HEADER");
        d.pair(9, "$ACADVER");
        d.pair(1, "AC1009");
        d.pair(9, "$INSUNITS");
        let (code, dash): (i32, &[f64]) = match units {
            Units::Metres => (6, &[0.8, -0.2, 0.0, -0.2]),
            Units::Millimetres => (4, &[8.0, -2.0, 0.0, -2.0]),
        };
        d.pair(70, code);
        d.pair(0, "ENDSEC");
        d.pair(0, "SECTION");
        d.pair(2, "TABLES");
        // line types used by the layers
        let dashed = self.layers.iter().any(|l| l.dashed);
        d.pair(0, "TABLE");
        d.pair(2, "LTYPE");
        d.pair(70, 1 + i32::from(dashed));
        let mut types: Vec<(&str, &str, &[f64])> = vec![("CONTINUOUS", "Solid line", &[])];
        if dashed {
            types.push(("DASHDOT", "Dash dot __ . __ .", dash));
        }
        for (name, desc, dashes) in types {
            d.pair(0, "LTYPE");
            d.pair(2, name);
            d.pair(70, 0);
            d.pair(3, desc);
            d.pair(72, 65);
            d.pair(73, dashes.len());
            // the files with dashes have always had -0 here, which is what an empty sum gives
            let start = if dashed { -0.0 } else { 0.0 };
            d.pair(40, dashes.iter().fold(start, |s, x: &f64| s + x.abs()));
            for x in dashes {
                d.pair(49, x);
            }
        }
        d.pair(0, "ENDTAB");
        d.pair(0, "TABLE");
        d.pair(2, "LAYER");
        d.pair(70, self.layers.len());
        for l in &self.layers {
            d.pair(0, "LAYER");
            d.pair(2, l.name);
            d.pair(70, 0);
            d.pair(62, l.color);
            d.pair(6, if l.dashed { "DASHDOT" } else { "CONTINUOUS" });
        }
        d.pair(0, "ENDTAB");
        d.pair(0, "ENDSEC");
        d.pair(0, "SECTION");
        d.pair(2, "ENTITIES");
        for i in &self.items {
            d.shape(i.layer, &i.shape);
        }
        d.pair(0, "ENDSEC");
        d.pair(0, "EOF");
        d.out
    }
}

/// The points of an arc (degrees, counter-clockwise), close enough for any scale.
pub fn arc_points(c: P, radius: f64, start: f64, end: f64) -> Vec<P> {
    let sweep = if end > start {
        end - start
    } else {
        end - start + 360.0
    };
    let n = (sweep / 7.5).ceil().max(1.0) as usize;
    (0..=n)
        .map(|i| {
            let (s, k) = (start + sweep * i as f64 / n as f64).to_radians().sin_cos();
            [c[0] + radius * k, c[1] + radius * s]
        })
        .collect()
}

/// The stretch of a line within a rectangle (Liang–Barsky).
fn clip_line(a: P, b: P, r: Rect) -> Option<(P, P)> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for k in 0..2 {
        for (p, q) in [(-d[k], a[k] - r[0][k]), (d[k], r[1][k] - a[k])] {
            if p == 0.0 {
                if q < 0.0 {
                    return None;
                }
            } else if p < 0.0 {
                t0 = t0.max(q / p);
            } else {
                t1 = t1.min(q / p);
            }
        }
    }
    let at = |t: f64| [a[0] + d[0] * t, a[1] + d[1] * t];
    // a whole line keeps its ends exactly
    let (p, q) = (
        if t0 == 0.0 { a } else { at(t0) },
        if t1 == 1.0 { b } else { at(t1) },
    );
    (t0 <= t1).then_some((p, q))
}

/// A polygon cut by a rectangle (Sutherland–Hodgman).
fn clip_polygon(mut pts: Vec<P>, r: Rect) -> Vec<P> {
    for k in 0..2 {
        for (limit, keep_above) in [(r[0][k], true), (r[1][k], false)] {
            let keep = |p: P| (p[k] >= limit) == keep_above || p[k] == limit;
            let mut out = vec![];
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                if keep(a) {
                    out.push(a);
                }
                if keep(a) != keep(b) {
                    let t = (limit - a[k]) / (b[k] - a[k]);
                    out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
                }
            }
            pts = out;
        }
    }
    pts
}

struct Dxf {
    out: String,
}

impl Dxf {
    fn pair(&mut self, code: i32, v: impl std::fmt::Display) {
        let _ = writeln!(self.out, "{code}\n{v}");
    }
    fn line(&mut self, layer: &str, a: P, b: P) {
        self.pair(0, "LINE");
        self.pair(8, layer);
        self.pair(10, a[0]);
        self.pair(20, a[1]);
        self.pair(30, 0.0);
        self.pair(11, b[0]);
        self.pair(21, b[1]);
        self.pair(31, 0.0);
    }
    fn chain(&mut self, layer: &str, pts: &[P], closed: bool) {
        for w in pts.windows(2) {
            self.line(layer, w[0], w[1]);
        }
        if closed && let (Some(a), Some(b)) = (pts.last(), pts.first()) {
            self.line(layer, *a, *b);
        }
    }
    fn shape(&mut self, layer: &str, s: &Shape) {
        match s {
            Shape::Line(a, b) => self.line(layer, *a, *b),
            Shape::Polyline { points, closed } => self.chain(layer, points, *closed),
            Shape::Fill(points) => self.chain(layer, points, true),
            Shape::Circle { centre, radius } => {
                self.pair(0, "CIRCLE");
                self.pair(8, layer);
                self.pair(10, centre[0]);
                self.pair(20, centre[1]);
                self.pair(30, 0.0);
                self.pair(40, radius);
            }
            Shape::Arc {
                centre,
                radius,
                start,
                end,
            } => {
                self.pair(0, "ARC");
                self.pair(8, layer);
                self.pair(10, centre[0]);
                self.pair(20, centre[1]);
                self.pair(30, 0.0);
                self.pair(40, radius);
                self.pair(50, start);
                self.pair(51, end);
            }
            Shape::Text(t) => {
                self.pair(0, "TEXT");
                self.pair(8, layer);
                self.pair(10, t.at[0]);
                self.pair(20, t.at[1]);
                self.pair(30, 0.0);
                self.pair(40, t.height);
                self.pair(1, dxf_text(&t.text));
                if t.rotation != 0.0 {
                    self.pair(50, t.rotation);
                }
                if t.narrow != 1.0 {
                    self.pair(41, t.narrow);
                }
                if t.align != TextAlign::LowerLeft {
                    self.pair(
                        72,
                        if t.align == TextAlign::LowerRight {
                            2
                        } else {
                            1
                        },
                    );
                    // the middle of the text on the point, or its baseline
                    if t.align == TextAlign::Centre {
                        self.pair(73, 2);
                    }
                    self.pair(11, t.at[0]);
                    self.pair(21, t.at[1]);
                    self.pair(31, 0.0);
                }
            }
            Shape::Image { .. } => {}
        }
    }
}

/// A text as an ASCII DXF writes it: what is outside ASCII as `\U+XXXX` (UTF-16 units, as
/// CAD programs read it), control characters, which would break the file's lines, as spaces.
pub(crate) fn dxf_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_control() {
            out.push(' ');
        } else if c.is_ascii() {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                let _ = write!(out, "\\U+{unit:04X}");
            }
        }
    }
    out
}

/// The dash-dot of axes on paper (mm): line, gap, dot, gap.
pub const DASHES: [f64; 4] = [8.0, 1.5, 0.01, 1.5];

/// Width of a layer's lines on paper (mm): the one table the PDF and the screen use.
pub fn line_width(layer: &str) -> f64 {
    match layer {
        "FRAME_WIDE" => 1.0,
        "FRAME" => 0.70,
        // cut
        "CONCRETE" | "STEEL" | "COLUMNS" => 0.50,
        // seen, and reinforcement
        "MEMBERS" | "SLABS" | "FOUNDATIONS" | "REBAR" | "STIRRUPS" | "HOLES" | "SHAPES"
        | "TITLE" | "REFERENCE" => 0.35,
        _ => 0.18,
    }
}

/// A colour index as RGB, dark enough to read on paper.
pub fn rgb(color: i32) -> [u8; 3] {
    match color {
        1 => [200, 30, 30],
        2 => [150, 110, 0],
        3 => [0, 130, 60],
        4 => [0, 125, 150],
        5 => [30, 70, 200],
        6 => [160, 40, 150],
        8 => [110, 110, 110],
        _ => [0, 0, 0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipping_cuts_lines_fills_and_circles() {
        let mut d = Drawing::new(&[("A", 1)]);
        d.line("A", [-5.0, 1.0], [5.0, 1.0]);
        d.line("A", [-5.0, 9.0], [5.0, 9.0]);
        d.push(
            "A",
            Shape::Fill(vec![[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]),
        );
        d.circle("A", [2.0, 0.0], 0.5);
        d.circle("A", [0.0, 0.0], 2.0);
        d.text("A", [1.0, 1.0], 0.1, "in", false);
        d.text("A", [8.0, 1.0], 0.1, "out", false);
        let c = d.clipped([[0.0, 0.0], [4.0, 4.0]]);
        assert_eq!(c.items[0].shape, Shape::Line([0.0, 1.0], [4.0, 1.0]));
        let Shape::Fill(p) = &c.items[1].shape else {
            panic!("{:?}", c.items[1]);
        };
        assert_eq!(p.len(), 4);
        let b = c.bounds().unwrap();
        assert!(b[0][0] >= -1e-9 && b[0][1] >= -1e-9, "{b:?}");
        let texts = c
            .items
            .iter()
            .filter(|i| matches!(i.shape, Shape::Text(_)))
            .count();
        assert_eq!(texts, 1);
    }

    #[test]
    fn placing_scales_then_moves() {
        let mut d = Drawing::new(&[("A", 1)]);
        d.line("A", [0.0, 0.0], [5.0, 0.0]);
        d.text("A", [1.0, 1.0], 0.125, "x", false);
        // 5 m at 1:50 measure 100 mm
        let d = d.placed(1000.0 / 50.0, [30.0, 40.0]);
        assert_eq!(d.items[0].shape, Shape::Line([30.0, 40.0], [130.0, 40.0]));
        let Shape::Text(t) = &d.items[1].shape else {
            panic!()
        };
        assert_eq!((t.at, t.height), ([50.0, 60.0], 2.5));
    }
}
