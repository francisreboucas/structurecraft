//! Section illustration: the cross-section drawn to scale with its main dimensions, beside its
//! properties. Shown under the section pickers (properties panel, Type Properties, new member)
//! and when hovering a profile in their lists.

use app_api::core_bim::{
    Fabrication, ParametricSection, SectionProperties, SectionRef, ShapeClass,
};
use app_api::i18n::{Formatter, tr};
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

/// What the drawing needs: the properties plus what they do not carry.
struct Geometry {
    p: SectionProperties,
    /// Root radius (rolled I from a catalog), m.
    r: f64,
    /// Flange slope (tapered flanges), fraction.
    slope: f64,
    /// Wall thickness of hollow sections, m.
    wall: Option<f64>,
    /// A round solid (round bar).
    round: bool,
    /// Table name and status for catalog sections.
    source: Option<(&'static str, &'static str)>,
}

fn geometry(section: &SectionRef) -> Option<Geometry> {
    use app_api::steel_domain::{catalog, shape};
    let (p, r, slope, round, source) = match section {
        SectionRef::Catalog { designation } => {
            let (file, row) = catalog::entry(designation)?;
            (
                app_api::environment::section::of_shape(row)?,
                row.r.unwrap_or(0.0) * 1e-3,
                file.flange_slope / 100.0,
                false,
                Some((file.name.as_str(), file.status.as_str())),
            )
        }
        SectionRef::Parametric(ps) => (
            app_api::environment::section::of_parametric(ps).ok()?,
            0.0,
            0.0,
            matches!(ps, ParametricSection::RoundBar { .. }),
            None,
        ),
        SectionRef::Rectangular { b, h } => (
            app_api::concrete_domain::rect_props(*b, *h),
            0.0,
            0.0,
            false,
            None,
        ),
    };
    if !(p.depth > 0.0 && p.width > 0.0) {
        return None;
    }
    Some(Geometry {
        wall: shape::wall_thickness(&p),
        p,
        r,
        slope,
        round,
        source,
    })
}

/// Maps section coordinates (m, origin at the centroid, y up) to the screen.
struct View {
    c: Pos2,
    k: f32,
}

impl View {
    fn at(&self, x: f64, y: f64) -> Pos2 {
        pos2(self.c.x + x as f32 * self.k, self.c.y - y as f32 * self.k)
    }
}

/// Filled convex polygon in section coordinates.
fn poly(sh: &mut Vec<Shape>, v: &View, pts: &[(f64, f64)], fill: Color32) {
    let pts: Vec<Pos2> = pts.iter().map(|(x, y)| v.at(*x, *y)).collect();
    sh.push(Shape::convex_polygon(pts, fill, Stroke::NONE));
}

