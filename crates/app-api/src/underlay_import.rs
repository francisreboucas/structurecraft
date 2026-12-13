//! Reads a DXF or DWG drawing into the layers of a reference drawing (underlay) with
//! [acadrust](https://crates.io/crates/acadrust): the model space, with block references,
//! polylines, dimensions and multiline texts broken down into lines, arcs and single texts;
//! arcs and circles become short chords. Hatches, points, images and 3D bodies are left out.
//! Coordinates come in the drawing's frame, scaled to metres by its units.

use std::collections::BTreeMap;
use std::path::Path;

use acadrust::{CadDocument, DwgReader, DxfReader, EntityType};
use core_bim::{UnderlayLayer, UnderlayText};

/// A drawing read from disk, ready for `Command::CreateUnderlay` (or `SetUnderlay` to reload).
#[derive(Debug, Clone)]
pub struct Imported {
    /// The file name without its extension.
    pub name: String,
    pub source: String,
    /// "dxf" or "dwg".
    pub format: String,
    /// Metres per drawing unit.
    pub unit_scale: f64,
    /// The drawing said which units it uses (otherwise `unit_scale` is a guess from its size).
    pub units_known: bool,
    pub layers: Vec<UnderlayLayer>,
    /// Entities left out (hatches, images, 3D bodies, nesting too deep).
    pub skipped: usize,
}

/// Points above this are refused: a plan this heavy would slow every frame of the view.
pub const MAX_POINTS: usize = 2_000_000;

/// Angle each chord of an arc or circle spans (radians, about 5.7°).
const CHORD: f64 = 0.1;

/// Reads `path`. `unit_scale` (metres per drawing unit) overrides the drawing's own units.
pub fn read(path: &Path, unit_scale: Option<f64>) -> Result<Imported, String> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let doc: CadDocument = match ext.as_str() {
        "dxf" => DxfReader::from_file(path)
            .and_then(|r| r.read())
            .map_err(|e| format!("could not read the DXF: {e}"))?,
        "dwg" => DwgReader::from_file(path)
            .and_then(|mut r| r.read())
            .map_err(|e| format!("could not read the DWG: {e}"))?,
        _ => return Err("the file must be a .dxf or a .dwg".into()),
    };
    let mut out = Collector::default();
    for e in doc.model_space_entities() {
        out.add(&doc, e, 0);
    }
    if out.points > MAX_POINTS {
        return Err(format!(
            "the drawing has {} points, more than the {MAX_POINTS} a reference drawing may have: \
             keep only the plan you need (purge, or export a lighter copy)",
            out.points
        ));
    }
    let (scale, known) = match unit_scale {
        Some(k) => (k, true),
        None => match units_to_m(doc.header.insertion_units) {
            Some(k) => (k, true),
            None => (out.guess_scale(), false),
        },
    };
    // layers in the drawing's order of names; off or frozen layers come in hidden
    let mut layers: Vec<UnderlayLayer> = Vec::new();
    for (name, (polylines, texts)) in out.layers {
        let table = doc.layers.get(&name);
        let visible = table.is_none_or(|l| !l.is_off() && !l.is_frozen());
        let color = table.and_then(|l| l.color.rgb()).map(|(r, g, b)| [r, g, b]);
        layers.push(UnderlayLayer {
            name,
            visible,
            color,
            polylines: polylines
                .into_iter()
                .map(|pl| {
                    pl.into_iter()
                        .map(|p| [p[0] * scale, p[1] * scale])
                        .collect()
                })
                .collect(),
            texts: texts
                .into_iter()
                .map(|t| UnderlayText {
                    at: [t.at[0] * scale, t.at[1] * scale],
                    height: t.height * scale,
                    ..t
                })
                .collect(),
        });
    }
    if layers
        .iter()
        .all(|l| l.polylines.is_empty() && l.texts.is_empty())
    {
        return Err("the drawing has no lines or texts in its model space".into());
    }
    Ok(Imported {
        name: path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "drawing".into()),
        source: path.display().to_string(),
        format: ext,
        unit_scale: scale,
        units_known: known,
        layers,
        skipped: out.skipped,
    })
}

