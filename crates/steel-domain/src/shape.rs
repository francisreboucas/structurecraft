//! Derived properties of rolled doubly symmetric I shapes shared by the steel design codes:
//! flange thickness (estimated from the area when the catalog does not give it), clear web
//! height, torsion and warping constants, radii of gyration and the minor-axis plastic modulus.

use core_bim::SectionProperties;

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
}

impl IShape {
    /// `None` for sections without a web (rectangles).
    pub fn from(s: &SectionProperties) -> Option<IShape> {
        let tw = s.web_thickness.filter(|tw| s.width > *tw)?;
        let (d, bf) = (s.depth, s.width);
        let tf = ((s.area - d * tw) / (2.0 * (bf - tw))).clamp(0.002, d / 4.0);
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
            j: (2.0 * bf * tf.powi(3) + h * tw.powi(3)) / 3.0,
            cw: s.i_minor * (d - tf).powi(2) / 4.0,
            rx: (s.i_major / s.area).sqrt(),
            ry: (s.i_minor / s.area).sqrt(),
        })
    }
}
