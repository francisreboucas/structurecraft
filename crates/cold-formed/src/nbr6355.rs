//! Geometric properties of the sections of ABNT NBR 6355:2012 (RFC 0020, 5.3).
//!
//! They are computed from the dimensions, never read from a table, by the linear method: the
//! whole material lies on the middle line, with its corners as arcs. The second moments of the
//! wall about its own middle line are left out, as in the standard.
//!
//! The tables of the standard take sharp corners for the shear centre and the warping constant.
//! Here the corners are round in every property, which gives a lower warping constant.

use crate::{InvalidSection, Section};
use std::f64::consts::PI;

/// Properties of the gross section, in SI. x is the major axis, the axis of symmetry of a channel,
/// and y the minor one. Distances run along x.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Properties {
    pub area: f64,
    /// Centroid from the outer face of the web.
    pub centroid: f64,
    pub ix: f64,
    pub iy: f64,
    /// Elastic modulus about the major axis.
    pub wx: f64,
    /// Plastic modulus about the major axis.
    pub zx: f64,
    /// Elastic modulus about the minor axis for the outer face of the web.
    pub wy_web: f64,
    /// Elastic modulus about the minor axis for the free side of the flanges.
    pub wy_free: f64,
    /// Torsion constant.
    pub j: f64,
    /// Distance from the centroid to the shear centre, which is on the web's side.
    pub x0: f64,
    /// Warping constant.
    pub cw: f64,
    /// Polar radius of gyration about the shear centre.
    pub r0: f64,
}

/// The properties of a section, standard or not.
pub fn properties(section: Section) -> Result<Properties, InvalidSection> {
    section.validate()?;
    let [h, b, d, t, r] = section.dimensions();
    Ok(from_middle_line(h, b, d, t, r + t / 2.0))
}

/// Straight pieces that stand for a quarter-circle corner: its length is short by 0.01 %.
const CORNER_PIECES: usize = 32;

/// Upper half of the middle line, from mid-web to the free end: x from the outer face of the web,
/// y from the axis of symmetry. `d` is the lip (0 in a plain channel) and `rm` the radius of the
/// corners at the middle line; 0 gives sharp corners.
fn middle_line(h: f64, b: f64, d: f64, t: f64, rm: f64) -> Vec<[f64; 2]> {
    let (web, top) = (t / 2.0, h / 2.0 - t / 2.0);
    let mut line = vec![[web, 0.0]];
    let mut corner = |cx: f64, cy: f64, from: f64| {
        for i in 0..=CORNER_PIECES {
            let a = from - PI / 2.0 * i as f64 / CORNER_PIECES as f64;
            line.push([cx + rm * a.cos(), cy + rm * a.sin()]);
        }
    };
    corner(web + rm, top - rm, PI);
    if d > 0.0 {
        let lip = b - t / 2.0;
        corner(lip - rm, top - rm, PI / 2.0);
        line.push([lip, h / 2.0 - d]);
    } else {
        line.push([b, top]);
    }
    line
}

/// ∫ f·g ds over a straight piece of length `l` on which f and g vary linearly.
fn product(l: f64, f: [f64; 2], g: [f64; 2]) -> f64 {
    l / 6.0 * (2.0 * f[0] * g[0] + 2.0 * f[1] * g[1] + f[0] * g[1] + f[1] * g[0])
}

