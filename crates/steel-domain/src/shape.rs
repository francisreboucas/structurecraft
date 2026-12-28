//! Section geometry shared by the steel design codes.
//!
//! - [`IShape`]: derived properties of doubly symmetric I shapes (rolled or welded): flange
//!   thickness (exact when the catalog or the parametric section gives it, otherwise estimated
//!   from the area), clear web height, torsion and warping constants, radii of gyration and the
//!   minor-axis plastic modulus.
//! - [`parametric`], [`i_from_dims`], [`rhs`], [`chs`]: exact properties from dimensions
//!   (RFC 0003), used for parametric sections and catalog rows given by their dimensions.

use std::f64::consts::PI;

use core_bim::{Fabrication, ParametricSection, SectionProperties, ShapeClass};

/// Geometry of an I shape (SI).
#[derive(Debug, Clone, Copy)]
pub struct IShape {
    pub d: f64,
    pub bf: f64,
    pub tw: f64,
    pub tf: f64,
    /// Clear web height d − 2tf.
    pub h: f64,
    pub area: f64,
    pub ix: f64,
    pub iy: f64,
    pub wx: f64,
    pub zx: f64,
    pub zy: f64,
    pub wy: f64,
    pub j: f64,
    pub cw: f64,
    pub rx: f64,
    pub ry: f64,
    /// Built up from welded plates (the codes classify and pick buckling curves differently).
    pub welded: bool,
}

impl IShape {
    /// `None` for sections that are not I shapes (rectangles, hollow sections, bars).
    pub fn from(s: &SectionProperties) -> Option<IShape> {
        if s.shape != ShapeClass::I {
            return None;
        }
        let tw = s.web_thickness.filter(|tw| s.width > *tw)?;
        let (d, bf) = (s.depth, s.width);
        let tf = s
            .flange_thickness
            .unwrap_or_else(|| ((s.area - d * tw) / (2.0 * (bf - tw))).clamp(0.002, d / 4.0));
        let h = d - 2.0 * tf;
        Some(IShape {
            d,
            bf,
            tw,
            tf,
            h,
            area: s.area,
            ix: s.i_major,
            iy: s.i_minor,
            wx: s.w_el_major,
            zx: s.z_pl_major,
            zy: bf * bf * tf / 2.0 + h * tw * tw / 4.0,
            wy: 2.0 * s.i_minor / bf,
            j: s.torsion_constant
                .unwrap_or((2.0 * bf * tf.powi(3) + h * tw.powi(3)) / 3.0),
            cw: s
                .warping_constant
                .unwrap_or(s.i_minor * (d - tf).powi(2) / 4.0),
            rx: (s.i_major / s.area).sqrt(),
            ry: (s.i_minor / s.area).sqrt(),
            welded: s.fabrication == Fabrication::Welded,
        })
    }
}

/// Area and centroid offset of one root fillet (the spandrel between a quarter circle of radius
/// `r` and its square): A = (1 − π/4)·r², centroid at r·(10 − 3π)/(3·(4 − π)) ≈ 0.2234·r from
/// the corner faces.
fn fillet(r: f64) -> (f64, f64) {
    let a = (1.0 - PI / 4.0) * r * r;
    let e = r * (10.0 - 3.0 * PI) / (3.0 * (4.0 - PI));
    (a, e)
}

/// Doubly symmetric I shape from its dimensions (m): depth, flange width, web and flange
/// thickness and root radius (0 for welded sections). The four fillets are counted with their
/// area at their centroid (their own second moment is neglected, < 0.1 % for rolled shapes).
/// The torsion constant of rolled shapes adds the web–flange junction term used for the
/// European tables (α·D⁴, Trahair); welded shapes use thin rectangles.
pub fn i_from_dims(
    d: f64,
    bf: f64,
    tw: f64,
    tf: f64,
    r: f64,
    fab: Fabrication,
) -> SectionProperties {
    let h = d - 2.0 * tf;
    let (af, e) = fillet(r);
    let yf = h / 2.0 - e; // fillet centroid from the major axis
    let zf = tw / 2.0 + e; // and from the minor axis
    let area = 2.0 * bf * tf + h * tw + 4.0 * af;
    let ix = (bf * d.powi(3) - (bf - tw) * h.powi(3)) / 12.0 + 4.0 * af * yf * yf;
    let iy = (2.0 * tf * bf.powi(3) + h * tw.powi(3)) / 12.0 + 4.0 * af * zf * zf;
    let zx = bf * tf * (d - tf) + tw * h * h / 4.0 + 4.0 * af * yf;
    let j = if r > 0.0 {
        let alpha = -0.042 + 0.2204 * tw / tf + 0.1355 * r / tf
            - 0.0865 * r * tw / (tf * tf)
            - 0.0725 * (tw / tf).powi(2);
        let dd = ((tf + r).powi(2) + tw * (r + tw / 4.0)) / (2.0 * r + tf);
        2.0 / 3.0 * bf * tf.powi(3) + (d - 2.0 * tf) * tw.powi(3) / 3.0 + 2.0 * alpha * dd.powi(4)
            - 0.420 * tf.powi(4)
    } else {
        (2.0 * bf * tf.powi(3) + h * tw.powi(3)) / 3.0
    };
    SectionProperties {
        area,
        i_major: ix,
        i_minor: iy,
        w_el_major: 2.0 * ix / d,
        z_pl_major: zx,
        depth: d,
        width: bf,
        web_thickness: Some(tw),
        flange_thickness: Some(tf),
        torsion_constant: Some(j),
        warping_constant: Some(iy * (d - tf).powi(2) / 4.0),
        fabrication: fab,
        shape: ShapeClass::I,
        channel: None,
    }
}