/// Metres per unit of the `$INSUNITS` codes a plan uses; `None` for unitless or exotic ones.
fn units_to_m(code: i16) -> Option<f64> {
    Some(match code {
        1 => 0.0254,
        2 => 0.3048,
        4 => 0.001,
        5 => 0.01,
        6 => 1.0,
        14 => 0.1,
        _ => return None,
    })
}

type Polylines = Vec<Vec<[f64; 2]>>;

#[derive(Default)]
struct Collector {
    /// Layer name → polylines and texts, drawing units.
    layers: BTreeMap<String, (Polylines, Vec<UnderlayText>)>,
    points: usize,
    skipped: usize,
    /// Extent of what was read so far (drawing units), once `sized`.
    sized: bool,
    lo: [f64; 2],
    hi: [f64; 2],
}

impl Collector {
    fn add(&mut self, doc: &CadDocument, e: &EntityType, depth: usize) {
        // nested blocks deeper than this are almost always a loop or a library dump
        if depth > 12 {
            self.skipped += 1;
            return;
        }
        let layer = e.common().layer.clone();
        match e {
            EntityType::Line(l) => {
                self.segment(&layer, [l.start.x, l.start.y], [l.end.x, l.end.y]);
            }
            EntityType::Arc(a) => {
                let mut end = a.end_angle;
                while end <= a.start_angle {
                    end += std::f64::consts::TAU;
                }
                let pts = arc_points([a.center.x, a.center.y], a.radius, a.start_angle, end);
                self.polyline(&layer, pts);
            }
            EntityType::Circle(c) => {
                let pts = arc_points(
                    [c.center.x, c.center.y],
                    c.radius,
                    0.0,
                    std::f64::consts::TAU,
                );
                self.polyline(&layer, pts);
            }
            EntityType::Text(t) => {
                if !t.value.trim().is_empty() {
                    let p = [t.insertion_point.x, t.insertion_point.y];
                    self.grow(p);
                    self.layers.entry(layer).or_default().1.push(UnderlayText {
                        at: p,
                        height: t.height,
                        rotation: t.rotation.to_degrees(),
                        text: t.value.clone(),
                    });
                }
            }
            EntityType::Insert(i) => {
                for x in i.explode_from_document(doc) {
                    self.add(doc, &x, depth + 1);
                }
            }
            // fills, markers, pictures and solids clutter a reference plan
            EntityType::Hatch(_)
            | EntityType::Point(_)
            | EntityType::RasterImage(_)
            | EntityType::Solid3D(_)
            | EntityType::Body(_)
            | EntityType::Region(_)
            | EntityType::Mesh(_)
            | EntityType::Surface(_)
            | EntityType::Ray(_)
            | EntityType::XLine(_)
            | EntityType::Viewport(_)
            | EntityType::Wipeout(_) => self.skipped += 1,
            other => {
                let parts = other.flatten();
                if parts.is_empty() {
                    self.skipped += 1;
                }
                for x in parts {
                    self.add(doc, &x, depth + 1);
                }
            }
        }
    }

    /// A segment, joined to the layer's last polyline when it starts where that one ends.
    fn segment(&mut self, layer: &str, a: [f64; 2], b: [f64; 2]) {
        self.grow(a);
        self.grow(b);
        let pls = &mut self.layers.entry(layer.to_string()).or_default().0;
        if let Some(last) = pls.last_mut()
            && last.last().is_some_and(|p| same(*p, a))
        {
            last.push(b);
            self.points += 1;
            return;
        }
        pls.push(vec![a, b]);
        self.points += 2;
    }

    fn polyline(&mut self, layer: &str, pts: Vec<[f64; 2]>) {
        if pts.len() < 2 {
            return;
        }
        for p in &pts {
            self.grow(*p);
        }
        self.points += pts.len();
        self.layers
            .entry(layer.to_string())
            .or_default()
            .0
            .push(pts);
    }

    fn grow(&mut self, p: [f64; 2]) {
        if !self.sized {
            self.sized = true;
            self.lo = p;
            self.hi = p;
        }
        self.lo = [self.lo[0].min(p[0]), self.lo[1].min(p[1])];
        self.hi = [self.hi[0].max(p[0]), self.hi[1].max(p[1])];
    }

    /// Unitless drawing: a floor plan hundreds of units wide is in millimetres (or
    /// centimetres), a few dozen wide in metres.
    fn guess_scale(&self) -> f64 {
        let size = (self.hi[0] - self.lo[0]).max(self.hi[1] - self.lo[1]);
        if size > 2_000.0 {
            0.001
        } else if size > 300.0 {
            0.01
        } else {
            1.0
        }
    }
}

