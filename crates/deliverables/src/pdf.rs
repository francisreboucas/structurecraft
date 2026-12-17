//! The PDF of drawings on paper (RFC 0017 §5), written with `krilla`: each page has its
//! sheet's exact size, lines their widths on paper, and texts IBM Plex Sans, embedded, so that
//! the file looks the same everywhere and can be searched.

use std::collections::BTreeMap;

use core_bim::ImageFile;
use krilla::color::rgb;
use krilla::destination::XyzDestination;
use krilla::geom::{PathBuilder, Point, Size, Transform};
use krilla::image::Image;
use krilla::metadata::Metadata;
use krilla::outline::{Outline, OutlineNode};
use krilla::page::PageSettings;
use krilla::paint::{Fill, LineCap, LineJoin, Paint, Stroke, StrokeDash};
use krilla::surface::Surface;
use krilla::text::{Font, GlyphId, KrillaGlyph};

use crate::drawing::{self, Drawing, Shape, Text, TextAlign};
use crate::fonts;

/// Points in a millimetre.
const PT: f32 = 72.0 / 25.4;

pub struct Page<'a> {
    /// In the document's outline.
    pub title: String,
    /// mm.
    pub width: f64,
    pub height: f64,
    pub drawing: &'a Drawing,
}

/// Writes the pages. Everything is black unless `color`.
pub fn write(
    title: &str,
    pages: &[Page],
    images: &BTreeMap<String, ImageFile>,
    color: bool,
) -> Result<Vec<u8>, String> {
    if pages.is_empty() {
        return Err("there is no sheet to write".into());
    }
    let font = |data: &'static [u8]| Font::new(data.into(), 0).ok_or("the font does not read");
    let mut w = Writer {
        fonts: [font(fonts::SANS)?, font(fonts::SANS_SEMIBOLD)?],
        images: BTreeMap::new(),
        files: images,
        color,
    };
    let mut doc = krilla::Document::new();
    let mut outline = Outline::new();
    for (i, p) in pages.iter().enumerate() {
        let (pw, ph) = (p.width as f32 * PT, p.height as f32 * PT);
        let settings = PageSettings::from_wh(pw, ph).ok_or("a page has no size")?;
        let mut page = doc.start_page_with(settings);
        let mut s = page.surface();
        // millimetres, y up
        s.push_transform(&Transform::from_row(PT, 0.0, 0.0, -PT, 0.0, ph));
        w.page(&mut s, p.drawing);
        s.pop();
        s.finish();
        page.finish();
        let top = XyzDestination::new(i, Point::from_xy(0.0, 0.0));
        outline.push_child(OutlineNode::new(p.title.clone(), top));
    }
    doc.set_outline(outline);
    let about = Metadata::new().title(title.into());
    doc.set_metadata(about.creator("StructureCraft".into()));
    let bytes = doc.finish().map_err(|e| format!("PDF: {e:?}"))?;
    Ok(at_actual_size(bytes))
}

struct Writer<'a> {
    fonts: [Font; 2],
    /// `None` for one that does not read.
    images: BTreeMap<String, Option<Image>>,
    files: &'a BTreeMap<String, ImageFile>,
    color: bool,
}

/// Draws points joined by lines, filled or stroked.
fn path(s: &mut Surface, pts: &[[f64; 2]], closed: bool, fill: Option<&Fill>, stroke: &Stroke) {
    let mut b = PathBuilder::new();
    for (k, p) in pts.iter().enumerate() {
        let (x, y) = (p[0] as f32, p[1] as f32);
        if k == 0 {
            b.move_to(x, y);
        } else {
            b.line_to(x, y);
        }
    }
    if closed {
        b.close();
    }
    if let Some(path) = b.finish() {
        s.set_stroke(fill.is_none().then(|| stroke.clone()));
        s.set_fill(fill.cloned());
        s.draw_path(&path);
    }
}

