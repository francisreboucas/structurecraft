//! The outline of a member's cross-section, as the 3D solids and the section drawings share it:
//! the outer ring (counter-clockwise), the holes (clockwise) and whether its sides include arcs
//! (root fillets, round and hollow circular sections), whose facets the 3D view shades as one
//! smooth surface. Coordinates in metres, origin at the centre of the section's box, x across
//! the width and y up the depth.

use core_bim::{ChannelGeometry, ParametricSection, SectionProperties, SectionRef, ShapeClass};

/// Sides of a full circle (round bars, circular hollow sections).
pub const CIRCLE_SIDES: usize = 24;
/// Facets of a quarter-circle root fillet.
pub const FILLET_SIDES: usize = 6;

/// A section's rings.
#[derive(Debug, Clone, PartialEq)]
pub struct SectionRings {
    /// The outer boundary, counter-clockwise.
    pub outer: Vec<[f64; 2]>,
    /// Holes (hollow sections), clockwise.
    pub holes: Vec<Vec<[f64; 2]>>,
    /// Some sides are facets of arcs.
    pub curved: bool,
}

/// What the outline needs beyond the section's properties.
#[derive(Debug, Clone, Copy)]
pub struct Extra {
    /// Root radius of a rolled I from a catalog (m).
    pub r: f64,
    /// Flange slope of tapered flanges (fraction).
    pub slope: f64,
    /// A solid round (round bar).
    pub round: bool,
}

/// The properties and extra data of a section, from the catalogs or its dimensions.
pub fn properties(section: &SectionRef) -> Option<(SectionProperties, Extra)> {
    use environment::section;
    use steel_domain::catalog;
    let (p, extra) = match section {
        SectionRef::Catalog { designation } => {
            let (file, row) = catalog::entry(designation)?;
            (
                section::of_shape(row)?,
                Extra {
                    r: row.r.unwrap_or(0.0) * 1e-3,
                    slope: file.flange_slope / 100.0,
                    round: false,
                },
            )
        }
        SectionRef::Parametric(ps) => (
            section::of_parametric(ps).ok()?,
            Extra {
                r: 0.0,
                slope: 0.0,
                round: matches!(ps, ParametricSection::RoundBar { .. }),
            },
        ),
        SectionRef::Rectangular { b, h } => (
            concrete_domain::rect_props(*b, *h),
            Extra {
                r: 0.0,
                slope: 0.0,
                round: false,
            },
        ),
    };
    (p.depth > 0.0 && p.width > 0.0).then_some((p, extra))
}

/// Flange thickness of an I: the table's, else estimated from the area.
pub fn flange_thickness(p: &SectionProperties, tw: f64) -> f64 {
    p.flange_thickness.unwrap_or_else(|| {
        ((p.area - p.depth * tw) / (2.0 * (p.width - tw))).clamp(0.002, p.depth / 4.0)
    })
}

/// The outline of an I shape (closed, counter-clockwise), with its root fillets and tapered
/// flanges.
pub fn i_outline(e: &Extra, d: f64, bf: f64, tw: f64, tf: f64) -> Vec<[f64; 2]> {
    let (b, h, w) = (bf / 2.0, d / 2.0, tw / 2.0);
    // flange thickness at a distance x from the axis: the mean tf at mid-outstand
    let t = |x: f64| tf + e.slope * ((b + w) / 2.0 - x);
    let r = e.r.min((b - w) * 0.9).min((h - t(w)) * 0.9).max(0.0);
    let arc = |cx: f64, cy: f64, a0: f64, a1: f64| -> Vec<[f64; 2]> {
        if r <= 0.0 {
            // no fillet: the corner itself
            return vec![[cx, cy]];
        }
        (0..=FILLET_SIDES)
            .map(|i| {
                let a = a0 + (a1 - a0) * i as f64 / FILLET_SIDES as f64;
                [cx + r * a.cos(), cy + r * a.sin()]
            })
            .collect()
    };
    use std::f64::consts::{FRAC_PI_2, PI};
    let mut q = vec![[-b, -h], [b, -h], [b, -h + t(b)]];
    // bottom right fillet: from the flange to the web
    q.extend(arc(w + r, -h + t(w) + r, -FRAC_PI_2, -PI));
    q.extend(arc(w + r, h - t(w) - r, PI, FRAC_PI_2));
    q.extend([[b, h - t(b)], [b, h], [-b, h], [-b, h - t(b)]]);
    q.extend(arc(-w - r, h - t(w) - r, FRAC_PI_2, 0.0));
    q.extend(arc(-w - r, -h + t(w) + r, 0.0, -FRAC_PI_2));
    q.push([-b, -h + t(b)]);
    q.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-12 && (a[1] - b[1]).abs() < 1e-12);
    q
}