fn same(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
}

/// Chords of an arc from `a0` to `a1` (radians, counter-clockwise).
fn arc_points(c: [f64; 2], r: f64, a0: f64, a1: f64) -> Vec<[f64; 2]> {
    if !(r.is_finite() && r > 0.0) {
        return Vec::new();
    }
    let n = (((a1 - a0) / CHORD).abs().ceil() as usize).clamp(2, 128);
    (0..=n)
        .map(|k| {
            let a = a0 + (a1 - a0) * k as f64 / n as f64;
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_follow_insunits() {
        assert_eq!(units_to_m(4), Some(0.001));
        assert_eq!(units_to_m(6), Some(1.0));
        assert_eq!(units_to_m(0), None);
    }

    #[test]
    fn arcs_become_chords_on_the_circle() {
        let pts = arc_points([1.0, 2.0], 3.0, 0.0, std::f64::consts::PI);
        assert!(pts.len() > 8);
        for p in &pts {
            assert!(((p[0] - 1.0).hypot(p[1] - 2.0) - 3.0).abs() < 1e-9);
        }
        assert!(same(pts[0], [4.0, 2.0]));
    }

    #[test]
    fn touching_segments_join_into_one_polyline() {
        let mut c = Collector::default();
        c.segment("A", [0.0, 0.0], [1.0, 0.0]);
        c.segment("A", [1.0, 0.0], [1.0, 1.0]);
        c.segment("A", [5.0, 5.0], [6.0, 5.0]);
        let pls = &c.layers["A"].0;
        assert_eq!(pls.len(), 2);
        assert_eq!(pls[0].len(), 3);
    }

    #[test]
    fn a_wide_unitless_plan_is_taken_as_millimetres() {
        let mut c = Collector::default();
        c.segment("A", [0.0, 0.0], [12_000.0, 8_000.0]);
        assert_eq!(c.guess_scale(), 0.001);
    }

    #[test]
    fn a_dxf_in_millimetres_comes_in_metres() {
        use acadrust::types::Vector3;
        let mut doc = CadDocument::new();
        doc.header.insertion_units = 4;
        let mut line = acadrust::Line::new();
        line.start = Vector3::new(0.0, 0.0, 0.0);
        line.end = Vector3::new(5_000.0, 0.0, 0.0);
        let mut arc = acadrust::Arc::new();
        arc.center = Vector3::new(0.0, 0.0, 0.0);
        arc.radius = 1_000.0;
        arc.start_angle = 0.0;
        arc.end_angle = std::f64::consts::FRAC_PI_2;
        let mut text = acadrust::Text::new();
        text.value = "SALA".into();
        text.insertion_point = Vector3::new(2_000.0, 1_000.0, 0.0);
        text.height = 200.0;
        for e in [
            EntityType::Line(line),
            EntityType::Arc(arc),
            EntityType::Text(text),
        ] {
            doc.add_entity(e).unwrap();
        }
        let dir = std::env::temp_dir().join(format!("stcad-underlay-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("plan.dxf");
        acadrust::DxfWriter::new(&doc).write_to_file(&path).unwrap();
        let got = read(&path, None).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(got.format, "dxf");
        assert_eq!(got.name, "plan");
        assert!(got.units_known);
        assert_eq!(got.unit_scale, 0.001);
        let pts: Vec<[f64; 2]> = got
            .layers
            .iter()
            .flat_map(|l| l.polylines.iter().flatten().copied())
            .collect();
        assert!(pts.iter().any(|p| same(*p, [5.0, 0.0])), "{pts:?}");
        assert!(
            pts.iter()
                .any(|p| (p[0] - 0.0).abs() < 1e-9 && (p[1] - 1.0).abs() < 1e-9)
        );
        let t = got.layers.iter().flat_map(|l| &l.texts).next().unwrap();
        assert_eq!(t.text, "SALA");
        assert!(same(t.at, [2.0, 1.0]) && (t.height - 0.2).abs() < 1e-12);
    }

    #[test]
    fn other_files_are_refused() {
        assert!(read(Path::new("plan.pdf"), None).is_err());
    }
}