/// The outline of an I shape (closed, counter-clockwise), with its fillets and tapered flanges.
fn i_outline(g: &Geometry, d: f64, bf: f64, tw: f64, tf: f64) -> Vec<(f64, f64)> {
    let (b, h, w) = (bf / 2.0, d / 2.0, tw / 2.0);
    // flange thickness at a distance x from the axis: the mean tf at mid-outstand
    let t = |x: f64| tf + g.slope * ((b + w) / 2.0 - x);
    let r = g.r.min((b - w) * 0.9).min((h - t(w)) * 0.9).max(0.0);
    let arc = |cx: f64, cy: f64, a0: f64, a1: f64| -> Vec<(f64, f64)> {
        (0..=6)
            .map(|i| {
                let a = a0 + (a1 - a0) * i as f64 / 6.0;
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect()
    };
    use std::f64::consts::{FRAC_PI_2, PI};
    let mut q = vec![(-b, -h), (b, -h), (b, -h + t(b))];
    // bottom right fillet: from the flange to the web
    q.extend(arc(w + r, -h + t(w) + r, -FRAC_PI_2, -PI));
    q.extend(arc(w + r, h - t(w) - r, PI, FRAC_PI_2));
    q.extend([(b, h - t(b)), (b, h), (-b, h), (-b, h - t(b))]);
    q.extend(arc(-w - r, h - t(w) - r, FRAC_PI_2, 0.0));
    q.extend(arc(-w - r, -h + t(w) + r, 0.0, -FRAC_PI_2));
    q.push((-b, -h + t(b)));
    q
}

/// Draws the section in `rect`, to scale, with its depth and width dimensioned.
fn draw(ui: &Ui, rect: Rect, g: &Geometry, f: &Formatter) {
    let tk = crate::theme::of(ui);
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 6.0, tk.bg_input);
    let (d, bf) = (g.p.depth, g.p.width);
    // room for the depth's dimension on the right and the width's below
    let inner = Rect::from_min_max(rect.min + vec2(14.0, 12.0), rect.max - vec2(46.0, 30.0));
    let k = (inner.width() / bf as f32).min(inner.height() / d as f32);
    let v = View {
        c: inner.center(),
        k,
    };
    let fill = tk.accent.gamma_multiply(0.55);
    let edge = Stroke::new(1.2, tk.accent);
    let hole = tk.bg_input;
    let mut sh = Vec::new();
    let (b, h) = (bf / 2.0, d / 2.0);
    let rect_pts = |b: f64, h: f64| vec![(-b, -h), (b, -h), (b, h), (-b, h)];
    match (g.p.shape, g.p.web_thickness, g.wall) {
        (ShapeClass::Channel | ShapeClass::LippedChannel, _, _) => {
            let extra = app_api::section_outline::Extra {
                r: 0.0,
                slope: 0.0,
                round: false,
            };
            let ring = app_api::section_outline::rings_of(&g.p, &extra).outer;
            let pts: Vec<glam::DVec2> = ring.iter().map(|p| glam::DVec2::from(*p)).collect();
            for t in solids::polygon::triangulate_with_holes(&pts, &[]) {
                poly(&mut sh, &v, &t.map(|p| (p.x, p.y)), fill);
            }
            let mut l: Vec<Pos2> = ring.iter().map(|p| v.at(p[0], p[1])).collect();
            l.push(l[0]);
            sh.push(Shape::line(l, edge));
        }
        (ShapeClass::I, Some(tw), _) => {
            let tf = g
                .p
                .flange_thickness
                .unwrap_or_else(|| ((g.p.area - d * tw) / (2.0 * (bf - tw))).clamp(0.002, d / 4.0));
            let outline = i_outline(g, d, bf, tw, tf);
            // fill in convex pieces: the flanges, the web, the fillet fans
            let w = tw / 2.0;
            let t = |x: f64| tf + g.slope * ((b + w) / 2.0 - x);
            poly(
                &mut sh,
                &v,
                &[
                    (-b, -h),
                    (b, -h),
                    (b, -h + t(b)),
                    (w, -h + t(w)),
                    (-w, -h + t(w)),
                    (-b, -h + t(b)),
                ],
                fill,
            );
            poly(
                &mut sh,
                &v,
                &[
                    (-b, h - t(b)),
                    (-w, h - t(w)),
                    (w, h - t(w)),
                    (b, h - t(b)),
                    (b, h),
                    (-b, h),
                ],
                fill,
            );
            poly(&mut sh, &v, &rect_pts(w, h - t(w) + 1e-9), fill);
            // fillets: fan from each web-flange corner over the outline's arc points
            for (cx, cy) in [
                (w, -h + t(w)),
                (w, h - t(w)),
                (-w, h - t(w)),
                (-w, -h + t(w)),
            ] {
                let near: Vec<&(f64, f64)> = outline
                    .iter()
                    .filter(|(x, y)| {
                        (x - cx).abs() <= g.r * 1.01 + 1e-9 && (y - cy).abs() <= g.r * 1.01 + 1e-9
                    })
                    .collect();
                for pair in near.windows(2) {
                    poly(&mut sh, &v, &[(cx, cy), *pair[0], *pair[1]], fill);
                }
            }
            let mut line: Vec<Pos2> = outline.iter().map(|(x, y)| v.at(*x, *y)).collect();
            line.push(line[0]);
            sh.push(Shape::line(line, edge));
        }
        (ShapeClass::Chs, _, Some(t)) => {
            let r = (h * k as f64) as f32;
            sh.push(Shape::circle_filled(v.at(0.0, 0.0), r, fill));
            sh.push(Shape::circle_filled(
                v.at(0.0, 0.0),
                r - (t * k as f64) as f32,
                hole,
            ));
            sh.push(Shape::circle_stroke(v.at(0.0, 0.0), r, edge));
            sh.push(Shape::circle_stroke(
                v.at(0.0, 0.0),
                r - (t * k as f64) as f32,
                edge,
            ));
        }
        (ShapeClass::Rhs, _, Some(t)) => {
            poly(&mut sh, &v, &rect_pts(b, h), fill);
            poly(&mut sh, &v, &rect_pts(b - t, h - t), hole);
            for (bb, hh) in [(b, h), (b - t, h - t)] {
                let mut l: Vec<Pos2> = rect_pts(bb, hh).iter().map(|(x, y)| v.at(*x, *y)).collect();
                l.push(l[0]);
                sh.push(Shape::line(l, edge));
            }
        }
        _ if g.round => {
            let r = (h * k as f64) as f32;
            sh.push(Shape::circle_filled(v.at(0.0, 0.0), r, fill));
            sh.push(Shape::circle_stroke(v.at(0.0, 0.0), r, edge));
        }
        _ => {
            poly(&mut sh, &v, &rect_pts(b, h), fill);
            let mut l: Vec<Pos2> = rect_pts(b, h).iter().map(|(x, y)| v.at(*x, *y)).collect();
            l.push(l[0]);
            sh.push(Shape::line(l, edge));
        }
    }
    p.extend(sh);
    // dimensions: the depth on the right, the width below
    let dim = Stroke::new(0.8, tk.text_weak);
    let font = FontId::proportional(10.5);
    let mm = |x: f64| f.number(x * 1000.0, if x * 1000.0 < 20.0 { 1 } else { 0 });
    let (top, bot) = (v.at(b, h), v.at(b, -h));
    let xr = top.x + 12.0;
    p.line_segment([pos2(xr, top.y), pos2(xr, bot.y)], dim);
    for y in [top.y, bot.y] {
        p.line_segment([pos2(top.x + 3.0, y), pos2(xr + 4.0, y)], dim);
    }
    p.text(
        pos2(xr + 5.0, (top.y + bot.y) / 2.0),
        Align2::LEFT_CENTER,
        mm(d),
        font.clone(),
        tk.text,
    );
    let (l, r) = (v.at(-b, -h), v.at(b, -h));
    let yb = l.y + 10.0;
    p.line_segment([pos2(l.x, yb), pos2(r.x, yb)], dim);
    for x in [l.x, r.x] {
        p.line_segment([pos2(x, l.y + 3.0), pos2(x, yb + 4.0)], dim);
    }
    p.text(
        pos2((l.x + r.x) / 2.0, yb + 2.0),
        Align2::CENTER_TOP,
        mm(bf),
        font,
        tk.text,
    );
}

/// The properties beside the drawing: dimensions, mass and section properties.
fn table(ui: &mut Ui, g: &Geometry, f: &Formatter, steel: bool) {
    let p = &g.p;
    let mm = |x: f64| f.number(x * 1000.0, if x * 1000.0 < 20.0 { 2 } else { 1 });
    let mut rows: Vec<(String, String)> = vec![("d".into(), format!("{} mm", mm(p.depth)))];
    let b_label = if p.shape == ShapeClass::I && p.web_thickness.is_some() {
        "bf"
    } else {
        "b"
    };
    rows.push((b_label.into(), format!("{} mm", mm(p.width))));
    if let (ShapeClass::I, Some(tw)) = (p.shape, p.web_thickness) {
        rows.push(("tw".into(), format!("{} mm", mm(tw))));
        if let Some(tf) = p.flange_thickness {
            rows.push(("tf".into(), format!("{} mm", mm(tf))));
        }
        if g.r > 0.0 {
            rows.push(("r".into(), format!("{} mm", mm(g.r))));
        }
    }
    if let Some(c) = p.channel {
        if c.lip > 0.0 {
            rows.push(("D".into(), format!("{} mm", mm(c.lip))));
        }
        if let Some(t) = p.web_thickness {
            rows.push(("t".into(), format!("{} mm", mm(t))));
        }
        rows.push(("ri".into(), format!("{} mm", mm(c.corner_radius))));
    }
    if let Some(t) = g.wall {
        rows.push(("t".into(), format!("{} mm", mm(t))));
    }
    if steel {
        rows.push((
            "m".into(),
            format!(
                "{} kg/m",
                f.number(p.area * app_api::steel_domain::material::DENSITY, 1)
            ),
        ));
    }
    rows.push(("A".into(), format!("{} cm²", f.number(p.area * 1e4, 1))));
    rows.push(("Ix".into(), format!("{} cm⁴", f.number(p.i_major * 1e8, 0))));
    rows.push(("Iy".into(), format!("{} cm⁴", f.number(p.i_minor * 1e8, 0))));
    rows.push((
        "Wx".into(),
        format!("{} cm³", f.number(p.w_el_major * 1e6, 1)),
    ));
    rows.push((
        "Zx".into(),
        format!("{} cm³", f.number(p.z_pl_major * 1e6, 1)),
    ));
    if let Some(j) = p.torsion_constant {
        // thin walls: a few hundredths of cm⁴
        let digits = if p.channel.is_some() { 3 } else { 2 };
        rows.push(("J".into(), format!("{} cm⁴", f.number(j * 1e8, digits))));
    }
    if let Some(c) = p.channel {
        if let Some(cw) = p.warping_constant {
            rows.push(("Cw".into(), format!("{} cm⁶", f.number(cw * 1e12, 0))));
        }
        rows.push((
            "xg".into(),
            format!("{} cm", f.number(c.centroid * 100.0, 2)),
        ));
        rows.push((
            "x0".into(),
            format!("{} cm", f.number(c.shear_centre * 100.0, 2)),
        ));
    }
    egui::Grid::new(ui.next_auto_id())
        .num_columns(2)
        .spacing(vec2(10.0, 2.0))
        .show(ui, |ui| {
            for (k, val) in rows {
                ui.label(egui::RichText::new(k).small().weak());
                ui.label(egui::RichText::new(val).small());
                ui.end_row();
            }
        });
}

/// Only the drawing, `side` wide, with the whole card (drawing and properties) on hover: for
/// narrow places such as the properties panel.
pub(crate) fn section_sketch(ui: &mut Ui, section: &SectionRef, f: &Formatter, side: f32) {
    let Some(g) = geometry(section) else {
        ui.weak("—");
        return;
    };
    let side = side.clamp(60.0, 160.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(side, side * 0.8), Sense::hover());
    draw(ui, rect, &g, f);
    resp.on_hover_ui(|ui| section_card(ui, section, f, 400.0));
}

/// The section card: drawing and properties side by side, with the table it comes from.
/// `width` is the space available; nothing is drawn for an unknown section.
pub(crate) fn section_card(ui: &mut Ui, section: &SectionRef, f: &Formatter, width: f32) {
    let Some(g) = geometry(section) else {
        ui.weak("—");
        return;
    };
    let steel = !matches!(section, SectionRef::Rectangular { .. });
    let l = f.locale;
    ui.horizontal_top(|ui| {
        let side = (width * 0.48).clamp(140.0, 220.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
        draw(ui, rect, &g, f);
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(section.to_string()).strong());
            let kind = match (g.p.shape, g.p.fabrication, g.slope > 0.0) {
                (ShapeClass::I, _, true) => Some("ui.section.tapered"),
                (ShapeClass::I, Fabrication::Welded, _) => Some("ui.section.welded"),
                (ShapeClass::I, _, _) if steel => Some("ui.section.rolled"),
                (ShapeClass::Rhs | ShapeClass::Chs, _, _) => Some("ui.section.hollow"),
                (ShapeClass::Channel | ShapeClass::LippedChannel, _, _) => {
                    Some("ui.section.cold_formed")
                }
                _ => None,
            };
            if let Some(k) = kind {
                ui.label(egui::RichText::new(tr(l, k, &[])).small().weak());
            }
            table(ui, &g, f, steel);
            if let Some((name, status)) = g.source {
                let key = if status == "official" {
                    "ui.section.official"
                } else {
                    "ui.section.illustrative"
                };
                let tk = crate::theme::of(ui);
                ui.label(
                    egui::RichText::new(tr(l, key, &[]))
                        .small()
                        .color(if status == "official" { tk.ok } else { tk.warn }),
                )
                .on_hover_text(name);
            }
        });
    });
}