fn from_middle_line(h: f64, b: f64, d: f64, t: f64, rm: f64) -> Properties {
    let line = middle_line(h, b, d, t, rm);
    let (mut length, mut sx, mut sy) = (0.0, 0.0, 0.0);
    let (mut sxx, mut syy, mut swy) = (0.0, 0.0, 0.0);
    // The sectorial coordinate about mid-web on the outer face. It is zero at mid-web and
    // antisymmetric, so its mean over the section is zero.
    let mut omega = vec![0.0];
    for (i, p) in line.windows(2).enumerate() {
        let ([x0, y0], [x1, y1]) = (p[0], p[1]);
        let l = (x1 - x0).hypot(y1 - y0);
        length += l;
        sx += l * (x0 + x1) / 2.0;
        sy += l * (y0 + y1) / 2.0;
        sxx += product(l, [x0, x1], [x0, x1]);
        syy += product(l, [y0, y1], [y0, y1]);
        omega.push(omega[i] + x0 * y1 - x1 * y0);
        swy += product(l, [omega[i], omega[i + 1]], [y0, y1]);
    }
    let centroid = sx / length;
    // The shear centre is the pole for which ∫ω·y ds = 0.
    let pole = swy / syy;
    let sww: f64 = line
        .windows(2)
        .enumerate()
        .map(|(i, p)| {
            let l = (p[1][0] - p[0][0]).hypot(p[1][1] - p[0][1]);
            let w = [omega[i] - pole * p[0][1], omega[i + 1] - pole * p[1][1]];
            product(l, w, w)
        })
        .sum();
    // The line is half of the section.
    let area = 2.0 * t * length;
    let ix = 2.0 * t * syy;
    let iy = 2.0 * t * (sxx - length * centroid * centroid);
    let x0 = centroid - pole;
    Properties {
        area,
        centroid,
        ix,
        iy,
        wx: 2.0 * ix / h,
        zx: 2.0 * t * sy,
        wy_web: iy / centroid,
        wy_free: iy / (b - centroid),
        j: area * t * t / 3.0,
        x0,
        cw: 2.0 * t * sww,
        r0: ((ix + iy) / area + x0 * x0).sqrt(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A section in millimetres with the inner radius of NBR 6355: t up to 6.3 mm, 1.5·t above.
    fn section([h, b, d, t]: [f64; 4]) -> Section {
        let r = if t <= 6.3 { t } else { 1.5 * t };
        let [h, b, d, t, r] = [h, b, d, t, r].map(|x| x * 1e-3);
        if d > 0.0 {
            Section::LippedChannel { h, b, d, t, r }
        } else {
            Section::Channel { h, b, t, r }
        }
    }

    /// Source: ABNT NBR 6355:2012, Tables A.2 and A.3. h, b, d and t (mm), then A (cm²), Ix (cm⁴),
    /// Wx (cm³), xg (cm), Iy (cm⁴), Wy (cm³), x0 (cm) and Cw (cm⁶). Its Ix is up to 0.3 % high,
    /// since the standard writes 0.042 for 1/24.
    #[rustfmt::skip]
    const TABLES: [([f64; 4], [f64; 8]); 8] = [
        ([50.0, 25.0, 0.0, 1.2], [1.15, 4.54, 1.82, 0.68, 0.72, 0.39, 1.54, 3.03]),
        ([150.0, 50.0, 0.0, 3.0], [7.2, 230.76, 30.77, 1.13, 15.87, 4.1, 2.59, 618.42]),
        ([200.0, 75.0, 0.0, 8.0], [25.62, 1414.39, 141.44, 1.99, 126.56, 22.95, 4.03, 8497.13]),
        ([300.0, 100.0, 0.0, 4.75], [23.01, 2982.71, 198.85, 2.21, 205.2, 26.33, 5.21, 32191.74]),
        ([50.0, 25.0, 10.0, 1.2], [1.35, 5.24, 2.09, 0.93, 1.23, 0.78, 2.17, 8.13]),
        ([150.0, 60.0, 20.0, 2.0], [5.94, 207.59, 27.68, 1.93, 30.02, 7.37, 4.66, 1498.57]),
        ([200.0, 75.0, 25.0, 2.65], [10.14, 621.67, 62.17, 2.33, 78.69, 15.23, 5.67, 6862.49]),
        ([300.0, 85.0, 25.0, 6.3], [30.15, 3762.03, 250.8, 2.19, 235.82, 37.4, 5.16, 43837.92]),
    ];

    #[test]
    fn channels_match_the_tables() {
        for (dimensions, [area, ix, wx, xg, iy, wy, x0, cw]) in TABLES {
            let p = properties(section(dimensions)).unwrap();
            for (what, got, expected) in [
                ("A", p.area * 1e4, area),
                ("Ix", p.ix * 1e8, ix),
                ("Wx", p.wx * 1e6, wx),
                ("xg", p.centroid * 1e2, xg),
                ("Iy", p.iy * 1e8, iy),
                ("Wy", p.wy_free * 1e6, wy),
            ] {
                // 0.4 %, besides the rounding of the printed value.
                assert!(
                    (got - expected).abs() < 0.004 * expected + 0.005,
                    "{dimensions:?}: {what} {got}, expected {expected}"
                );
            }
            // The shear centre and Cw of the tables are those of sharp corners. The shear centre
            // is given from the centroid of the rounded section.
            let [h, b, d, t] = dimensions.map(|x| x * 1e-3);
            let sharp = from_middle_line(h, b, d, t, 0.0);
            let shear_centre = (p.centroid - sharp.centroid + sharp.x0) * 1e2;
            assert!(
                (shear_centre - x0).abs() < 0.0051,
                "{dimensions:?}: x0 {shear_centre}, expected {x0}"
            );
            let warping = sharp.cw * 1e12;
            assert!(
                (warping - cw).abs() < 5e-4 * cw + 0.0051,
                "{dimensions:?}: Cw {warping}, expected {cw}"
            );
            assert!(p.cw < sharp.cw, "{dimensions:?}");
        }
    }

    /// U 100×50×2 with sharp corners, by hand on its middle line (a = 98 mm, b = 49 mm): the
    /// shear centre is 3b²/(a + 6b) outside the web, Cw = t·a²·b³/12·(2a + 3b)/(a + 6b),
    /// Zx = t·(a²/4 + a·b) and J = t³·(a + 2b)/3.
    #[test]
    fn a_sharp_channel_matches_the_closed_forms() {
        let (a, b, t) = (0.098, 0.049, 0.002);
        let p = from_middle_line(0.1, 0.05, 0.0, t, 0.0);
        let close = |got: f64, expected: f64| (got / expected - 1.0).abs() < 1e-9;
        assert!(close(
            p.x0 - (p.centroid - t / 2.0),
            3.0 * b * b / (a + 6.0 * b)
        ));
        let cw = t * a * a * b.powi(3) / 12.0 * (2.0 * a + 3.0 * b) / (a + 6.0 * b);
        assert!(close(p.cw, cw));
        assert!(close(p.zx, t * (a * a / 4.0 + a * b)));
        assert!(close(p.j, t.powi(3) * (a + 2.0 * b) / 3.0));
        assert!(close(p.wy_web * p.centroid, p.iy));
        let polar = (p.ix + p.iy) / p.area + p.x0 * p.x0;
        assert!(close(p.r0 * p.r0, polar));
    }

    /// The length of the middle line with true arcs, by hand, for Ue 200×75×25×2.65.
    #[test]
    fn the_corners_are_arcs() {
        let [h, b, d, t] = [0.2, 0.075, 0.025, 0.00265];
        let corner = 2.0 * t; // r + t with r = t
        let flats = (h - 2.0 * corner) + 2.0 * (b - 2.0 * corner) + 2.0 * (d - corner);
        let area = t * (flats + 4.0 * PI / 2.0 * 1.5 * t);
        let p = properties(section([200.0, 75.0, 25.0, 2.65])).unwrap();
        assert!((p.area / area - 1.0).abs() < 1e-5);
    }

    #[test]
    fn impossible_sections_are_refused() {
        assert!(properties(section([150.0, 60.0, 3.0, 2.0])).is_err());
        assert!(properties(section([100.0, 9.0, 0.0, 5.0])).is_err());
    }
}
