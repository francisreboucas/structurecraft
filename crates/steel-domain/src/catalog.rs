//! Catalog of hot-rolled I shapes (American W, European IPE/HEA). **Illustrative values for the MVP** — before real use,
//! replace with official manufacturer data, versioned in `catalogs/*.toml` with the source cited.

use core_bim::SectionProperties;

/// Catalog row in the usual table units (mm, cm², cm⁴, cm³).
struct WShape {
    designation: &'static str,
    d_mm: f64,
    bf_mm: f64,
    tw_mm: f64,
    area_cm2: f64,
    ix_cm4: f64,
    iy_cm4: f64,
    wx_cm3: f64,
    zx_cm3: f64,
}

const W_SHAPES: &[WShape] = &[
    WShape {
        designation: "W150x13",
        d_mm: 148.0,
        bf_mm: 100.0,
        tw_mm: 4.3,
        area_cm2: 16.6,
        ix_cm4: 635.0,
        iy_cm4: 82.0,
        wx_cm3: 85.8,
        zx_cm3: 96.4,
    },
    WShape {
        designation: "W200x15",
        d_mm: 200.0,
        bf_mm: 100.0,
        tw_mm: 4.3,
        area_cm2: 19.4,
        ix_cm4: 1305.0,
        iy_cm4: 87.0,
        wx_cm3: 130.5,
        zx_cm3: 147.9,
    },
    WShape {
        designation: "W250x25.3",
        d_mm: 257.0,
        bf_mm: 102.0,
        tw_mm: 6.1,
        area_cm2: 32.6,
        ix_cm4: 3473.0,
        iy_cm4: 149.0,
        wx_cm3: 270.2,
        zx_cm3: 311.1,
    },
    WShape {
        designation: "W310x32.7",
        d_mm: 313.0,
        bf_mm: 102.0,
        tw_mm: 6.6,
        area_cm2: 42.1,
        ix_cm4: 6570.0,
        iy_cm4: 192.0,
        wx_cm3: 419.8,
        zx_cm3: 485.3,
    },
    WShape {
        designation: "W200x46.1",
        d_mm: 203.0,
        bf_mm: 203.0,
        tw_mm: 7.2,
        area_cm2: 58.6,
        ix_cm4: 4543.0,
        iy_cm4: 1535.0,
        wx_cm3: 448.6,
        zx_cm3: 495.3,
    },
    WShape {
        designation: "IPE200",
        d_mm: 200.0,
        bf_mm: 100.0,
        tw_mm: 5.6,
        area_cm2: 28.5,
        ix_cm4: 1943.0,
        iy_cm4: 142.0,
        wx_cm3: 194.0,
        zx_cm3: 221.0,
    },
    WShape {
        designation: "IPE240",
        d_mm: 240.0,
        bf_mm: 120.0,
        tw_mm: 6.2,
        area_cm2: 39.1,
        ix_cm4: 3892.0,
        iy_cm4: 284.0,
        wx_cm3: 324.0,
        zx_cm3: 367.0,
    },
    WShape {
        designation: "IPE300",
        d_mm: 300.0,
        bf_mm: 150.0,
        tw_mm: 7.1,
        area_cm2: 53.8,
        ix_cm4: 8356.0,
        iy_cm4: 604.0,
        wx_cm3: 557.0,
        zx_cm3: 628.0,
    },
    WShape {
        designation: "HEA200",
        d_mm: 190.0,
        bf_mm: 200.0,
        tw_mm: 6.5,
        area_cm2: 53.8,
        ix_cm4: 3692.0,
        iy_cm4: 1336.0,
        wx_cm3: 389.0,
        zx_cm3: 430.0,
    },
    WShape {
        designation: "HEA240",
        d_mm: 230.0,
        bf_mm: 240.0,
        tw_mm: 7.5,
        area_cm2: 76.8,
        ix_cm4: 7763.0,
        iy_cm4: 2769.0,
        wx_cm3: 675.0,
        zx_cm3: 745.0,
    },
];

fn normalize(s: &str) -> String {
    s.replace(' ', "")
        .replace('×', "X")
        .replace(',', ".")
        .to_ascii_uppercase()
}

pub fn lookup(designation: &str) -> Option<SectionProperties> {
    let key = normalize(designation);
    W_SHAPES
        .iter()
        .find(|w| normalize(w.designation) == key)
        .map(|w| SectionProperties {
            area: w.area_cm2 * 1e-4,
            i_major: w.ix_cm4 * 1e-8,
            i_minor: w.iy_cm4 * 1e-8,
            w_el_major: w.wx_cm3 * 1e-6,
            z_pl_major: w.zx_cm3 * 1e-6,
            depth: w.d_mm * 1e-3,
            width: w.bf_mm * 1e-3,
            web_thickness: Some(w.tw_mm * 1e-3),
        })
}

pub fn designations() -> Vec<&'static str> {
    W_SHAPES.iter().map(|w| w.designation).collect()
}

/// Designations whose name starts with one of `prefixes` ("W", "IPE", "HE"), for regional lists.
pub fn designations_with(prefixes: &[&str]) -> Vec<&'static str> {
    W_SHAPES
        .iter()
        .map(|w| w.designation)
        .filter(|d| prefixes.iter().any(|p| d.starts_with(p)))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn lookup_is_forgiving() {
        assert!(super::lookup("w250x25,3").is_some());
        assert!(super::lookup("W 310 × 32.7").is_some());
        assert!(super::lookup("W999x1").is_none());
    }
}