/// The card of a catalog plate: its physical parameters (thickness and tolerance, mass, the
/// sheets it comes in, the grades it is supplied in) and the catalog it comes from.
pub(crate) fn plate_card(
    ui: &mut Ui,
    p: &app_api::steel_domain::catalog::Plate,
    series: app_api::steel_domain::catalog::PlateSeries,
    l: app_api::i18n::Locale,
) {
    use app_api::steel_domain::catalog::mm_text;
    let t = |k: &str| tr(l, k, &[]);
    let list = |v: &[f64]| {
        v.iter()
            .map(|x| mm_text(x * 1e-3))
            .collect::<Vec<_>>()
            .join(" · ")
    };
    ui.set_max_width(320.0);
    ui.label(egui::RichText::new(&p.designation).strong());
    ui.label(egui::RichText::new(series.name()).small().weak());
    ui.add_space(4.0);
    let thickness = match p.tolerance {
        Some([lo, hi]) => format!("{} mm  ({lo:+} / {hi:+})", mm_text(p.thickness())),
        None => format!("{} mm", mm_text(p.thickness())),
    };
    let rows = [
        (t("ui.plate.thickness"), thickness),
        (t("ui.plate.mass"), format!("{:.1} kg/m²", p.mass_per_m2())),
        (t("ui.plate.widths"), format!("{} mm", list(&p.widths))),
        (t("ui.plate.lengths"), format!("{} mm", list(&p.lengths))),
        (t("ui.plate.grades"), p.grades.join(" · ")),
    ];
    egui::Grid::new(("plate-card", &p.designation))
        .num_columns(2)
        .spacing([12.0, 2.0])
        .show(ui, |ui| {
            for (k, v) in rows {
                ui.label(egui::RichText::new(k).weak());
                ui.label(v);
                ui.end_row();
            }
        });
    let tk = crate::theme::of(ui);
    let (key, col) = if series.status() == "official" {
        ("ui.section.official", tk.ok)
    } else {
        ("ui.section.illustrative", tk.warn)
    };
    ui.label(egui::RichText::new(t(key)).small().color(col))
        .on_hover_text(series.source());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every outline closes and stays inside the section's box, including tapered flanges and
    /// fillets.
    #[test]
    fn outlines_fit_the_section() {
        for d in ["W250x25.3", "I127x14.8", "CVS300x47", "IPE300"] {
            let s = SectionRef::Catalog {
                designation: d.into(),
            };
            let g = geometry(&s).expect(d);
            let p = &g.p;
            let o = i_outline(
                &g,
                p.depth,
                p.width,
                p.web_thickness.unwrap(),
                p.flange_thickness.unwrap(),
            );
            assert!(o.len() > 12, "{d}");
            for (x, y) in o {
                assert!(
                    x.abs() <= p.width / 2.0 + 1e-9 && y.abs() <= p.depth / 2.0 + 1e-9,
                    "{d}"
                );
            }
        }
        let rhs = SectionRef::Parametric(ParametricSection::parse("RHS 200x100x8").unwrap());
        assert!((geometry(&rhs).unwrap().wall.unwrap() - 0.008).abs() < 1e-9);
        let rb = SectionRef::Parametric(ParametricSection::parse("RB 25").unwrap());
        assert!(geometry(&rb).unwrap().round);
    }
}