/// Rectangular hollow section h × b × t (m), sharp corners.
pub fn rhs(h: f64, b: f64, t: f64) -> SectionProperties {
    let (hi, bi) = (h - 2.0 * t, b - 2.0 * t);
    let ix = (b * h.powi(3) - bi * hi.powi(3)) / 12.0;
    let iy = (h * b.powi(3) - hi * bi.powi(3)) / 12.0;
    let (hm, bm) = (h - t, b - t);
    SectionProperties {
        area: b * h - bi * hi,
        i_major: ix,
        i_minor: iy,
        w_el_major: 2.0 * ix / h,
        z_pl_major: (b * h * h - bi * hi * hi) / 4.0,
        depth: h,
        width: b,
        web_thickness: None,
        flange_thickness: None,
        // Bredt: 4·Am²·t / perimeter of the mid-line
        torsion_constant: Some(2.0 * t * hm * hm * bm * bm / (hm + bm)),
        warping_constant: None,
        fabrication: Fabrication::Rolled,
        shape: ShapeClass::Rhs,
        channel: None,
    }
}

/// Circular hollow section d × t (m).
pub fn chs(d: f64, t: f64) -> SectionProperties {
    let di = d - 2.0 * t;
    let i = PI / 64.0 * (d.powi(4) - di.powi(4));
    SectionProperties {
        area: PI / 4.0 * (d * d - di * di),
        i_major: i,
        i_minor: i,
        w_el_major: 2.0 * i / d,
        z_pl_major: (d.powi(3) - di.powi(3)) / 6.0,
        depth: d,
        width: d,
        web_thickness: None,
        flange_thickness: None,
        torsion_constant: Some(2.0 * i),
        warping_constant: None,
        fabrication: Fabrication::Rolled,
        shape: ShapeClass::Chs,
        channel: None,
    }
}

/// Wall thickness of a hollow section from its outside dimensions and area, sharp corners:
/// RHS 4t² − 2(b + h)t + A = 0, CHS t² − d·t + A/π = 0. `None` for other shapes.
pub fn wall_thickness(s: &SectionProperties) -> Option<f64> {
    match s.shape {
        ShapeClass::Rhs => {
            let p = s.width + s.depth;
            Some((p - (p * p - 4.0 * s.area).max(0.0).sqrt()) / 4.0)
        }
        ShapeClass::Chs => {
            let d = s.depth;
            Some((d - (d * d - 4.0 * s.area / PI).max(0.0).sqrt()) / 2.0)
        }
        _ => None,
    }
}

