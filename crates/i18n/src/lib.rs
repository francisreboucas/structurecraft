//! `i18n`: localized messages, unit systems and regional formatting.
//!
//! - Files in `locales/<tag>.ftl` use the **simple subset of Fluent**
//!   (`key = text with { $arg }`). Migrating to `fluent-bundle` (plurals, gender,
//!   selectors) in Phase 2 does not require rewriting the translations.
//! - Translators contribute only `.ftl` files; the `parity` test ensures that every key
//!   in `en-US` (the reference) exists in the other languages.
//! - The core always works in SI; the **display** conversions live here.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Locale {
    #[serde(rename = "pt-BR")]
    PtBr,
    #[serde(rename = "en-US")]
    EnUs,
}

impl Locale {
    pub const ALL: [Locale; 2] = [Locale::PtBr, Locale::EnUs];
    pub const REFERENCE: Locale = Locale::EnUs;

    pub fn tag(self) -> &'static str {
        match self {
            Locale::PtBr => "pt-BR",
            Locale::EnUs => "en-US",
        }
    }

    pub fn parse(s: &str) -> Option<Locale> {
        match s.to_ascii_lowercase().replace('_', "-").as_str() {
            "pt-br" | "pt" => Some(Locale::PtBr),
            "en-us" | "en" => Some(Locale::EnUs),
            _ => None,
        }
    }

    fn source(self) -> &'static str {
        match self {
            Locale::PtBr => include_str!("../locales/pt-BR.ftl"),
            Locale::EnUs => include_str!("../locales/en-US.ftl"),
        }
    }

    pub fn decimal_separator(self) -> char {
        match self {
            Locale::PtBr => ',',
            Locale::EnUs => '.',
        }
    }
}

fn parse_ftl(src: &str) -> HashMap<String, String> {
    src.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect()
}

fn catalog(locale: Locale) -> &'static HashMap<String, String> {
    static PT: OnceLock<HashMap<String, String>> = OnceLock::new();
    static EN: OnceLock<HashMap<String, String>> = OnceLock::new();
    let cell = match locale {
        Locale::PtBr => &PT,
        Locale::EnUs => &EN,
    };
    cell.get_or_init(|| parse_ftl(locale.source()))
}

/// Translates `key` with named arguments. Fallback: the reference language, then the key itself
/// (never panics — a missing translation must not bring down a calculation).
pub fn tr(locale: Locale, key: &str, args: &[(&str, &str)]) -> String {
    let template = catalog(locale)
        .get(key)
        .or_else(|| catalog(Locale::REFERENCE).get(key))
        .cloned()
        .unwrap_or_else(|| key.to_string());
    args.iter().fold(template, |acc, (k, v)| {
        acc.replace(&format!("{{ ${k} }}"), v)
            .replace(&format!("{{${k}}}"), v)
    })
}

pub fn keys(locale: Locale) -> Vec<String> {
    let mut k: Vec<String> = catalog(locale).keys().cloned().collect();
    k.sort();
    k
}

/// Keys present in the reference and missing from `locale`.
pub fn missing_keys(locale: Locale) -> Vec<String> {
    let have = catalog(locale);
    keys(Locale::REFERENCE)
        .into_iter()
        .filter(|k| !have.contains_key(k))
        .collect()
}

/// Physical quantities for formatting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quantity {
    /// Model lengths (spans, elevations).
    Length,
    /// Section dimensions.
    SectionLength,
    Area,
    Force,
    Moment,
    Stress,
    LinearLoad,
    /// Area loads (slab loads, pressures).
    Pressure,
    /// Unit weights (of water or soil in hydrostatic loads).
    UnitWeight,
    Deflection,
    /// Crack widths (tenths of a millimetre matter).
    CrackWidth,
    Ratio,
    /// Temperature changes and differences (K; °F in imperial).
    TemperatureDifference,
    /// Rotations of supports (mrad).
    Rotation,
}

/// Unit presets: `SiKn` (m, kN, MPa), `MksTf` (tf, kgf/cm² — familiar to users
/// of traditional Brazilian software), `Imperial` (ft, kip, ksi).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitSystem {
    SiKn,
    MksTf,
    Imperial,
}

