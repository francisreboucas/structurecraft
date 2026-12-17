//! Interface icons: SVG drawings in `assets/icons/ui` on a 32 x 32 grid (white strokes, soft
//! fills at 20 % opacity), rasterized with resvg at the exact pixel size they are shown at and
//! tinted with theme colors, following ConstructCraft's icon style.
//!
//! The icons are drawn for three sizes: 32 px (large ribbon buttons), 24 px (medium buttons)
//! and 16 px (small buttons, quick access toolbar). Strokes are optically corrected per size so
//! they stay legible: 2 grid units at 32 px (2 px), 2.35 at 24 px (≈1.8 px) and 2.75 at 16 px
//! (≈1.4 px). Textures are cached per icon, layer and size, so each one is rasterized once.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{Color32, ColorImage, Context, Painter, Rect, TextureHandle, TextureOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    New,
    Open,
    SaveAs,
    Undo,
    Redo,
    Delete,
    Search,
    Level,
    Beam,
    Column,
    Brace,
    Truss,
    Roof,
    Wall,
    /// The members of the Steel and Concrete groups: the material shows in the drawing.
    SteelBeam,
    SteelColumn,
    ConcreteBeam,
    ConcreteColumn,
    Footing,
    StripFooting,
    PileCap,
    Load,
    Analyze,
    CheckSteel,
    CheckConcrete,
    Validate,
    Utilization,
    Material,
    ViewIso,
    ViewFront,
    ViewSide,
    ViewTop,
    ZoomFit,
    Grid,
    Labels,
    Agent,
    Connect,
    History,
    Settings,
    Language,
    Units,
    Help,
    Info,
    Example,
    DiagramMoment,
    DiagramShear,
    DiagramAxial,
    SelectSimilar,
    SelectClear,
    PlanView,
    ElevationView,
    Axes,
    Report,
    Export,
    Home,
    Combinations,
    Panels,
    Properties,
    Theme,
    Close,
    Quit,
    /// Python scripts.
    Script,
    /// The building (RFC 0013).
    Building,
    /// Annotations (RFC 0016): a dimension and a text (a tag has the labels' icon).
    Dimension,
    Note,
    /// The analysis model as lines, and its deformed shape.
    Wireframe,
    Deformed,
    /// Drawing sheets (RFC 0017) and what goes on them.
    Sheet,
    TitleBlock,
    Table,
    Image,
    Revision,
}

impl Icon {
    pub const ALL: [Icon; 72] = [
        Icon::New,
        Icon::Open,
        Icon::SaveAs,
        Icon::Undo,
        Icon::Redo,
        Icon::Delete,
        Icon::Search,
        Icon::Level,
        Icon::Beam,
        Icon::Column,
        Icon::Brace,
        Icon::Truss,
        Icon::Roof,
        Icon::Wall,
        Icon::SteelBeam,
        Icon::SteelColumn,
        Icon::ConcreteBeam,
        Icon::ConcreteColumn,
        Icon::Footing,
        Icon::StripFooting,
        Icon::PileCap,
        Icon::Load,
        Icon::Analyze,
        Icon::CheckSteel,
        Icon::CheckConcrete,
        Icon::Validate,
        Icon::Utilization,
        Icon::Material,
        Icon::ViewIso,
        Icon::ViewFront,
        Icon::ViewSide,
        Icon::ViewTop,
        Icon::ZoomFit,
        Icon::Grid,
        Icon::Labels,
        Icon::Agent,
        Icon::Connect,
        Icon::History,
        Icon::Settings,
        Icon::Language,
        Icon::Units,
        Icon::Help,
        Icon::Info,
        Icon::Example,
        Icon::DiagramMoment,
        Icon::DiagramShear,
        Icon::DiagramAxial,
        Icon::SelectSimilar,
        Icon::SelectClear,
        Icon::PlanView,
        Icon::ElevationView,
        Icon::Axes,
        Icon::Report,
        Icon::Export,
        Icon::Home,
        Icon::Combinations,
        Icon::Panels,
        Icon::Properties,
        Icon::Theme,
        Icon::Close,
        Icon::Quit,
        Icon::Script,
        Icon::Building,
        Icon::Dimension,
        Icon::Note,
        Icon::Wireframe,
        Icon::Deformed,
        Icon::Sheet,
        Icon::TitleBlock,
        Icon::Table,
        Icon::Image,
        Icon::Revision,
    ];

