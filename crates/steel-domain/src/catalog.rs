//! Catálogo de perfis W (laminados). **Valores ilustrativos para o MVP** — antes de uso real,
//! substituir por dados oficiais do fabricante, versionados em `catalogs/*.toml` com fonte citada.

use core_bim::SectionProperties;

/// Linha de catálogo em unidades usuais de tabela (mm, cm², cm⁴, cm³).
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

#[cfg(test)]
mod tests {
    #[test]
    fn lookup_is_forgiving() {
        assert!(super::lookup("w250x25,3").is_some());
        assert!(super::lookup("W 310 × 32.7").is_some());
        assert!(super::lookup("W999x1").is_none());
    }
}