impl Writer<'_> {
    fn page(&mut self, s: &mut Surface, d: &Drawing) {
        for i in &d.items {
            let l = d.layer(i.layer);
            let [r, g, b] = match l {
                Some(l) if self.color => drawing::rgb(l.color),
                _ => [0; 3],
            };
            let paint: Paint = rgb::Color::new(r, g, b).into();
            let fill = Fill {
                paint: paint.clone(),
                ..Default::default()
            };
            let stroke = Stroke {
                paint,
                width: drawing::line_width(i.layer) as f32,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                dash: l.filter(|l| l.dashed).map(|_| StrokeDash {
                    array: drawing::DASHES.map(|v| v as f32).to_vec(),
                    offset: 0.0,
                }),
                ..Default::default()
            };
            match &i.shape {
                Shape::Line(a, b) => path(s, &[*a, *b], false, None, &stroke),
                Shape::Polyline { points, closed } => path(s, points, *closed, None, &stroke),
                Shape::Fill(points) => path(s, points, true, Some(&fill), &stroke),
                Shape::Circle { centre, radius } => {
                    let pts = drawing::arc_points(*centre, *radius, 0.0, 360.0);
                    path(s, &pts, true, None, &stroke);
                }
                Shape::Arc {
                    centre,
                    radius,
                    start,
                    end,
                } => {
                    let pts = drawing::arc_points(*centre, *radius, *start, *end);
                    path(s, &pts, false, None, &stroke);
                }
                Shape::Text(t) => {
                    s.set_stroke(None);
                    s.set_fill(Some(fill));
                    self.text(s, t);
                }
                Shape::Image { name, at, size } => self.image(s, name, *at, *size),
            }
        }
    }

    fn text(&self, s: &mut Surface, t: &Text) {
        // a text is on one line
        let clean = |c: char| if c.is_control() { ' ' } else { c };
        let text: String = t.text.chars().map(clean).collect();
        if text.trim().is_empty() {
            return;
        }
        let glyph = |(i, c): (usize, char)| {
            let (id, advance) = fonts::glyph(c, t.bold);
            let range = i..i + c.len_utf8();
            let id = GlyphId::new(u32::from(id));
            KrillaGlyph::new(id, advance as f32, 0.0, 0.0, 0.0, range, None)
        };
        let glyphs: Vec<KrillaGlyph> = text.char_indices().map(glyph).collect();
        let w = fonts::width(&text, t.height, t.bold) as f32;
        let x = match t.align {
            TextAlign::LowerLeft => 0.0,
            TextAlign::LowerRight => -w,
            TextAlign::LowerCentre | TextAlign::Centre => -w / 2.0,
        };
        let y = match t.align {
            TextAlign::Centre => t.height as f32 / 2.0,
            _ => 0.0,
        };
        let (sin, cos) = (t.rotation.to_radians() as f32).sin_cos();
        let k = t.narrow as f32;
        let at = t.at.map(|v| v as f32);
        // narrowed, upright again (the page has y up), turned and moved
        let m = Transform::from_row(cos * k, sin * k, sin, -cos, at[0], at[1]);
        s.push_transform(&m);
        let size = (t.height / fonts::CAP_HEIGHT) as f32;
        let font = self.fonts[usize::from(t.bold)].clone();
        s.draw_glyphs(Point::from_xy(x, y), &glyphs, font, &text, size, false);
        s.pop();
    }

    fn image(&mut self, s: &mut Surface, name: &str, at: [f64; 2], size: [f64; 2]) {
        let files = self.files;
        let image = self.images.entry(name.into()).or_insert_with(|| {
            let p = crate::images::pixels(files.get(name)?).ok()?;
            Some(Image::from_rgba8(p.rgba, p.width, p.height))
        });
        let size = Size::from_wh(size[0] as f32, size[1] as f32);
        let (Some(image), Some(size)) = (image.clone(), size) else {
            return;
        };
        let top = at[1] as f32 + size.height();
        s.push_transform(&Transform::from_row(1.0, 0.0, 0.0, -1.0, at[0] as f32, top));
        s.draw_image(image, size);
        s.pop();
    }
}

/// Asks viewers to print at actual size (`/PrintScaling /None`), which `krilla` has no way to
/// say. The catalog is the last object it writes, so only the offset of the table that follows
/// changes; a file laid out otherwise is left as it is.
fn at_actual_size(mut pdf: Vec<u8>) -> Vec<u8> {
    const ASK: &[u8] = b"/ViewerPreferences<</PrintScaling/None>>";
    const CLOSE: &[u8] = b">>\nendobj\n";
    const START: &[u8] = b"startxref\n";
    let find = |hay: &[u8], what: &[u8]| hay.windows(what.len()).rposition(|w| w == what);
    let Some(number) = find(&pdf, START).map(|s| s + START.len()) else {
        return pdf;
    };
    let digits = pdf[number..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    let table = std::str::from_utf8(&pdf[number..number + digits])
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|t| *t < number);
    let Some(table) = table else {
        return pdf;
    };
    let last = find(&pdf[..table], b" obj\n").unwrap_or(table);
    let object = &pdf[last..table];
    let catalog = object.starts_with(b" obj\n<</Type/Catalog")
        && object.ends_with(CLOSE)
        && find(object, b"/ViewerPreferences").is_none();
    if catalog {
        let moved = (table + ASK.len()).to_string();
        pdf.splice(number..number + digits, moved.bytes());
        let end = table - CLOSE.len();
        pdf.splice(end..end, ASK.iter().copied());
    }
    pdf
}