impl UnitSystem {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "si" | "si-kn" | "kn" => Some(Self::SiKn),
            "mks" | "tf" | "mks-tf" => Some(Self::MksTf),
            "imperial" | "us" => Some(Self::Imperial),
            _ => None,
        }
    }

    /// (label, SI→display factor, decimal places).
    pub fn unit(self, q: Quantity) -> (&'static str, f64, usize) {
        const TF: f64 = 9_806.65;
        const KIP: f64 = 4_448.221_615;
        const FT: f64 = 0.3048;
        const IN: f64 = 0.0254;
        use Quantity::*;
        match (self, q) {
            (_, Ratio) => ("", 1.0, 3),
            (_, Rotation) => ("mrad", 1e3, 2),
            (Self::SiKn | Self::MksTf, TemperatureDifference) => ("K", 1.0, 1),
            (Self::Imperial, TemperatureDifference) => ("°F", 1.8, 1),
            (Self::SiKn | Self::MksTf, Length) => ("m", 1.0, 3),
            (Self::SiKn | Self::MksTf, SectionLength) => ("cm", 100.0, 1),
            (Self::SiKn | Self::MksTf, Area) => ("cm²", 1e4, 2),
            (Self::SiKn | Self::MksTf, Deflection) => ("mm", 1e3, 1),
            (Self::SiKn | Self::MksTf, CrackWidth) => ("mm", 1e3, 2),
            (Self::SiKn, Force) => ("kN", 1e-3, 2),
            (Self::SiKn, Moment) => ("kN·m", 1e-3, 2),
            (Self::SiKn, Stress) => ("MPa", 1e-6, 1),
            (Self::SiKn, LinearLoad) => ("kN/m", 1e-3, 2),
            (Self::SiKn, Pressure) => ("kPa", 1e-3, 2),
            (Self::SiKn, UnitWeight) => ("kN/m³", 1e-3, 2),
            (Self::MksTf, Force) => ("tf", 1.0 / TF, 2),
            (Self::MksTf, Moment) => ("tf·m", 1.0 / TF, 2),
            (Self::MksTf, Stress) => ("kgf/cm²", 1.0 / (TF * 10.0), 1),
            (Self::MksTf, LinearLoad) => ("tf/m", 1.0 / TF, 3),
            (Self::MksTf, Pressure) => ("tf/m²", 1.0 / TF, 3),
            (Self::MksTf, UnitWeight) => ("tf/m³", 1.0 / TF, 3),
            (Self::Imperial, Length) => ("ft", 1.0 / FT, 2),
            (Self::Imperial, SectionLength) => ("in", 1.0 / IN, 2),
            (Self::Imperial, Area) => ("in²", 1.0 / (IN * IN), 2),
            (Self::Imperial, Deflection) => ("in", 1.0 / IN, 2),
            (Self::Imperial, CrackWidth) => ("in", 1.0 / IN, 4),
            (Self::Imperial, Force) => ("kip", 1.0 / KIP, 2),
            (Self::Imperial, Moment) => ("kip·ft", 1.0 / (KIP * FT), 2),
            (Self::Imperial, Stress) => ("ksi", 1.0 / 6.894_757e6, 2),
            (Self::Imperial, LinearLoad) => ("kip/ft", FT / KIP, 3),
            (Self::Imperial, Pressure) => ("psf", FT * FT / (KIP / 1000.0), 1),
            (Self::Imperial, UnitWeight) => ("pcf", FT * FT * FT / (KIP / 1000.0), 1),
        }
    }
}

/// Display preferences of a user/session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Formatter {
    pub locale: Locale,
    pub units: UnitSystem,
}

impl Formatter {
    pub fn new(locale: Locale, units: UnitSystem) -> Self {
        Self { locale, units }
    }

    pub fn number(&self, v: f64, decimals: usize) -> String {
        let s = format!("{v:.decimals$}");
        if self.locale.decimal_separator() == ',' {
            s.replace('.', ",")
        } else {
            s
        }
    }

    /// Formats an SI value in the display unit: `quantity(Moment, 125_000.0)` → "125,00 kN·m" (pt-BR).
    pub fn quantity(&self, q: Quantity, si: f64) -> String {
        let (label, factor, dec) = self.units.unit(q);
        let n = self.number(si * factor, dec);
        if label.is_empty() {
            n
        } else {
            format!("{n} {label}")
        }
    }

    pub fn tr(&self, key: &str, args: &[(&str, &str)]) -> String {
        tr(self.locale, key, args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parity() {
        for l in Locale::ALL {
            let missing = missing_keys(l);
            assert!(missing.is_empty(), "{} missing keys: {missing:?}", l.tag());
        }
    }

    #[test]
    fn interpolation_and_fallback() {
        let s = tr(Locale::PtBr, "issue.zero_length", &[("element", "B1")]);
        assert!(s.contains("B1") && !s.contains('$'), "{s}");
        assert_eq!(tr(Locale::PtBr, "no.such.key", &[]), "no.such.key");
    }

    #[test]
    fn units() {
        let br = Formatter::new(Locale::PtBr, UnitSystem::SiKn);
        assert_eq!(br.quantity(Quantity::Moment, 125_000.0), "125,00 kN·m");
        let tf = Formatter::new(Locale::PtBr, UnitSystem::MksTf);
        assert_eq!(tf.quantity(Quantity::Force, 9_806.65), "1,00 tf");
        let us = Formatter::new(Locale::EnUs, UnitSystem::Imperial);
        assert_eq!(us.quantity(Quantity::Length, 0.3048), "1.00 ft");
        // 1 psf = 1 lbf/ft² = 47.880 Pa
        assert_eq!(
            us.quantity(Quantity::Pressure, 47.880_26 * 20.0),
            "20.0 psf"
        );
        assert_eq!(br.quantity(Quantity::Pressure, 1_500.0), "1,50 kPa");
        assert_eq!(br.quantity(Quantity::UnitWeight, 10_000.0), "10,00 kN/m³");
        // water: 62.4 lb/ft³
        assert_eq!(us.quantity(Quantity::UnitWeight, 9_806.65), "62.4 pcf");
        // a difference of 1 K is 1.8 °F
        assert_eq!(
            br.quantity(Quantity::TemperatureDifference, -15.0),
            "-15,0 K"
        );
        assert_eq!(
            us.quantity(Quantity::TemperatureDifference, 10.0),
            "18.0 °F"
        );
        assert_eq!(br.quantity(Quantity::Rotation, 0.0025), "2,50 mrad");
    }
}