/// The outline of a cold-formed channel (closed, counter-clockwise), the web on the left, with
/// its rounded corners.
fn channel_outline(c: &ChannelGeometry, h: f64, b: f64, t: f64) -> Vec<[f64; 2]> {
    use std::f64::consts::{FRAC_PI_2, PI};
    let (x0, x1, top) = (-b / 2.0, b / 2.0, h / 2.0);
    let ro = c.corner_radius + t;
    // the upper half from mid-web, first the outer face, then back along the inner one
    let arc = |q: &mut Vec<[f64; 2]>, cx: f64, r: f64, from: f64, to: f64| {
        for i in 0..=FILLET_SIDES {
            let a = from + (to - from) * i as f64 / FILLET_SIDES as f64;
            q.push([cx + r * a.cos(), top - ro + r * a.sin()]);
        }
    };
    let mut half = vec![];
    arc(&mut half, x0 + ro, ro, PI, FRAC_PI_2);
    if c.lip > 0.0 {
        arc(&mut half, x1 - ro, ro, FRAC_PI_2, 0.0);
        half.extend([[x1, top - c.lip], [x1 - t, top - c.lip]]);
        arc(&mut half, x1 - ro, c.corner_radius, 0.0, FRAC_PI_2);
    } else {
        half.extend([[x1, top], [x1, top - t]]);
    }
    arc(&mut half, x0 + ro, c.corner_radius, FRAC_PI_2, PI);
    // the lower half mirrors it; reversed, the ring runs counter-clockwise
    let mut q: Vec<[f64; 2]> = half.iter().map(|p| [p[0], -p[1]]).collect();
    q.extend(half.iter().rev());
    q.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-12 && (a[1] - b[1]).abs() < 1e-12);
    q
}

fn rect(b: f64, h: f64) -> Vec<[f64; 2]> {
    vec![[-b, -h], [b, -h], [b, h], [-b, h]]
}

fn circle(r: f64) -> Vec<[f64; 2]> {
    (0..CIRCLE_SIDES)
        .map(|i| {
            let a = i as f64 / CIRCLE_SIDES as f64 * std::f64::consts::TAU;
            [r * a.cos(), r * a.sin()]
        })
        .collect()
}

fn reversed(mut v: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    v.reverse();
    v
}

/// The rings of a section: I shapes with their fillets, cold-formed channels with their corners,
/// hollow sections with their hole, round bars as circles, anything else as its bounding rectangle.
pub fn rings(section: &SectionRef) -> Option<SectionRings> {
    let (p, e) = properties(section)?;
    Some(rings_of(&p, &e))
}

/// [`rings`] from properties already resolved.
pub fn rings_of(p: &SectionProperties, e: &Extra) -> SectionRings {
    let (d, bf) = (p.depth, p.width);
    let (b, h) = (bf / 2.0, d / 2.0);
    let wall = steel_domain::shape::wall_thickness(p);
    if let (Some(c), Some(t)) = (&p.channel, p.web_thickness) {
        return SectionRings {
            outer: channel_outline(c, d, bf, t),
            holes: vec![],
            curved: true,
        };
    }
    match (p.shape, p.web_thickness, wall) {
        (ShapeClass::I, Some(tw), _) if tw < bf => {
            let tf = flange_thickness(p, tw);
            SectionRings {
                outer: i_outline(e, d, bf, tw, tf),
                holes: vec![],
                curved: e.r > 0.0,
            }
        }
        (ShapeClass::Chs, _, Some(t)) if t < h => SectionRings {
            outer: circle(h),
            holes: vec![reversed(circle(h - t))],
            curved: true,
        },
        (ShapeClass::Rhs, _, Some(t)) if t < b.min(h) => SectionRings {
            outer: rect(b, h),
            holes: vec![reversed(rect(b - t, h - t))],
            curved: false,
        },
        _ if e.round => SectionRings {
            outer: circle(h),
            holes: vec![],
            curved: true,
        },
        _ => SectionRings {
            outer: rect(b, h),
            holes: vec![],
            curved: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(ring: &[[f64; 2]]) -> f64 {
        (0..ring.len())
            .map(|i| {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum::<f64>()
            / 2.0
    }

    /// The rings have the section's area: an I from its plates and fillets, a hollow section
    /// less its hole, a round bar close to the circle's; outer rings counter-clockwise, holes
    /// clockwise.
    #[test]
    fn rings_have_the_sections_area() {
        let w = rings(&SectionRef::Catalog {
            designation: "W250x25.3".into(),
        })
        .unwrap();
        let a = area(&w.outer);
        assert!(w.curved && a > 0.0);
        // within 3 % of the table's area (the fillets are chords)
        let table = steel_domain::catalog::lookup("W250x25.3").unwrap().area;
        assert!((a - table).abs() / table < 0.03, "{a} vs {table}");
        let chs = rings(&SectionRef::Parametric(ParametricSection::Chs {
            d: 0.1,
            t: 0.005,
        }))
        .unwrap();
        assert!(area(&chs.outer) > 0.0 && area(&chs.holes[0]) < 0.0);
        let net = area(&chs.outer) + area(&chs.holes[0]);
        let exact = std::f64::consts::PI * (0.05f64.powi(2) - 0.045f64.powi(2));
        assert!((net - exact).abs() / exact < 0.02);
        for d in ["U 150x50x3", "Ue 200x75x25x2.65", "U 200x75x8"] {
            let p = ParametricSection::parse(d).unwrap();
            let r = rings(&SectionRef::Parametric(p)).unwrap();
            let a = area(&r.outer);
            let exact = environment::section::of_parametric(&p).unwrap().area;
            assert!((a - exact).abs() / exact < 0.005, "{d}: {a} vs {exact}");
        }
        let rb = rings(&SectionRef::Parametric(ParametricSection::RoundBar {
            d: 0.02,
        }))
        .unwrap();
        assert!(rb.curved && rb.holes.is_empty());
        let c = rings(&SectionRef::Rectangular { b: 0.2, h: 0.4 }).unwrap();
        assert!((area(&c.outer) - 0.08).abs() < 1e-12 && !c.curved);
    }
}