/// Properties of a parametric section (RFC 0003); `None` for the cold-formed channels, which are
/// computed by `cold_formed::nbr6355` (RFC 0020). `environment::section` serves every family.
pub fn parametric(p: &ParametricSection) -> Option<SectionProperties> {
    Some(match *p {
        ParametricSection::WeldedI { d, bf, tw, tf } => {
            i_from_dims(d, bf, tw, tf, 0.0, Fabrication::Welded)
        }
        ParametricSection::Rhs { h, b, t } => rhs(h, b, t),
        ParametricSection::Chs { d, t } => chs(d, t),
        ParametricSection::Channel { .. } | ParametricSection::LippedChannel { .. } => return None,
        ParametricSection::FlatBar { b, t } => {
            let (s, l) = (t.min(b), t.max(b));
            SectionProperties {
                area: b * t,
                i_major: t * b.powi(3) / 12.0,
                i_minor: b * t.powi(3) / 12.0,
                w_el_major: t * b * b / 6.0,
                z_pl_major: t * b * b / 4.0,
                depth: b,
                width: t,
                web_thickness: None,
                flange_thickness: None,
                torsion_constant: Some(
                    (1.0 / 3.0 - 0.21 * s / l * (1.0 - (s / l).powi(4) / 12.0)) * l * s.powi(3),
                ),
                warping_constant: None,
                fabrication: Fabrication::Rolled,
                shape: ShapeClass::Solid,
                channel: None,
            }
        }
        ParametricSection::RoundBar { d } => {
            let i = PI * d.powi(4) / 64.0;
            SectionProperties {
                area: PI * d * d / 4.0,
                i_major: i,
                i_minor: i,
                w_el_major: PI * d.powi(3) / 32.0,
                z_pl_major: d.powi(3) / 6.0,
                depth: d,
                width: d,
                web_thickness: None,
                flange_thickness: None,
                torsion_constant: Some(2.0 * i),
                warping_constant: None,
                fabrication: Fabrication::Rolled,
                shape: ShapeClass::Solid,
                channel: None,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        ((a - b) / b).abs() < tol
    }

    /// IPE 300 from its dimensions (h 300, b 150, tw 7.1, tf 10.7, r 15) against the
    /// EN 10365 / ArcelorMittal table: A = 53.81 cm², Iy = 8356 cm⁴, Wel,y = 557.1 cm³,
    /// Wpl,y = 628.4 cm³, Iz = 603.8 cm⁴, It = 20.12 cm⁴, Iw = 125.9·10³ cm⁶.
    #[test]
    fn rolled_i_from_dimensions_matches_the_table() {
        let s = i_from_dims(0.300, 0.150, 0.0071, 0.0107, 0.015, Fabrication::Rolled);
        assert!(close(s.area, 53.81e-4, 0.005), "A {}", s.area * 1e4);
        assert!(close(s.i_major, 8356e-8, 0.005), "Iy {}", s.i_major * 1e8);
        assert!(close(s.w_el_major, 557.1e-6, 0.005));
        assert!(
            close(s.z_pl_major, 628.4e-6, 0.005),
            "Wpl {}",
            s.z_pl_major * 1e6
        );
        assert!(close(s.i_minor, 603.8e-8, 0.01), "Iz {}", s.i_minor * 1e8);
        let it = s.torsion_constant.unwrap();
        assert!(close(it, 20.12e-8, 0.03), "It {}", it * 1e8);
        let iw = s.warping_constant.unwrap();
        assert!(close(iw, 125.9e-9, 0.02), "Iw {}", iw * 1e12);
    }

    /// Welded I 500 × 250 × 8 × 16 by hand: A = 2·25·1.6 + 46.8·0.8 = 117.44 cm²,
    /// Ix = (25·50³ − 24.2·46.8³)/12 cm⁴.
    #[test]
    fn welded_i_is_exact() {
        let p = ParametricSection::WeldedI {
            d: 0.5,
            bf: 0.25,
            tw: 0.008,
            tf: 0.016,
        };
        let s = parametric(&p).unwrap();
        assert!(close(s.area, 117.44e-4, 1e-6));
        let ix = (25.0 * 50f64.powi(3) - 24.2 * 46.8f64.powi(3)) / 12.0 * 1e-8;
        assert!(close(s.i_major, ix, 1e-9));
        assert_eq!(s.fabrication, Fabrication::Welded);
        let i = IShape::from(&s).unwrap();
        assert!((i.tf - 0.016).abs() < 1e-12);
    }

    /// RHS 200 × 100 × 8 (sharp corners): A = 200·100 − 184·84 = 4544 mm²; CHS 168.3 × 6.4:
    /// A = π/4·(168.3² − 155.5²) = 3255 mm².
    #[test]
    fn hollow_sections_are_not_i_shapes() {
        let r = parametric(&ParametricSection::Rhs {
            h: 0.2,
            b: 0.1,
            t: 0.008,
        })
        .unwrap();
        assert!(close(r.area, 4544e-6, 1e-9));
        assert!(IShape::from(&r).is_none());
        let c = parametric(&ParametricSection::Chs {
            d: 0.1683,
            t: 0.0064,
        })
        .unwrap();
        assert!(close(c.area, 3255.0e-6, 0.001));
        assert!(IShape::from(&c).is_none());
        assert!((wall_thickness(&r).unwrap() - 0.008).abs() < 1e-9);
        assert!((wall_thickness(&c).unwrap() - 0.0064).abs() < 1e-9);
    }
}
