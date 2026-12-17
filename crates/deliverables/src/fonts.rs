//! IBM Plex Sans, the font of sheets on paper and on the screen, and the widths of its
//! characters: what decides whether a text fits its cell must be what draws it.

use std::sync::OnceLock;

pub const SANS: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexSans-Regular.ttf");
pub const SANS_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexSans-SemiBold.ttf");

/// Height of the capitals, in em: sizes of texts are given by it.
pub const CAP_HEIGHT: f64 = 0.698;

pub(crate) fn face(bold: bool) -> &'static ttf_parser::Face<'static> {
    static REGULAR: OnceLock<ttf_parser::Face<'static>> = OnceLock::new();
    static BOLD: OnceLock<ttf_parser::Face<'static>> = OnceLock::new();
    let (cell, data) = if bold {
        (&BOLD, SANS_SEMIBOLD)
    } else {
        (&REGULAR, SANS)
    };
    cell.get_or_init(|| ttf_parser::Face::parse(data, 0).expect("the built-in font reads"))
}

/// The glyph and the advance (em) of a character; one the font does not have is drawn as `?`,
/// and the phi of bars, which it does not have either, as the sign of diameters.
pub(crate) fn glyph(c: char, bold: bool) -> (u16, f64) {
    let f = face(bold);
    let g = f
        .glyph_index(match c {
            'ϕ' | 'φ' => 'Ø',
            c => c,
        })
        .or_else(|| f.glyph_index('?'))
        .unwrap_or_default();
    let advance = f.glyph_hor_advance(g).unwrap_or(0);
    (g.0, f64::from(advance) / f64::from(f.units_per_em()))
}

/// The width of a text whose capitals are `height` high, in the same unit.
pub fn width(s: &str, height: f64, bold: bool) -> f64 {
    s.chars().map(|c| glyph(c, bold).1).sum::<f64>() * height / CAP_HEIGHT
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_capital_height_is_the_fonts() {
        for bold in [false, true] {
            let f = super::face(bold);
            let cap = f64::from(f.capital_height().unwrap()) / f64::from(f.units_per_em());
            assert!((cap - super::CAP_HEIGHT).abs() < 1e-6, "{cap}");
        }
        assert!(super::width("WW", 2.5, false) > super::width("ii", 2.5, false));
    }
}