    fn source(self) -> &'static str {
        macro_rules! svg {
            ($name:literal) => {
                include_str!(concat!("../../../assets/icons/ui/", $name, ".svg"))
            };
        }
        match self {
            Icon::New => svg!("new"),
            Icon::Open => svg!("open"),
            Icon::SaveAs => svg!("save-as"),
            Icon::Undo => svg!("undo"),
            Icon::Redo => svg!("redo"),
            Icon::Delete => svg!("delete"),
            Icon::Search => svg!("search"),
            Icon::Level => svg!("level"),
            Icon::Beam => svg!("beam"),
            Icon::Column => svg!("column"),
            Icon::Brace => svg!("brace"),
            Icon::Truss => svg!("truss"),
            Icon::Roof => svg!("roof"),
            Icon::Wall => svg!("wall"),
            Icon::SteelBeam => svg!("steel-beam"),
            Icon::SteelColumn => svg!("steel-column"),
            Icon::ConcreteBeam => svg!("concrete-beam"),
            Icon::ConcreteColumn => svg!("concrete-column"),
            Icon::Footing => svg!("footing"),
            Icon::StripFooting => svg!("strip-footing"),
            Icon::PileCap => svg!("pile-cap"),
            Icon::Load => svg!("load"),
            Icon::Analyze => svg!("analyze"),
            Icon::CheckSteel => svg!("check-steel"),
            Icon::CheckConcrete => svg!("check-concrete"),
            Icon::Validate => svg!("validate"),
            Icon::Utilization => svg!("utilization"),
            Icon::Material => svg!("material"),
            Icon::ViewIso => svg!("view-iso"),
            Icon::ViewFront => svg!("view-front"),
            Icon::ViewSide => svg!("view-side"),
            Icon::ViewTop => svg!("view-top"),
            Icon::ZoomFit => svg!("zoom-fit"),
            Icon::Grid => svg!("grid"),
            Icon::Labels => svg!("labels"),
            Icon::Agent => svg!("agent"),
            Icon::Connect => svg!("connect"),
            Icon::History => svg!("history"),
            Icon::Settings => svg!("settings"),
            Icon::Language => svg!("language"),
            Icon::Units => svg!("units"),
            Icon::Help => svg!("help"),
            Icon::Dimension => svg!("dimension"),
            Icon::Note => svg!("note"),
            Icon::Wireframe => svg!("wireframe"),
            Icon::Deformed => svg!("deformed"),
            Icon::Sheet => svg!("sheet"),
            Icon::TitleBlock => svg!("title-block"),
            Icon::Table => svg!("table"),
            Icon::Image => svg!("image"),
            Icon::Revision => svg!("revision"),
            Icon::Info => svg!("info"),
            Icon::Example => svg!("example"),
            Icon::DiagramMoment => svg!("diagram-moment"),
            Icon::DiagramShear => svg!("diagram-shear"),
            Icon::DiagramAxial => svg!("diagram-axial"),
            Icon::SelectSimilar => svg!("select-similar"),
            Icon::SelectClear => svg!("select-clear"),
            Icon::PlanView => svg!("plan-view"),
            Icon::ElevationView => svg!("elevation-view"),
            Icon::Axes => svg!("axes"),
            Icon::Report => svg!("report"),
            Icon::Export => svg!("export"),
            Icon::Home => svg!("home"),
            Icon::Combinations => svg!("combinations"),
            Icon::Panels => svg!("panels"),
            Icon::Properties => svg!("properties"),
            Icon::Theme => svg!("theme"),
            Icon::Close => svg!("close"),
            Icon::Quit => svg!("quit"),
            Icon::Script => svg!("script"),
            Icon::Building => svg!("building"),
        }
    }
}

/// The three sizes the icons are drawn for (logical points).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconSize {
    Small,
    Medium,
    Large,
}

impl IconSize {
    pub fn points(self) -> f32 {
        match self {
            IconSize::Small => 16.0,
            IconSize::Medium => 24.0,
            IconSize::Large => 32.0,
        }
    }

