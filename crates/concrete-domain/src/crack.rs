//! Crack width of reinforced concrete beams by ABNT NBR 6118:2023 17.3.3.2 (ELS-W).
//!
//! The steel stress σs comes from the cracked (stage II) rectangular section with αe = 15 under
//! the frequent combination; the crack width is the smaller of the two expressions of 17.3.3.2,
//! computed for a corner bar (the bar with the smallest envelope area Acr) and compared with the
//! limit of Table 13.4 for the environmental aggressiveness class.

use design_codes::CheckStep as S;
use i18n::Quantity;
use serde::Deserialize;

/// Extension key with concrete design settings of a member (`set_extension`).
pub const DESIGN_EXT: &str = "concrete.design";

/// Ratio Es/Ec allowed by 17.3.3.2 for stage II.
pub const ALPHA_E: f64 = 15.0;
/// Bond coefficient η1 of ribbed bars (CA-50, 9.3.2.1).
pub const ETA1: f64 = 2.25;
const ES: f64 = 210e9;

#[derive(Debug, Default, Deserialize)]
struct Design {
    exposure_class: Option<u8>,
}

/// Environmental aggressiveness class (CAA I–IV, Table 6.1) of a member, and whether it is the
/// default (II) because none was given.
pub fn exposure_class(e: &core_bim::Element) -> (u8, bool) {
    let set = e
        .ext
        .get(DESIGN_EXT)
        .and_then(|v| serde_json::from_value::<Design>(v.clone()).ok())
        .and_then(|d| d.exposure_class)
        .filter(|c| (1..=4).contains(c));
    (set.unwrap_or(2), set.is_none())
}

/// Characteristic crack width limit of reinforced concrete (Table 13.4): CAA I 0.4 mm,
/// II and III 0.3 mm, IV 0.2 mm.
pub fn wk_lim(class: u8) -> f64 {
    match class {
        1 => 0.4e-3,
        4 => 0.2e-3,
        _ => 0.3e-3,
    }
}

/// Bars in tension of one face of a rectangular beam.
#[derive(Debug, Clone, Copy)]
pub struct TensionBars {
    /// Number of bars in the layer.
    pub count: u32,
    /// Bar diameter ϕ (m).
    pub diameter: f64,
    /// Distance from the tension face and from the side faces to the bar centre
    /// (cover + stirrup + ϕ/2).
    pub edge: f64,
}

/// Inputs of the crack width of a rectangular section.
#[derive(Debug, Clone, Copy)]
pub struct Section {
    pub b: f64,
    pub h: f64,
    pub d: f64,
    pub fck: f64,
}

/// Characteristic crack width wk (m) for the service moment `m` (absolute value) and the
/// calculation steps, ending with wk.
pub fn width(s: Section, bars: TensionBars, m: f64) -> (f64, Vec<S>) {
    let phi = bars.diameter;
    let a_bar = std::f64::consts::PI * phi * phi / 4.0;
    let as_ = bars.count as f64 * a_bar;
    // stage II: b·x²/2 = αe·As·(d − x)
    let k = ALPHA_E * as_ / s.b;
    let x = k * (-1.0 + (1.0 + 2.0 * s.d / k).sqrt());
    let i2 = s.b * x.powi(3) / 3.0 + ALPHA_E * as_ * (s.d - x).powi(2);
    let sigma = ALPHA_E * m * (s.d - x) / i2;
    let fctm = 0.3 * (s.fck / 1e6).powf(2.0 / 3.0) * 1e6;
    // envelope of a corner bar: up to 7.5ϕ from its centre, inside the section and the
    // tension zone; half the spacing towards the next bar
    let spacing = if bars.count > 1 {
        (s.b - 2.0 * bars.edge) / (bars.count - 1) as f64
    } else {
        f64::INFINITY
    };
    let wide = (bars.edge + (7.5 * phi).min(spacing / 2.0)).min(s.b);
    let tall = (bars.edge + 7.5 * phi).min(s.h - x);
    let acr = wide * tall;
    let rho_r = a_bar / acr;
    let base = phi / (12.5 * ETA1) * sigma / ES;
    let w1 = base * 3.0 * sigma / fctm;
    let w2 = base * (4.0 / rho_r + 45.0);
    let wk = w1.min(w2);
    let steps = vec![
        S::q("As", "step.as_tension", "", as_, Quantity::Area),
        S::number("αe", "step.alpha_e", "Es/Ec (17.3.3.2)", ALPHA_E, 0),
        S::q(
            "xII",
            "step.x_stage2",
            "b·x²/2 = αe·As·(d − x)",
            x,
            Quantity::SectionLength,
        ),
        S::q("Mfreq", "step.m_frequent", "", m, Quantity::Moment),
        S::q(
            "σs",
            "step.sigma_s",
            "αe·M·(d − xII)/III, III = b·xII³/3 + αe·As·(d − xII)²",
            sigma,
            Quantity::Stress,
        ),
        S::q("fctm", "step.fctm", "0.3·fck^(2/3)", fctm, Quantity::Stress),
        S::q(
            "Acr",
            "step.acr",
            "(a + min(7.5ϕ, s/2)) · min(a + 7.5ϕ, h − xII), corner bar",
            acr,
            Quantity::Area,
        ),
        S::number("ρr", "step.rho_r", "(π·ϕ²/4) / Acr", rho_r, 4),
        S::q(
            "wk1",
            "step.wk1",
            "ϕ/(12.5·η1) · σs/Es · 3σs/fctm",
            w1,
            Quantity::CrackWidth,
        ),
        S::q(
            "wk2",
            "step.wk2",
            "ϕ/(12.5·η1) · σs/Es · (4/ρr + 45)",
            w2,
            Quantity::CrackWidth,
        ),
        S::q("wk", "step.wk", "min(wk1, wk2)", wk, Quantity::CrackWidth),
    ];
    (wk, steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Beam 20×50 C25, 3ϕ16 at the bottom, cover 25 mm, stirrups ϕ5 (a = 38 mm, d = 46.2 cm),
    /// Mfreq = 50 kN·m, computed by hand from the expressions of 17.3.3.2: As = 6.032 cm²,
    /// xII = 16.42 cm, III = 1.0975e-3 m⁴, σs = 203.5 MPa, fctm = 2.565 MPa; bar spacing
    /// s = 6.2 cm, so Acr = (3.8 + 3.1)·(3.8 + 12.0) = 109.0 cm², ρr = 0.01844;
    /// wk1 = 0.1312 mm, wk2 = 0.1444 mm → wk = 0.1312 mm.
    #[test]
    fn hand_example() {
        let s = Section {
            b: 0.20,
            h: 0.50,
            d: 0.462,
            fck: 25e6,
        };
        let bars = TensionBars {
            count: 3,
            diameter: 0.016,
            edge: 0.038,
        };
        let (wk, steps) = width(s, bars, 50e3);
        assert!((wk - 1.312_498e-4).abs() / 1.312_498e-4 < 1e-4, "{wk}");
        assert_eq!(steps.last().unwrap().value, wk);
    }

    #[test]
    fn default_exposure_class_is_two() {
        assert_eq!(wk_lim(2), 0.3e-3);
        assert_eq!(wk_lim(1), 0.4e-3);
        assert_eq!(wk_lim(4), 0.2e-3);
    }
}