    /// Stroke width in grid units: thicker at small sizes so lines stay legible.
    fn stroke(self) -> &'static str {
        match self {
            IconSize::Small => "2.75",
            IconSize::Medium => "2.35",
            IconSize::Large => "2",
        }
    }
}

/// A small mark in the bottom-right corner telling what kind of action a command is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Badge {
    /// Creates something new.
    New,
}

/// Colors of a two-tone icon.
#[derive(Debug, Clone, Copy)]
pub struct Tones {
    pub ink: Color32,
    pub tint: Color32,
}

impl Tones {
    /// Theme tones for an icon in a given state.
    pub fn of(visuals: &egui::Visuals, enabled: bool, selected: bool) -> Tones {
        let accent = visuals.selection.bg_fill;
        match (enabled, selected) {
            (false, _) => {
                let faint = visuals.weak_text_color().gamma_multiply(0.6);
                Tones {
                    ink: faint,
                    tint: faint.gamma_multiply(0.35),
                }
            }
            // selected items sit on a soft accent tint in both themes: the ink takes the
            // accent text color, as the label beside it does, so it reads on light and dark
            (true, true) => Tones {
                ink: visuals.selection.stroke.color,
                tint: visuals.selection.stroke.color.gamma_multiply(0.3),
            },
            (true, false) => Tones {
                ink: visuals.strong_text_color(),
                tint: accent.gamma_multiply(0.75),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Layer {
    Ink,
    Tint,
}

/// The SVG of one layer at one size: the drawings are white with soft fills at 20 %
/// (`fill="#fff" fill-opacity=".2"`), so the layers split by attribute.
fn layer_source(source: &str, layer: Layer, size: IconSize) -> String {
    const SOFT: &str = r##"fill="#fff" fill-opacity=".2""##;
    let source = source.replacen(
        r#"stroke-width="2""#,
        &format!(r#"stroke-width="{}""#, size.stroke()),
        1,
    );
    match layer {
        Layer::Ink => source.replace(SOFT, r#"fill="none""#),
        Layer::Tint => source
            .replace(SOFT, "\u{1}")
            .replace(r##"fill="#fff""##, r#"fill="none""#)
            .replace(r##"stroke="#fff""##, r#"stroke="none""#)
            .replace('\u{1}', r##"fill="#fff""##),
    }
}

/// Paint `icon` at `size`, centered on `center`, in two tones, with an optional badge.
pub fn paint(
    painter: &Painter,
    center: egui::Pos2,
    icon: Icon,
    size: IconSize,
    tones: Tones,
    badge: Option<Badge>,
) {
    let side = size.points();
    let (target, px) = pixel_square(
        painter,
        Rect::from_center_size(center, egui::vec2(side, side)),
    );
    for (layer, color) in [(Layer::Tint, tones.tint), (Layer::Ink, tones.ink)] {
        if let Some(t) = texture(painter.ctx(), icon, layer, size, px) {
            let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(t.id(), target, uv, color);
        }
    }
    if let Some(Badge::New) = badge {
        let r = (side * 0.2).max(3.5);
        let c = egui::pos2(target.right() - r * 0.8, target.bottom() - r * 0.8);
        painter.circle_filled(c, r + 1.2, painter.ctx().global_style().visuals.panel_fill);
        painter.circle_filled(c, r, crate::theme::of_ctx(painter.ctx()).ok);
        let g = r * 0.5;
        let s = egui::Stroke::new((r * 0.32).max(1.2), Color32::WHITE);
        painter.line_segment([c - egui::vec2(g, 0.0), c + egui::vec2(g, 0.0)], s);
        painter.line_segment([c - egui::vec2(0.0, g), c + egui::vec2(0.0, g)], s);
    }
}

/// The square of whole physical pixels centered in `rect`, snapped to the pixel grid (which
/// keeps strokes crisp), and its side in pixels.
fn pixel_square(painter: &Painter, rect: Rect) -> (Rect, u32) {
    let ppp = painter.pixels_per_point();
    let px = (rect.width() * ppp).round().clamp(1.0, 512.0);
    let size = px / ppp;
    let min = ((rect.center() - egui::vec2(size, size) / 2.0) * ppp).round() / ppp;
    (Rect::from_min_size(min, egui::vec2(size, size)), px as u32)
}

type Key = (Icon, Layer, IconSize, u32);

#[derive(Clone, Default)]
struct Cache(Arc<Mutex<HashMap<Key, Option<TextureHandle>>>>);

fn texture(
    ctx: &Context,
    icon: Icon,
    layer: Layer,
    size: IconSize,
    px: u32,
) -> Option<TextureHandle> {
    let cache = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Cache>(egui::Id::new("icon-cache"))
            .clone()
    });
    let mut map = cache.0.lock().ok()?;
    map.entry((icon, layer, size, px))
        .or_insert_with(|| {
            rasterize(icon, layer, size, px)
                .filter(|img| img.pixels.iter().any(|p| p.a() > 0))
                .map(|img| {
                    ctx.load_texture(
                        format!("icon-{icon:?}-{layer:?}-{px}"),
                        img,
                        TextureOptions::LINEAR,
                    )
                })
        })
        .clone()
}

/// Render one layer of an icon into a `px` x `px` image (premultiplied alpha).
fn rasterize(icon: Icon, layer: Layer, size: IconSize, px: u32) -> Option<ColorImage> {
    let source = layer_source(icon.source(), layer, size);
    let tree = resvg::usvg::Tree::from_str(&source, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(px, px)?;
    let scale = px as f32 / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let side = px as usize;
    Some(ColorImage::from_rgba_premultiplied(
        [side, side],
        pixmap.data(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [IconSize; 3] = [IconSize::Large, IconSize::Medium, IconSize::Small];

    #[test]
    fn every_icon_rasterizes_at_every_size() {
        for icon in Icon::ALL {
            for size in SIZES {
                let px = size.points() as u32;
                let ink = rasterize(icon, Layer::Ink, size, px).expect("ink renders");
                assert!(
                    ink.pixels.iter().any(|p| p.a() > 0),
                    "{icon:?} {size:?} has no ink"
                );
                assert!(rasterize(icon, Layer::Tint, size, px).is_some());
            }
        }
    }

    #[test]
    fn strokes_are_optically_sized() {
        let s = layer_source(Icon::Beam.source(), Layer::Ink, IconSize::Small);
        assert!(s.contains(r#"stroke-width="2.75""#));
        let l = layer_source(Icon::Beam.source(), Layer::Ink, IconSize::Large);
        assert!(l.contains(r#"stroke-width="2""#));
    }

    /// Writes a contact sheet of every icon at 32, 24 and 16 px on a dark background to the
    /// path in `STCAD_ICON_SHEET`, for reviewing the drawings: `STCAD_ICON_SHEET=sheet.png
    /// cargo test -p ui-shell icon_sheet`.
    #[test]
    fn icon_sheet() {
        let Ok(path) = std::env::var("STCAD_ICON_SHEET") else {
            return;
        };
        let (cols, cell) = (Icon::ALL.len() as u32, 44u32);
        let (w, h) = (cols * cell, 3 * cell);
        let mut sheet = resvg::tiny_skia::Pixmap::new(w, h).unwrap();
        sheet.fill(resvg::tiny_skia::Color::from_rgba8(38, 42, 50, 255));
        let ink = [225u8, 228, 232];
        let tint = [90u8, 150, 230];
        for (i, icon) in Icon::ALL.iter().enumerate() {
            for (row, size) in SIZES.iter().enumerate() {
                let px = size.points() as u32;
                let x0 = i as u32 * cell + (cell - px) / 2;
                let y0 = row as u32 * cell + (cell - px) / 2;
                for (layer, rgb, alpha) in [(Layer::Tint, tint, 0.75f32), (Layer::Ink, ink, 1.0)] {
                    let img = rasterize(*icon, layer, *size, px).unwrap();
                    for y in 0..px {
                        for x in 0..px {
                            let a = img.pixels[(y * px + x) as usize].a() as f32 / 255.0 * alpha;
                            let idx = (((y0 + y) * w + x0 + x) * 4) as usize;
                            let d = sheet.data_mut();
                            for c in 0..3 {
                                d[idx + c] =
                                    (d[idx + c] as f32 * (1.0 - a) + rgb[c] as f32 * a) as u8;
                            }
                        }
                    }
                }
            }
        }
        sheet.save_png(path).unwrap();
    }
}
